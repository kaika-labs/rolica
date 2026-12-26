//! The built-in leader: a CLI session per conversation, woken when there is something to decide.
use crate::{
    config::Access,
    context,
    engine::{Engine, Live, Scope},
    harness::{self, End, clip},
    lang,
    launch::Ask,
    model::*,
    plain, setup,
};
use anyhow::Result;
use jiff::SignedDuration;
use serde_json::Value;
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::mpsc;

const CHAT_RULES: &str = "\n\n# How this conversation works\n\
You run inside Rolica. Messages reach you as events: what the user wrote, and what happened to missions. \
The last text you write in each turn is posted to the user's chat, so write it for them. \
If an event needs no word to the user, end your turn with exactly `NOOP`.\n\
Act through the `rolica` tools; describing an action does not perform it. Your working directory is a read-only copy of the project's base branch. \
This conversation is one of several the user may have; what was said in the others is not known here. \
Do not wait or poll inside a turn: end it, and you are called again when something changes.\n";

impl Engine {
    pub fn leader_system(&self, p: &Project, notes: &[context::Note], chat: bool) -> Result<String> {
        let role = self.roles.get("leader")?;
        let theirs = lang::english_name(&lang::current());
        Ok(format!(
            "# Your role: {} of project {}\n\n{}\n\n# Languages\nRolica is set to {theirs}: everything the user reads, your messages, questions and summaries, is in {theirs}. Everything the team reads is in English.\n{}\n\n# Project context\n{}",
            role.title,
            p.name,
            role.body,
            if chat { CHAT_RULES } else { "" },
            context::brief(&self.app_context(), notes)
        ))
    }

    /// Take undelivered news for a leader and mark who has it.
    pub fn take_inbox(&self, chat: &str, taker: &str) -> Result<Option<String>> {
        let _g = self.inbox_lock.lock().unwrap_or_else(|e| e.into_inner());
        // News belongs to whoever leads now, not to a leader that is on its way out.
        if (self.db.get::<Chat>(chat)?.leader == LeaderMode::External) != (taker == "external") {
            return Ok(None);
        }
        let items: Vec<Inbox> = self.inbox_of(chat)?.into_iter().filter(|i| i.run.is_empty()).collect();
        for i in &items {
            self.db.update::<Inbox>(&i.id, |i| i.run = taker.into())?;
        }
        Ok((!items.is_empty()).then(|| items.iter().map(|i| i.text.as_str()).collect::<Vec<_>>().join("\n\n---\n\n")))
    }

    pub fn settle_inbox(&self, chat: &str, taker: &str) -> Result<()> {
        for i in self.inbox_of(chat)?.into_iter().filter(|i| i.run == taker) {
            self.db.delete::<Inbox>(&i.id)?;
        }
        Ok(())
    }

