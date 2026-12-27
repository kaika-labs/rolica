//! The scheduler. The leader decides what should happen; this module decides
//! what may happen, and is the only place that commits, merges or starts agents.
use crate::{
    checks,
    config::{Access, Config, Paths, Settings},
    context,
    db::{Db, blocking},
    gate::Kit,
    git::Repo,
    harness::{self, Ctl, End, Event, Spec, clip},
    hooks::About,
    lang,
    launch::Ask,
    logins::Logins,
    model::*,
    os::{self, process_start},
    plain, prompts,
    roles::{Library, Role},
    sandbox::{self, Strength},
    setup,
    vault::Vault,
};
use anyhow::{Context, Result};
use jiff::SignedDuration;
use rand::Rng;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock, Weak,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::{Notify, mpsc};

#[derive(Clone, Debug, PartialEq)]
pub enum Scope {
    /// The person at the UI. The only one who approves plans and merges.
    User,
    /// A leader: built in (one conversation, one run) or an outside MCP session (any project).
    Leader {
        chat: Option<String>,
    },
    Worker {
        task: String,
        run: String,
    },
}

pub struct Live {
    pub ctl: mpsc::UnboundedSender<Ctl>,
    pub chat: String,
    pub mission: String,
    /// Empty for a leader.
    pub task: String,
    pub harness: String,
    /// Folders it works in directly.
    pub reach: Vec<Reach>,
}

/// Why no CLI can take a piece of work now.
pub struct Idle {
    pub why: String,
    /// It takes the user or a new quota to change that, and not just a little time.
    pub spent: bool,
}
impl From<String> for Idle {
    fn from(why: String) -> Self {
        Idle { why, spent: false }
    }
}

const DISK_FULL: &str = tr!("the disk is almost full");

pub struct Engine {
    pub cfg: Settings,
    pub paths: Paths,
    pub db: Db,
    pub roles: Library,
    pub logins: Arc<Logins>,
    /// What this machine enforces on agents.
    pub strength: Strength,
    /// Where agents find this server.
    pub base_url: String,
    /// The host name of the page, see `api::NAME`.
    pub host: String,
    pub user_token: String,
    pub leader_token: String,
    wake: Notify,
    pub live: Mutex<HashMap<String, Live>>,
    tokens: Mutex<HashMap<String, Scope>>,
    /// What each running agent was given, by its token.
    pub kits: Mutex<HashMap<String, Arc<Kit>>>,
    /// Windows that show Rolica right now.
    pub watching: AtomicUsize,
    me: OnceLock<Weak<Engine>>,
    locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Written by the one task whose turn it is to land, read by those that try without waiting.
    pub landing: Mutex<HashMap<String, Arc<tokio::sync::RwLock<()>>>>,
    pub inbox_lock: Mutex<()>,
    /// Serialises decisions that read several records before writing.
    pub decide: Mutex<()>,
    /// By conversation: how often its leader failed in a row, and when it may try again.
    pub leader_retry: Mutex<HashMap<String, (u32, Instant)>>,
    /// The user has been told that the disk is nearly full.
    told_full: AtomicBool,
    /// Missions that stand still: how often somebody was told, and since when nothing happened.
    stalled: Mutex<HashMap<String, (u32, Instant)>>,
    pub wrapping: Mutex<HashSet<String>>,
    pub tickets: Mutex<HashMap<String, Instant>>,
    /// Secret addresses of results that the window shows: token, mission, project.
    pub previews: Mutex<Vec<(String, String, String)>>,
    /// Setups that run now, by piece.
    pub setups: Mutex<HashMap<String, crate::setup::Progress>>,
    /// The newest version of each CLI, and when its publisher was asked.
    pub newest: Mutex<HashMap<String, (Instant, String)>>,
    /// When each CLI was last asked about its models and its quota.
    pub looked: Mutex<HashMap<String, Instant>>,
    /// CLIs whose origin is being looked up, and who writes down the answers.
    pub checking: Mutex<HashSet<String>>,
    /// Things of the store that are being checked, and whether they have to be checked once more after that.
    pub proving: Mutex<HashMap<String, bool>>,
    pub origins: Mutex<()>,
    stopping: AtomicBool,
}

pub fn random_token() -> String {
    let mut b = [0u8; 32];
    rand::rng().fill_bytes(&mut b);
    hex::encode(b)
}

pub fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in lang::bare(&lang::english(s)).to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c)
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-')
        }
        if out.len() >= 40 {
            break;
        }
    }
    let out = out.trim_matches('-').to_string();
    if out.is_empty() { "work".into() } else { out }
}

/// Do two declared file lists touch the same place? Folders cover their contents.
pub fn overlap(a: &[String], b: &[String]) -> bool {
    let norm = |s: &str| s.trim_start_matches("./").split(['*', '?']).next().unwrap_or("").trim_end_matches('/').to_string();
    a.iter().any(|x| {
        let x = norm(x);
        b.iter().any(|y| {
            let y = norm(y);
            x == y || x.is_empty() || y.is_empty() || x.starts_with(&format!("{y}/")) || y.starts_with(&format!("{x}/"))
        })
    })
}

impl Engine {
    pub fn new(cfg: Config, paths: Paths, base_url: String, host: String) -> Result<Arc<Self>> {
        let db = Db::open(&paths.db())?;
        let token = |name: &str| -> Result<String> {
            let f = paths.token(name);
            if let Ok(t) = std::fs::read_to_string(&f)
                && t.trim().len() == 64
            {
                return Ok(t.trim().to_string());
            }
            let t = random_token();
            crate::config::write_private(&f, t.as_bytes())?;
            Ok(t)
        };
        let (user_token, leader_token) = (token("user")?, token("leader")?);
        let vault = Arc::new(Vault::new(&paths, cfg.key_in_file));
        let e = Arc::new(Engine {
            roles: Library::new(&paths, vault.clone()),
            logins: Arc::new(Logins::new(&paths, vault)),
            strength: sandbox::strength(&paths.data),
            cfg: Settings::new(cfg),
            paths,
            db,
            base_url,
            host,
            user_token,
            leader_token,
            wake: Notify::new(),
            live: Default::default(),
            tokens: Default::default(),
            kits: Default::default(),
            watching: Default::default(),
            me: Default::default(),
            locks: Default::default(),
            landing: Default::default(),
            inbox_lock: Default::default(),
            decide: Default::default(),
            leader_retry: Default::default(),
            told_full: Default::default(),
            stalled: Default::default(),
            wrapping: Default::default(),
            tickets: Default::default(),
            previews: Default::default(),
            setups: Default::default(),
            proving: Default::default(),
            newest: Default::default(),
            looked: Default::default(),
            checking: Default::default(),
            origins: Default::default(),
            stopping: AtomicBool::new(false),
        });
        let _ = e.me.set(Arc::downgrade(&e));
        Ok(e)
    }

    /// For work that outlives the call.
    pub fn me(&self) -> Arc<Engine> {
        self.me.get().and_then(Weak::upgrade).expect("the engine is used while it lives")
    }
    pub fn watched(&self) -> bool {
        self.watching.load(Ordering::Relaxed) > 0
    }

    pub fn poke(&self) {
        self.wake.notify_one();
    }

    pub fn scope(&self, token: &str) -> Option<Scope> {
        // Compare digests so timing says nothing about the token.
        use sha2::{Digest, Sha256};
        let h = |s: &str| Sha256::digest(s.as_bytes());
        if h(token) == h(&self.user_token) {
            return Some(Scope::User);
        }
        if h(token) == h(&self.leader_token) {
            return Some(Scope::Leader { chat: None });
        }
        self.tokens.lock().unwrap().get(token).cloned()
    }

    pub fn grant(&self, scope: Scope) -> String {
        let t = random_token();
        self.tokens.lock().unwrap().insert(t.clone(), scope);
        t
    }
    pub fn revoke(&self, token: &str) {
        self.tokens.lock().unwrap().remove(token);
        // Its MCP servers end with it.
        self.kits.lock().unwrap().remove(token);
    }

    pub fn repo_lock(&self, project: &str) -> Arc<tokio::sync::Mutex<()>> {
        self.locks.lock().unwrap().entry(project.into()).or_default().clone()
    }

    /// Write into a conversation. One that the user deleted meanwhile hears nothing any more.
    pub fn say(&self, chat: &str, mission: &str, from: &str, kind: &str, text: &str, data: Value) -> Result<()> {
        if self.db.find::<Chat>(chat)?.is_none() {
            return Ok(());
        }
        let c = self.db.update::<Chat>(chat, |c| {
            c.active = now();
            c.unread |= from == "leader";
        })?;
        self.db.put(&Message {
            id: new_id("msg"),
            project: c.project,
            chat: c.id,
            mission: mission.into(),
            from: from.into(),
            text: text.into(),
            kind: kind.into(),
            data,
            at: now(),
        })
    }

