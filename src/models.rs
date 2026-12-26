//! Which models a CLI has, in which versions and with how much thinking, and which of them the user lets the
//! team use for easy and for hard work. Everything here only decides; asking the CLIs is up to `clis`.
use crate::model::HarnessState;
use anyhow::{Context, Result, bail, ensure};
use regex::Regex;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::{cmp::Reverse, collections::BTreeMap, sync::LazyLock};

/// How hard to think, from the least to the most, by the names all makers share.
pub const EFFORTS: [&str; 8] = ["none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra"];
/// What can be asked of a model that does not tell its levels.
const USUAL: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

fn rank(effort: &str) -> Option<usize> {
    EFFORTS.iter().position(|e| *e == effort)
}

/// How difficult a piece of work is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Easy,
    #[default]
    Normal,
    Hard,
    Hardest,
}

impl Level {
    pub fn parse(s: &str) -> Result<Level> {
        serde_json::from_value(Value::from(s.trim().to_lowercase())).ok().context(tr!("the difficulty is easy, normal, hard or hardest"))
    }
    /// As it is written in settings and commands.
    pub fn key(self) -> &'static str {
        ["easy", "normal", "hard", "hardest"][self as usize]
    }
    pub fn title(self) -> &'static str {
        match self {
            Level::Easy => tr!("Easy"),
            Level::Normal => tr!("Normal"),
            Level::Hard => tr!("Hard"),
            Level::Hardest => tr!("Hardest"),
        }
    }
}

/// One model in one version, as its CLI offers it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Offer {
    /// What the CLI wants to be told.
    pub id: String,
    pub name: String,
    /// The line it belongs to, such as Opus; a model that is the only one of its kind has its own name here.
    pub line: String,
    pub version: String,
    /// This name always means the newest version, which is `version` for now.
    pub latest: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub about: String,
    /// How hard it can be told to think. Empty when it has no such levels, unless `open`.
    pub efforts: Vec<String>,
    /// What it does when nobody says anything; empty when that is not known.
    pub effort: String,
    /// The CLI does not tell the levels, so any of the usual ones may be asked for.
    #[serde(skip_serializing_if = "is_false")]
    pub open: bool,
    /// An earlier version that the maker shows further down.
    #[serde(skip_serializing_if = "is_false")]
    pub old: bool,
    /// The one the maker uses when nobody chooses.
    #[serde(skip_serializing_if = "is_false")]
    pub first: bool,
    /// What it costs where one CLI has models of several kinds: free | plan | paid. Empty when it does not tell.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub pays: String,
}
fn is_false(b: &bool) -> bool {
    !b
}

/// Up to version 1.0.1 only the names were kept.
pub fn offers<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Vec<Offer>, D::Error> {
    let all = Vec::<Value>::deserialize(d)?;
    // Antigravity was kept with a name for every level of a model: gemini-helium-low, gemini-helium-high.
    let levels = |base: &str| {
        let all = all.iter().filter_map(|v| split(v.as_str()?)).filter(|(b, _)| *b == base);
        sorted(all.map(|(_, e)| e.to_string()).collect())
    };
    let mut out: Vec<Offer> = vec![];
    for v in &all {
        let Some(name) = v.as_str() else {
            out.push(serde_json::from_value(v.clone()).map_err(serde::de::Error::custom)?);
            continue;
        };
        let several = split(name).map(|(base, _)| (base, levels(base))).filter(|(_, l)| l.len() > 1);
        let (name, efforts) = several.unwrap_or((name, vec![]));
        if !out.iter().any(|o| o.id == name) {
            out.push(Offer { efforts, ..Offer::named(name) });
        }
    }
    Ok(out)
}

/// "GPT-6-Luna" is version 6 of "GPT Luna". Without exactly one number that looks like a version it stays whole.
fn line_and_version(name: &str) -> (String, String) {
    static VERSION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[vV]?(\d{1,3}(?:\.\d{1,3}){0,2})$").unwrap());
    let parts: Vec<&str> = name.split([' ', '-', '_']).filter(|p| !p.is_empty()).collect();
    let at: Vec<usize> = (0..parts.len()).filter(|i| VERSION.is_match(parts[*i])).collect();
    match at.as_slice() {
        [i] if parts.len() > 1 => {
            let rest: Vec<&str> = parts.iter().enumerate().filter(|(n, _)| n != i).map(|(_, p)| *p).collect();
            (rest.join(" "), VERSION.captures(parts[*i]).unwrap()[1].into())
        }
        _ => (name.into(), String::new()),
    }
}

/// "claude-opus-5-6" is version 5.6 of Opus.
fn claude_name(id: &str) -> Option<(String, String)> {
    static NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^claude-([a-z]+)-(\d{1,2})(?:-(\d{1,2}))?(?:-\d{8})?(?:\[1m\])?$").unwrap());
    let c = NAME.captures(id)?;
    let line = c[1][..1].to_uppercase() + &c[1][1..];
    Some((line, format!("{}{}", &c[2], c.get(3).map(|m| format!(".{}", m.as_str())).unwrap_or_default())))
}

/// The number in a version, for comparing.
fn number(version: &str) -> Vec<u32> {
    version.split('.').filter_map(|p| p.parse().ok()).collect()
}

/// In order, without what is no level, such as OpenCode's "default".
fn sorted(mut efforts: Vec<String>) -> Vec<String> {
    efforts.retain(|e| rank(e).is_some());
    efforts.sort_by_key(|e| rank(e));
    efforts.dedup();
    efforts
}

fn list(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect()
}

impl Offer {
    /// All that a name alone tells.
    pub fn named(id: &str) -> Offer {
        let short = id.rsplit('/').next().unwrap_or(id);
        let (line, version) = claude_name(id).unwrap_or_else(|| line_and_version(short));
        let latest = matches!(id, "opus" | "sonnet" | "haiku" | "fable");
        let line = if latest { id[..1].to_uppercase() + &id[1..] } else { line };
        Offer { id: id.into(), name: if latest { line.clone() } else { short.into() }, line, version, latest, open: true, ..Default::default() }
    }

