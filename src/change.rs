//! Putting another Rolica in the place of the one that is here, and going back by itself when that fails.
//!
//! The program that comes does this, not the one that goes, so whoever still has an early version is protected as well.
//! What it is about to do stands in a journal, so that after a power cut the next start finishes it or goes back.
use crate::{
    config::Paths,
    lang::{self, local},
    os,
    remove::SETTINGS,
    setup,
    terminal::{Client, Server},
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs::File,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const MINE: &str = env!("CARGO_PKG_VERSION");
/// How many states from before a change are kept.
const KEEP: usize = 2;
/// The program, inside of such a state.
const PROGRAM: &str = if cfg!(windows) { "rolica.exe" } else { "rolica" };

/// What is being done. Up to `Backup` nothing has changed yet.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Stop,
    Backup,
    /// The program is being replaced.
    Swap,
    /// The new one has to show that it runs.
    Start,
    /// The data goes back to what it was.
    Back,
    /// The data is back, now the program.
    Program,
    /// Rolica is being taken off this computer.
    Remove,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Journal {
    pub stage: Stage,
    pub from: String,
    pub to: String,
    /// The state from before.
    pub backup: String,
    /// Why it goes back.
    pub why: String,
    /// When Rolica is taken away: its data as well.
    pub erase: bool,
}

impl Journal {
    pub fn new(from: &str, to: &str) -> Journal {
        Journal { stage: Stage::Stop, from: from.into(), to: to.into(), backup: String::new(), why: String::new(), erase: false }
    }
    fn at(paths: &Paths) -> PathBuf {
        paths.data.join("change.json")
    }
    pub fn read(paths: &Paths) -> Option<Journal> {
        serde_json::from_slice(&std::fs::read(Self::at(paths)).ok()?).ok()
    }
    pub fn enter(&mut self, paths: &Paths, stage: Stage) -> Result<()> {
        self.stage = stage;
        // Always as long, so that a full disk still lets the next stage be written over this one.
        let text = format!("{:<4096}", serde_json::to_string(self)?);
        os::write_private(&Self::at(paths), text.as_bytes()).or_else(|e| {
            let over = |f: File| std::io::Write::write_all(&mut &f, text.as_bytes()).and_then(|_| f.sync_all());
            File::options().write(true).open(Self::at(paths)).and_then(over).map_err(|_| e)
        })?;
        sync_dir(&paths.data);
        die_at(stage);
        Ok(())
    }
    pub fn close(paths: &Paths) -> Result<()> {
        os::wipe(&Self::at(paths))?;
        sync_dir(&paths.data);
        Ok(())
    }
}

/// For tests: what a power cut at this point would do.
fn die_at(stage: Stage) {
    if std::env::var("ROLICA_DIE_AT").is_ok_and(|s| json!(stage) == json!(s)) {
        std::process::abort();
    }
}

/// Only one at a time changes this installation. The system gives the place free when its holder ends, however it ends.
pub struct Turn(#[allow(dead_code)] File);
impl Turn {
    pub fn take(paths: &Paths) -> Option<Turn> {
        let f = File::create(paths.data.join("change.lock")).ok()?;
        f.try_lock().is_ok().then_some(Turn(f))
    }
    pub fn needed(paths: &Paths) -> Result<Turn> {
        Self::take(paths).context(tr!("Rolica is being changed right now; please wait a moment"))
    }
}

/// An agent works for the user, and does not decide which Rolica runs or whether it stays.
pub fn not_for_agents() -> Result<()> {
    ensure!(std::env::var_os(os::TAG).is_none(), tr!("only you can do this, not an agent"));
    Ok(())
}

fn sync_dir(d: &Path) {
    // Windows does not open folders this way, and does not need it.
    let _ = File::open(d).and_then(|f| f.sync_all());
}

/// Copy a file and wait until it is on the disk.
/// Down to the disk with it. Windows does that only for one that may write, which a read-only file does not allow.
fn flush(f: &Path) -> Result<()> {
    match File::options().write(true).open(f) {
        Ok(f) => f.sync_all()?,
        Err(_) if cfg!(windows) => {}
        Err(_) => File::open(f)?.sync_all()?,
    }
    Ok(())
}
fn copy_file(from: &Path, to: &Path) -> Result<()> {
    std::fs::copy(from, to).with_context(|| format!("copy {}", from.display()))?;
    flush(to)
}

/// What a program calls its version. It has to run for that.
pub fn version_of(exe: &Path) -> Result<String> {
    let mut c = std::process::Command::new(exe);
    c.arg("--version")
        .env_remove("ROLICA_EXE")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    os::no_window_std(&mut c);
    let mut child = c.spawn().with_context(|| tr!("{0} does not run here", exe.display()))?;
    let end = Instant::now() + Duration::from_secs(60);
    let status = loop {
        match child.try_wait()? {
            Some(s) => break s,
            None if Instant::now() > end => {
                let _ = child.kill();
                bail!(tr!("{0} does not run here", exe.display()));
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    let said = std::io::read_to_string(child.stdout.take().context("stdout")?).unwrap_or_default();
    let version = said.split_whitespace().last().filter(|v| v.starts_with(|c: char| c.is_ascii_digit()));
    ensure!(status.success() && said.starts_with("rolica "), tr!("{0} does not run here", exe.display()));
    Ok(version.with_context(|| tr!("{0} does not run here", exe.display()))?.into())
}

/// The version that is installed, or nothing.
pub fn installed(paths: &Paths) -> Option<String> {
    let to = os::program(&paths.home);
    if !to.is_file() {
        return None;
    }
    let noted = || std::fs::read_to_string(paths.data.join("installed")).map(|s| s.trim().to_string());
    // One that does not even run any more should be replaced.
    Some(version_of(&to).ok().or_else(|| noted().ok()).unwrap_or_default())
}

// ---- the server ---------------------------------------------------------------

/// Let the server end, and keep its place so that nobody starts it again: a session of Claude Code does so by itself.
pub fn stop(paths: &Paths) -> Result<File> {
    let lock = File::create(paths.data.join("lock"))?;
    let end = Instant::now() + Duration::from_secs(120);
    let mut asked: Option<Instant> = None;
    while lock.try_lock().is_err() {
        ensure!(Instant::now() < end, tr!("Rolica has not stopped completely, please try again"));
        if asked.is_none_or(|a| a.elapsed().as_secs() > 15)
            && let Some(c) = Client::connect(paths)
        {
            let _ = c.shutdown();
            asked = Some(Instant::now());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = std::fs::remove_file(paths.daemon_file());
    Ok(lock)
}

/// Start the server from `exe` and see that it stays, with the version that it should have.
fn wake(paths: &Paths, exe: &Path, want: Option<&str>) -> Result<()> {
    let end = Instant::now() + Duration::from_secs(180);
    let right = |c: &Client| want.is_none_or(|w| c.version == w);
    for _ in 0..5 {
        let mut s = Server::start(paths, exe)?;
        let mut other = false;
        loop {
            std::thread::sleep(Duration::from_millis(100));
            if let Some(c) = Client::connect(paths) {
                if !right(&c) {
                    // A session of Claude Code that knows another program was quicker.
                    drop(stop(paths)?);
                    break;
                }
                std::thread::sleep(Duration::from_millis(1500));
                if Client::connect(paths).is_some_and(|c| right(&c)) {
                    return Ok(());
                }
            }
            if s.ended() {
                // Somebody else may have started the same one just before.
                if File::create(paths.data.join("lock"))?.try_lock().is_err() {
                    other = true;
                } else if other {
                    break;
                } else {
                    bail!(tr!("Rolica {0} does not start: {1}", want.unwrap_or_default(), s.why()));
                }
            }
            if Instant::now() > end {
                s.end();
                bail!(tr!("Rolica {0} does not start: {1}", want.unwrap_or_default(), local(tr!("this took too long"))));
            }
        }
    }
    bail!(tr!("Rolica {0} does not start: {1}", want.unwrap_or_default(), local(tr!("another version keeps starting"))))
}

// ---- states from before ---------------------------------------------------------

fn backups(paths: &Paths) -> PathBuf {
    paths.data.join("backups")
}

/// Their names, the newest first.
fn kept(paths: &Paths) -> Vec<String> {
    let mut all: Vec<String> = std::fs::read_dir(backups(paths))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| !n.ends_with(".part"))
        .collect();
    let when = |n: &String| n.split('-').next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
    all.sort_by_key(|n| std::cmp::Reverse((when(n), n.clone())));
    all
}

/// What there is, for people and for `rolica restore`.
pub fn list(paths: &Paths) -> Vec<Value> {
    let note = |n: &String| {
        let v: Value = serde_json::from_slice(&std::fs::read(backups(paths).join(n).join("note.json")).ok()?).ok()?;
        Some(json!({"id":n,"at":v["at"],"version":v["version"],"bytes":os::size_of(&backups(paths).join(n))}))
    };
    kept(paths).iter().filter_map(note).collect()
}

/// Keep the newest and the one in use.
fn prune(paths: &Paths, used: &str) {
    for n in kept(paths).iter().skip(KEEP).filter(|n| *n != used) {
        let _ = os::wipe(&backups(paths).join(n));
    }
    half_done(paths);
}
fn half_done(paths: &Paths) {
    for e in std::fs::read_dir(backups(paths)).into_iter().flatten().flatten() {
        if e.file_name().to_string_lossy().ends_with(".part") {
            let _ = os::wipe(&e.path());
        }
    }
}

/// The settings with what links there lead to, except the key: next to the data it would open what is encrypted there.
/// Of the folder with the settings only these: on macOS the data lies in the same one.
fn copy_config(from: &Path, to: &Path, depth: usize) -> Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)?.flatten() {
        let (p, name) = (e.path(), e.file_name());
        let name = name.to_string_lossy().into_owned();
        if depth == 0 && (name == "vault.key" || !SETTINGS.contains(&&*name)) {
            continue;
        }
        if p.is_file() {
            copy_file(&p, &to.join(name))?;
        } else if p.is_dir() && depth < 6 {
            copy_config(&p, &to.join(name), depth + 1)?;
        }
    }
    Ok(())
}

/// Bring settings back. Files that are the same stay, and a link of the user's stays a link.
fn return_config(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)?.flatten() {
        let (p, there) = (e.path(), to.join(e.file_name()));
        if p.is_dir() {
            return_config(&p, &there)?;
        } else if std::fs::read(&p).ok() != std::fs::read(&there).ok() {
            os::write_private(&os::real(&there).unwrap_or(there), &std::fs::read(&p)?)?;
        }
    }
    Ok(())
}

/// Put away the program, the data and the settings as they are, while no server runs. The encrypted logins stay out of
/// it: they are renewed all the time, and an old one would sign the user out.
fn save(paths: &Paths, version: &str) -> Result<String> {
    let name = |at: u64| format!("{at}-{}", if version.is_empty() { MINE } else { version });
    let mut at = std::time::UNIX_EPOCH.elapsed()?.as_secs();
    while backups(paths).join(name(at)).exists() {
        at += 1;
    }
    let id = name(at);
    let (part, whole) = (backups(paths).join(format!("{id}.part")), backups(paths).join(&id));
    half_done(paths);
    std::fs::create_dir_all(&part)?;
    os::private_dir(&backups(paths))?;
    for f in ["rolica.db", "rolica.db-wal"] {
        if paths.data.join(f).metadata().is_ok_and(|m| m.len() > 0) {
            copy_file(&paths.data.join(f), &part.join(f))?;
        }
    }
    // One file is easier to bring back than two. A damaged one stays as it is.
    if part.join("rolica.db-wal").exists() {
        let _ = rusqlite::Connection::open(part.join("rolica.db")).and_then(|c| c.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())));
        flush(&part.join("rolica.db"))?;
    }
    let program = os::program(&paths.home);
    if program.is_file() {
        // The same file under a second name costs nothing. The next one replaces the first name only.
        let program = os::real(&program)?;
        std::fs::hard_link(&program, part.join(PROGRAM)).or_else(|_| copy_file(&program, &part.join(PROGRAM)).map_err(std::io::Error::other))?;
    }
    copy_config(&paths.config, &part.join("config"), 0)?;
    let files: Vec<&str> = ["rolica.db", "rolica.db-wal"].into_iter().filter(|f| part.join(f).exists()).collect();
    os::write_private(&part.join("note.json"), json!({"version":version,"at":crate::model::now(),"files":files}).to_string().as_bytes())?;
    sync_dir(&part);
    std::fs::rename(&part, &whole)?;
    sync_dir(&backups(paths));
    Ok(id)
}

/// Make data and settings what they were. What is there now goes to `after`, once. Can be done again from the beginning.
fn return_data(paths: &Paths, from: &Path, after: Option<&Path>) -> Result<()> {
    if let Some(a) = after {
        std::fs::create_dir_all(a)?;
    }
    // Where there was no room for a second one, the backup gave its own away, and that is on its way here, or here.
    let note: Value = std::fs::read(from.join("note.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let taken = |name: &String| note["files"].as_array().is_some_and(|l| l.contains(&json!(name))) && !from.join(name).exists();
    for end in ["", "-wal", "-shm"] {
        let name = format!("rolica.db{end}");
        if taken(&name) {
            continue;
        }
        let now = paths.data.join(&name);
        match after.map(|a| a.join(&name)).filter(|a| !a.exists()) {
            Some(a) if now.exists() => std::fs::rename(&now, a)?,
            _ => os::wipe(&now)?,
        }
    }
    // First what belongs to the file, then the file.
    for end in ["-wal", ""] {
        let name = format!("rolica.db{end}");
        let (half, moved) = (paths.data.join(format!("{name}.back")), paths.data.join(format!("{name}.moved")));
        if from.join(&name).exists() {
            match copy_file(&from.join(&name), &half) {
                Ok(()) => std::fs::rename(&half, paths.data.join(&name))?,
                Err(e) => {
                    let _ = std::fs::remove_file(&half);
                    std::fs::rename(from.join(&name), &moved).map_err(|_| e)?;
                }
            }
        }
        if moved.exists() {
            std::fs::rename(&moved, paths.data.join(&name))?;
        }
    }
    sync_dir(&paths.data);
    return_config(&from.join("config"), &paths.config)
}

/// Bring back one of these states. The program stays unless it is asked for.
pub fn restore(paths: &Paths, id: &str, program: bool) -> Result<()> {
    not_for_agents()?;
    let _turn = Turn::needed(paths)?;
    finish(paths)?;
    let Some(b) = list(paths).into_iter().find(|b| b["id"] == id) else {
        bail!(tr!("there is no backup called {0}; to see them: rolica restore --list", id));
    };
    let version = b["version"].as_str().unwrap_or_default();
    ensure!(
        program || !setup::older(MINE, version),
        tr!("this backup is from Rolica {0}, which is newer; add --program to bring that back as well", version)
    );
    let lock = File::create(paths.data.join("lock"))?;
    ensure!(lock.try_lock().is_ok(), tr!("Rolica is running; run `rolica stop` first"));
    room(paths, 0)?;
    let from = backups(paths).join(id);
    let had = installed(paths).unwrap_or_default();
    let aside = save(paths, &had)?;
    let mut j = Journal::new(if program { version } else { "" }, &had);
    j.backup = id.into();
    j.enter(paths, Stage::Back)?;
    return_data(paths, &from, None)?;
    return_program(paths, &mut j)?;
    Journal::close(paths)?;
    // The one that was brought back counts as the newest of them.
    for n in kept(paths).iter().filter(|n| **n != aside && *n != id) {
        let _ = os::wipe(&backups(paths).join(n));
    }
    say!("Data and settings are back as they were on {0}. The state from before is kept: rolica restore {1}", day(&b["at"]), aside);
    Ok(())
}

/// A time as people read it.
pub fn day(at: &Value) -> String {
    let t = at.as_str().and_then(|s| s.parse().ok());
    t.map_or_else(|| at.to_string(), crate::model::day)
}

// ---- the change -------------------------------------------------------------------

/// Room for the state from before, the new program and what a new version may do to the data.
fn room(paths: &Paths, program: u64) -> Result<()> {
    let to = os::program(&paths.home);
    let data: u64 = ["", "-wal"].iter().map(|e| os::size_of(&paths.data.join(format!("rolica.db{e}")))).sum();
    let settings: u64 = SETTINGS.iter().map(|s| os::size_of(&paths.config.join(s))).sum();
    let need = ((program + os::size_of(&to) + 3 * data + settings) >> 20) + 30;
    let bin = to.ancestors().find(|d| d.exists()).unwrap_or(&to).to_path_buf();
    for (dir, need) in [(&paths.data, need), (&bin, (program >> 20) + 10)] {
        if let Some(free) = os::free_mb(dir) {
            ensure!(free >= need, tr!("not enough room on the disk: this needs {0} MB, and {1} MB are free", need, free));
        }
    }
    Ok(())
}

/// What the last change came to, for the page.
fn note(paths: &Paths, from: &str, to: &str, error: &str) {
    let v = json!({"at":crate::model::now(),"from":from,"to":to,"ok":error.is_empty(),"error":error});
    let _ = os::write_private(&paths.data.join("changed.json"), v.to_string().as_bytes());
}
pub fn last(paths: &Paths) -> Value {
    std::fs::read(paths.data.join("changed.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// The command `rolica install`: this very program becomes the one that is installed.
pub fn install(paths: &Paths) -> Result<PathBuf> {
    not_for_agents()?;
    let _turn = Turn::needed(paths)?;
    os::hold_on();
    finish(paths)?;
    // An uninstallation that was still to be finished took the folders with it.
    let paths = &Paths::resolve()?;
    let to = os::program(&paths.home);
    let had = installed(paths);
    let from = had.clone().unwrap_or_default();
    ensure!(!setup::older(MINE, &from), tr!("Rolica {0} is installed here, which is newer than this one ({1}); nothing was changed", from, MINE));
    let me = os::self_exe()?;
    if had.is_none() && !paths.db().exists() {
        room(paths, os::size_of(&me))?;
        setup::install_self(paths)?;
        return Ok(to);
    }
    let was = Client::connect(paths).is_some();
    let mut j = Journal::new(&from, MINE);
    let ready = room(paths, os::size_of(&me)).and_then(|_| {
        j.enter(paths, Stage::Stop)?;
        if was {
            say!("Rolica is being stopped for a moment. What agents were doing goes on afterwards.");
        }
        let lock = stop(paths)?;
        j.enter(paths, Stage::Backup)?;
        say!("Keeping a copy of the program, your data and your settings");
        Ok((lock, save(paths, &from)?))
    });
    let lock = match ready {
        Ok((lock, id)) => {
            j.backup = id;
            lock
        }
        Err(e) => {
            half_done(paths);
            let _ = Journal::close(paths);
            let e = e.context(tr!("Nothing was changed"));
            note(paths, &from, MINE, &crate::plain::error(&e));
            // The server may have ended already.
            if was && Client::connect(paths).is_none() {
                wake(paths, &to, None)?;
            }
            return Err(e);
        }
    };
    let placed = j.enter(paths, Stage::Swap).and_then(|_| setup::install_self(paths)).and_then(|_| j.enter(paths, Stage::Start));
    drop(lock);
    let r = placed.and_then(|_| {
        say!("Starting Rolica {0}", MINE);
        wake(paths, &to, Some(MINE))
    });
    match r {
        Ok(()) => done(paths, &j)?,
        Err(e) => back(paths, j, &crate::plain::error(&e))?,
    }
    Ok(to)
}

fn done(paths: &Paths, j: &Journal) -> Result<()> {
    // First the note: whoever waits for the end of the journal reads it.
    note(paths, &j.from, &j.to, "");
    Journal::close(paths)?;
    prune(paths, &j.backup);
    let _ = os::wipe(&paths.data.join("new"));
    Ok(())
}

/// Everything as it was, and running. Always an error, because what was wanted did not happen.
fn back(paths: &Paths, mut j: Journal, why: &str) -> Result<()> {
    j.why = why.into();
    eprintln!("{}", local(&tr!("{0}\nGoing back to how it was…", why)));
    let to = os::program(&paths.home);
    let went_back = tr!("Rolica {0} could not be used, so version {1} is back, with all data. The reason: {2}", j.to, j.from, why);
    let r = j.enter(paths, Stage::Back).and_then(|_| {
        let lock = stop(paths)?;
        let from = backups(paths).join(&j.backup);
        return_data(paths, &from, Some(&from.join("after")))?;
        return_program(paths, &mut j)?;
        // Before it starts, so that its window can tell.
        note(paths, &j.from, &j.to, &went_back);
        Journal::close(paths)?;
        drop(lock);
        wake(paths, &to, None)
    });
    let why = match &r {
        Ok(()) => went_back,
        Err(e) => {
            tr!("Rolica {0} could not be used ({1}), and going back is not finished: {2}. Open Rolica again to go on.", j.to, why, format!("{e:#}"))
        }
    };
    if r.is_err() {
        note(paths, &j.from, &j.to, &why);
    }
    prune(paths, &j.backup);
    let _ = os::wipe(&paths.data.join("new"));
    bail!(why)
}

/// The program as the last step: an early version knows nothing of a journal, so everything else has to be done by then.
fn return_program(paths: &Paths, j: &mut Journal) -> Result<()> {
    j.enter(paths, Stage::Program)?;
    let old = backups(paths).join(&j.backup).join(PROGRAM);
    if !j.from.is_empty() && old.is_file() {
        let _ = std::fs::write(paths.data.join("installed"), &j.from); // only a note
        os::put_program(&old, &os::program(&paths.home))?;
    }
    Ok(())
}

/// Before the server is started: wait for a change that is going on, and finish one that was cut short.
pub fn settle(paths: &Paths) -> Result<()> {
    let end = Instant::now() + Duration::from_secs(600);
    let mut told = false;
    let _turn = loop {
        if let Some(t) = Turn::take(paths) {
            break t;
        }
        ensure!(Instant::now() < end, tr!("Rolica is being changed right now; please wait a moment"));
        if !told {
            eprintln!("{}", local(tr!("Rolica is being changed right now; please wait a moment")));
            told = true;
        }
        std::thread::sleep(Duration::from_millis(300));
    };
    finish(paths)
}

/// With the turn in hand: whatever stands in the journal comes to its end.
fn untouched(paths: &Paths, j: &Journal) -> bool {
    let (to, old) = (os::program(&paths.home), backups(paths).join(&j.backup).join(PROGRAM));
    // One that does not run may be the old one, which is why it was to be replaced, or a new one that the power cut damaged.
    version_of(&to).map_or_else(|_| !to.exists() || os::same_content(&to, &old), |v| v != j.to)
}
pub fn finish(paths: &Paths) -> Result<()> {
    let Some(mut j) = Journal::read(paths) else { return Ok(()) };
    let to = os::program(&paths.home);
    match j.stage {
        Stage::Stop | Stage::Backup => {
            half_done(paths);
            Journal::close(paths)
        }
        // The new one never got to its place.
        Stage::Swap if untouched(paths, &j) => Journal::close(paths),
        Stage::Swap | Stage::Start => {
            eprintln!("{}", local(tr!("An update was interrupted; finishing it…")));
            let _ = setup::announce(paths);
            match wake(paths, &to, Some(&j.to)) {
                Ok(()) => done(paths, &j),
                // What was to be done now can be done with the old one.
                Err(e) => back(paths, j, &crate::plain::error(&e)).or_else(|e| {
                    ensure!(Client::connect(paths).is_some(), e);
                    eprintln!("{}", local(&format!("{e:#}")));
                    Ok(())
                }),
            }
        }
        Stage::Back => {
            eprintln!("{}", local(tr!("Going back to the version from before was interrupted; finishing it…")));
            let lock = stop(paths)?;
            let from = backups(paths).join(&j.backup);
            return_data(paths, &from, Some(&from.join("after")))?;
            return_program(paths, &mut j)?;
            drop(lock);
            Journal::close(paths)
        }
        Stage::Program => {
            // It may have been the program that came last, and then have worked for a long time.
            if j.from != j.to && version_of(&to).ok().as_ref() != Some(&j.from) {
                return_program(paths, &mut j)?;
            }
            Journal::close(paths)
        }
        Stage::Remove => crate::remove::resume(paths, j.erase),
    }
}

/// Whether the server may start with the data as it is.
pub fn may_serve(paths: &Paths) -> Result<()> {
    let halfway = Journal::read(paths).is_some_and(|j| matches!(j.stage, Stage::Back | Stage::Program | Stage::Remove));
    ensure!(!halfway, tr!("a change of Rolica was interrupted; run `rolica` to finish it"));
    // Somebody, such as a bridge, called this one just before its program went away, and it waited for the lock since.
    ensure!(os::self_exe()?.exists(), tr!("Rolica has been taken off this computer"));
    Ok(())
}

/// The server runs, so if whoever put it here is gone, there is nothing left to go back from.
pub fn proven(paths: Paths, told: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || {
        let mut changed = false;
        while let Some(j) = Journal::read(&paths) {
            changed = true;
            std::thread::sleep(Duration::from_secs(3));
            if !matches!(j.stage, Stage::Swap | Stage::Start) || j.to != MINE {
                return;
            }
            if let Some(_turn) = Turn::take(&paths)
                && Journal::read(&paths).as_ref() == Some(&j)
            {
                let _ = done(&paths, &j);
            }
        }
        if changed {
            told();
        }
    });
}

/// Where a window closes with the command that ran in it.
pub fn wait_for_enter() {
    print!("{} ", lang::local(tr!("Press Enter to close this window.")));
    let _ = std::io::Write::flush(&mut std::io::stdout());
    let _ = std::io::stdin().read_line(&mut String::new());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn going_back_can_be_cut_short_anywhere() {
        let d = tempfile::tempdir().unwrap();
        let p = Paths { home: d.path().into(), config: d.path().join("config"), data: d.path().join("data") };
        std::fs::create_dir_all(&p.config).unwrap();
        std::fs::create_dir_all(&p.data).unwrap();
        std::fs::write(p.db(), "old").unwrap();
        let id = save(&p, "1.0.0").unwrap();
        assert_ne!(save(&p, "1.0.0").unwrap(), id, "a second one in the same second does not take the place of the first");
        let from = backups(&p).join(&id);
        for after in [Some(from.join("after")), None] {
            let after = after.as_deref();
            std::fs::write(p.db(), "new").unwrap();
            for _ in 0..2 {
                return_data(&p, &from, after).unwrap();
                assert_eq!(std::fs::read_to_string(p.db()).unwrap(), "old");
            }
        }
        // No room for a copy, and the power fails before the only one is in its place, or right after that.
        std::fs::rename(from.join("rolica.db"), p.data.join("rolica.db.moved")).unwrap();
        for _ in 0..2 {
            return_data(&p, &from, Some(&from.join("other"))).unwrap();
            assert_eq!(std::fs::read_to_string(p.db()).unwrap(), "old");
        }
    }
}
