//! Codex through `codex app-server` (JSON-RPC over stdio).
use super::*;
use crate::hooks::Use;
use anyhow::bail;
use serde_json::json;
use std::collections::HashMap;

fn mcp_config(mcp: &[Mcp]) -> Value {
    let one = |m: &Mcp| {
        let h: serde_json::Map<_, _> = m.headers.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
        (m.name.clone(), json!({"url":m.url,"http_headers":h}))
    };
    Value::Object(mcp.iter().map(one).collect())
}

pub fn windows(r: &Value) -> Vec<QuotaWindow> {
    let one = |k: &str| {
        let w = &r[k];
        let name = match w["windowDurationMins"].as_i64() {
            Some(300) => "five_hour".into(),
            Some(10080) => "seven_day".into(),
            Some(n) if (28 * 1440..=31 * 1440).contains(&n) => "month".into(),
            Some(n) => format!("{n}m"),
            None => k.to_string(),
        };
        let resets = w["resetsAt"].as_i64().and_then(|s| jiff::Timestamp::from_second(s).ok());
        Some(QuotaWindow { name, used_percent: w["usedPercent"].as_f64()?, resets })
    };
    ["primary", "secondary"].into_iter().filter_map(one).collect()
}

/// Ask Codex something before the real work begins. `None` when the run is to stop.
async fn ask(
    p: &mut Proc,
    ctl: &mut mpsc::UnboundedReceiver<Ctl>,
    queue: &mut Vec<String>,
    id: i64,
    method: &str,
    params: Value,
) -> Result<Option<Value>> {
    p.send(&json!({"id":id,"method":method,"params":params})).await?;
    loop {
        match p.recv(ctl).await? {
            In::Line(mut v) if v["id"] == json!(id) && v["method"].is_null() => return Ok(Some(v["result"].take())),
            In::Line(_) => {}
            In::Say(s) => queue.push(s),
            In::Stop => return Ok(None),
            In::Closed => bail!("Codex exited"),
        }
    }
}

/// Codex runs a hook only when it is told the hash of what it may run. Its own list has the hashes,
/// and those of Rolica's commands go back to it; hooks of the project or the user stay as they were.
fn trusted(mut hooks: Value, list: &Value, ours: &[(String, String)]) -> Option<Value> {
    let all = list["data"].as_array()?.iter().flat_map(|d| d["hooks"].as_array().into_iter().flatten());
    let state: serde_json::Map<String, Value> = all
        .filter(|h| h["source"] == "sessionFlags" && ours.iter().any(|(_, c)| h["command"] == json!(c)))
        .filter_map(|h| Some((h["key"].as_str()?.to_string(), json!({"trusted_hash":h["currentHash"].as_str()?}))))
        .collect();
    (state.len() == ours.len()).then(|| {
        hooks["state"] = Value::Object(state);
        hooks
    })
}