    fn titled(id: &str, name: &str) -> Offer {
        let (line, version) = line_and_version(name);
        Offer { id: id.into(), name: name.into(), line, version, ..Default::default() }
    }

    /// As people know it: "Opus 5.6".
    pub fn title(&self) -> String {
        if self.version.is_empty() || self.name.contains(&self.version) { self.name.clone() } else { format!("{} {}", self.line, self.version) }
    }

    /// The level closest to the one asked for that this model has: the next lower one, or its lowest.
    pub fn fit(&self, effort: &str) -> String {
        if effort.is_empty() || self.open || self.efforts.iter().any(|e| e == effort) {
            return effort.into();
        }
        closest(&self.efforts, effort)
    }

    /// Whether Claude Code can let it plan work for many helpers of its own.
    pub fn may_swarm(&self) -> bool {
        self.open || self.efforts.iter().any(|e| e == "xhigh")
    }
}

/// The highest of these levels that is not above the one asked for, else the lowest of them.
pub fn closest(offered: &[String], effort: &str) -> String {
    let want = rank(effort).unwrap_or(EFFORTS.len());
    let all = sorted(offered.to_vec());
    all.iter().rfind(|e| rank(e).is_some_and(|r| r <= want)).or(all.first()).cloned().unwrap_or_default()
}

// ---- what each CLI answers ----------------------------------------------

/// Claude Code's answer to `initialize`, and by model the level it takes when nobody says anything.
pub fn of_claude(models: &Value, usual: &BTreeMap<String, String>) -> Vec<Offer> {
    let mut out: Vec<Offer> = vec![];
    for m in models.as_array().into_iter().flatten() {
        let (Some(id), real) = (m["value"].as_str(), m["resolvedModel"].as_str().unwrap_or("")) else { continue };
        // "default" is what no choice at all means.
        if id == "default" {
            continue;
        }
        let Some((line, version)) = claude_name(if real.is_empty() { id } else { real }) else {
            out.push(Offer { open: true, ..Offer::titled(id, m["displayName"].as_str().unwrap_or(id)) });
            continue;
        };
        let o = Offer {
            id: id.into(),
            name: format!("{line} {version}"),
            line,
            version,
            latest: !real.is_empty() && real != id,
            about: m["description"].as_str().unwrap_or("").into(),
            efforts: sorted(list(&m["supportedEffortLevels"])),
            effort: usual.get(id).cloned().unwrap_or_default(),
            old: m["overflow"] == true,
            ..Default::default()
        };
        // The newest version is listed only by the name that moves on; people may want to stay with it.
        let fixed = (o.latest && !real.contains('[')).then(|| Offer { id: real.into(), latest: false, ..o.clone() });
        out.extend([Some(o), fixed].into_iter().flatten());
    }
    once_each(out)
}

/// Codex's answer to `model/list`.
pub fn of_codex(data: &Value) -> Vec<Offer> {
    let one = |m: &Value| {
        let id = m["model"].as_str().or(m["id"].as_str())?;
        let efforts = m["supportedReasoningEfforts"].as_array();
        Some(Offer {
            about: m["description"].as_str().unwrap_or("").into(),
            efforts: sorted(efforts.into_iter().flatten().filter_map(|e| e["reasoningEffort"].as_str()).map(String::from).collect()),
            effort: m["defaultReasoningEffort"].as_str().unwrap_or("").into(),
            open: efforts.is_none(),
            first: m["isDefault"] == true,
            ..Offer::titled(id, m["displayName"].as_str().unwrap_or(id))
        })
    };
    once_each(data.as_array().into_iter().flatten().filter(|m| m["hidden"] != true).filter_map(one).collect())
}

/// What `opencode models --verbose` prints: a name, and below it what is known about it. Without the option only names.
pub fn of_opencode(text: &str) -> Vec<Offer> {
    let mut out = vec![];
    let mut rest = text;
    while let Some((line, after)) = rest.split_once('\n').or((!rest.is_empty()).then_some((rest, ""))) {
        rest = after;
        let id = line.trim();
        if !id.contains('/') || id.contains(char::is_whitespace) || id.contains('"') || out.len() >= 300 {
            continue;
        }
        let mut told = Value::Null;
        if rest.trim_start().starts_with('{') {
            let mut s = serde_json::Deserializer::from_str(rest).into_iter::<Value>();
            if let Some(Ok(v)) = s.next() {
                told = v;
                rest = &rest[s.byte_offset()..];
            }
        }
        if told.is_null() {
            out.push(Offer::named(id));
            continue;
        }
        let efforts = told["variants"].as_object().map(|o| o.keys().cloned().collect()).unwrap_or_default();
        let price = ["input", "output"].iter().filter_map(|k| told["cost"][k].as_f64()).reduce(f64::max);
        let pays = match (id.split('/').next().unwrap_or(""), price) {
            ("opencode-go", _) => "plan",
            ("opencode", Some(0.0)) => "free",
            (_, Some(p)) if p > 0.0 => "paid",
            _ => "",
        };
        out.push(Offer {
            efforts: sorted(efforts),
            pays: pays.into(),
            old: told["status"] == "deprecated",
            ..Offer::titled(id, told["name"].as_str().unwrap_or_else(|| id.rsplit('/').next().unwrap_or(id)))
        });
    }
    once_each(out)
}

/// What `agy models` prints: each model once for every level, as `name-level<tab>Name (Level)`. The first is what it uses by itself.
pub fn of_agy(text: &str) -> Vec<Offer> {
    let mut out: Vec<Offer> = vec![];
    for (id, name) in text.lines().filter_map(|l| l.split_once('\t')) {
        let (id, name) = (id.trim(), name.trim());
        if id.is_empty() {
            continue;
        }
        let Some((base, effort)) = split(id) else {
            out.push(Offer::titled(id, name));
            continue;
        };
        if let Some(o) = out.iter_mut().find(|o| o.id == base) {
            o.efforts = sorted([std::mem::take(&mut o.efforts), vec![effort.into()]].concat());
            continue;
        }
        let name = name.split(" (").next().unwrap_or(name);
        // The number is only in the name for the CLI: gemini-4-hydrogen.
        let version = Some(line_and_version(name).1).filter(|v| !v.is_empty()).unwrap_or_else(|| line_and_version(base).1);
        out.push(Offer { version, efforts: vec![effort.into()], effort: effort.into(), first: out.is_empty(), ..Offer::titled(base, name) });
    }
    once_each(out)
}