    pub fn tell_leader(&self, chat: &str, mission: &str, text: String) -> Result<()> {
        let _g = self.inbox_lock.lock().unwrap_or_else(|e| e.into_inner());
        let Some(c) = self.db.find::<Chat>(chat)? else { return Ok(()) };
        if c.archived.is_some() {
            self.db.update::<Chat>(chat, |c| c.archived = None)?;
        }
        self.db.put(&Inbox {
            id: new_id("in"),
            project: c.project,
            chat: c.id,
            mission: mission.into(),
            text: lang::english(&text).into(),
            run: String::new(),
            at: now(),
        })?;
        self.poke();
        Ok(())
    }

    // ---- life cycle ---------------------------------------------------------

    pub fn start(self: &Arc<Self>) -> Result<()> {
        self.logins.tidy();
        if let Err(e) = self.roles.store.adopt_old_values() {
            tracing::error!("the keys of the servers stay as they are: {e:#}");
        }
        self.recover()?;
        self.resume_checks();
        let me = self.clone();
        tokio::spawn(async move {
            let mut pruned: Option<Instant> = None;
            loop {
                if let Err(e) = me.ensure_desk().await {
                    tracing::warn!("the folder for work without a project: {e:#}");
                }
                if cfg!(windows) && pruned.is_none() {
                    let him = me.clone();
                    let _ = tokio::task::spawn_blocking(move || sandbox::prepare(&him.plain_policy("prepare"))).await;
                    #[cfg(windows)]
                    if std::env::var_os("ROLICA_SHARED_GIT").is_none() {
                        let (path, home) = (me.path(), me.paths.data.clone());
                        tokio::task::spawn_blocking(move || {
                            if let Err(e) = os::copy_git(&path, &home) {
                                tracing::warn!("agents share Git with the user: {e:#}");
                            }
                        });
                    }
                }
                me.probe_all().await;
                me.poke();
                let him = me.clone();
                tokio::spawn(async move { him.look_for_news(false).await });
                if pruned.is_none_or(|t| t.elapsed() > Duration::from_secs(86400)) {
                    pruned = Some(Instant::now());
                    // In small steps, so that running agents can write in between.
                    while me.db.prune_logs(60).unwrap_or(0) > 0 {
                        tokio::time::sleep(Duration::from_millis(20)).await;
                    }
                }
                if let Err(e) = me.tidy_chats().await {
                    tracing::error!("conversations: {e:#}");
                }
                // Somebody who looks at it wants to see what is left now.
                tokio::time::sleep(Duration::from_secs(if me.watched() { 180 } else { 600 })).await;
            }
        });
        let me = self.clone();
        tokio::spawn(async move {
            me.mend_worktrees().await;
            loop {
                let _ = tokio::time::timeout(Duration::from_secs(3), me.wake.notified()).await;
                if me.stopping.load(Ordering::Relaxed) {
                    return;
                }
                if let Err(e) = me.tick() {
                    tracing::error!("scheduler: {e:#}");
                }
                blocking(|| me.logins.save_used());
            }
        });
        Ok(())
    }

    /// A power cut can leave Git's lock files and half-written indexes, and every later command would fail on them.
    async fn mend_worktrees(&self) {
        for p in self.db.list::<Project>("", "").unwrap_or_default() {
            let repo = self.repo(&p);
            let before = repo.stale_locks(&self.paths.worktrees()).await;
            if !before.is_empty() {
                // Git may have outlived the last Rolica; give it time to finish.
                tokio::time::sleep(Duration::from_secs(3)).await;
            }
            for l in repo.stale_locks(&self.paths.worktrees()).await.iter().filter(|l| before.contains(l)) {
                tracing::warn!("removing a lock that an ended Git left: {}", l.display());
                let _ = std::fs::remove_file(l);
            }
            for wt in repo.mend_indexes(&self.paths.worktrees()).await {
                tracing::warn!("rebuilt the damaged Git index of {}", wt.display());
            }
            // Only Rolica writes in a mission's own worktree, and it commits all it does. Anything else is half a merge.
            let missions = self.db.list::<Mission>("", "").unwrap_or_default();
            for part in missions.iter().filter(|m| m.status.is_open() && m.approved_version > 0).filter_map(|m| m.part(&p.id)) {
                let wt = Path::new(&part.worktree);
                if wt.join(".git").exists()
                    && let Err(e) = repo.reset(wt, "HEAD").await
                {
                    tracing::warn!("{}: {e:#}", wt.display());
                }
            }
        }
    }

    /// After a crash or restart: end what the last process left running and put its work back in the queue.
    fn recover(&self) -> Result<()> {
        // Run folders hold tokens and temporary files of processes that are gone.
        for d in std::fs::read_dir(self.paths.runs()).into_iter().flatten().flatten() {
            let _ = std::fs::remove_dir_all(d.path());
        }
        for r in self.db.list::<Run>("", "")?.into_iter().filter(|r| r.status == RunStatus::Running) {
            if r.pid > 1 && process_start(r.pid) == Some(r.pid_start) {
                os::end_group(r.pid, true);
            }
            os::kill_tagged(&r.id);
            self.db.update::<Run>(&r.id, |r| {
                r.status = RunStatus::Interrupted;
                r.ended = Some(now());
                r.error = "Rolica was restarted".into();
            })?;
            self.redeliver(&r.id)?;
        }
        for t in self.db.list::<Task>("", "")? {
            if matches!(t.status, TaskStatus::Running | TaskStatus::Integrating) {
                let lent: Vec<PathBuf> = t.reach.iter().filter(|r| r.write).map(|r| r.path.clone().into()).collect();
                sandbox::give_back(&self.paths.data, &lent);
                self.db.update::<Task>(&t.id, |t| {
                    t.status = TaskStatus::Pending;
                    t.handoff = "Rolica was restarted while this task was in progress.".into();
                })?;
            }
        }
        for m in self.db.list::<Mission>("", "")? {
            if m.status == MissionStatus::Merging {
                self.db.update::<Mission>(&m.id, |m| {
                    m.status = MissionStatus::InReview;
                    m.note = tr!("Rolica restarted in the middle of taking the result. Please take it again.").into();
                })?;
            }
        }
        Ok(())
    }

    /// Inbox items a dead leader run never finished handling go back in the queue.
    pub fn redeliver(&self, run: &str) -> Result<()> {
        for i in self.db.list::<Inbox>("", "")?.into_iter().filter(|i| i.run == run) {
            self.db.update::<Inbox>(&i.id, |i| i.run.clear())?;
        }
        Ok(())
    }

