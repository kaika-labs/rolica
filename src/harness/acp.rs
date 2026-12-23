//! Agent Client Protocol: Antigravity, OpenCode, GitHub Copilot and any other ACP agent.
use super::*;
use anyhow::bail;
use serde_json::json;

fn mcp_list(mcp: &[Mcp]) -> Value {
    let pairs = |v: &[(String, String)]| v.iter().map(|(n, v)| json!({"name":n,"value":v})).collect::<Vec<_>>();
    mcp.iter()
        .map(|m| match m {
            Mcp::Http { name, url, headers } => json!({"type":"http","name":name,"url":url,"headers":pairs(headers)}),
            Mcp::Stdio { name, command, args, env } => json!({"name":name,"command":command,"args":args,"env":pairs(env)}),
        })
        .collect()
}

/// Tools that change files. A role without write access is refused these here,
/// and by the kernel if the agent does not ask first.
fn may(access: Access, params: &Value) -> bool {
    let kind = params["toolCall"]["kind"].as_str().unwrap_or("");
    access == Access::Write || !matches!(kind, "edit" | "delete" | "move")
}

fn answer(params: &Value, allow: bool) -> Value {
    let opts = params["options"].as_array().cloned().unwrap_or_default();
    let want: &[&str] = if allow { &["allow_once", "allow_always"] } else { &["reject_once", "reject_always"] };
    match want.iter().find_map(|k| opts.iter().find(|o| o["kind"] == *k)) {
        Some(o) => json!({"outcome":{"outcome":"selected","optionId":o["optionId"]}}),
        None => json!({"outcome":{"outcome":"cancelled"}}),
    }
}

/// Tokens in the answer to a prompt: the session's total, or in OpenCode's case one turn's.
fn count(sum: &mut Usage, u: &Value, per_turn: bool) {
    if !u.is_object() {
        return;
    }
    for (have, key) in
        [(&mut sum.input_tokens, "inputTokens"), (&mut sum.output_tokens, "outputTokens"), (&mut sum.cached_tokens, "cachedReadTokens")]
    {
        let n = u[key].as_u64().unwrap_or(0);
        *have = if per_turn { *have + n } else { n };
    }
}

/// What the messages in `opencode export` used since `from` (ms); a session may be older than the run.
pub fn exported_tokens(export: &Value, from: i64) -> Usage {
    let mut sum = Usage::default();
    for m in export["messages"].as_array().into_iter().flatten().map(|m| &m["info"]) {
        if m["time"]["created"].as_i64().unwrap_or(0) < from {
            continue;
        }
        let t = |k: &str| m["tokens"][k].as_u64().unwrap_or(0);
        sum.input_tokens += t("input");
        sum.output_tokens += t("output") + t("reasoning");
        sum.cached_tokens += m["tokens"]["cache"]["read"].as_u64().unwrap_or(0);
        sum.cost_usd += m["cost"].as_f64().unwrap_or(0.0);
    }
    sum
}

struct Turn<'a> {
    spec: &'a Spec,
    ev: &'a mpsc::UnboundedSender<Event>,
    id: i64,
    queue: Vec<String>,
    text: String,
    last: String,
    thought: String,
    usage: Usage,
    /// Replayed history of a resumed session is not news.
    quiet: bool,
}

