//! Claude Code over `claude -p` with JSON on both pipes.
use super::*;
use crate::hooks::Use;
use serde_json::json;
use std::path::Path;

/// What a run starts with.
pub struct Start<'a> {
    pub model: &'a str,
    pub effort: &'a str,
    /// Let it plan work for many helpers of its own; see `docs/design.md`.
    pub ultracode: bool,
    pub access: Access,
    pub role_tools: &'a [String],
    pub role_deny: &'a [String],
    pub dir: &'a Path,
    pub mcp: &'a [Mcp],
    pub plugins: &'a [PathBuf],
    pub resume: Option<&'a str>,
}

const ASKED: &str = "rolica-settings";

/// Git Bash does not start under the limits set on Windows; PowerShell does.
const SHELL: &str = if cfg!(windows) { "PowerShell" } else { "Bash" };

/// The CLI's own tools for this role. The list is closed: no nested agents or schedulers that
/// would escape the task graph. Tools a role may not use at all are not even shown.
fn tools(s: &Start) -> String {
    let mut out = vec!["Read", "Glob", "Grep", "Skill", "ToolSearch"];
    for (kind, names) in [("shell", &[SHELL][..]), ("web", &["WebFetch", "WebSearch"]), ("edit", &["Edit", "Write", "NotebookEdit"])] {
        let given = s.role_tools.is_empty() || s.role_tools.iter().any(|r| r == "*" || r.split('(').next() == Some(kind));
        if given && !s.role_deny.iter().any(|r| r == kind) && (kind != "edit" || s.access == Access::Write) {
            out.extend(names);
        }
    }
    // Helpers that it plans itself, all inside this one process with its limits, and only when the user wants them.
    if s.ultracode {
        out.push("Workflow");
    }
    out.join(",")
}

/// Command line for one answer without tools.
pub fn bare(model: &str, effort: &str, dir: &Path, system: &str) -> Result<Vec<String>> {
    crate::os::write_private(&dir.join("mcp.json"), mcp_json(&[]).to_string().as_bytes())?;
    crate::os::write_private(&dir.join("system.md"), system.as_bytes())?;
    let mut a: Vec<String> =
        ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--strict-mcp-config", "--setting-sources", "project"]
            .map(String::from)
            .into();
    a.extend(["--permission-mode", "dontAsk", "--tools", ""].map(String::from));
    for (flag, file) in [("--mcp-config", "mcp.json"), ("--system-prompt-file", "system.md")] {
        a.extend([flag.into(), dir.join(file).to_string_lossy().into_owned()]);
    }
    for (flag, v) in [("--model", model), ("--effort", effort)] {
        if !v.is_empty() {
            a.extend([flag.into(), v.into()]);
        }
    }
    Ok(a)
}

/// Command line for a run.
pub fn args(s: &Start) -> Vec<String> {
    let tools = tools(s);
    let allowed = std::iter::once(tools.clone()).chain(s.mcp.iter().map(|m| format!("mcp__{}", m.name))).collect::<Vec<_>>().join(",");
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
        &tools,
        "--allowedTools",
        &allowed,
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    for (flag, file) in [("--mcp-config", "mcp.json"), ("--append-system-prompt-file", "system.md"), ("--settings", "settings.json")] {
        a.extend([flag.into(), s.dir.join(file).to_string_lossy().into_owned()]);
    }
    for (flag, v) in [("--model", s.model), ("--effort", s.effort), ("--resume", s.resume.unwrap_or(""))] {
        if !v.is_empty() {
            a.extend([flag.into(), v.into()]);
        }
    }
    for p in s.plugins {
        a.extend(["--plugin-dir".into(), p.to_string_lossy().into_owned()]);
    }
    a
}