/// The answer of Copilot to `models.list`. Which levels a model has it may leave to the session.
pub fn of_copilot(models: &Value) -> Vec<Offer> {
    let one = |m: &Value| {
        let id = m["id"].as_str()?;
        let told = [&m["supportedReasoningEfforts"], &m["capabilities"]["supports"]["reasoning_effort"]].into_iter().find(|e| e.is_array());
        Some(Offer {
            efforts: sorted(told.map(list).unwrap_or_default()),
            effort: m["defaultReasoningEffort"].as_str().unwrap_or("").into(),
            open: told.is_none() && id != "auto",
            first: id == "auto",
            ..Offer::titled(id, m["name"].as_str().unwrap_or(id))
        })
    };
    once_each(models.as_array().into_iter().flatten().filter_map(one).collect())
}

/// The options that a session of the Agent Client Protocol shows: its models, and the levels of the one in use.
pub fn of_session(info: &Value) -> Vec<Offer> {
    let option = |category: &str| info["configOptions"].as_array().into_iter().flatten().find(|o| o["category"] == category || o["id"] == category);
    // Antigravity lists its models twice, and only here apart from their levels.
    let (all, key) = match (option("model"), info["models"]["availableModels"].as_array()) {
        (Some(o), _) => (o["options"].as_array(), "value"),
        (None, l) => (l, "modelId"),
    };
    // Which levels the others have shows only once they are chosen.
    let one = |m: &Value| Some(Offer { open: true, ..Offer::titled(m[key].as_str()?, m["name"].as_str().unwrap_or(m[key].as_str()?)) });
    once_each(all.into_iter().flatten().filter_map(one).collect())
}

fn once_each(all: Vec<Offer>) -> Vec<Offer> {
    let mut out: Vec<Offer> = vec![];
    for o in all {
        if !out.iter().any(|x| x.id == o.id) {
            out.push(o);
        }
    }
    out
}

/// "gemini-helium-high" is the model "gemini-helium" that is told to think hard.
pub fn split(id: &str) -> Option<(&str, &str)> {
    id.rsplit_once('-').filter(|(base, e)| !base.is_empty() && rank(e).is_some())
}

/// Whether a CLI failed because of the model it was told to use, and not for any other reason.
pub fn is_model_trouble(said: &str) -> bool {
    static TROUBLE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)issue with the selected model|\bmodel\b.{0,120}\b(not (found|supported|available)|does not exist|may not exist)|unknown model|invalid model|model_not_found|required for this model").unwrap()
    });
    // This one passes by itself.
    static BUSY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)temporar|overloaded|capacity|try again|high demand").unwrap());
    TROUBLE.is_match(said) && !BUSY.is_match(said)
}

// ---- what the user lets the team use -------------------------------------

/// One line of the user's list for a CLI. In the settings it is written as words, see `parse`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Pick {
    pub level: Level,
    /// Empty leaves it to the maker.
    pub model: String,
    /// Empty leaves it to the maker.
    pub effort: String,
    /// Claude Code plans work for many helpers of its own, which costs a lot.
    pub ultracode: bool,
}
impl TryFrom<String> for Pick {
    type Error = anyhow::Error;
    fn try_from(s: String) -> Result<Pick> {
        Pick::parse(&s)
    }
}
impl From<Pick> for String {
    fn from(p: Pick) -> String {
        p.line()
    }
}

impl Pick {
    pub fn new(level: Level, model: &str, effort: &str) -> Pick {
        Pick { level, model: model.into(), effort: effort.into(), ultracode: false }
    }

    /// "hard opus high", "hardest claude-opus-5-5 max ultracode", "normal -".
    pub fn parse(line: &str) -> Result<Pick> {
        let mut words: Vec<&str> = line.split_whitespace().collect();
        let ultracode = words.last() == Some(&"ultracode");
        if ultracode {
            words.pop();
        }
        let (level, model, effort) = match words.as_slice() {
            [l, m] => (l, m, ""),
            [l, m, e] => (l, m, if *e == "-" { "" } else { *e }),
            _ => bail!(tr!("\"{0}\" is not a choice of a model; write it like: hard opus high", line)),
        };
        ensure!(effort.is_empty() || rank(effort).is_some(), tr!("how hard to think is one of {0}", EFFORTS.join(", ")));
        Ok(Pick {
            level: Level::parse(level)?,
            model: if *model == "-" { String::new() } else { model.to_string() },
            effort: effort.into(),
            ultracode,
        })
    }

    pub fn line(&self) -> String {
        let or = |s: &str| if s.is_empty() { "-".to_string() } else { s.to_string() };
        let mut s = format!("{} {}", self.level.key(), or(&self.model));
        if !self.effort.is_empty() || self.ultracode {
            s.push_str(&format!(" {}", or(&self.effort)));
        }
        s + if self.ultracode { " ultracode" } else { "" }
    }
}

/// A line of the list together with what became of it, for people to read.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub level: Level,
    pub model: String,
    pub effort: String,
    pub ultracode: bool,
    /// "Opus 5.6"; empty for the maker's own choice.
    pub title: String,
    pub standing: Standing,
    /// What works in its place while it is gone.
    pub instead: String,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    #[default]
    Ok,
    /// Typed by the user and not on the list of the CLI; nobody has worked with it yet.
    Unproven,
    /// The maker had it once and does not offer it any more, or turned it down.
    Gone,
}

/// What a run is started with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choice {
    pub model: String,
    pub effort: String,
    pub ultracode: bool,
    /// The model that was wanted and is gone, when this is another one.
    pub missing: String,
    /// The level that was wanted, when this model does not have it.
    pub wanted: String,
}

impl HarnessState {
    pub fn offer(&self, id: &str) -> Option<&Offer> {
        self.models.iter().find(|o| o.id == id)
    }

