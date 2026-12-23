//! The scheduler. The leader decides what should happen; this module decides
//! what may happen, and is the only place that commits, merges or starts agents.
use crate::{
    checks::{self, Change},
    config::{Access, Config, Paths, Protocol},
    context,
    db::{Db, blocking},
    git::Repo,
    harness::{self, Ctl, End, Event, Mcp, Spec, clip},
    model::*,
    prompts,
    roles::{Library, Role},
    sandbox::{self, Policy},
};
use anyhow::{Context, Result, bail, ensure};
use jiff::SignedDuration;
use rand::Rng;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::{Notify, mpsc};

#[derive(Clone, Debug, PartialEq)]
pub enum Scope {
    /// The person at the UI. The only one who approves plans and merges.
    User,
    /// A leader: built in (one project, one run) or an outside MCP session (any project).
    Leader {
        project: Option<String>,
    },
    Worker {
        task: String,
        run: String,
    },
}

pub struct Live {
    pub ctl: mpsc::UnboundedSender<Ctl>,
    pub project: String,
    pub mission: String,
    pub task: String,
    pub harness: String,
}

const DISK_FULL: &str = "ổ đĩa sắp đầy";

fn free_mb(path: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `path` ends with a NUL and `s` outlives the call.
    let ok = unsafe { libc::statvfs(path.as_ptr(), &mut s) } == 0;
    ok.then(|| (s.f_bavail as u64).saturating_mul(s.f_frsize as u64) >> 20)
}

pub struct Engine {
    pub cfg: Config,
    pub paths: Paths,
    pub db: Db,
    pub roles: Library,
    pub sandboxed: bool,
    pub base_url: String,
    pub user_token: String,
    pub leader_token: String,
    wake: Notify,
    pub live: Mutex<HashMap<String, Live>>,
    tokens: Mutex<HashMap<String, Scope>>,
    locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Written by the one task whose turn it is to land, read by those that try without waiting.
    landing: Mutex<HashMap<String, Arc<tokio::sync::RwLock<()>>>>,
    pub inbox_lock: Mutex<()>,
    /// Serialises decisions that read several records before writing.
    pub decide: Mutex<()>,
    pub leader_retry: Mutex<HashMap<String, (u32, Instant)>>,
    /// The user has been told that the disk is nearly full.
    told_full: AtomicBool,
    /// Missions that stand still: how often somebody was told, and since when nothing happened.
    stalled: Mutex<HashMap<String, (u32, Instant)>>,
    pub wrapping: Mutex<HashSet<String>>,
    pub tickets: Mutex<HashMap<String, Instant>>,
    stopping: AtomicBool,
}

pub fn random_token() -> String {
    let mut b = [0u8; 32];
    rand::rng().fill_bytes(&mut b);
    hex::encode(b)
}

