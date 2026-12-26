//! SQLite store plus the live feed: every write is also broadcast to the UI.
use crate::model::*;
use anyhow::{Context, Result};
use jiff::SignedDuration;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::{Arc, Mutex, MutexGuard, mpsc},
    time::Duration,
};
use tokio::sync::broadcast;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LogEntry {
    pub seq: i64,
    pub run: String,
    pub at: Time,
    /// text | thinking | tool | tool_end | notice | error | prompt
    pub kind: String,
    pub text: String,
    #[serde(default)]
    pub data: Value,
}

pub struct Db {
    conn: Arc<Mutex<Connection>>,
    /// Reading never waits for a write that is waiting for a slow disk.
    reader: Mutex<Connection>,
    pub feed: broadcast::Sender<String>,
    /// Told when something was written that `commit` still has to finish.
    pending: mpsc::Sender<()>,
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS entity(
  kind TEXT NOT NULL, id TEXT NOT NULL, project TEXT NOT NULL, mission TEXT NOT NULL,
  ord INTEGER NOT NULL, data TEXT NOT NULL, PRIMARY KEY(kind,id));
CREATE INDEX IF NOT EXISTS entity_scope ON entity(kind,project,mission,ord);
CREATE INDEX IF NOT EXISTS entity_age ON entity(kind,project,ord);
CREATE INDEX IF NOT EXISTS entity_ord ON entity(ord);
CREATE TABLE IF NOT EXISTS log(
  seq INTEGER PRIMARY KEY AUTOINCREMENT, run TEXT NOT NULL, at TEXT NOT NULL,
  kind TEXT NOT NULL, text TEXT NOT NULL, data TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS log_run ON log(run,seq);
CREATE TABLE IF NOT EXISTS counter(name TEXT PRIMARY KEY, value INTEGER NOT NULL);
";
const VERSION: i64 = 3;

/// Bring records of an earlier Rolica into today's shape.
fn migrate(c: &Connection, from: i64) -> Result<()> {
    if from == 0 {
        return Ok(());
    }
    c.execute_batch("BEGIN IMMEDIATE")?;
    let mut done = Ok(());
    if from < 2 {
        done = done.and_then(|_| to_two(c));
    }
    if from < 3 {
        done = done.and_then(|_| to_three(c));
    }
    c.execute_batch(if done.is_ok() { "COMMIT" } else { "ROLLBACK" })?;
    done.context("bring older records up to date")
}

/// A project used to be one endless conversation. That becomes its first one. It takes the project's
/// id, by which the leader's folder is named, because CLIs remember their sessions by folder.
fn to_three(c: &Connection) -> Result<()> {
    c.execute(
        "UPDATE entity SET data=json_set(data,'$.chat',project)
         WHERE kind IN ('mission','run','message','question','inbox','proposal') AND project<>''",
        [],
    )?;
    let mut q = c.prepare("SELECT data FROM entity WHERE kind='project' ORDER BY ord")?;
    let all: Vec<String> = q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    for data in all {
        let p: Value = serde_json::from_str(&data)?;
        let id = p["id"].as_str().unwrap_or("");
        let one = |sql: &str| c.query_row(sql, params![id], |r| r.get::<_, String>(0)).optional();
        let last = one("SELECT json_extract(data,'$.at') FROM entity WHERE kind='message' AND project=?1 ORDER BY ord DESC LIMIT 1")?;
        let mission = one("SELECT json_extract(data,'$.title') FROM entity WHERE kind='mission' AND project=?1 ORDER BY ord LIMIT 1")?;
        let any = one("SELECT id FROM entity WHERE kind IN ('run','question','inbox','proposal') AND project=?1 LIMIT 1")?;
        if last.is_none() && mission.is_none() && any.is_none() {
            continue;
        }
        let said = one(
            "SELECT json_extract(data,'$.text') FROM entity WHERE kind='message' AND project=?1 AND json_extract(data,'$.from')='user' ORDER BY ord LIMIT 1",
        )?;
        let text = |k: &str| p[k].clone();
        let chat = json!({
            "id":id,"project":id,"title":said.map(|s| crate::chats::title_of(&s)).or(mission).unwrap_or_default(),
            "created":text("created"),"active":last.map_or(text("created"), Value::from),
            "leader":p.get("leader").cloned().unwrap_or(json!("builtin")),"leader_seen":text("leader_seen"),
            "leader_session":text("leader_session"),"leader_note":p["leader_note"].as_str().unwrap_or(""),
        });
        c.execute(
            "INSERT INTO entity(kind,id,project,mission,ord,data) VALUES('chat',?1,?1,'',(SELECT COALESCE(MAX(ord),0)+1 FROM entity),?2)",
            params![id, chat.to_string()],
        )?;
    }
    Ok(())
}

fn to_two(c: &Connection) -> Result<()> {
    let change = |kind: &str, f: &dyn Fn(&mut Value)| -> Result<()> {
        let mut q = c.prepare("SELECT id, data FROM entity WHERE kind=?1")?;
        let all: Vec<(String, String)> = q.query_map(params![kind], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        for (id, data) in all {
            let mut v: Value = serde_json::from_str(&data)?;
            f(&mut v);
            c.execute("UPDATE entity SET data=?3 WHERE kind=?1 AND id=?2", params![kind, id, v.to_string()])?;
        }
        Ok(())
    };
    change("mission", &|m| {
        // A mission used to have one project, and kept what it did there itself.
        let mut part = json!({"project":m["project"]});
        for k in ["branch", "base_commit", "worktree", "review_commit", "merge_commit", "broken_before", "old_failures"] {
            if let Some(v) = m.as_object_mut().and_then(|m| m.remove(k)) {
                part[k] = v;
            }
        }
        m["review"] = part["review_commit"].as_str().unwrap_or("").into();
        m["grants"] = json!({"projects":[m["project"]]});
        m["parts"] = json!([part]);
        for c in m["checks"].as_array_mut().into_iter().flatten() {
            c["project"] = part["project"].clone();
        }
    })
    .and_then(|_| change("task", &|t| t["place"] = t["project"].clone()))?;
    c.execute("DELETE FROM entity WHERE kind='proposal' AND json_extract(data,'$.kind')='promote_role'", [])?;
    Ok(())
}

/// The old copy is only replaced by one that was read back and found sound.
fn backup(from: &Connection, to: &Path) -> Result<()> {
    let tmp = to.with_extension("new");
    let _ = std::fs::remove_file(&tmp);
    let r = from.execute("VACUUM INTO ?1", params![tmp.to_string_lossy()]).map_err(Into::into).and_then(|_| check(&tmp));
    match r {
        Ok(()) => Ok(std::fs::rename(&tmp, to)?),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// Fail if a database file is damaged.
pub fn check(path: &Path) -> Result<()> {
    let c = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let s: String = c.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
    anyhow::ensure!(s == "ok", "damaged: {s}");
    Ok(())
}

pub fn is_damage(e: &anyhow::Error) -> bool {
    use rusqlite::ErrorCode::{DatabaseCorrupt, NotADatabase};
    e.chain().filter_map(|c| c.downcast_ref::<rusqlite::Error>()).any(|c| matches!(c.sqlite_error_code(), Some(DatabaseCorrupt | NotADatabase)))
}

/// Run something that may wait for the disk. The other work of this thread goes on elsewhere
/// meanwhile; without this, one slow write can hold up every connection.
pub fn blocking<R>(f: impl FnOnce() -> R) -> R {
    match tokio::runtime::Handle::try_current().map(|h| h.runtime_flavor()) {
        Ok(tokio::runtime::RuntimeFlavor::MultiThread) => tokio::task::block_in_place(f),
        _ => f(),
    }
}

fn hold(c: &Mutex<Connection>) -> MutexGuard<'_, Connection> {
    c.lock().unwrap_or_else(|e| e.into_inner())
}

/// Finish what is written but not yet committed.
fn commit(c: &Connection) -> Result<()> {
    if c.is_autocommit() {
        return Ok(());
    }
    c.execute_batch("COMMIT").map_err(|e| {
        // A full disk, most likely. Nothing may stay half open.
        let _ = c.execute_batch("ROLLBACK");
        e.into()
    })
}

/// What agents say and do is written together this often. Every commit writes whole pages, so
/// one per event means a hundred times the data, too much for a slow disk.
const TOGETHER: Duration = Duration::from_secs(1);
/// The write-ahead log only starts over when nobody has written since it was last copied, which
/// never happens while many agents work. Beyond this size writers wait a moment for it.
const WAL_PAGES: i64 = 4096;

impl Drop for Db {
    fn drop(&mut self) {
        let _ = commit(&self.lock());
    }
}

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path).with_context(|| format!("open {}", path.display()))?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        let v: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        anyhow::ensure!(v <= VERSION, "database was written by a newer Rolica (v{v})");
        conn.execute_batch(SCHEMA)?;
        migrate(&conn, v)?;
        conn.pragma_update(None, "user_version", VERSION)?;
        // Moving the log into the database waits for the disk, which can take long when many
        // agents write. A second connection does it, so nobody waits for it.
        conn.pragma_update(None, "wal_autocheckpoint", 0)?;
        conn.pragma_update(None, "journal_size_limit", 16 << 20)?;
        let conn = Arc::new(Mutex::new(conn));
        let (own, seen) = (Connection::open(path)?, Arc::downgrade(&conn));
        let to = path.with_extension("db.bak");
        let reader = Connection::open(path)?;
        reader.busy_timeout(Duration::from_secs(5))?;
        reader.pragma_update(None, "query_only", true)?;
        std::thread::spawn(move || {
            for n in 1u64.. {
                std::thread::sleep(Duration::from_secs(2));
                let Some(conn) = seen.upgrade() else { return };
                let size = own.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |r| r.get::<_, i64>(1)).unwrap_or(0);
                if size > WAL_PAGES {
                    let c = hold(&conn);
                    let _ = commit(&c);
                    let _ = own.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
                }
                // A minute after the start, then every hour.
                if n % 1800 == 30
                    && let Err(e) = backup(&own, &to)
                {
                    tracing::error!("backup: {e:#}");
                }
            }
        });
        let (pending, wake) = mpsc::channel::<()>();
        let seen = Arc::downgrade(&conn);
        std::thread::spawn(move || {
            while wake.recv().is_ok() {
                std::thread::sleep(TOGETHER);
                let Some(conn) = seen.upgrade() else { return };
                if let Err(e) = commit(&hold(&conn)) {
                    tracing::error!("write: {e:#}");
                }
            }
        });
        Ok(Db { conn, reader: Mutex::new(reader), feed: broadcast::channel(4096).0, pending })
    }

