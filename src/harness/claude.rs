//! Claude Code over `claude -p` with JSON on both pipes.
use super::*;
use serde_json::json;

const READ_TOOLS: &str = "Read,Glob,Grep,Bash,Skill,WebFetch,WebSearch,ToolSearch";
const WRITE_TOOLS: &str = "Read,Glob,Grep,Bash,Skill,WebFetch,WebSearch,ToolSearch,Edit,Write,NotebookEdit";

/// Command line for a run. The tool list is closed: no nested agents or
/// schedulers that would escape the task graph.
pub fn args(
    model: &str,
    access: Access,
    mcp_file: &std::path::Path,
    mcp: &[Mcp],
    plugin: Option<&std::path::Path>,
    system_file: &std::path::Path,
    resume: Option<&str>,
) -> Vec<String> {
    let tools = if access == Access::Write { WRITE_TOOLS } else { READ_TOOLS };
    let allowed = std::iter::once(tools.to_string()).chain(mcp.iter().map(|m| format!("mcp__{}", m.name()))).collect::<Vec<_>>().join(",");
    let mut a: Vec<String> = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--strict-mcp-config",
        "--setting-sources",
        "project",
        "--permission-mode",
        "dontAsk",
        "--tools",
        tools,
        "--allowedTools",
        &allowed,
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    a.extend(["--mcp-config".into(), mcp_file.to_string_lossy().into_owned()]);
    a.extend(["--append-system-prompt-file".into(), system_file.to_string_lossy().into_owned()]);
    if !model.is_empty() {
        a.extend(["--model".into(), model.into()]);
    }
    if let Some(p) = plugin {
        a.extend(["--plugin-dir".into(), p.to_string_lossy().into_owned()]);
    }
    if let Some(s) = resume {
        a.extend(["--resume".into(), s.into()]);
    }
    a
}

pub fn mcp_json(mcp: &[Mcp]) -> Value {
    let mut servers = serde_json::Map::new();
    for m in mcp {
        let v = match m {
            Mcp::Http { url, headers, .. } => {
                let h: serde_json::Map<_, _> = headers.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
                json!({"type":"http","url":url,"headers":h})
            }
            Mcp::Stdio { command, args, env, .. } => {
                let e: serde_json::Map<_, _> = env.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
                json!({"command":command,"args":args,"env":e})
            }
        };
        servers.insert(m.name().into(), v);
    }
    json!({"mcpServers":servers})
}

fn user(text: &str) -> Value {
    json!({"type":"user","message":{"role":"user","content":text}})
}