pub(super) async fn drive(
    spec: &Spec,
    p: &mut Proc,
    ev: &mpsc::UnboundedSender<Event>,
    ctl: &mut mpsc::UnboundedReceiver<Ctl>,
    mut next: NextTurn,
) -> Result<End> {
    let mut t = Turn {
        spec,
        ev,
        id: 0,
        queue: vec![],
        text: String::new(),
        last: String::new(),
        thought: String::new(),
        usage: Usage::default(),
        quiet: false,
    };
    macro_rules! call {
        ($m:expr, $p:expr) => {
            match t.call(p, ctl, $m, $p).await? {
                Some(v) => v,
                None => return Ok(End::Stopped),
            }
        };
    }
    let hello = json!({
        "protocolVersion":1,
        "clientInfo":{"name":"rolica","title":"Rolica","version":env!("CARGO_PKG_VERSION")},
        "clientCapabilities":{"fs":{"readTextFile":false,"writeTextFile":false},"terminal":false}
    });
    let mut tries = 0;
    let init = loop {
        match t.call(p, ctl, "initialize", hello.clone()).await {
            Ok(Some(v)) => break v?,
            Ok(None) => return Ok(End::Stopped),
            Err(e) => {
                // The user may be starting the same CLI by hand at this moment.
                tokio::time::sleep(Duration::from_millis(500)).await;
                tries += 1;
                if tries > 3 || !p.stderr_tail().contains("database is locked") {
                    return Err(e);
                }
                p.restart(spec, ev).await?;
            }
        }
    };
    let native_system = init["agentCapabilities"]["_meta"]["antigravity"]["systemPrompt"]["append"] == json!(true);
    let meta = if native_system { json!({"antigravity":{"systemPrompt":{"append":spec.system}}}) } else { json!({}) };
    let servers = mcp_list(&spec.mcp);

    let mut session = None;
    if let Some(old) = &spec.resume {
        let caps = &init["agentCapabilities"];
        let method = if caps["sessionCapabilities"]["resume"].is_object() {
            Some("session/resume")
        } else if caps["loadSession"] == json!(true) {
            Some("session/load")
        } else {
            None
        };
        if let Some(m) = method {
            t.quiet = true;
            let r = call!(m, json!({"sessionId":old,"cwd":spec.cwd,"mcpServers":servers,"_meta":meta}));
            t.quiet = false;
            t.text.clear();
            t.thought.clear();
            match r {
                Ok(v) => session = Some((old.clone(), v)),
                Err(e) => {
                    let _ = ev.send(Event::Notice(format!("could not resume the earlier session: {e}")));
                }
            }
        }
    }
    let resumed = session.is_some();
    let (sid, info) = match session {
        Some(s) => s,
        None => {
            let r = call!("session/new", json!({"cwd":spec.cwd,"mcpServers":servers,"_meta":meta}))?;
            let Some(sid) = r["sessionId"].as_str() else { bail!("no session id in the answer to session/new") };
            (sid.to_string(), r)
        }
    };
    p.starting = None;
    let _ = ev.send(Event::Session(sid.clone()));

    // Pick the agent's own most fitting mode; the sandbox holds either way.
    let wanted: &[&str] = if spec.access == Access::Write { &["accept-edits"] } else { &["plan"] };
    if native_system
        && let Some(m) = info["modes"]["availableModes"].as_array().into_iter().flatten().find(|m| wanted.contains(&m["id"].as_str().unwrap_or("")))
        && let Err(e) = call!("session/set_mode", json!({"sessionId":sid,"modeId":m["id"]}))
    {
        let _ = ev.send(Event::Notice(format!("could not set the mode: {e}")));
    }
    if !spec.model.is_empty() {
        let opt = info["configOptions"].as_array().into_iter().flatten().find(|o| o["category"] == "model" || o["id"] == "model");
        let r = match opt {
            Some(o) => call!("session/set_config_option", json!({"sessionId":sid,"configId":o["id"],"value":spec.model})),
            None => call!("session/set_model", json!({"sessionId":sid,"modelId":spec.model})),
        };
        if let Err(e) = r {
            let _ = ev.send(Event::Notice(format!("model {} was refused, using the default: {e}", spec.model)));
        }
    }

    let mut prompt = if native_system || resumed { spec.prompt.clone() } else { format!("{}\n\n---\n\n{}", spec.system, spec.prompt) };
    loop {
        let r = call!("session/prompt", json!({"sessionId":sid,"prompt":[{"type":"text","text":prompt}]}));
        t.flush();
        let r = r?;
        if !native_system {
            count(&mut t.usage, &r["usage"], init["agentInfo"]["name"].as_str().unwrap_or("").eq_ignore_ascii_case("opencode"));
            let _ = ev.send(Event::Usage(t.usage.clone()));
        }
        match r["stopReason"].as_str().unwrap_or("end_turn") {
            "end_turn" => {}
            "cancelled" => return Ok(End::Stopped),
            "refusal" => return Ok(End::Failed("the model declined the request".into())),
            other => {
                let _ = ev.send(Event::Notice(format!("the turn ended early: {other}")));
            }
        }
        // Some agents report a spent quota as an ordinary message.
        if t.last.len() < 400
            && let l @ End::Limited { .. } = classify(&t.last)
            && t.usage.output_tokens == 0
            && t.usage.tool_calls == 0
        {
            return Ok(l);
        }
        let follow = if t.queue.is_empty() { next(&t.last) } else { Some(std::mem::take(&mut t.queue).join("\n\n")) };
        match follow {
            Some(s) => prompt = s,
            None => return Ok(End::Done(t.last)),
        }
    }
}

