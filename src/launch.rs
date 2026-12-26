//! What an agent gets to start with: its CLI's arguments, tools, environment and limits.
use crate::{
    config::{Access, Protocol},
    db::blocking,
    engine::Engine,
    gate::Kit,
    harness::{self, Mcp, Spec},
    hooks::Guard,
    lang,
    logins::Seat,
    model::*,
    os::{self, TAG},
    roles::Role,
    sandbox::{self, Policy},
    store::Doc,
};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::Duration,
};

/// What a run is for.
pub struct Ask<'a> {
    pub p: &'a Project,
    pub role: &'a Role,
    pub run: &'a Run,
    pub cwd: &'a Path,
    pub access: Access,
    pub token: &'a str,
    pub prompt: String,
    /// Key of its task; empty for a leader.
    pub task: &'a str,
    /// More folders to read and to write.
    pub reveal: Vec<PathBuf>,
    pub write: Vec<PathBuf>,
}

fn is_secret_env(k: &str) -> bool {
    const PREFIX: [&str; 14] =
        ["CLAUDE", "ANTHROPIC", "CODEX", "OPENAI", "GEMINI", "GOOGLE", "COPILOT", "GITHUB", "GH_", "AWS_", "AZURE", "ROLICA", "SSH_", "DBUS_"];
    let k = k.to_uppercase();
    PREFIX.iter().any(|p| k.starts_with(p)) || ["_KEY", "TOKEN", "SECRET", "PASSWORD", "CREDENTIAL"].iter().any(|p| k.contains(p))
}

/// Tells npm, inside OpenCode, to fetch nothing.
const NO_FETCH: &str = "npm_config_offline";

/// A CLI's command, and its login for as long as that is needed.
pub struct Confined {
    pub command: tokio::process::Command,
    pub seat: Option<Seat>,
}

/// All that a command says. OpenCode ends without waiting for a pipe to take the rest, so on a busy computer most of a
/// long answer is lost; a file takes it at once. `at` is a name for that file.
pub async fn whole_answer(c: &mut tokio::process::Command, at: &Path, limit: Duration) -> Result<Vec<u8>> {
    struct Gone<'a>(&'a Path);
    impl Drop for Gone<'_> {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(self.0);
        }
    }
    let _gone = Gone(at);
    crate::os::write_private(at, b"")?;
    c.stdin(Stdio::null()).stdout(std::fs::OpenOptions::new().append(true).open(at)?).stderr(Stdio::null()).kill_on_drop(true);
    let status = tokio::time::timeout(limit, c.spawn()?.wait()).await??;
    let said = std::fs::read(at)?;
    anyhow::ensure!(status.success() || !said.is_empty(), "it ended with {status}");
    Ok(said)
}

impl std::ops::Deref for Confined {
    type Target = tokio::process::Command;
    fn deref(&self) -> &Self::Target {
        &self.command
    }
}
impl std::ops::DerefMut for Confined {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.command
    }
}

impl Engine {
    /// The common environment plus what the user set for this CLI.
    pub fn env_for(&self, harness: &str, tmp: &Path, run: &str) -> Vec<(String, String)> {
        let own = self.cfg.harness.get(harness).map(|h| h.env.clone()).unwrap_or_default();
        let mut env = self.env(tmp, run);
        if cfg!(windows) && harness == "codex" && !env.iter().any(|(k, _)| k == "CODEX_HOME") {
            // It asks Windows for the home folder and not the environment, as the others do.
            env.push(("CODEX_HOME".into(), self.at_home(".codex").to_string_lossy().into_owned()));
        }
        env.retain(|(k, _)| k == TAG || !own.contains_key(k));
        env.extend(own.into_iter().filter(|(k, _)| k != TAG));
        if harness == "opencode" && self.lacks_library(&env) {
            env.push((NO_FETCH.into(), "true".into()));
        }
        env
    }

