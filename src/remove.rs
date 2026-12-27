//! Taking Rolica off this computer: with its data, or so that installing it again goes on where it was.
//!
//! What belongs to the user is never touched: their projects, `~/Rolica`, the CLIs and the logins these keep themselves.
use crate::{
    change::{self, Journal, Stage, Turn},
    config::{Config, Paths},
    git::Repo,
    lang::local,
    logins::Logins,
    model::*,
    os, sandbox, setup,
    vault::Vault,
};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

/// What Rolica puts into its two folders. Only where such a folder is a link to one of the user's is this asked.
/// All that Rolica itself puts into its two folders, or how it begins. What is not here is not saved, and may be the user's.
pub const SETTINGS: &[&str] = &[
    "bundles",
    "config.toml",
    "context.md",
    "fixes.toml",
    "hooks.toml",
    "mcps.toml",
    "plugins",
    "recipes",
    "roles",
    "skills",
    "store.toml",
    "vault.key",
];
const DATA: &[&str] = &[
    "attached",
    "backups",
    "cache",
    "change",
    "changed",
    "check",
    "daemon.json",
    "folders",
    "installed",
    "leader.token",
    "limits",
    "lists",
    "lock",
    "login",
    "logins",
    "new",
    "origins.json",
    "placed.json",
    "places",
    "plugin-data",
    "rolica.",
    "runs",
    "secrets.toml",
    "setup",
    "shared",
    "stage",
    "tools",
    "uninstall.log",
    "unix",
    "update",
    "user.token",
    "vault.",
    "views",
    "worktrees",
];

/// The records, without changing anything: the server may be running, or be of another version.
fn records(paths: &Paths) -> Result<Vec<(String, Value)>> {
    if !paths.db().exists() {
        return Ok(vec![]);
    }
    let c = Connection::open_with_flags(paths.db(), OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    c.busy_timeout(Duration::from_secs(10))?;
    let mut q = c.prepare("SELECT kind, data FROM entity WHERE kind IN (?1, ?2, ?3)")?;
    let rows = q.query_map([Project::KIND, Mission::KIND, Task::KIND], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    Ok(rows.flatten().filter_map(|(k, d)| Some((k, serde_json::from_str(&d).ok()?))).collect())
}

fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}

/// The user's repositories, with the branches that Rolica made there.
struct Work {
    repo: Repo,
    path: String,
    name: String,
    base: String,
    branches: Vec<String>,
}

fn repositories(all: &[(String, Value)]) -> Vec<Work> {
    let mut out = vec![];
    for (_, p) in all.iter().filter(|(k, p)| k == Project::KIND && matches!(text(p, "kind"), "git" | "")) {
        let mut branches: Vec<String> = vec![];
        for (k, v) in all {
            if k == Mission::KIND {
                let parts = v["parts"].as_array().into_iter().flatten().filter(|x| x["project"] == p["id"]);
                branches.extend(parts.map(|x| text(x, "branch").to_string()));
            } else if k == Task::KIND && v["project"] == p["id"] {
                branches.push(text(v, "branch").into());
            }
        }
        branches.retain(|b| b.starts_with("rolica/"));
        branches.sort();
        branches.dedup();
        let path = text(p, "path").to_string();
        out.push(Work { repo: Repo::new(&path), path, name: text(p, "name").into(), base: text(p, "base_branch").into(), branches });
    }
    out
}

/// Git runs in the background of a thread that may wait.
fn wait<T>(f: impl Future<Output = T>) -> Result<T> {
    Ok(tokio::runtime::Builder::new_current_thread().enable_all().build()?.block_on(f))
}

impl Work {
    /// All branches with Rolica's name: those whose work is in the user's branch, and the others.
    async fn sorted(&self) -> Result<(Vec<String>, Vec<String>)> {
        let list = |s: String| s.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect::<Vec<_>>();
        let all = list(self.repo.git(&["for-each-ref", "--format=%(refname:short)", "refs/heads/rolica/"]).await?);
        let mut merged = vec![];
        if !self.base.is_empty() && !all.is_empty() {
            let base = format!("--merged=refs/heads/{}", self.base);
            // Without its base nobody knows, and then all of them stay.
            merged = self.repo.git(&["for-each-ref", &base, "--format=%(refname:short)", "refs/heads/rolica/"]).await.map(list).unwrap_or_default();
        }
        // One that the user made under such a name is theirs.
        merged.retain(|b| self.branches.contains(b));
        let others = all.into_iter().filter(|b| !merged.contains(b)).collect();
        Ok((merged, others))
    }

    /// Working copies that belong to Rolica.
    async fn copies(&self, ours: &Path) -> Vec<PathBuf> {
        let said = self.repo.git(&["worktree", "list", "--porcelain"]).await.unwrap_or_default();
        said.lines().filter_map(|l| l.strip_prefix("worktree ")).map(PathBuf::from).filter(|p| p.starts_with(ours)).collect()
    }
}

/// Links in the user's folder of programs that lead to what Rolica fetched.
fn links(paths: &Paths) -> Vec<PathBuf> {
    let tools = paths.tools();
    let all = std::fs::read_dir(paths.home.join(".local/bin")).into_iter().flatten().flatten().map(|e| e.path());
    let ours = |p: &PathBuf| {
        if cfg!(windows) {
            // There it is a second name of the same file, or a copy.
            let Some(name) = p.file_name() else { return false };
            return p.is_file() && find(&tools, name, 4).iter().any(|t| os::same_content(t, p));
        }
        let to = std::fs::read_link(p).map(|t| p.parent().unwrap_or(p).join(t));
        to.is_ok_and(|t| t.starts_with(&tools) || os::real(&t).is_ok_and(|t| t.starts_with(&tools)))
    };
    all.filter(ours).collect()
}
fn find(dir: &Path, name: &std::ffi::OsStr, depth: usize) -> Vec<PathBuf> {
    let mut out = vec![];
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.file_name() == name {
            out.push(e.path());
        } else if depth > 0 && e.file_type().is_ok_and(|t| t.is_dir()) {
            out.extend(find(&e.path(), name, depth - 1));
        }
    }
    out
}