    pub(crate) fn tick_leader(self: &Arc<Self>, p: &Project, c: &Chat) -> Result<()> {
        let note = |s: &str| -> Result<()> {
            if c.leader_note != s {
                self.db.update::<Chat>(&c.id, |c| c.leader_note = s.into())?;
            }
            Ok(())
        };
        let waiting = self.inbox_of(&c.id)?.iter().any(|i| i.run.is_empty());
        if !waiting {
            return note("");
        }
        if c.leader == LeaderMode::External {
            let quiet =
                c.leader_seen.is_none_or(|t| now().duration_since(t) > SignedDuration::from_mins(self.cfg.external_leader_timeout_minutes as i64));
            if quiet {
                self.release_lead(&c.id, tr!("The outside leader has gone quiet, so Rolica's own leader takes over."))?;
            }
            return Ok(());
        }
        if self.live.lock().unwrap().values().any(|l| l.chat == c.id && l.task.is_empty()) {
            return Ok(());
        }
        if self.leader_retry.lock().unwrap().get(&c.id).is_some_and(|(_, t)| *t > Instant::now()) {
            return Ok(());
        }
        let role = self.roles.get("leader")?;
        let order = if role.status == "builtin" { &self.cfg.leader_harnesses } else { &role.harnesses };
        // One failure may be the old session's fault; after a second one another CLI gets a try.
        let failing = self.leader_retry.lock().unwrap().get(&c.id).is_some_and(|(n, _)| *n >= 2);
        let avoid: Vec<String> = match failing {
            true => {
                self.db.list::<Run>(&p.id, "")?.into_iter().rfind(|r| r.chat == c.id && r.task.is_empty()).map(|r| r.harness).into_iter().collect()
            }
            false => vec![],
        };
        let harness = match self.pick_harness(p, order, self.cfg.leader_harnesses.first().map(String::as_str), Access::Read, &avoid, &|h| {
            self.role_choice(&role, h, role.difficulty.unwrap_or_default()).model
        }) {
            Ok(h) => h,
            Err(idle) => return note(&tr!("The leader could not start: {0}", idle.why)),
        };
        note("")?;
        let session = c.leader_session.clone().filter(|s| s.harness == harness).map(|s| s.session).unwrap_or_default();
        let choice = self.role_choice(&role, &harness, role.difficulty.unwrap_or_default());
        let run = Run {
            id: new_id("run"),
            project: p.id.clone(),
            chat: c.id.clone(),
            mission: String::new(),
            task: String::new(),
            role: "leader".into(),
            role_version: role.version,
            model: choice.model.clone(),
            used_model: String::new(),
            effort: choice.effort.clone(),
            wanted_effort: choice.wanted.clone(),
            used_effort: String::new(),
            ultracode: false,
            harness: harness.clone(),
            status: RunStatus::Running,
            session,
            pid: 0,
            pid_start: 0,
            started: now(),
            ended: None,
            activity: tr!("reading the news").into(),
            usage: Usage::default(),
            error: String::new(),
            final_text: String::new(),
            reported: false,
        };
        self.db.put(&run)?;
        self.tell_choice(&run, &choice)?;
        let (ctl, rx) = mpsc::unbounded_channel();
        self.live
            .lock()
            .unwrap()
            .insert(run.id.clone(), Live { ctl, chat: c.id.clone(), mission: String::new(), task: String::new(), harness, reach: vec![] });
        let (me, p, c) = (self.clone(), p.clone(), c.clone());
        tokio::spawn(async move {
            let end = me.run_leader(&p, &c, &role, &run, rx).await.unwrap_or_else(|e| End::Failed(format!("{e:#}")));
            me.wait_for_room(&p).await;
            if let Err(e) = me.leader_ended(&c, &run, end) {
                tracing::error!("leader of {} ({}): {e:#}", c.id, p.name);
            }
            me.live.lock().unwrap().remove(&run.id);
            me.poke();
        });
        Ok(())
    }

    async fn run_leader(
        self: &Arc<Self>,
        p: &Project,
        c: &Chat,
        role: &crate::roles::Role,
        run: &Run,
        rx: mpsc::UnboundedReceiver<harness::Ctl>,
    ) -> Result<End> {
        let repo = self.repo(p);
        let wt = self.lead_folder(p, c);
        {
            let lock = self.repo_lock(&p.id);
            let _g = lock.lock().await;
            let head = repo.base(&p.base_branch).await?;
            // The path stays the same, because sessions are remembered by folder.
            if wt.join(".git").exists() && repo.wt_head(&wt).await.is_ok() {
                repo.reset(&wt, &head).await?;
            } else {
                repo.add_worktree(&wt, "", &head).await?;
            }
        }
        let notes = context::load(&repo, &format!("refs/heads/{}", p.base_branch)).await.unwrap_or_default();
        let mut prompt = String::new();
        if run.session.is_empty() {
            prompt = self.catch_up(p, c)?;
        }
        let Some(news) = self.take_inbox(&c.id, &run.id)? else { return Ok(End::Done(String::new())) };
        prompt.push_str(&news);
        let system = self.leader_system(p, &notes, true)?;
        let token = self.grant(Scope::Leader { chat: Some(c.id.clone()) });
        let mut reveal = vec![self.views(&c.id), self.paths.attached(&c.id)];
        for d in &reveal {
            std::fs::create_dir_all(d)?;
        }
        for m in self.missions_of(c)?.into_iter().filter(|m| m.status.is_open()) {
            reveal.extend(m.parts.iter().map(|part| PathBuf::from(&part.worktree)));
            reveal.push(self.shared(&m.id));
        }
        let ask = Ask { p, role, run, cwd: &wt, access: Access::Read, token: &token, prompt, task: "", reveal, write: vec![] };
        let spec = self.spec(ask, |skills| system + &crate::prompts::skills(skills)).inspect_err(|_| self.revoke(&token))?;
        let me = self.clone();
        let (cid, rid) = (c.id.clone(), run.id.clone());
        let next: harness::NextTurn = Box::new(move |last| {
            let _ = me.leader_said(&cid, last);
            let _ = me.settle_inbox(&cid, &rid);
            me.take_inbox(&cid, &rid).ok().flatten()
        });
        let end = self.drive(run, spec, rx, next).await;
        self.revoke(&token);
        Ok(end)
    }

