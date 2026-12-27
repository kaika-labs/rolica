//! Getting a machine ready: Git, the CLIs and what MCP servers need, each from its publisher.
//!
//! The terminal's `rolica setup` and the window's first page both work through these functions.
use crate::{config::Paths, engine::Engine, fetch, lang, model::*, official, os, plain};
use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// One thing that can be installed.
pub struct Piece {
    pub name: &'static str,
    pub title: &'static str,
    pub about: &'static str,
    /// system | cli | tool
    pub kind: &'static str,
    /// Who releases it.
    pub from: &'static str,
}

pub const PIECES: &[Piece] = &[
    Piece {
        name: "git",
        title: "Git",
        about: tr!("Records every change, so that you can look first and undo later"),
        kind: "system",
        from: "git-scm.com",
    },
    Piece { name: "claude", title: "Claude Code", about: tr!("Use your Claude account (Pro, Max, Team)"), kind: "cli", from: "Anthropic" },
    Piece { name: "codex", title: "Codex", about: tr!("Use your ChatGPT account"), kind: "cli", from: "OpenAI" },
    Piece { name: "agy", title: "Antigravity", about: tr!("Use your Google account"), kind: "cli", from: "Google" },
    Piece { name: "copilot", title: "GitHub Copilot", about: tr!("Use a GitHub account with Copilot"), kind: "cli", from: "GitHub" },
    Piece { name: "opencode", title: "OpenCode", about: tr!("Works with many different AI providers"), kind: "cli", from: "OpenCode" },
    Piece { name: "node", title: "Node.js", about: tr!("Runs extensions written in JavaScript"), kind: "tool", from: "nodejs.org" },
    Piece { name: "uv", title: "uv", about: tr!("Runs extensions written in Python"), kind: "tool", from: "Astral" },
    Piece { name: "app", title: tr!("Rolica's icon"), about: tr!("Open Rolica from your list of apps"), kind: "system", from: "Rolica" },
];

/// One of the ways to sign in to a CLI, all by its own command.
pub struct Way {
    pub key: &'static str,
    pub title: &'static str,
    pub args: &'static [&'static str],
    /// The CLI wants the key from another program, so Rolica asks for it and hands it on.
    pub key_in: bool,
}

/// The first is the usual one. None where a CLI has only one way.
pub fn ways(cli: &str) -> &'static [Way] {
    const fn way(key: &'static str, title: &'static str, args: &'static [&'static str]) -> Way {
        Way { key, title, args, key_in: false }
    }
    const CLAUDE: &[Way] = &[
        way("plan", tr!("Claude subscription (Pro, Max, Team)"), &["auth", "login"]),
        way("sso", tr!("A company's own sign-in (SSO)"), &["auth", "login", "--sso"]),
        way("console", tr!("Anthropic Console: pays for each use"), &["auth", "login", "--console"]),
    ];
    const CODEX: &[Way] = &[
        way("plan", tr!("ChatGPT account, free or with a subscription"), &["login"]),
        way("code", tr!("ChatGPT account, with a code: when no browser opens here"), &["login", "--device-auth"]),
        Way { key: "key", title: tr!("OpenAI API key: pays for each use"), args: &["login", "--with-api-key"], key_in: true },
    ];
    const OPENCODE: &[Way] = &[
        way("go", tr!("OpenCode Go: a monthly subscription, with its key"), &["auth", "login", "--provider", "opencode-go"]),
        way("zen", tr!("OpenCode Zen: pays for each use, with its key"), &["auth", "login", "--provider", "opencode"]),
        way("console", tr!("OpenCode Console account, in the browser"), &["console", "login"]),
        way("other", tr!("Another provider: OpenAI, Anthropic, Google, OpenRouter and many more"), &["auth", "login"]),
    ];
    match cli {
        "claude" => CLAUDE,
        "codex" => CODEX,
        "opencode" => OPENCODE,
        _ => &[],
    }
}

/// How far an installation is.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Progress {
    /// wait | check | download | install | done | failed
    pub stage: String,
    /// It was the newest version already, so nothing was fetched.
    pub same: bool,
    pub done: u64,
    pub total: u64,
    pub error: String,
}

