//! Which model works on what, and how hard it thinks: what the user or the leader chose for the task, else what
//! the role says, else the user's list for work of this difficulty.
use crate::{
    config::Protocol,
    engine::Engine,
    model::*,
    models::{Choice, Level, Offer, Pick},
    roles::Role,
    setup,
};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

/// How hard to think, in a word of the user's language.
pub fn effort_title(effort: &str) -> String {
    match effort {
        "none" => tr!("no thinking").into(),
        "minimal" => tr!("minimal").into(),
        "low" => tr!("low").into(),
        "medium" => tr!("medium").into(),
        "high" => tr!("high").into(),
        "xhigh" => tr!("very high").into(),
        "max" => tr!("highest").into(),
        "ultra" => tr!("ultra").into(),
        other => other.into(),
    }
}

/// A choice in one line of English, for agents: "opus = Opus 5.6, effort high".
fn told(st: &HarnessState, model: &str, effort: &str, ultracode: bool) -> String {
    let title = st.title(model);
    let mut s = match model {
        "" => "the CLI's usual model".to_string(),
        m if title.is_empty() || title == m => format!("`{m}`"),
        m => format!("`{m}` ({title})"),
    };
    if !effort.is_empty() {
        s.push_str(&format!(", effort {effort}"));
    }
    s + if ultracode { ", ultracode" } else { "" }
}

impl Engine {
    pub fn cli(&self, name: &str) -> HarnessState {
        let st = self.db.find::<HarnessState>(name).ok().flatten();
        st.unwrap_or_else(|| HarnessState { name: name.into(), ..Default::default() })
    }

    /// The user's list for a CLI, or the one that suggests itself.
    pub fn picks(&self, st: &HarnessState) -> Vec<Pick> {
        let Some(cfg) = self.cfg.harness.get(&st.name) else { return vec![] };
        st.picks(&cfg.picks, &cfg.model)
    }

    pub fn fill_picks(&self, st: &mut HarnessState) {
        st.picks = st.rows(&self.picks(st));
        st.own_picks = self.cfg.harness.get(&st.name).is_some_and(|c| !c.picks.is_empty());
    }

    /// After anything that the list depends on has changed.
    pub fn renew_picks(&self, name: &str) -> Result<()> {
        let Some(had) = self.db.find::<HarnessState>(name)? else { return Ok(()) };
        let mut new = had.clone();
        self.fill_picks(&mut new);
        if (&new.picks, new.own_picks) != (&had.picks, had.own_picks) {
            self.db.update::<HarnessState>(name, |h| (h.picks, h.own_picks) = (new.picks, new.own_picks))?;
        }
        Ok(())
    }

    pub fn level(&self, t: &Task, role: &Role) -> Level {
        t.difficulty.or(role.difficulty).unwrap_or_default()
    }

    /// Whether the part of the quota that is only about this model is used up.
    pub fn spent(&self, st: &HarnessState, model: &str) -> Option<QuotaWindow> {
        let over = |w: &&QuotaWindow| w.used_percent >= self.cfg.quota_reserve_percent as f64 && w.resets.is_none_or(|r| r > now());
        let purse = st.purse(model);
        let empty =
            st.empty.iter().filter(|e| if model.is_empty() { e.usual } else { e.purse == purse }).find(|e| e.until.is_some_and(|u| u > now()));
        let empty = empty.map(|e| QuotaWindow { name: e.purse.clone(), used_percent: 100.0, resets: e.until });
        empty.or_else(|| st.windows.iter().filter(|w| w.counts_for(model)).find(over).cloned())
    }

    pub fn role_choice(&self, role: &Role, harness: &str, level: Level) -> Choice {
        let st = self.cli(harness);
        let effort = role.efforts.get(harness).unwrap_or(&role.effort);
        let mut missing = String::new();
        if let Some(m) = role.models.get(harness).filter(|m| !m.is_empty()) {
            match st.settle(m, effort, false) {
                Some(c) => return c,
                None => missing = m.clone(),
            }
        }
        let mut c = st.by_level(&self.picks(&st), level, &|m| self.spent(&st, m).is_some());
        if !effort.is_empty() {
            c = with_effort(&st, c, effort);
        }
        if !missing.is_empty() {
            c.missing = missing;
        }
        c
    }

