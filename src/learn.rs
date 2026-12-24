//! How well each role does, and what the leader makes of it after a mission.
use crate::{config::Access, engine::Engine, harness::clip, model::*};
use anyhow::Result;
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, Serialize)]
pub struct Stats {
    pub tasks: u32,
    pub done: u32,
    /// Accepted without a reviewer asking for changes.
    pub first_pass: u32,
    /// Finished tasks whose work was reviewed.
    pub judged: u32,
    pub rounds: u32,
    pub failed_runs: u32,
    pub runs: u32,
    pub tokens: u64,
    pub seconds: i64,
}

impl Stats {
    pub fn line(&self) -> String {
        let mut s = format!("{} of {} tasks done", self.done, self.tasks);
        if let Some(share) = (self.first_pass * 100).checked_div(self.judged) {
            s.push_str(&format!(", {share}% accepted at first"));
        }
        s
    }
}

impl Engine {
    pub fn role_stats(&self) -> Result<BTreeMap<String, Stats>> {
        let mut out: BTreeMap<String, Stats> = BTreeMap::new();
        for t in self.db.list::<Task>("", "")?.iter().filter(|t| t.started.is_some()) {
            let s = out.entry(t.role.clone()).or_default();
            s.tasks += 1;
            if t.status == TaskStatus::Done {
                s.done += 1;
                if t.access == Access::Write {
                    s.judged += 1;
                    s.rounds += t.lessons.len() as u32;
                    s.first_pass += t.lessons.is_empty() as u32;
                }
            }
        }
        for r in self.db.list::<Run>("", "")? {
            let s = out.entry(r.role.clone()).or_default();
            s.runs += 1;
            s.failed_runs += (r.status == RunStatus::Failed) as u32;
            s.tokens += r.usage.input_tokens + r.usage.output_tokens;
            s.seconds += r.ended.map_or(0, |e| e.duration_since(r.started).as_secs());
        }
        Ok(out)
    }

    /// Ask the leader to improve the roles of a mission that did not go smoothly. Smooth ones cost nothing.
    pub fn look_back(&self, m: &Mission) -> Result<()> {
        if !self.cfg.learn_roles {
            return Ok(());
        }
        let tasks = self.db.list::<Task>(&m.project, &m.id)?;
        let runs = self.db.list::<Run>(&m.project, &m.id)?;
        let mut s = String::new();
        for t in tasks.iter().filter(|t| t.role != crate::mission::KEEPER) {
            let failed = runs.iter().filter(|r| r.task == t.id && r.status == RunStatus::Failed).count();
            if t.lessons.is_empty() && failed == 0 {
                continue;
            }
            s.push_str(&format!("- `{}` by role `{}`: {} rounds of changes, {failed} failed runs.\n", t.key, t.role, t.lessons.len()));
            for f in &t.lessons {
                s.push_str(&format!("  > {}\n", clip(f, 1200).replace('\n', "\n  > ")));
            }
        }
        if s.is_empty() {
            return Ok(());
        }
        self.tell_leader(
            &m.project,
            "",
            format!(
                "The mission \"{}\" is over. Look back at it once, for the sake of the next one. What went wrong on the way:\n{s}\n\
                 Is there something here that a role should always do or avoid, in any project? If so, read that role with get_role and save an improved version with create_role: \
                 change little, keep it general, and say why. If a needed tool or guide was missing, use search_store with propose_install, or create_skill. \
                 If this was bad luck or about this project only, change nothing. Then end your turn with NOOP.",
                m.title
            ),
        )
    }
}