/// What people call a CLI.
pub fn title(name: &str) -> &str {
    PIECES.iter().find(|p| p.name == name).map_or(name, |p| p.title)
}

/// What a tool may be called once it is there.
fn program(name: &str) -> &str {
    match name {
        "app" => "rolica",
        n => n,
    }
}

/// This very program, as a command and in the list of applications.
pub fn install_self(paths: &Paths) -> Result<PathBuf> {
    let to = os::program(&paths.home);
    os::put_program(&os::self_exe()?, &to)?;
    announce(paths)?;
    Ok(to)
}

/// The command and the icon that lead to the installed program. It works without them, so what fails here is only told.
pub fn announce(paths: &Paths) -> Result<()> {
    let to = os::program(&paths.home);
    // The list of applications shows it as it is written there.
    let about = lang::local(tr!("A team of AI agents that works for you"));
    match os::add_app(&paths.home, &to, include_str!("../ui/public/icon.svg"), &about) {
        // Where these are depends on settings of the shells, which may be others on the day when they are taken back.
        Ok(files) => {
            let mut all = placed(paths);
            all.extend(files);
            all.sort();
            all.dedup();
            std::fs::write(paths.data.join("placed.json"), json!(all).to_string())?;
        }
        Err(e) => eprintln!("{}", lang::local(&tr!("Rolica could not be put into the list of apps: {0}", format!("{e:#}")))),
    }
    std::fs::write(paths.data.join("installed"), env!("CARGO_PKG_VERSION"))?;
    Ok(())
}
/// The files of the user that hold something from `announce`.
pub fn placed(paths: &Paths) -> Vec<PathBuf> {
    std::fs::read(paths.data.join("placed.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

impl Engine {
    /// Ask the publishers which version is the newest, at most every few hours unless the user wants to know now.
    pub async fn look_for_news(&self, now: bool) {
        // One that the settings replaced by another program has no publisher to ask.
        let usual = |(n, h): &(&String, &crate::config::HarnessConfig)| h.enabled && *n == &h.command && PIECES.iter().any(|p| p.name == *n);
        let old = |n: &String| self.newest.lock().unwrap().get(n).is_none_or(|(t, _)| now || t.elapsed().as_secs() > 6 * 3600);
        let ask: Vec<String> = self.cfg.harness.iter().filter(usual).map(|(n, _)| n.clone()).chain(["app".into()]).filter(old).collect();
        futures_util::future::join_all(ask.into_iter().map(|n| async move {
            let name = n.clone();
            let r = tokio::task::spawn_blocking(move || match name.as_str() {
                "app" => crate::update::newest().map(|r| r.version),
                _ => official::latest(&name).map(|r| r.version),
            })
            .await;
            let mut all = self.newest.lock().unwrap();
            match r {
                Ok(Ok(v)) => {
                    if n == "app" && older(env!("CARGO_PKG_VERSION"), &v) {
                        self.db.publish(json!({"type":"update"})); // the page has a line for that
                    }
                    all.insert(n, (std::time::Instant::now(), v));
                }
                // Without internet what was known stays, and the next round asks again.
                Ok(Err(e)) => tracing::debug!("newest {n}: {e:#}"),
                Err(e) => tracing::warn!("newest {n}: {e}"),
            }
        }))
        .await;
    }

    pub async fn setup_status(&self) -> Result<Value> {
        let cli = self.db.list::<HarnessState>("", "")?;
        let mut out = vec![];
        for p in PIECES {
            let command = self.cfg.harness.get(p.name).map(|h| h.command.clone());
            if p.kind == "cli" && self.cfg.harness.get(p.name).is_none_or(|h| !h.enabled) {
                continue;
            }
            let version = match p.name {
                "app" if !os::program(&self.paths.home).exists() || !os::has_app(&self.paths.home) => String::new(),
                "app" => env!("CARGO_PKG_VERSION").into(),
                // On a Mac without the developer tools, asking the stand-in for Git opens a dialog.
                "git" if os::OS == "macos" && !os::has_developer_tools() => String::new(),
                _ if p.kind == "cli" => cli.iter().find(|h| h.name == p.name).map(|h| h.version.clone()).unwrap_or_default(),
                _ => self.version(program(p.name)).await.unwrap_or_default(),
            };
            let h = cli.iter().find(|h| h.name == p.name);
            let state = match h.map(|h| h.status.as_str()) {
                _ if version.is_empty() => "missing",
                Some("login") => "login",
                Some("blocked") => "blocked",
                Some("checking") => "checking",
                _ => "ready",
            };
            let progress = self.setups.lock().unwrap().get(p.name).cloned();
            let newest = self.newest.lock().unwrap().get(p.name).map(|(_, v)| v.clone());
            out.push(json!({
                "name":p.name,"title":p.title,"about":p.about,"kind":p.kind,"from":p.from,"state":state,"version":version.trim(),
                "detail":h.map(|h| h.detail.clone()),"origin":h.map(|h| h.origin.clone()),"path":h.map(|h| h.path.clone()),
                "command":command,"progress":progress,"newest":newest,
                "update":newest.as_ref().is_some_and(|n| !version.is_empty() && older(&version, n)),
                // Two of them cannot say whether they are signed in.
                "ways":ways(p.name).iter().map(|w| json!({"key":w.key,"title":w.title})).collect::<Vec<_>>(),
                "sure":self.cfg.harness.get(p.name).is_none_or(|h| !h.login_check.is_empty()),
            }));
        }
        // One the user added in the settings counts as well.
        let cli = cli.iter().any(|h| self.cfg.harness.get(&h.name).is_some_and(|c| c.enabled) && matches!(h.status.as_str(), "ok" | "limited"));
        let git = out.iter().any(|v| v["name"] == "git" && v["state"] == "ready");
        Ok(json!({"ready":git && cli,"git":git,"pieces":out,"os":os::NAME}))
    }

    /// Install or update pieces, one after the other, in the background.
    pub fn setup_install(self: &Arc<Self>, names: &[String]) -> Result<()> {
        for n in names {
            ensure!(
                PIECES.iter().any(|p| p.name == n),
                tr!("there is no {0}; there are: {1}", n, PIECES.iter().map(|p| p.name).collect::<Vec<_>>().join(", "))
            );
        }
        let mut todo = vec![];
        {
            let mut s = self.setups.lock().unwrap();
            for p in PIECES.iter().filter(|p| names.iter().any(|n| n == p.name)) {
                if !s.get(p.name).is_some_and(|s| matches!(s.stage.as_str(), "wait" | "check" | "download" | "install")) {
                    s.insert(p.name.into(), Progress { stage: "wait".into(), ..Default::default() });
                    todo.push(p.name);
                }
            }
        }
        let me = self.clone();
        tokio::spawn(async move {
            // Two at a time: they are large, and one slow server should not hold up the rest.
            let gate = Arc::new(tokio::sync::Semaphore::new(2));
            // A new Rolica ends this one, so it comes when everything else is there.
            let (app, others): (Vec<_>, Vec<_>) = todo.into_iter().partition(|n| *n == "app");
            for some in [others, app] {
                futures_util::future::join_all(some.into_iter().map(|name| {
                    let (me, gate) = (me.clone(), gate.clone());
                    async move {
                        let _turn = gate.acquire().await;
                        let (e, n) = (me.clone(), name);
                        let r = tokio::task::spawn_blocking(move || e.install_piece(n)).await.unwrap_or_else(|e| Err(e.into()));
                        if let Err(e) = &r {
                            tracing::warn!("install {name}: {e:#}");
                        }
                        let same = matches!(r, Ok(false));
                        let error = r.err().map(|e| plain::error(&e)).unwrap_or_default();
                        if let Some(h) = me.cfg.harness.get(name) {
                            me.probe(name, h).await;
                        }
                        if name == "git" && error.is_empty() {
                            crate::git::use_program(os::which("git", &me.path()));
                            let _ = me.ensure_desk().await;
                        }
                        me.progress(
                            name,
                            Progress { stage: if error.is_empty() { "done" } else { "failed" }.into(), same, error, ..Default::default() },
                        );
                        me.poke();
                    }
                }))
                .await;
            }
        });
        Ok(())
    }

    /// Rolica itself, in the background. This server ends when the new version is there.
    pub fn update_now(self: &Arc<Self>, again: bool) -> Result<()> {
        {
            let mut s = self.setups.lock().unwrap();
            let busy = s.get("app").is_some_and(|s| matches!(s.stage.as_str(), "wait" | "check" | "download" | "install"));
            ensure!(!busy, tr!("Rolica is being changed right now; please wait a moment"));
            s.insert("app".into(), Progress { stage: "check".into(), ..Default::default() });
        }
        let me = self.clone();
        tokio::spawn(async move {
            let e = me.clone();
            let r = tokio::task::spawn_blocking(move || e.update_app(again)).await.unwrap_or_else(|e| Err(e.into()));
            let same = matches!(r, Ok(false));
            let error = r.err().map(|e| plain::error(&e)).unwrap_or_default();
            me.progress("app", Progress { stage: if error.is_empty() { "done" } else { "failed" }.into(), same, error, ..Default::default() });
        });
        Ok(())
    }
    fn update_app(&self, again: bool) -> Result<bool> {
        let last = std::sync::Mutex::new(None::<std::time::Instant>);
        let show = |done: u64, total: u64| {
            let mut l = last.lock().unwrap();
            if l.is_none_or(|l| l.elapsed().as_millis() > 200) {
                *l = Some(std::time::Instant::now());
                self.progress("app", Progress { stage: "download".into(), done, total, ..Default::default() });
            }
        };
        crate::update::from_server(self, again, &show, &|| self.progress("app", Progress { stage: "install".into(), ..Default::default() }))
    }

    /// Bring a tool that something in the store needs, and wait for it.
    pub fn setup_now(self: &Arc<Self>, name: &'static str) -> Result<()> {
        let busy = |s: &std::collections::HashMap<String, Progress>| {
            s.get(name).is_some_and(|s| matches!(s.stage.as_str(), "wait" | "check" | "download" | "install"))
        };
        // Either somebody else brings it already, or it is ours from here on.
        let ours = {
            let mut s = self.setups.lock().unwrap();
            let ours = !busy(&s);
            if ours {
                s.insert(name.into(), Progress { stage: "wait".into(), ..Default::default() });
            }
            ours
        };
        if !ours {
            for _ in 0..1200 {
                std::thread::sleep(std::time::Duration::from_millis(500));
                let s = self.setups.lock().unwrap();
                if !busy(&s) {
                    let error = s.get(name).map(|p| p.error.clone()).unwrap_or_default();
                    ensure!(error.is_empty(), "{error}");
                    return Ok(());
                }
            }
            bail!(tr!("this took too long"));
        }
        let r = self.install_piece(name).and_then(|new| {
            // Some systems have Node.js without what comes with it elsewhere.
            if !new && name == "node" && os::which("npx", &self.path()).is_none() {
                let scratch = self.paths.data.join("setup").join(name);
                std::fs::create_dir_all(&scratch)?;
                let r = node().and_then(|t| self.fetch_tool(name, t, if cfg!(windows) { "" } else { "bin" }, &scratch, &|_, _| {}));
                let _ = std::fs::remove_dir_all(&scratch);
                return r;
            }
            Ok(new)
        });
        let error = r.as_ref().err().map(plain::error).unwrap_or_default();
        self.progress(name, Progress { stage: if error.is_empty() { "done" } else { "failed" }.into(), error, ..Default::default() });
        r.map(|_| ())
    }

    pub fn progress(&self, name: &str, p: Progress) {
        self.db.publish(json!({"type":"setup","name":name,"progress":p}));
        self.setups.lock().unwrap().insert(name.into(), p);
    }

    /// Bring one thing to its newest version. False if it was there already: then nothing is fetched.
    fn install_piece(&self, name: &'static str) -> Result<bool> {
        let last = std::sync::Mutex::new(std::time::Instant::now());
        self.progress(name, Progress { stage: "check".into(), ..Default::default() });
        let show = |done: u64, total: u64| {
            let mut l = last.lock().unwrap();
            if l.elapsed().as_millis() > 200 {
                *l = std::time::Instant::now();
                self.progress(name, Progress { stage: "download".into(), done, total, ..Default::default() });
            }
        };
        let scratch = self.paths.data.join("setup").join(name);
        let _ = std::fs::remove_dir_all(&scratch);
        std::fs::create_dir_all(&scratch)?;
        let installing = || self.progress(name, Progress { stage: "install".into(), ..Default::default() });
        let r = match name {
            "app" if !os::program(&self.paths.home).exists() || !os::has_app(&self.paths.home) => install_self(&self.paths).map(|_| true),
            "app" => crate::update::from_server(self, false, &show, &installing),
            // What the system brings along, the system keeps up to date as well.
            "git" | "node" | "uv" if self.is_the_systems(name) => Ok(false),
            "git" => self.install_git(&scratch, &show, &installing),
            "node" => node().and_then(|t| self.fetch_tool(name, t, if cfg!(windows) { "" } else { "bin" }, &scratch, &show)),
            "uv" => uv().and_then(|t| self.fetch_tool(name, t, "", &scratch, &show)),
            cli => self.install_cli(cli, &scratch, &show, &installing),
        };
        let _ = std::fs::remove_dir_all(&scratch);
        r
    }

    fn install_cli(&self, name: &str, scratch: &Path, show: &dyn Fn(u64, u64), installing: &dyn Fn()) -> Result<bool> {
        let r = official::latest(name)?;
        self.newest.lock().unwrap().insert(name.into(), (std::time::Instant::now(), r.version.clone()));
        let command = self.cfg.harness.get(name).map_or(name.to_string(), |h| h.command.clone());
        // Asked now and not looked up, because these programs also update themselves.
        let have = tokio::runtime::Handle::current().block_on(self.version(&command));
        let doubted = self.db.find::<HarnessState>(name)?.is_some_and(|h| h.status == "blocked");
        if !doubted && have.is_some_and(|v| !older(&v, &r.version)) {
            return Ok(false);
        }
        self.progress(name, Progress { stage: "download".into(), ..Default::default() });
        let program = official::get(&r, scratch, show)?;
        installing();
        let command = if cfg!(windows) { format!("{name}.exe") } else { name.to_string() };
        let home_bin = self.paths.home.join(".local/bin");
        let placed = match name {
            // These two come with an installer of their own, which their publishers' scripts run as well.
            "claude" | "agy" => {
                let start = if name == "agy" {
                    std::fs::create_dir_all(&home_bin)?;
                    let to = home_bin.join(&command);
                    // A program that runs cannot be overwritten, but it can be moved aside.
                    let old = home_bin.join(format!(".{name}.old"));
                    let _ = std::fs::remove_file(&old);
                    let _ = std::fs::rename(&to, &old);
                    std::fs::copy(&program, &to)?;
                    os::make_executable(&to)?;
                    let _ = std::fs::remove_file(&old);
                    to
                } else {
                    program.clone()
                };
                let mut c = std::process::Command::new(&start);
                c.arg("install").env("PATH", self.path()).stdin(std::process::Stdio::null());
                os::no_window_std(&mut c);
                let o = c.output().with_context(|| tr!("running {0}", start.display()))?;
                let at = home_bin.join(&command);
                ensure!(
                    at.exists() && (o.status.success() || name == "agy"),
                    tr!("{0} is not installed: {1}", name, String::from_utf8_lossy(&o.stderr).trim())
                );
                at
            }
            _ => {
                let files = scratch.join("files");
                let inner = program.strip_prefix(&files)?.parent().unwrap_or(Path::new("")).to_string_lossy().into_owned();
                self.keep_tool(name, &r.version, &files, &inner)?;
                let at = self.paths.tools().join(name).join(&r.version).join(inner).join(&command);
                // So that it is there in the user's own terminal too, unless something else has that name.
                let link = home_bin.join(&command);
                let ours = std::fs::read_link(&link).is_ok_and(|l| l.starts_with(self.paths.tools()));
                if cfg!(unix) && (ours || std::fs::symlink_metadata(&link).is_err()) {
                    std::fs::create_dir_all(&home_bin)?;
                    let _ = os::link_program(&at, &link);
                }
                at
            }
        };
        // Another copy of that name further up in the PATH would be used instead, and stay as old as it is.
        let find = || os::which(self.cfg.harness.get(name).map_or(name, |h| &h.command), &self.path());
        let is_ours = |p: &Option<PathBuf>| p.as_ref().and_then(|p| os::real(p).ok()).is_some_and(|p| os::real(&placed).is_ok_and(|o| o == p));
        if !is_ours(&find()) {
            let marker = self.paths.tools().join(name);
            std::fs::create_dir_all(&marker)?;
            std::fs::write(marker.join("path"), placed.parent().unwrap_or(&home_bin).to_string_lossy().as_bytes())?;
        }
        // It was compared with the publisher's checksum a moment ago.
        let used = find();
        if is_ours(&used) {
            self.note_origin(name, &placed, "official", "")?;
        }
        Ok(true)
    }

    /// Is this tool there without Rolica having brought it?
    fn is_the_systems(&self, name: &str) -> bool {
        // On a Mac without the developer tools there is only a stand-in for Git.
        let stand_in = name == "git" && os::OS == "macos" && !os::has_developer_tools();
        !stand_in && os::which(name, &self.path()).is_some_and(|p| !p.starts_with(self.paths.tools()))
    }

    fn fetch_tool(&self, name: &str, t: Tool, bin: &str, scratch: &Path, show: &dyn Fn(u64, u64)) -> Result<bool> {
        if self.has_tool(name, &t.version) {
            return Ok(false);
        }
        self.progress(name, Progress { stage: "download".into(), ..Default::default() });
        let dir = archive(&t.url, &t.sum, scratch, show)?;
        self.keep_tool(name, &t.version, &dir, bin).map(|_| true)
    }

    /// Is this very version in its place, and does it start?
    fn has_tool(&self, name: &str, version: &str) -> bool {
        let at = self.paths.tools().join(name).join(version);
        let used = os::which(name, &self.path()).filter(|p| p.starts_with(&at)).map(|p| p.to_string_lossy().into_owned());
        used.is_some_and(|p| tokio::runtime::Handle::current().block_on(self.version(&p)).is_some())
    }

    /// Move an unpacked tool to its place and put it on the PATH. Older versions go.
    fn keep_tool(&self, name: &str, version: &str, files: &Path, bin: &str) -> Result<()> {
        let home = self.paths.tools().join(name);
        std::fs::create_dir_all(&home)?;
        let to = home.join(version);
        if to.exists() {
            std::fs::remove_dir_all(&to).with_context(|| tr!("{0} is running; please try again later", name))?;
        }
        std::fs::rename(files, &to).or_else(|_| os::copy_dir(files, &to))?;
        std::fs::write(home.join("path"), to.join(bin).to_string_lossy().as_bytes())?;
        for old in std::fs::read_dir(&home)?.flatten().filter(|e| e.path().is_dir() && e.path() != to) {
            let _ = std::fs::remove_dir_all(old.path());
        }
        Ok(())
    }

    fn install_git(&self, scratch: &Path, show: &dyn Fn(u64, u64), installing: &dyn Fn()) -> Result<bool> {
        match os::OS {
            "windows" => {
                let v = fetch::json("https://api.github.com/repos/git-for-windows/git/releases/latest")?;
                let end = if os::ARM { "-arm64.zip" } else { "-64-bit.zip" };
                let a = v["assets"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|a| a["name"].as_str().is_some_and(|n| n.starts_with("MinGit-") && n.ends_with(end) && !n.contains("busybox")));
                let a = a.context(tr!("no Git for Windows was found"))?;
                let (url, sum) = (
                    a["browser_download_url"].as_str().unwrap_or(""),
                    a["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).context(tr!("Git came without a checksum"))?,
                );
                ensure!(url.starts_with("https://github.com/git-for-windows/"), tr!("strange address to fetch from: {0}", url));
                let version = v["tag_name"].as_str().unwrap_or("git").trim_start_matches('v').to_string();
                self.fetch_tool("git", Tool { version, url: url.into(), sum: sum.into() }, "cmd", scratch, show)
            }
            "macos" => {
                installing();
                os::quiet("xcode-select", &["--install"])?;
                // macOS shows its own dialog, and the download takes a while.
                for _ in 0..1800 {
                    std::thread::sleep(std::time::Duration::from_secs(2));
                    if os::has_developer_tools() {
                        return Ok(true);
                    }
                }
                bail!(tr!("Git is not there yet; press Install in the macOS window, then try again"))
            }
            _ => {
                installing();
                let path = self.path();
                let managers: [(&str, &[&str]); 15] = [
                    ("apt-get", &["install", "-y", "git"]),
                    ("rpm-ostree", &["install", "-y", "--apply-live", "git"]),
                    ("dnf", &["install", "-y", "git"]),
                    ("microdnf", &["install", "-y", "git"]),
                    ("yum", &["install", "-y", "git"]),
                    ("pacman", &["-S", "--noconfirm", "git"]),
                    ("zypper", &["--non-interactive", "install", "git"]),
                    // The last three are what the assistants need on Alpine.
                    ("apk", &["add", "git", "libgcc", "libstdc++", "ripgrep"]),
                    ("xbps-install", &["-Sy", "git"]),
                    ("eopkg", &["install", "-y", "git"]),
                    ("emerge", &["--ask=n", "dev-vcs/git"]),
                    ("urpmi", &["--auto", "git"]),
                    ("swupd", &["bundle-add", "git"]),
                    ("tdnf", &["install", "-y", "git"]),
                    ("nix-env", &["-iA", "nixos.git"]),
                ];
                let (m, args) = managers
                    .iter()
                    .find(|(m, _)| os::which(m, &path).is_some())
                    .context(tr!("please install Git with your system's package manager"))?;
                let by_hand = format!("{}{m} {}", if *m == "nix-env" { "" } else { "sudo " }, args.join(" "));
                // Nobody to ask: in a container, or where people install for themselves.
                if *m == "nix-env" || os::is_admin() {
                    let o = std::process::Command::new(m).args(*args).env("PATH", &path).stdin(std::process::Stdio::null()).output()?;
                    ensure!(o.status.success(), tr!("Git could not be installed; please try: {0}", by_hand));
                    return Ok(true);
                }
                // The system asks for the password in a window of its own; Rolica never sees it.
                let mut c = match os::which("pkexec", &path) {
                    Some(p) if os::has_screen() => std::process::Command::new(p),
                    _ => bail!(tr!("installing Git needs administrator rights; please run: {0}", by_hand)),
                };
                let o = c.arg(m).args(*args).output()?;
                ensure!(o.status.success(), tr!("Git could not be installed; please try: {0}", by_hand));
                Ok(true)
            }
        }
    }

    /// Open a terminal window with the CLI's own sign-in. Rolica never sees what is typed there.
    pub fn setup_login(&self, name: &str, way: &str) -> Result<()> {
        ensure!(self.cfg.harness.get(name).is_some_and(|h| !h.login_args.is_empty()), tr!("{0} has no sign-in command", name));
        let known = way.is_empty() || ways(name).iter().any(|w| w.key == way);
        ensure!(known, tr!("{0} has no way to sign in called {1}", title(name), way));
        let args: Vec<&str> = ["login", name, way].into_iter().filter(|a| !a.is_empty()).collect();
        os::open_terminal(&os::self_exe()?, &args, &format!("Rolica: {name}"), &self.paths.data)
            .with_context(|| tr!("please open a terminal window yourself and run: rolica login {0}", name))
    }
}

/// Download an archive, compare it with a SHA-256 and unpack it. A single folder at its top is skipped.
fn archive(url: &str, sum: &str, scratch: &Path, show: &dyn Fn(u64, u64)) -> Result<PathBuf> {
    let file = scratch.join("download");
    let s = fetch::download(url, &file, show)?;
    ensure!(s.sha256.eq_ignore_ascii_case(sum.trim()), tr!("the file from {0} does not match its checksum and was thrown away", url));
    let dir = scratch.join("files");
    fetch::unpack(&file, &dir, true)?;
    std::fs::remove_file(&file)?;
    let inside: Vec<_> = std::fs::read_dir(&dir)?.flatten().collect();
    Ok(match inside.as_slice() {
        [one] if one.path().is_dir() => one.path(),
        _ => dir,
    })
}

/// The newest release of a tool, and where to get it.
struct Tool {
    version: String,
    url: String,
    sum: String,
}

/// Is version `a` before `b`? What stands behind the numbers only counts when these are the same.
pub fn older(a: &str, b: &str) -> bool {
    let parts = |v: &str| -> (Vec<u64>, String) {
        let v = v.trim().trim_start_matches('v');
        let v = v.split('+').next().unwrap_or(v);
        let (n, tail) = v.split_once('-').unwrap_or((v, ""));
        let mut n: Vec<u64> = n.split('.').map(|p| p.parse().unwrap_or(0)).collect();
        while n.last() == Some(&0) {
            n.pop();
        }
        (n, tail.into())
    };
    let ((a, at), (b, bt)) = (parts(a), parts(b));
    // A trial version comes before the finished one, and the second trial after the first.
    let steps = |t: &str| t.split('.').map(|p| (p.parse::<u64>().ok(), p.to_string())).collect::<Vec<_>>();
    a < b || a == b && !at.is_empty() && (bt.is_empty() || steps(&at) < steps(&bt))
}

fn node() -> Result<Tool> {
    let all = fetch::json("https://nodejs.org/dist/index.json")?;
    let v = all
        .as_array()
        .into_iter()
        .flatten()
        .find(|v| v["lts"].is_string())
        .and_then(|v| v["version"].as_str())
        .context(tr!("nodejs.org did not tell the version"))?
        .to_string();
    let (os, end) = match os::OS {
        "windows" => ("win", "zip"),
        "macos" => ("darwin", "tar.gz"),
        _ => ("linux", "tar.gz"),
    };
    let name = format!("node-{v}-{os}-{}.{end}", if os::ARM { "arm64" } else { "x64" });
    let base = format!("https://nodejs.org/dist/{v}");
    let sums = fetch::text(&format!("{base}/SHASUMS256.txt"))?;
    let sum = sums.lines().find_map(|l| l.split_once("  ").filter(|(_, n)| *n == name)).with_context(|| tr!("nodejs.org has no {0}", name))?.0;
    Ok(Tool { version: v.trim_start_matches('v').into(), url: format!("{base}/{name}"), sum: sum.into() })
}

fn uv() -> Result<Tool> {
    let arch = if os::ARM { "aarch64" } else { "x86_64" };
    let name = match os::OS {
        "windows" => format!("uv-{arch}-pc-windows-msvc.zip"),
        "macos" => format!("uv-{arch}-apple-darwin.tar.gz"),
        _ => format!("uv-{arch}-unknown-linux-musl.tar.gz"),
    };
    let base = "https://github.com/astral-sh/uv/releases/latest/download";
    let sum = fetch::text(&format!("{base}/{name}.sha256"))?;
    let sum = sum.split_whitespace().next().context(tr!("uv came without a checksum"))?.to_string();
    ensure!(sum.len() == 64, tr!("uv came without a checksum"));
    Ok(Tool { version: sum[..12].into(), url: format!("{base}/{name}"), sum })
}

#[cfg(test)]
mod tests {
    #[test]
    fn versions_are_compared_by_their_numbers() {
        for (a, b, is) in [
            ("2.1.358", "2.1.358", false),
            ("2.1.99", "2.1.358", true),
            ("2.1.358", "2.1.99", false),
            ("v1.0", "1.0.0", false),
            ("1.0.0-beta.1", "1.0.0", true),
            ("1.0.0-beta.2", "1.0.0-beta.10", true),
            ("1.0.0-beta.2", "1.0.0-beta.2", false),
            ("1.0.0-beta.2", "1.0.0-alpha.3", false),
            ("1.0.0", "1.0.0-3", false),
            ("1.19.6", "1.20", true),
        ] {
            assert_eq!(super::older(a, b), is, "{a} {b}");
        }
    }

    #[test]
    fn the_first_way_to_sign_in_is_the_usual_one() {
        let cfg = crate::config::Config::default();
        for cli in ["claude", "codex", "opencode", "copilot", "agy"] {
            let all = super::ways(cli);
            let keys: std::collections::BTreeSet<&str> = all.iter().map(|w| w.key).collect();
            assert_eq!(keys.len(), all.len());
            // OpenCode has no usual one: it asks.
            if cli != "opencode" && !all.is_empty() {
                assert_eq!(cfg.harness[cli].login_args, all[0].args, "{cli}");
            }
        }
    }
}