/// What there is, before anything is done.
pub fn look(paths: &Paths) -> Result<Value> {
    let all = records(paths)?;
    let project = |v: &Value| {
        let p = all.iter().find(|(k, p)| k == Project::KIND && p["id"] == v["project"]);
        p.map(|(_, p)| if text(p, "kind") == "desk" { tr!("No project").into() } else { text(p, "name").to_string() }).unwrap_or_default()
    };
    let (mut results, mut open) = (vec![], vec![]);
    for (_, m) in all.iter().filter(|(k, _)| k == Mission::KIND) {
        let row = json!({"id":m["id"],"title":m["title"],"project":project(m)});
        match serde_json::from_value::<MissionStatus>(m["status"].clone()) {
            Ok(MissionStatus::InReview | MissionStatus::Merging) => results.push(row),
            Ok(s) if s.is_open() => open.push(row),
            _ => {}
        }
    }
    let mut branches = vec![];
    for w in repositories(&all) {
        for b in wait(w.sorted())?.map(|s| s.1).unwrap_or_default() {
            branches.push(json!({"project":w.name,"path":w.path,"branch":b}));
        }
    }
    let size = |p: &Path| os::size_of(p);
    let program = os::program(&paths.home);
    let (config, data, tools) = (size(&paths.config), size(&paths.data), size(&paths.tools()));
    Ok(json!({
        "results":results,"open":open,"branches":branches,
        "program":program,"config":paths.config,"data":paths.data,
        "program_bytes":size(&program),"data_bytes":if paths.config == paths.data { data } else { config + data },"tools_bytes":tools,
        "links":links(paths),
    }))
}

/// Do it. What could not be done is told and does not keep the rest from being done.
pub fn go(paths: &Paths, erase: bool) -> Result<Vec<String>> {
    change::not_for_agents()?;
    let _turn = Turn::needed(paths)?;
    os::hold_on();
    if !erase {
        // What stays has to be whole.
        change::finish(paths)?;
        if !paths.data.exists() {
            return Ok(vec![]); // that was an uninstallation itself
        }
    } else {
        apart(paths)?;
    }
    // An update that was cut short is of no interest any more, unless this does not come about either.
    let before = Journal::read(paths);
    let mut j = Journal::new(env!("CARGO_PKG_VERSION"), "");
    j.erase = erase;
    j.enter(paths, Stage::Stop)?;
    let lock = change::stop(paths).inspect_err(|_| {
        let _ = match before {
            Some(mut b) => b.enter(paths, b.stage),
            None => Journal::close(paths),
        };
    })?;
    j.enter(paths, Stage::Remove)?;
    Ok(steps(paths, erase, lock))
}

