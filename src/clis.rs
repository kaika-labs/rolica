//! The CLIs on this machine: are they there, genuine and signed in, what is left of their quota,
//! which models do they offer.
use crate::{
    config::{HarnessConfig, Protocol},
    db::blocking,
    engine::Engine,
    harness::clip,
    logins,
    model::*,
    models::{self, Offer, Standing},
    official, os,
};
use anyhow::{Context, Result, ensure};
use jiff::SignedDuration;
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
    process::Stdio,
    sync::LazyLock,
    time::{Duration, Instant},
};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

/// Tokens that runs of one CLI used lately.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Tokens {
    pub five_hours: u64,
    pub day: u64,
    pub week: u64,
    pub runs: u32,
}

/// What a look at a CLI's account showed.
#[derive(Default)]
struct Measured {
    windows: Vec<QuotaWindow>,
    models: Vec<Offer>,
    /// From CLIs that have no command of their own to tell it.
    signed_in: Option<bool>,
    account: String,
    per_use: bool,
}

/// Agents cannot open the system's password store, so a login kept only there does not count.
const SIGN_IN: &str = tr!(
    "Please sign in. If you already did so in another window, sign in once more here, because the team may not open this computer's password store."
);

impl Engine {
    /// Where programs are looked for. An agent CLI that `setup` installed comes before any other of
    /// its name, because somebody chose it; tools such as Node.js only fill a gap.
    pub fn path(&self) -> String {
        let have = std::env::var("PATH").unwrap_or_default();
        let own = self.paths.home.join(".local/bin");
        let mut ours: Vec<(bool, PathBuf)> = std::fs::read_dir(self.paths.tools())
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|t| {
                Some((!self.cfg.harness.contains_key(t.file_name().to_str()?), std::fs::read_to_string(t.path().join("path")).ok()?.trim().into()))
            })
            .collect();
        ours.sort();
        let (tools, clis): (Vec<_>, Vec<_>) = ours.into_iter().partition(|o| o.0);
        let theirs: Vec<PathBuf> = std::env::split_paths(&have).collect();
        let first = clis.into_iter().map(|o| o.1).chain((!theirs.contains(&own)).then_some(own));
        let mut dirs: Vec<PathBuf> = vec![];
        for d in first.chain(theirs.iter().cloned()).chain(tools.into_iter().map(|o| o.1)) {
            if !dirs.contains(&d) {
                dirs.push(d);
            }
        }
        std::env::join_paths(dirs).map(|p| p.to_string_lossy().into_owned()).unwrap_or(have)
    }

    pub async fn version(&self, cmd: &str) -> Option<String> {
        let mut c = tokio::process::Command::new(os::which(cmd, &self.path())?);
        c.arg("--version").env("PATH", self.path()).stdin(Stdio::null()).kill_on_drop(true);
        os::no_window(&mut c);
        let o = tokio::time::timeout(Duration::from_secs(20), c.output()).await.ok()?.ok()?;
        if !o.status.success() {
            return None;
        }
        static V: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"\d+\.\d+(\.\d+)?[\w.+-]*").unwrap());
        V.find(&String::from_utf8_lossy(&o.stdout)).map(|m| m.as_str().trim_end_matches('.').to_string())
    }

    /// Somebody looks at the models of a CLI, so what its maker offers now is asked for, unless that was just done.
    pub fn look_again(&self, name: &str) -> Option<tokio::task::JoinHandle<()>> {
        let h = self.cfg.harness.get(name).filter(|h| h.enabled).cloned()?;
        let mut looked = self.looked.lock().unwrap();
        if looked.get(name).is_some_and(|t| t.elapsed() < Duration::from_secs(60)) {
            return None;
        }
        looked.insert(name.into(), Instant::now());
        let (me, name) = (self.me(), name.to_string());
        Some(tokio::spawn(async move { me.probe(&name, &h).await }))
    }

    pub async fn probe_all(&self) {
        let all: Vec<(&String, &HarnessConfig)> = self.cfg.harness.iter().collect();
        futures_util::future::join_all(all.into_iter().map(|(name, h)| self.probe(name, h))).await;
        // Those that the settings no longer name.
        for h in self.db.list::<HarnessState>("", "").unwrap_or_default() {
            if !self.cfg.harness.contains_key(&h.name) {
                let _ = self.db.delete::<HarnessState>(&h.name);
            }
        }
    }

    pub async fn probe(&self, name: &str, h: &HarnessConfig) {
        let mut s = HarnessState {
            name: name.into(),
            install: h.install.clone(),
            login: h.login.clone(),
            max_access: h.max_access,
            on_request: h.on_request,
            models: h.models.iter().map(|m| Offer::named(m)).collect(),
            // The others turn down at once what they do not know.
            free: matches!(h.protocol, Protocol::Claude | Protocol::Codex),
            ..Default::default()
        };
        self.looked.lock().unwrap().insert(name.into(), Instant::now());
        let mut signed_in = None;
        let mut seen = None;
        if !h.enabled {
            s.status = "disabled".into();
        } else if let Some(v) = self.version(&h.command).await {
            s.installed = true;
            s.version = v;
            s.status = "ok".into();
            let path = os::which(&h.command, &self.path()).unwrap_or_default();
            s.path = path.to_string_lossy().into_owned();
            (s.origin, s.detail) = self.origin(name, &path, &s.version);
            if self.cfg.official_only && matches!(s.origin.as_str(), "altered" | "unknown" | "checking") {
                // Nothing else of it is started before that is clear.
                s.status = if s.origin == "checking" { "checking" } else { "blocked" }.into();
            } else {
                (signed_in, seen) = tokio::join!(self.signed_in(name), self.measure(name, h));
                signed_in = signed_in.or(seen.as_ref().and_then(|m| m.signed_in));
            }
        } else {
            s.status = "missing".into();
        }
        // Read last, because a run may have reported a limit in the meantime.
        if let Some(p) = self.db.find::<HarnessState>(name).ok().flatten().filter(|p| p.installed && s.installed) {
            (s.windows, s.measured, s.refused, s.told) = (p.windows, p.measured, p.refused, p.told);
            (s.once, s.proven) = (p.once, p.proven);
            (s.account, s.per_use) = (p.account, p.per_use);
            s.empty = p.empty.into_iter().filter(|e| e.until.is_some_and(|u| u > now())).collect();
            // The settings only help out a CLI that does not tell.
            if p.listed || h.models.is_empty() {
                (s.models, s.listed) = (p.models, p.listed);
            }
            s.listed_at = p.listed_at;
            // Another version of the CLI may do what this one could not, and so may the maker another day.
            if p.version == s.version && p.bad_at.is_none_or(|t| now().duration_since(t) < SignedDuration::from_hours(24)) {
                (s.bad, s.bad_at) = (p.bad, p.bad_at);
            }
            if p.version != s.version {
                s.refused.clear();
            }
            if s.status == "ok" && p.until.is_some_and(|u| u > now()) && !(p.status == "login" && signed_in == Some(true)) {
                (s.status, s.detail, s.until) = (p.status, p.detail, p.until);
            }
        }
        if s.installed {
            s.kept = match blocking(|| self.logins.state(name)) {
                Ok(true) => "rolica",
                Ok(false) if logins::plain_file(&self.paths.home, name) => "file",
                Ok(false) => "system",
                Err(e) => {
                    (s.status, s.detail, s.until) = ("login".into(), format!("{e:#}"), Some(now() + SignedDuration::from_mins(2)));
                    "rolica"
                }
            }
            .into();
        }
        if signed_in == Some(false) {
            (s.status, s.detail, s.until) = ("login".into(), SIGN_IN.into(), Some(now() + SignedDuration::from_mins(15)));
        }
        if let Some(m) = seen {
            if !m.windows.is_empty() {
                (s.windows, s.measured) = (m.windows, Some(now()));
            } else if m.per_use {
                s.windows.clear();
            }
            if m.account != s.account {
                // Another account may use other models, and has turns of its own.
                s.refused.clear();
                s.empty.clear();
            }
            if !m.models.is_empty() {
                s.listed_at = Some(now());
            }
            (s.account, s.per_use) = (m.account, m.per_use);
            let refused = std::mem::take(&mut s.refused);
            s.list(m.models.into_iter().filter(|m| !refused.contains(&m.id)).collect());
            s.refused = refused;
        }
        self.fill_picks(&mut s);
        let _ = self.db.put(&s);
    }

    /// Is this the publisher's program? Known answers are kept for as long as the file is the same;
    /// a new one is worked out in the background, because it may need a download.
    fn origin(&self, name: &str, path: &std::path::Path, version: &str) -> (String, String) {
        if !self.cfg.official_only {
            return Default::default();
        }
        let Some(stamp) = stamp(path) else { return Default::default() };
        let file = self.paths.data.join("origins.json");
        let known: Value = std::fs::read(&file).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default();
        if known[name]["stamp"] == stamp.as_str() {
            let text = |k: &str| known[name][k].as_str().unwrap_or("").to_string();
            let fresh = |hours: i64| text("at").parse::<Time>().is_ok_and(|t| now().duration_since(t).as_hours() < hours);
            // What could not be found out is tried again, less and less urgently.
            if text("origin") != "unchecked" || fresh(6) {
                return (text("origin"), text("detail"));
            }
        }
        if self.checking.lock().unwrap().insert(name.into()) {
            let (me, name, path, version) = (self.me(), name.to_string(), path.to_path_buf(), version.to_string());
            tokio::spawn(async move {
                let scratch = me.paths.data.join("check").join(&name);
                let (n, p, v) = (name.clone(), path.clone(), version.clone());
                let r = tokio::task::spawn_blocking(move || official::genuine(&n, &p, &v, &scratch)).await.unwrap_or_else(|e| Err(e.into()));
                let (origin, detail) = match r {
                    Ok(true) => ("official", String::new()),
                    Ok(false) => (
                        "altered",
                        tr!(
                            "The program at {0} differs from version {1} as its publisher released it, so Rolica does not use it. Install it again with `rolica setup install {2}`.",
                            path.display(),
                            version,
                            name
                        ),
                    ),
                    Err(e) => {
                        tracing::warn!("whether {name} is genuine: {e:#}");
                        ("unchecked", tr!("Could not check whether this copy is genuine: {0}", clip(&format!("{e:#}"), 300)))
                    }
                };
                let _ = me.note_origin(&name, &path, origin, &detail);
                me.checking.lock().unwrap().remove(&name);
                if let Some(h) = me.cfg.harness.get(&name) {
                    me.probe(&name, h).await;
                }
                me.poke();
            });
        }
        ("checking".into(), tr!("Checking whether this copy is genuine").into())
    }

    pub fn note_origin(&self, name: &str, path: &std::path::Path, origin: &str, detail: &str) -> Result<()> {
        let _g = self.origins.lock().unwrap();
        let file = self.paths.data.join("origins.json");
        let mut known: Value = std::fs::read(&file).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or(json!({}));
        known[name] = json!({"stamp":stamp(path),"origin":origin,"detail":detail,"at":now()});
        os::write_private(&file, known.to_string().as_bytes())
    }

    /// Ask the CLI itself, from inside the sandbox: a login agents cannot reach is no login.
    async fn signed_in(&self, name: &str) -> Option<bool> {
        let h = self.cfg.harness.get(name)?;
        let args = &h.login_check;
        if args.is_empty() {
            return None;
        }
        let mut c = self.confined(name, args).ok()?;
        c.stdin(Stdio::null()).kill_on_drop(true);
        let o = tokio::time::timeout(Duration::from_secs(30), c.output()).await.ok()?.ok()?;
        Some(o.status.success())
    }

    /// What is left of the quota and which models there are, as far as the CLI tells. Costs no tokens.
    async fn measure(&self, name: &str, h: &HarnessConfig) -> Option<Measured> {
        let ask = async |args: &[&str]| -> Option<String> {
            let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
            let mut c = self.confined(name, &args).ok()?;
            if name == "opencode" {
                let at = self.paths.data.join("login/opencode").join(format!("login-{}", crate::model::new_id("said")));
                let said = crate::launch::whole_answer(&mut c, &at, Duration::from_secs(60)).await;
                return Some(String::from_utf8_lossy(&said.inspect_err(|e| tracing::debug!("{name}: {e:#}")).ok()?).into_owned());
            }
            c.stdin(Stdio::null()).kill_on_drop(true);
            let o = tokio::time::timeout(Duration::from_secs(60), c.output()).await.ok()?.ok()?;
            Some(String::from_utf8_lossy(&o.stdout).into_owned())
        };
        match name {
            "claude" if h.protocol == Protocol::Claude => {
                let (usage, models, who) =
                    tokio::join!(ask(&["-p", "/usage", "--output-format", "json"]), self.ask_claude(), ask(&["auth", "status", "--json"]));
                let (account, per_use) = claude_account(&who.and_then(|w| serde_json::from_str(&w).ok()).unwrap_or_default());
                let v: Value = usage.and_then(|u| serde_json::from_str(&u).ok()).unwrap_or_default();
                let models = models.inspect_err(|e| tracing::debug!("claude: {e:#}")).unwrap_or_default();
                Some(Measured { windows: claude_usage(v["result"].as_str().unwrap_or(""), now()), models, account, per_use, ..Default::default() })
            }
            "agy" => {
                let (usage, models) = tokio::join!(ask(&["usage"]), ask(&["models"]));
                Some(Measured {
                    windows: agy_usage(&usage.unwrap_or_default()),
                    models: models::of_agy(&models.unwrap_or_default()),
                    ..Default::default()
                })
            }
            "opencode" => {
                // Fresh, because the list it brings along when it is new still has models that are gone.
                let mut models = models::of_opencode(&ask(&["models", "--verbose", "--refresh"]).await?);
                if models.is_empty() {
                    models = models::of_opencode(&ask(&["models"]).await?);
                }
                let dir = match blocking(|| self.logins.enter(name, false)).ok()? {
                    Some(seat) => seat.dir.join("share/opencode"),
                    None => self.paths.home.join(".local/share/opencode"),
                };
                let has = opencode_logins(&dir);
                let key = has.iter().find(|(p, _)| p == "opencode-go").and_then(|(_, k)| k.clone());
                let url = h.env.get("OPENCODE_GO_USAGE_URL").cloned().unwrap_or_else(|| OPENCODE_GO.into());
                let windows = match key {
                    Some(k) => tokio::task::spawn_blocking(move || crate::fetch::json_as(&url, &k)).await.ok()?,
                    None => Ok(Value::Null),
                };
                let windows = go_usage(&windows.inspect_err(|e| tracing::debug!("OpenCode Go: {e:#}")).unwrap_or_default());
                let (account, per_use) = opencode_account(&has);
                Some(Measured { windows, models, account, per_use, ..Default::default() })
            }
            // With a model of the user's own there is no account to ask about.
            "copilot" if h.protocol == Protocol::Acp && !h.env.contains_key("COPILOT_PROVIDER_BASE_URL") => {
                self.ask_copilot().await.inspect_err(|e| tracing::debug!("copilot: {e:#}")).ok()
            }
            "codex" if h.protocol == Protocol::Codex => self.ask_codex(h).await.inspect_err(|e| tracing::debug!("codex: {e:#}")).ok(),
            _ => None,
        }
    }

    /// What Claude Code tells the programs that it works for. No model is asked.
    async fn ask_claude(&self) -> Result<Vec<Offer>> {
        let ask = |id: usize, what: Value| json!({"type":"control_request","request_id":id.to_string(),"request":what});
        let hello = || ask(0, json!({"subtype":"initialize"}));
        let args = ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--strict-mcp-config"];
        let args: Vec<String> = args.into_iter().chain(["--setting-sources", "project", "--tools", ""]).map(String::from).collect();
        let models = self.converse("claude", &args, false, &[hello()]).await?[&0]["response"]["response"]["models"].clone();
        let ids: Vec<&str> = models.as_array().into_iter().flatten().filter_map(|m| m["value"].as_str()).collect();
        // How hard each thinks when nobody says anything shows only once it is chosen, for this one conversation.
        let mut say = vec![hello()];
        for (i, m) in ids.iter().enumerate() {
            say.push(ask(2 * i + 1, json!({"subtype":"apply_flag_settings","settings":{"model":m}})));
            say.push(ask(2 * i + 2, json!({"subtype":"get_settings"})));
        }
        let usual = match self.converse("claude", &args, false, &say).await {
            Ok(said) => ids
                .iter()
                .enumerate()
                .filter_map(|(i, m)| Some((m.to_string(), said[&(2 * i as i64 + 2)]["response"]["response"]["applied"]["effort"].as_str()?.into())))
                .collect(),
            Err(e) => {
                tracing::debug!("claude: {e:#}");
                BTreeMap::new()
            }
        };
        Ok(models::of_claude(&models, &usual))
    }

    async fn ask_codex(&self, h: &HarnessConfig) -> Result<Measured> {
        let said = self
            .converse(
                "codex",
                &h.args,
                false,
                &[
                    json!({"id":0,"method":"initialize","params":{"clientInfo":{"name":"rolica","title":"Rolica","version":env!("CARGO_PKG_VERSION")}}}),
                    json!({"method":"initialized","params":{}}),
                    json!({"id":1,"method":"account/rateLimits/read"}),
                    json!({"id":2,"method":"model/list","params":{}}),
                    json!({"id":3,"method":"account/read","params":{"refreshToken":false}}),
                ],
            )
            .await?;
        let (account, per_use) = codex_account(&said[&3]["result"]["account"]);
        Ok(Measured {
            windows: crate::harness::codex::windows(&said[&1]["result"]["rateLimits"]),
            models: models::of_codex(&said[&2]["result"]["data"]),
            account,
            per_use,
            ..Default::default()
        })
    }

    /// The protocol that Copilot's own SDK speaks tells all of it, and asks no model.
    async fn ask_copilot(&self) -> Result<Measured> {
        let ask = |id: i64, method: &str| json!({"jsonrpc":"2.0","id":id,"method":method,"params":{}});
        let args = ["--headless", "--no-auto-update", "--stdio"].map(String::from);
        let said = self.converse("copilot", &args, true, &[ask(0, "auth.getStatus"), ask(1, "account.getQuota"), ask(2, "models.list")]).await?;
        Ok(Measured {
            windows: copilot_quota(&said[&1]["result"]["quotaSnapshots"]),
            models: models::of_copilot(&said[&2]["result"]["models"]),
            signed_in: said[&0]["result"]["isAuthenticated"].as_bool(),
            account: copilot_account(&said[&1]["result"]["quotaSnapshots"]),
            per_use: false,
        })
    }

    /// Send a CLI some messages and collect its answers to those that carry an id. Each is a line,
    /// or `framed` by its length.
    async fn converse(&self, name: &str, args: &[String], framed: bool, say: &[Value]) -> Result<HashMap<i64, Value>> {
        // Claude Code writes them as text, and in another place.
        let id = |m: &Value| m["id"].as_i64().or_else(|| m["request_id"].as_str().or(m["response"]["request_id"].as_str())?.parse().ok());
        let mut c = self.confined(name, args)?;
        c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
        os::own_group(&mut c);
        let mut child = c.spawn()?;
        let pid = child.id().unwrap_or(0);
        let (mut to, from) = (child.stdin.take().context("stdin")?, child.stdout.take().context("stdout")?);
        let talk = async {
            for m in say {
                let m = m.to_string();
                to.write_all(if framed { format!("Content-Length: {}\r\n\r\n{m}", m.len()) } else { m + "\n" }.as_bytes()).await?;
            }
            to.flush().await?;
            let mut out: HashMap<i64, Value> = say.iter().filter_map(|m| Some((id(m)?, Value::Null))).collect();
            let mut from = BufReader::new(from);
            while out.values().any(Value::is_null) {
                let mut l = String::new();
                ensure!(from.read_line(&mut l).await? > 0, "{name} ended");
                if let Some(n) = l.to_lowercase().strip_prefix("content-length:").filter(|_| framed) {
                    let n: usize = n.trim().parse()?;
                    ensure!(n < 16 << 20, "{name} sent too much");
                    while !l.trim().is_empty() {
                        l.clear();
                        ensure!(from.read_line(&mut l).await? > 0, "{name} ended");
                    }
                    let mut body = vec![0; n];
                    from.read_exact(&mut body).await?;
                    l = String::from_utf8_lossy(&body).into_owned();
                }
                let Ok(v) = serde_json::from_str::<Value>(&l) else { continue };
                if let Some(o) = id(&v).filter(|_| v["method"].is_null()).and_then(|id| out.get_mut(&id)) {
                    *o = v;
                }
            }
            Ok(out)
        };
        let r = tokio::time::timeout(Duration::from_secs(40), talk).await;
        os::end_group(pid, true);
        r?
    }

    /// Clear a limit or login problem so the CLI is tried again.
    pub fn retry_harness(&self, name: &str) -> Result<()> {
        self.db.update::<HarnessState>(name, |h| {
            if h.installed && matches!(h.status.as_str(), "limited" | "login") && h.detail != SIGN_IN {
                h.status = "ok".into();
                h.detail.clear();
                h.until = None;
            }
            h.bad.clear();
            h.bad_at = None;
            h.empty.clear();
        })?;
        self.renew_picks(name)?;
        self.poke();
        Ok(())
    }

    pub fn mark_harness(&self, name: &str, status: &str, detail: &str, until: Option<Time>) -> Result<()> {
        let until = until.unwrap_or_else(|| now() + SignedDuration::from_mins(if status == "login" { 10 } else { 30 }));
        self.db.update::<HarnessState>(name, |h| {
            h.status = status.into();
            h.detail = clip(detail, 400);
            h.until = Some(until);
        })?;
        Ok(())
    }

    /// A quota ran out. Where a CLI works with several accounts, only the one that paid for this model rests.
    pub fn no_turns_left(&self, name: &str, model: &str, used: &str, detail: &str, until: Option<Time>) -> Result<()> {
        let st = self.cli(name);
        let purse = st.purse(if used.is_empty() { model } else { used });
        if purse.is_empty() || st.models.iter().all(|o| st.purse(&o.id) == purse) {
            return self.mark_harness(name, "limited", detail, until);
        }
        let until = until.unwrap_or_else(|| now() + SignedDuration::from_mins(30));
        self.db.update::<HarnessState>(name, |h| {
            h.empty.retain(|e| e.purse != purse && e.until.is_some_and(|u| u > now()));
            h.empty.push(Empty { purse, until: Some(until), detail: clip(detail, 400), usual: model.is_empty() });
        })?;
        // The maker may tell when it is full again.
        if let Some(h) = self.cfg.harness.get(name).cloned() {
            let (me, name) = (self.me(), name.to_string());
            tokio::spawn(async move { me.probe(&name, &h).await });
        }
        Ok(())
    }

    /// Models that a session of this CLI said it offers.
    pub fn learn_models(&self, name: &str, models: Vec<Offer>) -> Result<()> {
        if !models.is_empty() {
            self.db.update::<HarnessState>(name, |h| h.in_session(models))?;
            self.renew_picks(name)?;
        }
        Ok(())
    }

    /// The maker turned this model down when it was to work. Says whether that is news.
    pub fn turned_down(&self, name: &str, model: &str) -> Result<bool> {
        if model.is_empty() || self.db.find::<HarnessState>(name)?.is_none_or(|h| h.standing(model) == Standing::Gone) {
            return Ok(false);
        }
        self.db.update::<HarnessState>(name, |h| {
            h.proven.retain(|m| m != model);
            h.bad.push(model.into());
            h.bad_at = Some(now());
        })?;
        // What there is has changed, then.
        self.looked.lock().unwrap().remove(name);
        drop(self.look_again(name));
        self.renew_picks(name)?;
        Ok(true)
    }

    /// Somebody worked with this model, so there is one of that name.
    pub fn proven(&self, name: &str, model: &str) -> Result<()> {
        if self.db.find::<HarnessState>(name)?.is_some_and(|h| h.standing(model) == Standing::Unproven) {
            self.db.update::<HarnessState>(name, |h| h.proven.push(model.into()))?;
            self.renew_picks(name)?;
        }
        Ok(())
    }

    /// Tokens by CLI. Some tell no quota, and then this is all there is to go by.
    pub fn used_tokens(&self) -> Result<BTreeMap<String, Tokens>> {
        let mut out: BTreeMap<String, Tokens> = BTreeMap::new();
        let t = now();
        for r in blocking(|| self.db.list::<Run>("", ""))? {
            let hours = t.duration_since(r.ended.unwrap_or(t)).as_hours();
            if hours >= 24 * 7 {
                continue;
            }
            let (o, n) = (out.entry(r.harness.clone()).or_default(), r.usage.input_tokens + r.usage.output_tokens);
            o.runs += 1;
            o.week += n;
            if hours < 24 {
                o.day += n;
            }
            if hours < 5 {
                o.five_hours += n;
            }
        }
        Ok(out)
    }
}