    /// Where a leader finds the other projects it opened.
    pub fn views(&self, chat: &str) -> PathBuf {
        self.paths.views().join(chat)
    }

    /// Give a leader a current copy of another project to read.
    pub async fn open_view(&self, chat: &str, p: &Project) -> Result<PathBuf> {
        let repo = self.repo(p);
        let dir = self.view_folder(chat, p);
        let lock = self.repo_lock(&p.id);
        let _g = lock.lock().await;
        let head = repo.base(&p.base_branch).await?;
        if dir.join(".git").exists() && repo.wt_head(&dir).await.is_ok() {
            repo.reset(&dir, &head).await?;
        } else {
            repo.add_worktree(&dir, "", &head).await?;
        }
        Ok(dir)
    }

    fn leader_said(&self, chat: &str, text: &str) -> Result<()> {
        let t = text.trim().trim_end_matches("NOOP").trim_end_matches('`').trim();
        if t.is_empty() {
            return Ok(());
        }
        self.say(chat, "", "leader", "text", t, Value::Null)
    }

    /// What a leader without memory of this conversation needs to pick up the thread.
    fn catch_up(&self, p: &Project, c: &Chat) -> Result<String> {
        let mut s = String::new();
        for m in self.missions_of(c)?.iter().filter(|m| m.status.is_open()) {
            s.push_str(&format!("{}\n\n", clip(&self.describe(m)?, 6000)));
        }
        let msgs = self.db.said(c, 40)?;
        let msgs: Vec<&Message> = msgs.iter().filter(|m| m.from != "system").collect();
        let recent: Vec<String> = msgs[msgs.len().saturating_sub(24)..]
            .iter()
            .map(|m| format!("{}: {}{}", m.from, clip(&m.text, 1200), self.attached_to(&c.id, &m.data)))
            .collect();
        // The message that began it is in the news below.
        if recent.len() > 1 || !s.is_empty() {
            s.push_str(&format!("# Conversation so far (already handled unless repeated below)\n{}\n\n", recent.join("\n\n")));
        }
        if !s.is_empty() {
            s = format!("You are taking over as leader of this conversation. Where things stand:\n\n{s}\n");
        }
        let others = self.others(p, Some(c))?;
        if !others.is_empty() {
            s.push_str(&format!(
                "# Other conversations in this project\nEach has a leader of its own, and their missions are not yours to steer. \
                 If one of them touches what you are asked for, say so to the user. read_conversation shows what was said there.\n{others}\n"
            ));
        }
        if !s.is_empty() {
            s.push_str("# New events\n");
        }
        Ok(s)
    }