    /// Copy everything to `to` now.
    pub fn backup(&self, to: &Path) -> Result<()> {
        blocking(|| {
            let c = self.lock();
            commit(&c)?;
            backup(&c, to)
        })
    }

    /// Make everything written so far visible to readers. May wait for the disk.
    fn flush(&self) -> Result<()> {
        blocking(|| commit(&self.lock()))
    }

    /// Start writing something that may be committed a little later, together with more.
    fn soon(&self, c: &Connection) -> Result<()> {
        if c.is_autocommit() {
            c.execute_batch("BEGIN IMMEDIATE")?;
            let _ = self.pending.send(());
        }
        Ok(())
    }

    fn lock(&self) -> MutexGuard<'_, Connection> {
        hold(&self.conn)
    }

    fn read(&self) -> MutexGuard<'_, Connection> {
        hold(&self.reader)
    }

    pub fn publish(&self, v: Value) {
        let _ = self.feed.send(v.to_string());
    }

    pub fn put<T: Entity>(&self, e: &T) -> Result<()> {
        blocking(|| {
            let data = serde_json::to_value(e)?;
            // Published while the lock is held, so listeners see changes in the order they were made.
            let conn = self.lock();
            conn.execute(
                "INSERT INTO entity(kind,id,project,mission,ord,data)
             VALUES(?1,?2,?3,?4,(SELECT COALESCE(MAX(ord),0)+1 FROM entity),?5)
             ON CONFLICT(kind,id) DO UPDATE SET data=?5, project=?3, mission=?4",
                params![T::KIND, e.id(), e.project(), e.mission(), data.to_string()],
            )?;
            commit(&conn)?;
            self.publish(json!({"type":"entity","kind":T::KIND,"data":data}));
            Ok(())
        })
    }

    pub fn find<T: Entity>(&self, id: &str) -> Result<Option<T>> {
        let s: Option<String> =
            self.read().query_row("SELECT data FROM entity WHERE kind=?1 AND id=?2", params![T::KIND, id], |r| r.get(0)).optional()?;
        s.map(|s| serde_json::from_str(&s).context("stored record")).transpose()
    }

    pub fn get<T: Entity>(&self, id: &str) -> Result<T> {
        self.find(id)?.with_context(|| format!("no {} with id {id}", T::KIND))
    }

    /// Read, change and write one record without another writer in between.
    pub fn update<T: Entity>(&self, id: &str, f: impl FnOnce(&mut T)) -> Result<T> {
        self.change(id, false, f)
    }

    /// The same for what is only there to be watched: a crash may lose the last moment of it,
    /// and `find` and `list` may see it a little later.
    pub fn update_soon<T: Entity>(&self, id: &str, f: impl FnOnce(&mut T)) -> Result<T> {
        self.change(id, true, f)
    }

    fn change<T: Entity>(&self, id: &str, later: bool, f: impl FnOnce(&mut T)) -> Result<T> {
        blocking(|| {
            let e = {
                let conn = self.lock();
                let s: Option<String> =
                    conn.query_row("SELECT data FROM entity WHERE kind=?1 AND id=?2", params![T::KIND, id], |r| r.get(0)).optional()?;
                let mut e: T = serde_json::from_str(&s.with_context(|| format!("no {} with id {id}", T::KIND))?)?;
                f(&mut e);
                let data = serde_json::to_value(&e)?;
                if later {
                    self.soon(&conn)?;
                }
                conn.execute("UPDATE entity SET data=?3 WHERE kind=?1 AND id=?2", params![T::KIND, id, data.to_string()])?;
                if !later {
                    commit(&conn)?;
                }
                self.publish(json!({"type":"entity","kind":T::KIND,"data":data}));
                e
            };
            Ok(e)
        })
    }

    pub fn delete<T: Entity>(&self, id: &str) -> Result<()> {
        blocking(|| {
            let conn = self.lock();
            conn.execute("DELETE FROM entity WHERE kind=?1 AND id=?2", params![T::KIND, id])?;
            commit(&conn)?;
            self.publish(json!({"type":"deleted","kind":T::KIND,"id":id}));
            Ok(())
        })
    }

    /// Records in creation order; empty filters match everything.
    pub fn list<T: Entity>(&self, project: &str, mission: &str) -> Result<Vec<T>> {
        let conn = self.read();
        // Spelled out per case, because an OR would keep SQLite from using the index.
        let mut q = conn.prepare_cached(match (project, mission) {
            ("", "") => "SELECT data FROM entity WHERE kind=?1 AND ?2=?3 ORDER BY ord",
            (_, "") => "SELECT data FROM entity WHERE kind=?1 AND project=?2 AND ?3='' ORDER BY ord",
            ("", _) => "SELECT data FROM entity WHERE kind=?1 AND ?2='' AND mission=?3 ORDER BY ord",
            _ => "SELECT data FROM entity WHERE kind=?1 AND project=?2 AND mission=?3 ORDER BY ord",
        })?;
        let rows = q.query_map(params![T::KIND, project, mission], |r| r.get::<_, String>(0))?;
        rows.map(|r| Ok(serde_json::from_str(&r?)?)).collect()
    }

    /// The newest `n` records of a project, oldest first.
    pub fn newest<T: Entity>(&self, project: &str, n: usize) -> Result<Vec<T>> {
        let conn = self.read();
        let mut q = conn.prepare_cached("SELECT data FROM entity WHERE kind=?1 AND project=?2 ORDER BY ord DESC LIMIT ?3")?;
        let rows = q.query_map(params![T::KIND, project, n as i64], |r| r.get::<_, String>(0))?;
        let mut all: Vec<T> = rows.map(|r| Ok(serde_json::from_str(&r?)?)).collect::<Result<_>>()?;
        all.reverse();
        Ok(all)
    }

    /// The newest `n` messages of a conversation, oldest first.
    pub fn said(&self, c: &Chat, n: usize) -> Result<Vec<Message>> {
        let conn = self.read();
        let mut q = conn.prepare_cached(
            "SELECT data FROM entity WHERE kind='message' AND project=?1 AND json_extract(data,'$.chat')=?2 ORDER BY ord DESC LIMIT ?3",
        )?;
        let rows = q.query_map(params![c.project, c.id, n as i64], |r| r.get::<_, String>(0))?;
        let mut all: Vec<Message> = rows.map(|r| Ok(serde_json::from_str(&r?)?)).collect::<Result<_>>()?;
        all.reverse();
        Ok(all)
    }

    /// Take a conversation out of the store with all that belongs to it.
    pub fn forget(&self, chat: &str) -> Result<()> {
        blocking(|| {
            let conn = self.lock();
            commit(&conn)?;
            conn.execute_batch("BEGIN IMMEDIATE")?;
            let done = [
                "DELETE FROM log WHERE run IN (SELECT id FROM entity WHERE kind='run' AND json_extract(data,'$.chat')=?1)",
                "DELETE FROM entity WHERE kind IN ('task','note') AND mission IN (SELECT id FROM entity WHERE kind='mission' AND json_extract(data,'$.chat')=?1)",
                "DELETE FROM entity WHERE kind IN ('mission','run','message','question','inbox','proposal') AND json_extract(data,'$.chat')=?1",
                "DELETE FROM entity WHERE kind='chat' AND id=?1",
            ]
            .iter()
            .try_for_each(|sql| conn.execute(sql, params![chat]).map(|_| ()));
            if done.is_err() {
                let _ = conn.execute_batch("ROLLBACK");
            }
            done?;
            commit(&conn)?;
            self.publish(json!({"type":"deleted","kind":"chat","id":chat}));
            Ok(())
        })
    }

    pub fn log(&self, run: &str, kind: &str, text: &str, data: Value) -> Result<()> {
        blocking(|| {
            let at = now();
            let seq = {
                let conn = self.lock();
                self.soon(&conn)?;
                conn.prepare_cached("INSERT INTO log(run,at,kind,text,data) VALUES(?1,?2,?3,?4,?5)")?.execute(params![
                    run,
                    at.to_string(),
                    kind,
                    text,
                    data.to_string()
                ])?;
                conn.last_insert_rowid()
            };
            self.publish(json!({"type":"log","entry":LogEntry{
            seq, run: run.into(), at, kind: kind.into(), text: text.into(), data}}));
            Ok(())
        })
    }

    pub fn logs(&self, run: &str, before: i64, limit: i64) -> Result<Vec<LogEntry>> {
        self.flush()?;
        let conn = self.read();
        let mut q = conn.prepare_cached("SELECT seq,run,at,kind,text,data FROM log WHERE run=?1 AND seq<?2 ORDER BY seq DESC LIMIT ?3")?;
        let rows = q.query_map(params![run, before, limit], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
            ))
        })?;
        let mut out = vec![];
        for r in rows {
            let (seq, run, at, kind, text, data) = r?;
            out.push(LogEntry {
                seq,
                run,
                at: at.parse().unwrap_or_else(|_| now()),
                kind,
                text,
                data: serde_json::from_str(&data).unwrap_or(Value::Null),
            });
        }
        out.reverse();
        Ok(out)
    }

    pub fn next(&self, name: &str) -> Result<i64> {
        blocking(|| {
            let conn = self.lock();
            let n = conn.query_row(
                "INSERT INTO counter(name,value) VALUES(?1,1)
             ON CONFLICT(name) DO UPDATE SET value=value+1 RETURNING value",
                params![name],
                |r| r.get(0),
            )?;
            commit(&conn)?;
            Ok(n)
        })
    }

    /// Drop some transcripts older than `days`; call again until it returns 0.
    pub fn prune_logs(&self, days: i64) -> Result<usize> {
        blocking(|| {
            let cut = (now() - SignedDuration::from_hours(days * 24)).to_string();
            // Entries are in time order, so this only ever looks at the oldest.
            let conn = self.lock();
            let n = conn.execute(
                "DELETE FROM log WHERE seq IN (SELECT seq FROM (SELECT seq, at FROM log ORDER BY seq LIMIT 1000) WHERE at<?1)",
                params![cut],
            )?;
            commit(&conn)?;
            Ok(n)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missions_of_version_one() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("t.db");
        drop(Db::open(&path).unwrap());
        let c = Connection::open(&path).unwrap();
        let old = json!({"id":"m","project":"p","title":"t","goal":"g","status":"in_review","branch":"b","base_commit":"1","worktree":"w","review_commit":"2",
            "broken_before":["x"],"checks":[{"command":"x","ok":false,"output":"","seconds":1.0}],"created":now(),"updated":now()});
        c.execute("INSERT INTO entity VALUES('mission','m','p','m',1,?1)", params![old.to_string()]).unwrap();
        c.pragma_update(None, "user_version", 1).unwrap();
        drop(c);
        let m = Db::open(&path).unwrap().get::<Mission>("m").unwrap();
        let part = m.part("p").unwrap();
        assert_eq!((part.branch.as_str(), part.review_commit.as_str(), m.review.as_str()), ("b", "2", "2"));
        assert!(m.was_broken(&m.checks[0]));
    }
    /// What was one conversation per project is its first one now, and its leader goes on where it was.
    #[test]
    fn projects_of_version_two() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("t.db");
        drop(Db::open(&path).unwrap());
        let c = Connection::open(&path).unwrap();
        let put = |ord: i64, kind: &str, id: &str, mission: &str, v: Value| {
            c.execute(
                "INSERT INTO entity VALUES(?1,?2,?3,?4,?5,?6)",
                params![kind, id, v["project"].as_str().unwrap_or(id), mission, ord, v.to_string()],
            )
            .unwrap();
        };
        let project = |id: &str| {
            json!({"id":id,"name":"n","path":"/x","base_branch":"main","created":now(),"leader":"builtin",
            "leader_session":{"harness":"claude","session":"s1"},"leader_note":""})
        };
        put(1, "project", "p", "", project("p"));
        put(2, "project", "unused", "", project("unused"));
        put(3, "message", "a", "", json!({"id":"a","project":"p","from":"system","text":"Welcome","at":now()}));
        put(4, "message", "b", "", json!({"id":"b","project":"p","from":"user","text":"Make a poster\nfor the party","at":now()}));
        put(
            5,
            "mission",
            "m",
            "m",
            json!({"id":"m","project":"p","title":"t","goal":"g","status":"merged","parts":[],"created":now(),"updated":now()}),
        );
        put(6, "inbox", "i", "", json!({"id":"i","project":"p","text":"x","at":now()}));
        c.pragma_update(None, "user_version", 2).unwrap();
        drop(c);
        let db = Db::open(&path).unwrap();
        let all = db.list::<Chat>("", "").unwrap();
        assert_eq!(all.len(), 1, "a project nobody talked in has none");
        assert_eq!((all[0].id.as_str(), all[0].title.as_str(), all[0].unread), ("p", "Make a poster", false));
        assert_eq!(all[0].leader_session.as_ref().unwrap().session, "s1");
        assert_eq!((db.get::<Mission>("m").unwrap().chat, db.get::<Inbox>("i").unwrap().chat), ("p".into(), "p".into()));
        assert_eq!(db.said(&all[0], 10).unwrap().len(), 2);
        db.forget("p").unwrap();
        assert!(db.list::<Message>("", "").unwrap().is_empty() && db.list::<Mission>("", "").unwrap().is_empty());
        assert_eq!(db.list::<Project>("", "").unwrap().len(), 2);
    }
    #[test]
    fn small_writes_go_together() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("t.db");
        let db = Db::open(&path).unwrap();
        let wal = || std::fs::metadata(d.path().join("t.db-wal")).map_or(0, |m| m.len());
        db.put(&HarnessState { name: "x".into(), ..Default::default() }).unwrap();
        let before = wal();
        for i in 0..200 {
            db.log("r", "text", &format!("{i}"), Value::Null).unwrap();
            db.update_soon::<HarnessState>("x", |h| h.version = i.to_string()).unwrap();
        }
        // Everything is there for whoever asks for it, in order.
        let l = db.logs("r", i64::MAX, 500).unwrap();
        assert!(l.len() == 200 && l[199].text == "199" && l[0].seq < l[199].seq);
        assert_eq!(db.get::<HarnessState>("x").unwrap().version, "199");
        assert!(wal() - before < 300_000, "{} bytes", wal() - before);
        // Without anybody asking it is written soon, and a firm write takes it along at once.
        db.log("s", "text", "a", Value::Null).unwrap();
        std::thread::sleep(TOGETHER * 3);
        assert!(db.lock().is_autocommit());
        db.log("s", "text", "b", Value::Null).unwrap();
        db.update::<HarnessState>("x", |_| {}).unwrap();
        assert!(db.lock().is_autocommit());
        db.log("s", "text", "c", Value::Null).unwrap();
        db.backup(&d.path().join("copy.db")).unwrap();
        db.log("s", "text", "d", Value::Null).unwrap();
        drop(db);
        let count = |p: &Path| Connection::open(p).unwrap().query_row("SELECT COUNT(*) FROM log WHERE run='s'", [], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!((count(&d.path().join("copy.db")), count(&path)), (3, 4));
    }
}