    /// What a model is paid with, where one CLI has several accounts: the free allowance, or one provider's.
    pub fn purse(&self, id: &str) -> String {
        match id.split_once('/') {
            Some(_) if self.name == "opencode" && self.offer(id).is_some_and(|o| o.pays == "free") => "free".into(),
            Some((provider, _)) if self.name == "opencode" => format!("{provider}/"),
            _ => String::new(),
        }
    }

    /// How people call this model.
    pub fn title(&self, id: &str) -> String {
        match self.offer(id).or_else(|| self.once.iter().find(|o| o.id == id)) {
            Some(o) => o.title(),
            None if id.is_empty() => String::new(),
            None => claude_name(id).map_or_else(|| id.into(), |(line, version)| format!("{line} {version}")),
        }
    }

    pub fn standing(&self, id: &str) -> Standing {
        let has = |l: &[String]| l.iter().any(|m| m == id);
        if id.is_empty() {
            Standing::Ok
        } else if has(&self.bad) || has(&self.refused) {
            Standing::Gone
        } else if !self.listed || self.offer(id).is_some() || has(&self.proven) {
            // Without a list nothing can be said against it.
            Standing::Ok
        } else if self.once.iter().any(|o| o.id == id) || !self.free {
            Standing::Gone
        } else {
            Standing::Unproven
        }
    }

    /// The newest version of the same line that can be used.
    fn stand_in(&self, id: &str) -> Option<&Offer> {
        let lost = self.once.iter().find(|o| o.id == id).cloned().unwrap_or_else(|| Offer::named(id));
        self.models
            .iter()
            .filter(|o| o.id != id && o.line.eq_ignore_ascii_case(&lost.line) && self.standing(&o.id) == Standing::Ok)
            // What was free or in a plan is not replaced by something that costs money.
            .filter(|o| o.pays != "paid" || lost.pays == "paid")
            .max_by_key(|o| (o.latest, number(&o.version)))
    }

    /// Separate a level from the name of a model, where this CLI once wanted them together.
    pub fn apart(&self, model: &str, effort: &str) -> (String, String) {
        match split(model) {
            Some((base, e)) if self.offer(model).is_none() && (self.name == "agy" || self.offer(base).is_some()) => {
                (base.into(), if effort.is_empty() { e.into() } else { effort.into() })
            }
            _ => (model.into(), effort.into()),
        }
    }

    /// Make of a wish what this CLI can do. None when neither the model nor another of its line is there.
    pub fn settle(&self, model: &str, effort: &str, ultracode: bool) -> Option<Choice> {
        let (model, effort) = self.apart(model, effort);
        let mut c = Choice { model: model.clone(), effort: effort.clone(), ultracode, ..Default::default() };
        if self.standing(&model) == Standing::Gone {
            c.model = self.stand_in(&model)?.id.clone();
            c.missing = model;
        }
        if let Some(o) = self.offer(&c.model) {
            c.effort = o.fit(&effort);
            c.ultracode &= o.may_swarm();
            if c.effort != effort {
                c.wanted = effort;
            }
        }
        Some(c)
    }

    /// The line of the list for work this difficult: one made for it, else the closest, in doubt the stronger one.
    /// `spent` tells of models whose own quota is used up. Ultracode is only for work of exactly its difficulty.
    pub fn by_level(&self, picks: &[Pick], level: Level, spent: &dyn Fn(&str) -> bool) -> Choice {
        let mut rows: Vec<&Pick> = picks.iter().collect();
        rows.sort_by_key(|p| ((p.level as i32 - level as i32).abs(), Reverse(p.level)));
        let all: Vec<Choice> = rows.iter().filter_map(|p| self.settle(&p.model, &p.effort, p.ultracode && p.level == level)).collect();
        // Only a model of which nothing is left in any version leads away from what was wanted first.
        let missing = rows.first().filter(|p| self.settle(&p.model, "", false).is_none()).map(|p| self.apart(&p.model, "").0);
        let mut c = all.iter().find(|c| !spent(&c.model)).or(all.first()).cloned().unwrap_or_default();
        if let Some(m) = missing {
            c.missing = m;
        }
        c
    }

    /// The list to go by: the user's, or one that suggests itself. `usual` is the model from the settings.
    pub fn picks(&self, own: &[Pick], usual: &str) -> Vec<Pick> {
        if own.is_empty() { self.suggest(usual) } else { own.to_vec() }
    }

    fn suggest(&self, usual: &str) -> Vec<Pick> {
        let (usual, told) = self.apart(usual, "");
        /// By the names the makers give their models. Fable is left to those who ask for it.
        fn strength(o: &Offer) -> u8 {
            let words = format!("-{}-", o.id.to_lowercase().replace(|c: char| !c.is_ascii_alphanumeric(), "-"));
            let has = |l: &[&str]| l.iter().any(|w| words.contains(&format!("-{w}-")));
            match () {
                _ if has(&["fable"]) => 0,
                _ if has(&["haiku", "luna", "hydrogen", "flash", "nano", "mini", "lite", "small"]) => 1,
                _ if has(&["opus", "sol", "helium", "pro"]) => 3,
                _ => 2,
            }
        }
        // Their makers sort these from quick to thorough. Of others nobody can say which is the better one.
        let ladder = ["claude", "codex", "agy"].contains(&self.name.as_str());
        let fit: Vec<&Offer> = self.models.iter().filter(|o| !o.old && strength(o) > 0 && self.standing(&o.id) == Standing::Ok).collect();
        let newest = |o: &&&Offer| (o.latest, number(&o.version));
        let common = self.offer(&usual).or_else(|| self.models.iter().find(|o| usual.is_empty() && o.first));
        // Where neither names nor versions tell them apart, any choice would be a guess.
        let differ = fit.len() == 1 || fit.iter().any(|o| strength(o) != strength(fit[0]) || !o.version.is_empty());
        if ladder
            && differ
            && let Some(weakest) = fit.iter().map(|o| strength(o)).min()
        {
            let quick = fit.iter().filter(|o| strength(o) == weakest).max_by_key(newest).unwrap();
            let best = fit.iter().map(|o| strength(o)).max().unwrap();
            let strong = fit.iter().filter(|o| strength(o) == best).max_by_key(newest).unwrap();
            // Whoever chose one of the strongest themselves means it for hard work as well.
            let strong = common.filter(|o| [0, best].contains(&strength(o))).unwrap_or(strong);
            let middle = match (told.is_empty(), usual.is_empty()) {
                (false, _) => told,
                (_, true) => common.map(|o| o.fit("medium")).unwrap_or_default(),
                // As it was before there was a list.
                _ => common.map(|o| o.effort.clone()).unwrap_or_default(),
            };
            return vec![
                Pick::new(Level::Easy, &quick.id, &quick.fit("low")),
                Pick::new(Level::Normal, common.map_or(usual.as_str(), |o| &o.id), &middle),
                Pick::new(Level::Hard, &strong.id, &strong.fit("high")),
                Pick::new(Level::Hardest, &strong.id, &strong.fit("max")),
            ];
        }
        let mut out = vec![Pick::new(Level::Normal, &usual, &told)];
        if let Some(o) = common.filter(|o| o.efforts.len() > 1 && !o.open) {
            out.insert(0, Pick::new(Level::Easy, &usual, &o.fit("low")));
            out.push(Pick::new(Level::Hard, &usual, &o.fit("high")));
            out.push(Pick::new(Level::Hardest, &usual, &o.fit("max")));
        }
        out
    }