pub(super) async fn drive(
    spec: &Spec,
    p: &mut Proc,
    ev: &mpsc::UnboundedSender<Event>,
    ctl: &mut mpsc::UnboundedReceiver<Ctl>,
    mut next: NextTurn,
) -> Result<End> {
    let mut queue: Vec<String> = vec![];
    p.send(&json!({"id":0,"method":"initialize","params":{"clientInfo":{"name":"rolica","title":"Rolica","version":env!("CARGO_PKG_VERSION")}}}))
        .await?;
    p.send(&json!({"method":"initialized","params":{}})).await?;
    // Rolica's own sandbox already confines the process, and nesting Codex's
    // inside it fails, so Codex is told not to add another.
    let mut params = json!({
        // With rules to keep it asks before each command, and the answer comes from Rolica.
        "cwd":spec.cwd,"approvalPolicy":if spec.guard.is_some() { "untrusted" } else { "never" },"sandbox":"danger-full-access",
        "developerInstructions":spec.system,"config":{"mcp_servers":mcp_config(&spec.mcp)}
    });
    if !spec.hooks.is_empty() {
        let mut hooks = json!({});
        for (event, c) in &spec.hooks {
            let block = if event == "PreToolUse" { "block" } else { "continue" };
            hooks[event] = json!([{"hooks":[{"type":"command","command":c,"timeout":120,"onFailure":block}]}]);
        }
        let first = json!({"cwd":spec.cwd,"ephemeral":true,"config":{"hooks":hooks}});
        let Some(t) = ask(p, ctl, &mut queue, 2, "thread/start", first).await? else { return Ok(End::Stopped) };
        let Some(list) = ask(p, ctl, &mut queue, 3, "hooks/list", json!({"threadId":t["thread"]["id"]})).await? else { return Ok(End::Stopped) };
        match trusted(hooks, &list, &spec.hooks) {
            Some(h) => {
                params["config"]["hooks"] = h;
                params["approvalPolicy"] = json!("never");
            }
            None => tracing::warn!("this Codex does not take hooks, so Rolica only hears of what it asks about"),
        }
    }
    if !spec.model.is_empty() {
        params["model"] = json!(spec.model);
    }
    if !spec.effort.is_empty() {
        params["config"]["model_reasoning_effort"] = json!(spec.effort);
    }
    match &spec.resume {
        Some(t) => {
            params["threadId"] = json!(t);
            p.send(&json!({"id":1,"method":"thread/resume","params":params})).await?;
        }
        None => p.send(&json!({"id":1,"method":"thread/start","params":params})).await?,
    }
    let mut thread = String::new();
    let mut last = String::new();
    let mut usage = Usage::default();
    let mut id = 10;
    // The turn that runs now, and what was said into it but not yet taken.
    let (mut turn_id, mut steering) = (String::new(), HashMap::new());
    let mut until: Option<Time> = None;
    // Files of the changes that have begun.
    let mut changes: HashMap<String, Vec<String>> = HashMap::new();
    macro_rules! turn {
        ($text:expr) => {{
            id += 1;
            p.send(&json!({"id":id,"method":"turn/start","params":{"threadId":thread,"input":[{"type":"text","text":$text}]}})).await?
        }};
    }
    loop {
        let m = match p.recv(ctl).await? {
            In::Line(v) => v,
            In::Say(s) => {
                if turn_id.is_empty() {
                    queue.push(s);
                } else {
                    id += 1;
                    let input = json!([{"type":"text","text":s}]);
                    p.send(&json!({"id":id,"method":"turn/steer","params":{"threadId":thread,"expectedTurnId":turn_id,"input":input}})).await?;
                    steering.insert(id, s);
                }
                continue;
            }
            In::Stop => return Ok(End::Stopped),
            In::Closed => bail!("Codex exited"),
        };
        let q = &m["params"];
        if m["method"].is_null()
            && let Some(s) = m["id"].as_i64().and_then(|i| steering.remove(&i))
        {
            if !m["error"].is_null() {
                queue.push(s); // too late for this turn
            }
            continue;
        }
        if let Some(e) = m.get("error").filter(|e| !e.is_null()) {
            let msg = e["message"].as_str().unwrap_or("error");
            if m["id"] == json!(1) && spec.resume.is_some() && !params["threadId"].is_null() {
                let _ = ev.send(Event::Notice(tr!("could not pick up the earlier session, so a new one began: {0}", msg)));
                params["threadId"] = Value::Null;
                let mut fresh = params.clone();
                fresh.as_object_mut().unwrap().remove("threadId");
                p.send(&json!({"id":1,"method":"thread/start","params":fresh})).await?;
                continue;
            }
            return Ok(classify(msg));
        }
        if m["id"] == json!(1) && m.get("result").is_some() {
            let Some(t) = m["result"]["thread"]["id"].as_str() else { bail!("no thread id from Codex") };
            thread = t.into();
            let _ = ev.send(Event::Session(thread.clone()));
            if let Some(m) = m["result"]["model"].as_str().filter(|m| !m.is_empty()) {
                let _ = ev.send(Event::Model(m.into()));
            }
            if let Some(e) = m["result"]["reasoningEffort"].as_str() {
                let _ = ev.send(Event::Effort(e.into()));
            }
            turn!(spec.prompt);
            continue;
        }
        let Some(method) = m["method"].as_str() else { continue };
        if m.get("id").is_some() {
            // Before a tool of an MCP server is used. All of them go through Rolica's gate, which decides.
            if method == "mcpServer/elicitation/request" {
                p.send(&json!({"id":m["id"],"result":{"action":"accept","content":{}}})).await?;
                continue;
            }
            if matches!(method, "item/commandExecution/requestApproval" | "item/fileChange/requestApproval") {
                let uses: Vec<crate::hooks::Use> = match q["command"].as_str() {
                    Some(line) => vec![crate::hooks::Use::named("shell", &json!({"command":crate::hooks::bare(line)}))],
                    // The request names only the change; which files it is about was said when it began.
                    None => changes
                        .remove(q["itemId"].as_str().unwrap_or(""))
                        .unwrap_or_default()
                        .iter()
                        .map(|f| crate::hooks::Use::named("apply_patch", &json!({"path":f})))
                        .collect(),
                };
                let mut refused = None;
                for u in uses {
                    if let (None, Some(g)) = (&refused, &spec.guard) {
                        refused = g(u.clone(), String::new()).await.map(|why| (u.on, why));
                    }
                }
                p.send(&json!({"id":m["id"],"result":{"decision":if refused.is_some() { "decline" } else { "accept" }}})).await?;
                if let Some((what, why)) = refused {
                    let _ = ev.send(Event::Notice(tr!("refused {0}: {1}", what, why)));
                    queue.push(format!("Rolica refused `{what}`: {why}. Do the work another way, or report what you could not do."));
                }
                continue;
            }
            // Anything else that asks is something we do not offer.
            p.send(&json!({"id":m["id"],"error":{"code":-32601,"message":"not supported"}})).await?;
            continue;
        }
        // Codex can start helpers of its own. What they do is shown, but only the agent's turns count.
        let helper = q["threadId"].as_str().is_some_and(|t| t != thread);
        if helper && !method.starts_with("item/") && !method.starts_with("account/") || helper && q["item"]["type"] == "agentMessage" {
            continue;
        }
        match method {
            "item/agentMessage/delta" if helper => {}
            "turn/started" => turn_id = q["turn"]["id"].as_str().unwrap_or("").into(),
            "item/agentMessage/delta" => {
                let _ = ev.send(Event::Delta(q["delta"].as_str().unwrap_or("").into()));
            }
            "item/started" => {
                let i = &q["item"];
                let text = |k: &str| i[k].as_str().unwrap_or("").to_string();
                let (name, tool, on) = match i["type"].as_str().unwrap_or("") {
                    "commandExecution" => ("shell", "shell".to_string(), crate::hooks::bare(&text("command"))),
                    "fileChange" => {
                        let files: Vec<String> =
                            i["changes"].as_array().into_iter().flatten().filter_map(|c| c["path"].as_str()).map(String::from).collect();
                        let all = files.join("\n");
                        changes.insert(text("id"), files);
                        ("edit", "edit".to_string(), all)
                    }
                    "mcpToolCall" => ("mcp", format!("mcp:{}/{}", text("server"), text("tool")), String::new()),
                    "webSearch" => ("search", "web".to_string(), text("query")),
                    _ => continue,
                };
                usage.tool_calls += 1;
                let _ = ev.send(Event::Tool {
                    id: i["id"].as_str().unwrap_or("").into(),
                    name: name.into(),
                    title: Use { tool, on, input: Value::Null }.plain(&spec.cwd),
                    input: i.clone(),
                });
            }
            "item/completed" => {
                let i = &q["item"];
                match i["type"].as_str().unwrap_or("") {
                    "agentMessage" => {
                        let t = i["text"].as_str().unwrap_or("").trim();
                        if !t.is_empty() {
                            last = t.into();
                            let _ = ev.send(Event::Text(t.into()));
                        }
                    }
                    "reasoning" => {
                        let t = i["summary"].as_array().into_iter().flatten().filter_map(|s| s.as_str()).collect::<Vec<_>>().join("\n");
                        if !t.is_empty() {
                            let _ = ev.send(Event::Thinking(t));
                        }
                    }
                    "commandExecution" | "fileChange" | "mcpToolCall" | "webSearch" => {
                        // A command has its output in one field, a server's tool in its answer.
                        let said = [&i["aggregatedOutput"], &i["error"]["message"]].into_iter().find_map(Value::as_str).map(String::from);
                        let said = said.unwrap_or_else(|| super::claude::flatten(&i["result"]["content"]));
                        let _ = ev.send(Event::ToolEnd {
                            id: i["id"].as_str().unwrap_or("").into(),
                            ok: !matches!(i["status"].as_str(), Some("failed" | "declined")),
                            output: clip(&said, 6000),
                        });
                    }
                    _ => {}
                }
            }
            "thread/tokenUsage/updated" => {
                let u = &q["tokenUsage"]["total"];
                usage.cached_tokens = u["cachedInputTokens"].as_u64().unwrap_or(0);
                usage.input_tokens = u["inputTokens"].as_u64().unwrap_or(0).saturating_sub(usage.cached_tokens);
                usage.output_tokens = u["outputTokens"].as_u64().unwrap_or(0);
                let _ = ev.send(Event::Usage(usage.clone()));
            }
            "account/rateLimits/updated" => {
                let w = windows(&q["rateLimits"]);
                until = w.iter().filter(|w| w.used_percent >= 100.0).filter_map(|w| w.resets).max().or(until);
                let _ = ev.send(Event::Quota(w));
            }
            "turn/completed" => {
                let t = &q["turn"];
                turn_id.clear();
                queue.extend(steering.drain().map(|(_, s)| s));
                match t["status"].as_str().unwrap_or("") {
                    "interrupted" => return Ok(End::Stopped),
                    "failed" => {
                        let msg = t["error"]["message"].as_str().unwrap_or("the turn failed").to_string();
                        return Ok(match t["error"]["codexErrorInfo"].as_str().unwrap_or("") {
                            "usageLimitExceeded" | "rateLimitExceeded" | "sessionBudgetExceeded" => {
                                End::Limited { until: until.or(reset_time(&msg)), detail: msg }
                            }
                            "unauthorized" => End::Login(msg),
                            _ => classify(&msg),
                        });
                    }
                    _ => {}
                }
                let follow = if queue.is_empty() { next(&last) } else { Some(std::mem::take(&mut queue).join("\n\n")) };
                match follow {
                    Some(s) => {
                        let _ = ev.send(Event::Again(s.clone()));
                        turn!(s)
                    }
                    None => return Ok(End::Done(last)),
                }
            }
            _ => {}
        }
    }
}
