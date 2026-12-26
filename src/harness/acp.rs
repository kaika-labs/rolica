//! Agent Client Protocol: Antigravity, OpenCode, GitHub Copilot and any other ACP agent.
use super::*;
use crate::{choose::effort_title, hooks::Use};
use anyhow::bail;
use serde_json::json;
use std::collections::HashMap;

fn mcp_list(mcp: &[Mcp]) -> Value {
    let pairs = |v: &[(String, String)]| v.iter().map(|(n, v)| json!({"name":n,"value":v})).collect::<Vec<_>>();
    mcp.iter().map(|m| json!({"type":"http","name":m.name,"url":m.url,"headers":pairs(&m.headers)})).collect()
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
    /// Tools that were announced before it was clear what they would do.
    vague: HashMap<String, Value>,
    copilot: bool,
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
        vague: HashMap::new(),
        copilot: false,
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
    t.copilot = init["agentInfo"]["name"] == "Copilot";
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
                    let _ = ev.send(Event::Notice(tr!("could not pick up the earlier session, so a new one began: {0}", e)));
                }
            }
        }
    }
    let resumed = session.is_some();
    let (sid, mut info) = match session {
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
        let _ = ev.send(Event::Notice(tr!("could not set the mode: {0}", e)));
    }
    let _ = ev.send(Event::Models(models::of_session(&info)));
    let mut model = current_model(&info);
    if !spec.model.is_empty() {
        let r = match option(&info, "model") {
            Some(o) => call!("session/set_config_option", json!({"sessionId":sid,"configId":o["id"],"value":spec.model})),
            None => call!("session/set_model", json!({"sessionId":sid,"modelId":spec.model})),
        };
        match r {
            Ok(v) => {
                model = spec.model.clone();
                renew(&mut info, &v);
            }
            Err(e) => {
                let _ = ev.send(Event::NoModel(format!("{e:#}")));
            }
        }
    }
    let _ = ev.send(Event::Model(model.clone()));
    // Which levels there are may show only now, because each model has its own.
    let levels = option(&info, "thought_level");
    let offered: Vec<String> = levels
        .map(|o| o["options"].to_string())
        .map_or(vec![], |t| crate::models::EFFORTS.iter().filter(|e| t.contains(&format!("\"value\":\"{e}\""))).map(|e| e.to_string()).collect());
    let _ = ev.send(Event::Levels(model, offered.clone()));
    let now = |info: &Value| option(info, "thought_level").and_then(|o| o["currentValue"].as_str()).unwrap_or("").to_string();
    if !spec.effort.is_empty() {
        let fits = crate::models::closest(&offered, &spec.effort);
        if fits != spec.effort {
            let _ = ev.send(Event::Notice(match fits.as_str() {
                "" => tr!("this model cannot be told how hard to think, so the level \"{0}\" has no effect", effort_title(&spec.effort)),
                f => {
                    tr!("this model does not have the thinking level \"{0}\", so it works with \"{1}\"", effort_title(&spec.effort), effort_title(f))
                }
            }));
        }
        if let Some(o) = levels.filter(|_| !fits.is_empty()) {
            match call!("session/set_config_option", json!({"sessionId":sid,"configId":o["id"],"value":fits})) {
                Ok(v) if v["configOptions"].is_array() => renew(&mut info, &v),
                Ok(_) => info["configOptions"].as_array_mut().into_iter().flatten().for_each(|o| {
                    if is(o, "thought_level") {
                        o["currentValue"] = json!(fits);
                    }
                }),
                Err(e) => {
                    let _ = ev.send(Event::Notice(tr!("could not set how hard to think: {0}", e)));
                }
            }
        }
    }
    if !now(&info).is_empty() {
        let _ = ev.send(Event::Effort(now(&info)));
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
                let _ = ev.send(Event::Notice(tr!("this turn ended early: {0}", other)));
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
            Some(s) => {
                let _ = ev.send(Event::Again(s.clone()));
                prompt = s
            }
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
                            let mut allow = may(self.spec.access, &m["params"]);
                            let mut why = String::new();
                            if let (true, Some(g)) = (allow, &self.spec.guard)
                                && let Some(no) =
                                    g(Use::asked(&m["params"]["toolCall"]), m["params"]["toolCall"]["toolCallId"].as_str().unwrap_or("").into()).await
                            {
                                (allow, why) = (false, format!(": {no}"));
                            }
                            if !allow {
                                let what = m["params"]["toolCall"]["title"].as_str().unwrap_or("edit");
                                let _ = self.ev.send(Event::Notice(tr!("refused: {0}{1}", what, why)));
                                if !why.is_empty() {
                                    // The protocol has no room for a reason, so the agent hears it next.
                                    self.queue
                                        .push(format!("Rolica refused `{what}`{why}. Do the work another way, or report what you could not do."));
                                }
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
                // Copilot tells some things about itself as if the agent said them.
                let aside = |s: &&str| !(self.copilot && u["messageId"].is_null() && s.starts_with("Info: "));
                if let Some(s) = u["content"]["text"].as_str().filter(aside) {
                    self.text.push_str(s);
                    let _ = self.ev.send(Event::Delta(s.into()));
                }
            }
            "agent_thought_chunk" => self.thought.push_str(u["content"]["text"].as_str().unwrap_or("")),
            "tool_call" => {
                self.flush();
                self.usage.tool_calls += 1;
                let _ = self.ev.send(Event::Usage(self.usage.clone()));
                // OpenCode names the tool first and says a moment later what for.
                let says = u["rawInput"].as_object().is_some_and(|o| o.keys().any(|k| k != "cwd"));
                if u["status"] == "pending" && !says {
                    self.vague.insert(u["toolCallId"].as_str().unwrap_or("").into(), u.clone());
                    return;
                }
                self.started(u);
                self.finished(u);
            }
            "tool_call_update" => {
                if u["status"] != "pending"
                    && let Some(mut call) = self.vague.remove(u["toolCallId"].as_str().unwrap_or(""))
                {
                    for k in ["title", "kind", "rawInput", "locations"].into_iter().filter(|k| !u[*k].is_null()) {
                        call[k] = u[k].clone();
                    }
                    self.started(&call);
                }
                self.finished(u);
            }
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

    fn started(&self, u: &Value) {
        let name = u["name"].as_str().or(u["kind"].as_str()).unwrap_or("tool").to_string();
        let _ = self.ev.send(Event::Tool {
            id: u["toolCallId"].as_str().unwrap_or("").into(),
            title: Use::asked(u).plain(&self.spec.cwd),
            input: u["rawInput"].clone(),
            name,
        });
    }

    fn finished(&self, u: &Value) {
        let status = u["status"].as_str().unwrap_or("");
        if matches!(status, "completed" | "failed") {
            let raw = &u["rawOutput"];
            let own = [raw, &raw["content"], &raw["message"]].into_iter().find_map(Value::as_str).map(String::from);
            let out = own.unwrap_or_else(|| super::claude::flatten(&u["content"]));
            let _ = self.ev.send(Event::ToolEnd {
                id: u["toolCallId"].as_str().unwrap_or("").into(),
                ok: status == "completed",
                output: clip(&out, 6000),
            });
        }
    }
}

/// Whether an option of a session is about this: the category says so, or, where there is none, its id.
fn is(o: &Value, what: &str) -> bool {
    let ids: &[&str] = if what == "model" { &["model"] } else { &["effort", "reasoning_effort", "thought_level"] };
    o["category"] == what || (o["category"].is_null() && ids.iter().any(|i| o["id"] == *i))
}

fn option<'a>(info: &'a Value, what: &str) -> Option<&'a Value> {
    info["configOptions"].as_array().into_iter().flatten().find(|o| is(o, what))
}

/// Every answer to a change has all options as they are now. Some agents say nothing, and then nothing else changed.
fn renew(info: &mut Value, answer: &Value) {
    if answer["configOptions"].is_array() {
        info["configOptions"] = answer["configOptions"].clone();
    }
}

/// The model a session starts with, if it says so.
fn current_model(info: &Value) -> String {
    let m = option(info, "model").and_then(|o| o["currentValue"].as_str()).or(info["models"]["currentModelId"].as_str());
    m.unwrap_or_default().into()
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
