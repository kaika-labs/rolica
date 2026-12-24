//! Getting a machine ready: Git, the CLIs and what MCP servers need, each from its publisher.
//!
//! The terminal's `rolica setup` and the window's first page both work through these functions.
use crate::{config::Paths, engine::Engine, fetch, model::*, official, os, plain};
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

/// How far an installation is.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Progress {
    /// download | install | done | failed
    pub stage: String,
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
    let to = os::install_app(&paths.home, &os::self_exe()?, include_str!("../ui/public/icon.svg"), tr!("A team of AI agents that works for you"))?;
    std::fs::write(paths.data.join("installed"), env!("CARGO_PKG_VERSION"))?;
    Ok(to)
}

impl Engine {
    pub async fn setup_status(&self) -> Result<Value> {
        let cli = self.db.list::<HarnessState>("", "")?;
        let mut out = vec![];
        for p in PIECES {
            let command = self.cfg.harness.get(p.name).map(|h| h.command.clone());
            if p.kind == "cli" && self.cfg.harness.get(p.name).is_none_or(|h| !h.enabled) {
                continue;
            }
            let version = match p.name {
                "app" => std::fs::read_to_string(self.paths.data.join("installed")).unwrap_or_default(),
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
            out.push(json!({
                "name":p.name,"title":p.title,"about":p.about,"kind":p.kind,"from":p.from,"state":state,"version":version.trim(),
                "detail":h.map(|h| h.detail.clone()),"origin":h.map(|h| h.origin.clone()),"path":h.map(|h| h.path.clone()),
                "command":command,"progress":progress,
                // Two of them cannot say whether they are signed in.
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
                if !s.get(p.name).is_some_and(|s| matches!(s.stage.as_str(), "wait" | "download" | "install")) {
                    s.insert(p.name.into(), Progress { stage: "wait".into(), ..Default::default() });
                    todo.push(p.name);
                }
            }
        }
        let me = self.clone();
        tokio::spawn(async move {
            // Two at a time: they are large, and one slow server should not hold up the rest.
            let gate = Arc::new(tokio::sync::Semaphore::new(2));
            futures_util::future::join_all(todo.into_iter().map(|name| {
                let (me, gate) = (me.clone(), gate.clone());
                async move {
                    let _turn = gate.acquire().await;
                    let (e, n) = (me.clone(), name);
                    let r = tokio::task::spawn_blocking(move || e.install_piece(n)).await.unwrap_or_else(|e| Err(e.into()));
                    if let Err(e) = &r {
                        tracing::warn!("install {name}: {e:#}");
                    }
                    let error = r.err().map(|e| plain::error(&e)).unwrap_or_default();
                    if let Some(h) = me.cfg.harness.get(name) {
                        me.probe(name, h).await;
                    }
                    if name == "git" && error.is_empty() {
                        crate::git::use_program(os::which("git", &me.path()));
                        let _ = me.ensure_desk().await;
                    }
                    me.progress(name, Progress { stage: if error.is_empty() { "done" } else { "failed" }.into(), error, ..Default::default() });
                    me.poke();
                }
            }))
            .await;
        });
        Ok(())
    }

    fn progress(&self, name: &str, p: Progress) {
        self.db.publish(json!({"type":"setup","name":name,"progress":p}));
        self.setups.lock().unwrap().insert(name.into(), p);
    }

    fn install_piece(&self, name: &'static str) -> Result<()> {
        let last = std::sync::Mutex::new(std::time::Instant::now());
        self.progress(name, Progress { stage: "download".into(), ..Default::default() });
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
            "app" => install_self(&self.paths).map(drop),
            "git" => self.install_git(&scratch, &show, &installing),
            "node" => node(&scratch, &show).and_then(|(v, dir)| self.keep_tool("node", &v, &dir, if cfg!(windows) { "" } else { "bin" })),
            "uv" => uv(&scratch, &show).and_then(|(v, dir)| self.keep_tool("uv", &v, &dir, "")),
            cli => self.install_cli(cli, &scratch, &show, &installing),
        };
        let _ = std::fs::remove_dir_all(&scratch);
        r
    }

    fn install_cli(&self, name: &str, scratch: &Path, show: &dyn Fn(u64, u64), installing: &dyn Fn()) -> Result<()> {
        let r = official::latest(name)?;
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
        // It was compared with the publisher's checksum a moment ago.
        let used = os::which(self.cfg.harness.get(name).map_or(name, |h| &h.command), &self.path());
        if used.as_ref().and_then(|p| os::real(p).ok()) == os::real(&placed).ok() {
            self.note_origin(name, &placed, "official", "")?;
        }
        Ok(())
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

    fn install_git(&self, scratch: &Path, show: &dyn Fn(u64, u64), installing: &dyn Fn()) -> Result<()> {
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
                let dir = archive(url, sum, scratch, show)?;
                self.keep_tool("git", &version, &dir, "cmd")
            }
            "macos" => {
                installing();
                os::quiet("xcode-select", &["--install"])?;
                // macOS shows its own dialog, and the download takes a while.
                for _ in 0..1800 {
                    std::thread::sleep(std::time::Duration::from_secs(2));
                    if os::has_developer_tools() {
                        return Ok(());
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
                    return Ok(());
                }
                // The system asks for the password in a window of its own; Rolica never sees it.
                let mut c = match os::which("pkexec", &path) {
                    Some(p) if std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some() => {
                        std::process::Command::new(p)
                    }
                    _ => bail!(tr!("installing Git needs administrator rights; please run: {0}", by_hand)),
                };
                let o = c.arg(m).args(*args).output()?;
                ensure!(o.status.success(), tr!("Git could not be installed; please try: {0}", by_hand));
                Ok(())
            }
        }
    }

    /// Open a terminal window with the CLI's own sign-in. Rolica never sees what is typed there.
    pub fn setup_login(&self, name: &str) -> Result<()> {
        ensure!(self.cfg.harness.get(name).is_some_and(|h| !h.login_args.is_empty()), tr!("{0} has no sign-in command", name));
        os::open_terminal(&os::self_exe()?, &["login", name], &format!("Rolica: {name}"), &self.paths.data)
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

fn node(scratch: &Path, show: &dyn Fn(u64, u64)) -> Result<(String, PathBuf)> {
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
    Ok((v.trim_start_matches('v').into(), archive(&format!("{base}/{name}"), sum, scratch, show)?))
}

fn uv(scratch: &Path, show: &dyn Fn(u64, u64)) -> Result<(String, PathBuf)> {
    let arch = if os::ARM { "aarch64" } else { "x86_64" };
    let name = match os::OS {
        "windows" => format!("uv-{arch}-pc-windows-msvc.zip"),
        "macos" => format!("uv-{arch}-apple-darwin.tar.gz"),
        _ => format!("uv-{arch}-unknown-linux-musl.tar.gz"),
    };
    let base = "https://github.com/astral-sh/uv/releases/latest/download";
    let sum = fetch::text(&format!("{base}/{name}.sha256"))?;
    let sum = sum.split_whitespace().next().context(tr!("uv came without a checksum"))?.to_string();
    let dir = archive(&format!("{base}/{name}"), &sum, scratch, show)?;
    Ok((sum[..12].into(), dir))
}