    pub fn task_choice(&self, t: &Task, role: &Role, harness: &str) -> Choice {
        let st = self.cli(harness);
        // What was chosen for one CLI says nothing about another; there the difficulty decides again.
        let here = t.cli.is_empty() || t.cli == harness;
        let mut missing = String::new();
        if here && !t.model.is_empty() && (!t.cli.is_empty() || st.offer(&st.apart(&t.model, "").0).is_some()) {
            match st.settle(&t.model, &t.effort, t.ultracode) {
                Some(c) => return c,
                None => missing = t.model.clone(),
            }
        }
        let mut c = self.role_choice(role, harness, self.level(t, role));
        if here && !t.effort.is_empty() {
            c = with_effort(&st, c, &t.effort);
        }
        if here && t.ultracode {
            c.ultracode = harness == "claude" && st.offer(&c.model).is_none_or(Offer::may_swarm);
        }
        if !missing.is_empty() {
            c.missing = missing;
        }
        c
    }

    /// Say it when somebody works with another model or thinks less than was wanted: always in the record of the
    /// run, and once in the conversation.
    pub fn tell_choice(&self, run: &Run, c: &Choice) -> Result<()> {
        let st = self.cli(&run.harness);
        let (who, model) = (setup::title(&run.harness), st.title(&c.model));
        let model = if model.is_empty() { tr!("the usual model").to_string() } else { model };
        let mut news = vec![];
        if !c.missing.is_empty() {
            let text =
                tr!("{0} does not offer {1} any more, so {2} works in its place. Your settings stay as they are.", who, st.title(&c.missing), model);
            news.push((c.missing.clone(), text));
        }
        if !c.wanted.is_empty() {
            let text = match c.effort.as_str() {
                "" => tr!("{0} cannot be told how hard to think, so the level \"{1}\" has no effect.", model, effort_title(&c.wanted)),
                e => tr!("{0} does not have the thinking level \"{1}\", so it works with \"{2}\".", model, effort_title(&c.wanted), effort_title(e)),
            };
            news.push((format!("{} {}", c.model, c.wanted), text));
        }
        for (what, text) in news {
            self.db.log(&run.id, "notice", &text, Value::Null)?;
            if !st.told.contains(&what) {
                self.db.update::<HarnessState>(&run.harness, |h| h.told.push(what))?;
                self.say(&run.chat, &run.mission, "system", "notice", &text, Value::Null)?;
            }
        }
        Ok(())
    }

    /// Who will work on each task as things stand, for the user to see before and after they agree.
    pub fn who(&self, m: &Mission, tasks: &[Task]) -> BTreeMap<String, Value> {
        let mut out: BTreeMap<String, Value> = BTreeMap::new();
        let states: Vec<HarnessState> = self.cfg.harness.keys().map(|n| self.cli(n)).collect();
        let mut cli_of: HashMap<&str, String> = HashMap::new();
        for t in tasks {
            let Ok(role) = self.roles.get(&t.role) else { continue };
            let able = |n: &str| {
                let (Some(cfg), Some(st)) = (self.cfg.harness.get(n), states.iter().find(|s| s.name == n)) else { return false };
                cfg.enabled && st.installed && cfg.max_access >= t.access.min(self.possible(role.access)) && (!cfg.on_request || t.cli == n)
            };
            let free = |n: &str| {
                let st = states.iter().find(|s| s.name == n);
                st.is_some_and(|st| st.until.is_none_or(|u| u <= now()) && self.spent(st, &self.task_choice(t, &role, n).model).is_none())
            };
            let named = Some(t.cli.as_str()).filter(|c| !c.is_empty());
            let order =
                named.into_iter().chain(role.harnesses.iter().map(String::as_str)).chain(self.cfg.leader_harnesses.iter().map(String::as_str));
            let order: Vec<&str> = order.chain(self.cfg.harness.keys().map(String::as_str)).filter(|n| able(n)).collect();
            // A reviewer from another vendor, as `tick_mission` has it.
            let theirs: Vec<&String> = t.depends_on.iter().filter(|_| t.gate && t.cli.is_empty()).filter_map(|k| cli_of.get(k.as_str())).collect();
            let fit: Vec<&str> = order.iter().copied().filter(|n| free(n)).collect();
            let cli = fit.iter().find(|n| !theirs.iter().any(|a| a == *n)).or(fit.first()).or(order.first()).copied().unwrap_or("");
            cli_of.insert(&t.key, cli.to_string());
            let c = self.task_choice(t, &role, cli);
            let st = states.iter().find(|s| s.name == cli).cloned().unwrap_or_default();
            out.insert(
                t.id.clone(),
                json!({
                    "cli":cli,"model":c.model,"title":st.title(&c.model),"effort":c.effort,"ultracode":c.ultracode,
                    "difficulty":self.level(t, &role),"missing":st.title(&c.missing),"wanted":c.wanted,
                    "levels":st.levels_of(&c.model),"mission":m.id,
                }),
            );
        }
        out
    }

