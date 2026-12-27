//! The logins that Rolica keeps for the CLIs, encrypted in the vault.
//!
//! Each maker's own program signs in and renews its login; Rolica only gives it a folder for that by the means the
//! program offers. On Linux that folder is in memory, so the login never touches a disk unencrypted. Elsewhere its
//! file exists only while the CLI runs. A CLI the user signed in to outside of Rolica keeps working as it is.
use crate::{config::Paths, os, vault::Vault};
use anyhow::{Context, Result};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use rusqlite::{Connection, OpenFlags, types::ValueRef};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

/// Where a CLI has its login, in the folder it is given.
struct Kind {
    files: &'static [&'static str],
    /// Grow large or are worth keeping, so they go to the disk from the start.
    folders: &'static [&'static str],
    /// What it would use in the user's own home, and has no business with now.
    replaces: &'static [&'static str],
}

/// OpenCode keeps the login to its own Console among the talks in its database. Here it stands apart from them.
const CONSOLE: &str = "share/opencode/rolica-console.json";
const TALKS: &str = "share/opencode/opencode.db";
const CONSOLE_TABLES: [&str; 4] = ["account", "account_state", "control_account", "credential"];

fn database(db: &Path) -> Result<Connection> {
    let c = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    c.busy_timeout(std::time::Duration::from_secs(5))?;
    Ok(c)
}

/// The rows of a table with their columns, or nothing where this version has no such table.
fn rows(c: &Connection, table: &str) -> Vec<Map<String, Value>> {
    let read = || -> rusqlite::Result<Vec<Map<String, Value>>> {
        let mut q = c.prepare(&format!("SELECT * FROM {table}"))?;
        let names: Vec<String> = q.column_names().map(String::from).collect();
        let one = |r: &rusqlite::Row| {
            let value = |i| -> rusqlite::Result<Value> {
                Ok(match r.get_ref(i)? {
                    ValueRef::Integer(n) => n.into(),
                    ValueRef::Real(n) => n.into(),
                    ValueRef::Text(t) => String::from_utf8_lossy(t).into(),
                    _ => Value::Null,
                })
            };
            names.iter().enumerate().map(|(i, n)| Ok((n.clone(), value(i)?))).collect()
        };
        q.query_map([], one)?.collect()
    };
    read().unwrap_or_default()
}

/// Whether somebody is signed in to the Console in this database.
pub fn has_console(db: &Path) -> bool {
    let Ok(c) = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY) else { return false };
    ["account", "control_account", "credential"].iter().any(|t| !rows(&c, t).is_empty())
}

/// Write the login that is in the database into a file beside it.
fn take_console(here: &Path) -> Result<()> {
    let (db, file) = (here.join(TALKS), here.join(CONSOLE));
    if !has_console(&db) {
        return Ok(());
    }
    let c = database(&db)?;
    let all: Map<String, Value> = CONSOLE_TABLES.iter().map(|t| (t.to_string(), rows(&c, t).into())).collect();
    let text = serde_json::to_vec(&all)?;
    if std::fs::read(&file).ok().as_ref() != Some(&text) {
        os::write_private(&file, &text)?;
    }
    Ok(())
}

/// The other way round, unless a newer one is there.
fn give_console(here: &Path) -> Result<()> {
    let (db, file) = (here.join(TALKS), here.join(CONSOLE));
    if !db.exists() || !file.exists() || has_console(&db) {
        return Ok(());
    }
    let all: Map<String, Value> = serde_json::from_slice(&std::fs::read(&file)?)?;
    let mut c = database(&db)?;
    let t = c.transaction()?;
    for table in CONSOLE_TABLES {
        for r in all.get(table).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_object) {
            let names: Vec<String> = r.keys().map(|k| format!("\"{}\"", k.replace('"', ""))).collect();
            let marks = vec!["?"; names.len()].join(",");
            let values = r.values().map(|v| match v {
                Value::String(s) => rusqlite::types::Value::Text(s.clone()),
                Value::Number(n) if n.is_i64() => rusqlite::types::Value::Integer(n.as_i64().unwrap_or(0)),
                Value::Number(n) => rusqlite::types::Value::Real(n.as_f64().unwrap_or(0.0)),
                _ => rusqlite::types::Value::Null,
            });
            t.execute(&format!("INSERT OR REPLACE INTO {table} ({}) VALUES ({marks})", names.join(",")), rusqlite::params_from_iter(values))?;
        }
    }
    Ok(t.commit()?)
}