impl Turn<'_> {
    /// Send a request and handle everything that arrives until its answer.
    /// `None` means the user stopped the run; the inner error is the agent's own.
    async fn call(&mut self, p: &mut Proc, ctl: &mut mpsc::UnboundedReceiver<Ctl>, method: &str, params: Value) -> Result<Option<Result<Value>>> {
        self.id += 1;
        let id = self.id;
        p.send(&json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})).await?;
        loop {
            let m = match p.recv(ctl).await? {
                In::Line(v) => v,
                In::Say(s) => {
                    self.queue.push(s);
                    continue;
                }
                In::Stop => return Ok(None),
                In::Closed => bail!("the agent exited during {method}"),
            };
            if let Some(name) = m["method"].as_str() {
                if m.get("id").is_some() {
                    let reply = match name {
                        "session/request_permission" => {
                            let allow = may(self.spec.access, &m["params"]);
                            if !allow {
                                let _ =
                                    self.ev.send(Event::Notice(format!("refused: {}", m["params"]["toolCall"]["title"].as_str().unwrap_or("edit"))));
                            }
                            json!({"jsonrpc":"2.0","id":m["id"],"result":answer(&m["params"], allow)})
                        }
                        _ => json!({"jsonrpc":"2.0","id":m["id"],"error":{"code":-32601,"message":"not supported"}}),
                    };
                    p.send(&reply).await?;
                } else if name == "session/update" && !self.quiet {
                    self.update(&m["params"]["update"]);
                }
            } else if m["id"] == json!(id) {
                if let Some(e) = m.get("error").filter(|e| !e.is_null()) {
                    let extra = if e["data"].is_null() { String::new() } else { format!(" {}", e["data"]) };
                    return Ok(Some(Err(anyhow::anyhow!("{}{extra}", e["message"].as_str().unwrap_or("error")))));
                }
                return Ok(Some(Ok(m["result"].clone())));
            }
        }
    }

    fn flush(&mut self) {
        let th = std::mem::take(&mut self.thought);
        if !th.trim().is_empty() {
            let _ = self.ev.send(Event::Thinking(th.trim().into()));
        }
        let s = std::mem::take(&mut self.text);
        if !s.trim().is_empty() {
            self.last = s.trim().to_string();
            let _ = self.ev.send(Event::Text(self.last.clone()));
        }
    }

    fn update(&mut self, u: &Value) {
        match u["sessionUpdate"].as_str().unwrap_or("") {
            "agent_message_chunk" => {
                if let Some(s) = u["content"]["text"].as_str() {
                    self.text.push_str(s);
                    let _ = self.ev.send(Event::Delta(s.into()));
                }
            }
            "agent_thought_chunk" => self.thought.push_str(u["content"]["text"].as_str().unwrap_or("")),
            "tool_call" => {
                self.flush();
                self.usage.tool_calls += 1;
                let _ = self.ev.send(Event::Usage(self.usage.clone()));
                let name = u["name"].as_str().or(u["kind"].as_str()).unwrap_or("tool").to_string();
                let _ = self.ev.send(Event::Tool {
                    id: u["toolCallId"].as_str().unwrap_or("").into(),
                    title: clip(u["title"].as_str().unwrap_or(&name).lines().next().unwrap_or(""), 160),
                    input: u["rawInput"].clone(),
                    name,
                });
                self.finished(u);
            }
            "tool_call_update" => self.finished(u),
            "usage_update" => {
                let q = &u["_meta"]["antigravity"]["turnUsage"];
                if q.is_object() {
                    self.usage.input_tokens = q["inputTokens"].as_u64().unwrap_or(0);
                    self.usage.output_tokens = q["outputTokens"].as_u64().unwrap_or(0);
                    self.usage.cached_tokens = q["cachedReadTokens"].as_u64().unwrap_or(0);
                }
                if let Some(c) = u["cost"]["amount"].as_f64() {
                    self.usage.cost_usd = c;
                }
                let _ = self.ev.send(Event::Usage(self.usage.clone()));
            }
            _ => {}
        }
    }

    fn finished(&self, u: &Value) {
        let status = u["status"].as_str().unwrap_or("");
        if matches!(status, "completed" | "failed") {
            let out = u["rawOutput"].as_str().map(String::from).unwrap_or_else(|| super::claude::flatten(&u["content"]));
            let _ = self.ev.send(Event::ToolEnd {
                id: u["toolCallId"].as_str().unwrap_or("").into(),
                ok: status == "completed",
                output: clip(&out, 6000),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tokens_are_added_or_replaced() {
        let u = json!({"inputTokens":100,"outputTokens":7});
        let (mut a, mut b) = (Usage::default(), Usage::default());
        for _ in 0..2 {
            count(&mut a, &u, true);
            count(&mut b, &u, false);
        }
        count(&mut a, &Value::Null, true);
        assert_eq!((a.input_tokens, a.output_tokens, b.input_tokens), (200, 14, 100));
    }
    #[test]
    fn an_export_counts_from_the_start_of_the_run() {
        let m = |at: i64| json!({"info":{"time":{"created":at},"cost":0.5,"tokens":{"input":10,"output":3,"reasoning":2,"cache":{"read":7}}}});
        let u = exported_tokens(&json!({"messages":[{"info":{"role":"user","time":{"created":9}}}, m(5), m(10), m(11)]}), 10);
        assert_eq!((u.input_tokens, u.output_tokens, u.cached_tokens, u.cost_usd), (20, 10, 14, 1.0));
    }
    #[test]
    fn readers_cannot_be_granted_edits() {
        let req = |k: &str| json!({"toolCall":{"kind":k},"options":[{"optionId":"a","kind":"allow_once"},{"optionId":"r","kind":"reject_once"}]});
        assert!(!may(Access::Read, &req("edit")));
        assert!(!may(Access::Verify, &req("delete")));
        assert!(may(Access::Read, &req("execute")));
        assert!(may(Access::Write, &req("edit")));
        assert_eq!(answer(&req("edit"), false)["outcome"]["optionId"], "r");
        assert_eq!(answer(&json!({"options":[]}), true)["outcome"]["outcome"], "cancelled");
    }
}