/// Tells one state of a file from another without reading it.
fn stamp(path: &std::path::Path) -> Option<String> {
    let p = os::real(path).ok()?;
    let m = p.metadata().ok()?;
    let t = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some(format!("{}|{}|{}", p.display(), m.len(), t.as_nanos()))
}

/// "Current week (all models): 37% used · day 7 of 7 · resets Dec 24, 8pm (Asia/Ho_Chi_Minh)"
fn claude_usage(text: &str, now: Time) -> Vec<QuotaWindow> {
    static L: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?m)^\s*Current (session|week)(?: \(([^)]*)\))?:\s*(\d+(?:\.\d+)?)% used(?:.*?resets? (.*?)(?: \(([^)]*)\))?)?\s*$")
            .unwrap()
    });
    L.captures_iter(text)
        .filter_map(|c| {
            let name = match (&c[1], c.get(2).map(|m| m.as_str())) {
                ("session", _) => "five_hour".to_string(),
                (_, None | Some("all models")) => "seven_day".into(),
                (_, Some(one)) => format!("seven_day_{}", one.trim_end_matches(" only").to_lowercase().replace(' ', "_")),
            };
            Some(QuotaWindow {
                name,
                used_percent: c[3].parse().ok()?,
                resets: c.get(4).and_then(|t| when(t.as_str(), c.get(5).map_or("UTC", |z| z.as_str()), now)),
            })
        })
        .collect()
}

