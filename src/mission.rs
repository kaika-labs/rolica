//! Missions from plan to merge.
use crate::{
    checks::{self, Change},
    config::Access,
    context,
    engine::{Engine, authors, slug},
    harness::clip,
    model::*,
    models::{EFFORTS, Level},
    os, prompts,
};
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone, Debug, Default, Deserialize)]
pub struct TaskSpec {
    pub key: String,
    pub title: String,
    /// The title in the user's language. `title` holds both from then on.
    #[serde(default)]
    pub title_local: String,
    pub role: String,
    pub brief: String,
    /// What it does, in the user's language, for the plan they approve.
    #[serde(default)]
    pub about_local: String,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub acceptance: Vec<String>,
    /// Name, id or folder of the project it works in; empty for the one the mission belongs to.
    #[serde(default)]
    pub project: String,
    #[serde(default)]
    pub reach: Vec<Reach>,
    #[serde(default)]
    pub cli: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub effort: String,
    #[serde(default)]
    pub difficulty: Option<Level>,
    /// The user wants nobody to check the result.
    #[serde(default)]
    pub unchecked: bool,
}

/// What the user changes about who does a task. What is `None` stays; an empty text leaves it to Rolica.
#[derive(Default)]
pub struct Who<'a> {
    pub role: Option<&'a str>,
    pub cli: Option<&'a str>,
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
    pub difficulty: Option<Level>,
    pub ultracode: Option<bool>,
}

/// What `validate` found out about a task.
struct Fit {
    access: Access,
    gate: bool,
    place: String,
    reach: Vec<Reach>,
    mcps: Vec<String>,
    plugins: Vec<String>,
    /// It writes and nobody judges it.
    unchecked: bool,
}

pub const KEEPER: &str = "context-keeper";

impl Engine {
    pub fn project(&self, id: &str) -> Result<Project> {
        self.db.get(id)
    }

    /// Take a folder in as a project. A Git repository stays one; any other folder gets a history kept by Rolica.
    pub async fn add_project(&self, path: &Path) -> Result<Project> {
        ensure!(path.is_dir(), tr!("there is no folder {0}", path.display()));
        let own = os::real(path)?;
        // Some keep their whole home folder in a repository; that is no reason to take in all of it.
        let repo = crate::git::around(path).await.filter(|r| os::real(r).is_ok_and(|r| r == own || self.may_use(&r).is_ok()));
        match repo {
            Some(_) => {
                let (root, branch) = crate::git::discover(path).await?;
                self.take_in(&os::real(&root)?, branch, Kind::Git).await
            }
            None => self.take_in(&own, crate::git::FOLDER_BRANCH.to_string(), Kind::Folder).await,
        }
    }