/// Leave the talks, and nothing of the login, not even in parts of the file that are free now.
fn clear_console(here: &Path) -> Result<()> {
    let db = here.join(TALKS);
    if !has_console(&db) {
        return Ok(());
    }
    let c = database(&db)?;
    c.execute_batch("PRAGMA secure_delete = ON;")?;
    for t in ["account_state", "account", "control_account", "credential"] {
        if !rows(&c, t).is_empty() {
            c.execute(&format!("DELETE FROM {t}"), [])?;
        }
    }
    c.execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE);")?;
    Ok(())
}

fn kind(cli: &str) -> Option<Kind> {
    let k = |files, folders, replaces| Some(Kind { files, folders, replaces });
    match cli {
        // On a Mac it would use the keychain, but writes a file where that is out of reach; see `without`.
        "claude" => k(&[".credentials.json"], &[], &[]),
        "codex" => k(&["auth.json"], &["sessions", "archived_sessions", "log"], &[".codex"]),
        // Elsewhere it uses the system's own store by itself.
        "copilot" if cfg!(target_os = "linux") => k(&["config.json"], &["session-state", "logs", "pkg"], &[".copilot"]),
        "opencode" => k(
            &["share/opencode/auth.json", "share/opencode/mcp-auth.json", CONSOLE],
            &["share/opencode/log", "share/opencode/storage", "share/opencode/snapshot", "share/opencode/bin", "share/opencode/tool-output"],
            &[".local/share/opencode"],
        ),
        "agy" => k(
            &[".gemini/antigravity-cli/antigravity-oauth-token-unified", ".gemini/antigravity-cli/antigravity-oauth-token"],
            &[
                ".gemini/config",
                ".gemini/antigravity-cli/conversations",
                ".gemini/antigravity-cli/brain",
                ".gemini/antigravity-cli/builtin",
                ".gemini/antigravity-cli/cache",
                ".gemini/antigravity-cli/log",
                ".gemini/antigravity-cli/media_cas",
            ],
            &[".gemini"],
        ),
        _ => None,
    }
}

/// The program that Claude Code uses for the macOS keychain. An agent's limits let it read there but not write, so
/// a renewed login would be lost.
pub const KEYCHAIN: &str = "/usr/bin/security";

/// Where CLIs leave a login unencrypted when they are used without Rolica.
pub fn plain_file(home: &Path, cli: &str) -> bool {
    let has = |f: &str| {
        let f = home.join(f);
        f.metadata().is_ok_and(|m| m.len() > 2) && (!f.ends_with(".copilot/config.json") || secret_inside(&f))
    };
    match cli {
        "claude" => has(".claude/.credentials.json"),
        "codex" => has(".codex/auth.json"),
        "copilot" => has(".copilot/config.json"),
        "opencode" => has(".local/share/opencode/auth.json") || has_console(&home.join(".local").join(TALKS)),
        "agy" => has(".gemini/antigravity-cli/antigravity-oauth-token-unified") || has(".gemini/antigravity-cli/antigravity-oauth-token"),
        _ => false,
    }
}

