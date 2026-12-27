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

/// One of the models on the list is gone, as happens with real ones. How hard the others can think shows only once
/// they are chosen, as OpenCode has it.
fn options(model: &str, effort: &str) -> Value {
    let named = |l: &[&str]| l.iter().map(|m| json!({"value":m,"name":m})).collect::<Vec<_>>();
    let mut out = vec![json!({"id":"model","category":"model","currentValue":model,"options":named(&["house", "other", "deep", "gone"])})];
    let levels: &[&str] = match model {
        "other" => &["default", "low", "medium"],
        "deep" => &["low", "high", "max"],
        _ => return json!(out),
    };
    out.push(json!({"id":"effort","category":"thought_level","currentValue":effort,"options":named(levels)}));
    json!(out)
}

/// The script is `[{"match": REGEX, "times": N, "steps": [...]}]`. The first rule
/// that matches the prompt and is not used up decides what this turn does.
pub fn run(script: &Path) -> Result<()> {
    // Its own way to sign in, and to say whether somebody has.
    let login = || std::env::var_os("CODEX_HOME").map(|d| Path::new(&d).join("auth.json")).context("CODEX_HOME");
    match script.to_str() {
        Some("login") => return Ok(std::fs::write(login()?, "{\"tokens\":\"my-secret-1\"}")?),
        Some("status") => {
            std::fs::metadata(login()?).context("not signed in")?;
            return Ok(());
        }
        _ => {}
    }
    let rules: Vec<Value> = serde_json::from_slice(&std::fs::read(script).context("script")?)?;
    let mut mcp = Value::Null;
    let mut heard = String::new();
    let (mut model, mut effort) = ("house".to_string(), String::new());
    let mut lines = std::io::stdin().lock().lines();
    while let Some(line) = lines.next() {
        let m: Value = serde_json::from_str(&line?)?;
        let result = match m["method"].as_str().unwrap_or("") {
            "initialize" => json!({"protocolVersion":1,"agentCapabilities":{"mcpCapabilities":{"http":true}}}),
            "session/new" => {
                mcp = m["params"]["mcpServers"].clone();
                json!({"sessionId":format!("fake-{}", std::process::id()),"configOptions":options(&model, &effort)})
            }
            "session/set_config_option" if m["params"]["value"] != "gone" => {
                let v = m["params"]["value"].as_str().unwrap_or("").to_string();
                match m["params"]["configId"].as_str() {
                    Some("model") => (model, effort) = (v, "low".into()),
                    _ => effort = v,
                }
                // Not every agent says what its options are after a change.
                if model == "house" { json!({}) } else { json!({"configOptions":options(&model, &effort)}) }
            }
            "session/prompt" => {
                let p = m["params"]["prompt"][0]["text"].as_str().unwrap_or("");
                heard.push_str(p);
                match turn(&rules, script, p, &heard, &mcp, &mut lines)? {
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

type Lines<'a> = std::io::Lines<std::io::StdinLock<'a>>;

fn turn(rules: &[Value], script: &Path, prompt: &str, heard: &str, mcp: &Value, lines: &mut Lines) -> Result<std::result::Result<(), String>> {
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
            if let Err(e) = step(s, n, heard, mcp, lines)? {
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

fn step(s: &Value, n: usize, heard: &str, mcp: &Value, lines: &mut Lines) -> Result<std::result::Result<(), String>> {
    let (kind, v) = s.as_object().and_then(|o| o.iter().next()).context("empty step")?;
    let text = v.as_str().unwrap_or("");
    let id = format!("t{n}");
    if kind == "sh" {
        // Like OpenCode: first that there will be a command, then which.
        let call =
            |state: &str, title: &str, input: Value| json!({"sessionUpdate":state,"toolCallId":id,"title":title,"kind":"execute","rawInput":input});
        let mut first = call("tool_call", "bash", json!({"cwd":"."}));
        first["status"] = json!("pending");
        update(first)?;
        let mut then = call("tool_call_update", text, json!({"cwd":".","command":text}));
        then["status"] = json!("in_progress");
        update(then)?;
    } else if !matches!(kind.as_str(), "say" | "sleep" | "stderr" | "words") {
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
        // Call a program that listens in this file.
        #[cfg(unix)]
        "connect" => {
            out = match std::os::unix::net::UnixStream::connect(text) {
                Ok(_) => "reached it".into(),
                Err(e) => format!("nobody answers: {e}"),
            };
            say(&out)?;
        }
        "sh" => {
            let o = crate::os::line(text).into_std().env("PROMPT", heard).output()?;
            out = format!("exit {:?}\n{}{}", o.status.code(), String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
            say(&out)?;
        }
        "mcp" => {
            let mission = Regex::new(r"mission_id (mis_\w+)")?.captures_iter(heard).last().map(|c| c[1].to_string()).unwrap_or_default();
            let args: Value = serde_json::from_str(&v[1].to_string().replace("$mission", &mission))?;
            let r = call(&mcp[0], "tools/call", json!({"name":v[0],"arguments":args}))?;
            out = r["result"]["content"][0]["text"].as_str().map(String::from).unwrap_or_else(|| r.to_string());
            if r["result"]["isError"] == json!(true) {
                say(&format!("tool error: {out}"))?;
            }
        }
        // A tool of another server: [SERVER, TOOL, ARGUMENTS], or only [SERVER] for its list.
        "gate" => {
            let server = mcp.as_array().into_iter().flatten().find(|s| s["name"] == v[0]).with_context(|| format!("no server {}", v[0]))?;
            call(server, "initialize", json!({"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"fake","version":"1"}}))?;
            let r = match v[1].as_str() {
                Some(t) => call(server, "tools/call", json!({"name":t,"arguments":v[2]}))?,
                None => call(server, "tools/list", json!({}))?,
            };
            say(&format!("gate {r}"))?;
        }
        // Ask for permission like a real CLI: {"kind":"execute","command":"..."}
        "ask" => {
            send(&json!({"jsonrpc":"2.0","id":9000 + n,"method":"session/request_permission","params":{
                "toolCall":{"toolCallId":id,"kind":v["kind"],"title":v["command"],"rawInput":v},
                "options":[{"optionId":"y","kind":"allow_once","name":"Yes"},{"optionId":"n","kind":"reject_once","name":"No"}]
            }}))?;
            for l in lines.by_ref() {
                let a: Value = serde_json::from_str(&l?)?;
                if a["id"] == json!(9000 + n) {
                    say(&format!("permission for {}: {}", v["command"], a["result"]["outcome"]["optionId"]))?;
                    break;
                }
            }
        }
        // Translate what was asked for with this dictionary; what is not in it comes back as it is.
        "words" => {
            let asked: Vec<String> = heard.lines().rev().find_map(|l| serde_json::from_str(l).ok()).context("nothing to translate")?;
            say(&json!(asked.iter().map(|t| v[t.trim()].as_str().unwrap_or(t)).collect::<Vec<_>>()).to_string())?;
        }
        // Renew the login, as real ones do in the middle of their work.
        "renew" => {
            let f = Path::new(&std::env::var_os("CODEX_HOME").context("CODEX_HOME")?).join("auth.json");
            let had = std::fs::read_to_string(&f)?;
            say(&format!("came with login {}", had.trim_end_matches("\"}").chars().last().unwrap_or('?')))?;
            std::fs::write(f, format!("{{\"tokens\":\"my-secret-{text}\"}}"))?;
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

fn call(server: &Value, method: &str, params: Value) -> Result<Value> {
    let mut req = ureq::post(server["url"].as_str().context("no mcp url")?);
    for h in server["headers"].as_array().into_iter().flatten() {
        req = req.header(h["name"].as_str().unwrap_or(""), h["value"].as_str().unwrap_or(""));
    }
    Ok(req.send_json(json!({"jsonrpc":"2.0","id":1,"method":method,"params":params}))?.body_mut().read_json()?)
}

/// A small MCP server for tests: `echo`, `env` and `write`. With `needs` it does not start without that variable,
/// and has a tool `status` that tells whether its value is right.
pub fn serve(needs: Option<String>) -> Result<()> {
    let key = needs.map(|n| std::env::var(&n).with_context(|| format!("the environment variable {n} is required"))).transpose()?;
    for line in std::io::stdin().lock().lines() {
        let m: Value = serde_json::from_str(&line?)?;
        if m["id"].is_null() {
            continue;
        }
        let a = &m["params"]["arguments"];
        let result = match m["method"].as_str().unwrap_or("") {
            "initialize" => json!({"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"fake","version":"1"}}),
            "tools/list" => {
                let tools = ["echo", "env", "write"].map(|n| json!({"name":n,"description":format!("the {n} tool"),"inputSchema":{"type":"object","properties":{"text":{"type":"string"},"path":{"type":"string"}}}}));
                let mut tools = tools.to_vec();
                if key.is_some() {
                    tools.push(json!({"name":"status","annotations":{"readOnlyHint":true},"inputSchema":{"type":"object"}}));
                }
                json!({"tools":tools})
            }
            _ => {
                let text = match m["params"]["name"].as_str().unwrap_or("") {
                    "env" => std::env::var(a["name"].as_str().unwrap_or("")).unwrap_or_else(|_| "unset".into()),
                    "status" if key.as_deref().is_some_and(|k| !k.starts_with("right")) => "401 Unauthorized".into(),
                    "status" => "all is well".into(),
                    "write" => format!("{:?}", std::fs::write(a["path"].as_str().unwrap_or(""), "x")),
                    _ => a["text"].as_str().unwrap_or("").to_string(),
                };
                json!({"content":[{"type":"text","text":text}],"isError":text.starts_with("401")})
            }
        };
        send(&json!({"jsonrpc":"2.0","id":m["id"],"result":result}))?;
    }
    Ok(())
}