    /// Each start of OpenCode fetches a library of 180 MB for writing plugins, if it is not there yet,
    /// and with a plugin it waits for that. Rolica's own plugin does without; only plugins that the
    /// user chose may need it.
    fn lacks_library(&self, env: &[(String, String)]) -> bool {
        let base = env.iter().find(|(k, _)| k == "XDG_CONFIG_HOME").map_or_else(|| self.paths.home.join(".config"), |(_, v)| v.into());
        let own = base.join("opencode");
        let plugins = |f: &str| std::fs::read_to_string(own.join(f)).is_ok_and(|t| t.contains("\"plugin\""));
        !own.join("node_modules/@opencode-ai/plugin").exists() && !plugins("opencode.json") && !plugins("opencode.jsonc")
    }

    /// OpenCode gets the very list of models that was chosen from. By itself it would begin with one from
    /// earlier, and not know what is new.
    pub fn newest_list(&self, pol: &mut Policy, env: &mut Vec<(String, String)>) {
        let dir = self.paths.data.join("login/opencode/cache/opencode");
        let list = dir.join("models.json");
        if list.exists() && !env.iter().any(|(k, _)| k.starts_with("OPENCODE_MODELS_")) {
            env.push(("OPENCODE_MODELS_PATH".into(), list.to_string_lossy().into_owned()));
            // The folder, because the next list comes as a new file.
            pol.reveal.push(dir);
        }
    }

    /// Let a CLI into the folders with its login, and with what else it keeps between runs.
    pub fn admit(&self, pol: &mut Policy, name: &str, seat: Option<&Seat>) -> Result<()> {
        for d in self.cfg.harness.get(name).into_iter().flat_map(|h| &h.state_dirs) {
            let at = self.at_home(d);
            pol.hidden.retain(|h| *h != at);
            if seat.is_some_and(|s| s.replaces(d)) {
                pol.hidden.push(at);
            } else {
                std::fs::create_dir_all(&at)?;
                pol.kept.push(at.clone());
                pol.write.push(at);
            }
        }
        pol.hidden.extend(seat.and_then(Seat::without).map(PathBuf::from));
        for d in seat.into_iter().flat_map(Seat::folders) {
            pol.reveal.push(d.clone());
            pol.write.push(d);
        }
        Ok(())
    }

    /// The CLI's own way to sign in, for the user at the keyboard. No agent has a word in it, so it is not confined:
    /// it may open the browser.
    pub fn sign_in(&self, name: &str, args: &[String]) -> Result<Confined> {
        if cfg!(target_os = "linux") && name == "copilot" {
            // It would put the login into the password store, which no agent reaches, and shows a code anyway.
            return self.confined_with(name, args, self.logins.enter(name, true)?);
        }
        let seat = self.logins.enter(name, true)?;
        let h = &self.cfg.harness[name];
        let dir = self.paths.data.join("login").join(name);
        std::fs::create_dir_all(&dir)?;
        let mut c = match seat.as_ref().and_then(Seat::without) {
            Some(p) => {
                let mut c = tokio::process::Command::new("/usr/bin/sandbox-exec");
                c.args(["-p", &format!("(version 1)(allow default)(deny process-exec (literal \"{p}\"))"), &h.command]);
                c
            }
            None => tokio::process::Command::new(os::which(&h.command, &self.path()).unwrap_or_else(|| PathBuf::from(&h.command))),
        };
        c.args(args).env_clear().envs(self.env_for(name, &dir, "login")).envs(seat.iter().flat_map(Seat::env));
        // The browser it opens belongs to the user, who goes on with it.
        c.env_remove(TAG);
        if let Some(d) = seat.as_ref().and_then(Seat::home) {
            c.env("HOME", d).env("USERPROFILE", d);
        }
        if name == "agy" && !os::has_screen() {
            c.arg("--no-browser");
        }
        Ok(Confined { command: c, seat })
    }