/// "Dec 24, 12:20am", "Dec 24 at 8pm" or "8pm": the next such moment.
fn when(text: &str, zone: &str, now: Time) -> Option<Time> {
    static T: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"^(?:([A-Z][a-z]{2})[a-z]* (\d{1,2}),?(?: at)? ?)?(\d{1,2})(?::(\d{2}))?\s*([ap]m)$").unwrap());
    let c = T.captures(text.trim())?;
    let zone = jiff::tz::TimeZone::get(zone).unwrap_or(jiff::tz::TimeZone::system());
    let here = now.to_zoned_datetime(zone.clone());
    let hour = c[3].parse::<i8>().ok()? % 12 + if &c[5] == "pm" { 12 } else { 0 };
    let minute = c.get(4).map_or(0, |m| m.as_str().parse().unwrap_or(0));
    let mut day = here.date();
    if let (Some(m), Some(d)) = (c.get(1), c.get(2)) {
        const M: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
        let month = M.iter().position(|x| *x == m.as_str())? as i8 + 1;
        day = jiff::civil::Date::new(here.year() + (month < here.month()) as i16, month, d.as_str().parse().ok()?).ok()?;
    }
    let mut t = day.at(hour, minute, 0, 0).to_zoned_datetime(zone).ok()?.timestamp();
    if c.get(1).is_none() && t < now {
        t += SignedDuration::from_hours(24);
    }
    Some(t)
}

