//! Conversations: begin one for each thing to do, find it again, put it away.
use crate::{
    db::blocking,
    engine::{Engine, slug},
    harness::clip,
    lang,
    mission::word,
    model::*,
};
use anyhow::{Context, Result, bail, ensure};
use jiff::SignedDuration;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// Where files wait that were brought but not sent yet.
const BROUGHT: &str = "new";

/// The name of a file without anything that would lead elsewhere or trouble a program.
fn name_of(f: &Path) -> String {
    let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let name: String = name.chars().map(|c| if c.is_control() || r#"\/:*?"<>|`"#.contains(c) { '_' } else { c }).collect();
    let name = name.trim_matches([' ', '.']);
    let long = name.chars().count().saturating_sub(120);
    // The end tells what kind of file it is.
    let name: String = name.chars().skip(long).collect();
    if name.is_empty() { "file".into() } else { name }
}

/// What to call a conversation that began with these words, until there is something better.
pub fn title_of(text: &str) -> String {
    const MOST: usize = 60;
    let line = text.lines().map(|l| l.trim_start_matches(['#', '>', '-', '*', ' ', '\t']).trim()).find(|l| !l.is_empty()).unwrap_or("");
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= MOST {
        return line;
    }
    let cut: String = line.chars().take(MOST).collect();
    // Not in the middle of a word, unless there are no spaces to go by.
    let end = cut.rfind(' ').filter(|i| *i > MOST / 2).unwrap_or(cut.len());
    format!("{}…", cut[..end].trim_end_matches([',', '.', ';', ':', ' ']))
}

/// For comparing what people type: `Đội Ngũ` is found by `doi ngu`.
fn plain(s: &str) -> String {
    lang::bare(&lang::local(s)).to_lowercase()
}

/// The place in a text where the words were found.
fn around(text: &str, word: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    // Taking accents off leaves the number of letters as it is for nearly every script; elsewhere it is only a guess at the place.
    let before = plain(&flat).find(word).map_or(0, |i| plain(&flat)[..i].chars().count());
    let from = before.saturating_sub(40);
    let cut: String = flat.chars().skip(from).take(160).collect();
    format!("{}{cut}{}", if from > 0 { "…" } else { "" }, if flat.chars().count() > from + 160 { "…" } else { "" })
}

impl Engine {
    pub fn inbox_of(&self, chat: &str) -> Result<Vec<Inbox>> {
        Ok(self.db.list::<Inbox>("", "")?.into_iter().filter(|i| i.chat == chat).collect())
    }
    /// Those that still wait for an answer.
    pub fn questions_of(&self, chat: &str) -> Result<Vec<Question>> {
        Ok(self.db.list::<Question>("", "")?.into_iter().filter(|q| q.chat == chat && q.answer.is_none()).collect())
    }
    pub fn missions_of(&self, c: &Chat) -> Result<Vec<Mission>> {
        Ok(self.db.list::<Mission>(&c.project, "")?.into_iter().filter(|m| m.chat == c.id).collect())
    }

    pub fn new_chat(&self, p: &Project, title: &str) -> Result<Chat> {
        let c = Chat {
            id: new_id("cht"),
            project: p.id.clone(),
            title: title.into(),
            named: false,
            created: now(),
            active: now(),
            pinned: false,
            unread: false,
            archived: None,
            leader: LeaderMode::Builtin,
            leader_seen: None,
            leader_session: None,
            leader_note: String::new(),
        };
        self.db.put(&c)?;
        Ok(c)
    }

    /// The conversation of a project where something was said last.
    pub fn last_chat(&self, project: &str) -> Result<Option<Chat>> {
        Ok(self.db.list::<Chat>(project, "")?.into_iter().filter(|c| c.archived.is_none()).max_by_key(|c| c.active))
    }

    /// A conversation as people name it: by id, by title, or `last`.
    pub fn find_chat(&self, project: Option<&str>, name: &str) -> Result<Chat> {
        if name == "last" {
            let p = self.find_project(project)?;
            return self.last_chat(&p.id)?.with_context(|| tr!("there is no conversation in {0} yet", p.name));
        }
        if let Some(c) = self.db.find::<Chat>(name)? {
            return Ok(c);
        }
        let hits: Vec<Chat> = self.db.list::<Chat>("", "")?.into_iter().filter(|c| lang::local(&c.title) == name).collect();
        match hits.as_slice() {
            [c] => Ok(c.clone()),
            [] => bail!(tr!("there is no conversation {0}", name)),
            _ => bail!(tr!("several conversations are called {0}; use the id instead", name)),
        }
    }

    /// Where a notice about something in a project belongs: with its mission, or where the user talked last.
    pub fn chat_about(&self, project: &str, data: &Value) -> String {
        let mission = [&data["mission"], &data["id"]].into_iter().filter_map(|v| v.as_str()).find_map(|id| self.db.find::<Mission>(id).ok()?);
        mission.map(|m| m.chat).or_else(|| Some(self.last_chat(project).ok()??.id)).unwrap_or_default()
    }

    /// The user writes: into a conversation, or into a new one. `files` are copied, so that the team
    /// can read them wherever they lie, and nothing it does reaches the originals.
    pub fn user_says(&self, p: &Project, chat: Option<Chat>, text: &str, files: &[String]) -> Result<Chat> {
        let text = text.trim();
        ensure!(!text.is_empty() || !files.is_empty(), tr!("the message is empty"));
        self.may_run()?;
        for f in files {
            ensure!(Path::new(f).is_file(), tr!("{0} is not a file that can be read", f));
        }
        let title = if text.is_empty() { title_of(&name_of(Path::new(&files[0]))) } else { title_of(text) };
        let c = match chat {
            Some(c) => c,
            None => self.new_chat(p, &title)?,
        };
        let data = match files {
            [] => Value::Null,
            _ => json!({"files":blocking(|| self.take_files(&c.id, files))?}),
        };
        let c = self.db.update::<Chat>(&c.id, |c| {
            c.archived = None;
            c.unread = false;
            if c.title.is_empty() {
                c.title = title.clone();
            }
        })?;
        // Whoever writes into a project that is out of sight wants to see it.
        if self.project(&c.project)?.archived {
            self.db.update::<Project>(&c.project, |p| p.archived = false)?;
        }
        let with = self.attached_to(&c.id, &data);
        self.say(&c.id, "", "user", "text", text, data)?;
        self.leader_retry.lock().unwrap().remove(&c.id);
        self.tell_leader(&c.id, "", format!("Message from the user:\n{text}{with}"))?;
        Ok(c)
    }

    /// Copy files into the folder of a conversation, or move them if the page has just brought them.
    fn take_files(&self, chat: &str, files: &[String]) -> Result<Vec<Value>> {
        let dir = self.paths.attached(chat);
        std::fs::create_dir_all(&dir)?;
        let mut out = vec![];
        for f in files.iter().map(Path::new) {
            let name = name_of(f);
            let (stem, end) =
                name.rsplit_once('.').filter(|(s, _)| !s.is_empty()).map_or((name.as_str(), String::new()), |(s, e)| (s, format!(".{e}")));
            let name = (1..).map(|n| if n == 1 { name.clone() } else { format!("{stem} ({n}){end}") }).find(|n| !dir.join(n).exists()).unwrap();
            let to = dir.join(&name);
            let brought = f.starts_with(self.paths.attached(BROUGHT)) && std::fs::rename(f, &to).is_ok();
            if !brought {
                std::fs::copy(f, &to).with_context(|| format!("copy {}", f.display()))?;
            }
            out.push(json!({"name":name,"size":std::fs::metadata(&to)?.len()}));
        }
        Ok(out)
    }

    /// What an agent is told about the files that came with a message.
    pub fn attached_to(&self, chat: &str, data: &Value) -> String {
        let files: Vec<String> = data["files"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|f| f["name"].as_str())
            .map(|n| format!("- `{}`", self.paths.attached(chat).join(n).display()))
            .collect();
        if files.is_empty() {
            return String::new();
        }
        format!(
            "\n\nFiles from the user, to read but not to change:\n{}\nEverybody in the team can read them there: give the whole path in the brief of each task that needs one.",
            files.join("\n")
        )
    }

    /// A place for a file that the page is about to bring, before its message is sent.
    pub fn place_for(&self, name: &str) -> Result<PathBuf> {
        let all = self.paths.attached(BROUGHT);
        for old in std::fs::read_dir(&all).into_iter().flatten().flatten() {
            let age = old.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
            if age.is_some_and(|a| a > Duration::from_secs(2 * 86400)) {
                let _ = std::fs::remove_dir_all(old.path());
            }
        }
        let dir = all.join(new_id("up"));
        std::fs::create_dir_all(&dir)?;
        Ok(dir.join(name_of(Path::new(name))))
    }

    /// Everything about one conversation, for whoever opens it.
    pub fn whole_chat(&self, c: &Chat) -> Result<Value> {
        let missions = self.missions_of(c)?;
        let (tasks, mut runs) = crate::actions::work_of(self, &missions)?;
        let own: Vec<Run> = self.db.list::<Run>(&c.project, "")?.into_iter().filter(|r| r.chat == c.id && r.task.is_empty()).collect();
        runs.extend(own.into_iter().rev().take(20));
        let notes: Vec<Note> = missions.iter().flat_map(|m| self.notes(&m.id, &m.project)).collect();
        Ok(json!({"chat":c,"message":self.db.said(c, 3000)?,"mission":missions,"task":tasks,"run":runs,"note":notes}))
    }

    /// The other conversations of a project, for a leader: what they are about and what is going on in them.
    pub fn others(&self, p: &Project, but: Option<&Chat>) -> Result<String> {
        let mut all: Vec<Chat> = self
            .db
            .list::<Chat>(&p.id, "")?
            .into_iter()
            .filter(|c| c.archived.is_none() && !c.title.is_empty() && but.is_none_or(|b| b.id != c.id))
            .collect();
        all.sort_by_key(|c| std::cmp::Reverse(c.active));
        let mut s = String::new();
        for c in all.iter().take(12) {
            let open: Vec<String> = self
                .missions_of(c)?
                .iter()
                .filter(|m| m.status.is_open())
                .map(|m| format!("\"{}\" is {}", lang::english(&m.title), word(&m.status)))
                .collect();
            s.push_str(&format!(
                "- {} \"{}\"{}\n",
                c.id,
                lang::english(&c.title),
                if open.is_empty() { String::new() } else { format!(": {}", open.join(", ")) }
            ));
        }
        Ok(s)
    }

    /// One conversation of a project as another leader reads it.
    pub fn retell(&self, p: &Project, id: &str) -> Result<String> {
        let c = self.db.find::<Chat>(id)?.filter(|c| c.project == p.id).with_context(|| format!("no conversation {id} in this project"))?;
        let mut s = format!("# {}\n", lang::english(&c.title));
        for m in self.missions_of(&c)? {
            s.push_str(&format!("Mission {} \"{}\": {}. {}\n", m.id, m.title, word(&m.status), clip(&m.summary, 800)));
        }
        for m in self.db.said(&c, 60)?.iter().filter(|m| m.from != "system") {
            s.push_str(&format!("\n{}: {}\n", m.from, clip(&m.text, 1500)));
        }
        Ok(clip(&s, 40_000))
    }

    /// Put a conversation away. Nothing is lost, and writing into it brings it back.
    pub async fn archive_chat(&self, id: &str, cancel: bool) -> Result<()> {
        let c = self.db.get::<Chat>(id)?;
        for m in self.missions_of(&c)?.iter().filter(|m| m.status.is_open()) {
            ensure!(cancel, tr!("\"{0}\" is not finished yet. Finish it first, or cancel it together with the conversation", m.title));
            self.cancel_mission(&m.id).await?;
        }
        ensure!(self.close_chat(&c, |_| Ok(true))?, tr!("the leader has just started something new here; please look at it first"));
        self.after_closing(c);
        Ok(())
    }

    /// Mark it as put away, unless there is open work or `still` says that things have changed.
    fn close_chat(&self, c: &Chat, still: impl Fn(&Chat) -> Result<bool>) -> Result<bool> {
        // No plan can come in between, see `propose_plan`, and no message, see `tell_leader`.
        let _g = self.decide.lock().unwrap_or_else(|e| e.into_inner());
        let _i = self.inbox_lock.lock().unwrap_or_else(|e| e.into_inner());
        if self.missions_of(c)?.iter().any(|m| m.status.is_open()) || !still(&self.db.get(&c.id)?)? {
            return Ok(false);
        }
        self.db.update::<Chat>(&c.id, |c| {
            c.archived = Some(now());
            c.pinned = false;
            c.unread = false;
            c.leader = LeaderMode::Builtin;
            c.leader_seen = None;
            c.leader_note.clear();
        })?;
        for i in self.inbox_of(&c.id)? {
            self.db.delete::<Inbox>(&i.id)?;
        }
        for q in self.questions_of(&c.id)? {
            self.db.update::<Question>(&q.id, |q| q.answer = Some(tr!("(no longer needed, the conversation was put away)").into()))?;
        }
        Ok(true)
    }

    fn after_closing(&self, c: Chat) {
        self.leader_retry.lock().unwrap().remove(&c.id);
        self.stop_runs(|l| l.chat == c.id);
        let me = self.me();
        tokio::spawn(async move {
            if let Err(e) = me.clear_up(&c).await {
                tracing::warn!("folders of conversation {}: {e:#}", c.id);
            }
        });
    }

    pub fn restore_chat(&self, id: &str) -> Result<Chat> {
        let c = self.db.update::<Chat>(id, |c| {
            c.archived = None;
            // Otherwise it would be put away again at once.
            c.active = now();
        })?;
        self.db.update::<Project>(&c.project, |p| p.archived = false)?;
        Ok(c)
    }

    /// Delete a conversation for good. What its missions brought into the project stays there.
    pub async fn delete_chat(&self, id: &str, cancel: bool) -> Result<()> {
        let c = self.db.get::<Chat>(id)?;
        self.archive_chat(id, cancel).await?;
        ensure!(self.clear_up(&c).await?, tr!("something is still running in this conversation; please try again in a moment"));
        // Whoever wrote into it or brought it back meanwhile wants to keep it.
        let _g = self.decide.lock().unwrap_or_else(|e| e.into_inner());
        let _i = self.inbox_lock.lock().unwrap_or_else(|e| e.into_inner());
        ensure!(self.db.get::<Chat>(id)?.archived.is_some(), tr!("somebody has just written here; please look at it first"));
        self.db.forget(id)?;
        let _ = std::fs::remove_dir_all(self.paths.attached(id));
        Ok(())
    }

    /// Begin a second conversation with what was said so far, to try another way without losing the first.
    pub fn fork_chat(&self, id: &str) -> Result<Chat> {
        let c = self.db.get::<Chat>(id)?;
        let p = self.project(&c.project)?;
        let n = self.new_chat(&p, &tr!("{0} (copy)", c.title))?;
        for f in std::fs::read_dir(self.paths.attached(&c.id)).into_iter().flatten().flatten() {
            std::fs::create_dir_all(self.paths.attached(&n.id))?;
            blocking(|| std::fs::copy(f.path(), self.paths.attached(&n.id).join(f.file_name())))?;
        }
        // Plans and results belong to the missions of the first one.
        for m in self.db.said(&c, 3000)?.into_iter().filter(|m| m.from != "system" && matches!(m.kind.as_str(), "text" | "question")) {
            let data = if m.data["files"].is_array() { json!({"files":m.data["files"]}) } else { Value::Null };
            self.db.put(&Message { id: new_id("msg"), chat: n.id.clone(), mission: String::new(), kind: "text".into(), data, ..m })?;
        }
        self.say(&n.id, "", "system", "notice", &tr!("This is a copy of \"{0}\". What you say here changes nothing there.", c.title), Value::Null)?;
        self.db.get(&n.id)
    }

    /// Conversations where all the words occur, in the title, the name of the project or in what was said.
    pub fn search_chats(&self, words: &str) -> Result<Vec<Value>> {
        let words: Vec<String> = plain(words).split_whitespace().map(String::from).collect();
        let mut chats = self.db.list::<Chat>("", "")?;
        chats.sort_by_key(|c| std::cmp::Reverse(c.active));
        let has = |text: &str| words.iter().all(|w| text.contains(w.as_str()));
        let mut said: std::collections::HashMap<String, String> = Default::default();
        if !words.is_empty() {
            for m in self.db.list::<Message>("", "")?.into_iter().rev().filter(|m| m.from != "system") {
                if !said.contains_key(&m.chat) && has(&plain(&m.text)) {
                    said.insert(m.chat, around(&lang::local(&m.text), &words[0]));
                }
            }
        }
        let names: std::collections::HashMap<String, String> = self.db.list::<Project>("", "")?.into_iter().map(|p| (p.id, p.name)).collect();
        let named = |c: &Chat| has(&plain(&format!("{} {}", c.title, names.get(&c.project).map_or("", String::as_str))));
        // Whoever remembers the title wants that one first.
        let (first, rest): (Vec<Chat>, Vec<Chat>) = chats.into_iter().filter(|c| named(c) || said.contains_key(&c.id)).partition(|c| named(c));
        Ok(first.into_iter().chain(rest).take(60).map(|c| json!({"said":said.get(&c.id),"project_name":names.get(&c.project),"chat":c})).collect())
    }

    pub fn lead_folder(&self, p: &Project, c: &Chat) -> PathBuf {
        self.paths.worktrees().join(format!("{}-{}-lead", slug(&p.name), c.id))
    }
    pub fn view_folder(&self, chat: &str, p: &Project) -> PathBuf {
        self.views(chat).join(format!("{}-{}-for-{chat}", slug(&p.name), p.id))
    }

    /// Remove the folders of a leader that is not needed any more. They come back when it is.
    /// Returns whether they are gone; they stay when somebody still works in them, or again.
    async fn clear_up(&self, c: &Chat) -> Result<bool> {
        let used = || {
            self.live.lock().unwrap().values().any(|l| l.chat == c.id)
                || self.db.find::<Chat>(&c.id).is_ok_and(|c| c.is_some_and(|c| c.archived.is_none()))
        };
        let t = Instant::now();
        while self.live.lock().unwrap().values().any(|l| l.chat == c.id) {
            if t.elapsed() > Duration::from_secs(20) {
                return Ok(false);
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        for p in self.db.list::<Project>("", "")? {
            let mut dirs = vec![self.view_folder(&c.id, &p)];
            if p.id == c.project {
                dirs.push(self.lead_folder(&p, c));
            }
            for d in dirs.iter().filter(|d| d.exists()) {
                let lock = self.repo_lock(&p.id);
                let _g = lock.lock().await;
                // The user may have written again meanwhile.
                if used() {
                    return Ok(false);
                }
                self.repo(&p).remove_worktree(d).await?;
            }
        }
        if used() {
            return Ok(false);
        }
        let _ = std::fs::remove_dir_all(self.views(&c.id));
        Ok(true)
    }

    /// Put away what the user is done with, if they want that done by itself, and clear up after what is put away.
    pub async fn tidy_chats(&self) -> Result<()> {
        let days = self.cfg.archive_after_days as i64;
        for c in blocking(|| self.db.list::<Chat>("", ""))? {
            if c.archived.is_some() {
                if self.project(&c.project).is_ok_and(|p| self.lead_folder(&p, &c).exists()) {
                    self.clear_up(&c).await?;
                }
                continue;
            }
            let seen = c.active;
            let old = days > 0 && now().duration_since(c.active) > SignedDuration::from_hours(days * 24);
            if (old || self.cfg.archive_when_taken)
                && self
                    .close_chat(&c, |c| Ok(self.is_idle(c)? && ((old && c.active == seen) || (self.cfg.archive_when_taken && self.is_taken(c)?))))?
            {
                self.after_closing(c);
            }
        }
        Ok(())
    }

    /// Nobody works in it, nothing waits in it, and the user has seen all of it and did not ask to keep it at hand.
    fn is_idle(&self, c: &Chat) -> Result<bool> {
        Ok(!c.pinned
            && !c.unread
            && c.leader == LeaderMode::Builtin
            && !self.live.lock().unwrap().values().any(|l| l.chat == c.id)
            && self.inbox_of(&c.id)?.is_empty()
            && self.questions_of(&c.id)?.is_empty()
            && !self.missions_of(c)?.iter().any(|m| m.status.is_open()))
    }

    /// The user took the last result and has not said anything since.
    fn is_taken(&self, c: &Chat) -> Result<bool> {
        let Some(m) = self.missions_of(c)?.pop().filter(|m| m.status == MissionStatus::Merged && m.undone.is_none()) else { return Ok(false) };
        let last = self.db.said(c, 200)?.into_iter().rfind(|m| m.from == "user").map(|m| m.at);
        Ok(last.is_none_or(|l| m.finished.is_some_and(|f| l < f)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn titles() {
        assert_eq!(title_of("  \n## Thiệp mời  đám cưới\nMàu xanh"), "Thiệp mời đám cưới");
        let long = title_of("Please look at every photo in the folder and sort them by the year in which they were taken");
        assert_eq!(long, "Please look at every photo in the folder and sort them by…");
        assert_eq!(title_of(&"字".repeat(80)).chars().count(), 61);
        assert_eq!(title_of(""), "");
    }
    #[test]
    fn found_words_are_shown_where_they_are() {
        let text = format!("{} Đội ngũ của tôi {}", "a ".repeat(60), "b ".repeat(200));
        let s = around(&text, "doi ngu");
        assert!(s.starts_with('…') && s.ends_with('…') && s.contains("Đội ngũ của tôi"), "{s}");
        assert_eq!(around("Đội ngũ", "doi"), "Đội ngũ");
    }
}
