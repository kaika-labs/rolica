//! A scripted ACP agent for tests. It goes through the same adapter, sandbox
//! and MCP server as the real CLIs, without needing an account.
use anyhow::{Context, Result};
use regex::Regex;
use serde_json::{Value, json};
use std::{
    io::{BufRead, Write},
    path::Path,
    time::Duration,
};

/// The script is `[{"match": REGEX, "times": N, "steps": [...]}]`. The first rule
/// that matches the prompt and is not used up decides what this turn does.
pub fn run(script: &Path) -> Result<()> {
    let rules: Vec<Value> = serde_json::from_slice(&std::fs::read(script).context("script")?)?;
    let mut mcp = Value::Null;
    let mut heard = String::new();
    for line in std::io::stdin().lock().lines() {
        let m: Value = serde_json::from_str(&line?)?;
        let result = match m["method"].as_str().unwrap_or("") {
            "initialize" => json!({"protocolVersion":1,"agentCapabilities":{"mcpCapabilities":{"http":true}}}),
            "session/new" => {
                mcp = m["params"]["mcpServers"][0].clone();
                json!({"sessionId":format!("fake-{}", std::process::id())})
            }
            "session/prompt" => {
                let p = m["params"]["prompt"][0]["text"].as_str().unwrap_or("");
                heard.push_str(p);
                match turn(&rules, script, p, &heard, &mcp)? {
                    Ok(()) => json!({"stopReason":"end_turn"}),
                    Err(e) => {
                        send(&json!({"jsonrpc":"2.0","id":m["id"],"error":{"code":-32000,"message":e}}))?;
                        continue;
                    }
                }
            }
            _ if m["id"].is_null() => continue,
            _ => {
                send(&json!({"jsonrpc":"2.0","id":m["id"],"error":{"code":-32601,"message":"not supported"}}))?;
                continue;
            }
        };
        send(&json!({"jsonrpc":"2.0","id":m["id"],"result":result}))?;
    }
    Ok(())
}

fn send(v: &Value) -> Result<()> {
    let mut o = std::io::stdout().lock();
    writeln!(o, "{v}")?;
    o.flush()?;
    Ok(())
}
fn update(v: Value) -> Result<()> {
    send(&json!({"jsonrpc":"2.0","method":"session/update","params":{"update":v}}))
}

fn turn(rules: &[Value], script: &Path, prompt: &str, heard: &str, mcp: &Value) -> Result<std::result::Result<(), String>> {
    for (i, r) in rules.iter().enumerate() {
        if !Regex::new(r["match"].as_str().unwrap_or(""))?.is_match(prompt) {
            continue;
        }
        if let Some(max) = r["times"].as_u64() {
            let f = script.with_extension(format!("used{i}"));
            let n: u64 = std::fs::read_to_string(&f).ok().and_then(|s| s.parse().ok()).unwrap_or(0);
            if n >= max {
                continue;
            }
            std::fs::write(&f, (n + 1).to_string())?;
        }
        for (n, s) in r["steps"].as_array().into_iter().flatten().enumerate() {
            if let Err(e) = step(s, n, heard, mcp)? {
                return Ok(Err(e));
            }
        }
        return Ok(Ok(()));
    }
    say(&format!("no rule for: {}", &prompt[..prompt.len().min(80)]))?;
    Ok(Ok(()))
}

fn say(s: &str) -> Result<()> {
    update(json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":s}}))
}

fn step(s: &Value, n: usize, heard: &str, mcp: &Value) -> Result<std::result::Result<(), String>> {
    let (kind, v) = s.as_object().and_then(|o| o.iter().next()).context("empty step")?;
    let text = v.as_str().unwrap_or("");
    let id = format!("t{n}");
    if !matches!(kind.as_str(), "say" | "sleep" | "stderr") {
        update(
            json!({"sessionUpdate":"tool_call","toolCallId":id,"title":format!("{kind} {}", v.to_string().chars().take(80).collect::<String>()),"kind":"other","status":"in_progress"}),
        )?;
    }
    let mut out = String::from("ok");
    match kind.as_str() {
        "say" => say(text)?,
        "stderr" => eprintln!("{text}"),
        "sleep" => std::thread::sleep(Duration::from_millis(v.as_u64().unwrap_or(0))),
        "write" => {
            let p = Path::new(v[0].as_str().unwrap_or(""));
            if let Some(d) = p.parent() {
                std::fs::create_dir_all(d)?;
            }
            std::fs::write(p, v[1].as_str().unwrap_or(""))?;
        }
        "sh" => {
            let o = std::process::Command::new("sh").args(["-c", text]).output()?;
            out = format!("exit {:?}\n{}{}", o.status.code(), String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
            say(&out)?;
        }
        "mcp" => {
            let mission = Regex::new(r"mission_id (mis_\w+)")?.captures_iter(heard).last().map(|c| c[1].to_string()).unwrap_or_default();
            let args: Value = serde_json::from_str(&v[1].to_string().replace("$mission", &mission))?;
            let mut req = ureq::post(mcp["url"].as_str().context("no mcp url")?);
            for h in mcp["headers"].as_array().into_iter().flatten() {
                req = req.header(h["name"].as_str().unwrap_or(""), h["value"].as_str().unwrap_or(""));
            }
            let r: Value = req
                .send_json(json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":v[0],"arguments":args}}))?
                .body_mut()
                .read_json()?;
            out = r["result"]["content"][0]["text"].as_str().map(String::from).unwrap_or_else(|| r.to_string());
            if r["result"]["isError"] == json!(true) {
                say(&format!("tool error: {out}"))?;
            }
        }
        "error" => return Ok(Err(text.into())),
        "crash" => std::process::exit(3),
        _ => anyhow::bail!("unknown step {kind}"),
    }
    update(
        json!({"sessionUpdate":"tool_call_update","toolCallId":id,"status":"completed","content":[{"type":"content","content":{"type":"text","text":out}}]}),
    )?;
    Ok(Ok(()))
}