pub(super) async fn drive(
    spec: &Spec,
    p: &mut Proc,
    ev: &mpsc::UnboundedSender<Event>,
    ctl: &mut mpsc::UnboundedReceiver<Ctl>,
    mut next: NextTurn,
) -> Result<End> {
    p.send(&user(&spec.prompt)).await?;
    let mut queue: Vec<String> = vec![];
    let mut last = String::new();
    let mut usage = Usage::default();
    let mut rejected: Option<Option<Time>> = None;
    let mut kind = String::new();
    loop {
        let m = match p.recv(ctl).await? {
            In::Line(v) => v,
            In::Say(s) => {
                queue.push(s);
                continue;
            }
            In::Stop => return Ok(End::Stopped),
            In::Closed => anyhow::bail!("Claude Code ended without a result"),
        };
        let sub = !m["parent_tool_use_id"].is_null();
        match m["type"].as_str().unwrap_or("") {
            "system" if m["subtype"] == "init" => {
                if let Some(s) = m["session_id"].as_str() {
                    let _ = ev.send(Event::Session(s.into()));
                }
                for s in m["mcp_servers"].as_array().into_iter().flatten() {
                    if s["status"] == "failed" {
                        let _ = ev.send(Event::Notice(format!("MCP server {} did not start", s["name"])));
                    }
                }
            }
            "stream_event" if !sub => {
                if let Some(t) = m["event"]["delta"]["text"].as_str() {
                    let _ = ev.send(Event::Delta(t.into()));
                }
            }
            "assistant" => {
                if let Some(e) = m["error"].as_str() {
                    kind = e.to_string();
                }
                for b in m["message"]["content"].as_array().into_iter().flatten() {
                    match b["type"].as_str().unwrap_or("") {
                        "text" => {
                            let t = b["text"].as_str().unwrap_or("").trim();
                            if !t.is_empty() {
                                last = t.to_string();
                                let _ = ev.send(Event::Text(t.into()));
                            }
                        }
                        "thinking" => {
                            let t = b["thinking"].as_str().unwrap_or("").trim();
                            if !t.is_empty() {
                                let _ = ev.send(Event::Thinking(t.into()));
                            }
                        }
                        "tool_use" => {
                            usage.tool_calls += 1;
                            let name = b["name"].as_str().unwrap_or("tool").to_string();
                            let _ = ev.send(Event::Tool {
                                id: b["id"].as_str().unwrap_or("").into(),
                                title: title(&name, &b["input"], &spec.cwd),
                                input: b["input"].clone(),
                                name,
                            });
                        }
                        _ => {}
                    }
                }
            }
            "user" => {
                for b in m["message"]["content"].as_array().into_iter().flatten() {
                    if b["type"] == "tool_result" {
                        let _ = ev.send(Event::ToolEnd {
                            id: b["tool_use_id"].as_str().unwrap_or("").into(),
                            ok: b["is_error"] != json!(true),
                            output: clip(&flatten(&b["content"]), 6000),
                        });
                    }
                }
            }
            "rate_limit_event" => {
                let i = &m["rate_limit_info"];
                let _ = ev.send(Event::Quota(windows(i)));
                if i["status"] == "rejected" && i["isUsingOverage"] != json!(true) {
                    rejected = Some(epoch(&i["resetsAt"]));
                } else {
                    rejected = None;
                }
            }
            "result" => {
                let u = &m["usage"];
                usage.input_tokens += u["input_tokens"].as_u64().unwrap_or(0) + u["cache_creation_input_tokens"].as_u64().unwrap_or(0);
                usage.cached_tokens += u["cache_read_input_tokens"].as_u64().unwrap_or(0);
                usage.output_tokens += u["output_tokens"].as_u64().unwrap_or(0);
                // The CLI reports a running total for the whole session.
                usage.cost_usd = m["total_cost_usd"].as_f64().unwrap_or(usage.cost_usd);
                let _ = ev.send(Event::Usage(usage.clone()));
                let text = m["result"].as_str().unwrap_or("").to_string();
                if m["is_error"] == json!(true) || m["subtype"] != "success" {
                    let errs = m["errors"].as_array().map(|a| a.iter().filter_map(|e| e.as_str()).collect::<Vec<_>>().join("\n")).unwrap_or_default();
                    let msg = [text.as_str(), errs.as_str(), m["subtype"].as_str().unwrap_or("")]
                        .into_iter()
                        .filter(|s| !s.is_empty() && *s != "success")
                        .collect::<Vec<_>>()
                        .join("\n");
                    return Ok(match (rejected, kind.as_str()) {
                        (Some(until), _) => End::Limited { until, detail: msg },
                        (None, "rate_limit" | "billing_error") => match classify(&msg) {
                            l @ End::Limited { .. } => l,
                            _ => End::Limited { until: None, detail: msg },
                        },
                        (None, "authentication_failed" | "oauth_org_not_allowed") => End::Login(msg),
                        _ => classify(&msg),
                    });
                }
                if !text.trim().is_empty() {
                    last = text;
                }
                let follow = if queue.is_empty() { next(&last) } else { Some(std::mem::take(&mut queue).join("\n\n")) };
                match follow {
                    Some(s) => p.send(&user(&s)).await?,
                    None => return Ok(End::Done(last)),
                }
            }
            _ => {}
        }
    }
}

fn epoch(v: &Value) -> Option<Time> {
    jiff::Timestamp::from_second(v.as_i64()?).ok()
}

fn windows(i: &Value) -> Vec<QuotaWindow> {
    let mut out = vec![];
    if let Some(o) = i["unifiedWindows"].as_object() {
        for (k, w) in o {
            if let Some(u) = w["utilization"].as_f64() {
                out.push(QuotaWindow { name: k.clone(), used_percent: u * 100.0, resets: epoch(&w["resetsAt"]) });
            }
        }
    }
    out
}

pub(super) fn flatten(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().filter_map(|b| b["text"].as_str().or(b["content"]["text"].as_str())).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

/// A short human label for a tool call.
pub(super) fn title(name: &str, input: &Value, cwd: &std::path::Path) -> String {
    let short = |s: &str| s.strip_prefix(&format!("{}/", cwd.display())).unwrap_or(s).to_string();
    let arg = ["file_path", "path", "command", "pattern", "url", "query", "skill", "notebook_path"]
        .iter()
        .find_map(|k| input[*k].as_str())
        .map(short)
        .unwrap_or_default();
    let line = arg.lines().next().unwrap_or("");
    let name = name.strip_prefix("mcp__").map(|n| n.replacen("__", " · ", 1)).unwrap_or(name.to_string());
    if line.is_empty() { name } else { format!("{name} {}", clip(line, 160)) }
}