/// A later version of a CLI may give its file another name.
fn secret_inside(f: &Path) -> bool {
    if f.metadata().map_or(true, |m| m.len() > 256 * 1024) {
        return false;
    }
    let text = std::fs::read(f).unwrap_or_default();
    let text = String::from_utf8_lossy(&text);
    ["refresh_token", "refreshToken", "access_token", "accessToken", "gho_", "ghu_", "github_pat_", "_tokens\""].iter().any(|w| text.contains(w))
}

pub struct Logins {
    pub vault: Arc<Vault>,
    /// What is no secret stays here between two starts of the computer.
    disk: PathBuf,
    /// Where the CLIs look: in memory, or the same folder.
    here: PathBuf,
    in_memory: bool,
    /// How many use a login now, and what was last put into the vault.
    used: Mutex<HashMap<String, usize>>,
    seen: Mutex<HashMap<String, String>>,
    lost: Mutex<HashSet<String>>,
}

/// A CLI at work with the login that Rolica keeps for it.
pub struct Seat {
    logins: Arc<Logins>,
    cli: String,
    pub dir: PathBuf,
}

impl std::fmt::Debug for Seat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Seat({})", self.cli)
    }
}

impl Seat {
    /// How the CLI learns where its login is.
    pub fn env(&self) -> Vec<(String, String)> {
        let at = |p: &str| self.dir.join(p).to_string_lossy().into_owned();
        let v = |k: &str, v: String| vec![(k.to_string(), v)];
        match self.cli.as_str() {
            "claude" => v("CLAUDE_SECURESTORAGE_CONFIG_DIR", at("")),
            "codex" => v("CODEX_HOME", at("")),
            "copilot" => v("COPILOT_HOME", at("")),
            "opencode" => v("XDG_DATA_HOME", at("share")),
            _ => vec![],
        }
    }
    /// The same for Antigravity, which learns it from an argument when it serves an agent...
    pub fn args(&self) -> Vec<String> {
        if self.cli == "agy" { vec!["--gemini-dir".into(), self.dir.join(".gemini").to_string_lossy().into_owned()] } else { vec![] }
    }
    /// ...and in its short commands only from where home is.
    pub fn home(&self) -> Option<&Path> {
        (self.cli == "agy").then_some(&*self.dir)
    }
    /// What it must not reach, so that the login goes where Rolica looks for it.
    pub fn without(&self) -> Option<&'static str> {
        (cfg!(target_os = "macos") && self.cli == "claude").then_some(KEYCHAIN)
    }
    /// Folders to read and write.
    pub fn folders(&self) -> Vec<PathBuf> {
        vec![self.dir.clone(), self.logins.disk.join(&self.cli)]
    }
    pub fn replaces(&self, state_dir: &str) -> bool {
        kind(&self.cli).is_some_and(|k| k.replaces.contains(&state_dir))
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        self.logins.leave(&self.cli);
    }
}

impl Logins {
    pub fn new(paths: &Paths, vault: Arc<Vault>) -> Logins {
        let disk = paths.data.join("logins");
        let mark = hex::encode(&Sha256::digest(paths.data.to_string_lossy().as_bytes())[..6]);
        let memory = os::memory_dir().map(|d| d.join(mark));
        Logins {
            vault,
            here: memory.clone().unwrap_or_else(|| disk.clone()),
            in_memory: memory.is_some(),
            disk,
            used: Default::default(),
            seen: Default::default(),
            lost: Default::default(),
        }
    }

    /// What agents may not look into, apart from their own CLI's folder.
    pub fn root(&self) -> &Path {
        &self.here
    }

    pub fn has(&self, cli: &str) -> bool {
        self.vault.names().contains(&item(cli))
    }

    /// Whether Rolica has a login for it, and can get at it.
    pub fn state(&self, cli: &str) -> Result<bool> {
        let has = self.has(cli);
        if has && self.used.lock().unwrap().get(cli).is_none_or(|n| *n == 0) {
            self.stored(cli)?;
        }
        Ok(has)
    }