    async fn take_in(&self, root: &Path, branch: String, kind: Kind) -> Result<Project> {
        self.may_use(root)?;
        let path = root.to_string_lossy().into_owned();
        if let Some(p) = self.db.list::<Project>("", "")?.into_iter().find(|p| p.path == path) {
            return self.db.update::<Project>(&p.id, |p| p.archived = false);
        }
        let name = root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "project".into());
        self.register(new_id("prj"), name, path, branch, kind).await
    }

    /// Make a new folder, and a repository in it when asked for, and take it in.
    pub async fn create_project(&self, name: &str, parent: Option<&Path>, git: bool) -> Result<Project> {
        let name = name.trim();
        ensure!(!name.is_empty(), tr!("please give the project a name"));
        let folder: String = name.chars().map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '-' } else { c }).take(80).collect();
        let folder = folder.trim_matches([' ', '.']);
        ensure!(!folder.is_empty(), tr!("this name cannot be the name of a folder"));
        let parent = parent.map_or_else(|| self.home_folder(), Path::to_path_buf);
        std::fs::create_dir_all(&parent)?;
        let path = parent.join(folder);
        ensure!(!path.exists(), tr!("the folder {0} exists already; choose another name, or add that folder as a project", path.display()));
        self.may_use(&os::real(&parent)?.join(folder))?;
        std::fs::create_dir(&path)?;
        let p = if git {
            crate::git::create(&path, name).await?;
            self.add_project(&path).await?
        } else {
            // It is what was asked for, also where a repository lies around it.
            self.take_in(&os::real(&path)?, crate::git::FOLDER_BRANCH.to_string(), Kind::Folder).await?
        };
        self.db.update::<Project>(&p.id, |p| p.name = name.into())
    }

    pub fn home_folder(&self) -> PathBuf {
        self.at_home(&self.cfg.home_folder)
    }

    /// The place for work that belongs to no project. Needs Git, which may only be installed later.
    pub async fn ensure_desk(&self) -> Result<()> {
        let path = self.home_folder().join("Chung");
        std::fs::create_dir_all(&path)?;
        let path = os::real(&path)?.to_string_lossy().into_owned();
        match self.db.find::<Project>(DESK)? {
            Some(p) if p.path == path && self.repo(&p).root.join(".git").exists() => Ok(()),
            _ => self.register(DESK.into(), tr!("No project").into(), path, crate::git::FOLDER_BRANCH.into(), Kind::Desk).await.map(|_| ()),
        }
    }

    async fn register(&self, id: String, name: String, path: String, base_branch: String, kind: Kind) -> Result<Project> {
        let p = Project {
            id,
            name,
            path,
            kind,
            base_branch,
            created: now(),
            checks: vec![],
            setup: vec![],
            links: vec![],
            archived: false,
            pinned: false,
        };
        if kind != Kind::Git {
            let lock = self.repo_lock(&p.id);
            let _g = lock.lock().await;
            self.repo(&p).open_folder().await?;
        }
        self.db.put(&p)?;
        Ok(p)
    }

    /// Refuse folders that are more than somebody's work: whole disks, the system, secrets, Rolica itself.
    pub fn may_use(&self, path: &Path) -> Result<()> {
        let mut private = vec![self.paths.data.clone(), self.paths.config.clone()];
        private.extend(self.cfg.hidden_paths.iter().map(|h| self.at_home(h)));
        private.extend(self.cfg.harness.values().flat_map(|h| h.state_dirs.iter().map(|d| self.at_home(d))));
        let home = os::real(&self.paths.home).unwrap_or_else(|_| self.paths.home.clone());
        ensure!(path.parent().is_some() && !home.starts_with(path), tr!("{0} is too wide; choose a folder inside it", path.display()));
        for d in private.iter().filter_map(|d| os::real(d).ok()) {
            ensure!(
                !path.starts_with(&d) && !d.starts_with(path),
                tr!("{0} holds private data of Rolica, of an AI assistant or passwords, so the team may not use it", path.display())
            );
        }
        let system: &[&str] = if cfg!(windows) {
            &["C:\\Windows", "C:\\Program Files", "C:\\Program Files (x86)", "C:\\ProgramData"]
        } else {
            &["/etc", "/usr", "/bin", "/sbin", "/lib", "/boot", "/dev", "/proc", "/sys", "/System", "/Library", "/Applications"]
        };
        ensure!(!system.iter().any(|s| path.starts_with(s)), tr!("{0} belongs to the operating system", path.display()));
        Ok(())
    }

    /// Find a project by id, name or folder. A folder that is none yet becomes one, out of the user's list.
    pub async fn place(&self, home: &Project, name: &str) -> Result<Project> {
        let name = name.trim();
        if name.is_empty() || name == home.id || name == home.name {
            return Ok(home.clone());
        }
        let all = self.db.list::<Project>("", "")?;
        let path = os::expand(name, &self.paths.home);
        let real = os::real(&path).ok().map(|p| p.to_string_lossy().into_owned());
        let hits: Vec<&Project> = all.iter().filter(|p| p.id == name || p.name == name || real.as_ref() == Some(&p.path)).collect();
        match hits.as_slice() {
            [p] => return Ok((*p).clone()),
            [] => {}
            _ => bail!("several projects are named {name}; use the id from list_projects"),
        }
        ensure!(path.is_absolute(), "no project named {name}; see list_projects, or give the absolute path of a folder");
        let p = self.add_project(&path).await?;
        match all.iter().any(|o| o.id == p.id) {
            true => Ok(p),
            false => self.db.update::<Project>(&p.id, |p| p.archived = true),
        }
    }

    /// Check a set of tasks as a whole and say precisely what is wrong.
    async fn validate(&self, home: &Project, specs: &[TaskSpec], existing: &[Task]) -> Result<Vec<Fit>> {
        ensure!(!specs.is_empty(), "the plan has no tasks");
        ensure!(specs.len() + existing.len() <= 60, "too many tasks for one mission (at most 60)");
        let mut keys: HashSet<&str> = existing.iter().map(|t| t.key.as_str()).collect();
        let mut kinds = vec![];
        for s in specs {
            ensure!(crate::roles::valid_name(&s.key), "task key \"{}\": use a-z, 0-9 and dashes, at most 40 characters", s.key);
            ensure!(keys.insert(&s.key), "task key \"{}\" is used twice", s.key);
            ensure!(!s.title.trim().is_empty(), "task {} needs a title", s.key);
            ensure!(s.brief.trim().len() >= 40, "the brief of {} is too short to work from on its own", s.key);
            ensure!(
                s.difficulty.is_some(),
                "task {} needs a `difficulty`: easy, normal, hard or hardest. It decides which model works on it and how hard it thinks",
                s.key
            );
            self.on_the_list(&s.cli, &s.model, &s.effort).with_context(|| format!("task {}", s.key))?;
            ensure!(!matches!(s.role.as_str(), "leader" | KEEPER), "role {} cannot be assigned to a task", s.role);
            let r = self.roles.get(&s.role).with_context(|| format!("task {}", s.key))?;
            let place = self.place(home, &s.project).await.with_context(|| format!("task {}", s.key))?;
            let reach = self.check_reach(&s.reach).with_context(|| format!("task {}", s.key))?;
            if !s.cli.is_empty() {
                let h = self.cfg.harness.get(&s.cli).with_context(|| format!("task {}: no CLI named {}", s.key, s.cli))?;
                ensure!(h.max_access >= self.possible(r.access), "task {}: {} may only {}", s.key, s.cli, word(&h.max_access));
            }
            ensure!(
                r.access != Access::Write || self.most_access().is_none_or(|a| a == Access::Write),
                "task {}: no CLI on this computer is allowed to change files, so nobody could do it. Plan tasks for reading roles, whose reports hold the result, or tell the user that this work needs another assistant, which they can add on the page AI accounts",
                s.key
            );
            kinds.push(Fit {
                access: self.possible(r.access),
                gate: r.gate,
                place: place.id,
                reach,
                mcps: r.mcps,
                plugins: r.plugins,
                unchecked: false,
            });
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
        let gate: HashSet<&str> = specs.iter().zip(&kinds).filter(|(_, k)| k.gate).map(|(s, _)| s.key.as_str()).collect();
        let mut unchecked = vec![];
        for (i, (s, k)) in specs.iter().zip(&kinds).enumerate() {
            if k.access != Access::Write {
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
            if !after.iter().any(|k| gate.contains(k)) {
                ensure!(
                    s.unchecked,
                    "nothing checks the work of {}: add a gate task (such as qa, reviewer or verifier) that depends on it, or set `unchecked` if the user said that nobody needs to check it",
                    s.key
                );
                unchecked.push(i);
            }
        }
        unchecked.into_iter().for_each(|i| kinds[i].unchecked = true);
        Ok(kinds)
    }

    /// Folders to work in directly, as the system names them.
    fn check_reach(&self, reach: &[Reach]) -> Result<Vec<Reach>> {
        let mut out = vec![];
        for r in reach {
            let path = os::expand(&r.path, &self.paths.home);
            ensure!(path.is_absolute(), "reach: {} is not an absolute path", r.path);
            let path = os::real(&path).with_context(|| format!("reach: {}", r.path))?;
            self.may_use(&path)?;
            out.push(Reach { path: path.to_string_lossy().into_owned(), write: r.write });
        }
        Ok(out)
    }

    fn make_task(&self, m: &Mission, s: TaskSpec, fit: Fit) -> Task {
        Task {
            id: new_id("tsk"),
            project: m.project.clone(),
            mission: m.id.clone(),
            key: s.key,
            title: s.title.trim().into(),
            role: s.role,
            place: fit.place,
            reach: fit.reach,
            cli: s.cli,
            model: s.model,
            effort: s.effort,
            ultracode: false,
            difficulty: s.difficulty,
            chosen: false,
            brief: s.brief,
            about: s.about_local,
            depends_on: s.depends_on,
            files: s.files,
            acceptance: s.acceptance,
            access: fit.access,
            gate: fit.gate,
            status: TaskStatus::Pending,
            attempts: 0,
            rounds: 0,
            worktree: String::new(),
            branch: String::new(),
            commit: String::new(),
            report: None,
            learned: vec![],
            lessons: vec![],
            feedback: vec![],
            handoff: String::new(),
            waiting: String::new(),
            reason: String::new(),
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

    /// What the plan asks the user for.
    fn asks(p: &Project, fits: &[Fit]) -> Grants {
        let mut g = Grants { projects: vec![p.id.clone()], ..Default::default() };
        for f in fits {
            if !g.projects.contains(&f.place) {
                g.projects.push(f.place.clone());
            }
            g.reach.extend(f.reach.iter().cloned());
            g.mcps.extend(f.mcps.iter().cloned());
            g.plugins.extend(f.plugins.iter().cloned());
            g.unchecked |= f.unchecked;
        }
        g.reach.sort();
        g.reach.dedup();
        for v in [&mut g.mcps, &mut g.plugins] {
            v.sort();
            v.dedup();
        }
        g
    }

    /// The part of a mission that happens in one project, before anything was done.
    async fn new_part(&self, id: &str, title: &str, project: &str) -> Result<Part> {
        let p = self.project(project)?;
        let base = {
            let lock = self.repo_lock(&p.id);
            let _g = lock.lock().await;
            self.repo(&p).base(&p.base_branch).await?
        };
        Ok(Part {
            branch: format!("rolica/{}-{}", self.db.next(&format!("mission:{}", p.id))?, slug(title)),
            worktree: self.paths.worktrees().join(format!("{}-{id}", slug(&p.name))).to_string_lossy().into_owned(),
            base_commit: base,
            project: p.id,
            ..Default::default()
        })
    }

    pub async fn propose_plan(
        &self,
        p: &Project,
        chat: &str,
        mission: Option<&str>,
        title: &str,
        goal: &str,
        specs: Vec<TaskSpec>,
    ) -> Result<Mission> {
        ensure!(!title.trim().is_empty() && goal.trim().len() >= 20, "give the mission a title and a goal that states what the user asked for");
        let kinds = self.validate(p, &specs, &[]).await?;
        let grants = Self::asks(p, &kinds);
        let id = mission.map_or_else(|| new_id("mis"), String::from);
        let mut parts = vec![];
        for place in &grants.projects {
            parts.push(self.new_part(&id, title, place).await?);
        }
        // Approving and scheduling wait until the new plan is complete.
        let _g = self.decide.lock().unwrap_or_else(|e| e.into_inner());
        ensure!(self.db.get::<Chat>(chat)?.archived.is_none(), "the user has put this conversation away");
        let m = match mission {
            Some(id) => {
                let m = self.db.get::<Mission>(id)?;
                ensure!(m.chat == chat, "that mission belongs to another conversation");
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
                    m.parts = parts;
                    m.grants = grants;
                    m.updated = now();
                })?
            }
            None => {
                // The leader says in few words what it is about, which is a better title than how it was asked for.
                if !self.db.list::<Mission>(&p.id, "")?.iter().any(|m| m.chat == chat) {
                    self.db.update::<Chat>(chat, |c| {
                        if !c.named {
                            c.title = title.trim().into();
                        }
                    })?;
                }
                let m = Mission {
                    id,
                    project: p.id.clone(),
                    chat: chat.into(),
                    title: title.trim().into(),
                    goal: goal.trim().into(),
                    status: MissionStatus::AwaitingApproval,
                    paused: false,
                    plan_version: 1,
                    approved_version: 0,
                    parts,
                    grants,
                    created: now(),
                    updated: now(),
                    finished: None,
                    extra_tasks: 0,
                    summary: String::new(),
                    how_to_test: String::new(),
                    checks: vec![],
                    review: String::new(),
                    undone: None,
                    wrap_ready: None,
                    resubmit: false,
                    changes_requested: false,
                    note: String::new(),
                };
                self.db.put(&m)?;
                m
            }
        };
        for (s, k) in specs.into_iter().zip(kinds) {
            self.db.put(&self.make_task(&m, s, k))?;
        }
        self.say(chat, &m.id, "leader", "plan", &m.title, json!({"mission":m.id,"version":m.plan_version}))?;
        self.tell_hooks("mission.proposed", &m);
        Ok(m)
    }

    fn tell_hooks(&self, event: &'static str, m: &Mission) {
        self.announce(event, &m.project, json!({"id":m.id,"chat":m.chat,"title":m.title,"goal":m.goal,"summary":m.summary}));
    }

    pub async fn approve_plan(&self, id: &str, version: u32) -> Result<()> {
        let m = self.db.get::<Mission>(id)?;
        ensure!(m.status == MissionStatus::AwaitingApproval, tr!("this plan has been decided already"));
        self.may_run()?;
        ensure!(m.plan_version == version, tr!("the leader has just changed the plan; please look at the new version"));
        let mut parts = m.parts.clone();
        for part in &mut parts {
            let p = self.project(&part.project)?;
            let repo = self.repo(&p);
            let lock = self.repo_lock(&p.id);
            let _g = lock.lock().await;
            ensure!(self.db.get::<Mission>(id)?.status == MissionStatus::AwaitingApproval, tr!("this plan has been decided already"));
            part.base_commit = repo.base(&p.base_branch).await?;
            repo.add_worktree(Path::new(&part.worktree), &part.branch, &part.base_commit).await?;
        }
        let mut stale = false;
        let _d = self.decide.lock().unwrap_or_else(|e| e.into_inner());
        self.db.update::<Mission>(id, |m| {
            stale = m.status != MissionStatus::AwaitingApproval || m.plan_version != version;
            if !stale {
                m.status = MissionStatus::Running;
                m.approved_version = version;
                m.parts = parts;
                m.updated = now();
            }
        })?;
        ensure!(!stale, tr!("the leader has just changed the plan; please look at the new version"));
        self.say(&m.chat, id, "system", "notice", &tr!("You approved \"{0}\". The team starts.", m.title), Value::Null)?;
        self.tell_hooks("mission.approved", &m);
        self.poke();
        Ok(())
    }

    /// The user wants a different plan, or none.
    pub fn reject_plan(&self, id: &str, version: Option<u64>, reason: &str) -> Result<()> {
        let _g = self.decide.lock().unwrap_or_else(|e| e.into_inner());
        let m = self.db.get::<Mission>(id)?;
        ensure!(m.status == MissionStatus::AwaitingApproval, tr!("this plan has been decided already"));
        ensure!(version.is_none_or(|v| v == m.plan_version as u64), tr!("the leader has just changed the plan; please look at the new version"));
        let reason = reason.trim();
        if reason.is_empty() {
            self.db.update::<Mission>(id, |m| {
                m.status = MissionStatus::Rejected;
                m.finished = Some(now());
            })?;
            return self.say(&m.chat, id, "system", "notice", &tr!("You turned down the plan \"{0}\".", m.title), Value::Null);
        }
        self.say(&m.chat, id, "user", "text", reason, Value::Null)?;
        self.tell_leader(&m.chat, id, format!("The user wants changes to the plan \"{}\" (mission_id {id}) before approving it:\n{reason}\nRevise it with propose_plan and the same mission_id.", m.title))
    }

    /// Choose who does a task: another role, CLI or model. Also possible while the plan waits.
    pub fn assign(&self, id: &str, key: &str, who: Who) -> Result<Task> {
        let Who { role, cli, model, effort, difficulty, ultracode } = who;
        let _g = self.decide.lock().unwrap_or_else(|e| e.into_inner());
        let m = self.db.get::<Mission>(id)?;
        ensure!(m.status.is_open() && m.status != MissionStatus::Merging, tr!("this mission is over"));
        let t = self
            .db
            .list::<Task>(&m.project, id)?
            .into_iter()
            .find(|t| t.key == key || t.id == key)
            .with_context(|| tr!("there is no task {0}", key))?;
        ensure!(!matches!(t.status, TaskStatus::Running | TaskStatus::Integrating | TaskStatus::Done), tr!("this task is running or done already"));
        let role = self.roles.get(role.unwrap_or(&t.role))?;
        ensure!(!matches!(role.name.as_str(), "leader" | KEEPER), tr!("a task cannot go to the role {0}", role.name));
        ensure!(
            (self.possible(role.access), role.gate) == (self.possible(t.access), t.gate),
            tr!("the role {0} may do more or less than this task allows", role.name)
        );
        if m.approved_version > 0 {
            let known = |role: &[String], had: &[String]| role.iter().all(|x| had.contains(x));
            ensure!(
                known(&role.mcps, &m.grants.mcps) && known(&role.plugins, &m.grants.plugins),
                tr!("the role {0} uses tools that are not in the plan you approved", role.name)
            );
        }
        let cli = cli.unwrap_or(&t.cli);
        if !cli.is_empty() {
            let h = self.cfg.harness.get(cli).with_context(|| tr!("there is no CLI called {0}", cli))?;
            ensure!(h.max_access >= t.access, tr!("{0} may not do this kind of task", cli));
        }
        // Another CLI knows nothing of the model that was chosen for this one, and another model may think differently.
        let same = cli == t.cli;
        let model = model.unwrap_or(if same { &t.model } else { "" }).trim();
        let effort = effort.unwrap_or(if same && !model.is_empty() == !t.model.is_empty() { &t.effort } else { "" }).trim();
        let ultracode = ultracode.unwrap_or(same && model == t.model && t.ultracode);
        if !cli.is_empty() {
            self.can_be_chosen(cli, model, effort, ultracode)?;
        } else {
            ensure!(!ultracode, tr!("only Claude Code has ultracode"));
            ensure!(
                model.is_empty() || self.cfg.harness.keys().any(|n| self.cli(n).offer(model).is_some()),
                tr!("no CLI has a model called {0}", model)
            );
            ensure!(effort.is_empty() || EFFORTS.contains(&effort), tr!("how hard to think is one of {0}", EFFORTS.join(", ")));
        }
        let (mut model, mut effort) = (model.to_string(), effort.to_string());
        if !cli.is_empty() {
            let st = self.cli(cli);
            (model, effort) = st.apart(&model, &effort);
            // A level that the new version does not have becomes the closest one it has.
            if let Some(o) = st.offer(&model) {
                effort = o.fit(&effort);
            }
        }
        let t = self.db.update::<Task>(&t.id, |t| {
            t.role = role.name.clone();
            t.chosen = !(cli.is_empty() && model.is_empty() && effort.is_empty()) || ultracode;
            t.cli = cli.into();
            t.model = model;
            t.effort = effort;
            t.ultracode = ultracode;
            t.difficulty = difficulty.or(t.difficulty);
            t.waiting.clear();
        })?;
        self.db.update::<Mission>(id, |m| {
            for (had, new) in [(&mut m.grants.mcps, role.mcps), (&mut m.grants.plugins, role.plugins)] {
                had.extend(new.into_iter().filter(|x| !had.contains(x)).collect::<Vec<_>>());
            }
        })?;
        self.poke();
        Ok(t)
    }

    pub async fn add_tasks(&self, p: &Project, id: &str, specs: Vec<TaskSpec>) -> Result<Vec<String>> {
        let kinds = self.validate(p, &specs, &self.db.list::<Task>(&p.id, id)?).await?;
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
        // Others may have added tasks while this one was looked at.
        let existing = self.db.list::<Task>(&p.id, id)?;
        ensure!(!specs.iter().any(|s| existing.iter().any(|t| t.key == s.key)), "a task with one of these keys exists already");
        let new = Self::asks(p, &kinds);
        let mut beyond: Vec<String> = vec![];
        beyond.extend(new.projects.iter().filter(|x| !m.grants.projects.contains(x)).map(|x| format!("project {x}")));
        beyond.extend(
            new.reach
                .iter()
                .filter(|r| !m.grants.reach.iter().any(|g| Path::new(&r.path).starts_with(&g.path) && g.write >= r.write))
                .map(|r| r.path.clone()),
        );
        beyond.extend(new.mcps.iter().filter(|x| !m.grants.mcps.contains(x)).map(|x| format!("MCP server {x}")));
        beyond.extend((new.unchecked && !m.grants.unchecked).then(|| "work that nobody checks".into()));
        beyond.extend(new.plugins.iter().filter(|x| !m.grants.plugins.contains(x)).map(|x| format!("plugin {x}")));
        ensure!(
            beyond.is_empty(),
            "the user did not approve this for the mission: {}. Propose a new mission for it, so they can decide",
            beyond.join(", ")
        );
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
            m.review.clear();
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

    pub fn retry_task(&self, t: &Task, guidance: &str, difficulty: Option<Level>) -> Result<()> {
        let _g = self.decide.lock().unwrap_or_else(|e| e.into_inner());
        let m = self.db.get::<Mission>(&t.mission)?;
        ensure!(m.status.is_open() && m.approved_version > 0 && m.status != MissionStatus::Merging, tr!("that mission is not active"));
        ensure!(m.wrap_ready.is_some() || m.status != MissionStatus::WrappingUp, tr!("the final checks are running; wait for their result"));
        ensure!(!matches!(t.status, TaskStatus::Running | TaskStatus::Integrating), tr!("the task is running; use message_task"));
        ensure!(!self.live.lock().unwrap().values().any(|l| l.task == t.id), tr!("its last run is still ending; try again in a few seconds"));
        self.db.update::<Task>(&t.id, |t| {
            t.status = TaskStatus::Pending;
            t.attempts = 0;
            t.sync = true;
            t.rounds = 0;
            t.not_before = None;
            t.waiting.clear();
            t.finished = None;
            if let Some(d) = difficulty.filter(|d| Some(*d) != t.difficulty) {
                t.difficulty = Some(d);
                // The leader named a model for the old difficulty. What the user chose stays.
                if !t.chosen {
                    t.model.clear();
                    t.effort.clear();
                }
            }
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
        {
            // It may be starting at this moment, with the brief as it was.
            let _g = self.decide.lock().unwrap_or_else(|e| e.into_inner());
            if self.db.get::<Task>(&t.id)?.status == TaskStatus::Pending {
                self.db.update::<Task>(&t.id, |t| t.brief.push_str(&format!("\n\n**Update from the leader:** {text}")))?;
                return Ok("Added to the brief.");
            }
        }
        if self.db.get::<Task>(&t.id)?.status == TaskStatus::Running {
            let m = self.db.get::<Mission>(&t.mission)?;
            self.tell(&m, crate::team::LEADER, &t.key, text, false, "")?;
            return Ok("The agent will read this with the result of its next step, or when its current turn ends.");
        }
        bail!("the task is not waiting or running; use retry_task")
    }

    // ---- finishing ----------------------------------------------------------

    pub(crate) fn tasks_finished(&self, m: &Mission, tasks: &[Task]) -> Result<()> {
        let mut keeping = false;
        for part in m.parts.iter().filter(|_| self.roles.get(KEEPER).is_ok()) {
            let here: Vec<&Task> = tasks.iter().filter(|t| t.place == part.project).collect();
            let since = here.iter().filter(|t| t.role == KEEPER).map(|t| t.created).max();
            let mut learned = String::new();
            for t in here.iter().filter(|t| t.role != KEEPER && (since.is_none() || t.finished > since)) {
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
            if !learned.is_empty() {
                let brief = format!(
                    "Update the project context in `.rolica/context/` from what the team learned in this mission. Check each point against the project first.\n\n{}",
                    clip(&learned, 20_000)
                );
                self.add_keeper(m, &part.project, brief)?;
                keeping = true;
            }
        }
        if keeping {
            return Ok(());
        }
        self.db.update::<Mission>(&m.id, |m| {
            m.status = MissionStatus::WrappingUp;
            m.wrap_ready = None;
            m.updated = now();
        })?;
        self.poke();
        Ok(())
    }

    fn add_keeper(&self, m: &Mission, place: &str, brief: String) -> Result<()> {
        let tasks = self.db.list::<Task>(&m.project, &m.id)?;
        let n = (1..).find(|n| !tasks.iter().any(|t| t.key == format!("context-{n}"))).unwrap_or(0);
        let mut t = self.own_task(m, place, format!("context-{n}"), tr!("Update the notes about the project"), KEEPER, brief, Access::Write, false);
        t.depends_on = tasks.iter().filter(|t| t.status == TaskStatus::Done && t.role != KEEPER).map(|t| t.key.clone()).collect();
        t.files = vec![".rolica/context/".into()];
        self.db.put(&t)
    }

    /// A task that Rolica itself adds.
    #[allow(clippy::too_many_arguments)]
    fn own_task(&self, m: &Mission, place: &str, key: String, title: &str, role: &str, brief: String, access: Access, gate: bool) -> Task {
        let spec = TaskSpec { key, title: title.into(), role: role.into(), brief, ..Default::default() };
        self.make_task(m, spec, Fit { access, gate, place: place.into(), reach: vec![], mcps: vec![], plugins: vec![], unchecked: false })
    }

    /// Notes that this mission's work has made out of date, unless a keeper already looked at that work.
    async fn outdated_notes(&self, p: &Project, m: &Mission, head: &str) -> Result<Option<String>> {
        let tasks: Vec<Task> = self.db.list::<Task>(&m.project, &m.id)?.into_iter().filter(|t| t.place == p.id).collect();
        let kept = tasks.iter().filter(|t| t.role == KEEPER).map(|t| t.created).max();
        let worked = tasks.iter().any(|t| t.role != KEEPER && !t.commit.is_empty() && (kept.is_none() || t.finished > kept));
        if m.resubmit || !worked || self.roles.get(KEEPER).is_err() {
            return Ok(None);
        }
        let stale: Vec<String> = context::load(&self.repo(p), head)
            .await?
            .iter()
            .filter(|n| !n.stale.is_empty())
            .map(|n| format!("- `{}`: {} changed since it was checked", n.file, n.stale.join(", ")))
            .collect();
        Ok((!stale.is_empty()).then(|| {
            format!("Update the project context in `.rolica/context/`. The files behind these notes changed. Check each note against them and correct what is no longer true; leave a note alone when it still holds.\n\n{}", stale.join("\n"))
        }))
    }

    pub(crate) fn tick_wrap_up(self: &Arc<Self>, m: &Mission) -> Result<()> {
        let Some(ready) = m.wrap_ready else {
            if self.wrapping.lock().unwrap().insert(m.id.clone()) {
                let (me, m) = (self.clone(), m.clone());
                tokio::spawn(async move {
                    if let Err(e) = me.wrap_up(&m).await {
                        tracing::error!("wrap up {}: {e:#}", m.id);
                        let mut current = false;
                        let _ = me.db.update::<Mission>(&m.id, |m| {
                            current = m.status == MissionStatus::WrappingUp;
                            if current {
                                // Counts as a failed check, so nobody takes the result for tested.
                                let output = clip(&format!("{e:#}"), 800);
                                m.checks = vec![CheckResult {
                                    project: m.project.clone(),
                                    command: tr!("the last merge and check").into(),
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
                            let _ = me.tell_leader(&m.chat, &m.id, format!("Finishing mission \"{}\" (mission_id {}) ran into a problem, so the combined result is untested: {e:#}\nUse retry_task or add_tasks to go on; the final checks run again afterwards.", m.title, m.id));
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
        let heard = !self.inbox_of(&m.chat)?.iter().any(|i| i.mission == m.id || i.mission.is_empty());
        let busy = self.live.lock().unwrap().values().any(|l| l.chat == m.chat && l.task.is_empty());
        let builtin = self.db.get::<Chat>(&m.chat)?.leader == LeaderMode::Builtin;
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
            s = tr!("No task of this mission was finished.").into();
        }
        Ok(s)
    }

    /// Bring in what the user changed meanwhile, and run the checks of every project on the result.
    async fn wrap_up(&self, m: &Mission) -> Result<()> {
        // Nobody holds the mission still meanwhile; it may be cancelled at any point.
        let current = || self.db.find::<Mission>(&m.id).is_ok_and(|m| m.is_some_and(|m| m.status == MissionStatus::WrappingUp));
        let mut clashes = vec![];
        for part in &m.parts {
            let p = self.project(&part.project)?;
            let (repo, wt) = (self.repo(&p), PathBuf::from(&part.worktree));
            let lock = self.repo_lock(&p.id);
            let _g = lock.lock().await;
            if !current() {
                return Ok(());
            }
            let base = repo.base(&p.base_branch).await?;
            if !repo.is_ancestor(&base, &repo.wt_head(&wt).await?).await? {
                let files = repo.merge_into(&wt, &base, &format!("Merge {} into the mission", p.base_branch), false).await?;
                if !files.is_empty() {
                    clashes.push((p, base, files));
                    continue;
                }
            }
            self.update_part(&m.id, &p.id, |part| part.base_commit = base)?;
        }
        if !clashes.is_empty() {
            let _d = self.decide.lock().unwrap_or_else(|e| e.into_inner());
            if !current() {
                return Ok(());
            }
            let mut tasks = self.db.list::<Task>(&m.project, &m.id)?;
            for (p, base, files) in clashes {
                let n = (1..).find(|n| !tasks.iter().any(|t| t.key.starts_with(&format!("sync-{n}")))).unwrap_or(0);
                // Whoever wrote and checked here before knows the matter best.
                let last = |write: bool, or: &str| {
                    let fits = |t: &&Task| t.role != KEEPER && if write { t.access == Access::Write && t.place == p.id } else { t.gate };
                    tasks.iter().rfind(fits).map_or(or.to_string(), |t| t.role.clone())
                };
                let (author, judge) = (last(true, "dev"), last(false, "verifier"));
                let gate = self.roles.get(&judge).map(|r| r.access).unwrap_or(Access::Verify);
                let from = if p.kind == Kind::Git { format!("The branch `{}`", p.base_branch) } else { "The user's folder".into() };
                let fix = format!("sync-{n}");
                let mut t = self.own_task(m, &p.id, fix.clone(), tr!("Merge your new changes"), &author, format!("{from} changed while this mission ran, and merging it conflicts in: {}. The merge is already started in your working directory. Resolve it so that both sides keep their purpose.", files.join(", ")), Access::Write, false);
                t.merge_rev = base;
                let mut g = self.own_task(m, &p.id, format!("{fix}-check"), tr!("Check again after merging"), &judge, format!("Two lines of work were merged and conflicted in: {}. Confirm that the mission's result and the user's own changes are both still there and right.", files.join(", ")), gate, true);
                g.depends_on = vec![fix];
                for t in [t, g] {
                    self.db.put(&t)?;
                    tasks.push(t);
                }
            }
            return self.reopen(&m.id, 0);
        }

        let mut heads = vec![];
        let mut keeping = false;
        for part in &m.parts {
            let p = self.project(&part.project)?;
            let head = self.repo(&p).wt_head(Path::new(&part.worktree)).await?;
            if let Some(brief) = self.outdated_notes(&p, m, &head).await? {
                let _g = self.decide.lock().unwrap_or_else(|e| e.into_inner());
                if !current() {
                    return Ok(());
                }
                self.add_keeper(m, &p.id, brief)?;
                keeping = true;
            }
            heads.push((p, head));
        }
        if keeping {
            let _g = self.decide.lock().unwrap_or_else(|e| e.into_inner());
            return if current() { self.reopen(&m.id, 0) } else { Ok(()) };
        }

        let mut checks: Vec<CheckResult> = vec![];
        'all: for (p, head) in &heads {
            let known = self.db.get::<Mission>(&m.id)?;
            let part = known.part(&p.id).context("a part is missing")?;
            if heads.len() > 1 && *head == part.base_commit {
                continue; // nothing was done there
            }
            let wt = PathBuf::from(&part.worktree);
            for c in &p.checks {
                for mut r in self.shell_all(p, &wt, std::slice::from_ref(c), &m.id, current).await? {
                    if let (false, Some(old)) = (r.ok, part.old_failures.get(&r.command)) {
                        (r.new, r.unclear) = match checks::compare(old, &r.failures) {
                            Change::Same => (vec![], false),
                            Change::Worse(new) => (new, false),
                            Change::Unclear(new) => (new, true),
                        };
                    }
                    checks.push(r);
                }
                if checks.last().is_some_and(|c| !c.ok && !m.was_broken(c)) {
                    break 'all;
                }
            }
            let lock = self.repo_lock(&p.id);
            let _g = lock.lock().await;
            if !current() {
                return Ok(());
            }
            self.repo(p).reset(&wt, head).await?;
        }
        let bad = checks.iter().filter(|c| !c.ok).max_by_key(|c| (!m.was_broken(c), !c.new.is_empty())).cloned();
        let none = checks.is_empty();
        let mut still = false;
        let m = self.db.update::<Mission>(&m.id, |m| {
            still = m.status == MissionStatus::WrappingUp;
            if still {
                m.checks = checks;
                m.wrap_ready = Some(now());
                m.updated = now();
            }
        })?;
        if !still {
            return Ok(());
        }
        let about = format!("All tasks of \"{}\" (mission_id {}) are done", m.title, m.id);
        let tell = |text: String| self.tell_leader(&m.chat, &m.id, text);
        if let Some(c) = &bad
            && m.was_broken(c)
        {
            if !c.new.is_empty() {
                return tell(format!(
                    "{about}. The project check `{}` was failing before the team started, but these failures were not there then:\n```\n{}\n```\nThe end of its output:\n```\n{}\n```\nFind out where they come from. If the team caused them, add a task that fixes them. If they were only hidden before, or came from the user's own commits, call submit_for_review and say so in the summary.",
                    c.command,
                    clip(&c.new.join("\n"), 3000),
                    c.output
                ));
            }
            return tell(format!(
                "{about}. The project check `{}` fails, but it was failing before the team changed anything{}:\n```\n{}\n```\nIf this mission is meant to fix that, add a task. Otherwise call submit_for_review and tell the user in the summary that this check was broken before.",
                c.command,
                if c.unclear {
                    ". Its output names no failures, so whether they are the same could not be compared; see what the reviewers say about it"
                } else {
                    ", and no new failure was seen"
                },
                c.output
            ));
        }
        if let Some(c) = bad {
            return tell(format!(
                "{about}, but the project check `{}` fails on the combined result:\n```\n{}\n```\nAdd a task that fixes it.",
                c.command, c.output
            ));
        }
        if m.resubmit {
            return self.submit(&m.id, &m.summary.clone(), &m.how_to_test.clone()).await;
        }
        let checks = if none { "No automatic checks are configured." } else { "The project's checks pass on the combined result." };
        tell(format!(
            "{about}. {checks} Read the reports with mission_status, compare them with what the user asked for, then call submit_for_review, or add_tasks if something is missing."
        ))
    }

    pub async fn submit(&self, id: &str, summary: &str, how: &str) -> Result<()> {
        let m = self.db.get::<Mission>(id)?;
        ensure!(matches!(m.status, MissionStatus::WrappingUp | MissionStatus::InReview), "the mission still has unfinished tasks");
        ensure!(m.wrap_ready.is_some(), "the final checks are still running; you will be told when they finish");
        ensure!(!summary.trim().is_empty(), "the summary is empty");
        let mut parts = m.parts.clone();
        for part in &mut parts {
            part.review_commit = self.repo(&self.project(&part.project)?).wt_head(Path::new(&part.worktree)).await?;
        }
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
            m.review = version_of(&parts);
            m.parts = parts;
            m.summary = summary.trim().into();
            m.how_to_test = how.trim().into();
            m.resubmit = false;
            m.changes_requested = false;
            m.note.clear();
            m.updated = now();
        })?;
        ensure!(current, "the mission changed in the meantime; look at mission_status");
        if first {
            self.say(&m.chat, id, "leader", "review", summary.trim(), json!({"mission":id}))?;
            self.tell_hooks("mission.review", &self.db.get::<Mission>(id)?);
        }
        Ok(())
    }

    pub fn request_changes(&self, id: &str, text: &str, comments: &[Value]) -> Result<()> {
        let _g = self.decide.lock().unwrap_or_else(|e| e.into_inner());
        let m = self.db.get::<Mission>(id)?;
        ensure!(m.status == MissionStatus::InReview, tr!("this mission is not ready to be looked at"));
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
        ensure!(!s.is_empty(), tr!("please write what should change"));
        // Pressed twice: the leader has it already.
        let last = self.db.newest::<Message>(&m.project, 200)?.into_iter().rfind(|x| x.chat == m.chat && x.from == "user");
        if m.changes_requested && last.is_some_and(|x| x.text == s && x.data["review"] == json!(id)) {
            return Ok(());
        }
        let mut late = false;
        self.db.update::<Mission>(id, |m| {
            late = m.status != MissionStatus::InReview; // the merge button was pressed too
            if !late {
                m.changes_requested = true;
                m.extra_tasks = 0;
                m.updated = now();
            }
        })?;
        ensure!(!late, tr!("this mission can no longer be changed here"));
        self.say(&m.chat, id, "user", "text", &s, json!({"review":id}))?;
        self.tell_leader(&m.chat, id, format!("The user reviewed \"{}\" (mission_id {id}) and asks for changes:\n{s}\nUse retry_task or add_tasks on this mission. If a point needs an answer rather than work, answer it.", m.title))
    }

    /// Nobody else touches these projects until the guards are dropped. Always in the same order, so that two never wait for each other.
    async fn hold_repos(&self, m: &Mission) -> Vec<tokio::sync::OwnedMutexGuard<()>> {
        let mut ids: Vec<&str> = m.parts.iter().map(|p| p.project.as_str()).collect();
        ids.sort();
        ids.dedup();
        let mut held = vec![];
        for id in ids {
            held.push(self.repo_lock(id).lock_owned().await);
        }
        held
    }

    /// Give the user exactly the version they looked at: merge it, or put it into their folder.
    pub async fn merge(&self, id: &str, version: &str) -> Result<String> {
        let m = self.db.get::<Mission>(id)?;
        let about = crate::hooks::About { project: &m.project, ..Default::default() };
        let said = self.fire("merge.before", &about, None, json!({"id":m.id,"title":m.title,"summary":m.summary,"version":version})).await;
        if let Some(why) = said.refused {
            bail!(tr!("one of your automatic actions did not let it into the project: {0}", why));
        }
        let mut todo = vec![];
        for part in &m.parts {
            let p = self.project(&part.project)?;
            ensure!(!self.disk_full(&p), tr!("the disk is almost full; free some space and try again"));
            todo.push((p, part.clone()));
        }
        let held = self.hold_repos(&m).await;
        let mut moved = vec![];
        let mut done: Vec<(String, String)> = vec![];
        for (p, part) in &todo {
            let (repo, commit) = (self.repo(p), &part.review_commit);
            ensure!(!commit.is_empty(), tr!("this mission has nothing to take yet"));
            let base = repo.base(&p.base_branch).await?;
            // Rolica was stopped right after Git had merged, or the user merged the branch by hand.
            if repo.is_ancestor(commit, &base).await? {
                let merged = if part.merge_commit.is_empty() { base } else { part.merge_commit.clone() };
                done.push((p.id.clone(), if *commit == part.base_commit { String::new() } else { merged }));
            } else if !repo.is_ancestor(&base, commit).await? {
                moved.push(p);
            }
        }
        // From here on every way out sets another state.
        let mut ok = false;
        {
            // The leader may be adding tasks at this moment.
            let _g = self.decide.lock().unwrap_or_else(|e| e.into_inner());
            self.db.update::<Mission>(id, |m| {
                ok = m.status == MissionStatus::InReview && m.review == version;
                if ok {
                    m.status = MissionStatus::Merging;
                    m.note.clear();
                }
            })?;
        }
        ensure!(ok, tr!("the mission has changed since you opened it; please look again"));
        if !moved.is_empty() {
            let what: Vec<String> = moved
                .iter()
                .map(|p| match p.kind {
                    Kind::Git => tr!("The branch {0} of {1} has new commits", p.base_branch, p.name),
                    _ => tr!("You have just changed something in the folder {0}", p.name),
                })
                .collect();
            self.db.update::<Mission>(id, |m| {
                m.status = MissionStatus::WrappingUp;
                m.wrap_ready = None;
                m.resubmit = true;
                m.note = tr!("{0}. Rolica is merging and checking again; you will be asked once more.", what.join("; "));
            })?;
            self.poke();
            return Ok("resync".into());
        }
        let msg = format!("{}\n\n{}\n", m.title, clip(&m.summary, 4000));
        let mut failed = None;
        for (p, part) in &todo {
            if done.iter().any(|(d, _)| *d == p.id) {
                continue;
            }
            match self.repo(p).land(&p.base_branch, &part.review_commit, &msg).await {
                Ok(c) => {
                    self.update_part(id, &p.id, |part| part.merge_commit = c.clone())?;
                    done.push((p.id.clone(), c));
                }
                Err(e) => {
                    failed = Some(if todo.len() > 1 { e.context(p.name.clone()) } else { e });
                    break;
                }
            }
        }
        if let Some(e) = failed {
            self.db.update::<Mission>(id, |m| {
                m.status = MissionStatus::InReview;
                m.note = clip(&format!("{e:#}"), 800);
            })?;
            return Err(e);
        }
        self.db.update::<Mission>(id, |m| {
            m.status = MissionStatus::Merged;
            for part in &mut m.parts {
                part.merge_commit = done.iter().find(|(p, _)| *p == part.project).map(|(_, c)| c.clone()).unwrap_or_default();
            }
            m.finished = Some(now());
            m.updated = now();
        })?;
        drop(held);
        let where_to: Vec<String> = todo
            .iter()
            .filter_map(|(p, _)| {
                let c = &done.iter().find(|(d, c)| *d == p.id && !c.is_empty())?.1;
                Some(match p.kind {
                    Kind::Git => tr!("the branch {0} of {1} ({2})", p.base_branch, p.name, &c[..8]),
                    _ => tr!("the folder {0}", p.path),
                })
            })
            .collect();
        let text = match where_to.is_empty() {
            true => tr!("Took \"{0}\". No file has changed.", m.title),
            false => tr!("The result of \"{0}\" is now in {1}.", m.title, where_to.join(", ")),
        };
        self.say(&m.chat, id, "system", "notice", &text, Value::Null)?;
        self.drop_questions(&m)?;
        if let Err(e) = self.drop_worktrees(&m, &[]).await {
            tracing::warn!("clean up {id}: {e:#}");
        }
        self.tell_hooks("mission.merged", &m);
        self.look_back(&m)?;
        Ok(done.into_iter().map(|(_, c)| c).find(|c| !c.is_empty()).unwrap_or_default())
    }

    /// Take a result back out of the user's projects, keeping what they changed themselves since.
    pub async fn undo(&self, id: &str) -> Result<()> {
        let m = self.db.get::<Mission>(id)?;
        ensure!(m.status == MissionStatus::Merged, tr!("this mission has not gone into the project"));
        ensure!(m.undone.is_none(), tr!("this was undone already"));
        let _held = self.hold_repos(&m).await;
        ensure!(self.db.get::<Mission>(id)?.undone.is_none(), tr!("this was undone already"));
        let mut back = vec![];
        for part in m.parts.iter().filter(|p| !p.merge_commit.is_empty()) {
            let p = self.project(&part.project)?;
            let dir = self.paths.worktrees().join(format!("{}-{id}-undo", slug(&p.name)));
            match self.repo(&p).take_back(&p.base_branch, &part.merge_commit, &dir).await? {
                Ok(c) => back.push((p, c)),
                Err(files) => bail!(tr!(
                    "this cannot be undone by itself because these files have changed since: {0}. Ask the leader for a mission that takes this part out",
                    files.join(", ")
                )),
            }
        }
        ensure!(!back.is_empty(), tr!("this mission changed no files"));
        for (p, c) in &back {
            self.repo(p).land(&p.base_branch, c, &format!("Undo: {}", m.title)).await?;
        }
        self.db.update::<Mission>(id, |m| m.undone = Some(now()))?;
        self.tell_hooks("mission.undone", &m);
        let names: Vec<&str> = back.iter().map(|(p, _)| p.name.as_str()).collect();
        self.say(&m.chat, id, "system", "notice", &tr!("Undid \"{0}\" in {1}.", m.title, names.join(", ")), Value::Null)?;
        self.tell_leader(
            &m.chat,
            "",
            format!(
                "For your information: the user took the result of \"{}\" (mission_id {id}) back out. Do nothing about it unless they ask.",
                m.title
            ),
        )
    }

    /// `values` are the keys and settings that something to install needs.
    /// Ask the user for a change to shared assets. It takes the place of an open proposal for the same thing.
    pub fn propose(&self, chat: &str, kind: &str, title: String, body: String, reason: String) -> Result<()> {
        let _g = self.decide.lock().unwrap_or_else(|e| e.into_inner());
        let about = |title: &str, body: &str| match kind {
            "update_role" => crate::roles::Role::parse(body).map(|r| r.name).unwrap_or_default(),
            "app_context" => body.trim().to_string(),
            _ => title.to_string(),
        };
        let this = about(&title, &body);
        for o in self.db.list::<Proposal>("", "")?.iter().filter(|o| o.status == "open" && o.kind == kind && about(&o.title, &o.body) == this) {
            self.db.update::<Proposal>(&o.id, |o| o.status = "replaced".into())?;
        }
        let (project, chat) = self.db.find::<Chat>(chat)?.map_or_else(Default::default, |c| (c.project, c.id));
        let (kind, status) = (kind.into(), "open".into());
        self.db.put(&Proposal { id: new_id("prp"), project, chat, kind, title, body, reason, status, at: now() })
    }

    pub fn decide_proposal(&self, id: &str, accept: bool, values: &crate::store::Values) -> Result<()> {
        let _g = self.decide.lock().unwrap_or_else(|e| e.into_inner());
        let p = self.db.get::<Proposal>(id)?;
        ensure!(p.status == "open", tr!("this suggestion has been decided already"));
        if accept {
            match p.kind.as_str() {
                "update_role" => {
                    self.roles.save(crate::roles::Role::parse(&p.body)?)?;
                }
                "install" => {
                    let found: Value = serde_json::from_str(&p.body)?;
                    let store = &self.roles.store;
                    crate::db::blocking(|| {
                        // What was looked at is kept for a day only.
                        let id = found["id"].as_str().unwrap_or("");
                        match store.take(id, &[], values, "leader", false) {
                            Err(_) if !store.waits(id) => {
                                store.take(&store.look(found["source"].as_str().unwrap_or(""))?.id, &[], values, "leader", false)
                            }
                            r => r,
                        }
                    })?
                    .iter()
                    .for_each(|i| self.me().check_new(i.what, &i.name, &p.chat));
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
        if p.kind == "install" || p.kind == "update_role" {
            let what = if p.kind == "install" { "install" } else { "change the role" };
            self.tell_leader(&p.chat, "", format!("The user {} your proposal to {what} {}.", if accept { "accepted" } else { "declined" }, p.title))?;
        }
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
        ensure!(m.status.is_open() && m.status != MissionStatus::Merging, tr!("this mission is over"));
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
            ensure!(!late, tr!("this mission is over"));
            for t in self.db.list::<Task>(&m.project, id)? {
                self.db.update::<Task>(&t.id, |t| {
                    if t.status != TaskStatus::Done {
                        t.status = TaskStatus::Cancelled;
                        t.waiting.clear();
                    }
                })?;
            }
        }
        for i in self.db.list::<Inbox>(&m.project, id)? {
            self.db.delete::<Inbox>(&i.id)?;
        }
        self.drop_questions(&m)?;
        self.tell_hooks("mission.cancelled", &m);
        self.stop_runs(|l| l.mission == id);
        self.kill_checks(|l| l.mission == id);
        let checks = format!("{id}-sh-");
        tokio::task::spawn_blocking(move || os::kill_tagged(&checks));
        for _ in 0..200 {
            if !self.live.lock().unwrap().values().any(|l| l.mission == id) && !self.wrapping.lock().unwrap().contains(id) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        let mut kept = vec![];
        if m.approved_version > 0 {
            // Work of other tasks that was finished stays on its branch, in case the user changes their mind.
            for part in &m.parts {
                let p = self.project(&part.project)?;
                if p.kind == Kind::Git && self.repo(&p).head(&part.branch).await.is_ok_and(|h| h != part.base_commit) {
                    kept.push(p.id);
                }
            }
            self.drop_worktrees(&m, &kept).await?;
            self.look_back(&m)?;
        }
        let branches: Vec<&str> = m.parts.iter().filter(|p| kept.contains(&p.project)).map(|p| p.branch.as_str()).collect();
        let tail = if kept.is_empty() { String::new() } else { tr!(" What was done is still on the branch {0}.", branches.join(", ")) };
        self.say(&m.chat, id, "system", "notice", &tr!("Cancelled \"{0}\".{1}", m.title, tail), Value::Null)
    }

    /// Questions about a mission that is over need no answer any more.
    fn drop_questions(&self, m: &Mission) -> Result<()> {
        for q in self.db.list::<Question>(&m.project, &m.id)?.iter().filter(|q| q.answer.is_none()) {
            self.db.update::<Question>(&q.id, |q| {
                q.answer.get_or_insert_with(|| tr!("(no longer needed, the mission is over)").into());
            })?;
        }
        Ok(())
    }

    pub fn answer(&self, id: &str, text: &str) -> Result<()> {
        let _g = self.decide.lock().unwrap_or_else(|e| e.into_inner());
        ensure!(!text.trim().is_empty(), tr!("the answer is empty"));
        let q = self.db.get::<Question>(id)?;
        ensure!(q.answer.is_none(), tr!("this question has been answered already"));
        self.db.update::<Question>(id, |q| q.answer = Some(text.trim().into()))?;
        self.tell_leader(&q.chat, &q.mission, format!("The user answered your question \"{}\":\n{}", q.question, text.trim()))
    }

    /// Agents run where the system holds them back, or where the user said that they may anyway.
    pub fn may_run(&self) -> Result<()> {
        ensure!(self.strength.writes || self.cfg.allow_unsandboxed, crate::sandbox::REFUSED);
        Ok(())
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
        let runs = self.db.list::<Run>(&m.project, &m.id)?;
        for t in self.db.list::<Task>(&m.project, &m.id)? {
            let place =
                if t.place == m.project { String::new() } else { format!(" in {}", self.project(&t.place).map(|p| p.name).unwrap_or_default()) };
            s.push_str(&format!("\n## `{}` {} [{}{place}] {}\n", t.key, t.title, t.role, word(&t.status)));
            if !t.depends_on.is_empty() {
                s.push_str(&format!("After: {}\n", t.depends_on.join(", ")));
            }
            if let Some(d) = t.difficulty {
                s.push_str(&format!("Difficulty: {}\n", d.key()));
            }
            let why = t.why();
            if !why.is_empty() {
                s.push_str(&format!("{why}\n"));
            }
            if let Some(r) = runs.iter().filter(|r| r.task == t.id).max_by_key(|r| r.started) {
                let used = if r.used_model.is_empty() { &r.model } else { &r.used_model };
                let st = self.cli(&r.harness);
                let other = !t.model.is_empty() && (!t.cli.is_empty() && t.cli != r.harness || !st.same(&st.apart(&t.model, "").0, used));
                let effort = if r.used_effort.is_empty() { &r.effort } else { &r.used_effort };
                s.push_str(&format!(
                    "Worked on by: {}{}{}{}\n",
                    r.harness,
                    if used.is_empty() { String::new() } else { format!(", model {used}") },
                    if effort.is_empty() { String::new() } else { format!(", effort {effort}") },
                    if other { format!(" (not {} {}, which the plan names; tell the user)", t.cli, t.model) } else { String::new() }
                ));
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

/// Names what the user looks at, whatever number of projects it is in.
fn version_of(parts: &[Part]) -> String {
    use sha2::{Digest, Sha256};
    match parts {
        [one] => one.review_commit.clone(),
        _ => hex::encode(Sha256::digest(parts.iter().map(|p| p.review_commit.as_str()).collect::<Vec<_>>().join(" "))),
    }
}