/// "Gemini Models<tab>Weekly Limit Remaining<tab>56%<tab>2026-12-27T07:19:37Z"
fn agy_usage(s: &str) -> Vec<QuotaWindow> {
    s.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            let left: f64 = f.get(2)?.trim().trim_end_matches('%').parse().ok()?;
            let name = match f[1].to_lowercase() {
                n if n.contains("week") => "seven_day",
                n if n.contains("five") => "five_hour",
                _ => return None,
            };
            // Its own models count for everything; other makers' models have windows of their own.
            let maker = f[0].split_whitespace().next()?.to_lowercase();
            let name = if maker == "gemini" { name.to_string() } else { format!("{name}_{maker}") };
            Some(QuotaWindow { name, used_percent: 100.0 - left, resets: f.get(3).and_then(|t| t.trim().parse().ok()) })
        })
        .collect()
}

/// Where OpenCode tells how much of its subscription is used.
const OPENCODE_GO: &str = "https://opencode.ai/inference/go/v1/usage";

fn go_usage(v: &Value) -> Vec<QuotaWindow> {
    let one = |(key, name): (&str, &str)| {
        let w = &v["usage"][key];
        let full = w["status"] == "rate-limited";
        Some(QuotaWindow {
            name: format!("{name}_opencode-go/"),
            used_percent: w["percent"].as_f64().map(|p| if full { 100.0 } else { p.clamp(0.0, 100.0) })?,
            resets: w["resetsAt"].as_str().and_then(|t| t.parse().ok()),
        })
    };
    [("rolling", "five_hour"), ("weekly", "seven_day"), ("monthly", "month")].into_iter().filter_map(one).collect()
}