/// One that was cut short.
pub fn resume(paths: &Paths, erase: bool) -> Result<()> {
    eprintln!("{}", local(tr!("Taking Rolica off this computer was interrupted; finishing it…")));
    let lock = change::stop(paths)?;
    for l in steps(paths, erase, lock) {
        eprintln!("  {}", local(&l));
    }
    Ok(())
}

/// Whoever put a project into Rolica's own folder must not lose it.
fn apart(paths: &Paths) -> Result<()> {
    for (_, p) in records(paths)?.iter().filter(|(k, _)| k == Project::KIND) {
        let at = Path::new(text(p, "path"));
        let at = os::real(at).unwrap_or(at.into());
        let inside = [&paths.data, &paths.config].iter().any(|d| at.starts_with(d));
        ensure!(!inside, tr!("the project {0} lies in Rolica's own folder: {1}. Move it elsewhere first", text(p, "name"), at.display()));
    }
    Ok(())
}

fn steps(paths: &Paths, erase: bool, lock: std::fs::File) -> Vec<String> {
    let mut left: Vec<String> = vec![];
    let mut fail = |what: String, r: Result<()>| {
        if let Err(e) = r {
            left.push(format!("{what}: {e:#}"));
        }
    };
    let all = records(paths).unwrap_or_default();
    let cfg = Config::load(paths).unwrap_or_default();
    if erase {
        for w in repositories(&all) {
            if !Path::new(&w.path).join(".git").exists() {
                continue; // moved away or not connected now; what is left there does no harm
            }
            let r = wait(async {
                for c in w.copies(&paths.worktrees()).await {
                    w.repo.remove_worktree(&c).await?;
                }
                w.repo.try_git(&["worktree", "prune"]).await?;
                for b in w.sorted().await?.0 {
                    // The gentle way, which keeps the one that the user works on now.
                    w.repo.try_git(&["branch", "-d", "-q", "--", &b]).await?;
                }
                Ok(())
            });
            fail(w.path.clone(), r.and_then(|r| r));
        }
    }
    let mut marked: Vec<PathBuf> = cfg.hidden_paths.iter().chain(&cfg.cache_dirs).map(|p| paths.home.join(p)).collect();
    marked.extend(cfg.harness.values().flat_map(|h| h.state_dirs.iter().map(|d| paths.home.join(d))));
    marked.extend(all.iter().filter(|(k, _)| k == Project::KIND).map(|(_, p)| PathBuf::from(text(p, "path"))));
    fail(tr!("the marks on folders").into(), sandbox::let_go(&paths.data, &marked, &paths.home));

    let vault = Arc::new(Vault::new(paths, cfg.key_in_file));
    fail(tr!("logins in memory").into(), Logins::new(paths, vault.clone()).clear(!erase));
    for l in os::remove_app(&paths.home, &setup::placed(paths)) {
        fail(l, Ok(()));
    }
    if erase {
        for l in links(paths) {
            fail(l.display().to_string(), os::wipe(&l).map_err(Into::into));
        }
        fail(tr!("the key in the password store").into(), vault.throw_away());
    }
    // Before the data: without the program nobody can begin new data. A session of Claude Code would do so at once.
    let program = os::program(&paths.home);
    fail(program.display().to_string(), os::remove_program(&program));
    for f in ["installed", "placed.json", "daemon.json", "new", "changed.json", "update.log", "update.lock"] {
        fail(f.into(), os::wipe(&paths.data.join(f)).map_err(Into::into));
    }
    if !erase {
        fail("change.json".into(), Journal::close(paths));
        return left;
    }
    drop(lock);
    let named = Paths::named().unwrap_or((paths.config.clone(), paths.data.clone()));
    let links = [named.0.clone(), named.1.clone()];
    for (name, real, inside) in [(named.0, &paths.config, SETTINGS), (named.1, &paths.data, DATA)] {
        fail(real.display().to_string(), erase_folder(&name, real, inside));
    }
    // Links that lead nowhere any more, also when both led to the same place.
    for name in links.iter().filter(|n| n.is_symlink() && !n.exists()) {
        let _ = os::wipe(name);
    }
    if let Some(root) = std::env::var_os("ROLICA_HOME") {
        let _ = std::fs::remove_dir(root); // only when it is empty
    }
    left
}

