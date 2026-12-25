//! How agents of a mission talk to each other while they work.
//!
//! What one says is kept as a note and reaches the others at the next chance their CLI gives:
//! with the result of their next tool where that is possible, or when their turn ends. Nobody
//! is interrupted in the middle of a thought, and nothing is lost when nobody listens yet.
use crate::{
    config::Protocol,
    engine::Engine,
    harness::{Ctl, clip},
    mission::word,
    model::*,
};
use anyhow::{Context, Result, ensure};
use std::time::Duration;

pub const LEADER: &str = "leader";
pub const ALL: &str = "all";

/// More than this from one task is chatter, and somebody pays for reading it.
const MOST: usize = 30;

fn one(n: &Note) -> String {
    let from = if n.from == LEADER { "The leader".to_string() } else { format!("`{}`", n.from) };
    match (n.asks, n.answers.is_empty()) {
        (true, _) => {
            format!("{from} asks you (question {}): {}\nAnswer with the `tell_team` tool: to `{}`, answers `{}`.", n.id, n.text, n.from, n.id)
        }
        (_, false) => format!("{from} answers your question: {}", n.text),
        _ => format!("{from} says{}: {}", if n.to == ALL { " to everybody" } else { "" }, n.text),
    }
}

impl Engine {
    pub fn notes(&self, m: &str, project: &str) -> Vec<Note> {
        self.db.list::<Note>(project, m).unwrap_or_default()
    }

    /// Send a note. `answers` names the question it replies to.
    pub fn tell(&self, m: &Mission, from: &str, to: &str, text: &str, asks: bool, answers: &str) -> Result<Note> {
        let tasks = self.db.list::<Task>(&m.project, &m.id)?;
        let to = to.trim().trim_matches('`');
        ensure!(to == ALL || to == LEADER || tasks.iter().any(|t| t.key == to), "there is no task `{to}`; team_status shows them");
        ensure!(to != from, "that is yourself");
        let notes = self.notes(&m.id, &m.project);
        ensure!(
            from == LEADER || notes.iter().filter(|n| n.from == from).count() < MOST,
            "you have sent enough messages; put the rest into your report"
        );
        ensure!(answers.is_empty() || notes.iter().any(|n| n.id == answers && n.asks), "there is no question {answers}");
        let n = Note {
            id: new_id("nte"),
            project: m.project.clone(),
            mission: m.id.clone(),
            from: from.into(),
            to: to.into(),
            text: clip(text.trim(), 6000),
            asks,
            answers: answers.into(),
            seen: vec![],
            at: now(),
        };
        self.db.put(&n)?;
        if to == LEADER {
            self.tell_leader(
                &m.project,
                &m.id,
                format!("The agent of task `{from}` (mission_id {}) writes to you:\n{}\nUse message_task if it needs an answer.", m.id, n.text),
            )?;
        }
        // Codex takes words in the middle of a turn; the others get them from `news_for`.
        for t in tasks.iter().filter(|t| t.key != from && (to == ALL || t.key == to)) {
            let live = self.live.lock().unwrap().values().find(|l| l.task == t.id).map(|l| (l.ctl.clone(), l.harness.clone()));
            if let Some((ctl, cli)) = live
                && self.cfg.harness.get(&cli).is_some_and(|h| h.protocol == Protocol::Codex)
                && let Some(news) = self.news_for(&t.id)
            {
                let _ = ctl.send(Ctl::Say(news));
            }
        }
        Ok(n)
    }

    /// What this task has not heard yet, marked as heard.
    pub fn news_for(&self, task: &str) -> Option<String> {
        let t = self.db.find::<Task>(task).ok()??;
        let _g = self.inbox_lock.lock().unwrap_or_else(|e| e.into_inner());
        let new: Vec<Note> = self
            .notes(&t.mission, &t.project)
            .into_iter()
            .filter(|n| n.from != t.key && (n.to == t.key || n.to == ALL) && !n.seen.contains(&t.id))
            // Older words to everybody are for those who were there; later tasks read the reports.
            .filter(|n| n.to != ALL || t.started.is_none_or(|s| n.at >= s) || !t.depends_on.contains(&n.from))
            .collect();
        for n in &new {
            let _ = self.db.update::<Note>(&n.id, |n| n.seen.push(t.id.clone()));
        }
        (!new.is_empty()).then(|| format!("# Messages from your team\n{}", new.iter().map(one).collect::<Vec<_>>().join("\n\n")))
    }

    /// Ask another agent and wait a little for the answer.
    pub async fn ask_teammate(&self, m: &Mission, from: &Task, to: &str, question: &str) -> Result<String> {
        let to = to.trim().trim_matches('`');
        let tasks = self.db.list::<Task>(&m.project, &m.id)?;
        let t = tasks.iter().find(|t| t.key == to).with_context(|| format!("there is no task `{to}`; team_status shows them"))?;
        if t.status == TaskStatus::Done {
            let r = t.report.as_ref().map(|r| clip(&r.summary, 8000)).unwrap_or_default();
            return Ok(format!("`{to}` is finished and can no longer answer. Its report:\n{r}"));
        }
        let n = self.tell(m, &from.key, to, question, true, "")?;
        if t.status != TaskStatus::Running {
            return Ok(format!(
                "`{to}` has not started yet and will read your question when it does. Go on with what you can decide yourself, and say in your report what you assumed."
            ));
        }
        for _ in 0..180 {
            tokio::time::sleep(Duration::from_secs(1)).await;
            if let Some(a) = self.notes(&m.id, &m.project).into_iter().find(|a| a.answers == n.id) {
                self.db.update::<Note>(&a.id, |a| a.seen.push(from.id.clone()))?;
                return Ok(format!("`{to}` answers: {}", a.text));
            }
            // Two that ask each other would both wait in vain.
            if let Some(q) = self.notes(&m.id, &m.project).into_iter().find(|q| q.asks && q.to == from.key && !q.seen.contains(&from.id)) {
                return Ok(format!("No answer yet; it will reach you later. Meanwhile somebody waits for you.\n{}", one(&q)));
            }
            if !self.is(&t.id, TaskStatus::Running) {
                return Ok(format!("`{to}` stopped working before it answered. Go on with what you can decide yourself."));
            }
        }
        Ok("No answer within 3 minutes. Go on with other parts of your work; the answer will reach you when it comes.".into())
    }

    /// Who does what, for an agent that wants to know.
    pub fn team_status(&self, m: &Mission, me: &str) -> Result<String> {
        let mut s = format!("Mission: {}\n", m.title);
        for t in self.db.list::<Task>(&m.project, &m.id)? {
            s.push_str(&format!("- `{}` {} [{}] {}{}", t.key, t.title, t.role, word(&t.status), if t.key == me { " (you)" } else { "" }));
            if !t.depends_on.is_empty() && t.status == TaskStatus::Pending {
                s.push_str(&format!(", after {}", t.depends_on.join(", ")));
            }
            if let Some(r) = t.report.as_ref().filter(|_| t.status == TaskStatus::Done) {
                s.push_str(&format!("\n  Result: {}", clip(r.summary.lines().next().unwrap_or(""), 300)));
            }
            s.push('\n');
        }
        Ok(s)
    }
}