/// "self_serve_plus" as people write it.
fn plan(name: &str) -> String {
    let up = |w: &str| w[..1].to_uppercase() + &w[1..];
    name.split('_').filter(|w| !w.is_empty() && w.is_ascii()).map(up).collect::<Vec<_>>().join(" ")
}

/// What kind of account Claude Code is signed in with, and whether each use costs money.
fn claude_account(v: &Value) -> (String, bool) {
    if v["loggedIn"] != true {
        return Default::default();
    }
    match (v["apiProvider"].as_str().unwrap_or("firstParty"), v["subscriptionType"].as_str().filter(|s| !s.is_empty())) {
        ("firstParty", Some(s)) => (tr!("Subscription: {0}", format!("Claude {}", plan(s))), false),
        // Without a subscription, only what is known for sure.
        ("firstParty", None) if v["authMethod"] == "claude.ai" => Default::default(),
        ("firstParty", None) => (tr!("Pays for each use: {0}", "Anthropic Console"), true),
        (other, _) => (tr!("Pays for each use: {0}", plan(other)), true),
    }
}

fn codex_account(v: &Value) -> (String, bool) {
    match v["type"].as_str() {
        Some("chatgpt") => match v["planType"].as_str() {
            Some("free") => (tr!("Free account: {0}", "ChatGPT"), false),
            Some(p) if p != "unknown" => (tr!("Subscription: {0}", format!("ChatGPT {}", plan(p))), false),
            _ => ("ChatGPT".into(), false),
        },
        Some("apiKey") => (tr!("Pays for each use: {0}", "OpenAI API"), true),
        Some("amazonBedrock") => (tr!("Pays for each use: {0}", "Amazon Bedrock"), true),
        Some("gcp") => (tr!("Pays for each use: {0}", "Google Cloud"), true),
        _ => Default::default(),
    }
}

