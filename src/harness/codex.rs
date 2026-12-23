//! Codex through `codex app-server` (JSON-RPC over stdio).
use super::*;
use anyhow::bail;
use serde_json::json;

fn mcp_config(mcp: &[Mcp]) -> Value {
    let map = |v: &[(String, String)]| Value::Object(v.iter().map(|(k, v)| (k.clone(), json!(v))).collect());
    let mut o = serde_json::Map::new();
    for m in mcp {
        o.insert(
            m.name().into(),
            match m {
                Mcp::Http { url, headers, .. } => json!({"url":url,"http_headers":map(headers)}),
                Mcp::Stdio { command, args, env, .. } => json!({"command":command,"args":args,"env":map(env)}),
            },
        );
    }
    Value::Object(o)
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
        "cwd":spec.cwd,"approvalPolicy":"never","sandbox":"danger-full-access",
        "developerInstructions":spec.system,"config":{"mcp_servers":mcp_config(&spec.mcp)}
    });
    if !spec.model.is_empty() {
        params["model"] = json!(spec.model);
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
    let mut until: Option<Time> = None;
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
                queue.push(s);
                continue;
            }
            In::Stop => return Ok(End::Stopped),
            In::Closed => bail!("Codex exited"),
        };
        let q = &m["params"];
        if let Some(e) = m.get("error").filter(|e| !e.is_null()) {
            let msg = e["message"].as_str().unwrap_or("error");
            if m["id"] == json!(1) && spec.resume.is_some() && !params["threadId"].is_null() {
                let _ = ev.send(Event::Notice(format!("could not resume the earlier session: {msg}")));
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
            turn!(spec.prompt);
            continue;
        }
        let Some(method) = m["method"].as_str() else { continue };
        if m.get("id").is_some() {
            // approvalPolicy is "never"; anything still asking is something we do not offer.
            p.send(&json!({"id":m["id"],"error":{"code":-32601,"message":"not supported"}})).await?;
            continue;
        }
        match method {
            "item/agentMessage/delta" => {
                let _ = ev.send(Event::Delta(q["delta"].as_str().unwrap_or("").into()));
            }
            "item/started" => {
                let i = &q["item"];
                let (name, title) = match i["type"].as_str().unwrap_or("") {
                    "commandExecution" => ("shell", i["command"].as_str().unwrap_or("").to_string()),
                    "fileChange" => {
                        ("edit", i["changes"].as_array().into_iter().flatten().filter_map(|c| c["path"].as_str()).collect::<Vec<_>>().join(", "))
                    }
                    "mcpToolCall" => ("mcp", format!("{} · {}", i["server"].as_str().unwrap_or(""), i["tool"].as_str().unwrap_or(""))),
                    "webSearch" => ("search", i["query"].as_str().unwrap_or("").to_string()),
                    _ => continue,
                };
                usage.tool_calls += 1;
                let _ = ev.send(Event::Tool {
                    id: i["id"].as_str().unwrap_or("").into(),
                    name: name.into(),
                    title: clip(title.lines().next().unwrap_or(""), 160),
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
                        let _ = ev.send(Event::ToolEnd {
                            id: i["id"].as_str().unwrap_or("").into(),
                            ok: !matches!(i["status"].as_str(), Some("failed" | "declined")),
                            output: clip(i["aggregatedOutput"].as_str().unwrap_or(""), 6000),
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
                let r = &q["rateLimits"];
                let mut w = vec![];
                for k in ["primary", "secondary"] {
                    if let Some(used) = r[k]["usedPercent"].as_f64() {
                        let resets = r[k]["resetsAt"].as_i64().and_then(|s| jiff::Timestamp::from_second(s).ok());
                        if used >= 100.0 {
                            until = until.max(resets);
                        }
                        let name = match r[k]["windowDurationMins"].as_i64() {
                            Some(300) => "five_hour".into(),
                            Some(10080) => "seven_day".into(),
                            Some(n) => format!("{n}m"),
                            None => k.to_string(),
                        };
                        w.push(QuotaWindow { name, used_percent: used, resets });
                    }
                }
                let _ = ev.send(Event::Quota(w));
            }
            "turn/completed" => {
                let t = &q["turn"];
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
                    Some(s) => turn!(s),
                    None => return Ok(End::Done(last)),
                }
            }
            _ => {}
        }
    }
}