    /// The seat for a CLI whose login Rolica keeps. With `new`, also when there is none yet, to sign in.
    pub fn enter(self: &Arc<Self>, cli: &str, new: bool) -> Result<Option<Seat>> {
        let Some(k) = kind(cli) else { return Ok(None) };
        if !new && !self.has(cli) {
            return Ok(None);
        }
        let mut used = self.used.lock().unwrap();
        let n = used.entry(cli.into()).or_default();
        self.prepare(cli, &k, *n == 0, new)?;
        *n += 1;
        Ok(Some(Seat { logins: self.clone(), cli: cli.into(), dir: self.here.join(cli) }))
    }

    fn prepare(&self, cli: &str, k: &Kind, first: bool, new: bool) -> Result<()> {
        let (here, disk) = (self.here.join(cli), self.disk.join(cli));
        std::fs::create_dir_all(&disk)?;
        std::fs::create_dir_all(&here)?;
        os::private_dir(&here)?;
        os::private_dir(&disk)?;
        for d in open_folders(k) {
            std::fs::create_dir_all(here.join(&d))?;
            std::fs::create_dir_all(disk.join(&d))?;
        }
        for d in k.folders {
            std::fs::create_dir_all(disk.join(d))?;
        }
        if self.in_memory {
            self.link(k, &here, &disk)?;
        }
        if first && !k.files.iter().any(|f| here.join(f).exists()) {
            for (f, text) in self.stored(cli)? {
                let to = here.join(&f);
                if let Some(d) = to.parent() {
                    std::fs::create_dir_all(d)?;
                }
                os::write_private(&to, &text)?;
            }
        }
        if cli == "opencode" && first {
            // The login goes into it, so it may not be the one on the disk.
            let db = here.join(TALKS);
            if (new || here.join(CONSOLE).exists()) && db.is_symlink() {
                std::fs::remove_file(&db)?;
                std::fs::copy(disk.join(TALKS), &db)?;
            }
            give_console(&here)?;
        }
        Ok(())
    }

    fn stored(&self, cli: &str) -> Result<BTreeMap<String, Vec<u8>>> {
        let Some(b) = self.vault.get(&item(cli))? else { return Ok(BTreeMap::new()) };
        let all: BTreeMap<String, String> = serde_json::from_slice(&b)?;
        all.into_iter().map(|(f, t)| Ok((f, BASE64.decode(t)?))).collect()
    }

    /// Everything but the login is really on the disk.
    fn link(&self, k: &Kind, here: &Path, disk: &Path) -> Result<()> {
        let open = open_folders(k);
        for d in &open {
            for e in std::fs::read_dir(disk.join(d))?.flatten() {
                let rel = d.join(e.file_name());
                if !open.contains(&rel) && std::fs::symlink_metadata(here.join(&rel)).is_err() {
                    os::link_program(&e.path(), &here.join(&rel)).with_context(|| rel.display().to_string())?;
                }
            }
        }
        Ok(())
    }

    /// The files with a login that are there now.
    fn found(&self, cli: &str, k: &Kind) -> Vec<(String, PathBuf)> {
        let here = self.here.join(cli);
        let mut out = vec![];
        for d in open_folders(k) {
            for e in std::fs::read_dir(here.join(&d)).into_iter().flatten().flatten() {
                let rel = d.join(e.file_name()).to_string_lossy().replace('\\', "/");
                // The database speaks of tokens even when it holds none.
                if e.file_type().is_ok_and(|t| t.is_file())
                    && !rel.starts_with(TALKS)
                    && (k.files.contains(&rel.as_str()) || secret_inside(&e.path()))
                {
                    out.push((rel, e.path()));
                }
            }
        }
        out.sort();
        out
    }