/// One of Rolica's own two folders. Where the user made it a link, only what is Rolica's goes from the folder behind it.
fn listed(list: &[&str], name: &str) -> bool {
    list.iter().any(|i| name == *i || i.ends_with('.') && name.starts_with(i) || name.strip_prefix(i).is_some_and(|r| r.starts_with(['.', '-'])))
}
fn erase_folder(name: &Path, real: &Path, inside: &[&str]) -> Result<()> {
    // The user chose this place, and may have other things there.
    let linked = name.is_symlink() || std::env::var_os("ROLICA_HOME").is_some();
    let once = || -> Result<()> {
        if !linked {
            return Ok(os::wipe(real)?);
        }
        for e in std::fs::read_dir(real)?.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if listed(inside, &n) {
                os::wipe(&e.path())?;
            }
        }
        if std::fs::remove_dir(real).is_ok() {
            os::wipe(name)?;
        }
        Ok(())
    };
    // Something that is just ending may still write there.
    for _ in 0..20 {
        if once().is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    once()
}

/// Where settings and data are. On macOS that is one folder.
fn places(paths: &Paths) -> String {
    let mut all = vec![os::tilde(&paths.config, &paths.home), os::tilde(&paths.data, &paths.home)];
    all.dedup();
    all.join(", ")
}

/// What is said before and after, line by line.
fn lines(paths: &Paths, v: &Value, erase: bool) -> Vec<String> {
    let mb = |k: &str| v[k].as_u64().unwrap_or(0).div_ceil(1 << 20);
    let home = |p: &Value| os::tilde(Path::new(p.as_str().unwrap_or("")), &paths.home);
    let mut out = vec![tr!("The program and its icon, and what was added for them to the files of your shells ({0} MB)", mb("program_bytes"))];
    if erase {
        out.push(tr!("Conversations, settings, logins kept by Rolica, undo history and backups: {0} ({1} MB)", places(paths), mb("data_bytes")));
        out.extend(v["links"].as_array().into_iter().flatten().map(|l| tr!("The command {0}, which Rolica fetched", home(l))));
        out.push(tr!("Working copies and finished branches of Rolica in your projects").into());
    }
    out
}

/// The command `rolica uninstall`.
pub struct Wish {
    /// Nothing means that it asks.
    pub erase: Option<bool>,
    pub yes: bool,
    pub dry: bool,
}