/// Copilot does not name the plan, but only the free one counts its chats.
fn copilot_account(v: &Value) -> String {
    let some = |kind: &str| v[kind]["isUnlimitedEntitlement"] == json!(false) && v[kind]["entitlementRequests"].as_f64().unwrap_or(0.0) > 0.0;
    if some("chat") && !some("premium_interactions") { tr!("Free account: {0}", "GitHub Copilot") } else { String::new() }
}

/// The providers OpenCode is signed in to, with the key where there is one. `console` is its own account.
fn opencode_logins(dir: &std::path::Path) -> Vec<(String, Option<String>)> {
    let v: Value = std::fs::read(dir.join("auth.json")).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default();
    let mut out: Vec<_> = v.as_object().into_iter().flatten().map(|(p, a)| (p.clone(), a["key"].as_str().map(String::from))).collect();
    if logins::has_console(&dir.join("opencode.db")) {
        out.push(("console".into(), None));
    }
    out
}

fn opencode_account(has: &[(String, Option<String>)]) -> (String, bool) {
    if has.is_empty() {
        return (tr!("Free models, without an account").into(), false);
    }
    let name = |p: &str| match p {
        "console" => "OpenCode Console".to_string(),
        "opencode" => "OpenCode Zen".into(),
        "opencode-go" => "OpenCode Go".into(),
        other => plan(&other.replace('-', "_")),
    };
    let names: Vec<String> = has.iter().map(|(p, _)| name(p)).collect();
    // A key for one of the others is nearly always paid for by use, but nobody says so.
    (tr!("Signed in to {0}", names.join(", ")), has.iter().all(|(p, _)| p == "opencode"))
}