    /// Put a login that is new or renewed into the vault. One that is gone stays there: the CLI, or the end of a
    /// session of the desktop, may have taken away the folder.
    pub fn save(&self, cli: &str) -> Result<()> {
        let Some(k) = kind(cli) else { return Ok(()) };
        if cli == "opencode" {
            take_console(&self.here.join(cli))?;
        }
        let mut files = BTreeMap::new();
        for (rel, p) in self.found(cli, &k) {
            files.insert(rel, BASE64.encode(std::fs::read(p)?));
        }
        if !files.keys().any(|f| k.files.contains(&f.as_str())) && !self.has(cli) || files.is_empty() {
            return Ok(());
        }
        let text = serde_json::to_vec(&files)?;
        let now = hex::encode(Sha256::digest(&text));
        let mut seen = self.seen.lock().unwrap();
        if seen.get(cli) != Some(&now) {
            self.vault.put(&item(cli), Some(&text))?;
            seen.insert(cli.into(), now);
        }
        Ok(())
    }

    /// Of all that are in use, now and then: a CLI may renew its login in the middle of long work.
    pub fn save_used(&self) {
        let used: Vec<String> = self.used.lock().unwrap().iter().filter(|(_, n)| **n > 0).map(|(c, _)| c.clone()).collect();
        for c in used {
            self.try_save(&c);
        }
    }

    fn try_save(&self, cli: &str) -> bool {
        let r = self.save(cli);
        let mut lost = self.lost.lock().unwrap();
        match r {
            Ok(()) => {
                lost.remove(cli);
                true
            }
            Err(e) => {
                if lost.insert(cli.into()) {
                    tracing::error!("the login of {cli} could not be put away: {e:#}");
                }
                false
            }
        }
    }

    fn leave(&self, cli: &str) {
        let mut used = self.used.lock().unwrap();
        let n = used.entry(cli.into()).or_default();
        *n = n.saturating_sub(1);
        // One that could not be put away stays, or the user would have to sign in again.
        if self.try_save(cli) && *n == 0 && !self.in_memory {
            self.wipe(cli);
        }
    }

    fn wipe(&self, cli: &str) {
        let Some(k) = kind(cli) else { return };
        if cli == "opencode"
            && let Err(e) = clear_console(&self.here.join(cli))
        {
            tracing::error!("the login in the database of {cli}: {e:#}");
        }
        for (_, p) in self.found(cli, &k) {
            let _ = std::fs::remove_file(p);
        }
    }

    /// Before and after everything: put away what a crash left, and move to the disk what is no login.
    pub fn tidy(&self) {
        for e in std::fs::read_dir(&self.here).into_iter().flatten().flatten() {
            let cli = e.file_name().to_string_lossy().into_owned();
            let Some(k) = kind(&cli) else { continue };
            if !self.try_save(&cli) {
                continue;
            }
            if !self.in_memory {
                self.wipe(&cli);
            } else if let Err(e) = self.settle(&cli, &k) {
                tracing::warn!("the folder of {cli}: {e:#}");
            }
        }
    }

    /// Leave nothing in memory. With `keep`, a login that cannot be put into the vault stays there instead.
    pub fn clear(&self, keep: bool) -> Result<()> {
        if keep {
            self.tidy();
            let lost = self.lost.lock().unwrap();
            let names: Vec<&str> = lost.iter().map(String::as_str).collect();
            anyhow::ensure!(
                names.is_empty(),
                tr!("the login of {0} could not be put away; it will be gone when the computer restarts", names.join(", "))
            );
        }
        if self.in_memory {
            os::wipe(&self.here)?;
            if let Some(d) = self.here.parent() {
                let _ = std::fs::remove_dir(d); // only when it is empty
            }
        }
        Ok(())
    }