pub fn from_terminal(paths: &Paths, w: Wish) -> Result<()> {
    use std::io::IsTerminal;
    change::not_for_agents()?;
    let v = look(paths)?;
    let person = std::io::stdin().is_terminal();
    let list = |title: &str, l: &Value| {
        let l = l.as_array().cloned().unwrap_or_default();
        if !l.is_empty() {
            println!("{}", local(title));
            for x in &l {
                println!("  - {} · {}", local(text(x, "title")), local(text(x, "project")));
            }
        }
    };
    list(tr!("Results that you have not taken yet:"), &v["results"]);
    list(tr!("Work that is not finished:"), &v["open"]);
    ensure!(person || w.yes || w.dry, tr!("nobody is here to answer; add --yes, and --keep-data or --delete-data"));
    let erase = match w.erase {
        Some(e) => e,
        None if w.yes || w.dry => false,
        None => {
            let mb = v["data_bytes"].as_u64().unwrap_or(0).div_ceil(1 << 20);
            say!("1. Keep my data ({0} MB). Installing Rolica again goes on where you left off.\n2. Delete everything of Rolica.", mb);
            crate::terminal::line(tr!("Number, or Enter for 1:"))? == "2"
        }
    };
    say!("This goes away:");
    for l in lines(paths, &v, erase) {
        println!("  - {}", local(&l));
    }
    if !erase {
        say!("This stays: {0}", places(paths));
    }
    say!("Your projects, the folder Rolica in your personal folder, and the AI programs with their own logins are never touched.");
    let branches = v["branches"].as_array().cloned().unwrap_or_default();
    if !branches.is_empty() {
        say!("These branches hold work that is in none of yours yet. They stay:");
        for b in &branches {
            println!("  - {}: {}", text(b, "path"), text(b, "branch"));
        }
    }
    if w.dry {
        say!("Nothing was changed.");
        return Ok(());
    }
    if !w.yes {
        let sure = if erase {
            // Enter alone must not do this.
            let word = tr!("delete");
            crate::terminal::is(&crate::terminal::line(&tr!("This cannot be undone. To delete everything, type: {0}", word))?, &[word])
        } else {
            crate::terminal::yes(tr!("Take Rolica off this computer?"))?
        };
        if !sure {
            say!("Nothing was changed.");
            return Ok(());
        }
    }
    let left = go(paths, erase)?;
    if !left.is_empty() {
        say!("Rolica is off this computer, but this could not be tidied up:");
        left.iter().for_each(|l| println!("  - {}", local(l)));
        if !person {
            os::notify("Rolica", &local(tr!("Rolica is off this computer, but this could not be tidied up:")));
        }
        return Ok(());
    }
    if erase {
        say!("Rolica and all its data are off this computer.");
    } else {
        say!("Rolica is off this computer. Your data waits in {0} for the day you install it again.", os::tilde(&paths.data, &paths.home));
    }
    Ok(())
}

/// From the page: another process does it, because it ends this one. Comes back when that has begun, or with the reason why not.
pub fn from_server(paths: &Paths, erase: bool) -> Result<()> {
    if erase {
        apart(paths)?;
    }
    drop(Turn::needed(paths)?);
    let log = std::env::temp_dir().join(format!("rolica-{}.log", std::process::id()));
    let _ = std::fs::remove_file(&log);
    let out = os::create_private(&log)?;
    let mut c = std::process::Command::new(os::self_exe()?);
    c.args(["uninstall", "--yes", if erase { "--delete-data" } else { "--keep-data" }]);
    c.current_dir(&paths.home).env_remove(os::TAG).stdin(std::process::Stdio::null()).stdout(out.try_clone()?).stderr(out);
    os::detach(&mut c);
    let mut child = c.spawn().context("uninstall")?;
    let mut r = Ok(());
    for _ in 0..600 {
        std::thread::sleep(Duration::from_millis(50));
        if let Some(s) = child.try_wait()? {
            let said = std::fs::read_to_string(&log).unwrap_or_default();
            r = if s.success() { Ok(()) } else { Err(anyhow::anyhow!("{}", said.trim())) };
            break;
        }
        // From here on it goes by itself.
        if Journal::read(paths).is_some_and(|j| j.stage == Stage::Stop && j.to.is_empty()) {
            break;
        }
    }
    let _ = std::fs::remove_file(&log);
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A name that is missing in the lists would not be in the copies before an update, and be left behind by an uninstallation.
    #[test]
    fn the_lists_name_everything() {
        let name = regex::Regex::new(r#"(?:\.|\b)(config|data)(?:\(\))?\s*\.join\((?:format!\()?"([a-z][^"/{]*)"#).unwrap();
        let mut seen = 0;
        for f in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap().flatten().filter(|f| f.path().is_file()) {
            // There it is the folder where every program has its settings.
            if f.file_name() == "shells.rs" {
                continue;
            }
            let text = std::fs::read_to_string(f.path()).unwrap();
            for c in name.captures_iter(text.split("#[cfg(test)]\nmod ").next().unwrap()) {
                let list = if &c[1] == "config" { SETTINGS } else { DATA };
                assert!(listed(list, &c[2]), "{} of {:?} is not in the list", &c[2], f.file_name());
                seen += 1;
            }
        }
        assert!(seen > 40, "{seen}");
    }
}