    /// The list as the user sees it.
    pub fn rows(&self, picks: &[Pick]) -> Vec<Row> {
        let row = |p: &Pick| {
            let (model, effort) = self.apart(&p.model, &p.effort);
            let standing = self.standing(&model);
            let instead = (standing == Standing::Gone).then(|| self.by_level(std::slice::from_ref(p), p.level, &|_| false).model);
            Row {
                title: self.title(&model),
                standing,
                instead: instead.map(|m| self.title(&m)).unwrap_or_default(),
                level: p.level,
                model,
                effort,
                ultracode: p.ultracode,
            }
        };
        picks.iter().map(row).collect()
    }

    /// Levels that make sense to ask of this model.
    pub fn levels_of(&self, model: &str) -> Vec<String> {
        match self.offer(model) {
            Some(o) if !o.open => o.efforts.clone(),
            _ => USUAL.map(String::from).into(),
        }
    }

    /// Take over what the CLI's list says now. An empty list is no news.
    pub fn list(&mut self, models: Vec<Offer>) {
        if models.is_empty() {
            return;
        }
        // What a session said about levels is kept where the list says nothing.
        let models = models.into_iter().map(|m| match self.offer(&m.id).filter(|had| m.open && !had.open) {
            Some(had) => Offer { efforts: had.efforts.clone(), open: false, ..m },
            None => m,
        });
        let models = models.collect();
        self.replace(models);
    }

    /// A session knows best: what the CLI's list has beyond this cannot be used.
    pub fn in_session(&mut self, session: Vec<Offer>) {
        let ids: Vec<&String> = session.iter().map(|o| &o.id).collect();
        self.refused.extend(self.models.iter().map(|o| o.id.clone()));
        self.refused.retain(|m| !ids.contains(&m));
        self.refused.sort();
        self.refused.dedup();
        let models = session.iter().map(|o| self.offer(&o.id).cloned().unwrap_or_else(|| o.clone())).collect();
        self.replace(models);
    }

    fn replace(&mut self, new: Vec<Offer>) {
        let had = std::mem::replace(&mut self.models, new);
        if self.listed {
            self.once.extend(had.into_iter().map(|o| Offer { about: String::new(), ..o }));
        }
        self.listed = true;
        self.once = once_each(std::mem::take(&mut self.once));
        self.once.retain(|o| !self.models.iter().any(|m| m.id == o.id));
        let more = self.once.len().saturating_sub(200);
        self.once.drain(..more);
        // What came back may be told again when it goes another time.
        let told = std::mem::take(&mut self.told);
        self.told = told.into_iter().filter(|t| t.contains(' ') || self.standing(t) == Standing::Gone).collect();
    }

    /// The levels of the model that a session works with.
    pub fn learn_levels(&mut self, model: &str, efforts: Vec<String>) {
        if let Some(o) = self.models.iter_mut().find(|o| o.id == model) {
            (o.efforts, o.open) = (sorted(efforts), false);
        }
    }

