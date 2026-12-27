//! The gate between agents and MCP servers.
//!
//! Agents never start or call a server themselves. They talk to `/gate/NAME` on this machine;
//! Rolica starts the server inside the limits of that run, or calls the remote one, and passes
//! messages on. So every CLI that speaks MCP over HTTP can use every server, keys stay out of
//! the agents' sight, and rules and hooks hold for all of them.
use crate::{
    engine::Engine,
    harness::clip,
    hooks::Use,
    oauth,
    os::{self, TAG},
    sandbox::{self, Policy},
    store::{McpDef, Parts, Store, Values},
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    io::BufRead,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin},
    sync::oneshot,
};

/// Everything one run was given, as long as it lasts.
pub struct Kit {
    pub run: String,
    pub project: String,
    pub mission: String,
    pub task: String,
    pub role: String,
    pub cli: String,
    pub tools: Vec<String>,
    pub deny: Vec<String>,
    pub servers: BTreeMap<String, McpDef>,
    pub plugins: Vec<(PathBuf, Parts)>,
    pub policy: Policy,
    pub env: Vec<(String, String)>,
    pub cwd: PathBuf,
    pub dir: PathBuf,
    pub data: PathBuf,
    pub open: tokio::sync::Mutex<HashMap<String, Arc<Server>>>,
    /// Calls that the CLI's own hook already asked about, by their number.
    pub judged: std::sync::Mutex<std::collections::HashSet<String>>,
}

impl Kit {
    pub fn plugin_env(&self, dir: &Path, name: &str) -> Vec<(String, String)> {
        let s = |p: &Path| p.to_string_lossy().into_owned();
        vec![
            ("CLAUDE_PLUGIN_ROOT".into(), s(dir)),
            ("CLAUDE_PLUGIN_DATA".into(), s(&self.data.join("plugin-data").join(name))),
            ("CLAUDE_PROJECT_DIR".into(), s(&self.cwd)),
        ]
    }

    /// The running server of that name, started when it is first needed.
    async fn server(&self, store: &Store, name: &str) -> Result<Arc<Server>> {
        let mut open = self.open.lock().await;
        if let Some(s) = open.get(name).filter(|s| s.alive()) {
            return Ok(s.clone());
        }
        let d = self.servers.get(name).with_context(|| format!("this role has no MCP server named {name}"))?;
        let s = Arc::new(Server::start(self, store, name, d).await?);
        open.insert(name.into(), s.clone());
        Ok(s)
    }
}

/// Fill in `${NAME}` and `${NAME:-default}` from what the user gave.
pub fn fill(text: &str, values: &Values, more: &[(String, String)]) -> Result<String> {
    let re = regex::Regex::new(r"\$\{([A-Za-z_][A-Za-z0-9_.]*)(?::-([^}]*))?\}").expect("valid");
    let mut missing = None;
    let out = re.replace_all(text, |c: &regex::Captures| {
        let n = &c[1];
        let v = more.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone()).or_else(|| values.get(n).cloned());
        v.or_else(|| std::env::var(n).ok()).or_else(|| c.get(2).map(|d| d.as_str().into())).unwrap_or_else(|| {
            missing.get_or_insert(n.to_string());
            String::new()
        })
    });
    match missing {
        Some(m) => bail!(tr!("the user has not given a value for {0} yet", m)),
        None => Ok(out.into_owned()),
    }
}

