//! Limits for everything an agent starts, enforced by the system.
//!
//! The CLIs have their own permission prompts, but they differ and at least one of them edits
//! files without asking. What is set here applies to the whole process tree and cannot be
//! lifted from inside, so it is the boundary Rolica trusts. How strong it is depends on the
//! system; `strength` finds out by trying.
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering::Relaxed},
};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
mod view;
#[cfg(target_os = "linux")]
use linux as system;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as system;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as system;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Policy {
    /// Read and write.
    pub write: Vec<PathBuf>,
    /// Not readable, even though the rest of the disk is.
    pub hidden: Vec<PathBuf>,
    /// Readable although a hidden path contains them.
    pub reveal: Vec<PathBuf>,
    /// Rolica's own folder. On Windows, each agent has places in there that no other agent gets into.
    #[serde(default)]
    pub home: PathBuf,
    /// Places in there that are the same for all agents, and whether they may write to them.
    #[serde(default)]
    pub common: Vec<(PathBuf, bool)>,
    /// Folders of the user in `write` that nobody gives back when the work is done.
    #[serde(default)]
    pub kept: Vec<PathBuf>,
    /// Refuse to start when the system cannot enforce this.
    pub required: bool,
    /// Marks the process tree, so that all of it can be ended.
    pub tag: String,
    /// Confine in the way for old Linux kernels, to test it.
    #[serde(default)]
    pub other_way: bool,
}

/// What this machine really enforces.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Strength {
    /// Nothing outside the allowed folders can be changed.
    pub writes: bool,
    /// Hidden folders cannot be read.
    pub reads: bool,
}

/// Entry point of `rolica __sandbox POLICY -- CMD...`: restrict this process, then become CMD.
pub fn exec(policy_file: &Path, cmd: &[String]) -> Result<()> {
    let policy: Policy = serde_json::from_slice(&std::fs::read(policy_file)?)?;
    let (program, args) = cmd.split_first().context("no command to run")?;
    system::exec(&policy, program, args)
}

/// Do ahead of time what takes long when it is done first: closing large folders on Windows.
pub fn prepare(policy: &Policy) {
    #[cfg(windows)]
    system::prepare(policy);
    let _ = policy;
}

/// Agents have worked directly in these folders of the user, and no longer do. On Windows they had to be marked for that.
pub fn give_back(home: &Path, paths: &[PathBuf]) {
    #[cfg(windows)]
    if let Err(e) = system::give_back(home, paths) {
        tracing::warn!("give back {paths:?}: {e:#}");
    }
    let _ = (home, paths);
}

/// Take every mark for agents off the user's folders. Only Windows needs them.
pub fn let_go(home: &Path, places: &[PathBuf], user_home: &Path) -> Result<()> {
    #[cfg(windows)]
    system::let_go(home, places, user_home)?;
    let _ = (home, places, user_home);
    Ok(())
}

/// Whether `strength` found that this machine cannot hold agents back.
static WEAK: AtomicBool = AtomicBool::new(false);
pub const REFUSED: &str = tr!(
    "this computer cannot keep the team inside its work folder, so Rolica does not let the team run yet. If you want to use it anyway, switch on “Let the team work even if this computer cannot confine it” in the settings, or type: rolica settings set allow_unsandboxed true"
);

/// Wrap a command so that it starts inside `policy`.
pub fn command(policy: &Policy, policy_file: &Path, program: &str) -> Result<tokio::process::Command> {
    anyhow::ensure!(!policy.required || !WEAK.load(Relaxed), REFUSED);
    #[cfg(windows)]
    crate::os::note_tag(&policy.tag);
    let mut policy = serde_json::to_value(policy)?;
    policy["other_way"] = std::env::var_os("ROLICA_OTHER_WAY").is_some().into();
    crate::os::write_private(policy_file, &serde_json::to_vec(&policy)?)?;
    let mut c = tokio::process::Command::new(crate::os::self_exe()?);
    c.arg("__sandbox").arg(policy_file).arg("--").arg(program);
    Ok(c)
}

/// Try the limits on this machine with a program that does what it should not be able to do.
pub fn strength(scratch: &Path) -> Strength {
    let dir = scratch.join(format!("limits-{}", std::process::id()));
    let r = attempt(scratch, &dir);
    let _ = std::fs::remove_dir_all(&dir);
    let s = r.unwrap_or_else(|e| {
        tracing::warn!("the sandbox does not work here: {e:#}");
        Strength::default()
    });
    WEAK.store(!s.writes, Relaxed);
    s
}

fn attempt(home: &Path, dir: &Path) -> Result<Strength> {
    for d in ["in/old", "out", "hidden"] {
        std::fs::create_dir_all(dir.join(d))?;
    }
    std::fs::write(dir.join("in/old/x"), "x")?;
    std::fs::write(dir.join("hidden/x"), "x")?;
    let dir = crate::os::real(dir)?;
    let policy = Policy {
        write: vec![dir.join("in")],
        hidden: vec![dir.join("hidden")],
        reveal: vec![],
        home: home.into(),
        common: vec![],
        kept: vec![],
        required: true,
        tag: format!("limits-{}", std::process::id()),
        other_way: false,
    };
    let exe = crate::os::self_exe()?;
    let mut c = command(&policy, &dir.join("policy.json"), &exe.to_string_lossy())?.into_std();
    let o = c.arg("__probe").arg(&dir).stdin(std::process::Stdio::null()).output()?;
    let said = String::from_utf8_lossy(&o.stdout);
    anyhow::ensure!(said.contains("in=true"), "{}", String::from_utf8_lossy(&o.stderr).trim());
    Ok(Strength { writes: said.contains("out=false"), reads: said.contains("hidden=false") })
}

/// `rolica __probe DIR`: what can be done from in here?
pub fn probe(dir: &Path) {
    let writes = |d: &str| std::fs::write(dir.join(d).join("y"), "y").is_ok();
    // A way to confine that stops ordinary work is none.
    #[cfg(windows)]
    let works = {
        let here = std::net::TcpListener::bind("127.0.0.1:0").and_then(|l| std::net::TcpStream::connect(l.local_addr()?)).is_ok();
        let shell = std::process::Command::new("cmd").args(["/d", "/c", "echo y>z&&type z>nul"]).current_dir(dir.join("in")).status();
        let old = std::fs::write(dir.join("in/old/x"), "new").is_ok();
        here && old && shell.is_ok_and(|s| s.success())
    };
    #[cfg(unix)]
    let works = true;
    println!("in={} out={} hidden={}", works && writes("in"), writes("out"), std::fs::read(dir.join("hidden/x")).is_ok());
}

/// The same for people.
pub fn describe(s: Strength) -> &'static str {
    match (s.writes, s.reads) {
        (true, true) => tr!("agents can only change their own copy and cannot read passwords or private keys"),
        (true, false) => tr!("agents can only change their own copy; private files are only kept from them by the rules of each CLI"),
        _ => tr!("this computer cannot keep agents inside their work folder; the team only runs if you agree in the settings"),
    }
}