    /// The lines of a CLI's list, for the leader.
    pub fn picks_for_leader(&self, st: &HarnessState) -> String {
        let one = |p: &Pick| {
            let (m, e) = st.apart(&p.model, &p.effort);
            format!("{}: {}", p.level.key(), told(st, &m, &e, p.ultracode))
        };
        self.picks(st).iter().map(one).collect::<Vec<_>>().join("; ")
    }

    /// The leader may name only what is on the user's list.
    pub fn on_the_list(&self, cli: &str, model: &str, effort: &str) -> Result<()> {
        if model.is_empty() && effort.is_empty() {
            return Ok(());
        }
        ensure!(!cli.is_empty(), "name the CLI (`cli`) together with `model` or `effort`, or leave all of them out and let `difficulty` decide");
        let st = self.cli(cli);
        let want = st.apart(model, effort);
        let fits = |p: &Pick| {
            let (m, e) = st.apart(&p.model, &p.effort);
            (model.is_empty() || m == want.0) && (want.1.is_empty() || e == want.1)
        };
        ensure!(
            self.picks(&st).iter().any(fits),
            "{} is not among the choices the user made for {cli}. Choose one of these, or leave `model` and `effort` out and let `difficulty` decide: {}",
            told(&st, &want.0, &want.1, false),
            self.picks_for_leader(&st)
        );
        Ok(())
    }

    /// The user may choose anything the CLI has, and with some CLIs also a name that is not on their list.
    pub fn can_be_chosen(&self, cli: &str, model: &str, effort: &str, ultracode: bool) -> Result<()> {
        ensure!(self.cfg.harness.contains_key(cli), tr!("there is no CLI called {0}", cli));
        ensure!(
            effort.is_empty() || crate::models::EFFORTS.contains(&effort),
            tr!("how hard to think is one of {0}", crate::models::EFFORTS.join(", "))
        );
        let st = self.cli(cli);
        let (m, _) = st.apart(model, effort);
        ensure!(
            m.is_empty() || st.free || !st.listed || st.offer(&m).is_some() || st.once.iter().any(|o| o.id == m),
            tr!("{0} has no model called {1}", setup::title(cli), model)
        );
        ensure!(!m.contains(char::is_whitespace) && !m.starts_with('-') && m.len() <= 120, tr!("\"{0}\" is not the name of a model", model));
        if ultracode {
            ensure!(self.cfg.harness[cli].protocol == Protocol::Claude, tr!("only Claude Code has ultracode"));
            ensure!(st.offer(&m).is_none_or(Offer::may_swarm), tr!("{0} does not have ultracode", st.title(&m)));
        }
        Ok(())
    }

    /// What happens next with a run whose model the maker turned down. True when the same work can go on with another.
    pub fn model_failed(&self, run: &Run, said: &str) -> Result<bool> {
        if !crate::models::is_model_trouble(said) || !self.turned_down(&run.harness, &run.model)? {
            return Ok(false);
        }
        let text = tr!(
            "{0} turned down the model {1}: {2}",
            setup::title(&run.harness),
            self.cli(&run.harness).title(&run.model),
            crate::harness::clip(said, 300)
        );
        self.say(&run.chat, &run.mission, "system", "notice", &text, Value::Null)?;
        Ok(true)
    }
}

fn with_effort(st: &HarnessState, c: Choice, effort: &str) -> Choice {
    match st.settle(&c.model, effort, c.ultracode) {
        Some(n) => Choice { missing: c.missing, ..n },
        None => c,
    }
}