pub fn mcp_json(mcp: &[Mcp]) -> Value {
    let servers: serde_json::Map<_, _> = mcp
        .iter()
        .map(|m| {
            let h: serde_json::Map<_, _> = m.headers.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
            (m.name.clone(), json!({"type":"http","url":m.url,"headers":h}))
        })
        .collect();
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
    // What became of the model and the effort asked for: it says nothing when it has to make do with less.
    p.send(&json!({"type":"control_request","request_id":ASKED,"request":{"subtype":"get_settings"}})).await?;
    let mut queue: Vec<String> = vec![];
    let mut last = String::new();
    let mut usage = Usage::default();
    let mut rejected: Option<Option<Time>> = None;
    let mut kind = String::new();
    // Helpers of its own that still work. The end of a turn is not the end of the work while there are any.
    let mut helpers = 0;
    let mut helped = false;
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
                if let Some(m) = m["model"].as_str() {
                    let _ = ev.send(Event::Model(m.into()));
                }
                for s in m["mcp_servers"].as_array().into_iter().flatten() {
                    if s["status"] == "failed" {
                        let _ = ev.send(Event::Notice(tr!("the connection {0} did not start", s["name"])));
                    }
                }
            }
            "system" if m["subtype"] == "background_tasks_changed" => {
                let one = |t: &&Value| matches!(t["task_type"].as_str(), Some("local_workflow" | "local_agent")) && t["ambient"] != json!(true);
                helpers = m["tasks"].as_array().into_iter().flatten().filter(one).count();
                helped |= helpers > 0;
            }
            "system" if m["subtype"] == "task_notification" && m["task_type"] == "local_workflow" => {
                let _ = ev.send(Event::Notice(tr!("the helpers have finished: {0}", clip(m["summary"].as_str().unwrap_or(""), 300))));
            }
            "control_response" if m["response"]["request_id"] == ASKED => {
                let a = &m["response"]["response"]["applied"];
                if let Some(e) = a["effort"].as_str() {
                    let _ = ev.send(Event::Effort(e.into()));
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
                                title: Use::named(&name, &b["input"]).plain(&spec.cwd),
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
                // What helpers of its own used stands only in the running total of each model.
                let total = |k: &str| m["modelUsage"].as_object().into_iter().flatten().filter_map(|(_, u)| u[k].as_u64()).sum::<u64>();
                if helped {
                    usage.input_tokens = usage.input_tokens.max(total("inputTokens") + total("cacheCreationInputTokens"));
                    usage.cached_tokens = usage.cached_tokens.max(total("cacheReadInputTokens"));
                    usage.output_tokens = usage.output_tokens.max(total("outputTokens"));
                }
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
                        // Even when it says so as if the quota was spent, only this model is out of reach.
                        _ if crate::models::is_model_trouble(&msg) => End::Failed(msg),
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
                // It takes another turn by itself once they are done.
                if helpers > 0 && queue.is_empty() {
                    let _ = ev.send(Event::Notice(tr!("waiting for the helpers to finish").into()));
                    continue;
                }
                let follow = if queue.is_empty() { next(&last) } else { Some(std::mem::take(&mut queue).join("\n\n")) };
                match follow {
                    Some(s) => {
                        let _ = ev.send(Event::Again(s.clone()));
                        p.send(&user(&s)).await?
                    }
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

pub fn flatten(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().filter_map(|b| b["text"].as_str().or(b["content"]["text"].as_str())).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

/// A short human label for a tool call.
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roles_see_only_their_tools() {
        let v = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let of = |access, allow: &[&str], deny: &[&str]| {
            tools(&Start {
                model: "",
                effort: "",
                ultracode: allow == ["ultra"],
                access,
                role_tools: &v(allow),
                role_deny: &v(deny),
                dir: Path::new("/d"),
                mcp: &[],
                plugins: &[],
                resume: None,
            })
        };
        assert_eq!(of(Access::Write, &[], &[]), format!("Read,Glob,Grep,Skill,ToolSearch,{SHELL},WebFetch,WebSearch,Edit,Write,NotebookEdit"));
        assert_eq!(of(Access::Read, &[], &["shell"]), "Read,Glob,Grep,Skill,ToolSearch,WebFetch,WebSearch");
        assert!(!of(Access::Write, &[], &[]).contains("Workflow") && of(Access::Write, &["ultra"], &[]).ends_with(",Workflow"));
        assert_eq!(of(Access::Write, &["shell(git *)"], &["web"]), format!("Read,Glob,Grep,Skill,ToolSearch,{SHELL}"));
    }
}