    pub async fn shutdown(&self) {
        self.stopping.store(true, Ordering::Relaxed);
        for l in self.live.lock().unwrap().values() {
            let _ = l.ctl.send(Ctl::Stop);
        }
        for _ in 0..100 {
            if self.live.lock().unwrap().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        for r in self.db.list::<Run>("", "").unwrap_or_default() {
            if r.status == RunStatus::Running {
                os::end_group(r.pid, true);
            }
        }
        // Checks still running, for a task or for a whole mission.
        let live: Vec<String> = self.live.lock().unwrap().keys().cloned().collect();
        for tag in live.iter().chain(self.wrapping.lock().unwrap().iter()) {
            os::kill_tagged(tag);
        }
        if let Err(e) = self.db.backup(&self.paths.backup()) {
            tracing::error!("backup: {e:#}");
        }
        self.logins.tidy();
    }
    pub fn is_stopping(&self) -> bool {
        self.stopping.load(Ordering::Relaxed)
    }

    /// Agents write to Rolica's own folder and, through Git, to the project's. These may be on different disks.
    pub fn disk_full(&self, p: &Project) -> bool {
        [&self.paths.data, Path::new(&p.path)].iter().any(|d| os::free_mb(d).is_some_and(|mb| mb < self.cfg.min_free_mb))
    }

    /// Wait until the end of a run can be written down. Without this a full disk would
    /// leave its task marked as running for ever. Returns whether the disk was full.
    pub async fn wait_for_room(&self, p: &Project) -> bool {
        let mut full = self.disk_full(p);
        while !self.is_stopping() {
            // A tiny write can still succeed on a disk that has no room for the real ones.
            let room = os::free_mb(&self.paths.data).is_none_or(|mb| mb >= self.cfg.min_free_mb.min(5));
            if room && self.db.next("probe").is_ok() {
                break;
            }
            if !full {
                tracing::warn!("the disk is full; waiting to record what agents did");
            }
            full = true;
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
        full
    }

    /// What a role that asks for this may do here. Who checks can also judge by reading alone, when no assistant
    /// on this computer is allowed more.
    pub fn possible(&self, want: Access) -> Access {
        if want == Access::Verify && self.most_access() == Some(Access::Read) { Access::Read } else { want }
    }

    /// The most that any assistant on this computer may do.
    pub fn most_access(&self) -> Option<Access> {
        let here = |n: &str| self.db.find::<HarnessState>(n).ok().flatten().is_some_and(|h| h.installed);
        self.cfg.harness.iter().filter(|(n, h)| h.enabled && here(n)).map(|(_, h)| h.max_access).max()
    }

    /// Choose a CLI for a role, or say why none can take the work now.
    pub fn pick_harness(
        &self,
        p: &Project,
        order: &[String],
        named: Option<&str>,
        access: Access,
        avoid: &[String],
        model: &dyn Fn(&str) -> String,
    ) -> std::result::Result<String, Idle> {
        self.repo(p).present().map_err(|e| Idle::from(e.to_string()))?;
        if self.disk_full(p) {
            return Err(Idle::from(tr!("{0} (less than {1} MB left)", DISK_FULL, self.cfg.min_free_mb)));
        }
        let live = self.live.lock().unwrap();
        let mut why = vec![];
        let (mut spent_all, mut busy) = (false, false);
        let mut fit = vec![];
        // A role's list is a preference: when none of those can work, another CLI takes over.
        let order = order.iter().chain(&self.cfg.leader_harnesses).chain(self.cfg.harness.keys());
        let mut seen = HashSet::new();
        for name in order.filter(|n| seen.insert(n.as_str())) {
            let Some(cfg) = self.cfg.harness.get(name) else { continue };
            let who = setup::title(name);
            let st = self.db.find::<HarnessState>(name).ok().flatten().unwrap_or_default();
            if !cfg.enabled || !st.installed {
                continue;
            }
            if cfg.max_access < access {
                why.push(tr!("{0} may only read", who));
                continue;
            }
            if cfg.on_request && named != Some(name.as_str()) {
                why.push(tr!("{0} is kept back and only used when named", who));
                continue;
            }
            if st.until.is_some_and(|u| u > now()) {
                spent_all = true;
                let t = clock(st.until.unwrap());
                why.push(if st.status == "login" { tr!("{0} needs you to sign in", who) } else { tr!("{0} has no turns left until {1}", who, t) });
                continue;
            }
            let model = model(name);
            if let Some(w) = self.spent(&st, &model) {
                spent_all = true;
                let again = w.resets.map(|r| tr!(", renewed {0}", clock(r))).unwrap_or_default();
                why.push(tr!("{0} has used {1}% of its turns{2}", who, format!("{:.0}", w.used_percent), again));
                continue;
            }
            if live.values().filter(|l| l.harness == *name).count() >= cfg.max_parallel {
                busy = true;
                why.push(tr!("{0} has no free places", who));
                continue;
            }
            fit.push(name.clone());
        }
        fit.iter().find(|n| !avoid.contains(n)).or(fit.first()).cloned().ok_or_else(|| Idle {
            why: if why.is_empty() { tr!("there is no AI assistant on this computer yet").into() } else { why.join("; ") },
            spent: spent_all && !busy,
        })
    }

    // ---- scheduling ---------------------------------------------------------

    fn tick(self: &Arc<Self>) -> Result<()> {
        let _g = self.decide.lock().unwrap_or_else(|e| e.into_inner());
        let mut running = vec![];
        for p in self.db.list::<Project>("", "")?.into_iter().filter(|p| !p.archived) {
            for m in self.db.list::<Mission>(&p.id, "")? {
                if m.paused {
                    continue;
                }
                match m.status {
                    MissionStatus::Running => running.push(m.clone()),
                    MissionStatus::WrappingUp => {
                        if let Err(e) = self.tick_wrap_up(&m) {
                            tracing::error!("mission {}: {e:#}", m.id);
                        }
                    }
                    _ => {}
                }
                if let Err(e) = self.tick_stalled(&m.id) {
                    tracing::error!("mission {}: {e:#}", m.id);
                }
            }
            for c in self.db.list::<Chat>(&p.id, "")?.iter().filter(|c| c.archived.is_none()) {
                if let Err(e) = self.tick_leader(&p, c) {
                    tracing::error!("leader of {} ({}): {e:#}", c.id, p.name);
                }
            }
        }
        // One agent per mission and round, those with the fewest first, so that no mission takes all the places.
        let busy = |m: &Mission| self.live.lock().unwrap().values().filter(|l| l.mission == m.id).count();
        while !running.is_empty() {
            running.sort_by_key(busy);
            running.retain(|m| {
                self.tick_mission(m).unwrap_or_else(|e| {
                    tracing::error!("mission {}: {e:#}", m.id);
                    false
                })
            });
        }
        Ok(())
    }

    /// Models forget. When only the leader can move a mission and it does nothing, remind it, and in the end tell the user.
    fn tick_stalled(&self, id: &str) -> Result<()> {
        let m = self.db.get::<Mission>(id)?;
        let Some((why, said)) = self.standstill(&m)? else {
            self.stalled.lock().unwrap().remove(id);
            return Ok(());
        };
        let working = self.live.lock().unwrap().values().any(|l| l.chat == m.chat && (l.task.is_empty() || l.mission == m.id));
        let quiet = !working && self.inbox_of(&m.chat)?.is_empty() && self.questions_of(&m.chat)?.is_empty();
        let n = {
            let mut g = self.stalled.lock().unwrap();
            let s = g.entry(id.to_string()).or_insert((0, Instant::now()));
            if !quiet {
                s.1 = Instant::now();
            }
            if s.0 > 2 || s.1.elapsed() < Duration::from_secs(10) {
                return Ok(());
            }
            *s = (s.0 + 1, Instant::now());
            s.0
        };
        if n <= 2 {
            return self.tell_leader(
                &m.chat,
                id,
                format!("Nothing is happening on \"{}\" (mission_id {id}), and only you can move it: {why}\nAct now with retry_task, add_tasks or cancel_task, or with submit_for_review if only a check fails that this mission is not about. If the user has to decide something, use ask_user.", m.title),
            );
        }
        self.db.update::<Chat>(&m.chat, |c| c.unread = true)?;
        self.say(
            &m.chat,
            id,
            "system",
            "notice",
            &tr!(
                "\"{0}\" is stuck and the leader could not solve it. {1}\nTell the leader what you would like, or cancel the mission.",
                m.title,
                said
            ),
            Value::Null,
        )
    }

    /// Why a mission cannot go on without its leader, if that is so: for the leader and for the user.
    fn standstill(&self, m: &Mission) -> Result<Option<(String, String)>> {
        let settled = |s: TaskStatus| matches!(s, TaskStatus::Done | TaskStatus::Cancelled);
        let why = match m.status {
            MissionStatus::Running => {
                let tasks = self.db.list::<Task>(&m.project, &m.id)?;
                let waits = |t: &Task| t.depends_on.iter().any(|k| tasks.iter().any(|d| d.key == *k && !settled(d.status)));
                let blocked: Vec<&Task> = tasks.iter().filter(|t| t.status == TaskStatus::Blocked).collect();
                let stuck =
                    tasks.iter().all(|t| settled(t.status) || t.status == TaskStatus::Blocked || (t.status == TaskStatus::Pending && waits(t)));
                if blocked.is_empty() || !stuck {
                    return Ok(None);
                }
                (
                    blocked.iter().map(|t| format!("`{}` ({}): {}", t.key, t.title, clip(t.why(), 300))).collect::<Vec<_>>().join("; "),
                    blocked.iter().map(|t| format!("{}: {}", t.title, clip(&t.waiting, 300))).collect::<Vec<_>>().join(" "),
                )
            }
            MissionStatus::WrappingUp if m.wrap_ready.is_some() => match m.checks.iter().find(|c| !c.ok) {
                Some(c) => (format!("`{}` fails on the combined result", c.command), tr!("The check `{0}` does not pass yet.", c.command)),
                None => return Ok(None),
            },
            _ => return Ok(None),
        };
        Ok(Some(why))
    }

    /// Start at most one task of a mission. Returns whether it did, so that others may be waiting to start.
    fn tick_mission(self: &Arc<Self>, m: &Mission) -> Result<bool> {
        let tasks = self.db.list::<Task>(&m.project, &m.id)?;
        let by_key: HashMap<&str, &Task> = tasks.iter().map(|t| (t.key.as_str(), t)).collect();
        let settled = |s: TaskStatus| matches!(s, TaskStatus::Done | TaskStatus::Cancelled);
        if tasks.iter().all(|t| settled(t.status)) {
            return self.tasks_finished(m, &tasks).map(|_| false);
        }
        for t in tasks.iter().filter(|t| matches!(t.status, TaskStatus::Running | TaskStatus::Integrating)) {
            // Its run left `live` first, so if the task still says so now, nobody will ever finish it.
            let alone = !self.live.lock().unwrap().values().any(|l| l.task == t.id);
            if alone && matches!(self.db.get::<Task>(&t.id)?.status, TaskStatus::Running | TaskStatus::Integrating) {
                tracing::warn!("task {} was left without a run", t.id);
                for r in self.db.list::<Run>(&m.project, &m.id)?.iter().filter(|r| r.task == t.id && r.status == RunStatus::Running) {
                    self.db.update::<Run>(&r.id, |r| {
                        r.status = RunStatus::Interrupted;
                        r.ended = Some(now());
                    })?;
                }
                self.fail_attempt(&t.id, "its last run ended without a trace")?;
            }
        }
        let busy: Vec<&Task> = tasks.iter().filter(|t| matches!(t.status, TaskStatus::Running | TaskStatus::Integrating)).collect();
        for t in tasks.iter().filter(|t| t.status == TaskStatus::Pending) {
            if t.not_before.is_some_and(|n| n > now()) || !t.depends_on.iter().all(|k| by_key.get(k.as_str()).is_none_or(|d| settled(d.status))) {
                continue;
            }
            if self.live.lock().unwrap().values().any(|l| l.task == t.id) {
                continue; // its last run is still being closed
            }
            let wait = |why: &str| -> Result<()> {
                if t.waiting != why {
                    self.db.update::<Task>(&t.id, |t| t.waiting = why.into())?;
                }
                Ok(())
            };
            if t.access == Access::Write
                && let Some(o) = busy.iter().find(|o| o.access == Access::Write && o.place == t.place && overlap(&t.files, &o.files))
            {
                wait(&tr!("waits for \"{0}\", which changes the same place", o.title))?;
                continue;
            }
            // Folders worked in directly have no copies, so there only one agent may be at a time, of any mission.
            let taken = self
                .live
                .lock()
                .unwrap()
                .values()
                .flat_map(|l| l.reach.clone())
                .find(|o| t.reach.iter().any(|r| (r.write || o.write) && nested(&r.path, &o.path)));
            if let Some(o) = taken {
                wait(&tr!("waits for another agent to finish in {0}", o.path))?;
                continue;
            }
            if self.live.lock().unwrap().values().filter(|l| !l.task.is_empty()).count() >= self.cfg.max_agents {
                wait(tr!("waits for somebody to be free"))?;
                continue;
            }
            let role = match self.roles.get(&t.role) {
                Ok(r) => r,
                Err(e) => {
                    self.block(t, &format!("{e:#}"), tr!("This role is no longer in the team."))?;
                    continue;
                }
            };
            let access = self.possible(role.access);
            if access < t.access {
                self.db.update::<Task>(&t.id, |t| t.access = access)?;
                continue; // with the next round
            }
            // A reviewer from another vendor does not share the author's blind spots.
            let mut avoid: Vec<String> = if t.gate { authors(t, &by_key).iter().map(|a| a.last_harness.clone()).collect() } else { vec![] };
            if t.attempts >= 1 {
                avoid.push(t.last_harness.clone());
            }
            let place = self.db.get::<Project>(&t.place)?;
            // Asked for by name, so it comes first; the others still step in when it cannot work.
            let order: Vec<String> = Some(&t.cli).filter(|c| !c.is_empty()).into_iter().chain(&role.harnesses).cloned().collect();
            if !t.cli.is_empty() && t.attempts == 0 {
                avoid.retain(|a| *a != t.cli);
            }
            match self.pick_harness(&place, &order, Some(&t.cli), t.access, &avoid, &|h| self.task_choice(t, &role, h).model) {
                Err(Idle { why, spent }) => {
                    if why.contains(crate::git::NO_REPO) && t.waiting != why {
                        self.say(
                            &m.chat,
                            &m.id,
                            "system",
                            "notice",
                            &tr!("The team paused because {0}. Rolica goes on by itself when the folder is back.", why),
                            Value::Null,
                        )?;
                    }
                    if why.contains(DISK_FULL) && !self.told_full.swap(true, Ordering::Relaxed) {
                        self.say(
                            &m.chat,
                            &m.id,
                            "system",
                            "notice",
                            &tr!("The team paused because {0}. Please free some space; Rolica goes on by itself.", why),
                            Value::Null,
                        )?;
                    }
                    if t.waiting != why && spent {
                        self.say(
                            &m.chat,
                            &m.id,
                            "system",
                            "notice",
                            &tr!("\"{0}\" is waiting because no assistant can take it: {1}. Rolica goes on by itself when one can.", t.title, why),
                            Value::Null,
                        )?;
                    }
                    wait(&why)?
                }
                Ok(h) => {
                    self.told_full.store(false, Ordering::Relaxed);
                    self.launch(&place, m, t, role, h)?;
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    fn launch(self: &Arc<Self>, p: &Project, m: &Mission, t: &Task, role: Role, harness: String) -> Result<()> {
        let choice = self.task_choice(t, &role, &harness);
        // Continuing its own session saves the agent from reading everything again.
        let session = self
            .db
            .list::<Run>(&m.project, &m.id)?
            .into_iter()
            .rfind(|r| r.task == t.id)
            .filter(|r| r.harness == harness && r.model == choice.model && r.status == RunStatus::Completed)
            .map(|r| r.session)
            .unwrap_or_default();
        // The role may have been given more since the user approved the plan.
        let beyond: Vec<&String> =
            role.mcps.iter().filter(|x| !m.grants.mcps.contains(x)).chain(role.plugins.iter().filter(|x| !m.grants.plugins.contains(x))).collect();
        if !beyond.is_empty() {
            let names = beyond.iter().map(|b| b.as_str()).collect::<Vec<_>>().join(", ");
            return self.block(
                t,
                &format!("its role now uses {names}, which the user did not approve for this mission"),
                &tr!("This role has just gained {0}, which you have not agreed to for this mission.", names),
            );
        }
        let run = Run {
            id: new_id("run"),
            project: m.project.clone(),
            chat: m.chat.clone(),
            mission: m.id.clone(),
            task: t.id.clone(),
            role: role.name.clone(),
            role_version: role.version,
            harness: harness.clone(),
            model: choice.model.clone(),
            used_model: String::new(),
            effort: choice.effort.clone(),
            wanted_effort: choice.wanted.clone(),
            used_effort: String::new(),
            ultracode: choice.ultracode,
            status: RunStatus::Running,
            session,
            pid: 0,
            pid_start: 0,
            started: now(),
            ended: None,
            activity: tr!("preparing the work folder").into(),
            usage: Usage::default(),
            error: String::new(),
            final_text: String::new(),
            reported: false,
        };
        self.db.put(&run)?;
        self.tell_choice(&run, &choice)?;
        let t = self.db.update::<Task>(&t.id, |t| {
            t.status = TaskStatus::Running;
            t.waiting.clear();
            t.not_before = None;
            t.last_harness = harness.clone();
            t.started.get_or_insert_with(now);
        })?;
        let (ctl, rx) = mpsc::unbounded_channel();
        self.live
            .lock()
            .unwrap()
            .insert(run.id.clone(), Live { ctl, chat: m.chat.clone(), mission: m.id.clone(), task: t.id.clone(), harness, reach: t.reach.clone() });
        let (me, p, m) = (self.clone(), p.clone(), m.clone());
        tokio::spawn(async move {
            let end = match me.run_task(&p, &m, &t, &role, &run, rx).await {
                Ok(e) => e,
                Err(e) => End::Failed(format!("{e:#}")),
            };
            // What went wrong on a full disk is not the agent's failure.
            let end = match me.wait_for_room(&p).await && matches!(end, End::Failed(_) | End::Done(_)) {
                true => End::Stopped,
                false => end,
            };
            if let Err(e) = me.after_run(&p, &m, &t.id, &role, &run, end).await {
                tracing::error!("task {}: {e:#}", t.id);
                me.wait_for_room(&p).await;
                let _ = me.fail_attempt(&t.id, &format!("{e:#}"));
            }
            me.give_back(std::slice::from_ref(&t)).await;
            // Only now is nothing using the task's folder any more.
            me.live.lock().unwrap().remove(&run.id);
            me.poke();
        });
        Ok(())
    }

    async fn give_back(&self, tasks: &[Task]) {
        let places: Vec<PathBuf> = tasks.iter().flat_map(|t| &t.reach).filter(|r| r.write).map(|r| r.path.clone().into()).collect();
        if !places.is_empty() {
            let home = self.paths.data.clone();
            let _ = tokio::task::spawn_blocking(move || sandbox::give_back(&home, &places)).await;
        }
    }

    pub fn repo(&self, p: &Project) -> Repo {
        match p.kind {
            Kind::Git => Repo { root: PathBuf::from(&p.path), skip: p.links.clone(), folder: None },
            _ => Repo { root: self.paths.folders().join(&p.id), skip: vec![], folder: Some(PathBuf::from(&p.path)) },
        }
    }

    /// Merge what the user committed since the mission began, if that goes without conflict.
    /// Conflicts are left for the end of the mission, where a task of their own resolves them.
    async fn take_base(&self, p: &Project, m: &Mission, repo: &Repo, wt: &Path) -> Result<()> {
        let base = repo.base(&p.base_branch).await?;
        if !repo.is_ancestor(&base, &repo.wt_head(wt).await?).await?
            && repo.merge_into(wt, &base, &format!("Merge {} into the mission", p.base_branch), false).await?.is_empty()
        {
            // Reviews compare with this, and must not show the user's own commits.
            self.update_part(&m.id, &p.id, |part| part.base_commit = base)?;
        }
        Ok(())
    }

    async fn run_task(self: &Arc<Self>, p: &Project, m: &Mission, t: &Task, role: &Role, run: &Run, rx: mpsc::UnboundedReceiver<Ctl>) -> Result<End> {
        let repo = self.repo(p);
        let part = m.part(&p.id).context("this mission does not work in that project")?;
        let mission_wt = PathBuf::from(&part.worktree);
        let wt = self.paths.worktrees().join(format!("{}-{}", slug(&p.name), t.id));
        let mut conflicts = false;
        let mut fresh = false;
        {
            let lock = self.repo_lock(&p.id);
            let _g = lock.lock().await;
            if t.sync {
                self.take_base(p, m, &repo, &mission_wt).await?;
                self.db.update::<Task>(&t.id, |t| t.sync = false)?;
            }
            let head = repo.wt_head(&mission_wt).await?;
            if t.access == Access::Write && wt.join(".git").exists() && !t.worktree.is_empty() {
                repo.back_on(&wt, &t.branch).await?; // stopped while an older version was being looked at
                if t.committed {
                    repo.reset(&wt, "HEAD").await?;
                    self.db.update::<Task>(&t.id, |t| t.committed = false)?;
                }
                // Work already merged: continue from the mission's current state.
                // Work in progress (hand-over, conflict, failed check): leave as is.
                if repo.changed_files(&wt).await?.is_empty() && repo.is_ancestor(&repo.wt_head(&wt).await?, &head).await? {
                    repo.reset(&wt, &head).await?;
                }
            } else {
                let branch = format!("{}--{}", part.branch, slug(&t.key));
                repo.add_worktree(&wt, &branch, &head).await?;
                if !t.merge_rev.is_empty() {
                    repo.merge_into(&wt, &t.merge_rev, "Merge the base branch", true).await?;
                }
                self.db.update::<Task>(&t.id, |t| {
                    t.worktree = wt.to_string_lossy().into_owned();
                    t.branch = branch;
                })?;
                link(p, &wt)?;
                fresh = true;
            }
            if t.access == Access::Write {
                let touched = repo.changed_files(&wt).await?;
                conflicts = repo.conflict_markers(&wt).await?.iter().any(|f| touched.contains(f));
            }
        }
        if t.access != Access::Read && fresh && !p.setup.is_empty() {
            self.activity(&run.id, tr!("setting up the project"));
            for c in self.shell_all(p, &wt, &p.setup, &run.id, || self.is(&t.id, TaskStatus::Running)).await? {
                if !c.ok {
                    self.db.log(&run.id, "notice", &tr!("A setup command failed: {0}\n{1}", c.command, c.output), Value::Null)?;
                }
            }
        }
        let m = &self.db.get::<Mission>(&m.id)?; // its base may have moved just now
        let tasks = self.db.list::<Task>(&m.project, &m.id)?;
        let by_key: HashMap<&str, &Task> = tasks.iter().map(|t| (t.key.as_str(), t)).collect();
        let part = m.part(&p.id).context("this mission does not work in that project")?;
        let range = t.gate.then(|| (part.base_commit.clone(), "HEAD".to_string()));
        let mut others = vec![];
        for o in m.parts.iter().filter(|o| o.project != p.id) {
            let op = self.project(&o.project)?;
            others.push((op, o.clone()));
        }
        let mut prompt = prompts::task(&prompts::TaskPrompt {
            mission: m,
            task: t,
            place: p,
            others: &others,
            left_out: &repo.left_out(),
            broken_before: &part.broken_before,
            deps: t.depends_on.iter().filter_map(|k| by_key.get(k.as_str()).copied()).collect(),
            review_range: range,
            previous_review: (t.gate && t.rounds > 0).then(|| t.report.as_ref().map(|r| prompts::findings("You", r))).flatten(),
            checks: &p.checks,
            doubts: if t.gate { authors(t, &by_key).iter().map(|a| a.doubts.as_str()).collect() } else { String::new() },
            conflicts,
            submodules: wt.join(".gitmodules").exists(),
            beside: tasks.iter().filter(|o| o.id != t.id && matches!(o.status, TaskStatus::Running)).collect(),
        });
        if let Some(news) = self.news_for(&t.id) {
            prompt.push_str(&format!("\n{news}\n"));
        }
        let about = About { project: &t.place, role: &role.name, cli: &run.harness };
        let said = self
            .fire(
                "task.before",
                &about,
                None,
                json!({"mission":{"id":m.id,"title":m.title},"task":{"key":t.key,"title":t.title,"brief":t.brief},"run":run.id}),
            )
            .await;
        if let Some(why) = said.refused {
            self.block(
                t,
                &format!("a hook of the user refused to start it: {why}"),
                &tr!("One of your automatic actions did not let it start: {0}", why),
            )?;
            return Ok(End::Stopped);
        }
        for text in &said.text {
            prompt.push_str(&format!("\n{text}\n"));
        }
        let notes = context::load(&repo, &repo.wt_head(&mission_wt).await?).await.unwrap_or_default();
        self.db.update::<Task>(&t.id, |t| {
            if !t.gate {
                t.report = None;
            }
        })?;

        let token = self.grant(Scope::Worker { task: t.id.clone(), run: run.id.clone() });
        let mut reveal: Vec<PathBuf> = others.iter().flat_map(|(op, o)| [PathBuf::from(&o.worktree), self.repo(op).root.join(".git")]).collect();
        reveal.extend(t.reach.iter().map(|r| r.path.clone().into()));
        reveal.push(self.paths.attached(&m.chat));
        let write = t.reach.iter().filter(|r| r.write && t.access == Access::Write).map(|r| r.path.clone().into()).collect();
        let role = &Role { access: t.access, ..role.clone() };
        let ask = Ask { p, role, run, cwd: &wt, access: t.access, token: &token, prompt, task: &t.id, reveal, write };
        let spec = blocking(|| self.spec(ask, |skills| prompts::worker_system(role, &self.app_context(), &notes, skills, self.strength.writes)));
        let spec = spec.inspect_err(|_| self.revoke(&token))?;
        let me = self.clone();
        let (run_id, tid) = (run.id.clone(), t.id.clone());
        let mut nudges = 0;
        let next: harness::NextTurn = Box::new(move |_| {
            if me.reported(&run_id) {
                return None;
            }
            if let Some(news) = me.news_for(&tid) {
                return Some(news);
            }
            nudges += 1;
            (nudges <= 2).then(|| prompts::NUDGE.to_string())
        });
        let end = self.drive(run, spec, rx, next).await;
        self.revoke(&token);
        Ok(end)
    }

    pub fn reported(&self, run: &str) -> bool {
        self.db.find::<Run>(run).ok().flatten().is_some_and(|r| r.reported)
    }

    pub fn app_context(&self) -> String {
        std::fs::read_to_string(self.paths.app_context()).unwrap_or_default()
    }

    pub fn activity(&self, run: &str, text: &str) {
        let _ = self.db.update_soon::<Run>(run, |r| r.activity = text.into());
    }

    /// Run a CLI and record everything it does.
    pub async fn drive(self: &Arc<Self>, run: &Run, spec: Spec, rx: mpsc::UnboundedReceiver<Ctl>, next: harness::NextTurn) -> End {
        let (tx, mut events) = mpsc::unbounded_channel();
        let _ = self.db.log(&run.id, "prompt", &spec.prompt, json!({"system": spec.system}));
        self.activity(&run.id, tr!("starting"));
        let (me, id, name) = (self.clone(), run.id.clone(), run.harness.clone());
        let recorder = tokio::spawn(async move {
            let mut buf = String::new();
            let mut last = Instant::now();
            while let Some(e) = events.recv().await {
                if let Event::Delta(s) = &e {
                    buf.push_str(s);
                    if last.elapsed() < Duration::from_millis(60) {
                        continue;
                    }
                }
                if !buf.is_empty() {
                    me.db.publish(json!({"type":"delta","run":id,"text":std::mem::take(&mut buf)}));
                    last = Instant::now();
                }
                if let Err(e) = me.record(&id, &name, e) {
                    tracing::warn!("recording {id}: {e:#}");
                }
            }
        });
        let before = self.cli_settings();
        let end = harness::run(spec, tx, rx, next).await;
        let _ = recorder.await;
        if run.harness == "opencode"
            && let Err(e) = self.opencode_tokens(&run.id).await
        {
            tracing::warn!("tokens of {}: {e:#}", run.id);
        }
        let after = self.cli_settings();
        let touched: Vec<String> = before
            .keys()
            .chain(after.keys())
            .filter(|k| before.get(*k) != after.get(*k))
            .map(|k| k.display().to_string())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        if !touched.is_empty() {
            let _ = self.say(
                &run.chat,
                &run.mission,
                "system",
                "notice",
                &tr!(
                    "The settings of your AI assistant changed while {0} was working: {1}. If that was not you, please check them.",
                    run.role,
                    touched.join(", ")
                ),
                Value::Null,
            );
        }
        end
    }

    /// OpenCode reports the tokens of a turn's last message only; its export has them all.
    async fn opencode_tokens(&self, id: &str) -> Result<()> {
        let run = self.db.get::<Run>(id)?;
        if run.session.is_empty() {
            return Ok(());
        }
        let _turn = harness::start_turn(&self.cfg.harness[&run.harness].command).await;
        let mut c = self.confined(&run.harness, &["export".into(), run.session.clone()])?;
        let at = self.paths.data.join("login/opencode").join(format!("login-{id}"));
        let said = crate::launch::whole_answer(&mut c, &at, Duration::from_secs(20)).await?;
        let sum = harness::acp::exported_tokens(&serde_json::from_slice(&said)?, run.started.as_millisecond());
        self.db.update::<Run>(id, |r| {
            r.usage = Usage { tool_calls: r.usage.tool_calls, ..sum };
        })?;
        Ok(())
    }

    fn record(&self, id: &str, name: &str, e: Event) -> Result<()> {
        match e {
            Event::Delta(_) => {}
            Event::Started { pid } => {
                self.db.update::<Run>(id, |r| {
                    r.pid = pid;
                    r.pid_start = process_start(pid).unwrap_or(0);
                })?;
            }
            Event::Session(s) => {
                self.db.update::<Run>(id, |r| {
                    r.session = s;
                    r.activity = tr!("thinking").into();
                })?;
            }
            Event::Text(t) => {
                self.db.log(id, "text", &t, Value::Null)?;
                self.db.update_soon::<Run>(id, |r| r.final_text = clip(&t, 8000))?;
            }
            Event::Thinking(t) => {
                self.db.log(id, "thinking", &t, Value::Null)?;
                self.activity(id, tr!("thinking"));
            }
            Event::Tool { id: tid, name, title, input } => {
                let input = clip(&if input.is_null() { String::new() } else { input.to_string() }, 4000);
                self.db.log(id, "tool", &title, json!({"id":tid,"name":name,"input":input}))?;
                self.activity(id, &title);
            }
            Event::ToolEnd { id: tid, ok, output } => self.db.log(id, "tool_end", &output, json!({"id":tid,"ok":ok}))?,
            Event::Usage(u) => {
                self.db.update_soon::<Run>(id, |r| r.usage = u)?;
            }
            Event::Quota(w) if !w.is_empty() => {
                self.db.update_soon::<HarnessState>(name, |h| (h.windows, h.measured) = (w, Some(now())))?;
            }
            Event::Quota(_) => {}
            Event::Models(m) => self.learn_models(name, m)?,
            Event::Model(m) => {
                self.db.update::<Run>(id, |r| r.used_model = m)?;
            }
            Event::Effort(e) => {
                self.db.update::<Run>(id, |r| r.used_effort = e)?;
            }
            Event::Levels(model, efforts) => {
                self.db.update::<HarnessState>(name, |h| h.learn_levels(&model, efforts))?;
                self.renew_picks(name)?;
            }
            Event::NoModel(why) => {
                let r = self.db.get::<Run>(id)?;
                let text = tr!("could not use the model {0}, so the usual one is used: {1}", self.cli(name).title(&r.model), why);
                self.db.log(id, "notice", &text, Value::Null)?;
                if self.turned_down(name, &r.model)? {
                    self.say(&r.chat, &r.mission, "system", "notice", &format!("{}: {text}", setup::title(name)), Value::Null)?;
                }
            }
            Event::Notice(t) => self.db.log(id, "notice", &t, Value::Null)?,
            Event::Again(t) => self.db.log(id, "prompt", &t, json!({"again":true}))?,
        }
        Ok(())
    }

    // ---- outcomes -----------------------------------------------------------

    pub fn close_run(&self, run: &str, end: &End) -> Result<Run> {
        let r = self.db.update::<Run>(run, |r| {
            r.ended = Some(now());
            r.activity.clear();
            r.status = match end {
                _ if r.reported => RunStatus::Completed,
                End::Done(_) => RunStatus::Completed,
                End::Limited { .. } | End::Login(_) => RunStatus::HandedOff,
                End::Failed(_) => RunStatus::Failed,
                End::Stopped => RunStatus::Cancelled,
            };
            if !r.reported
                && let End::Limited { detail: d, .. } | End::Login(d) | End::Failed(d) = end
            {
                r.error = d.clone();
            }
        })?;
        if !r.error.is_empty() {
            self.db.log(run, "error", &r.error, Value::Null)?;
        }
        if r.reported || matches!(end, End::Done(_)) {
            self.proven(&r.harness, &r.model)?;
        }
        match end {
            _ if r.reported => {}
            End::Limited { until, detail } => {
                self.no_turns_left(&r.harness, &r.model, &r.used_model, detail, *until)?;
                self.announce("quota", &r.project, json!({"cli":r.harness,"until":until,"detail":detail}));
            }
            End::Login(d) => self.mark_harness(&r.harness, "login", d, None)?,
            _ => {}
        }
        let dir = self.paths.runs().join(run);
        tokio::task::spawn_blocking(move || std::fs::remove_dir_all(dir));
        Ok(r)
    }

    async fn after_run(self: &Arc<Self>, p: &Project, m: &Mission, task: &str, role: &Role, run: &Run, end: End) -> Result<()> {
        let reported = self.reported(&run.id);
        self.close_run(&run.id, &end)?;
        let t = self.db.get::<Task>(task)?;
        if t.status != TaskStatus::Running {
            return Ok(()); // cancelled meanwhile
        }
        if reported {
            return self.task_reported(p, m, t, role, run).await;
        }
        match end {
            End::Limited { detail, .. } | End::Login(detail) => {
                let note = self.handoff(p, &t, run, &detail).await;
                let back = self.unless_cancelled(task, |t| {
                    t.status = TaskStatus::Pending;
                    t.handoff = note;
                })?;
                if back.is_none() {
                    return Ok(());
                }
                self.say(
                    &m.chat,
                    &m.id,
                    "system",
                    "notice",
                    &tr!(
                        "{0} has no turns left or needs you to sign in again. \"{1}\" went to somebody else in the same role.",
                        setup::title(&run.harness),
                        t.title
                    ),
                    Value::Null,
                )
            }
            End::Stopped => {
                let note = self.handoff(p, &t, run, "The run was stopped.").await;
                self.unless_cancelled(task, |t| {
                    t.status = TaskStatus::Pending;
                    t.handoff = note;
                })?;
                Ok(())
            }
            End::Done(_) => {
                let note = self.handoff(p, &t, run, "The agent ended without a report.").await;
                self.db.update::<Task>(task, |t| t.handoff = note)?;
                self.fail_attempt(task, "the agent ended without a report")
            }
            End::Failed(e) => {
                let note = self.handoff(p, &t, run, &e).await;
                // Not the agent's failure either: another version does the same work.
                if self.model_failed(run, &e)? {
                    self.unless_cancelled(task, |t| {
                        t.status = TaskStatus::Pending;
                        t.handoff = note;
                    })?;
                    return Ok(());
                }
                self.db.update::<Task>(task, |t| t.handoff = note)?;
                self.fail_attempt(task, &e)
            }
        }
    }

    /// Notes for whoever continues, written without help from the agent that stopped.
    async fn handoff(&self, p: &Project, t: &Task, run: &Run, why: &str) -> String {
        let mut s = format!("Reason it stopped: {}\n", clip(why, 600));
        if t.access == Access::Write
            && let Ok(files) = self.repo(p).changed_files(Path::new(&t.worktree)).await
        {
            s.push_str(&if files.is_empty() {
                "It had not changed any files.\n".into()
            } else {
                format!("Files it changed: {}\n", clip(&files.join(", "), 3000))
            });
        }
        if let Ok(log) = self.db.logs(&run.id, i64::MAX, 400) {
            let texts: Vec<&str> = log.iter().filter(|l| l.kind == "text").map(|l| l.text.as_str()).collect();
            let tail = texts[texts.len().saturating_sub(4)..].join("\n");
            if !tail.is_empty() {
                s.push_str(&format!("Its last messages:\n> {}\n", clip(&tail, 3000).replace('\n', "\n> ")));
            }
            let cmds: Vec<&str> = log.iter().filter(|l| l.kind == "tool").map(|l| l.text.as_str()).collect();
            if !cmds.is_empty() {
                s.push_str(&format!("Its last steps: {}\n", clip(&cmds[cmds.len().saturating_sub(10)..].join("; "), 1500)));
            }
        }
        s
    }

    pub fn is(&self, task: &str, status: TaskStatus) -> bool {
        self.db.find::<Task>(task).is_ok_and(|t| t.is_some_and(|t| t.status == status))
    }

    /// Change a task, unless it was cancelled in the meantime: that decision stands.
    pub fn unless_cancelled(&self, id: &str, f: impl FnOnce(&mut Task)) -> Result<Option<Task>> {
        let mut done = false;
        let t = self.db.update::<Task>(id, |t| {
            if t.status != TaskStatus::Cancelled {
                f(t);
                done = true;
            }
        })?;
        Ok(done.then_some(t))
    }

    pub fn fail_attempt(&self, task: &str, why: &str) -> Result<()> {
        let Some(t) = self.unless_cancelled(task, |t| {
            t.attempts += 1;
            if t.attempts < self.cfg.max_attempts {
                t.status = TaskStatus::Pending;
                t.not_before = Some(now() + SignedDuration::from_secs(10 * 3i64.pow(t.attempts.min(5))));
                t.waiting = tr!("will be tried again, because {0}", plain::run(why));
            }
        })?
        else {
            return Ok(());
        };
        tracing::warn!("task {} ({}) attempt {} failed: {}", t.key, t.id, t.attempts, clip(why, 600));
        if t.attempts >= self.cfg.max_attempts {
            self.block(
                &t,
                &format!("failed {} times; last error: {}", t.attempts, clip(why, 1200)),
                &tr!("Tried {0} times without success, because {1}.", t.attempts, plain::run(why)),
            )?;
        }
        self.poke();
        Ok(())
    }

    /// Hand a task to the leader, who is told `why`; the user reads `said`.
    pub fn block(&self, t: &Task, why: &str, said: &str) -> Result<()> {
        if t.role == crate::mission::KEEPER {
            // What the user asked for is done by then, and does not wait for notes.
            let left = self.unless_cancelled(&t.id, |t| {
                t.status = TaskStatus::Cancelled;
                t.waiting = clip(said, 600);
                t.reason = clip(why, 1200);
                t.finished = Some(now());
            })?;
            if left.is_some() {
                let text = tr!("The notes about the project were not updated this time. {0} The result of the mission is not affected.", said);
                self.say(&self.db.get::<Mission>(&t.mission)?.chat, &t.mission, "system", "notice", &text, Value::Null)?;
                self.poke();
            }
            return Ok(());
        }
        let blocked = self.unless_cancelled(&t.id, |t| {
            t.status = TaskStatus::Blocked;
            t.waiting = clip(said, 600);
            t.reason = clip(why, 1200);
        })?;
        if blocked.is_none() {
            return Ok(());
        }
        self.announce("task.blocked", &t.project, json!({"mission":t.mission,"key":t.key,"title":t.title,"reason":clip(why, 2000)}));
        self.tell_leader(&self.db.get::<Mission>(&t.mission)?.chat, &t.mission, format!("Task `{}` (\"{}\", role {}, mission_id {}) is blocked: {why}\nLook at it with read_task, then use retry_task with new guidance, add_tasks, or cancel_task.", t.key, t.title, t.role, t.mission))
    }

    async fn task_reported(self: &Arc<Self>, p: &Project, m: &Mission, t: Task, role: &Role, run: &Run) -> Result<()> {
        let report = t.report.clone().context("report missing")?;
        if report.status == ReportStatus::Blocked {
            return self.block(&t, &report.summary, &report.summary);
        }
        if t.gate {
            return self.gate_reported(m, t, report, run);
        }
        if t.access == Access::Write {
            if self.unless_cancelled(&t.id, |t| t.status = TaskStatus::Integrating)?.is_none() {
                return Ok(());
            }
            let Err(e) = self.integrate(p, m, &t, role, run).await else { return Ok(()) };
            // The work is done; often only a lock or the disk was in the way. That passes without an agent.
            tracing::warn!("task {} ({}) could not be merged, trying again: {e:#}", t.key, t.id);
            tokio::time::sleep(Duration::from_secs(5)).await;
            if self.is_stopping() || self.db.get::<Task>(&t.id)?.status != TaskStatus::Integrating {
                return Ok(());
            }
            let Err(e) = self.integrate(p, m, &t, role, run).await else { return Ok(()) };
            let note = format!(
                "The work was finished and reported, and it is in your working directory, but Rolica could not merge it: {e:#}\nCheck that nothing is missing, then report again."
            );
            self.unless_cancelled(&t.id, |t| t.handoff = note)?;
            return self.fail_attempt(&t.id, &format!("{e:#}"));
        }
        self.task_done(&t.id, "")
    }

    pub fn task_done(&self, id: &str, commit: &str) -> Result<()> {
        let t = self.db.update::<Task>(id, |t| {
            // Work that has landed is done, even if it was cancelled at the last moment.
            if t.status == TaskStatus::Cancelled && commit.is_empty() {
                return;
            }
            t.status = TaskStatus::Done;
            t.finished = Some(now());
            t.feedback.clear();
            t.handoff.clear();
            t.waiting.clear();
            t.attempts = 0;
            t.committed = false;
            if !t.gate {
                t.rounds = 0;
            }
            if !commit.is_empty() {
                t.commit = commit.into();
            }
        })?;
        self.announce(
            "task.done",
            &t.project,
            json!({"mission":t.mission,"key":t.key,"title":t.title,"role":t.role,"summary":t.report.as_ref().map(|r| clip(&r.summary, 2000))}),
        );
        self.poke();
        Ok(())
    }

    /// Send work back with something concrete to fix, or to the leader when that keeps happening.
    pub fn rework(&self, t: &Task, feedback: String, limit: u32) -> Result<()> {
        if t.rounds + 1 > limit {
            return self.block(
                t,
                &format!("still not right after {} rounds. Latest problem:\n{}", t.rounds, clip(&feedback, 3000)),
                &tr!("Changed {0} times and it still does not pass.", t.rounds),
            );
        }
        self.unless_cancelled(&t.id, |t| {
            t.rounds += 1;
            t.status = TaskStatus::Pending;
            t.lessons.push(clip(&feedback, 1500));
            t.feedback = vec![feedback];
            t.committed = false; // conflicts to resolve may be waiting in the files
            t.handoff.clear();
        })?;
        self.poke();
        Ok(())
    }

    fn gate_reported(&self, m: &Mission, t: Task, r: Report, run: &Run) -> Result<()> {
        let _g = self.decide.lock().unwrap_or_else(|e| e.into_inner());
        if self.db.get::<Task>(&t.id)?.status == TaskStatus::Cancelled {
            return Ok(());
        }
        let tasks = self.db.list::<Task>(&m.project, &m.id)?;
        let by_key: HashMap<&str, &Task> = tasks.iter().map(|t| (t.key.as_str(), t)).collect();
        let authors: Vec<&Task> = authors(&t, &by_key).into_iter().filter(|a| a.status != TaskStatus::Cancelled).collect();
        let reopened = authors.iter().any(|a| !matches!(a.status, TaskStatus::Done | TaskStatus::Cancelled));
        // Another reviewer may have sent the work back while this one was reading it.
        let outdated = authors.iter().any(|a| {
            a.finished.is_some_and(|f| f > run.started) || matches!(a.status, TaskStatus::Running | TaskStatus::Integrating | TaskStatus::Blocked)
        });
        if outdated || (reopened && r.verdict == Some(Verdict::Pass)) {
            self.db.update::<Task>(&t.id, |t| {
                t.status = TaskStatus::Pending;
                t.rounds = t.rounds.max(1);
            })?;
            self.poke();
            return Ok(());
        }
        if r.verdict == Some(Verdict::Pass) {
            return self.task_done(&t.id, "");
        }
        if t.rounds + 1 > self.cfg.max_review_rounds {
            return self.block(
                &t,
                &format!("still asks for changes after {} rounds:\n{}", t.rounds, prompts::findings(&t.title, &r)),
                &tr!("Changed {0} times and the checker still does not agree.", t.rounds),
            );
        }
        if authors.is_empty() {
            return self.block(
                &t,
                &format!("asks for changes but no task before it writes code:\n{}", prompts::findings(&t.title, &r)),
                tr!("The checker wants changes, but nobody has been given the part that needs them."),
            );
        }
        let named: Vec<String> = r.findings.iter().filter(|f| !f.file.is_empty()).map(|f| f.file.clone()).collect();
        let hit: Vec<&&Task> = authors.iter().filter(|a| !named.is_empty() && !a.files.is_empty() && overlap(&a.files, &named)).collect();
        let targets: Vec<&Task> = if hit.is_empty() { authors.clone() } else { hit.into_iter().copied().collect() };
        let text = prompts::findings(&t.title, &r);
        for a in &targets {
            self.db.update::<Task>(&a.id, |a| {
                a.feedback.push(text.clone());
                a.lessons.push(clip(&text, 1500));
                if matches!(a.status, TaskStatus::Done) {
                    a.status = TaskStatus::Pending;
                    a.handoff.clear();
                    a.finished = None;
                }
            })?;
        }
        self.db.update::<Task>(&t.id, |t| {
            t.status = TaskStatus::Pending;
            t.rounds += 1;
        })?;
        // Verdicts on the old version no longer count.
        let changed: HashSet<&str> = targets.iter().map(|a| a.key.as_str()).collect();
        for g in tasks.iter().filter(|g| g.gate && g.id != t.id && g.status == TaskStatus::Done) {
            if self::authors(g, &by_key).iter().any(|a| changed.contains(a.key.as_str())) {
                self.db.update::<Task>(&g.id, |g| {
                    g.status = TaskStatus::Pending;
                    g.finished = None;
                    g.rounds = g.rounds.max(1);
                })?;
            }
        }
        self.poke();
        Ok(())
    }

    /// Run project commands under the same limits as the agents, for as long as somebody `wants` the result.
    /// Whoever cancels also ends them at once, but may come just before one starts.
    pub async fn shell_all(&self, p: &Project, wt: &Path, cmds: &[String], tag: &str, wants: impl Fn() -> bool) -> Result<Vec<CheckResult>> {
        let mark = format!("{tag}-sh-{}", &random_token()[..8]);
        let dir = self.paths.runs().join(&mark);
        let tmp = dir.join("tmp");
        std::fs::create_dir_all(&tmp)?;
        let mut policy = self.policy(p, wt, true, &mark);
        policy.write.push(tmp.clone());
        policy.hidden.extend(self.cfg.harness.values().flat_map(|h| h.state_dirs.iter().map(|d| self.at_home(d))));
        let mut out = vec![];
        for cmd in cmds {
            if !wants() {
                break;
            }
            let t0 = Instant::now();
            let (sh, args) = os::shell(cmd);
            let mut c = sandbox::command(&policy, &dir.join("policy.json"), sh)?;
            c.args(args)
                .current_dir(wt)
                .env_clear()
                .envs(self.env(&tmp, &mark))
                .env("CI", "1")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .kill_on_drop(true);
            os::own_group(&mut c);
            let mut child = c.spawn()?;
            let pid = child.id().unwrap_or(0);
            let mut heard = checks::Output::new(&mark);
            let limit = Duration::from_secs(self.cfg.check_timeout_minutes * 60);
            let unwanted = async {
                while wants() {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            };
            let ended = tokio::select! {
                s = tokio::time::timeout(limit, checks::listen(&mut child, &mut heard)) => Some(s),
                _ = unwanted => None,
            };
            let ok = match ended {
                None => false,
                Some(Ok(s)) => s?.success(),
                Some(Err(_)) => {
                    heard.feed(format!("\nfailed: stopped after {} minutes", self.cfg.check_timeout_minutes).as_bytes());
                    false
                }
            };
            os::end_group(pid, true);
            blocking(|| os::kill_tagged(&mark));
            let (output, failures) = heard.finish();
            out.push(CheckResult {
                project: p.id.clone(),
                command: cmd.clone(),
                ok,
                output,
                failures,
                new: vec![],
                unclear: false,
                seconds: t0.elapsed().as_secs_f64(),
            });
            if !ok {
                break;
            }
        }
        let _ = blocking(|| std::fs::remove_dir_all(&dir));
        Ok(out)
    }

    /// End the project commands of runs whose result no longer matters.
    pub fn kill_checks(&self, f: impl Fn(&Live) -> bool) {
        let tags: Vec<String> = self.live.lock().unwrap().iter().filter(|(_, l)| f(l)).map(|(id, _)| format!("{id}-sh-")).collect();
        tokio::task::spawn_blocking(move || tags.iter().for_each(|t| os::kill_tagged(t)));
    }

    pub fn stop_runs(&self, f: impl Fn(&Live) -> bool) {
        for l in self.live.lock().unwrap().values().filter(|l| f(l)) {
            let _ = l.ctl.send(Ctl::Stop);
        }
    }

    /// Remove the copies a mission worked in. Of the projects in `keep` its branch stays.
    pub async fn drop_worktrees(&self, m: &Mission, keep: &[String]) -> Result<()> {
        let tasks = self.db.list::<Task>(&m.project, &m.id)?;
        for part in &m.parts {
            let Ok(p) = self.project(&part.project) else { continue };
            let repo = self.repo(&p);
            let lock = self.repo_lock(&p.id);
            let _g = lock.lock().await;
            for t in tasks.iter().filter(|t| t.place == p.id && !t.worktree.is_empty()) {
                repo.remove_worktree(Path::new(&t.worktree)).await?;
                repo.delete_branch(&t.branch).await;
            }
            repo.remove_worktree(Path::new(&part.worktree)).await?;
            if !keep.contains(&p.id) {
                repo.delete_branch(&part.branch).await;
            }
        }
        let _ = std::fs::remove_dir_all(self.shared(&m.id));
        Ok(())
    }

    pub fn update_part(&self, mission: &str, project: &str, f: impl FnOnce(&mut Part)) -> Result<Mission> {
        self.db.update::<Mission>(mission, |m| {
            if let Some(p) = m.parts.iter_mut().find(|p| p.project == project) {
                f(p);
            }
        })
    }
}

/// Whether one of two folders lies in the other.
pub fn nested(a: &str, b: &str) -> bool {
    let (a, b) = (Path::new(a), Path::new(b));
    a.starts_with(b) || b.starts_with(a)
}

/// The nearest tasks before `t` that write code.
pub fn authors<'a>(t: &Task, by_key: &HashMap<&str, &'a Task>) -> Vec<&'a Task> {
    let mut out: Vec<&Task> = vec![];
    let mut seen = HashSet::new();
    let mut todo: Vec<&str> = t.depends_on.iter().map(String::as_str).collect();
    while let Some(k) = todo.pop() {
        if !seen.insert(k.to_string()) {
            continue;
        }
        let Some(d) = by_key.get(k) else { continue };
        if d.access == Access::Write {
            out.push(d);
        } else {
            todo.extend(d.depends_on.iter().map(String::as_str));
        }
    }
    out
}

fn link(p: &Project, wt: &Path) -> Result<()> {
    for l in &p.links {
        let (src, dst) = (Path::new(&p.path).join(l), wt.join(l));
        if src.exists() && dst.symlink_metadata().is_err() {
            if let Some(d) = dst.parent() {
                std::fs::create_dir_all(d)?;
            }
            os::link_dir(&src, &dst)?;
        }
    }
    Ok(())
}

/// Version of a CLI, or None when it is missing. Editors install stand-ins that
/// exist but only print where to get the real thing, so the output must look right.
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn overlap_rules() {
        let v = |s: &str| vec![s.to_string()];
        assert!(overlap(&v("src/a.rs"), &v("src/")));
        assert!(overlap(&v("src/**"), &v("src/x/y.rs")));
        assert!(!overlap(&v("src/a.rs"), &v("src/ab.rs")));
        assert!(!overlap(&[], &v("src")));
    }
    #[test]
    fn slugs() {
        assert_eq!(slug("Thêm đăng nhập!"), "them-dang-nhap");
        assert_eq!(slug(&lang::both("Sort photos", "Xếp ảnh")), "sort-photos");
        assert_eq!(slug("***"), "work");
    }
}