    fn leader_ended(&self, c: &Chat, run: &Run, end: End) -> Result<()> {
        let r = self.close_run(&run.id, &end)?;
        match &end {
            End::Done(_) => {
                self.settle_inbox(&c.id, &run.id)?;
                self.leader_retry.lock().unwrap().remove(&c.id);
                // It answered the user's review without starting any work, so it is the user's turn again.
                if self.inbox_of(&c.id)?.is_empty() {
                    for m in self.missions_of(c)?.iter().filter(|m| m.changes_requested) {
                        self.db.update::<Mission>(&m.id, |m| m.changes_requested &= m.status != MissionStatus::InReview)?;
                    }
                }
                self.db.update::<Chat>(&c.id, |c| {
                    c.leader_session = (!r.session.is_empty()).then(|| LeaderSession { harness: r.harness.clone(), session: r.session.clone() });
                    c.leader_note.clear();
                })?;
            }
            End::Stopped if self.db.find::<Chat>(&c.id)?.is_none_or(|c| c.archived.is_some()) => self.settle_inbox(&c.id, &run.id)?,
            End::Stopped => {
                // Nobody handled this news if the daemon stops or somebody else takes over.
                if self.is_stopping() || self.db.get::<Chat>(&c.id)?.leader == LeaderMode::External {
                    return self.redeliver(&run.id);
                }
                // What the user said is dropped with the turn. News from the team must reach the
                // leader some time, or a blocked mission would wait for ever; but not right away.
                let mut kept = false;
                for i in self.inbox_of(&c.id)?.into_iter().filter(|i| i.run == run.id) {
                    if i.mission.is_empty() {
                        self.db.delete::<Inbox>(&i.id)?;
                    } else {
                        self.db.update::<Inbox>(&i.id, |i| i.run.clear())?;
                        kept = true;
                    }
                }
                let mut text = tr!("You stopped the leader's turn.").to_string();
                if kept {
                    self.leader_retry.lock().unwrap().insert(c.id.clone(), (0, Instant::now() + Duration::from_secs(600)));
                    text.push_str(tr!(" The leader will read the team's news when you write, or in 10 minutes."));
                }
                self.say(&c.id, "", "system", "notice", &text, Value::Null)?;
            }
            End::Limited { .. } | End::Login(_) => {
                self.redeliver(&run.id)?;
                self.say(
                    &c.id,
                    "",
                    "system",
                    "notice",
                    &tr!("{0} has no turns left or needs you to sign in again, so the leader moves to another assistant. If there is none, the work is kept and goes on by itself when there is.", setup::title(&run.harness)),
                    Value::Null,
                )?;
            }
            End::Failed(e) => {
                self.redeliver(&run.id)?;
                if self.model_failed(run, e)? {
                    return Ok(());
                }
                // A leader runs nothing that takes long, so silence is the CLI's own trouble.
                if e.contains(harness::SILENT) {
                    self.mark_harness(&run.harness, "limited", tr!("no answer"), None)?;
                }
                let n = {
                    let mut g = self.leader_retry.lock().unwrap();
                    let c = g.entry(c.id.clone()).or_insert((0, Instant::now()));
                    c.0 += 1;
                    c.1 = Instant::now() + Duration::from_secs(5 * 4u64.pow((c.0 - 1).min(4)));
                    c.0
                };
                // A session that cannot be resumed is the likeliest cause, so start afresh.
                self.db.update::<Chat>(&c.id, |c| {
                    c.leader_session = None;
                    c.leader_note = tr!("The leader will try again by itself, because {0}.", plain::run(e));
                })?;
                if n == 3 {
                    self.say(
                        &c.id,
                        "",
                        "system",
                        "notice",
                        &tr!(
                            "The leader tried 3 times without success, because {0}. Rolica keeps trying.\n\nDetails: {1}",
                            plain::run(e),
                            clip(e, 600)
                        ),
                        Value::Null,
                    )?;
                }
            }
        }
        Ok(())
    }

    pub fn release_lead(&self, chat: &str, why: &str) -> Result<()> {
        {
            let _g = self.inbox_lock.lock().unwrap_or_else(|e| e.into_inner());
            self.db.update::<Chat>(chat, |c| {
                c.leader = LeaderMode::Builtin;
                c.leader_seen = None;
            })?;
            for i in self.inbox_of(chat)?.into_iter().filter(|i| i.run == "external") {
                self.db.update::<Inbox>(&i.id, |i| i.run.clear())?;
            }
        }
        self.say(chat, "", "system", "notice", why, Value::Null)?;
        self.poke();
        Ok(())
    }
}