    fn settle(&self, cli: &str, k: &Kind) -> Result<()> {
        let (here, disk) = (self.here.join(cli), self.disk.join(cli));
        let open = open_folders(k);
        if cli == "opencode" {
            clear_console(&here)?;
        }
        let secret: Vec<PathBuf> = self.found(cli, k).into_iter().map(|(_, p)| p).collect();
        for d in &open {
            for e in std::fs::read_dir(here.join(d)).into_iter().flatten().flatten() {
                let (from, rel) = (e.path(), d.join(e.file_name()));
                let t = e.file_type()?;
                if t.is_symlink() || open.contains(&rel) || secret.contains(&from) {
                    continue;
                }
                let to = disk.join(&rel);
                if t.is_dir() {
                    os::copy_dir(&from, &to)?;
                    std::fs::remove_dir_all(&from)?;
                } else if t.is_file() {
                    std::fs::copy(&from, &to)?;
                    std::fs::remove_file(&from)?;
                } else {
                    std::fs::remove_file(&from)?; // a socket or the like
                }
            }
        }
        Ok(())
    }

    /// Take a login away from Rolica. The one the user has outside of it is not touched.
    pub fn forget(&self, cli: &str) -> Result<()> {
        self.vault.put(&item(cli), None)?;
        self.seen.lock().unwrap().remove(cli);
        for d in [self.here.join(cli), self.disk.join(cli)] {
            if d.exists() {
                std::fs::remove_dir_all(d)?;
            }
        }
        let _ = std::fs::remove_dir(&self.here); // only when it is empty
        Ok(())
    }
}

fn item(cli: &str) -> String {
    format!("cli:{cli}")
}