pub fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.to_lowercase().chars() {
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

fn is_secret_env(k: &str) -> bool {
    const PREFIX: [&str; 14] =
        ["CLAUDE", "ANTHROPIC", "CODEX", "OPENAI", "GEMINI", "GOOGLE", "COPILOT", "GITHUB", "GH_", "AWS_", "AZURE", "ROLICA", "SSH_", "DBUS_"];
    let k = k.to_uppercase();
    PREFIX.iter().any(|p| k.starts_with(p)) || ["_KEY", "TOKEN", "SECRET", "PASSWORD", "CREDENTIAL"].iter().any(|p| k.contains(p))
}

impl Engine {
    pub fn new(cfg: Config, paths: Paths, base_url: String) -> Result<Arc<Self>> {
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
        Ok(Arc::new(Engine {
            roles: Library::new(&paths),
            sandboxed: sandbox::supported(),
            cfg,
            paths,
            db,
            base_url,
            user_token,
            leader_token,
            wake: Notify::new(),
            live: Default::default(),
            tokens: Default::default(),
            locks: Default::default(),
            landing: Default::default(),
            inbox_lock: Default::default(),
            decide: Default::default(),
            leader_retry: Default::default(),
            told_full: Default::default(),
            stalled: Default::default(),
            wrapping: Default::default(),
            tickets: Default::default(),
            stopping: AtomicBool::new(false),
        }))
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
            return Some(Scope::Leader { project: None });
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
    }

    pub fn repo_lock(&self, project: &str) -> Arc<tokio::sync::Mutex<()>> {
        self.locks.lock().unwrap().entry(project.into()).or_default().clone()
    }

    pub fn say(&self, project: &str, mission: &str, from: &str, kind: &str, text: &str, data: Value) -> Result<()> {
        self.db.put(&Message {
            id: new_id("msg"),
            project: project.into(),
            mission: mission.into(),
            from: from.into(),
            text: text.into(),
            kind: kind.into(),
            data,
            at: now(),
        })
    }

    pub fn tell_leader(&self, project: &str, mission: &str, text: String) -> Result<()> {
        self.db.put(&Inbox { id: new_id("in"), project: project.into(), mission: mission.into(), text, run: String::new(), at: now() })?;
        self.poke();
        Ok(())
    }

    // ---- life cycle ---------------------------------------------------------

    pub fn start(self: &Arc<Self>) -> Result<()> {
        self.recover()?;
        let me = self.clone();
        tokio::spawn(async move {
            let mut pruned: Option<Instant> = None;
            loop {
                me.probe_all().await;
                me.poke();
                if pruned.is_none_or(|t| t.elapsed() > Duration::from_secs(86400)) {
                    pruned = Some(Instant::now());
                    // In small steps, so that running agents can write in between.
                    while me.db.prune_logs(60).unwrap_or(0) > 0 {
                        tokio::time::sleep(Duration::from_millis(20)).await;
                    }
                }
                tokio::time::sleep(Duration::from_secs(600)).await;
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
            }
        });
        Ok(())
    }

    /// A power cut can leave Git's lock files and half-written indexes, and every later command would fail on them.
    async fn mend_worktrees(&self) {
        for p in self.db.list::<Project>("", "").unwrap_or_default() {
            let repo = self.mission_repo(&p);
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
            for m in self.db.list::<Mission>(&p.id, "").unwrap_or_default().iter().filter(|m| m.status.is_open() && m.approved_version > 0) {
                let wt = Path::new(&m.worktree);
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
                harness::signal_group(r.pid, libc::SIGKILL);
            }
            harness::kill_tagged(&r.id);
            self.db.update::<Run>(&r.id, |r| {
                r.status = RunStatus::Interrupted;
                r.ended = Some(now());
                r.error = "Rolica was restarted".into();
            })?;
            self.redeliver(&r.id)?;
        }
        for t in self.db.list::<Task>("", "")? {
            if matches!(t.status, TaskStatus::Running | TaskStatus::Integrating) {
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
                    m.note = "Rolica khởi động lại khi đang merge. Hãy duyệt lại.".into();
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
                harness::signal_group(r.pid, libc::SIGKILL);
            }
        }
        // Checks still running, for a task or for a whole mission.
        let live: Vec<String> = self.live.lock().unwrap().keys().cloned().collect();
        for tag in live.iter().chain(self.wrapping.lock().unwrap().iter()) {
            harness::kill_tagged(tag);
        }
        if let Err(e) = self.db.backup(&self.paths.backup()) {
            tracing::error!("backup: {e:#}");
        }
    }
    pub fn is_stopping(&self) -> bool {
        self.stopping.load(Ordering::Relaxed)
    }

    // ---- harness availability ----------------------------------------------

    pub async fn probe_all(&self) {
        futures_util::future::join_all(self.cfg.harness.iter().map(|(name, h)| self.probe(name, h))).await;
    }

    async fn probe(&self, name: &str, h: &crate::config::HarnessConfig) {
        let mut s =
            HarnessState { name: name.into(), install: h.install.clone(), login: h.login.clone(), max_access: h.max_access, ..Default::default() };
        let (mut signed_in, mut usage) = (None, None);
        if !h.enabled {
            s.status = "disabled".into();
        } else if let Some(v) = version(&h.command).await {
            s.installed = true;
            s.version = v;
            s.status = "ok".into();
            (signed_in, usage) = tokio::join!(self.signed_in(name), async { if name == "agy" { agy_usage(&h.command).await } else { None } });
        } else {
            s.status = "missing".into();
        }
        // Read last, because a run may have reported a limit in the meantime.
        if let Some(p) = self.db.find::<HarnessState>(name).ok().flatten().filter(|p| p.installed && s.installed) {
            s.windows = p.windows;
            if p.until.is_some_and(|u| u > now()) && !(p.status == "login" && signed_in == Some(true)) {
                (s.status, s.detail, s.until) = (p.status, p.detail, p.until);
            }
        }
        if signed_in == Some(false) {
            (s.status, s.detail, s.until) = ("login".into(), "not signed in".into(), Some(now() + SignedDuration::from_mins(15)));
        }
        if let Some(w) = usage {
            s.windows = w;
        }
        let _ = self.db.put(&s);
    }

    /// The common environment plus what the user set for this CLI.
    fn env_for(&self, harness: &str, tmp: &Path, run: &str) -> Vec<(String, String)> {
        let own = self.cfg.harness.get(harness).map(|h| h.env.clone()).unwrap_or_default();
        let mut env = self.env(tmp, run);
        env.retain(|(k, _)| k == harness::TAG || !own.contains_key(k));
        env.extend(own.into_iter().filter(|(k, _)| k != harness::TAG));
        env
    }

    /// A CLI's own command under the limits its agents have, without a project.
    pub fn confined(&self, name: &str, args: &[String]) -> Result<tokio::process::Command> {
        let h = &self.cfg.harness[name];
        let dir = self.paths.data.join("login").join(name);
        std::fs::create_dir_all(&dir)?;
        let mut pol = Policy { required: !self.cfg.allow_unsandboxed, ..Default::default() };
        pol.hidden = self.cfg.hidden_paths.iter().map(|h| self.at_home(h)).collect();
        pol.hidden.extend([self.paths.data.clone(), self.paths.config.clone()]);
        pol.reveal = vec![dir.clone()];
        pol.write = vec![dir.clone()];
        for d in &h.state_dirs {
            std::fs::create_dir_all(self.at_home(d))?;
            pol.write.push(self.at_home(d));
        }
        let mut c = sandbox::command(&pol, &dir.join("policy.json"), &h.command)?;
        c.args(args).current_dir(&dir).env_clear().envs(self.env_for(name, &dir, "login").into_iter().filter(|(k, _)| k != "TERM"));
        if let Some(t) = std::env::var_os("TERM") {
            c.env("TERM", t);
        }
        Ok(c)
    }

    /// Ask the CLI itself, from inside the sandbox: a login agents cannot reach is no login.
    async fn signed_in(&self, name: &str) -> Option<bool> {
        let args = &self.cfg.harness[name].login_check;
        if args.is_empty() {
            return None;
        }
        let mut c = self.confined(name, args).ok()?;
        c.stdin(std::process::Stdio::null()).kill_on_drop(true);
        let o = tokio::time::timeout(Duration::from_secs(30), c.output()).await.ok()?.ok()?;
        Some(o.status.success())
    }

    /// Clear a limit or login problem so the CLI is tried again.
    pub fn retry_harness(&self, name: &str) -> Result<()> {
        self.db.update::<HarnessState>(name, |h| {
            if h.installed && (h.status != "login" || h.detail != "not signed in") {
                h.status = "ok".into();
                h.detail.clear();
                h.until = None;
            }
        })?;
        self.poke();
        Ok(())
    }

    pub fn mark_harness(&self, name: &str, status: &str, detail: &str, until: Option<Time>) -> Result<()> {
        let until = until.unwrap_or_else(|| now() + SignedDuration::from_mins(if status == "login" { 10 } else { 30 }));
        self.db.update::<HarnessState>(name, |h| {
            h.status = status.into();
            h.detail = clip(detail, 400);
            h.until = Some(until);
        })?;
        Ok(())
    }

    /// Agents write to Rolica's own folder and, through Git, to the project's. These may be on different disks.
    pub fn disk_full(&self, p: &Project) -> bool {
        [&self.paths.data, Path::new(&p.path)].iter().any(|d| free_mb(d).is_some_and(|mb| mb < self.cfg.min_free_mb))
    }

    /// Wait until the end of a run can be written down. Without this a full disk would
    /// leave its task marked as running for ever. Returns whether the disk was full.
    pub async fn wait_for_room(&self, p: &Project) -> bool {
        let mut full = self.disk_full(p);
        while !self.is_stopping() {
            // A tiny write can still succeed on a disk that has no room for the real ones.
            let room = free_mb(&self.paths.data).is_none_or(|mb| mb >= self.cfg.min_free_mb.min(5));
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

    /// Choose a CLI for a role, or say why none can take the work now.
    pub fn pick_harness(&self, p: &Project, order: &[String], access: Access, avoid: &[String]) -> std::result::Result<String, String> {
        self.mission_repo(p).present().map_err(|e| e.to_string())?;
        if self.disk_full(p) {
            return Err(format!("{DISK_FULL} (còn dưới {} MB)", self.cfg.min_free_mb));
        }
        let live = self.live.lock().unwrap();
        let mut why = vec![];
        let mut fit = vec![];
        // A role's list is a preference: when none of those can work, another CLI takes over.
        let order = order.iter().chain(&self.cfg.leader_harnesses).chain(self.cfg.harness.keys());
        let mut seen = HashSet::new();
        for name in order.filter(|n| seen.insert(n.as_str())) {
            let Some(cfg) = self.cfg.harness.get(name) else { continue };
            let st = self.db.find::<HarnessState>(name).ok().flatten().unwrap_or_default();
            if !cfg.enabled || !st.installed {
                continue;
            }
            if cfg.max_access < access {
                why.push(format!("{name} chỉ được phép đọc"));
                continue;
            }
            if st.until.is_some_and(|u| u > now()) {
                let t = st.until.unwrap().to_zoned_datetime(jiff::tz::TimeZone::system()).strftime("%H:%M %d/%m").to_string();
                why.push(if st.status == "login" {
                    format!("{name} cần đăng nhập (`{}`)", cfg.login)
                } else {
                    format!("{name} hết hạn mức đến {t}")
                });
                continue;
            }
            if let Some(w) = st.windows.iter().find(|w| w.used_percent >= self.cfg.quota_reserve_percent as f64 && w.resets.is_none_or(|r| r > now()))
            {
                why.push(format!("{name} đã dùng {:.0}% hạn mức", w.used_percent));
                continue;
            }
            if live.values().filter(|l| l.harness == *name).count() >= cfg.max_parallel {
                why.push(format!("{name} đang chạy đủ số agent"));
                continue;
            }
            fit.push(name.clone());
        }
        fit.iter()
            .find(|n| !avoid.contains(n))
            .or(fit.first())
            .cloned()
            .ok_or_else(|| if why.is_empty() { "chưa cài CLI nào phù hợp với vai trò này".into() } else { why.join("; ") })
    }

    // ---- scheduling ---------------------------------------------------------

    fn tick(self: &Arc<Self>) -> Result<()> {
        let _g = self.decide.lock().unwrap_or_else(|e| e.into_inner());
        for p in self.db.list::<Project>("", "")?.into_iter().filter(|p| !p.archived) {
            for m in self.db.list::<Mission>(&p.id, "")? {
                if m.paused {
                    continue;
                }
                let r = match m.status {
                    MissionStatus::Running => self.tick_mission(&p, &m),
                    MissionStatus::WrappingUp => self.tick_wrap_up(&p, &m),
                    _ => Ok(()),
                };
                if let Err(e) = r {
                    tracing::error!("mission {}: {e:#}", m.id);
                }
                if let Err(e) = self.tick_stalled(&p, &m.id) {
                    tracing::error!("mission {}: {e:#}", m.id);
                }
            }
            if let Err(e) = self.tick_leader(&p) {
                tracing::error!("leader of {}: {e:#}", p.name);
            }
        }
        Ok(())
    }

    /// Models forget. When only the leader can move a mission and it does nothing, remind it, and in the end tell the user.
    fn tick_stalled(&self, p: &Project, id: &str) -> Result<()> {
        let m = self.db.get::<Mission>(id)?;
        let Some(why) = self.standstill(&m)? else {
            self.stalled.lock().unwrap().remove(id);
            return Ok(());
        };
        let working = self.live.lock().unwrap().values().any(|l| l.project == p.id && (l.task.is_empty() || l.mission == m.id));
        let quiet =
            !working && self.db.list::<Inbox>(&p.id, "")?.is_empty() && self.db.list::<Question>(&p.id, "")?.iter().all(|q| q.answer.is_some());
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
                &p.id,
                id,
                format!("Nothing is happening on \"{}\" (mission_id {id}), and only you can move it: {why}\nAct now with retry_task, add_tasks or cancel_task, or with submit_for_review if only a check fails that this mission is not about. If the user has to decide something, use ask_user.", m.title),
            );
        }
        self.say(
            &p.id,
            id,
            "system",
            "notice",
            &format!("\"{}\" đang đứng yên và leader chưa xử lý được: {why}\nHãy nhắn cho leader biết bạn muốn làm gì, hoặc huỷ nhiệm vụ.", m.title),
            Value::Null,
        )
    }

    /// Why a mission cannot go on without its leader, if that is so.
    fn standstill(&self, m: &Mission) -> Result<Option<String>> {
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
                blocked.iter().map(|t| format!("`{}` ({}): {}", t.key, t.title, clip(&t.waiting, 300))).collect::<Vec<_>>().join("; ")
            }
            MissionStatus::WrappingUp if m.wrap_ready.is_some() => match m.checks.iter().find(|c| !c.ok) {
                Some(c) => format!("`{}` fails on the combined result", c.command),
                None => return Ok(None),
            },
            _ => return Ok(None),
        };
        Ok(Some(why))
    }

    fn tick_mission(self: &Arc<Self>, p: &Project, m: &Mission) -> Result<()> {
        let tasks = self.db.list::<Task>(&p.id, &m.id)?;
        let by_key: HashMap<&str, &Task> = tasks.iter().map(|t| (t.key.as_str(), t)).collect();
        let settled = |s: TaskStatus| matches!(s, TaskStatus::Done | TaskStatus::Cancelled);
        if tasks.iter().all(|t| settled(t.status)) {
            return self.tasks_finished(m, &tasks);
        }
        for t in tasks.iter().filter(|t| matches!(t.status, TaskStatus::Running | TaskStatus::Integrating)) {
            // Its run left `live` first, so if the task still says so now, nobody will ever finish it.
            let alone = !self.live.lock().unwrap().values().any(|l| l.task == t.id);
            if alone && matches!(self.db.get::<Task>(&t.id)?.status, TaskStatus::Running | TaskStatus::Integrating) {
                tracing::warn!("task {} was left without a run", t.id);
                for r in self.db.list::<Run>(&p.id, &m.id)?.iter().filter(|r| r.task == t.id && r.status == RunStatus::Running) {
                    self.db.update::<Run>(&r.id, |r| {
                        r.status = RunStatus::Interrupted;
                        r.ended = Some(now());
                    })?;
                }
                self.fail_attempt(&t.id, "its last run ended without a trace")?;
            }
        }
        let mut busy: Vec<&Task> = tasks.iter().filter(|t| matches!(t.status, TaskStatus::Running | TaskStatus::Integrating)).collect();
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
                && let Some(o) = busy.iter().find(|o| o.access == Access::Write && overlap(&t.files, &o.files))
            {
                wait(&format!("chờ \"{}\" vì cùng sửa một chỗ", o.title))?;
                continue;
            }
            if self.live.lock().unwrap().values().filter(|l| !l.task.is_empty()).count() >= self.cfg.max_agents {
                wait("chờ một agent rảnh")?;
                continue;
            }
            let role = match self.roles.get(&t.role) {
                Ok(r) => r,
                Err(e) => {
                    self.block(t, &format!("{e:#}"))?;
                    continue;
                }
            };
            // A reviewer from another vendor does not share the author's blind spots.
            let mut avoid: Vec<String> = if t.gate { authors(t, &by_key).iter().map(|a| a.last_harness.clone()).collect() } else { vec![] };
            if t.attempts >= 1 {
                avoid.push(t.last_harness.clone());
            }
            match self.pick_harness(p, &role.harnesses, t.access, &avoid) {
                Err(why) => {
                    if why.starts_with(crate::git::NO_REPO) && t.waiting != why {
                        self.say(
                            &p.id,
                            &m.id,
                            "system",
                            "notice",
                            &format!("Đội tạm dừng vì {why}. Rolica tự chạy tiếp khi thư mục trở lại."),
                            Value::Null,
                        )?;
                    }
                    if why.starts_with(DISK_FULL) && !self.told_full.swap(true, Ordering::Relaxed) {
                        self.say(
                            &p.id,
                            &m.id,
                            "system",
                            "notice",
                            &format!("Đội tạm dừng vì {why}. Hãy dọn bớt ổ đĩa, Rolica sẽ tự chạy tiếp."),
                            Value::Null,
                        )?;
                    }
                    if t.waiting != why && ["hết hạn mức", "đăng nhập", "đã dùng"].iter().any(|w| why.contains(w)) && !why.contains("đang chạy")
                    {
                        self.say(
                            &p.id,
                            &m.id,
                            "system",
                            "notice",
                            &format!("\"{}\" đang chờ vì không còn CLI nào nhận được: {why}. Rolica tự chạy tiếp khi có hạn mức.", t.title),
                            Value::Null,
                        )?;
                    }
                    wait(&why)?
                }
                Ok(h) => {
                    self.told_full.store(false, Ordering::Relaxed);
                    self.launch(p, m, t, role, h)?;
                    busy.push(t);
                }
            }
        }
        Ok(())
    }

    fn launch(self: &Arc<Self>, p: &Project, m: &Mission, t: &Task, role: Role, harness: String) -> Result<()> {
        let model = role.models.get(&harness).cloned().unwrap_or_else(|| self.cfg.harness[&harness].model.clone());
        // Continuing its own session saves the agent from reading everything again.
        let session = self
            .db
            .list::<Run>(&p.id, &m.id)?
            .into_iter()
            .rfind(|r| r.task == t.id)
            .filter(|r| r.harness == harness && r.status == RunStatus::Completed)
            .map(|r| r.session)
            .unwrap_or_default();
        let run = Run {
            id: new_id("run"),
            project: p.id.clone(),
            mission: m.id.clone(),
            task: t.id.clone(),
            role: role.name.clone(),
            harness: harness.clone(),
            model,
            status: RunStatus::Running,
            session,
            pid: 0,
            pid_start: 0,
            started: now(),
            ended: None,
            activity: "chuẩn bị thư mục làm việc".into(),
            usage: Usage::default(),
            error: String::new(),
            final_text: String::new(),
            reported: false,
        };
        self.db.put(&run)?;
        let t = self.db.update::<Task>(&t.id, |t| {
            t.status = TaskStatus::Running;
            t.waiting.clear();
            t.not_before = None;
            t.last_harness = harness.clone();
            t.started.get_or_insert_with(now);
        })?;
        let (ctl, rx) = mpsc::unbounded_channel();
        self.live.lock().unwrap().insert(run.id.clone(), Live { ctl, project: p.id.clone(), mission: m.id.clone(), task: t.id.clone(), harness });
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
            // Only now is nothing using the task's folder any more.
            me.live.lock().unwrap().remove(&run.id);
            me.poke();
        });
        Ok(())
    }

    pub fn mission_repo(&self, p: &Project) -> Repo {
        Repo { root: PathBuf::from(&p.path), skip: p.links.clone() }
    }

    /// Merge what the user committed since the mission began, if that goes without conflict.
    /// Conflicts are left for the end of the mission, where a task of their own resolves them.
    async fn take_base(&self, p: &Project, m: &Mission, repo: &Repo, wt: &Path) -> Result<()> {
        let base = repo.head(&format!("refs/heads/{}", p.base_branch)).await?;
        if !repo.is_ancestor(&base, &repo.wt_head(wt).await?).await?
            && repo.merge_into(wt, &base, &format!("Merge {} into the mission", p.base_branch), false).await?.is_empty()
        {
            // Reviews compare with this, and must not show the user's own commits.
            self.db.update::<Mission>(&m.id, |m| m.base_commit = base)?;
        }
        Ok(())
    }

    async fn run_task(self: &Arc<Self>, p: &Project, m: &Mission, t: &Task, role: &Role, run: &Run, rx: mpsc::UnboundedReceiver<Ctl>) -> Result<End> {
        let repo = self.mission_repo(p);
        let mission_wt = PathBuf::from(&m.worktree);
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
                let branch = format!("{}--{}", m.branch, slug(&t.key));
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
            self.activity(&run.id, "cài đặt dự án");
            for c in self.shell_all(p, &wt, &p.setup, &run.id, || self.is(&t.id, TaskStatus::Running)).await? {
                if !c.ok {
                    self.db.log(&run.id, "notice", &format!("Lệnh cài đặt lỗi: {}\n{}", c.command, c.output), Value::Null)?;
                }
            }
        }
        let m = &self.db.get::<Mission>(&m.id)?; // its base may have moved just now
        let tasks = self.db.list::<Task>(&p.id, &m.id)?;
        let by_key: HashMap<&str, &Task> = tasks.iter().map(|t| (t.key.as_str(), t)).collect();
        let range = t.gate.then(|| (m.base_commit.clone(), "HEAD".to_string()));
        let prompt = prompts::task(&prompts::TaskPrompt {
            mission: m,
            task: t,
            deps: t.depends_on.iter().filter_map(|k| by_key.get(k.as_str()).copied()).collect(),
            review_range: range,
            previous_review: (t.gate && t.rounds > 0).then(|| t.report.as_ref().map(|r| prompts::findings("You", r))).flatten(),
            checks: &p.checks,
            doubts: if t.gate { authors(t, &by_key).iter().map(|a| a.doubts.as_str()).collect() } else { String::new() },
            conflicts,
            submodules: wt.join(".gitmodules").exists(),
        });
        let notes = context::load(&repo, &repo.wt_head(&mission_wt).await?).await.unwrap_or_default();
        self.db.update::<Task>(&t.id, |t| {
            if !t.gate {
                t.report = None;
            }
        })?;

        let token = self.grant(Scope::Worker { task: t.id.clone(), run: run.id.clone() });
        let (spec, _) = blocking(|| {
            self.spec(p, role, run, &wt, t.access, &token, prompt, |skills| {
                prompts::worker_system(role, &self.app_context(), &notes, skills, self.sandboxed)
            })
        })?;
        let me = self.clone();
        let run_id = run.id.clone();
        let mut nudges = 0;
        let next: harness::NextTurn = Box::new(move |_| {
            if me.reported(&run_id) {
                return None;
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

    /// Everything a CLI needs to run as this role: environment, tools, limits.
    #[allow(clippy::too_many_arguments)]
    pub fn spec(
        &self,
        p: &Project,
        role: &Role,
        run: &Run,
        cwd: &Path,
        access: Access,
        token: &str,
        prompt: String,
        system: impl FnOnce(&[(String, String, String)]) -> String,
    ) -> Result<(Spec, PathBuf)> {
        let cfg = &self.cfg.harness[&run.harness];
        let dir = self.paths.runs().join(&run.id);
        let tmp = dir.join("tmp");
        std::fs::create_dir_all(&tmp)?;
        let mut skills = vec![];
        let plugin = dir.join("role-kit");
        for name in &role.skills {
            let Some(src) = self.roles.skill_dir(name, Some(cwd)) else { continue };
            let dst = plugin.join("skills").join(name);
            copy_dir(&src, &dst)?;
            let text = std::fs::read_to_string(dst.join("SKILL.md"))?;
            let desc = text.lines().find_map(|l| l.strip_prefix("description:")).unwrap_or("").trim().to_string();
            skills.push((name.clone(), desc, dst.join("SKILL.md").to_string_lossy().into_owned()));
        }
        let mut mcp = vec![Mcp::Http {
            name: "rolica".into(),
            url: format!("{}/mcp", self.base_url),
            headers: vec![("Authorization".into(), format!("Bearer {token}"))],
        }];
        let defs = self.roles.mcps()?;
        for m in &role.mcps {
            mcp.push(defs.get(m).with_context(|| format!("MCP server {m} is not defined in mcps.toml"))?.resolve(m)?);
        }
        let system = system(&skills);
        let claude = cfg.protocol == Protocol::Claude;
        let plugin_dir = (claude && !skills.is_empty()).then(|| plugin.clone());
        let mut args = cfg.args.clone();
        if claude {
            std::fs::create_dir_all(plugin.join(".claude-plugin"))?;
            std::fs::write(
                plugin.join(".claude-plugin/plugin.json"),
                r#"{"name":"role-kit","version":"1.0.0","description":"Skills for this role"}"#,
            )?;
            crate::config::write_private(&dir.join("mcp.json"), harness::claude::mcp_json(&mcp).to_string().as_bytes())?;
            crate::config::write_private(&dir.join("system.md"), system.as_bytes())?;
            args.extend(harness::claude::args(
                &run.model,
                access,
                &dir.join("mcp.json"),
                &mcp,
                plugin_dir.as_deref(),
                &dir.join("system.md"),
                (!run.session.is_empty()).then_some(run.session.as_str()),
            ));
        }
        let mut policy = self.policy(p, cwd, access != Access::Read);
        policy.reveal.push(dir.clone());
        policy.write.push(tmp.clone());
        for (name, h) in &self.cfg.harness {
            for d in &h.state_dirs {
                let d = self.at_home(d);
                if name == &run.harness {
                    std::fs::create_dir_all(&d)?;
                    policy.write.push(d);
                } else if !cfg.state_dirs.iter().any(|o| self.at_home(o) == d) {
                    policy.hidden.push(d);
                }
            }
        }
        if claude {
            policy.write.push(self.paths.home.join(".claude.json"));
        }
        Ok((
            Spec {
                protocol: cfg.protocol,
                program: cfg.command.clone(),
                args,
                cwd: cwd.into(),
                env: self.env_for(&run.harness, &tmp, &run.id),
                system,
                prompt,
                model: run.model.clone(),
                access,
                mcp,
                resume: (!run.session.is_empty()).then(|| run.session.clone()),
                policy,
                run_dir: dir.clone(),
                idle: Duration::from_secs(self.cfg.idle_timeout_minutes * 60),
                total: Duration::from_secs(self.cfg.run_timeout_minutes * 60),
            },
            dir,
        ))
    }

    fn at_home(&self, p: &str) -> PathBuf {
        // `join` keeps an absolute path as it is.
        self.paths.home.join(p)
    }

    fn policy(&self, p: &Project, cwd: &Path, writable: bool) -> Policy {
        let root = PathBuf::from(&p.path);
        let mut pol = Policy { required: !self.cfg.allow_unsandboxed, ..Default::default() };
        pol.hidden = self.cfg.hidden_paths.iter().map(|h| self.at_home(h)).collect();
        // Untracked files in the user's checkout (.env and the like) stay private;
        // agents see committed files through their own worktree.
        pol.hidden.extend([self.paths.data.clone(), self.paths.config.clone(), root.clone()]);
        pol.reveal = vec![root.join(".git"), cwd.into()];
        pol.reveal.extend(p.links.iter().map(|l| root.join(l)));
        pol.write = self.cfg.cache_dirs.iter().map(|c| self.at_home(c)).collect();
        if writable {
            pol.write.push(cwd.into());
        }
        pol
    }

    fn env(&self, tmp: &Path, tag: &str) -> Vec<(String, String)> {
        let mut env: BTreeMap<String, String> = std::env::vars()
            .filter(|(k, _)| matches!(k.as_str(), "CLAUDE_CONFIG_DIR" | "CODEX_HOME") || self.cfg.pass_env.contains(k) || !is_secret_env(k))
            .collect();
        let t = tmp.to_string_lossy().into_owned();
        for k in ["TMPDIR", "TMP", "TEMP", "CLAUDE_CODE_TMPDIR"] {
            env.insert(k.into(), t.clone());
        }
        env.insert("TMPPREFIX".into(), format!("{t}/zsh")); // where zsh keeps here-documents
        env.insert(harness::TAG.into(), tag.into());
        for k in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
            env.remove(k);
        }
        env.insert("GIT_CEILING_DIRECTORIES".into(), self.paths.worktrees().to_string_lossy().into_owned());
        for (k, v) in [
            ("GIT_OPTIONAL_LOCKS", "0"),
            ("GIT_TERMINAL_PROMPT", "0"),
            ("NO_COLOR", "1"),
            ("TERM", "dumb"),
            ("DISABLE_AUTOUPDATER", "1"),
            ("ENABLE_TOOL_SEARCH", "false"),
        ] {
            env.insert(k.into(), v.into());
        }
        env.into_iter().collect()
    }

    /// The CLIs must be able to refresh their own login, so their folders stay
    /// writable. Settings in there steer future sessions; changes are reported.
    fn cli_settings(&self) -> BTreeMap<PathBuf, String> {
        fn walk(p: &Path, depth: u8, out: &mut BTreeMap<PathBuf, String>) {
            let Ok(m) = p.metadata() else { return };
            if m.is_dir() && depth < 4 {
                for e in std::fs::read_dir(p).into_iter().flatten().flatten().take(500) {
                    walk(&e.path(), depth + 1, out);
                }
            } else if m.is_file() && m.len() < 2_000_000 {
                use sha2::{Digest, Sha256};
                let mut text = std::fs::read(p).unwrap_or_default();
                // Codex notes every folder it opened in here; that is not a setting.
                if p.ends_with(".codex/config.toml")
                    && let Ok(mut t) = toml::from_str::<toml::Table>(&String::from_utf8_lossy(&text))
                {
                    t.remove("projects");
                    text = t.to_string().into_bytes();
                }
                // OpenCode adds a "$schema" line, and a file with nothing else, by itself.
                if p.parent().is_some_and(|d| d.ends_with(".config/opencode"))
                    && let Ok(Value::Object(mut o)) = serde_json::from_slice::<Value>(&text)
                {
                    o.remove("$schema");
                    text = if o.is_empty() { vec![] } else { Value::Object(o).to_string().into_bytes() };
                }
                // Claude Code keeps its state in here too; only the servers it starts matter.
                if p.ends_with(".claude.json")
                    && let Ok(v) = serde_json::from_slice::<Value>(&text)
                {
                    let local: BTreeMap<&String, &Value> = v["projects"]
                        .as_object()
                        .into_iter()
                        .flatten()
                        .map(|(k, p)| (k, &p["mcpServers"]))
                        .filter(|(_, m)| m.as_object().is_some_and(|m| !m.is_empty()))
                        .collect();
                    text = json!([v["mcpServers"], local]).to_string().into_bytes();
                }
                if !text.is_empty() {
                    out.insert(p.into(), hex::encode(Sha256::digest(&text)));
                }
            }
        }
        let mut out = BTreeMap::new();
        for f in [
            ".claude.json",
            ".claude/settings.json",
            ".claude/settings.local.json",
            ".claude/CLAUDE.md",
            ".claude/hooks",
            ".claude/agents",
            ".claude/commands",
            ".claude/skills",
            ".claude/plugins/installed_plugins.json",
            ".codex/config.toml",
            ".codex/AGENTS.md",
            ".config/opencode/opencode.json",
            ".config/opencode/opencode.jsonc",
            ".config/opencode/config.json",
            ".gemini/settings.json",
            ".gemini/GEMINI.md",
            ".gemini/config",
            ".gemini/antigravity-cli/settings.json",
            ".copilot/mcp-config.json",
        ] {
            walk(&self.at_home(f), 0, &mut out);
        }
        out
    }

    pub fn activity(&self, run: &str, text: &str) {
        let _ = self.db.update_soon::<Run>(run, |r| r.activity = text.into());
    }

    /// Run a CLI and record everything it does.
    pub async fn drive(self: &Arc<Self>, run: &Run, spec: Spec, rx: mpsc::UnboundedReceiver<Ctl>, next: harness::NextTurn) -> End {
        let (tx, mut events) = mpsc::unbounded_channel();
        let _ = self.db.log(&run.id, "prompt", &spec.prompt, json!({"system": spec.system}));
        self.activity(&run.id, "khởi động");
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
                &run.project,
                &run.mission,
                "system",
                "notice",
                &format!(
                    "Cấu hình CLI của bạn thay đổi trong lúc agent {} chạy: {}. Nếu không phải bạn sửa, hãy kiểm tra lại.",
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
        c.stdin(std::process::Stdio::null()).kill_on_drop(true);
        let o = tokio::time::timeout(Duration::from_secs(20), c.output()).await??;
        ensure!(o.status.success(), "{}", clip(&String::from_utf8_lossy(&o.stderr), 300));
        let sum = harness::acp::exported_tokens(&serde_json::from_slice(&o.stdout)?, run.started.as_millisecond());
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
                    r.activity = "suy nghĩ".into();
                })?;
            }
            Event::Text(t) => {
                self.db.log(id, "text", &t, Value::Null)?;
                self.db.update_soon::<Run>(id, |r| r.final_text = clip(&t, 8000))?;
            }
            Event::Thinking(t) => {
                self.db.log(id, "thinking", &t, Value::Null)?;
                self.activity(id, "suy nghĩ");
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
                self.db.update_soon::<HarnessState>(name, |h| h.windows = w)?;
            }
            Event::Quota(_) => {}
            Event::Notice(t) => self.db.log(id, "notice", &t, Value::Null)?,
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
        match end {
            _ if r.reported => {}
            End::Limited { until, detail } => self.mark_harness(&r.harness, "limited", detail, *until)?,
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
                    &p.id,
                    &m.id,
                    "system",
                    "notice",
                    &format!("{} hết hạn mức hoặc hết phiên. \"{}\" được chuyển cho agent khác cùng vai trò.", run.harness, t.title),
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
                self.db.update::<Task>(task, |t| t.handoff = note)?;
                self.fail_attempt(task, &e)
            }
        }
    }

    /// Notes for whoever continues, written without help from the agent that stopped.
    async fn handoff(&self, p: &Project, t: &Task, run: &Run, why: &str) -> String {
        let mut s = format!("Reason it stopped: {}\n", clip(why, 600));
        if t.access == Access::Write
            && let Ok(files) = self.mission_repo(p).changed_files(Path::new(&t.worktree)).await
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

    fn is(&self, task: &str, status: TaskStatus) -> bool {
        self.db.find::<Task>(task).is_ok_and(|t| t.is_some_and(|t| t.status == status))
    }

    /// Change a task, unless it was cancelled in the meantime: that decision stands.
    fn unless_cancelled(&self, id: &str, f: impl FnOnce(&mut Task)) -> Result<Option<Task>> {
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
                t.waiting = format!("thử lại sau lỗi: {}", clip(why.lines().next().unwrap_or(""), 200));
            }
        })?
        else {
            return Ok(());
        };
        tracing::warn!("task {} ({}) attempt {} failed: {}", t.key, t.id, t.attempts, clip(why, 600));
        if t.attempts >= self.cfg.max_attempts {
            self.block(&t, &format!("failed {} times; last error: {}", t.attempts, clip(why, 1200)))?;
        }
        self.poke();
        Ok(())
    }

    /// Hand a task to the leader.
    pub fn block(&self, t: &Task, why: &str) -> Result<()> {
        let blocked = self.unless_cancelled(&t.id, |t| {
            t.status = TaskStatus::Blocked;
            t.waiting = clip(why, 600);
        })?;
        if blocked.is_none() {
            return Ok(());
        }
        self.tell_leader(&t.project, &t.mission, format!("Task `{}` (\"{}\", role {}, mission_id {}) is blocked: {why}\nLook at it with read_task, then use retry_task with new guidance, add_tasks, or cancel_task.", t.key, t.title, t.role, t.mission))
    }

    async fn task_reported(self: &Arc<Self>, p: &Project, m: &Mission, t: Task, role: &Role, run: &Run) -> Result<()> {
        let report = t.report.clone().context("report missing")?;
        if report.status == ReportStatus::Blocked {
            return self.block(&t, &report.summary);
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

    fn task_done(&self, id: &str, commit: &str) -> Result<()> {
        self.db.update::<Task>(id, |t| {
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
        self.poke();
        Ok(())
    }

    /// Send work back with something concrete to fix, or to the leader when that keeps happening.
    fn rework(&self, t: &Task, feedback: String, limit: u32) -> Result<()> {
        if t.rounds + 1 > limit {
            return self.block(t, &format!("still not right after {} rounds. Latest problem:\n{}", t.rounds, clip(&feedback, 3000)));
        }
        self.unless_cancelled(&t.id, |t| {
            t.rounds += 1;
            t.status = TaskStatus::Pending;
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
            return self.block(&t, &format!("still asks for changes after {} rounds:\n{}", t.rounds, prompts::findings(&t.title, &r)));
        }
        if authors.is_empty() {
            return self.block(&t, &format!("asks for changes but no task before it writes code:\n{}", prompts::findings(&t.title, &r)));
        }
        let named: Vec<String> = r.findings.iter().filter(|f| !f.file.is_empty()).map(|f| f.file.clone()).collect();
        let hit: Vec<&&Task> = authors.iter().filter(|a| !named.is_empty() && !a.files.is_empty() && overlap(&a.files, &named)).collect();
        let targets: Vec<&Task> = if hit.is_empty() { authors.clone() } else { hit.into_iter().copied().collect() };
        let text = prompts::findings(&t.title, &r);
        for a in &targets {
            self.db.update::<Task>(&a.id, |a| {
                a.feedback.push(text.clone());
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

    // ---- integration --------------------------------------------------------

    async fn integrate(self: &Arc<Self>, p: &Project, m: &Mission, t: &Task, role: &Role, run: &Run) -> Result<()> {
        let repo = self.mission_repo(p);
        let wt = PathBuf::from(&t.worktree);
        let mission_wt = PathBuf::from(&m.worktree);
        let lock = self.repo_lock(&p.id);
        let rounds = self.cfg.max_review_rounds;

        repo.unnest(&wt).await?;
        if !role.paths.is_empty() {
            let out: Vec<String> = repo.changed_files(&wt).await?.into_iter().filter(|f| !role.paths.iter().any(|a| under(f, a))).collect();
            if !out.is_empty() {
                repo.restore(&wt, &out).await?;
                self.db.log(&run.id, "notice", &format!("Bỏ các thay đổi ngoài phạm vi của vai trò: {}", out.join(", ")), Value::Null)?;
            }
        }
        let marked = repo.conflict_markers(&wt).await?;
        let changed = repo.changed_files(&wt).await?;
        if marked.iter().any(|f| changed.contains(f)) {
            return self.rework(t, format!("Conflict markers are still in: {}", marked.join(", ")), rounds);
        }
        if let Some(problem) = blocking(|| risky(&wt, &changed)) {
            return self.rework(t, problem, rounds);
        }
        if role.name == "context-keeper" {
            if context::size(&wt) > 60_000 {
                return self.rework(t, "The project context is over 60 KB. Condense it to what a newcomer needs.".into(), rounds);
            }
            let base = repo.wt_head(&mission_wt).await?;
            // A note it was asked to check and left alone still holds, so it counts as checked too.
            let stale =
                context::load(&repo, &base).await?.into_iter().filter(|n| !n.stale.is_empty()).map(|n| format!("{}/{}", context::DIR, n.file));
            let checked: HashSet<String> =
                changed.iter().filter(|f| f.starts_with(context::DIR) && f.ends_with(".md")).cloned().chain(stale).collect();
            let real = wt.canonicalize()?;
            for f in &checked {
                // The engine is not confined, so it must not follow links an agent made, in any part of the path.
                if !wt.join(f).canonicalize().is_ok_and(|p| p == real.join(f) && p.is_file()) {
                    continue;
                }
                if let Ok(s) = std::fs::read_to_string(wt.join(f)) {
                    std::fs::write(wt.join(f), context::stamp(&s, &base))?;
                }
            }
        }
        let summary = t.report.as_ref().map(|r| clip(r.summary.trim(), 1500)).unwrap_or_default();
        let msg = format!("{}\n\n{}\n\nRolica-Mission: {}\nRolica-Role: {} ({})\n", t.title, summary, m.title, t.role, run.harness);
        repo.commit_all(&wt, &msg).await?;
        self.db.update::<Task>(&t.id, |t| t.committed = true)?;

        let landing = self.landing.lock().unwrap().entry(p.id.clone()).or_default().clone();
        for n in 0..6 {
            // Two quick tries; after that the task waits for a turn in which nothing else lands.
            let _turn = if n >= 2 { Some(landing.write().await) } else { None };
            // Bring in what others merged, then test exactly what would land.
            let (head, mine) = {
                let _g = lock.lock().await;
                let head = repo.wt_head(&mission_wt).await?;
                if !repo.is_ancestor(&head, &repo.wt_head(&wt).await?).await? {
                    let files = repo.merge_into(&wt, &head, "Merge concurrent work", true).await?;
                    if !files.is_empty() {
                        return self.rework(t, format!("Your work conflicts with work merged in the meantime, in: {}", files.join(", ")), rounds);
                    }
                }
                (head, repo.wt_head(&wt).await?)
            };
            if mine == head {
                return self.task_done(&t.id, ""); // nothing to change is a valid result
            }
            // Judged by all that would land, not only by what this round touched.
            let only_notes = repo.files_between(&head, &mine).await?.iter().all(|f| f.starts_with(".rolica/"));
            if !only_notes && !p.checks.is_empty() {
                self.db.update::<Task>(&t.id, |t| t.waiting = "đang chạy kiểm tra của dự án".into())?;
                let mut doubts = String::new();
                let wanted = || self.is(&t.id, TaskStatus::Integrating);
                for c in &p.checks {
                    let bad = match self.shell_all(p, &wt, std::slice::from_ref(c), &run.id, wanted).await?.pop() {
                        Some(r) if !r.ok => r,
                        _ => continue,
                    };
                    // Is it this work that breaks the check, or was it broken all along?
                    let known = self.db.get::<Mission>(&m.id)?;
                    if known.old_failures.get(c).is_some_and(|old| checks::compare(old, &bad.failures) == Change::Same) {
                        continue;
                    }
                    if self.db.get::<Task>(&t.id)?.status != TaskStatus::Integrating {
                        return Ok(());
                    }
                    repo.look_at(&wt, &head).await?;
                    let before = self.shell_all(p, &wt, std::slice::from_ref(c), &run.id, wanted).await;
                    repo.back_on(&wt, &t.branch).await?;
                    if !wanted() {
                        return Ok(());
                    }
                    let before = before?.pop().context("the check did not run")?;
                    if before.ok {
                        return self.rework(t, format!("The project check `{c}` fails with your change:\n```\n{}\n```", bad.output), rounds);
                    }
                    self.broken_before(p, m, &before)?;
                    let old: Vec<u32> = before.failures.keys().copied().collect();
                    match checks::compare(&old, &bad.failures) {
                        Change::Same => {}
                        Change::Worse(new) => {
                            let text = format!(
                                "The project check `{c}` was failing before, but your change adds failures:\n```\n{}\n```\nFix these; the older failures are not yours. The end of the output:\n```\n{}\n```",
                                clip(&new.join("\n"), 3000),
                                bad.output
                            );
                            return self.rework(t, text, rounds);
                        }
                        Change::Unclear(new) => doubts.push_str(&if new.is_empty() {
                            format!("- `{c}` fails before and after this work, but its output names no failures that could be compared.\n")
                        } else {
                            format!(
                                "- `{c}` fails before and after this work, but not in the same way. New in its output:\n```\n{}\n```\n",
                                clip(&new.join("\n"), 2000)
                            )
                        }),
                    }
                }
                self.db.update::<Task>(&t.id, |t| t.doubts = doubts)?;
            }
            repo.reset(&wt, &mine).await?;
            let _others = if n >= 2 { None } else { Some(landing.read().await) };
            let _g = lock.lock().await;
            if self.db.get::<Task>(&t.id)?.status != TaskStatus::Integrating {
                return Ok(());
            }
            if repo.wt_head(&mission_wt).await? != head {
                continue;
            }
            let files = repo.merge_into(&mission_wt, &mine, &format!("Merge: {}", t.title), false).await?;
            ensure!(files.is_empty(), "unexpected conflict in {}", files.join(", "));
            return self.task_done(&t.id, &mine);
        }
        bail!("other work kept landing first; trying again")
    }

    /// A check that fails without the team's work says nothing about that work. Remember it and tell the user once.
    fn broken_before(&self, p: &Project, m: &Mission, bad: &CheckResult) -> Result<()> {
        let mut new = false;
        self.db.update::<Mission>(&m.id, |m| {
            new = !m.broken_before.contains(&bad.command);
            if new {
                m.broken_before.push(bad.command.clone());
                m.old_failures.insert(bad.command.clone(), bad.failures.keys().copied().collect());
            }
        })?;
        if new {
            let text = format!(
                "Lệnh kiểm tra `{}` đã thất bại từ trước khi đội sửa gì. Đội vẫn làm tiếp và không tính lỗi cũ cho từng việc. Lỗi mới vẫn bị trả lại; chỗ nào không rõ cũ hay mới thì agent kiểm tra xem xét.",
                bad.command
            );
            self.say(&p.id, &m.id, "system", "notice", &text, Value::Null)?;
        }
        Ok(())
    }

    /// Run project commands under the same limits as the agents, for as long as somebody `wants` the result.
    /// Whoever cancels also ends them at once, but may come just before one starts.
    pub async fn shell_all(&self, p: &Project, wt: &Path, cmds: &[String], tag: &str, wants: impl Fn() -> bool) -> Result<Vec<CheckResult>> {
        let mark = format!("{tag}-sh-{}", &random_token()[..8]);
        let dir = self.paths.runs().join(&mark);
        let tmp = dir.join("tmp");
        std::fs::create_dir_all(&tmp)?;
        let mut policy = self.policy(p, wt, true);
        policy.write.push(tmp.clone());
        policy.hidden.extend(self.cfg.harness.values().flat_map(|h| h.state_dirs.iter().map(|d| self.at_home(d))));
        let mut out = vec![];
        for cmd in cmds {
            if !wants() {
                break;
            }
            let t0 = Instant::now();
            let mut c = sandbox::command(&policy, &dir.join("policy.json"), "sh")?;
            c.args(["-c", &format!("exec 2>&1; {cmd}")])
                .current_dir(wt)
                .env_clear()
                .envs(self.env(&tmp, &mark))
                .env("CI", "1")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .process_group(0)
                .kill_on_drop(true);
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
            harness::signal_group(pid, libc::SIGKILL);
            blocking(|| harness::kill_tagged(&mark));
            let (output, failures) = heard.finish();
            out.push(CheckResult { command: cmd.clone(), ok, output, failures, new: vec![], unclear: false, seconds: t0.elapsed().as_secs_f64() });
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
        tokio::task::spawn_blocking(move || tags.iter().for_each(|t| harness::kill_tagged(t)));
    }

    pub fn stop_runs(&self, f: impl Fn(&Live) -> bool) {
        for l in self.live.lock().unwrap().values().filter(|l| f(l)) {
            let _ = l.ctl.send(Ctl::Stop);
        }
    }

    pub async fn drop_worktrees(&self, p: &Project, m: &Mission, keep_mission_branch: bool) -> Result<()> {
        let repo = self.mission_repo(p);
        let lock = self.repo_lock(&p.id);
        let _g = lock.lock().await;
        for t in self.db.list::<Task>(&p.id, &m.id)? {
            if !t.worktree.is_empty() {
                repo.remove_worktree(Path::new(&t.worktree)).await?;
                repo.delete_branch(&t.branch).await;
            }
        }
        repo.remove_worktree(Path::new(&m.worktree)).await?;
        if !keep_mission_branch {
            repo.delete_branch(&m.branch).await;
        }
        Ok(())
    }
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

/// Whether a link at `file` (relative to the repository) points out of the repository.
fn leaves(file: &str, target: &Path) -> bool {
    use std::path::Component;
    let mut depth = Path::new(file).components().count() as i64 - 1;
    for c in target.components() {
        match c {
            Component::ParentDir => depth -= 1,
            Component::Normal(_) => depth += 1,
            Component::CurDir => {}
            _ => return true,
        }
        if depth < 0 {
            return true;
        }
    }
    false
}

/// Whether `file` is `area` or lies in it.
fn under(file: &str, area: &str) -> bool {
    file.strip_prefix(area.trim_end_matches('/')).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// Things that should never be committed by an agent.
fn risky(wt: &Path, files: &[String]) -> Option<String> {
    static KEYS: std::sync::LazyLock<regex::bytes::Regex> = std::sync::LazyLock::new(|| {
        regex::bytes::Regex::new(r"-----BEGIN [A-Z ]*PRIVATE KEY-----|\bghp_[A-Za-z0-9]{36}\b|\bgithub_pat_[A-Za-z0-9_]{60,}|\bsk-ant-[A-Za-z0-9_-]{40,}|\bAKIA[0-9A-Z]{16}\b|\bxox[bp]-[A-Za-z0-9-]{20,}").unwrap()
    });
    for f in files {
        let p = wt.join(f);
        let Ok(meta) = p.symlink_metadata() else { continue };
        if meta.is_symlink() {
            if std::fs::read_link(&p).is_ok_and(|l| leaves(f, &l)) {
                return Some(format!("`{f}` is a symlink that points outside the repository. Remove it or point it at a file inside."));
            }
            continue;
        }
        if meta.len() > 20_000_000 {
            return Some(format!(
                "`{f}` is {} MB. Build output and large data do not belong in the repository; remove it or add it to .gitignore.",
                meta.len() / 1_000_000
            ));
        }
        if std::fs::read(&p).is_ok_and(|b| KEYS.is_match(&b)) {
            return Some(format!("`{f}` contains what looks like a real credential. Remove it."));
        }
    }
    None
}

fn link(p: &Project, wt: &Path) -> Result<()> {
    for l in &p.links {
        let (src, dst) = (Path::new(&p.path).join(l), wt.join(l));
        if src.exists() && dst.symlink_metadata().is_err() {
            if let Some(d) = dst.parent() {
                std::fs::create_dir_all(d)?;
            }
            std::os::unix::fs::symlink(src, dst)?;
        }
    }
    Ok(())
}

fn copy_dir(src: &Path, dst: &Path) -> Result<()> {
    std::fs::create_dir_all(dst)?;
    for e in std::fs::read_dir(src)? {
        let e = e?;
        let to = dst.join(e.file_name());
        let ft = e.file_type()?;
        if ft.is_dir() {
            copy_dir(&e.path(), &to)?;
        } else if ft.is_file() {
            std::fs::copy(e.path(), to)?;
        }
    }
    Ok(())
}

/// Kernel start time of a process, to tell it from a later one with the same id.
pub fn process_start(pid: u32) -> Option<u64> {
    let s = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    s.rsplit_once(')')?.1.split_whitespace().nth(19)?.parse().ok()
}

/// Version of a CLI, or None when it is missing. Editors install stand-ins that
/// exist but only print where to get the real thing, so the output must look right.
pub async fn version(cmd: &str) -> Option<String> {
    let mut c = tokio::process::Command::new(cmd);
    c.arg("--version").stdin(std::process::Stdio::null()).kill_on_drop(true);
    let o = tokio::time::timeout(Duration::from_secs(20), c.output()).await.ok()?.ok()?;
    if !o.status.success() {
        return None;
    }
    static V: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"\d+\.\d+(\.\d+)?\S*").unwrap());
    V.find(&String::from_utf8_lossy(&o.stdout)).map(|m| m.as_str().trim_end_matches('.').to_string())
}

async fn agy_usage(cmd: &str) -> Option<Vec<QuotaWindow>> {
    let mut c = tokio::process::Command::new(cmd);
    c.arg("usage").stdin(std::process::Stdio::null()).kill_on_drop(true);
    let o = tokio::time::timeout(Duration::from_secs(30), c.output()).await.ok()?.ok()?;
    let w = parse_agy_usage(&String::from_utf8_lossy(&o.stdout));
    (!w.is_empty()).then_some(w)
}
fn parse_agy_usage(s: &str) -> Vec<QuotaWindow> {
    s.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            let left: f64 = f.get(2)?.trim().trim_end_matches('%').parse().ok()?;
            let name = match f[1].to_lowercase() {
                n if n.contains("week") => "seven_day",
                n if n.contains("five") => "five_hour",
                _ => return None,
            };
            Some(QuotaWindow { name: name.into(), used_percent: 100.0 - left, resets: f.get(3).and_then(|t| t.trim().parse().ok()) })
        })
        .collect()
}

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
        assert_eq!(slug("Thêm đăng nhập!"), "th-m-ng-nh-p");
        assert_eq!(slug("***"), "work");
    }
    #[test]
    fn credentials_do_not_reach_agents() {
        for k in ["ANTHROPIC_API_KEY", "ANTHROPIC_BASE_URL", "GH_TOKEN", "CLAUDE_CODE_SESSION_ID", "MY_SECRET", "SSH_AUTH_SOCK", "ROLICA_HOME"] {
            assert!(is_secret_env(k), "{k}");
        }
        for k in ["PATH", "HOME", "LANG", "JAVA_HOME"] {
            assert!(!is_secret_env(k), "{k}");
        }
    }
    #[test]
    fn agy_usage_lines() {
        let w = parse_agy_usage(
            "Gemini Models\tWeekly Limit Remaining\t56%\t2026-12-27T07:19:37Z\nGemini Models\tFive Hour Limit Remaining\t100%\t2026-12-22T19:59:24Z\n",
        );
        assert_eq!(w.len(), 2);
        assert_eq!(w[0].used_percent, 44.0);
        assert!(w[0].resets.is_some());
    }
    #[test]
    fn links_out_of_the_repository() {
        for (f, t) in [("a", "/etc/passwd"), ("a", "../x"), ("d/a", "../../x"), ("d/a", "../b/../../x")] {
            assert!(leaves(f, Path::new(t)), "{f} -> {t}");
        }
        for (f, t) in [("a", "b"), ("d/a", "../b"), ("d/e/a", "./../../b/c")] {
            assert!(!leaves(f, Path::new(t)), "{f} -> {t}");
        }
    }
    #[test]
    fn areas() {
        assert!(under("docs/a.md", "docs/") && under("docs/a.md", "docs") && under("README.md", "README.md"));
        assert!(!under("docs.rs", "docs") && !under("docs2/a", "docs/"));
    }
    #[test]
    fn risky_files() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("k"), format!("x ghp_{} y", "a".repeat(36))).unwrap();
        std::fs::write(d.path().join("ok"), "ghp_short").unwrap();
        assert!(risky(d.path(), &["ok".into()]).is_none());
        assert!(risky(d.path(), &["k".into()]).is_some());
    }
}