/// What is left this month. A plan has requests of one kind; those it has none of, or no end of, say nothing.
fn copilot_quota(v: &Value) -> Vec<QuotaWindow> {
    let one = |kind: &str| {
        let q = &v[kind];
        let limited = q["isUnlimitedEntitlement"] == json!(false) && q["entitlementRequests"].as_f64().unwrap_or(0.0) > 0.0;
        let left = q["remainingPercentage"].as_f64().filter(|_| limited)?;
        Some(QuotaWindow {
            name: "month".into(),
            used_percent: (100.0 - left).clamp(0.0, 100.0),
            resets: q["resetDate"].as_str().and_then(|r| r.parse().ok()),
        })
    };
    ["premium_interactions", "chat"].into_iter().filter_map(one).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opencode_go_says_what_is_left() {
        let w = go_usage(
            &json!({"usage":{"rolling":{"status":"ok","percent":30,"resetsAt":"2027-01-01T00:00:00Z"},"weekly":{"status":"rate-limited","percent":99,"resetsAt":"2027-01-04T00:00:00Z"},"monthly":{"status":"ok","percent":12.5}}}),
        );
        assert_eq!(
            w.iter().map(|w| (w.name.as_str(), w.used_percent)).collect::<Vec<_>>(),
            [("five_hour_opencode-go/", 30.0), ("seven_day_opencode-go/", 100.0), ("month_opencode-go/", 12.5)]
        );
        assert!(w.iter().all(|w| w.counts_for("opencode-go/kimi-k3") && !w.counts_for("opencode/big-pickle")));
        assert!(go_usage(&json!({"error":{"type":"EntitlementError"}})).is_empty());
    }

    #[test]
    fn whose_account_it_is() {
        let read = |(who, per_use): (String, bool)| (crate::lang::english(&who).to_string(), per_use);
        let claude = |v| read(claude_account(&v));
        assert_eq!(
            claude(json!({"loggedIn":true,"authMethod":"claude.ai","apiProvider":"firstParty","subscriptionType":"pro"})),
            ("Subscription: Claude Pro".into(), false)
        );
        assert_eq!(claude(json!({"loggedIn":true,"authMethod":"claude.ai"})), (String::new(), false));
        assert_eq!(claude(json!({"loggedIn":true,"authMethod":"console"})), ("Pays for each use: Anthropic Console".into(), true));
        assert_eq!(claude(json!({"loggedIn":false})), (String::new(), false));
        assert_eq!(read(codex_account(&json!({"type":"chatgpt","planType":"free"}))), ("Free account: ChatGPT".into(), false));
        assert_eq!(read(codex_account(&json!({"type":"chatgpt","planType":"plus"}))), ("Subscription: ChatGPT Plus".into(), false));
        assert_eq!(read(codex_account(&json!({"type":"apiKey"}))), ("Pays for each use: OpenAI API".into(), true));
        assert_eq!(read(codex_account(&Value::Null)), (String::new(), false));
        let has = |all: &[&str]| read(opencode_account(&all.iter().map(|p| (p.to_string(), None)).collect::<Vec<_>>()));
        assert_eq!(has(&[]), ("Free models, without an account".into(), false));
        assert_eq!(has(&["opencode"]), ("Signed in to OpenCode Zen".into(), true));
        assert_eq!(has(&["opencode-go", "console", "github-copilot"]), ("Signed in to OpenCode Go, OpenCode Console, Github Copilot".into(), false));
    }

    #[test]
    fn copilot_says_what_is_left() {
        let q = |all: f64, unlimited: bool, left: f64| json!({"isUnlimitedEntitlement":unlimited,"entitlementRequests":all,"usedRequests":0,"remainingPercentage":left,"resetDate":"2027-01-01T00:00:00.000Z","hasQuota":left > 0.0});
        // The free plan, as it really answers.
        let w = copilot_quota(&json!({"chat":q(200.0, false, 99.9),"completions":q(2000.0, false, 100.0),"premium_interactions":q(0.0, false, 0.0)}));
        assert_eq!((w.len(), w[0].name.as_str(), w[0].resets), (1, "month", "2027-01-01T00:00:00Z".parse().ok()));
        assert!((w[0].used_percent - 0.1).abs() < 0.001);
        let w = copilot_quota(&json!({"chat":q(0.0, true, 100.0),"premium_interactions":q(300.0, false, 40.0)}));
        assert_eq!(w.iter().map(|w| w.used_percent).collect::<Vec<_>>(), [60.0]);
        assert!(copilot_quota(&Value::Null).is_empty());
    }

    #[test]
    fn claude_says_what_is_left() {
        let now: Time = "2026-12-23T14:00:00Z".parse().unwrap();
        let w = claude_usage(
            "You are using your subscription\n\nCurrent session: 31% used · 1h 23m of 5h · resets Dec 24, 12:20am (Asia/Ho_Chi_Minh)\nCurrent week (all models): 37% used · day 7 of 7 · resets Jan 2, 8pm (Asia/Ho_Chi_Minh)\nCurrent week (Opus only): 5% used\n",
            now,
        );
        assert_eq!(
            w.iter().map(|w| (w.name.as_str(), w.used_percent)).collect::<Vec<_>>(),
            [("five_hour", 31.0), ("seven_day", 37.0), ("seven_day_opus", 5.0)]
        );
        assert_eq!(w[0].resets.unwrap().to_string(), "2026-12-23T17:20:00Z");
        assert_eq!(w[1].resets.unwrap().to_string(), "2027-01-02T13:00:00Z");
        assert_eq!(when("8pm", "UTC", now).unwrap().to_string(), "2026-12-23T20:00:00Z");
        assert_eq!(when("1pm", "UTC", now).unwrap().to_string(), "2026-12-24T13:00:00Z");
    }

    #[test]
    fn agy_says_what_is_left() {
        let w = agy_usage(
            "Gemini Models\tWeekly Limit Remaining\t56%\t2026-12-27T07:19:37Z\nGemini Models\tFive Hour Limit Remaining\t100%\t2026-12-22T19:59:24Z\n",
        );
        assert_eq!((w[0].name.as_str(), w[0].used_percent, w[1].name.as_str(), w[1].used_percent), ("seven_day", 44.0, "five_hour", 0.0));
        assert!(w[0].resets.is_some());
    }
}
