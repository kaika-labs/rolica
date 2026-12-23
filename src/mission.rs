//! Missions from plan to merge.
use crate::{
    checks::{self, Change},
    config::Access,
    context,
    engine::{Engine, authors, slug},
    harness::clip,
    model::*,
    prompts,
};
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone, Debug, Deserialize)]
pub struct TaskSpec {
    pub key: String,
    pub title: String,
    pub role: String,
    pub brief: String,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub acceptance: Vec<String>,
}

const KEEPER: &str = "context-keeper";

impl Engine {
    pub fn project(&self, id: &str) -> Result<Project> {
        self.db.get(id)
    }

    pub async fn add_project(&self, path: &Path) -> Result<Project> {
        let (root, branch) = crate::git::discover(path).await?;
        let root = root.canonicalize()?;
        ensure!(!root.starts_with(&self.paths.data), "đây là bản làm việc của chính Rolica");
        let path = root.to_string_lossy().into_owned();
        if let Some(p) = self.db.list::<Project>("", "")?.into_iter().find(|p| p.path == path) {
            return self.db.update::<Project>(&p.id, |p| p.archived = false);
        }
        let p = Project {
            id: new_id("prj"),
            name: root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "project".into()),
            path,
            base_branch: branch,
            created: now(),
            checks: vec![],
            setup: vec![],
            links: vec![],
            leader: LeaderMode::Builtin,
            leader_seen: None,
            leader_session: None,
            leader_note: String::new(),
            archived: false,
        };
        self.db.put(&p)?;
        Ok(p)
    }

    /// Check a set of tasks as a whole and say precisely what is wrong.
    fn validate(&self, specs: &[TaskSpec], existing: &[Task]) -> Result<Vec<(Access, bool)>> {
        ensure!(!specs.is_empty(), "the plan has no tasks");
        ensure!(specs.len() + existing.len() <= 60, "too many tasks for one mission (at most 60)");
        let mut keys: HashSet<&str> = existing.iter().map(|t| t.key.as_str()).collect();
        let mut kinds = vec![];
        for s in specs {
            ensure!(crate::roles::valid_name(&s.key), "task key \"{}\": use a-z, 0-9 and dashes, 2 to 40 characters", s.key);
            ensure!(keys.insert(&s.key), "task key \"{}\" is used twice", s.key);
            ensure!(!s.title.trim().is_empty(), "task {} needs a title", s.key);
            ensure!(s.brief.trim().len() >= 40, "the brief of {} is too short to work from on its own", s.key);
            ensure!(!matches!(s.role.as_str(), "leader" | KEEPER), "role {} cannot be assigned to a task", s.role);
            let r = self.roles.get(&s.role).with_context(|| format!("task {}", s.key))?;
            kinds.push((r.access, r.gate));
        }
        for s in specs {
            for d in &s.depends_on {
                ensure!(keys.contains(d.as_str()), "task {} depends on unknown task {d}", s.key);
            }
        }
        let deps: HashMap<&str, &[String]> = existing
            .iter()
            .map(|t| (t.key.as_str(), t.depends_on.as_slice()))
            .chain(specs.iter().map(|s| (s.key.as_str(), s.depends_on.as_slice())))
            .collect();
        let mut done: HashSet<&str> = HashSet::new();
        while done.len() < deps.len() {
            let before = done.len();
            for (k, d) in &deps {
                if d.iter().all(|x| done.contains(x.as_str())) {
                    done.insert(k);
                }
            }
            if done.len() == before {
                let mut stuck: Vec<&str> = deps.keys().filter(|k| !done.contains(*k)).copied().collect();
                stuck.sort();
                bail!("these tasks depend on each other in a circle: {}", stuck.join(", "));
            }
        }
        // Everything that writes must be judged by somebody else afterwards.
        let gate: HashSet<&str> = specs.iter().zip(&kinds).filter(|(_, k)| k.1).map(|(s, _)| s.key.as_str()).collect();
        for (s, k) in specs.iter().zip(&kinds) {
            if k.0 != Access::Write {
                continue;
            }
            let mut after: HashSet<&str> = HashSet::from([s.key.as_str()]);
            loop {
                let n = after.len();
                for (k, d) in &deps {
                    if d.iter().any(|x| after.contains(x.as_str())) {
                        after.insert(k);
                    }
                }
                if after.len() == n {
                    break;
                }
            }
            ensure!(
                after.iter().any(|k| gate.contains(k)),
                "nothing checks the work of {}: add a gate task (qa, tqa or verifier) that depends on it",
                s.key
            );
        }
        Ok(kinds)
    }

    fn make_task(&self, m: &Mission, s: TaskSpec, kind: (Access, bool)) -> Task {
        Task {
            id: new_id("tsk"),
            project: m.project.clone(),
            mission: m.id.clone(),
            key: s.key,
            title: s.title.trim().into(),
            role: s.role,
            brief: s.brief,
            depends_on: s.depends_on,
            files: s.files,
            acceptance: s.acceptance,
            access: kind.0,
            gate: kind.1,
            status: TaskStatus::Pending,
            attempts: 0,
            rounds: 0,
            worktree: String::new(),
            branch: String::new(),
            commit: String::new(),
            report: None,
            learned: vec![],
            feedback: vec![],
            handoff: String::new(),
            waiting: String::new(),
            not_before: None,
            last_harness: String::new(),
            merge_rev: String::new(),
            sync: false,
            doubts: String::new(),
            committed: false,
            created: now(),
            started: None,
            finished: None,
        }
    }

    pub async fn propose_plan(&self, p: &Project, mission: Option<&str>, title: &str, goal: &str, specs: Vec<TaskSpec>) -> Result<Mission> {
        ensure!(!title.trim().is_empty() && goal.trim().len() >= 20, "give the mission a title and a goal that states what the user asked for");
        let kinds = self.validate(&specs, &[])?;
        let base = self.mission_repo(p).head(&format!("refs/heads/{}", p.base_branch)).await?;
        // Approving and scheduling wait until the new plan is complete.
        let _g = self.decide.lock().unwrap_or_else(|e| e.into_inner());
        let m = match mission {
            Some(id) => {
                let m = self.db.get::<Mission>(id)?;
                ensure!(m.project == p.id, "that mission belongs to another project");
                ensure!(
                    m.status == MissionStatus::AwaitingApproval,
                    "that plan was already decided; use add_tasks for a running mission or propose a new one"
                );
                for t in self.db.list::<Task>(&p.id, id)? {
                    self.db.delete::<Task>(&t.id)?;
                }
                self.db.update::<Mission>(id, |m| {
                    m.title = title.trim().into();
                    m.goal = goal.trim().into();
                    m.plan_version += 1;
                    m.base_commit = base;
                    m.updated = now();
                })?
            }
            None => {
                let id = new_id("mis");
                let n = self.db.next(&format!("mission:{}", p.id))?;
                let branch = format!("rolica/{n}-{}", slug(title));
                let m = Mission {
                    worktree: self.paths.worktrees().join(format!("{}-{id}", slug(&p.name))).to_string_lossy().into_owned(),
                    id,
                    project: p.id.clone(),
                    title: title.trim().into(),
                    goal: goal.trim().into(),
                    status: MissionStatus::AwaitingApproval,
                    paused: false,
                    plan_version: 1,
                    approved_version: 0,
                    branch,
                    base_commit: base,
                    created: now(),
                    updated: now(),
                    finished: None,
                    extra_tasks: 0,
                    summary: String::new(),
                    how_to_test: String::new(),
                    checks: vec![],
                    review_commit: String::new(),
                    merge_commit: String::new(),
                    wrap_ready: None,
                    resubmit: false,
                    changes_requested: false,
                    broken_before: vec![],
                    old_failures: Default::default(),
                    note: String::new(),
                };
                self.db.put(&m)?;
                m
            }
        };
        for (s, k) in specs.into_iter().zip(kinds) {
            self.db.put(&self.make_task(&m, s, k))?;
        }
        self.say(&p.id, &m.id, "leader", "plan", &m.title, json!({"mission":m.id,"version":m.plan_version}))?;
        Ok(m)
    }

    pub async fn approve_plan(&self, id: &str, version: u32) -> Result<()> {
        let m = self.db.get::<Mission>(id)?;
        let p = self.project(&m.project)?;
        ensure!(m.status == MissionStatus::AwaitingApproval, "kế hoạch này đã được quyết định");
        ensure!(m.plan_version == version, "leader vừa sửa kế hoạch; hãy xem lại bản mới");
        let repo = self.mission_repo(&p);
        let lock = self.repo_lock(&p.id);
        let _g = lock.lock().await;
        ensure!(self.db.get::<Mission>(id)?.status == MissionStatus::AwaitingApproval, "kế hoạch này đã được quyết định");
        let base = repo.head(&format!("refs/heads/{}", p.base_branch)).await?;
        repo.add_worktree(Path::new(&m.worktree), &m.branch, &base).await?;
        let mut stale = false;
        let _d = self.decide.lock().unwrap_or_else(|e| e.into_inner());
        self.db.update::<Mission>(id, |m| {
            stale = m.status != MissionStatus::AwaitingApproval || m.plan_version != version;
            if !stale {
                m.status = MissionStatus::Running;
                m.approved_version = version;
                m.base_commit = base;
                m.updated = now();
            }
        })?;
        ensure!(!stale, "leader vừa sửa kế hoạch; hãy xem lại bản mới");
        self.say(&p.id, id, "system", "notice", &format!("Bạn đã duyệt \"{}\". Đội bắt đầu làm.", m.title), Value::Null)?;
        self.poke();
        Ok(())
    }

    /// The user wants a different plan, or none.
    pub fn reject_plan(&self, id: &str, version: Option<u64>, reason: &str) -> Result<()> {
        let _g = self.decide.lock().unwrap_or_else(|e| e.into_inner());
        let m = self.db.get::<Mission>(id)?;
        ensure!(m.status == MissionStatus::AwaitingApproval, "kế hoạch này đã được quyết định");
        ensure!(version.is_none_or(|v| v == m.plan_version as u64), "leader vừa sửa kế hoạch; hãy xem lại bản mới");
        let reason = reason.trim();
        if reason.is_empty() {
            self.db.update::<Mission>(id, |m| {
                m.status = MissionStatus::Rejected;
                m.finished = Some(now());
            })?;
            return self.say(&m.project, id, "system", "notice", &format!("Bạn đã bỏ kế hoạch \"{}\".", m.title), Value::Null);
        }
        self.say(&m.project, id, "user", "text", reason, Value::Null)?;
        self.tell_leader(&m.project, id, format!("The user wants changes to the plan \"{}\" (mission_id {id}) before approving it:\n{reason}\nRevise it with propose_plan and the same mission_id.", m.title))
    }

    pub fn add_tasks(&self, p: &Project, id: &str, specs: Vec<TaskSpec>) -> Result<Vec<String>> {
        let _g = self.decide.lock().unwrap_or_else(|e| e.into_inner());
        let m = self.db.get::<Mission>(id)?;
        ensure!(m.project == p.id, "that mission belongs to another project");
        ensure!(
            matches!(m.status, MissionStatus::Running | MissionStatus::WrappingUp | MissionStatus::InReview),
            "tasks can only be added to an approved, unfinished mission"
        );
        ensure!(m.wrap_ready.is_some() || m.status != MissionStatus::WrappingUp, "the final checks are running; wait for their result");
        let n = specs.len() as u32;
        ensure!(
            m.extra_tasks + n <= self.cfg.max_extra_tasks,
            "this would add more than {} tasks beyond the approved plan; propose a new mission so the user can decide",
            self.cfg.max_extra_tasks
        );
        let existing = self.db.list::<Task>(&p.id, id)?;
        let kinds = self.validate(&specs, &existing)?;
        let mut keys = vec![];
        for (s, k) in specs.into_iter().zip(kinds) {
            keys.push(s.key.clone());
            self.db.put(&Task { sync: true, ..self.make_task(&m, s, k) })?;
        }
        self.reopen(id, n)?;
        Ok(keys)
    }

    fn reopen(&self, id: &str, extra: u32) -> Result<()> {
        self.db.update::<Mission>(id, |m| {
            if !m.status.is_open() {
                return;
            }
            m.status = MissionStatus::Running;
            m.wrap_ready = None;
            m.checks.clear();
            m.resubmit = false;
            m.changes_requested = false;
            m.extra_tasks += extra;
            m.review_commit.clear();
            m.note.clear();
            m.updated = now();
        })?;
        self.poke();
        Ok(())
    }

    pub fn task_by_key(&self, p: &Project, mission: &str, key: &str) -> Result<Task> {
        self.db
            .list::<Task>(&p.id, mission)?
            .into_iter()
            .find(|t| t.key == key || t.id == key)
            .with_context(|| format!("no task {key} in that mission"))
    }

    pub fn retry_task(&self, t: &Task, guidance: &str) -> Result<()> {
        let _g = self.decide.lock().unwrap_or_else(|e| e.into_inner());
        let m = self.db.get::<Mission>(&t.mission)?;
        ensure!(m.status.is_open() && m.approved_version > 0 && m.status != MissionStatus::Merging, "that mission is not active");
        ensure!(m.wrap_ready.is_some() || m.status != MissionStatus::WrappingUp, "the final checks are running; wait for their result");
        ensure!(!matches!(t.status, TaskStatus::Running | TaskStatus::Integrating), "the task is running; use message_task");
        ensure!(!self.live.lock().unwrap().values().any(|l| l.task == t.id), "its last run is still ending; try again in a few seconds");
        self.db.update::<Task>(&t.id, |t| {
            t.status = TaskStatus::Pending;
            t.attempts = 0;
            t.sync = true;
            t.rounds = 0;
            t.not_before = None;
            t.waiting.clear();
            t.finished = None;
            if !guidance.trim().is_empty() {
                t.feedback.push(format!("**From the leader:** {}", guidance.trim()));
            }
        })?;
        // A changed version needs a new verdict.
        if t.access == Access::Write {
            let tasks = self.db.list::<Task>(&t.project, &t.mission)?;
            let by_key: HashMap<&str, &Task> = tasks.iter().map(|t| (t.key.as_str(), t)).collect();
            for g in tasks.iter().filter(|g| g.gate && matches!(g.status, TaskStatus::Done | TaskStatus::Blocked)) {
                if authors(g, &by_key).iter().any(|a| a.id == t.id) {
                    self.db.update::<Task>(&g.id, |g| {
                        g.status = TaskStatus::Pending;
                        g.finished = None;
                        g.rounds = 1;
                        g.waiting.clear();
                    })?;
                }
            }
        }
        if m.status != MissionStatus::Running {
            self.reopen(&m.id, 0)?;
        }
        self.poke();
        Ok(())
    }

    pub fn cancel_task(&self, t: &Task, reason: &str) -> Result<()> {
        let _g = self.decide.lock().unwrap_or_else(|e| e.into_inner());
        let mut done = false;
        self.db.update::<Task>(&t.id, |t| {
            done = t.status == TaskStatus::Done;
            if !done {
                t.status = TaskStatus::Cancelled;
                t.waiting = reason.into();
                t.finished = Some(now());
            }
        })?;
        ensure!(!done, "the task is already done");
        self.stop_runs(|l| l.task == t.id);
        self.kill_checks(|l| l.task == t.id);
        self.poke();
        Ok(())
    }

    pub fn message_task(&self, t: &Task, text: &str) -> Result<&'static str> {
        if t.status == TaskStatus::Running
            && let Some(l) = self.live.lock().unwrap().values().find(|l| l.task == t.id)
        {
            let _ = l.ctl.send(crate::harness::Ctl::Say(format!("Message from the leader:\n{text}")));
            return Ok("The agent will read this when its current turn ends.");
        }
        ensure!(t.status == TaskStatus::Pending, "the task is not waiting or running; use retry_task");
        self.db.update::<Task>(&t.id, |t| t.brief.push_str(&format!("\n\n**Update from the leader:** {text}")))?;
        Ok("Added to the brief.")
    }

    // ---- finishing ----------------------------------------------------------

    pub(crate) fn tasks_finished(&self, m: &Mission, tasks: &[Task]) -> Result<()> {
        let since = tasks.iter().filter(|t| t.role == KEEPER).map(|t| t.created).max();
        let mut learned = String::new();
        for t in tasks.iter().filter(|t| t.role != KEEPER && (since.is_none() || t.finished > since)) {
            for l in &t.learned {
                learned.push_str(&format!(
                    "- {}{}{} (from {})\n",
                    l.note,
                    if l.evidence.is_empty() { String::new() } else { format!(" Evidence: {}.", l.evidence) },
                    if l.files.is_empty() { String::new() } else { format!(" Files: {}.", l.files.join(", ")) },
                    t.role
                ));
            }
        }
        if !learned.is_empty() && self.roles.get(KEEPER).is_ok() {
            let brief = format!(
                "Update the project context in `.rolica/context/` from what the team learned in this mission. Check each point against the code first.\n\n{}",
                clip(&learned, 20_000)
            );
            return self.add_keeper(m, tasks, brief);
        }
        self.db.update::<Mission>(&m.id, |m| {
            m.status = MissionStatus::WrappingUp;
            m.wrap_ready = None;
            m.updated = now();
        })?;
        self.poke();
        Ok(())
    }

    fn add_keeper(&self, m: &Mission, tasks: &[Task], brief: String) -> Result<()> {
        let n = (1..).find(|n| !tasks.iter().any(|t| t.key == format!("context-{n}"))).unwrap_or(0);
        let spec = TaskSpec {
            key: format!("context-{n}"),
            title: "Cập nhật ngữ cảnh dự án".into(),
            role: KEEPER.into(),
            brief,
            depends_on: tasks.iter().filter(|t| t.status == TaskStatus::Done).map(|t| t.key.clone()).collect(),
            files: vec![".rolica/context/".into()],
            acceptance: vec![],
        };
        self.db.put(&self.make_task(m, spec, (Access::Write, false)))
    }

    /// Notes that this mission's work has made out of date, unless a keeper already looked at that work.
    async fn outdated_notes(&self, p: &Project, m: &Mission, head: &str) -> Result<Option<(Vec<Task>, String)>> {
        let tasks = self.db.list::<Task>(&p.id, &m.id)?;
        let kept = tasks.iter().filter(|t| t.role == KEEPER).map(|t| t.created).max();
        let worked = tasks.iter().any(|t| t.role != KEEPER && !t.commit.is_empty() && (kept.is_none() || t.finished > kept));
        if m.resubmit || !worked || self.roles.get(KEEPER).is_err() {
            return Ok(None);
        }
        let stale: Vec<String> = context::load(&self.mission_repo(p), head)
            .await?
            .iter()
            .filter(|n| !n.stale.is_empty())
            .map(|n| format!("- `{}`: {} changed since it was checked", n.file, n.stale.join(", ")))
            .collect();
        Ok((!stale.is_empty()).then(|| {
            (tasks, format!("Update the project context in `.rolica/context/`. The code behind these notes changed. Check each note against the code and correct what is no longer true; leave a note alone when it still holds.\n\n{}", stale.join("\n")))
        }))
    }

    pub(crate) fn tick_wrap_up(self: &Arc<Self>, p: &Project, m: &Mission) -> Result<()> {
        let Some(ready) = m.wrap_ready else {
            if self.wrapping.lock().unwrap().insert(m.id.clone()) {
                let (me, p, m) = (self.clone(), p.clone(), m.clone());
                tokio::spawn(async move {
                    if let Err(e) = me.wrap_up(&p, &m).await {
                        tracing::error!("wrap up {}: {e:#}", m.id);
                        let mut current = false;
                        let _ = me.db.update::<Mission>(&m.id, |m| {
                            current = m.status == MissionStatus::WrappingUp;
                            if current {
                                // Counts as a failed check, so nobody takes the result for tested.
                                let output = clip(&format!("{e:#}"), 800);
                                m.checks = vec![CheckResult {
                                    command: "gộp và kiểm tra lần cuối".into(),
                                    ok: false,
                                    output,
                                    seconds: 0.0,
                                    failures: Default::default(),
                                    new: vec![],
                                    unclear: false,
                                }];
                                m.wrap_ready = Some(now());
                                m.resubmit = false;
                            }
                        });
                        if current {
                            let _ = me.tell_leader(&p.id, &m.id, format!("Finishing mission \"{}\" (mission_id {}) ran into a problem, so the combined result is untested: {e:#}\nUse retry_task or add_tasks to go on; the final checks run again afterwards.", m.title, m.id));
                        }
                    }
                    me.wrapping.lock().unwrap().remove(&m.id);
                    me.poke();
                });
            }
            return Ok(());
        };
        // The leader normally submits. Finished work must not wait on a leader that forgot or cannot run.
        let waited = now().duration_since(ready).as_mins();
        let heard = !self.db.list::<Inbox>(&p.id, "")?.iter().any(|i| i.mission == m.id || i.mission.is_empty());
        let busy = self.live.lock().unwrap().values().any(|l| l.project == p.id && l.task.is_empty());
        let builtin = p.leader == LeaderMode::Builtin;
        if m.checks.iter().all(|c| c.ok)
            && ((builtin && heard && !busy && waited >= 1) || waited >= 15)
            && self.wrapping.lock().unwrap().insert(m.id.clone())
        {
            let me = self.clone();
            let id = m.id.clone();
            tokio::spawn(async move {
                let text = me.auto_summary(&id).unwrap_or_default();
                if let Err(e) = me.submit(&id, &text, "").await {
                    tracing::warn!("submit {id}: {e:#}");
                }
                me.wrapping.lock().unwrap().remove(&id);
            });
        }
        Ok(())
    }

    fn auto_summary(&self, id: &str) -> Result<String> {
        let m = self.db.get::<Mission>(id)?;
        let mut s = String::new();
        for t in self.db.list::<Task>(&m.project, id)?.iter().filter(|t| t.role != KEEPER) {
            if let Some(r) = &t.report {
                s.push_str(&format!("**{}**: {}\n\n", t.title, clip(&r.summary, 700)));
            }
        }
        if s.is_empty() {
            s = "Không có việc nào trong nhiệm vụ này được hoàn thành.".into();
        }
        Ok(s)
    }

    /// Bring the base branch in and run the project's checks on the result.
    async fn wrap_up(&self, p: &Project, m: &Mission) -> Result<()> {
        let repo = self.mission_repo(p);
        let wt = PathBuf::from(&m.worktree);
        let base = repo.head(&format!("refs/heads/{}", p.base_branch)).await?;
        {
            let lock = self.repo_lock(&p.id);
            let _g = lock.lock().await;
            if self.db.get::<Mission>(&m.id)?.status != MissionStatus::WrappingUp {
                return Ok(()); // cancelled meanwhile
            }
            let head = repo.wt_head(&wt).await?;
            if !repo.is_ancestor(&base, &head).await? {
                let files = repo.merge_into(&wt, &base, &format!("Merge {} into the mission", p.base_branch), false).await?;
                if !files.is_empty() {
                    let _d = self.decide.lock().unwrap_or_else(|e| e.into_inner());
                    if self.db.get::<Mission>(&m.id)?.status != MissionStatus::WrappingUp {
                        return Ok(()); // cancelled meanwhile
                    }
                    let tasks = self.db.list::<Task>(&p.id, &m.id)?;
                    let n = (1..).find(|n| !tasks.iter().any(|t| t.key.starts_with(&format!("sync-{n}")))).unwrap_or(0);
                    let spec = |key: String, title: &str, role: &str, brief: String, deps: Vec<String>| TaskSpec {
                        key,
                        title: title.into(),
                        role: role.into(),
                        brief,
                        depends_on: deps,
                        files: vec![],
                        acceptance: vec![],
                    };
                    let fix = format!("sync-{n}");
                    let mut t = self.make_task(m, spec(fix.clone(), "Gộp thay đổi mới từ nhánh chính", "dev", format!("The branch `{}` changed while this mission ran, and merging it conflicts in: {}. The merge is already started in your working directory. Resolve it so that both sides keep their purpose.", p.base_branch, files.join(", ")), vec![]), (Access::Write, false));
                    t.merge_rev = base;
                    self.db.put(&t)?;
                    let g = self.make_task(m, spec(format!("{fix}-check"), "Kiểm tra lại sau khi gộp", "verifier", format!("Two lines of work were merged and conflicted in: {}. Confirm that the mission's behaviour and the changes from `{}` both still work.", files.join(", "), p.base_branch), vec![fix]), (Access::Verify, true));
                    self.db.put(&g)?;
                    return self.reopen(&m.id, 0);
                }
            }
        }
        let head = repo.wt_head(&wt).await?;
        if let Some((tasks, brief)) = self.outdated_notes(p, m, &head).await? {
            let _g = self.decide.lock().unwrap_or_else(|e| e.into_inner());
            if self.db.get::<Mission>(&m.id)?.status == MissionStatus::WrappingUp {
                self.add_keeper(m, &tasks, brief)?;
                self.reopen(&m.id, 0)?;
            }
            return Ok(());
        }
        let mut checks: Vec<CheckResult> = vec![];
        for c in &p.checks {
            for mut r in self
                .shell_all(p, &wt, std::slice::from_ref(c), &m.id, || {
                    self.db.find::<Mission>(&m.id).is_ok_and(|m| m.is_some_and(|m| m.status == MissionStatus::WrappingUp))
                })
                .await?
            {
                if let (false, Some(old)) = (r.ok, m.old_failures.get(&r.command)) {
                    (r.new, r.unclear) = match checks::compare(old, &r.failures) {
                        Change::Same => (vec![], false),
                        Change::Worse(new) => (new, false),
                        Change::Unclear(new) => (new, true),
                    };
                }
                checks.push(r);
            }
            if checks.last().is_some_and(|c| !c.ok && !m.broken_before.contains(&c.command)) {
                break;
            }
        }
        {
            let lock = self.repo_lock(&p.id);
            let _g = lock.lock().await;
            if self.db.get::<Mission>(&m.id)?.status != MissionStatus::WrappingUp {
                return Ok(()); // cancelled meanwhile
            }
            repo.reset(&wt, &head).await?;
        }
        let bad = checks.iter().filter(|c| !c.ok).max_by_key(|c| (!m.broken_before.contains(&c.command), !c.new.is_empty())).cloned();
        let mut current = false;
        let m = self.db.update::<Mission>(&m.id, |m| {
            current = m.status == MissionStatus::WrappingUp;
            if current {
                m.base_commit = base;
                m.checks = checks;
                m.wrap_ready = Some(now());
                m.updated = now();
            }
        })?;
        if !current {
            return Ok(());
        }
        if let Some(c) = &bad
            && m.broken_before.contains(&c.command)
        {
            if !c.new.is_empty() {
                return self.tell_leader(&p.id, &m.id, format!("All tasks of \"{}\" (mission_id {}) are done. The project check `{}` was failing before the team started, but these failures were not there then:\n```\n{}\n```\nThe end of its output:\n```\n{}\n```\nFind out where they come from. If the team caused them, add a task that fixes them. If they were only hidden before, or came from the user's own commits, call submit_for_review and say so in the summary.", m.title, m.id, c.command, clip(&c.new.join("\n"), 3000), c.output));
            }
            return self.tell_leader(&p.id, &m.id, format!("All tasks of \"{}\" (mission_id {}) are done. The project check `{}` fails, but it was failing before the team changed anything{}:\n```\n{}\n```\nIf this mission is meant to fix that, add a task. Otherwise call submit_for_review and tell the user in the summary that this check was broken before.", m.title, m.id, c.command, if c.unclear { ". Its output names no failures, so whether they are the same could not be compared; see what the reviewers say about it" } else { ", and no new failure was seen" }, c.output));
        }
        if let Some(c) = bad {
            return self.tell_leader(&p.id, &m.id, format!("All tasks of \"{}\" (mission_id {}) are done, but the project check `{}` fails on the combined result:\n```\n{}\n```\nAdd a task that fixes it.", m.title, m.id, c.command, c.output));
        }
        if m.resubmit {
            return self.submit(&m.id, &m.summary.clone(), &m.how_to_test.clone()).await;
        }
        let checks = if p.checks.is_empty() { "The project has no checks configured." } else { "The project's checks pass on the combined result." };
        self.tell_leader(&p.id, &m.id, format!("All tasks of \"{}\" (mission_id {}) are done. {checks} Read the reports with mission_status, compare them with what the user asked for, then call submit_for_review, or add_tasks if something is missing.", m.title, m.id))
    }

    pub async fn submit(&self, id: &str, summary: &str, how: &str) -> Result<()> {
        let m = self.db.get::<Mission>(id)?;
        let p = self.project(&m.project)?;
        ensure!(matches!(m.status, MissionStatus::WrappingUp | MissionStatus::InReview), "the mission still has unfinished tasks");
        ensure!(m.wrap_ready.is_some(), "the final checks are still running; you will be told when they finish");
        ensure!(!summary.trim().is_empty(), "the summary is empty");
        let head = self.mission_repo(&p).wt_head(Path::new(&m.worktree)).await?;
        let (mut first, mut current) = (false, false);
        let was = m.updated;
        self.db.update::<Mission>(id, |m| {
            // Anything may have happened while Git was asked: new tasks, a cancel, a merge.
            current = matches!(m.status, MissionStatus::WrappingUp | MissionStatus::InReview) && m.wrap_ready.is_some() && m.updated == was;
            if !current {
                return;
            }
            first = m.status != MissionStatus::InReview;
            m.status = MissionStatus::InReview;
            m.review_commit = head;
            m.summary = summary.trim().into();
            m.how_to_test = how.trim().into();
            m.resubmit = false;
            m.changes_requested = false;
            m.note.clear();
            m.updated = now();
        })?;
        ensure!(current, "the mission changed in the meantime; look at mission_status");
        if first {
            self.say(&p.id, id, "leader", "review", summary.trim(), json!({"mission":id}))?;
        }
        Ok(())
    }

    pub fn request_changes(&self, id: &str, text: &str, comments: &[Value]) -> Result<()> {
        let _g = self.decide.lock().unwrap_or_else(|e| e.into_inner());
        let m = self.db.get::<Mission>(id)?;
        ensure!(m.status == MissionStatus::InReview, "nhiệm vụ này chưa ở bước review");
        let mut s = text.trim().to_string();
        for c in comments {
            s.push_str(&format!(
                "\n- `{}:{}` {}",
                c["file"].as_str().unwrap_or(""),
                c["line"].as_u64().unwrap_or(0),
                c["text"].as_str().unwrap_or("").trim()
            ));
        }
        let s = s.trim().to_string();
        ensure!(!s.is_empty(), "hãy viết điều bạn muốn sửa");
        let mut late = false;
        self.db.update::<Mission>(id, |m| {
            late = m.status != MissionStatus::InReview; // the merge button was pressed too
            if !late {
                m.changes_requested = true;
                m.extra_tasks = 0;
                m.updated = now();
            }
        })?;
        ensure!(!late, "nhiệm vụ này không còn ở bước review");
        self.say(&m.project, id, "user", "text", &s, json!({"review":id}))?;
        self.tell_leader(&m.project, id, format!("The user reviewed \"{}\" (mission_id {id}) and asks for changes:\n{s}\nUse retry_task or add_tasks on this mission. If a point needs an answer rather than work, answer it.", m.title))
    }

    /// Merge exactly the commit the user looked at.
    pub async fn merge(&self, id: &str, commit: &str) -> Result<String> {
        let m = self.db.get::<Mission>(id)?;
        let p = self.project(&m.project)?;
        ensure!(!self.disk_full(&p), "ổ đĩa sắp đầy; hãy dọn bớt rồi merge");
        let repo = self.mission_repo(&p);
        let lock = self.repo_lock(&p.id);
        let guard = lock.lock().await;
        let base = repo.head(&format!("refs/heads/{}", p.base_branch)).await?;
        let current = repo.is_ancestor(&base, commit).await?;
        // Rolica was stopped right after Git had merged, or the user merged the branch by hand.
        let already = repo.is_ancestor(commit, &base).await?;
        // From here on every way out sets another state.
        let mut ok = false;
        self.db.update::<Mission>(id, |m| {
            ok = m.status == MissionStatus::InReview && m.review_commit == commit;
            if ok {
                m.status = MissionStatus::Merging;
                m.note.clear();
            }
        })?;
        ensure!(ok, "nhiệm vụ đã thay đổi từ lúc bạn mở; hãy xem lại");
        if !current && !already {
            self.db.update::<Mission>(id, |m| {
                m.status = MissionStatus::WrappingUp;
                m.wrap_ready = None;
                m.resubmit = true;
                m.note = format!("Nhánh {} có commit mới. Rolica đang gộp và kiểm tra lại, bạn sẽ được duyệt lần nữa.", p.base_branch);
            })?;
            self.poke();
            return Ok("resync".into());
        }
        let msg = format!("{}\n\n{}\n", m.title, clip(&m.summary, 4000));
        let landed = if already { Ok(base) } else { repo.land(&p.base_branch, commit, &msg).await };
        match landed {
            Ok(c) => {
                self.db.update::<Mission>(id, |m| {
                    m.status = MissionStatus::Merged;
                    m.merge_commit = c.clone();
                    m.finished = Some(now());
                    m.updated = now();
                })?;
                drop(guard);
                self.say(&p.id, id, "system", "notice", &format!("Đã merge \"{}\" vào {} ({}).", m.title, p.base_branch, &c[..8]), Value::Null)?;
                self.offer_roles(&p, id)?;
                self.drop_questions(&m)?;
                if let Err(e) = self.drop_worktrees(&p, &m, false).await {
                    tracing::warn!("clean up {id}: {e:#}");
                }
                Ok(c)
            }
            Err(e) => {
                self.db.update::<Mission>(id, |m| {
                    m.status = MissionStatus::InReview;
                    m.note = clip(&format!("{e:#}"), 800);
                })?;
                Err(e)
            }
        }
    }

    /// Roles written for this mission proved themselves: ask whether to keep them.
    fn offer_roles(&self, p: &Project, mission: &str) -> Result<()> {
        let used: HashSet<String> = self.db.list::<Task>(&p.id, mission)?.into_iter().map(|t| t.role).collect();
        let open: Vec<Proposal> = self.db.list("", "")?;
        for name in used {
            let Ok(r) = self.roles.get(&name) else { continue };
            if r.status == "draft" && !open.iter().any(|o| o.status == "open" && o.kind == "promote_role" && o.title == name) {
                self.db.put(&Proposal {
                    id: new_id("prp"),
                    project: p.id.clone(),
                    kind: "promote_role".into(),
                    title: name,
                    body: r.render()?,
                    reason: "Vai trò này vừa giúp hoàn thành một nhiệm vụ.".into(),
                    status: "open".into(),
                    at: now(),
                })?;
            }
        }
        Ok(())
    }

    pub fn decide_proposal(&self, id: &str, accept: bool) -> Result<()> {
        let _g = self.decide.lock().unwrap_or_else(|e| e.into_inner());
        let p = self.db.get::<Proposal>(id)?;
        ensure!(p.status == "open", "đề xuất này đã được quyết định");
        if accept {
            match p.kind.as_str() {
                "promote_role" => self.roles.promote(&p.title)?,
                "update_role" => {
                    self.roles.save(crate::roles::Role::parse(&p.body)?, "library")?;
                }
                "app_context" => {
                    let mut s = self.app_context();
                    if !s.is_empty() && !s.ends_with('\n') {
                        s.push('\n');
                    }
                    s.push_str(&format!("- {}\n", p.body.trim().replace('\n', " ")));
                    crate::config::write_private(&self.paths.app_context(), s.as_bytes())?;
                }
                k => bail!("unknown proposal kind {k}"),
            }
        }
        self.db.update::<Proposal>(id, |p| p.status = if accept { "accepted" } else { "declined" }.into())?;
        self.db.publish(json!({"type":"roles"}));
        Ok(())
    }

    pub fn pause(&self, id: &str, paused: bool) -> Result<()> {
        self.db.update::<Mission>(id, |m| m.paused = paused)?;
        if paused {
            self.stop_runs(|l| l.mission == id && !l.task.is_empty());
        }
        self.poke();
        Ok(())
    }

    pub async fn cancel_mission(&self, id: &str) -> Result<()> {
        let m = self.db.get::<Mission>(id)?;
        ensure!(m.status.is_open() && m.status != MissionStatus::Merging, "nhiệm vụ này đã kết thúc");
        let p = self.project(&m.project)?;
        {
            let _g = self.decide.lock().unwrap_or_else(|e| e.into_inner());
            let mut late = false;
            self.db.update::<Mission>(id, |m| {
                late = !m.status.is_open() || m.status == MissionStatus::Merging;
                if !late {
                    m.status = MissionStatus::Cancelled;
                    m.finished = Some(now());
                }
            })?;
            ensure!(!late, "nhiệm vụ này đã kết thúc");
            for t in self.db.list::<Task>(&p.id, id)? {
                self.db.update::<Task>(&t.id, |t| {
                    if t.status != TaskStatus::Done {
                        t.status = TaskStatus::Cancelled;
                        t.waiting.clear();
                    }
                })?;
            }
        }
        for i in self.db.list::<Inbox>(&p.id, id)? {
            self.db.delete::<Inbox>(&i.id)?;
        }
        self.drop_questions(&m)?;
        self.stop_runs(|l| l.mission == id);
        self.kill_checks(|l| l.mission == id);
        let checks = format!("{id}-sh-");
        tokio::task::spawn_blocking(move || crate::harness::kill_tagged(&checks));
        for _ in 0..200 {
            if !self.live.lock().unwrap().values().any(|l| l.mission == id) && !self.wrapping.lock().unwrap().contains(id) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        let mut kept = false;
        if m.approved_version > 0 {
            // Integrated work stays on its branch, in case the user changes their mind.
            let repo = self.mission_repo(&p);
            kept = repo.head(&m.branch).await.is_ok_and(|h| h != m.base_commit);
            self.drop_worktrees(&p, &m, kept).await?;
        }
        let tail = if kept { format!(" Phần đã làm còn trên nhánh {}.", m.branch) } else { String::new() };
        self.say(&p.id, id, "system", "notice", &format!("Đã huỷ \"{}\".{tail}", m.title), Value::Null)
    }

    /// Questions about a mission that is over need no answer any more.
    fn drop_questions(&self, m: &Mission) -> Result<()> {
        for q in self.db.list::<Question>(&m.project, &m.id)?.iter().filter(|q| q.answer.is_none()) {
            self.db.update::<Question>(&q.id, |q| {
                q.answer.get_or_insert_with(|| "(không cần nữa, nhiệm vụ đã kết thúc)".into());
            })?;
        }
        Ok(())
    }

    pub fn answer(&self, id: &str, text: &str) -> Result<()> {
        let _g = self.decide.lock().unwrap_or_else(|e| e.into_inner());
        ensure!(!text.trim().is_empty(), "câu trả lời đang trống");
        let q = self.db.get::<Question>(id)?;
        ensure!(q.answer.is_none(), "câu hỏi này đã được trả lời");
        self.db.update::<Question>(id, |q| q.answer = Some(text.trim().into()))?;
        self.tell_leader(&q.project, &q.mission, format!("The user answered your question \"{}\":\n{}", q.question, text.trim()))
    }

    pub fn user_says(&self, project: &str, text: &str) -> Result<()> {
        ensure!(!text.trim().is_empty(), "tin nhắn đang trống");
        self.project(project)?;
        self.say(project, "", "user", "text", text.trim(), Value::Null)?;
        self.leader_retry.lock().unwrap().remove(project);
        self.tell_leader(project, "", format!("Message from the user:\n{}", text.trim()))
    }

    /// Everything about a mission a leader needs, in one text.
    pub fn describe(&self, m: &Mission) -> Result<String> {
        let mut s = format!(
            "# {} (mission_id {})\nStatus: {}{}\nGoal: {}\n",
            m.title,
            m.id,
            word(&m.status),
            if m.paused { ", paused by the user" } else { "" },
            m.goal
        );
        if m.changes_requested {
            s.push_str("The user asked for changes in review.\n");
        }
        if !m.note.is_empty() {
            s.push_str(&format!("Note: {}\n", m.note));
        }
        for c in &m.checks {
            s.push_str(&format!("Check `{}`: {}\n", c.command, if c.ok { "pass" } else { "FAIL" }));
        }
        for t in self.db.list::<Task>(&m.project, &m.id)? {
            s.push_str(&format!("\n## `{}` {} [{}] {}\n", t.key, t.title, t.role, word(&t.status)));
            if !t.depends_on.is_empty() {
                s.push_str(&format!("After: {}\n", t.depends_on.join(", ")));
            }
            if !t.waiting.is_empty() {
                s.push_str(&format!("{}\n", t.waiting));
            }
            if let Some(r) = &t.report {
                let v = r.verdict.map(|v| format!(" ({})", word(&v))).unwrap_or_default();
                s.push_str(&format!("Report{v}: {}\n", clip(&r.summary, 1500)));
                if !r.findings.is_empty() {
                    s.push_str(&clip(&prompts::findings(&t.title, r), 2500));
                }
            }
        }
        Ok(s)
    }
}

pub fn word<T: serde::Serialize>(v: &T) -> String {
    serde_json::to_value(v).ok().and_then(|v| v.as_str().map(|s| s.replace('_', " "))).unwrap_or_default()
}