    /// Whether the model that worked is the one asked for, however each of them is called.
    pub fn same(&self, asked: &str, used: &str) -> bool {
        let line = |id: &str| self.offer(id).map_or_else(|| Offer::named(id).line, |o| o.line.clone());
        asked == used || self.title(asked) == self.title(used) || (Offer::named(asked).latest && line(asked) == line(used))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ids(o: &[Offer]) -> Vec<&str> {
        o.iter().map(|o| o.id.as_str()).collect()
    }
    fn strings(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }
    const ALL: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

    /// As version 2.1.358 answers, shortened.
    pub fn claude() -> HarnessState {
        let m = |v: &str, real: &str, efforts: &[&str], old: bool| {
            let mut m = json!({"value":v,"resolvedModel":real,"displayName":v,"description":"For work","supportsEffort":true,"supportedEffortLevels":efforts});
            if old {
                m["overflow"] = json!(true);
            }
            m
        };
        let models = json!([
            m("default", "claude-opus-5-6", &ALL, false),
            m("opus", "claude-opus-5-6", &ALL, false),
            m("sonnet", "claude-sonnet-5-6", &ALL, false),
            m("fable", "claude-fable-5-2", &ALL, false),
            m("haiku", "claude-haiku-5-5", &ALL, false),
            m("claude-opus-5-5", "claude-opus-5-5", &ALL, true),
            {"value":"claude-haiku-4-5-20251001","resolvedModel":"claude-haiku-4-5-20251001","displayName":"Haiku 4.5","overflow":true},
            m("claude-opus-4-6", "claude-opus-4-6", &["low", "medium", "high", "max"], true),
        ]);
        let usual = [("opus", "medium"), ("claude-opus-4-6", "high")].map(|(a, b)| (a.into(), b.into())).into();
        let mut h = HarnessState { name: "claude".into(), free: true, ..Default::default() };
        h.list(of_claude(&models, &usual));
        h
    }
    fn codex() -> HarnessState {
        let m = |id: &str, name: &str, first: bool, hidden: bool, more: &[&str]| {
            let e: Vec<Value> = ALL.iter().chain(more).map(|e| json!({"reasoningEffort":e,"description":"x"})).collect();
            json!({"id":id,"model":id,"displayName":name,"description":"d","hidden":hidden,"supportedReasoningEfforts":e,"defaultReasoningEffort":"medium","isDefault":first})
        };
        let mut h = HarnessState { name: "codex".into(), free: true, ..Default::default() };
        h.list(of_codex(&json!([
            m("gpt-6-luna", "GPT-6-Luna", true, false, &[]),
            m("gpt-5.6-luna", "GPT-5.6-Luna", false, false, &[]),
            m("gpt-5.6-terra", "GPT-5.6-Terra", false, true, &["ultra"])
        ])));
        h
    }
    fn agy() -> HarnessState {
        let mut h = HarnessState { name: "agy".into(), ..Default::default() };
        h.list(of_agy(
            "Fetching available models...\ngemini-helium-high\tGemini Helium (High)\ngemini-helium-xhigh\tGemini Helium (XHigh)\ngemini-helium-medium\tGemini Helium (Medium)\ngemini-helium-low\tGemini Helium (Low)\ngemini-4-hydrogen-high\tGemini Hydrogen (High)\ngemini-4-hydrogen-xhigh\tGemini Hydrogen (XHigh)\ngemini-4-hydrogen-medium\tGemini Hydrogen (Medium)\ngemini-4-hydrogen-low\tGemini Hydrogen (Low)\n",
        ));
        h
    }
    const OPENCODE: &str = "opencode/big-pickle\n{\n  \"id\": \"big-pickle\",\n  \"name\": \"Big Pickle\",\n  \"family\": \"big-pickle\",\n  \"status\": \"active\",\n  \"cost\": {\"input\": 0, \"output\": 0},\n  \"variants\": {}\n}\nopencode/deepseek-v4.1-flash-free\n{\n  \"id\": \"deepseek-v4.1-flash-free\",\n  \"name\": \"DeepSeek V4.1 Flash Free\",\n  \"status\": \"active\",\n  \"cost\": {\"input\": 0, \"output\": 0},\n  \"variants\": {\n    \"max\": {},\n    \"low\": {},\n    \"high\": {}\n  }\n}\n";

    #[test]
    fn claude_tells_its_models() {
        let h = claude();
        assert_eq!(
            ids(&h.models),
            [
                "opus",
                "claude-opus-5-6",
                "sonnet",
                "claude-sonnet-5-6",
                "fable",
                "claude-fable-5-2",
                "haiku",
                "claude-haiku-5-5",
                "claude-opus-5-5",
                "claude-haiku-4-5-20251001",
                "claude-opus-4-6"
            ]
        );
        let o = h.offer("opus").unwrap();
        assert_eq!((o.line.as_str(), o.version.as_str(), o.latest, o.effort.as_str(), o.old), ("Opus", "5.6", true, "medium", false));
        assert_eq!(o.efforts, ALL);
        let fixed = h.offer("claude-opus-5-6").unwrap();
        assert!(!fixed.latest && fixed.version == "5.6");
        let old = h.offer("claude-opus-4-6").unwrap();
        assert!(old.old && !old.may_swarm() && old.title() == "Opus 4.6");
        assert_eq!(h.title("claude-haiku-4-5-20251001"), "Haiku 4.5");
        assert!(h.offer("claude-haiku-4-5-20251001").unwrap().efforts.is_empty());
    }

    #[test]
    fn codex_tells_its_models() {
        let h = codex();
        assert_eq!(ids(&h.models), ["gpt-6-luna", "gpt-5.6-luna"]);
        assert!(h.models.iter().all(|o| o.line == "GPT Luna" && o.efforts == ALL && o.effort == "medium"));
        assert_eq!((h.models[0].version.as_str(), h.models[1].version.as_str(), h.models[0].first), ("6", "5.6", true));
    }

    #[test]
    fn opencode_tells_its_models() {
        let m = of_opencode(OPENCODE);
        assert_eq!(ids(&m), ["opencode/big-pickle", "opencode/deepseek-v4.1-flash-free"]);
        assert!(m[0].efforts.is_empty() && !m[0].open && m[0].line == "Big Pickle");
        assert_eq!((m[1].line.as_str(), m[1].version.as_str()), ("DeepSeek Flash Free", "4.1"));
        assert_eq!(m[1].efforts, ["low", "high", "max"]);
        assert!(m.iter().all(|o| o.pays == "free"));
        let one = |id: &str, cost: &str| format!("{id}\n{{\n  \"name\": \"X\",\n  \"cost\": {{\"input\": {cost}, \"output\": {cost}}}\n}}\n");
        let m = of_opencode(
            &[one("opencode/gpt-6-luna", "1.5"), one("opencode-go/kimi-k3", "0.6"), one("ollama/qwen", "0"), one("openai/gpt-6-luna", "2")].concat(),
        );
        assert_eq!(m.iter().map(|o| o.pays.as_str()).collect::<Vec<_>>(), ["paid", "plan", "", "paid"]);
        let h = HarnessState { name: "opencode".into(), models: [m, of_opencode(OPENCODE)].concat(), ..Default::default() };
        let purses: Vec<String> = h.models.iter().map(|o| h.purse(&o.id)).collect();
        assert_eq!(purses, ["opencode/", "opencode-go/", "ollama/", "openai/", "free", "free"]);
        assert_eq!(h.purse(""), "");
        // An older one prints only the names.
        let m = of_opencode("opencode/big-pickle\nopenai/gpt-6-luna\n");
        assert_eq!((ids(&m), m[1].open), (vec!["opencode/big-pickle", "openai/gpt-6-luna"], true));
    }

    #[test]
    fn antigravity_has_two_models_and_not_eight() {
        let h = agy();
        assert_eq!(ids(&h.models), ["gemini-helium", "gemini-4-hydrogen"]);
        assert!(h.models.iter().all(|o| o.efforts == ["low", "medium", "high", "xhigh"] && o.effort == "high"));
        assert_eq!((h.models[0].name.as_str(), h.models[1].version.as_str(), h.models[0].first), ("Gemini Helium", "4", true));
        // The way it was written before.
        assert_eq!(h.apart("gemini-helium-high", ""), ("gemini-helium".into(), "high".into()));
        assert_eq!(h.apart("gemini-helium-high", "low"), ("gemini-helium".into(), "low".into()));
        assert_eq!(HarnessState { name: "agy".into(), ..Default::default() }.apart("gemini-helium-low", "").1, "low");
        assert_eq!(codex().apart("gpt-6-high", ""), ("gpt-6-high".into(), String::new()));
    }

    #[test]
    fn copilot_and_sessions_tell_their_models() {
        let m = of_copilot(
            &json!([{"id":"auto","name":"Auto"},{"id":"gpt-5.6-sol","name":"GPT-5.6 Sol"},{"id":"claude-opus-4.8","name":"Claude Opus 4.8","supportedReasoningEfforts":["high","low"],"defaultReasoningEffort":"high"}]),
        );
        assert!(m[0].first && !m[0].open && m[1].open);
        assert_eq!((m[1].line.as_str(), m[1].version.as_str()), ("GPT Sol", "5.6"));
        assert_eq!((m[2].efforts.clone(), m[2].effort.as_str()), (strings(&["low", "high"]), "high"));
        let s = of_session(
            &json!({"models":{"availableModels":[{"modelId":"gemini-helium-high","name":"x"}]},"configOptions":[{"id":"model","category":"model","options":[{"value":"gemini-helium","name":"Gemini Helium"}]}]}),
        );
        assert_eq!(ids(&s), ["gemini-helium"]);
        assert_eq!(
            ids(&of_session(&json!({"models":{"availableModels":[{"modelId":"auto","name":"Auto"},{"modelId":"auto","name":"Auto"}]}}))),
            ["auto"]
        );
    }

    #[test]
    fn names_are_not_guessed_at() {
        let of = |n: &str| line_and_version(n);
        assert_eq!(of("Hy4 flash Free"), ("Hy4 flash Free".into(), String::new()));
        assert_eq!(of("Flint 40B Free"), ("Flint 40B Free".into(), String::new()));
        assert_eq!(of("Two 2 Numbers 3"), ("Two 2 Numbers 3".into(), String::new()));
        assert_eq!(of("MiMo-V2.6-Flash Free"), ("MiMo Flash Free".into(), "2.6".into()));
        assert_eq!(claude_name("claude-3-5-sonnet-20241022"), None);
    }

    #[test]
    fn a_level_that_a_model_lacks_becomes_the_next_lower_one() {
        let h = claude();
        let s = |m: &str, e: &str| h.settle(m, e, false).map(|c| (c.effort, c.wanted)).unwrap();
        assert_eq!(s("claude-opus-4-6", "xhigh"), ("high".into(), "xhigh".into()));
        assert_eq!(s("claude-opus-4-6", "max"), ("max".into(), String::new()));
        assert_eq!(s("claude-haiku-4-5-20251001", "high"), (String::new(), "high".into()));
        assert_eq!(closest(&strings(&["high", "default", "max"]), "low"), "high");
        assert!(!h.settle("claude-opus-4-6", "", true).unwrap().ultracode && h.settle("opus", "high", true).unwrap().ultracode);
    }

    #[test]
    fn difficulty_becomes_a_model() {
        let h = claude();
        let free = |_: &str| false;
        let of = |p: &[Pick], l| {
            let c = h.by_level(p, l, &free);
            format!("{} {}", c.model, c.effort)
        };
        // Nothing chosen: a list that suggests itself, and the usual model stays the usual one.
        let p = h.picks(&[], "opus");
        assert_eq!(p.iter().map(Pick::line).collect::<Vec<_>>(), ["easy haiku low", "normal opus medium", "hard opus high", "hardest opus max"]);
        assert_eq!(h.picks(&[], "sonnet")[1].line(), "normal sonnet");
        assert_eq!(of(&p, Level::Easy), "haiku low");
        // A gap: the closest line, in doubt the stronger one.
        let own = [Pick::parse("easy haiku low").unwrap(), Pick::parse("hard claude-opus-5-5 max").unwrap()];
        assert_eq!(of(&own, Level::Normal), "claude-opus-5-5 max");
        assert_eq!(of(&own, Level::Hardest), "claude-opus-5-5 max");
        // Two versions of one line next to each other, and the second when the quota of the first is used up.
        let own = [Pick::parse("hard opus high").unwrap(), Pick::parse("hard sonnet max").unwrap()];
        assert_eq!(h.by_level(&own, Level::Hard, &|m| m == "opus").model, "sonnet");
        let lines = |h: &HarnessState, usual: &str| h.picks(&[], usual).iter().map(Pick::line).collect::<Vec<_>>();
        assert_eq!(lines(&codex(), ""), ["easy gpt-6-luna low", "normal gpt-6-luna medium", "hard gpt-6-luna high", "hardest gpt-6-luna max"]);
        assert_eq!(
            lines(&agy(), ""),
            ["easy gemini-4-hydrogen low", "normal gemini-helium medium", "hard gemini-helium high", "hardest gemini-helium xhigh"]
        );
        assert_eq!(lines(&agy(), "gemini-helium-xhigh")[1], "normal gemini-helium xhigh");
        let mut o = HarnessState { name: "opencode".into(), ..Default::default() };
        o.list(of_opencode(OPENCODE));
        assert_eq!(lines(&o, ""), ["normal -"]);
        let d = "opencode/deepseek-v4.1-flash-free";
        assert_eq!(lines(&o, d), [format!("easy {d} low"), format!("normal {d}"), format!("hard {d} high"), format!("hardest {d} max")]);
        // Nothing tells which of these is the better one.
        let alike = HarnessState { name: "claude".into(), models: ["a", "b"].map(Offer::named).into(), listed: true, ..Default::default() };
        assert_eq!(alike.suggest("").iter().map(Pick::line).collect::<Vec<_>>(), ["normal -"]);
    }

    #[test]
    fn a_version_that_is_gone() {
        let mut h = claude();
        let less: Vec<Offer> = h.models.iter().filter(|o| o.id != "claude-opus-5-5").cloned().collect();
        // No list is no news.
        h.list(vec![]);
        assert_eq!(h.standing("claude-opus-5-5"), Standing::Ok);
        h.list(less);
        assert_eq!(h.standing("claude-opus-5-5"), Standing::Gone);
        let c = h.settle("claude-opus-5-5", "high", false).unwrap();
        assert_eq!((c.model.as_str(), c.missing.as_str(), c.effort.as_str()), ("opus", "claude-opus-5-5", "high"));
        // Typed by hand: used, but nobody knows yet. Once the maker turned it down, something else works.
        assert_eq!(h.standing("claude-sonnet-4-6"), Standing::Unproven);
        assert_eq!(h.settle("claude-sonnet-4-6", "high", false).unwrap().model, "claude-sonnet-4-6");
        h.proven.push("claude-sonnet-4-6".into());
        assert_eq!(h.standing("claude-sonnet-4-6"), Standing::Ok);
        h.bad.push("claude-sonnet-4-6".into());
        assert_eq!(h.settle("claude-sonnet-4-6", "", false).unwrap().model, "sonnet");
        // Nothing of its line is left: the closest line of the list.
        h.bad.push("claude-nonsense-9".into());
        let own = [Pick::new(Level::Hard, "claude-nonsense-9", "high"), Pick::new(Level::Easy, "haiku", "low")];
        let c = h.by_level(&own, Level::Hard, &|_| false);
        assert_eq!((c.model.as_str(), c.missing.as_str()), ("haiku", "claude-nonsense-9"));
        // Those that refuse what is not on their list never have an unproven one.
        assert_eq!(agy().standing("gemini-3-flash"), Standing::Gone);
        let r = h.rows(&own);
        assert_eq!((r[0].standing, r[1].title.as_str()), (Standing::Gone, "Haiku 5.5"));
        assert!(h.same("opus", "claude-opus-5-6") && h.same("haiku", "claude-haiku-5-5-20260930") && !h.same("opus", "claude-sonnet-5-6"));
    }

    #[test]
    fn a_session_knows_its_models() {
        let named = |l: &[&str]| l.iter().map(|s| Offer::named(s)).collect::<Vec<_>>();
        let mut h = HarnessState { models: named(&["a", "gone", "b"]), ..Default::default() };
        h.models[0].about = "kept".into();
        h.in_session(named(&["a", "b"]));
        assert_eq!((ids(&h.models), &h.refused, h.models[0].about.as_str()), (vec!["a", "b"], &strings(&["gone"]), "kept"));
        // The maker brought it back, and took away another.
        h.in_session(named(&["a", "gone"]));
        assert_eq!((ids(&h.models), &h.refused), (vec!["a", "gone"], &strings(&["b"])));
        h.learn_levels("a", strings(&["max", "low"]));
        assert_eq!((h.levels_of("a"), h.models[0].open), (strings(&["low", "max"]), false));
        // The list says nothing about levels, which is no reason to forget them.
        h.list(named(&["a"]));
        assert_eq!(h.levels_of("a"), ["low", "max"]);
    }

    #[test]
    fn choices_are_written_as_words() {
        for l in ["hard opus high", "normal -", "hardest claude-opus-5-5 max ultracode", "easy - low", "hard opus - ultracode"] {
            assert_eq!(Pick::parse(l).unwrap().line(), l);
        }
        let h = claude();
        let own = [Pick::parse("easy haiku").unwrap(), Pick::parse("hardest opus max ultracode").unwrap()];
        let on = |l| h.by_level(&own, l, &|_| false).ultracode;
        assert!(on(Level::Hardest) && !on(Level::Hard), "it costs too much to come along unasked");
        for l in ["", "opus", "never opus high", "hard opus loud", "hard opus high low"] {
            assert!(Pick::parse(l).is_err(), "{l}");
        }
    }

    #[test]
    fn what_was_kept_before_can_be_read() {
        let h: HarnessState =
            serde_json::from_value(json!({"name":"claude","installed":true,"status":"ok","models":["opus","claude-opus-4-8"],"refused":["x"]}))
                .unwrap();
        assert_eq!((ids(&h.models), h.models[1].version.as_str(), h.listed), (vec!["opus", "claude-opus-4-8"], "4.8", false));
        let agy = json!({"name":"agy","installed":true,"status":"ok","models":["gemini-helium-high","gemini-helium-low","gemini-4-hydrogen-low","gemini-4-hydrogen-high","gpt-codex-max"]});
        let agy: HarnessState = serde_json::from_value(agy).unwrap();
        assert_eq!(ids(&agy.models), ["gemini-helium", "gemini-4-hydrogen", "gpt-codex-max"]);
        assert_eq!((agy.models[0].efforts.join(" "), agy.models[2].efforts.len()), ("low high".into(), 0));
        let again: HarnessState = serde_json::from_value(serde_json::to_value(claude()).unwrap()).unwrap();
        assert_eq!(again.models, claude().models);
    }

    #[test]
    fn trouble_with_a_model_is_told_from_other_trouble() {
        for s in [
            "There's an issue with the selected model (claude-nonsense-9). It may not exist or you may not have access to it.",
            "The 'gpt-nonsense' model is not supported when using Codex with a ChatGPT account.",
            "API error: 429 Usage credits are required for this model",
        ] {
            assert!(is_model_trouble(s), "{s}");
        }
        for s in [
            "You have hit your usage limit. Try again in 3 hours.",
            "the model declined the request",
            "file not found",
            "The model is not available: it is at capacity, try again later",
        ] {
            assert!(!is_model_trouble(s), "{s}");
        }
    }
}