/// The folders that hold a file with a login, and those on the way there, from the top.
fn open_folders(k: &Kind) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = k.files.iter().flat_map(|f| Path::new(f).ancestors().skip(1).map(PathBuf::from)).collect();
    v.sort();
    v.dedup();
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world(t: &Path, in_memory: bool) -> Arc<Logins> {
        let p = Paths { home: t.into(), config: t.join("config"), data: t.join("data") };
        std::fs::create_dir_all(&p.config).unwrap();
        std::fs::create_dir_all(&p.data).unwrap();
        let mut l = Logins::new(&p, Arc::new(Vault::new(&p, true)));
        l.in_memory = in_memory;
        l.here = if in_memory { t.join("memory") } else { l.disk.clone() };
        Arc::new(l)
    }
    fn everything(d: &Path) -> String {
        let mut out = String::new();
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            if e.file_type().unwrap().is_dir() {
                out += &everything(&e.path());
            } else if e.file_type().unwrap().is_file() {
                out += &format!("{}: {}\n", e.path().display(), String::from_utf8_lossy(&std::fs::read(e.path()).unwrap()));
            }
        }
        out
    }

    #[test]
    fn a_login_outlives_a_restart_and_is_never_on_the_disk() {
        for in_memory in [cfg!(unix), false] {
            let t = tempfile::tempdir().unwrap();
            let l = world(t.path(), in_memory);
            assert!(l.enter("agy", false).unwrap().is_none(), "the user's own login is used until there is one here");
            let token = ".gemini/antigravity-cli/antigravity-oauth-token-unified";
            {
                let s = l.enter("agy", true).unwrap().unwrap();
                std::fs::write(s.dir.join(token), "first-secret").unwrap();
                std::fs::write(s.dir.join(".gemini/antigravity-cli/history.jsonl"), "a talk").unwrap();
                std::fs::write(s.dir.join(".gemini/antigravity-cli/brain/x"), "thought").unwrap();
            }
            assert!(l.has("agy"));
            // While it works, the CLI renews its login, by a new file in place of the old one.
            let s = l.enter("agy", false).unwrap().unwrap();
            assert_eq!(std::fs::read_to_string(s.dir.join(token)).unwrap(), "first-secret");
            std::fs::write(s.dir.join("new"), "second-secret").unwrap();
            std::fs::rename(s.dir.join("new"), s.dir.join(token)).unwrap();
            // A file by a name nobody here knows.
            std::fs::write(s.dir.join(".gemini/antigravity-cli/login-v3"), "{\"refresh_token\":\"third-secret\"}").unwrap();
            l.save_used();
            assert!(!in_memory || !everything(&t.path().join("data")).contains("-secret"));
            drop(s);
            l.tidy();
            let all = everything(&t.path().join("data"));
            assert!(!all.contains("-secret") && all.contains("a talk") && all.contains("thought"), "{all}");

            // The computer starts anew, and memory is empty.
            let _ = std::fs::remove_dir_all(t.path().join("memory"));
            let l = world(t.path(), in_memory);
            let s = l.enter("agy", false).unwrap().unwrap();
            let read = |f: &str| std::fs::read_to_string(s.dir.join(f)).unwrap();
            assert_eq!((read(token), read(".gemini/antigravity-cli/history.jsonl")), ("second-secret".into(), "a talk".into()));
            assert!(read(".gemini/antigravity-cli/login-v3").contains("third-secret"));
            drop(s);
            l.forget("agy").unwrap();
            assert!(!l.has("agy") && l.enter("agy", false).unwrap().is_none());
        }
    }

    #[test]
    fn the_console_login_of_opencode_stays_out_of_its_talks() {
        for in_memory in [cfg!(unix), false] {
            let t = tempfile::tempdir().unwrap();
            let l = world(t.path(), in_memory);
            {
                let s = l.enter("opencode", true).unwrap().unwrap();
                let c = Connection::open(s.dir.join(TALKS)).unwrap();
                c.execute_batch(
                    "PRAGMA journal_mode = WAL;
                    CREATE TABLE talk (text TEXT);
                    CREATE TABLE account (id TEXT PRIMARY KEY, access_token TEXT, refresh_token TEXT, token_expiry INTEGER);
                    CREATE TABLE account_state (id INTEGER PRIMARY KEY, active_account_id TEXT REFERENCES account(id));
                    INSERT INTO talk VALUES ('a talk');
                    INSERT INTO account VALUES ('u', 'first-secret', 'r-secret', 5);
                    INSERT INTO account_state VALUES (1, 'u');",
                )
                .unwrap();
            }
            assert!(l.has("opencode"));
            let read = |s: &Seat, what: &str| Connection::open(s.dir.join(TALKS)).unwrap().query_row(what, [], |r| r.get::<_, String>(0)).unwrap();
            // The CLI renews it while it works.
            let s = l.enter("opencode", false).unwrap().unwrap();
            assert_eq!(read(&s, "SELECT access_token FROM account"), "first-secret");
            Connection::open(s.dir.join(TALKS)).unwrap().execute("UPDATE account SET access_token = 'second-secret'", []).unwrap();
            l.save_used();
            drop(s);
            l.tidy();
            let all = everything(&t.path().join("data"));
            assert!(!all.contains("-secret") && all.contains("a talk"));

            let _ = std::fs::remove_dir_all(t.path().join("memory"));
            let l = world(t.path(), in_memory);
            let s = l.enter("opencode", false).unwrap().unwrap();
            assert_eq!((read(&s, "SELECT access_token FROM account"), read(&s, "SELECT text FROM talk")), ("second-secret".into(), "a talk".into()));
            assert_eq!(read(&s, "SELECT active_account_id FROM account_state"), "u");
            assert!(!in_memory || !everything(&t.path().join("data")).contains("-secret"), "while it works, too");
        }
    }

    #[test]
    fn what_a_crash_left_is_put_away() {
        let t = tempfile::tempdir().unwrap();
        let l = world(t.path(), false);
        let s = l.enter("codex", true).unwrap().unwrap();
        std::fs::write(s.dir.join("auth.json"), "{\"tokens\":\"my-secret\"}").unwrap();
        std::mem::forget(s);
        let l = world(t.path(), false);
        l.tidy();
        assert!(l.has("codex") && !everything(&t.path().join("data")).contains("my-secret"));
        // A sign-in that came to nothing leaves nothing.
        drop(l.enter("copilot", true).unwrap());
        assert!(!l.has("copilot"));
    }
}
