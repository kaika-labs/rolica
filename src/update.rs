//! Finding out about a newer Rolica and fetching it. Putting it in place is up to that one; see `change`.
use crate::{
    change::{self, Turn},
    config::Paths,
    engine::Engine,
    fetch,
    lang::local,
    os,
    setup::{self, older},
    terminal::Client,
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const MINE: &str = env!("CARGO_PKG_VERSION");
const REPO: &str = "kaika-labs/rolica";

/// Where a version lies.
#[derive(Clone, Debug, PartialEq)]
enum From {
    Folder(PathBuf),
    Web(String),
    /// Through the user's own GitHub program, which may see what others do not.
    Gh(PathBuf),
}

#[derive(Clone, Debug)]
pub struct Release {
    pub version: String,
    from: From,
}

/// The archive for this computer.
fn archive() -> String {
    let cpu = if os::ARM { "aarch64" } else { "x86_64" };
    match os::OS {
        "windows" => format!("rolica-{cpu}-pc-windows-msvc.zip"),
        "macos" => format!("rolica-{cpu}-apple-darwin.tar.gz"),
        _ => format!("rolica-{cpu}-unknown-linux-musl.tar.gz"),
    }
}

fn source() -> Result<From> {
    let at = std::env::var("ROLICA_FROM").ok().filter(|s| !s.is_empty());
    let at = at.unwrap_or_else(|| format!("https://github.com/{REPO}/releases/latest/download"));
    let at = at.trim_end_matches('/');
    if let Some(p) = at.strip_prefix("file://") {
        return Ok(From::Folder(p.into()));
    }
    let here = ["http://127.0.0.1", "http://localhost"].iter().any(|h| at.strip_prefix(h).is_some_and(|r| r.is_empty() || r.starts_with([':', '/'])));
    ensure!(here || at.starts_with("https://"), tr!("ROLICA_FROM has to begin with https:// or file://"));
    Ok(From::Web(at.into()))
}

/// The page is there, but not this file on it.
fn is_missing(e: &anyhow::Error) -> bool {
    e.chain().any(|c| {
        matches!(c.downcast_ref::<ureq::Error>(), Some(ureq::Error::StatusCode(404 | 410)))
            || c.downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    })
}

/// A version is numbers, and becomes part of an address.
fn plain(v: &str) -> Option<String> {
    let v = v.trim().trim_start_matches('v');
    let fine = v.len() < 40 && v.starts_with(|c: char| c.is_ascii_digit()) && v.contains('.');
    (fine && v.chars().all(|c| c.is_ascii_alphanumeric() || ".-".contains(c))).then(|| v.into())
}

fn gh(program: &Path, args: &[&str]) -> Result<String> {
    let mut c = Command::new(program);
    c.args(args).env("GH_PROMPT_DISABLED", "1").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    os::no_window_std(&mut c);
    let o = c.output().with_context(|| tr!("running {0}", "gh"))?;
    ensure!(o.status.success(), "gh: {}", String::from_utf8_lossy(&o.stderr).trim());
    Ok(String::from_utf8_lossy(&o.stdout).trim().into())
}

/// Ask for the newest version there is. Not finding out is an error, never "nothing new".
pub fn newest() -> Result<Release> {
    let from = source()?;
    let r = match &from {
        From::Folder(d) => std::fs::read_to_string(d.join("VERSION")).with_context(|| tr!("fetching {0}", d.join("VERSION").display())),
        From::Web(at) => fetch::text(&format!("{at}/VERSION")).or_else(|e| {
            // The first releases do not have this file.
            if !is_missing(&e) || !at.starts_with("https://github.com/") {
                return Err(e);
            }
            let r = fetch::json(&format!("https://api.github.com/repos/{REPO}/releases/latest"));
            r.map_err(|_| e).map(|v| v["tag_name"].as_str().unwrap_or("").to_string())
        }),
        From::Gh(_) => unreachable!(),
    };
    let e = match r {
        Ok(v) => {
            let version = plain(&v).with_context(|| tr!("the page with the versions gave an answer that makes no sense"))?;
            return Ok(Release { version, from });
        }
        Err(e) => e,
    };
    let From::Web(at) = &from else { return Err(e) };
    if !is_missing(&e) {
        return Err(e);
    }
    let nothing = tr!("There is nothing to fetch at {0} (404), so it is not known whether there is a newer version", at);
    // While the project is not public, only those who are signed in to GitHub get there.
    ensure!(at.ends_with(&format!("/{REPO}/releases/latest/download")), nothing);
    let Some(program) = os::which("gh", &std::env::var("PATH").unwrap_or_default()) else {
        bail!(tr!("{0}. If only members may see the project: install GitHub's program `gh`, sign in with `gh auth login` and try again", nothing));
    };
    if gh(&program, &["auth", "status"]).is_err() {
        bail!(tr!("{0}. If only members may see the project: sign in with `gh auth login` and try again", nothing));
    }
    let tag = gh(&program, &["release", "view", "--repo", REPO, "--json", "tagName", "--jq", ".tagName"])
        .map_err(|e| anyhow::anyhow!(tr!("{0}. The program `gh` did not get there either: {1}", nothing, format!("{e:#}"))))?;
    let version = plain(&tag).with_context(|| tr!("the page with the versions gave an answer that makes no sense"))?;
    Ok(Release { version, from: From::Gh(program) })
}

impl Release {
    fn get(&self, name: &str, dir: &Path, show: &dyn Fn(u64, u64)) -> Result<PathBuf> {
        let to = dir.join(name);
        match &self.from {
            From::Folder(d) => {
                std::fs::copy(d.join(name), &to).with_context(|| tr!("fetching {0}", d.join(name).display()))?;
            }
            From::Web(at) => {
                // A newer one may come out between two files.
                let exact = at.strip_suffix("/latest/download").filter(|_| at.starts_with("https://github.com/"));
                let at = exact.map_or(at.clone(), |r| format!("{r}/download/v{}", self.version));
                fetch::download(&format!("{at}/{name}"), &to, show)?;
            }
            From::Gh(program) => {
                let (tag, d) = (format!("v{}", self.version), dir.to_string_lossy());
                gh(program, &["release", "download", &tag, "--repo", REPO, "--pattern", name, "--dir", &d, "--clobber"])?;
            }
        }
        Ok(to)
    }

    /// Fetch it, compare it with its checksum and see that it runs here.
    fn bring(&self, paths: &Paths, show: &dyn Fn(u64, u64)) -> Result<PathBuf> {
        let dir = paths.data.join("new");
        os::wipe(&dir)?;
        std::fs::create_dir_all(&dir)?;
        let r = (|| {
            let own = os::size_of(&os::real(&os::self_exe()?)?) >> 20;
            if let Some(free) = os::free_mb(&dir) {
                let need = 2 * own + 30;
                ensure!(free >= need, tr!("not enough room on the disk: this needs {0} MB, and {1} MB are free", need, free));
            }
            let name = archive();
            let file = self.get(&name, &dir, show)?;
            let sums = std::fs::read_to_string(self.get("SHA256SUMS", &dir, &|_, _| {})?)?;
            let want = sums.lines().find_map(|l| l.split_once(char::is_whitespace).filter(|(_, n)| n.trim_start_matches([' ', '*']) == name));
            let have = fetch::sums(&file)?.sha256;
            ensure!(
                want.is_some_and(|(s, _)| s.eq_ignore_ascii_case(&have)),
                tr!("the file from {0} does not match its checksum and was thrown away", name)
            );
            fetch::unpack(&file, &dir.join("files"), false)?;
            std::fs::remove_file(&file)?;
            let exe = dir.join("files").join(if cfg!(windows) { "rolica.exe" } else { "rolica" });
            ensure!(exe.is_file(), tr!("{0} does not run here", name));
            os::make_executable(&exe)?;
            let is = change::version_of(&exe)?;
            ensure!(is == self.version, tr!("version {0} was announced, but {1} came", self.version, is));
            Ok(exe)
        })();
        if r.is_err() {
            let _ = os::wipe(&dir);
        }
        r
    }
}

/// Whether there is something to do. An older one is never put in the place of a newer one.
fn wanted(r: &Release, again: bool) -> Result<bool> {
    ensure!(
        !older(&r.version, MINE),
        tr!("Version {0} is the newest that is published, and this one is {1}, which is newer. Nothing was changed.", r.version, MINE)
    );
    Ok(again || r.version != MINE)
}

/// Only one at a time fetches, and nobody while the fetched one is being put in place.
fn alone(paths: &Paths) -> Result<std::fs::File> {
    let f = std::fs::File::create(paths.data.join("update.lock"))?;
    ensure!(f.try_lock().is_ok(), tr!("Rolica is being changed right now; please wait a moment"));
    drop(Turn::needed(paths)?);
    Ok(f)
}

/// Hand over to the new program. It lives on when this one ends.
fn hand_over(exe: &Path) -> Command {
    let mut c = Command::new(exe);
    c.arg("install").env_remove("ROLICA_EXE").env_remove(os::TAG).stdin(Stdio::null());
    c
}

/// `rolica update`, also as `rolica setup install app`.
pub fn from_terminal(paths: &Paths, again: bool) -> Result<()> {
    use std::io::{IsTerminal, Write};
    change::not_for_agents()?;
    change::settle(paths)?;
    let _alone = alone(paths)?;
    let plainly = |e: anyhow::Error| anyhow::anyhow!(crate::plain::error(&e));
    let r = newest().map_err(plainly)?;
    if !wanted(&r, again)? {
        say!("Rolica {0} is the newest version.", MINE);
        // The icon may have been thrown away.
        return if os::has_app(&paths.home) || !os::program(&paths.home).exists() { Ok(()) } else { setup::announce(paths) };
    }
    say!("Fetching Rolica {0}", r.version);
    let live = std::io::stdout().is_terminal();
    let last = std::cell::Cell::new(Instant::now());
    let exe = r.bring(paths, &|done, total| {
        if live && total > 0 && last.get().elapsed().as_millis() > 200 {
            last.set(Instant::now());
            print!("\r\x1b[K{}/{} MB", done >> 20, total >> 20);
            let _ = std::io::stdout().flush();
        }
    });
    let exe = exe.map_err(plainly)?;
    if live {
        print!("\r\x1b[K");
    }
    match Client::connect(paths).map_or(0, |c| c.busy()) {
        0 => {}
        n => say!("{0} {0:agent|agents} at work will pause for a moment and then go on.", n),
    }
    let mut c = hand_over(&exe);
    // Ctrl C is for this one; the other knows how to end well.
    let status = c.status().with_context(|| tr!("running {0}", exe.display()))?;
    ensure!(status.success(), tr!("Rolica was not updated"));
    say!("Rolica {0} is ready.", r.version);
    Ok(())
}

/// What `update.check` says. With `known`, only what is known already.
pub async fn check(e: &Engine, known: bool) -> Result<Value> {
    let r = if known { None } else { Some(tokio::task::spawn_blocking(newest).await?) };
    let mut error = String::new();
    match r {
        Some(Ok(r)) => drop(e.newest.lock().unwrap().insert("app".into(), (Instant::now(), r.version))),
        Some(Err(e)) => error = crate::plain::error(&e),
        None => {}
    }
    let newest = e.newest.lock().unwrap().get("app").map(|(_, v)| v.clone());
    let progress = e.setups.lock().unwrap().get("app").cloned();
    Ok(json!({
        "version":MINE,"newest":newest,"update":newest.as_ref().is_some_and(|n| older(MINE, n)),"error":error,
        "busy":e.live.lock().unwrap().len(),"progress":progress,"last":change::last(&e.paths),
    }))
}

/// From the page. Ends with this very server, or with an error; false if there is nothing newer.
pub fn from_server(e: &Engine, again: bool, show: &dyn Fn(u64, u64), installing: &dyn Fn()) -> Result<bool> {
    let _alone = alone(&e.paths)?;
    let r = newest()?;
    if !wanted(&r, again)? {
        return Ok(false);
    }
    let exe = r.bring(&e.paths, show)?;
    installing();
    let log = e.paths.data.join("update.log");
    let out = std::fs::File::create(&log)?;
    let mut c = hand_over(&exe);
    c.current_dir(&e.paths.home).stdout(out.try_clone()?).stderr(out);
    os::detach(&mut c);
    let mut child = c.spawn().with_context(|| tr!("running {0}", exe.display()))?;
    // Either it stops this server, or it tells why it did not.
    let end = Instant::now() + Duration::from_secs(900);
    while Instant::now() < end {
        if let Some(s) = child.try_wait()? {
            let text = std::fs::read_to_string(&log).unwrap_or_default();
            let text = text.lines().rfind(|l| !l.trim().is_empty()).unwrap_or_default();
            ensure!(s.success(), "{}", if text.is_empty() { local(tr!("Rolica was not updated")) } else { text.into() });
            return Ok(true);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    bail!(tr!("this took too long"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_is_only_a_version() {
        assert_eq!(plain("v1.2.0\n").as_deref(), Some("1.2.0"));
        assert_eq!(plain("1.2.0-rc.1").as_deref(), Some("1.2.0-rc.1"));
        for bad in ["", "latest", "1", "../1.0", "1.0/../..", "<!DOCTYPE html>", "1.0 ; x"] {
            assert_eq!(plain(bad), None, "{bad}");
        }
    }

    #[test]
    fn never_back_to_an_older_one() {
        let r = |v: &str| Release { version: v.into(), from: From::Folder("/".into()) };
        assert!(wanted(&r("999.0.0"), false).unwrap() && !wanted(&r(MINE), false).unwrap() && wanted(&r(MINE), true).unwrap());
        assert!(wanted(&r("0.0.1"), false).is_err() && wanted(&r("0.0.1"), true).is_err());
    }

    #[test]
    fn a_missing_page_is_told_apart_from_no_network() {
        let lost = |n| anyhow::Error::from(ureq::Error::StatusCode(n)).context("fetching");
        assert!(is_missing(&lost(404)) && !is_missing(&lost(503)));
        assert!(!is_missing(&anyhow::Error::from(ureq::Error::HostNotFound)));
    }
}