    /// A CLI's own command under the limits its agents have, without a project.
    pub fn confined(&self, name: &str, args: &[String]) -> Result<Confined> {
        self.confined_with(name, args, blocking(|| self.logins.enter(name, false))?)
    }
    fn confined_with(&self, name: &str, args: &[String], seat: Option<Seat>) -> Result<Confined> {
        let h = &self.cfg.harness[name];
        let dir = self.paths.data.join("login").join(name);
        std::fs::create_dir_all(&dir)?;
        // Each use has its own mark: on Windows, what shares one also ends together.
        static USES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let tag = format!("login-{name}-{}-{}", std::process::id(), USES.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 32);
        // What earlier uses left; a policy is only read when its command starts.
        for f in std::fs::read_dir(&dir)?.flatten().filter(|f| f.file_name().to_string_lossy().starts_with("login-")) {
            if f.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e > Duration::from_secs(3600))) {
                let _ = std::fs::remove_file(f.path());
            }
        }
        let mut pol = self.base_policy(&tag);
        pol.reveal.push(dir.clone());
        pol.write = vec![dir.clone()];
        self.admit(&mut pol, name, seat.as_ref())?;
        let mut c = sandbox::command(&pol, &dir.join(format!("{tag}.json")), &h.command)?;
        c.args(args).current_dir(&dir).env_clear().envs(self.env_for(name, &dir, &tag).into_iter().filter(|(k, _)| k != "TERM"));
        if name == "opencode" {
            // Its short commands end without giving back their locks, and an agent that starts then
            // would wait a minute until they count as old.
            c.env("XDG_STATE_HOME", dir.join("state"));
            // Where it may write, so that a fresh list of models does replace the one it was made with.
            c.env("XDG_CACHE_HOME", dir.join("cache"));
        }
        if let Some(t) = std::env::var_os("TERM") {
            c.env("TERM", t);
        }
        if let Some(s) = &seat {
            c.envs(s.env());
            if let Some(d) = s.home() {
                c.env("HOME", d).env("USERPROFILE", d);
            }
        }
        Ok(Confined { command: c, seat })
    }

    /// Everything a CLI needs to run as this role: environment, tools, limits.
    pub fn spec(&self, a: Ask, system: impl FnOnce(&[Doc]) -> String) -> Result<Spec> {
        let Ask { p, role, run, cwd, access, token, prompt, task, reveal, write } = a;
        let cfg = &self.cfg.harness[&run.harness];
        let store = &self.roles.store;
        let dir = self.paths.runs().join(&run.id);
        let tmp = dir.join("tmp");
        std::fs::create_dir_all(&tmp)?;
        let claude = cfg.protocol == Protocol::Claude;

        let mut policy = self.policy(p, cwd, access != Access::Read, &run.id);
        policy.reveal.push(dir.clone());
        policy.write.push(tmp.clone());
        policy.reveal.extend(reveal);
        policy.write.extend(write);
        let mut env = self.env_for(&run.harness, &tmp, &run.id);
        if !run.mission.is_empty() {
            // For things too large for a report; it goes when the mission ends.
            let shared = self.shared(&run.mission);
            std::fs::create_dir_all(&shared)?;
            policy.reveal.push(shared.clone());
            policy.write.push(shared.clone());
            env.push(("ROLICA_SHARED".into(), shared.to_string_lossy().into_owned()));
        }

        // Plugins: whole for the CLI they were made for, in pieces for the others.
        let (mut plugins, mut servers, mut skills, mut native) = (vec![], BTreeMap::new(), vec![], vec![]);
        for name in &role.plugins {
            let (Some(d), Ok(parts)) = (store.plugin_dir(name), store.plugin(name)) else { bail!("the store has no plugin named {name}") };
            if !parts.only.is_empty() && parts.only != run.harness {
                continue;
            }
            let data = self.paths.data.join("plugin-data").join(name);
            std::fs::create_dir_all(&data)?;
            policy.reveal.extend([d.clone(), data.clone()]);
            policy.write.push(data);
            for (k, v) in store.values(name) {
                if let Some(k) = k.strip_prefix("user_config.") {
                    env.push((format!("CLAUDE_PLUGIN_OPTION_{}", k.to_uppercase()), v));
                }
            }
            if parts.only.is_empty() {
                servers.extend(parts.mcps.iter().map(|(n, d)| (format!("{name}-{n}"), d.clone())));
                if !claude {
                    skills.extend(parts.skills.iter().chain(&parts.commands).cloned());
                }
            } else if let Some(v) = std::fs::read(d.join("package.json")).ok().and_then(|t| serde_json::from_slice::<Value>(&t).ok()) {
                native.push(format!("{}@{}", v["name"].as_str().unwrap_or(name), v["version"].as_str().unwrap_or("latest")));
            }
            plugins.push((d, parts));
        }
        let kit_dir = dir.join("role-kit");
        for name in &role.skills {
            let Some(src) = store.skill_dir(name, Some(cwd)) else { continue };
            let dst = kit_dir.join("skills").join(name);
            os::copy_dir(&src, &dst)?;
            let file = dst.join("SKILL.md");
            skills.push(Doc {
                name: name.clone(),
                about: crate::store::front(&std::fs::read_to_string(&file)?).0.remove("description").unwrap_or_default(),
                path: file,
            });
        }
        let defs = store.mcps()?;
        for m in &role.mcps {
            servers.insert(m.clone(), defs.get(m).with_context(|| format!("the store has no MCP server named {m}"))?.clone());
        }
        let bearer = || vec![("Authorization".to_string(), format!("Bearer {token}"))];
        let mut mcp = vec![Mcp { name: "rolica".into(), url: format!("{}/mcp", self.base_url), headers: bearer() }];
        mcp.extend(servers.keys().map(|n| Mcp { name: n.clone(), url: format!("{}/gate/{n}", self.base_url), headers: bearer() }));
        policy.reveal.push(store.bundles());

        let system = lang::english(&system(&skills)).into_owned();
        let mut args = cfg.args.clone();
        // With helpers of its own every tool is looked at, to tell theirs from its own.
        let watched = run.ultracode
            || !role.tools.is_empty()
            || !role.deny.is_empty()
            || !plugins.is_empty()
            || self.hooks()?.iter().any(|h| !h.off && h.on.starts_with("tool."));
        if claude {
            let mut dirs: Vec<PathBuf> = plugins.iter().map(|(d, _)| d.clone()).collect();
            if !role.skills.is_empty() {
                std::fs::create_dir_all(kit_dir.join(".claude-plugin"))?;
                std::fs::write(
                    kit_dir.join(".claude-plugin/plugin.json"),
                    r#"{"name":"role-kit","version":"1.0.0","description":"Skills for this role"}"#,
                )?;
                dirs.push(kit_dir);
            }
            let hook = |event: &str| json!([{"hooks":[{"type":"http","url":format!("{}/hook/claude/{event}", self.base_url),"timeout":120,"headers":{"Authorization":format!("Bearer {token}")}}]}]);
            let mut hooks = json!({"PostToolUse":hook("PostToolUse")});
            if watched {
                hooks["PreToolUse"] = hook("PreToolUse");
            }
            let private = |name: &str, text: String| crate::config::write_private(&dir.join(name), text.as_bytes());
            let mut settings = json!({"hooks":hooks});
            if run.ultracode {
                settings["enableWorkflows"] = json!(true);
                settings["ultracode"] = json!(true);
                env.push(("CLAUDE_CODE_WORKFLOW_MAX_CONCURRENT_AGENTS".into(), cfg.max_parallel.to_string()));
            }
            private("settings.json", settings.to_string())?;
            private("mcp.json", harness::claude::mcp_json(&mcp).to_string())?;
            private("system.md", system.clone())?;
            args.extend(harness::claude::args(&harness::claude::Start {
                model: &run.model,
                effort: &run.effort,
                ultracode: run.ultracode,
                access,
                role_tools: &role.tools,
                role_deny: &role.deny,
                dir: &dir,
                mcp: &mcp,
                plugins: &dirs,
                resume: (!run.session.is_empty()).then_some(run.session.as_str()),
            }));
        }
        // Where the CLIs that have a tool for skills find them.
        let mut shelves: Vec<String> = vec![];
        for d in skills.iter().filter(|s| s.path.ends_with("SKILL.md")).filter_map(|s| s.path.parent()?.parent()) {
            let d = d.to_string_lossy().into_owned();
            if !shelves.contains(&d) {
                shelves.push(d);
            }
        }
        if run.harness == "copilot" {
            shelves.retain(|d| !d.contains(','));
            env.push(("COPILOT_SKILLS_DIRS".into(), shelves.join(",")));
        }
        // Hooks of the CLI itself. A refusal through one lets the agent go on in the same turn; one in
        // answer to a question ends the turn or is not heard, and another turn costs the user more.
        let mut own_hooks = vec![];
        let mut plugin = None;
        if ["copilot", "codex", "opencode"].contains(&run.harness.as_str()) {
            let own = dir.join("hooks");
            std::fs::create_dir_all(&own)?;
            let call = own.join("call.json");
            if !native.is_empty() {
                env.retain(|(k, _)| k != NO_FETCH);
            }
            let offline = env.iter().any(|(k, _)| k == NO_FETCH);
            os::write_private(
                &call,
                json!({"url":format!("{}/hook/claude", self.base_url),"token":token,"bare":run.harness == "copilot","watched":watched,"offline":offline})
                    .to_string()
                    .as_bytes(),
            )?;
            let exe = os::self_exe()?;
            let line = |event: &str, q: &str, inside: &str| {
                let word = |p: &Path| format!("{q}{}{q}", p.to_string_lossy().replace(q, inside));
                format!("{} __hook {event} {}", word(&exe), word(&call))
            };
            let events: &[&str] = if watched { &["PreToolUse", "PostToolUse"] } else { &["PostToolUse"] };
            if run.harness == "codex" {
                // On Windows it goes through cmd, where no path can have a quote.
                let (q, inside) = if cfg!(windows) { ("\"", "") } else { ("'", "'\\''") };
                own_hooks = events.iter().map(|e| (e.to_string(), line(e, q, inside))).collect();
            } else if run.harness == "opencode" {
                let file = own.join("rolica.js");
                std::fs::write(&file, include_str!("../assets/opencode.js"))?;
                plugin = Some(os::file_url(&file));
            } else {
                let mut hooks = json!({});
                for e in events {
                    hooks[e] =
                        json!([{"type":"command","bash":line(e, "'", "'\\''"),"powershell":format!("& {}", line(e, "'", "''")),"timeoutSec":120}]);
                }
                std::fs::write(own.join("plugin.json"), r#"{"name":"rolica","version":"1.0.0","description":"Rules and news of the team"}"#)?;
                std::fs::write(own.join("hooks.json"), json!({"version":1,"hooks":hooks}).to_string())?;
                args.extend(["--plugin-dir".into(), own.to_string_lossy().into_owned()]);
            }
        }
        if run.harness == "opencode" {
            let mut c = json!({});
            if watched {
                // It asks for permission only when told to, and what is asked can be judged.
                c["permission"] = json!({"edit":"ask","bash":"ask","webfetch":"ask"});
            }
            // Nobody reads the title it gives a talk, and a small model of its own choice would be paid for it.
            c["agent"] = json!({"title":{"disable":true}});
            native.extend(plugin);
            c["plugin"] = json!(native);
            c["skills"] = json!({"paths":shelves});
            env.push(("OPENCODE_CONFIG_CONTENT".into(), c.to_string()));
            self.newest_list(&mut policy, &mut env);
        }
        let seat = self.logins.enter(&run.harness, false)?;
        if let Some(s) = &seat {
            args.extend(s.args());
            env.extend(s.env());
        }
        policy.hidden.extend(self.cfg.harness.values().flat_map(|h| h.state_dirs.iter().map(|d| self.at_home(d))));
        self.admit(&mut policy, &run.harness, seat.as_ref())?;
        if claude {
            policy.write.push(self.paths.home.join(".claude.json"));
        }
        // Servers do not need the CLI's login.
        let mut theirs = policy.clone();
        let logins: Vec<PathBuf> = cfg.state_dirs.iter().map(|d| self.at_home(d)).collect();
        theirs.write.retain(|w| !logins.contains(w) && !w.ends_with(".claude.json"));
        theirs.hidden.extend(logins);
        for d in seat.iter().flat_map(Seat::folders) {
            theirs.write.retain(|w| *w != d);
            theirs.reveal.retain(|w| *w != d);
        }
        let kit = Arc::new(Kit {
            run: run.id.clone(),
            project: run.project.clone(),
            mission: run.mission.clone(),
            task: task.into(),
            role: role.name.clone(),
            cli: run.harness.clone(),
            tools: role.tools.clone(),
            deny: role.deny.clone(),
            servers,
            plugins,
            policy: theirs,
            env: self.env(&tmp, &run.id),
            cwd: cwd.into(),
            dir: dir.clone(),
            data: self.paths.data.clone(),
            open: Default::default(),
            judged: Default::default(),
        });
        self.kits.lock().unwrap().insert(token.into(), kit.clone());
        let me = self.me();
        let guard: Option<Guard> = watched.then(|| {
            let g: Guard = Arc::new(move |u, call| {
                let (me, kit) = (me.clone(), kit.clone());
                Box::pin(async move { if kit.judged.lock().unwrap().remove(&call) { None } else { me.may_use_tool(&kit, &u).await } })
            });
            g
        });
        Ok(Spec {
            protocol: cfg.protocol,
            program: cfg.command.clone(),
            args,
            cwd: cwd.into(),
            env,
            system,
            prompt,
            model: run.model.clone(),
            effort: run.effort.clone(),
            access,
            mcp,
            guard,
            hooks: own_hooks,
            resume: (!run.session.is_empty()).then(|| run.session.clone()),
            policy,
            seat,
            run_dir: dir,
            idle: Duration::from_secs(self.cfg.idle_timeout_minutes * 60),
            total: Duration::from_secs(self.cfg.run_timeout_minutes * 60),
        })
    }

    /// Where the agents of a mission leave things for each other.
    pub fn shared(&self, mission: &str) -> PathBuf {
        self.paths.data.join("shared").join(mission)
    }

    /// The limits that hold for everything, before a project or a run adds its own folders.
    fn base_policy(&self, tag: &str) -> Policy {
        let mut pol = Policy { required: !self.cfg.allow_unsandboxed, tag: tag.into(), ..Default::default() };
        pol.hidden = self.cfg.hidden_paths.iter().map(|h| self.at_home(h)).collect();
        pol.hidden.extend([self.paths.data.clone(), self.paths.config.clone(), self.logins.root().into()]);
        pol.reveal = vec![self.paths.tools()];
        pol.home = self.paths.data.clone();
        pol.common = vec![(self.paths.tools(), false), (self.paths.data.join("cache"), true), (self.paths.data.join("unix"), false)];
        pol
    }
    /// For what runs without a project and without a CLI's login.
    pub fn plain_policy(&self, tag: &str) -> Policy {
        let mut pol = self.base_policy(tag);
        pol.hidden.extend(self.cfg.harness.values().flat_map(|h| h.state_dirs.iter().map(|d| self.at_home(d))));
        pol.write = self.caches();
        pol
    }

    /// Where package managers keep what they fetched.
    fn caches(&self) -> Vec<PathBuf> {
        let own = cfg!(windows).then(|| self.paths.data.join("cache"));
        let own = own.into_iter().filter(|d| std::fs::create_dir_all(d).is_ok());
        self.cfg.cache_dirs.iter().map(|c| self.at_home(c)).chain(own).collect()
    }

    pub fn at_home(&self, p: &str) -> PathBuf {
        // `join` keeps an absolute path as it is.
        self.paths.home.join(p)
    }

    pub fn policy(&self, p: &Project, cwd: &Path, writable: bool, tag: &str) -> Policy {
        let root = PathBuf::from(&p.path);
        let mut pol = self.base_policy(tag);
        // Untracked files in the user's checkout (.env and the like) stay private;
        // agents see committed files through their own worktree.
        // The same goes for the user's other projects.
        pol.hidden.extend(
            self.db.list::<Project>("", "").unwrap_or_default().into_iter().filter(|o| o.kind == Kind::Git || o.id != p.id).map(|o| o.path.into()),
        );
        let repo = self.repo(p);
        pol.reveal.extend([repo.root.join(".git"), cwd.into()]);
        if cfg!(windows) && p.kind != Kind::Git {
            // The agents of other projects may have closed it.
            pol.reveal.push(root.clone());
        }
        pol.reveal.extend(p.links.iter().map(|l| root.join(l)));
        // Too large for a copy, or a repository of its own: read where it is.
        pol.reveal.extend(repo.left_out().iter().map(|l| root.join(l)));
        pol.write = self.caches();
        if writable {
            pol.write.push(cwd.into());
        }
        pol
    }

    pub fn env(&self, tmp: &Path, tag: &str) -> Vec<(String, String)> {
        let mut env: BTreeMap<String, String> = std::env::vars()
            .filter(|(k, _)| matches!(k.as_str(), "CLAUDE_CONFIG_DIR" | "CODEX_HOME") || self.cfg.pass_env.contains(k) || !is_secret_env(k))
            .collect();
        if cfg!(windows) {
            // There, `Path` and `PATH` are the same.
            env = env.into_iter().map(|(k, v)| (k.to_uppercase(), v)).collect();
            env.insert("CLAUDE_CODE_USE_POWERSHELL_TOOL".into(), "1".into());
            // Programs that agents put into the user's caches would later run with fewer rights for the user as well.
            let own = self.paths.data.join("cache");
            for k in [
                "XDG_CACHE_HOME",
                "NPM_CONFIG_CACHE",
                "NPM_CONFIG_STORE_DIR",
                "YARN_CACHE_FOLDER",
                "YARN_GLOBAL_FOLDER",
                "BUN_INSTALL_CACHE_DIR",
                "DENO_DIR",
                "PIP_CACHE_DIR",
                "UV_CACHE_DIR",
                "CARGO_HOME",
                "GOCACHE",
                "GOMODCACHE",
                "GRADLE_USER_HOME",
                "NUGET_PACKAGES",
                "COMPOSER_CACHE_DIR",
                "PUB_CACHE",
            ] {
                env.insert(k.into(), own.join(k.to_lowercase()).to_string_lossy().into_owned());
            }
        }
        env.insert("PATH".into(), self.path());
        #[cfg(windows)]
        {
            let (path, more) = os::apart(&self.path(), &self.paths.data);
            env.insert("PATH".into(), path);
            env.extend(more.into_iter().map(|(k, v)| (k.to_string(), v)));
            // No agent is an administrator, to whom belongs what Rolica makes when it was started as one.
            let n = env.get("GIT_CONFIG_COUNT").and_then(|n| n.parse().ok()).unwrap_or(0);
            env.insert(format!("GIT_CONFIG_KEY_{n}"), "safe.directory".into());
            env.insert(format!("GIT_CONFIG_VALUE_{n}"), "*".into());
            env.insert("GIT_CONFIG_COUNT".into(), (n + 1).to_string());
        }
        if cfg!(unix) {
            // The CLIs write their commands for these shells, whatever the user likes to type in.
            let sh = ["bash", "zsh", "sh"].iter().find_map(|s| os::which(s, &env["PATH"]));
            env.insert("SHELL".into(), sh.unwrap_or_else(|| "/bin/sh".into()).to_string_lossy().into_owned());
        }
        let t = tmp.to_string_lossy().into_owned();
        for k in ["TMPDIR", "TMP", "TEMP", "CLAUDE_CODE_TMPDIR"] {
            env.insert(k.into(), t.clone());
        }
        env.insert("TMPPREFIX".into(), format!("{t}/zsh")); // where zsh keeps here-documents
        env.insert(TAG.into(), tag.into());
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
    pub fn cli_settings(&self) -> BTreeMap<PathBuf, String> {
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
        // The same files next to the logins that Rolica keeps.
        let own = self.paths.data.join("logins");
        for f in [
            "codex/config.toml",
            "codex/AGENTS.md",
            "copilot/mcp-config.json",
            "agy/.gemini/settings.json",
            "agy/.gemini/GEMINI.md",
            "agy/.gemini/config",
            "agy/.gemini/antigravity-cli/settings.json",
        ] {
            walk(&own.join(f), 0, &mut out);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credentials_do_not_reach_agents() {
        for k in ["ANTHROPIC_API_KEY", "ANTHROPIC_BASE_URL", "GH_TOKEN", "CLAUDE_CODE_SESSION_ID", "MY_SECRET", "SSH_AUTH_SOCK", "ROLICA_HOME"] {
            assert!(is_secret_env(k), "{k}");
        }
        for k in ["PATH", "HOME", "LANG", "JAVA_HOME"] {
            assert!(!is_secret_env(k), "{k}");
        }
    }
}