/// A definition with its values filled in. A value that is optional and not given is left out.
fn filled(d: &McpDef, values: &Values, more: &[(String, String)]) -> Result<McpDef> {
    let mut values = values.clone();
    for n in &d.needs {
        if !n.default.is_empty() {
            values.entry(n.name.clone()).or_insert(n.default.clone());
        }
    }
    let optional = |text: &str| d.needs.iter().any(|n| !n.required && text == format!("${{{}}}", n.name));
    let map = |m: &BTreeMap<String, String>| -> Result<BTreeMap<String, String>> {
        let mut out = BTreeMap::new();
        for (k, v) in m {
            match fill(v, &values, more) {
                Ok(v) => {
                    out.insert(k.clone(), v);
                }
                Err(_) if optional(v) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(out)
    };
    let mut args = vec![];
    for a in &d.args {
        match fill(a, &values, more) {
            Ok(a) => args.push(a),
            Err(_) if optional(a) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(McpDef {
        url: fill(&d.url, &values, more)?,
        command: fill(&d.command, &values, more)?,
        args,
        env: map(&d.env)?,
        headers: map(&d.headers)?,
        ..d.clone()
    })
}

/// A server that wants to know who asks.
#[derive(Debug)]
pub struct Locked(pub String);
impl std::fmt::Display for Locked {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Locked {}

/// What a server did when it was tried.
#[derive(Debug, Default)]
pub struct Tried {
    pub tools: Vec<Value>,
    /// A tool that only reads was called: its name, whether that went well, and what it said.
    pub called: Option<(String, bool, String)>,
}

/// A tool that changes nothing by its own word and can be called without telling it anything.
fn harmless(tools: &[Value]) -> Option<String> {
    let quiet = |t: &&Value| {
        t["annotations"]["readOnlyHint"] == true
            && t["annotations"]["destructiveHint"] != true
            && t["inputSchema"]["required"].as_array().is_none_or(Vec::is_empty)
    };
    let name = |t: &Value| t["name"].as_str().unwrap_or("").to_string();
    let first = |n: &String| !["whoami", "me", "status", "ping", "list", "get"].iter().any(|w| n.to_lowercase().contains(w));
    let mut all: Vec<String> = tools.iter().filter(quiet).map(name).filter(|n| !n.is_empty()).collect();
    all.sort_by_key(first);
    all.into_iter().next()
}

type Input = Arc<tokio::sync::Mutex<ChildStdin>>;
type Waiting = Arc<Mutex<HashMap<u64, oneshot::Sender<Value>>>>;

pub enum Wire {
    Program { stdin: Input, waiting: Waiting, child: Mutex<Child>, pid: u32, stderr: Arc<Mutex<String>> },
    Web { name: String, url: String, headers: BTreeMap<String, String>, session: Mutex<Option<String>>, version: Mutex<String>, store: Store },
}

pub struct Server {
    wire: Wire,
    next: AtomicU64,
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Wire::Program { pid, .. } = &self.wire {
            os::end_group(*pid, true);
        }
    }
}

/// How long one answer may take. Tools that drive a browser or build something need minutes.
const PATIENCE: Duration = Duration::from_secs(600);

impl Server {
    async fn start(kit: &Kit, store: &Store, name: &str, d: &McpDef) -> Result<Server> {
        // A plugin's servers are named PLUGIN-SERVER and use the plugin's values.
        let plugin = kit.plugins.iter().find(|(_, p)| name.starts_with(&format!("{}-", p.name)) && !store.has(crate::store::What::Mcp, name));
        let mut more = vec![("HOME".to_string(), kit.env.iter().find(|(k, _)| k == "HOME").map(|x| x.1.clone()).unwrap_or_default())];
        if let Some((dir, p)) = plugin {
            more.extend(kit.plugin_env(dir, &p.name));
        }
        let owner = plugin.map(|(_, p)| p.name.as_str()).unwrap_or(name);
        let d = filled(d, &store.values(owner), &more)?;
        if !d.url.is_empty() {
            return Ok(Server {
                wire: Wire::Web {
                    name: name.into(),
                    url: d.url,
                    headers: d.headers,
                    session: Default::default(),
                    version: Default::default(),
                    store: store.clone(),
                },
                next: AtomicU64::new(1),
            });
        }
        let mut policy = kit.policy.clone();
        policy.write.extend(d.write.iter().map(|w| os::expand(w, Path::new(&more[0].1))));
        let bundle = kit.data.join("plugin-data").join(owner);
        std::fs::create_dir_all(&bundle)?;
        policy.reveal.push(bundle.clone());
        policy.write.push(bundle);
        let file = kit.dir.join(format!("server-{name}.json"));
        let mut c = sandbox::command(&policy, &file, &d.command)?;
        c.args(&d.args)
            .current_dir(&kit.cwd)
            .env_clear()
            .envs(kit.env.iter().cloned())
            .envs(more.iter().skip(1).cloned())
            .envs(&d.env)
            .env(TAG, &policy.tag)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        os::own_group(&mut c);
        let mut child = c.spawn().with_context(|| format!("start {}", d.command))?;
        let (pid, stdin, out, err) = (
            child.id().unwrap_or(0),
            child.stdin.take().context("stdin")?,
            child.stdout.take().context("stdout")?,
            child.stderr.take().context("stderr")?,
        );
        let stderr = Arc::new(Mutex::new(String::new()));
        let heard = stderr.clone();
        tokio::spawn(async move {
            let mut l = BufReader::new(err).lines();
            while let Ok(Some(line)) = l.next_line().await {
                let mut b = heard.lock().unwrap();
                *b = clip_front(&format!("{b}{line}\n"), 3000);
            }
        });
        let waiting: Waiting = Default::default();
        let stdin: Input = Arc::new(tokio::sync::Mutex::new(stdin));
        let (back, answers) = (stdin.clone(), waiting.clone());
        let root = kit.cwd.to_string_lossy().into_owned();
        tokio::spawn(async move {
            let mut l = BufReader::new(out).lines();
            while let Ok(Some(line)) = l.next_line().await {
                // Some servers print other things as well.
                let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
                if v["method"].is_string() {
                    if !v["id"].is_null() {
                        let _ = write(&back, &reply(&v, &root)).await;
                    }
                } else if let Some(tx) = v["id"].as_u64().and_then(|id| answers.lock().unwrap().remove(&id)) {
                    let _ = tx.send(v);
                }
            }
            answers.lock().unwrap().clear(); // nobody will answer any more
        });
        Ok(Server { wire: Wire::Program { stdin, waiting, child: Mutex::new(child), pid, stderr }, next: AtomicU64::new(1) })
    }

    fn alive(&self) -> bool {
        match &self.wire {
            Wire::Program { child, .. } => matches!(child.lock().unwrap().try_wait(), Ok(None)),
            Wire::Web { .. } => true,
        }
    }

    /// A message that wants no answer.
    async fn tell(&self, v: &Value) -> Result<()> {
        match &self.wire {
            Wire::Program { stdin, .. } => write(stdin, v).await,
            Wire::Web { .. } => self.post(v.clone()).await.map(|_| ()),
        }
    }

    /// Ask and wait for the answer, with an id of our own so that nothing gets mixed up.
    async fn ask(&self, v: &Value) -> Result<Value> {
        let mut v = v.clone();
        let theirs = v["id"].take();
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        v["id"] = json!(id);
        let mut r = match &self.wire {
            Wire::Program { waiting, stderr, .. } => {
                let (tx, rx) = oneshot::channel();
                waiting.lock().unwrap().insert(id, tx);
                self.tell(&v).await?;
                match tokio::time::timeout(PATIENCE, rx).await {
                    Ok(Ok(r)) => r,
                    Ok(Err(_)) => {
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        bail!(tr!("the MCP server ended. {0}", stderr.lock().unwrap().trim()))
                    }
                    Err(_) => {
                        waiting.lock().unwrap().remove(&id);
                        bail!(tr!("the MCP server did not answer within {0} minutes", PATIENCE.as_secs() / 60))
                    }
                }
            }
            Wire::Web { .. } => self.post(v).await?.context("the MCP server sent no answer")?,
        };
        r["id"] = theirs;
        Ok(r)
    }

    /// One request to a remote server: plain JSON or an event stream comes back.
    async fn post(&self, v: Value) -> Result<Option<Value>> {
        let Wire::Web { name, url, headers, session, version, store } = &self.wire else { bail!("not a remote server") };
        let (name, url, mut headers, store) = (name.clone(), url.clone(), headers.clone(), store.clone());
        let hello = v["method"] == "initialize";
        if let Some(s) = session.lock().unwrap().clone().filter(|_| !hello) {
            headers.insert("Mcp-Session-Id".into(), s);
            headers.insert("MCP-Protocol-Version".into(), version.lock().unwrap().clone());
        }
        let want = v["id"].clone();
        let (r, sid) = tokio::task::spawn_blocking(move || -> Result<(Option<Value>, Option<String>)> {
            let a: ureq::Agent = ureq::Agent::config_builder()
                .timeout_connect(Some(Duration::from_secs(20)))
                .timeout_recv_response(Some(PATIENCE))
                .timeout_recv_body(Some(PATIENCE))
                .http_status_as_error(false)
                .max_redirects(0) // a key must not follow to another address
                .build()
                .into();
            let mut renewed = false;
            loop {
                let mut q = a.post(&url).header("accept", "application/json, text/event-stream");
                for (k, v) in &headers {
                    q = q.header(k, v);
                }
                if !headers.keys().any(|k| k.eq_ignore_ascii_case("authorization"))
                    && let Some(t) = oauth::token(&store, &name, renewed)?
                {
                    q = q.header("authorization", format!("Bearer {t}"));
                }
                let mut r = q.send_json(&v)?;
                let status = r.status().as_u16();
                if status == 401 && !renewed && oauth::has(&store, &name) {
                    renewed = true;
                    continue;
                }
                if status == 401 {
                    return Err(Locked(tr!("the user has to sign in to this MCP server first, in Rolica's toolbox: {0}", name)).into());
                }
                let sid = r.headers().get("mcp-session-id").and_then(|s| s.to_str().ok()).map(String::from);
                let stream = r.headers().get("content-type").and_then(|s| s.to_str().ok()).is_some_and(|t| t.starts_with("text/event-stream"));
                if !r.status().is_success() {
                    let text = r.body_mut().with_config().limit(1 << 20).read_to_string().unwrap_or_default();
                    // An error in the protocol's own form is an answer.
                    if let Some(e) = serde_json::from_str::<Value>(&text).ok().filter(|e| e["error"]["code"].is_i64()) {
                        return Ok((Some(e), sid));
                    }
                    bail!(tr!("the MCP server answered {0}: {1}", status, clip(&text, 500)));
                }
                if want.is_null() || status == 202 {
                    return Ok((None, sid));
                }
                if !stream {
                    let text = r.body_mut().with_config().limit(64 << 20).read_to_string()?;
                    return Ok((Some(serde_json::from_str(&text).context(tr!("the MCP server's answer is not JSON"))?), sid));
                }
                let mut data = String::new();
                for line in std::io::BufReader::new(r.into_body().into_reader()).lines() {
                    let line = line?;
                    if let Some(d) = line.strip_prefix("data:") {
                        data.push_str(d.trim_start());
                        ensure!(data.len() < 64 << 20, "the answer is too large");
                    } else if line.is_empty() && !data.is_empty() {
                        let v: Value = serde_json::from_str(&std::mem::take(&mut data)).unwrap_or_default();
                        if v["id"] == want && v["method"].is_null() {
                            return Ok((Some(v), sid));
                        }
                    }
                }
                bail!(tr!("the MCP server closed the stream before answering"));
            }
        })
        .await??;
        if let Some(s) = sid {
            *session.lock().unwrap() = Some(s);
        }
        if hello && let Some(v) = r.as_ref().and_then(|r| r["result"]["protocolVersion"].as_str()) {
            *version.lock().unwrap() = v.into();
        }
        Ok(r)
    }
}

async fn write(to: &Input, v: &Value) -> Result<()> {
    let mut line = v.to_string();
    line.push('\n');
    let mut w = to.lock().await;
    w.write_all(line.as_bytes()).await?;
    Ok(w.flush().await?)
}

fn clip_front(s: &str, most: usize) -> String {
    let from = s.char_indices().map(|(i, _)| i).find(|i| s.len() - i <= most).unwrap_or(0);
    s[from..].into()
}

/// What a server may ask its client: where the work is, and nothing else.
fn reply(v: &Value, root: &str) -> Value {
    match v["method"].as_str().unwrap_or("") {
        "ping" => json!({"jsonrpc":"2.0","id":v["id"],"result":{}}),
        "roots/list" => json!({"jsonrpc":"2.0","id":v["id"],"result":{"roots":[{"uri":format!("file://{root}"),"name":"work"}]}}),
        _ => json!({"jsonrpc":"2.0","id":v["id"],"error":{"code":-32601,"message":"not supported"}}),
    }
}

/// Is this tool among those that the store and the role leave?
fn offered(d: &McpDef, kit: &Kit, server: &str, tool: &str) -> bool {
    let u = Use { tool: format!("mcp:{server}/{tool}"), on: String::new(), input: Value::Null };
    (d.tools.is_empty() || d.tools.iter().any(|t| t == tool)) && crate::hooks::refusal(&kit.tools, &kit.deny, &u).is_none()
}

impl Engine {
    /// One message from an agent to a server. `None` when no answer is due.
    pub async fn gate(self: &Arc<Self>, kit: &Arc<Kit>, name: &str, mut req: Value) -> Option<Value> {
        let id = req["id"].clone();
        let method = req["method"].as_str().unwrap_or("").to_string();
        let fail = |e: anyhow::Error| json!({"jsonrpc":"2.0","id":id,"error":{"code":-32000,"message":format!("{e:#}")}});
        let Some(def) = kit.servers.get(name) else { return Some(fail(anyhow::anyhow!("this role has no MCP server named {name}"))) };
        let server = match kit.server(&self.roles.store, name).await {
            Ok(s) => s,
            Err(e) => {
                let _ = self.db.log(&kit.run, "notice", &format!("MCP {name}: {e:#}"), Value::Null);
                return (!id.is_null()).then(|| fail(e));
            }
        };
        if id.is_null() {
            let _ = server.tell(&req).await;
            return None;
        }
        if method == "initialize" {
            // The agent's program may offer things that make no sense from here.
            req["params"]["capabilities"] = json!({"roots":{}});
        }
        let tool = req["params"]["name"].as_str().unwrap_or("").to_string();
        let u = Use { tool: format!("mcp:{name}/{tool}"), on: String::new(), input: req["params"]["arguments"].clone() };
        if method == "tools/call" {
            let no = if offered(def, kit, name, &tool) {
                self.may_use_tool(kit, &u).await
            } else {
                Some("this tool is not available to your role".into())
            };
            if let Some(no) = no {
                let _ = self.db.log(&kit.run, "notice", &tr!("refused {0} · {1}: {2}", name, tool, no), Value::Null);
                return Some(
                    json!({"jsonrpc":"2.0","id":id,"result":{"isError":true,"content":[{"type":"text","text":format!("Not allowed: {no}")}]}}),
                );
            }
        }
        let mut r = match server.ask(&req).await {
            Ok(r) => r,
            Err(e) => {
                let _ = self.db.log(&kit.run, "notice", &format!("MCP {name}: {e:#}"), Value::Null);
                return Some(fail(e));
            }
        };
        if method == "tools/list"
            && let Some(l) = r["result"]["tools"].as_array_mut()
        {
            l.retain(|t| offered(def, kit, name, t["name"].as_str().unwrap_or("")));
        }
        if method == "tools/call" && kit.cli != "claude" {
            // Claude Code reports this itself, through its hooks.
            let text = crate::harness::claude::flatten(&r["result"]["content"]);
            let ok = r["result"]["isError"] != json!(true) && r["error"].is_null();
            let mut more = self.was_used(kit, &u, ok, &text).await;
            more.extend(self.news_for(&kit.task));
            if let (false, Some(c)) = (more.is_empty(), r["result"]["content"].as_array_mut()) {
                c.push(json!({"type":"text","text":more.join("\n\n")}));
            }
        }
        Some(r)
    }

    /// Start a server once, outside any run, list its tools and call one that only reads.
    /// `name` is a server of the store or PLUGIN-SERVER.
    pub async fn try_server(self: &Arc<Self>, name: &str) -> Result<Tried> {
        let (def, plugin) = crate::db::blocking(|| self.roles.store.server(name))?;
        let id = crate::model::new_id("try");
        let dir = self.paths.runs().join(&id);
        let (tmp, cwd) = (dir.join("tmp"), dir.join("work"));
        for d in [&tmp, &cwd] {
            std::fs::create_dir_all(d)?;
        }
        let mut policy = self.plain_policy(&id);
        policy.reveal.extend([dir.clone(), self.roles.store.bundles()]);
        policy.write.extend([tmp.clone(), cwd.clone()]);
        let mut env = self.env(&tmp, &id);
        if let Some((at, p)) = &plugin {
            policy.reveal.push(at.clone());
            env.extend(self.roles.store.plugin_options(&p.name));
        }
        let kit = Kit {
            run: id.clone(),
            project: String::new(),
            mission: String::new(),
            task: String::new(),
            role: String::new(),
            cli: String::new(),
            tools: vec![],
            deny: vec![],
            servers: BTreeMap::from([(name.to_string(), McpDef { tools: vec![], ..def })]),
            plugins: plugin.into_iter().collect(),
            policy,
            env,
            cwd,
            dir: dir.clone(),
            data: self.paths.data.clone(),
            open: Default::default(),
            judged: Default::default(),
        };
        let work = async {
            let s = kit.server(&self.roles.store, name).await?;
            let hello = json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"rolica","version":env!("CARGO_PKG_VERSION")}}});
            let r = s.ask(&hello).await?;
            ensure!(r["error"].is_null(), "{}", r["error"]["message"].as_str().unwrap_or("error"));
            s.tell(&json!({"jsonrpc":"2.0","method":"notifications/initialized"})).await?;
            let r = s.ask(&json!({"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}})).await?;
            let tools = r["result"]["tools"].as_array().cloned().unwrap_or_default();
            let called = match harmless(&tools) {
                Some(t) => {
                    let ask = json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":t,"arguments":{}}});
                    let (ok, said) = match tokio::time::timeout(Duration::from_secs(40), s.ask(&ask)).await {
                        Ok(Ok(r)) if r["error"].is_null() => {
                            (r["result"]["isError"] != true, crate::harness::claude::flatten(&r["result"]["content"]))
                        }
                        Ok(Ok(r)) => (false, r["error"]["message"].as_str().unwrap_or("error").into()),
                        Ok(Err(e)) => (false, format!("{e:#}")),
                        Err(_) => (false, tr!("no answer").into()),
                    };
                    Some((t, ok, clip(&said, 500)))
                }
                None => None,
            };
            Ok(Tried { tools, called })
        };
        let r =
            tokio::time::timeout(Duration::from_secs(180), work).await.unwrap_or_else(|_| bail!(tr!("the server did not answer within 3 minutes")));
        drop(kit);
        crate::db::blocking(|| {
            os::kill_tagged(&id);
            let _ = std::fs::remove_dir_all(&dir);
        });
        r
    }

    pub fn kit(&self, token: &str) -> Option<Arc<Kit>> {
        self.kits.lock().unwrap().get(token).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Need;
    #[test]
    fn values_are_filled_in() {
        let v = Values::from([("KEY".into(), "k".into())]);
        assert_eq!(fill("Bearer ${KEY}/${NOPE_X:-d}", &v, &[]).unwrap(), "Bearer k/d");
        assert!(fill("${NOPE_X}", &v, &[]).is_err());
        let need = |n: &str, required, default: &str| Need { name: n.into(), required, default: default.into(), ..Default::default() };
        let mut d = McpDef {
            command: "x".into(),
            args: vec!["${OPT_X}".into(), "${DEF_X}".into(), "a".into()],
            env: BTreeMap::from([("A".into(), "${KEY}".into()), ("B".into(), "${OPT_X}".into())]),
            needs: vec![need("OPT_X", false, ""), need("DEF_X", false, "d")],
            ..Default::default()
        };
        let f = filled(&d, &v, &[]).unwrap();
        assert_eq!((f.args, f.env.len(), f.env["A"].as_str()), (vec!["d".to_string(), "a".into()], 1, "k"));
        d.args.push("${REQ_X}".into());
        d.needs.push(need("REQ_X", true, ""));
        assert!(filled(&d, &v, &[]).is_err());
    }
    #[test]
    fn only_harmless_tools_are_tried() {
        let t = |n: &str, a: Value, need: Value| json!({"name":n,"annotations":a,"inputSchema":{"required":need}});
        let read = json!({"readOnlyHint":true});
        assert_eq!(harmless(&[t("delete_all", Value::Null, json!([])), t("search", read.clone(), json!(["q"]))]), None);
        assert_eq!(harmless(&[t("wipe", json!({"readOnlyHint":true,"destructiveHint":true}), json!([]))]), None);
        assert_eq!(harmless(&[t("fetch", read.clone(), Value::Null), t("list_pages", read, json!([]))]).unwrap(), "list_pages");
    }
    #[test]
    fn servers_get_few_answers() {
        assert_eq!(reply(&json!({"id":1,"method":"roots/list"}), "/w")["result"]["roots"][0]["uri"], "file:///w");
        assert!(reply(&json!({"id":1,"method":"sampling/createMessage"}), "/w")["error"].is_object());
        assert_eq!(clip_front("abcđe", 3), "đe");
    }
}
