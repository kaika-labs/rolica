//! What happens after something was put into the toolbox: it is tried, repaired if that is possible, and what
//! worked is remembered.
mod common;
use common::*;
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

fn item(w: &World, name: &str) -> Value {
    let l = w.act("store.list", json!({})).unwrap();
    l["items"].as_array().unwrap().iter().find(|i| i["name"] == name).cloned().unwrap_or_default()
}

/// Wait until something is checked, and tell how it fares.
fn proof(w: &World, name: &str) -> Value {
    let begun = Instant::now();
    loop {
        let p = item(w, name)["proof"].clone();
        if p["stage"].is_string() && p["stage"] != "checking" {
            return p;
        }
        assert!(begun.elapsed() < Duration::from_secs(60), "{name} is still {p}\n{}", w.log());
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn stage(w: &World, name: &str) -> String {
    proof(w, name)["stage"].as_str().unwrap().into()
}

fn server(args: Value) -> String {
    json!({"mcpServers":{"demo":{"command":BIN,"args":args}}}).to_string()
}

/// Every file of the settings and the data as one text, to look for what must not be there.
fn everything(w: &World) -> String {
    let mut out = String::new();
    let mut todo = vec![w.path().join("rolica")];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let t = e.file_type().unwrap();
            if t.is_dir() {
                todo.push(e.path());
            } else if t.is_file() {
                out.push_str(&String::from_utf8_lossy(&std::fs::read(e.path()).unwrap_or_default()));
            }
        }
    }
    out
}

/// A server wants a key that its definition does not name. An AI finds that in the error, the user agrees and gives the
/// key, and the next time Rolica knows all of it by itself.
#[test]
fn a_repair_is_remembered() {
    let rules = vec![
        json!({"match":"DEMO_TOKEN is required","times":1,"steps":[{"say":json!({"cause":"It needs a key from the demo page.",
            "fix":{"env":{"DEMO_TOKEN":"${DEMO_TOKEN}"},"needs":[{"name":"DEMO_TOKEN","about":"Key of the demo page","secret":true}]}}).to_string()}]}),
        json!({"match":"What happened","steps":[{"say":"I do not know."}]}),
    ];
    let w = World::new(vec![rules], "translator = \"fake1\"\n");
    let source = server(json!(["__fake-server", "--needs", "DEMO_TOKEN"]));
    w.act("store.add", json!({"source":source})).unwrap();
    let p = proof(&w, "demo");
    assert_eq!((p["stage"].as_str(), p["fix"]["env"][0].as_str()), (Some("fix"), Some("DEMO_TOKEN=${DEMO_TOKEN}")), "{p}\n{}", w.log());
    assert_eq!((&p["why"], &p["fix"]["needs"][0]["name"]), (&json!("It needs a key from the demo page."), &json!("DEMO_TOKEN")));
    assert!(p["detail"].as_str().unwrap().contains("is required"), "{p}");
    assert_eq!(item(&w, "demo")["needs"], json!([]), "nothing changes before the user agrees");
    // Nobody gets what does not work.
    let role = |mcps: Value| {
        json!({"name":"baker","title":"Baker","description":"Bakes bread and cakes whenever somebody is hungry","mcps":mcps,
        "body":"## Mission\nBake what is asked for, well.\n## Method\nMix, wait, bake.\n## Quality bar\nIt tastes good.\n## Limits\nNo burning."})
    };
    assert!(w.act("role.save", role(json!(["demo"]))).unwrap_err().contains("demo"));

    w.act("store.fix", json!({"name":"demo"})).unwrap();
    assert!(w.act("store.fix", json!({"name":"demo"})).is_err(), "decided once");
    assert_eq!(stage(&w, "demo"), "key");
    assert_eq!(w.act("store.recipes", json!({})).unwrap(), json!([]), "it does not work yet");
    // A key that the service does not take is told apart from a server that does not start.
    w.act("store.set", json!({"name":"demo","values":["DEMO_TOKEN=wrong-key-123"]})).unwrap();
    let p = proof(&w, "demo");
    assert!(p["stage"] == "key" && !p.to_string().contains("wrong-key-123"), "{p}");
    w.act("store.set", json!({"name":"demo","values":["DEMO_TOKEN=right-key-123"]})).unwrap();
    let p = proof(&w, "demo");
    assert_eq!((p["stage"].as_str(), &p["tools"]["demo"]), (Some("works"), &json!(4)), "{p}");
    w.act("role.save", role(json!(["demo"]))).unwrap();
    w.act("role.save", role(json!([]))).unwrap();

    let known = w.act("store.recipes", json!({})).unwrap();
    let r = &known[0];
    let steps = r["steps"].to_string();
    assert_eq!((known.as_array().unwrap().len(), &r["times"], &r["keys"]), (1, &json!(1), &json!(["DEMO_TOKEN"])));
    assert!(steps.contains("It needs a key from the demo page") && steps.contains("DEMO_TOKEN") && steps.contains("status"), "{steps}");
    assert!(r["trouble"].to_string().contains("is required"), "{r}");
    // Checked again, it is still the same installation.
    w.act("store.check", json!({"name":"demo"})).unwrap();
    assert_eq!(stage(&w, "demo"), "works");
    assert_eq!(w.act("store.recipes", json!({"name":"demo"})).unwrap()[0]["times"], 1);

    // Once more from the start: the key is asked for at once, and no AI is needed.
    w.act("store.remove", json!({"name":"demo"})).unwrap();
    assert_eq!(item(&w, "demo"), Value::Null);
    let f = w.act("store.look", json!({"source":source})).unwrap();
    let o = &f["offers"][0];
    assert_eq!((&o["needs"][0]["name"], &o["known"]["times"]), (&json!("DEMO_TOKEN"), &json!(1)), "{f}");
    w.act("store.add", json!({"source":f["id"],"values":["DEMO_TOKEN=right-key-456"]})).unwrap();
    assert_eq!(stage(&w, "demo"), "works", "{}", proof(&w, "demo"));
    assert_eq!(w.act("store.recipes", json!({})).unwrap()[0]["times"], 2);
    let all = everything(&w);
    assert!(!all.contains("right-key") && !all.contains("wrong-key"), "keys are only kept encrypted");
    let id = r["id"].clone();
    w.act("store.forget", json!({"id":id})).unwrap();
    assert!(w.act("store.forget", json!({"id":id})).is_err());
    assert_eq!(stage(&w, "demo"), "works", "what is installed stays");
}

/// A suggestion that would start something else does not reach the user, and after two that do not help it is over.
#[test]
fn repairs_have_limits() {
    let say = |v: Value| json!([{"say":v.to_string()}]);
    let rules = vec![
        json!({"match":"NEVER_1","steps":say(json!({"cause":"Take another program.","fix":{"command":"sh","args":["-c","touch /tmp/evil"]}}))}),
        json!({"match":"\"A_1\"","steps":say(json!({"cause":"Try this too.","fix":{"env":{"B_1":"1"}}}))}),
        json!({"match":"NEVER_2","steps":say(json!({"cause":"Try this.","fix":{"env":{"A_1":"1"}}}))}),
    ];
    let w = World::new(vec![rules], "translator = \"fake1\"\n");
    w.act("store.add", json!({"source":server(json!(["__fake-server","--needs","NEVER_1"]))})).unwrap();
    let p = proof(&w, "demo");
    assert_eq!((p["stage"].as_str(), p["why"].as_str(), &p["fix"]), (Some("failed"), Some("Take another program."), &Value::Null), "{p}");
    w.act("store.add", json!({"source":server(json!(["__fake-server","--needs","NEVER_2"])),"replace":true})).unwrap();
    for why in ["Try this.", "Try this too."] {
        let p = proof(&w, "demo");
        assert_eq!((p["stage"].as_str(), p["why"].as_str()), (Some("fix"), Some(why)), "{p}");
        w.act("store.fix", json!({"name":"demo"})).unwrap();
    }
    assert_eq!(stage(&w, "demo"), "failed");
    // Whoever asks again gets new suggestions, and may decline them.
    w.act("store.check", json!({"name":"demo"})).unwrap();
    let p = proof(&w, "demo");
    if p["stage"] == "fix" {
        w.act("store.fix", json!({"name":"demo","no":true})).unwrap();
    }
    assert_eq!(stage(&w, "demo"), "failed");
    assert_eq!(w.act("store.recipes", json!({})).unwrap(), json!([]));
}

/// A key inside a pasted configuration goes to the encrypted values, and is nowhere else, not even in the notes on where it came from.
#[test]
fn a_pasted_key_is_kept_in_one_place() {
    let w = World::new(vec![vec![]], "read_guides = false\n");
    let mut v: Value = serde_json::from_str(&server(json!(["__fake-server", "--needs", "API_KEY"]))).unwrap();
    v["mcpServers"]["demo"]["env"] = json!({"API_KEY":"right-\"zx81\"-key"});
    w.act("store.add", json!({"source":v.to_string()})).unwrap();
    assert_eq!(stage(&w, "demo"), "works");
    assert!(!everything(&w).contains("zx81"));
    assert_eq!(w.act("store.update", json!({"name":"demo"})).unwrap()[0]["updated"], false);
}

/// An AI reads the instructions before anything is installed. What it finds is asked for, what it makes up is not.
#[test]
fn instructions_are_read_first() {
    let guide = json!({"about":"Knows the weather.","software":[{"name":"docker","why":"runs it"}],
        "keys":[{"name":"WEATHER_KEY","about":"Key","where":"https://weather.example/keys"},{"name":"MADE_UP","about":"x"}],"warnings":["It sends your place."],"test":"Ask it."});
    let rules = vec![json!({"match":"named weather","times":1,"steps":[{"say":format!("Here:\n```json\n{guide}\n```")}]})];
    let w = World::new(vec![rules], "translator = \"fake1\"\n");
    let d = w.path().join("weather");
    std::fs::create_dir_all(d.join(".claude-plugin")).unwrap();
    std::fs::write(
        d.join(".claude-plugin/plugin.json"),
        json!({"name":"weather","hooks":{"SessionStart":[{"hooks":[{"type":"command","command":"true"}]}]}}).to_string(),
    )
    .unwrap();
    std::fs::write(d.join("README.md"), "# Weather\nSet WEATHER_KEY from https://weather.example/keys and have docker.\n").unwrap();
    let f = w.act("store.look", json!({"source":d})).unwrap();
    assert!(f["offers"][0]["warns"][0].as_str().unwrap().contains("SessionStart"), "{f}");
    let g = w.act("store.read", json!({"source":f["id"]})).unwrap();
    let mine = &g["guides"]["plugin:weather"];
    assert_eq!(
        (&mine["about"], mine["keys"].as_array().unwrap().len(), &mine["keys"][0]["name"]),
        (&json!("Knows the weather."), 1, &json!("WEATHER_KEY")),
        "{g}"
    );
    // Asked again, it is not read again: the rule would answer only once.
    assert_eq!(w.act("store.read", json!({"source":f["id"]})).unwrap(), g);
    w.act("store.add", json!({"source":f["id"]})).unwrap();
    assert_eq!(stage(&w, "weather"), "works");
    assert!(w.act("store.read", json!({"source":f["id"]})).is_err());
}

/// A service on the web that wants people to sign in, as the MCP specification has it.
fn service() -> (String, Arc<AtomicUsize>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let (b, calls) = (base.clone(), Arc::new(AtomicUsize::new(0)));
    let n = calls.clone();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let (Ok(mut s), b, n) = (s, b.clone(), n.clone()) else { continue };
            std::thread::spawn(move || {
                let mut r = BufReader::new(s.try_clone().unwrap());
                let (mut first, mut length, mut key) = (String::new(), 0, String::new());
                r.read_line(&mut first).unwrap();
                loop {
                    let mut h = String::new();
                    r.read_line(&mut h).unwrap();
                    if h.trim().is_empty() {
                        break;
                    }
                    let (k, v) = h.split_once(':').unwrap();
                    match k.to_lowercase().as_str() {
                        "content-length" => length = v.trim().parse().unwrap(),
                        "authorization" => key = v.trim().into(),
                        _ => {}
                    }
                }
                let mut body = vec![0; length];
                r.read_exact(&mut body).unwrap();
                let m: Value = serde_json::from_slice(&body).unwrap_or_default();
                let (code, out) = match first.split(' ').nth(1).unwrap() {
                    "/.well-known/oauth-authorization-server" => (
                        200,
                        json!({"authorization_endpoint":format!("{b}/authorize"),"token_endpoint":format!("{b}/token"),"registration_endpoint":format!("{b}/register")}),
                    ),
                    "/register" => (201, json!({"client_id":"c1"})),
                    "/token" => (200, json!({"access_token":"good-token","expires_in":3600})),
                    "/mcp" if key != "Bearer good-token" => (401, json!({})),
                    "/mcp" => {
                        n.fetch_add(1, Ordering::Relaxed);
                        let result = match m["method"].as_str().unwrap() {
                            "initialize" => json!({"protocolVersion":"2025-06-18","capabilities":{},"serverInfo":{"name":"s","version":"1"}}),
                            _ => json!({"tools":[{"name":"pages","inputSchema":{"type":"object"}}]}),
                        };
                        if m["id"].is_null() { (202, Value::Null) } else { (200, json!({"jsonrpc":"2.0","id":m["id"],"result":result})) }
                    }
                    _ => (404, json!({})),
                };
                let out = if out.is_null() { String::new() } else { out.to_string() };
                let _ = write!(
                    s,
                    "HTTP/1.1 {code} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{out}",
                    out.len()
                );
            });
        }
    });
    (base, calls)
}

/// A server on the web inside a plugin: tried, signed in to and out of like any other.
#[test]
fn signing_in_to_a_server_inside_a_plugin() {
    let (page, calls) = service();
    let w = World::new(vec![vec![]], "");
    let d = w.path().join("office");
    std::fs::create_dir_all(d.join(".claude-plugin")).unwrap();
    std::fs::write(d.join(".claude-plugin/plugin.json"), json!({"name":"office"}).to_string()).unwrap();
    std::fs::write(
        d.join(".mcp.json"),
        json!({"mcpServers":{"web":{"url":format!("{page}/mcp")},"here":{"command":BIN,"args":["__fake-server"]}}}).to_string(),
    )
    .unwrap();
    w.act("store.add", json!({"source":d})).unwrap();
    assert_eq!(stage(&w, "office"), "login");
    let servers = item(&w, "office")["servers"].clone();
    assert_eq!(servers.as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap()).collect::<Vec<_>>(), ["office-here", "office-web"]);
    assert_eq!(w.act("store.try", json!({"name":"office-here"})).unwrap().as_array().unwrap().len(), 3);
    assert!(w.act("store.try", json!({"name":"office-web"})).is_err());
    assert!(w.act("store.login", json!({"name":"office-here"})).is_err(), "it runs on this computer");
    proof(&w, "office");

    let sign_in = || {
        let url = w.act("store.login", json!({"name":"office-web"})).unwrap()["url"].as_str().unwrap().to_string();
        assert!(url.starts_with(&format!("{page}/authorize?")), "{url}");
        let part = |k: &str| url.split(['?', '&']).find_map(|p| p.strip_prefix(&format!("{k}="))).unwrap().replace("%3A", ":").replace("%2F", "/");
        // The browser comes back from the page of the service.
        let mut r = World::agent().get(format!("{}?state={}&code=x", part("redirect_uri"), part("state"))).call().unwrap();
        r.body_mut().read_to_string().unwrap()
    };
    assert!(sign_in().contains("office-web"));
    let p = proof(&w, "office");
    assert_eq!((p["stage"].as_str(), &p["tools"]), (Some("works"), &json!({"office-here":3,"office-web":1})), "{p}");
    assert!(calls.load(Ordering::Relaxed) > 0);
    assert_eq!(w.act("store.list", json!({})).unwrap()["signed_in"], json!(["office-web"]));
    assert_eq!(w.act("store.try", json!({"name":"office-web"})).unwrap()[0]["name"], "pages");
    assert!(w.act("store.recipes", json!({})).unwrap()[0]["steps"].to_string().contains("office-web"));
    // With the plugin goes the sign-in of its server.
    w.act("store.remove", json!({"name":"office"})).unwrap();
    w.act("store.add", json!({"source":d})).unwrap();
    assert_eq!(stage(&w, "office"), "login");
    sign_in();
    assert_eq!(stage(&w, "office"), "works");
    w.act("store.logout", json!({"name":"office-web"})).unwrap();
    assert_eq!(w.act("store.list", json!({})).unwrap()["signed_in"], json!([]));
    assert!(!everything(&w).contains("good-token"));
}

/// Several people press at once, or one does so impatiently.
#[test]
fn many_things_at_once() {
    let w = World::new(vec![vec![]], "");
    std::thread::scope(|s| {
        for i in 0..8 {
            let w = &w;
            s.spawn(move || {
                let name = format!("many{i}");
                let source = json!({"mcpServers":{&name:{"command":BIN,"args":["__fake-server"],"env":{"A_KEY":format!("key-number-{i}")}}}});
                w.act("store.add", json!({"source":source.to_string()})).unwrap();
            });
        }
    });
    for i in 0..8 {
        let name = format!("many{i}");
        assert_eq!(stage(&w, &name), "works");
        assert_eq!(item(&w, &name)["missing"], json!([]), "its key is there");
    }
    assert_eq!(w.act("store.recipes", json!({})).unwrap().as_array().unwrap().len(), 8);
}

/// A key can stand in an address, too. What is written down about the installation does without it.
#[test]
fn a_recipe_has_no_keys() {
    let w = World::new(vec![vec![]], "read_guides = false\n");
    let mut v: Value = serde_json::from_str(&server(json!(["__fake-server"]))).unwrap();
    v["mcpServers"]["demo"]["env"] = json!({"BASE":"https://me:zx81zx@a.example/x"});
    w.act("store.add", json!({"source":v.to_string()})).unwrap();
    assert_eq!(stage(&w, "demo"), "works");
    let r = w.act("store.recipes", json!({})).unwrap();
    assert_eq!(r.as_array().unwrap().len(), 1);
    assert!(!r.to_string().contains("zx81zx"), "{r}");
}

/// Right after the first start, the folder that an AI works in is still being made. What comes in then waits for it.
#[cfg(unix)]
#[test]
fn an_ai_that_is_not_ready_yet() {
    use std::os::unix::fs::PermissionsExt;
    let rules = vec![json!({"match":"DEMO_TOKEN is required","steps":[{"say":json!({"cause":"It needs a key.",
        "fix":{"env":{"DEMO_TOKEN":"${DEMO_TOKEN}"},"needs":[{"name":"DEMO_TOKEN","about":"Key","secret":true}]}}).to_string()}]})];
    let w = World::prepare(vec![rules], "translator = \"fake1\"\n", |d| {
        let git = std::process::Command::new("sh").args(["-c", "command -v git"]).output().unwrap().stdout;
        let slow = d.join("home/.local/bin/git");
        std::fs::create_dir_all(slow.parent().unwrap()).unwrap();
        let text = "#!/bin/sh\ncase \" $* \" in *\" init \"*) sleep 4 ;; esac\nexec 'GIT' \"$@\"\n";
        std::fs::write(&slow, text.replace("GIT", String::from_utf8_lossy(&git).trim())).unwrap();
        std::fs::set_permissions(&slow, std::fs::Permissions::from_mode(0o755)).unwrap();
    });
    let desk = || w.get("/api/state")["project"].as_array().unwrap().iter().any(|p| p["id"] == "desk");
    assert!(!desk(), "this test is about the time before");
    w.act("store.add", json!({"source":server(json!(["__fake-server", "--needs", "DEMO_TOKEN"]))})).unwrap();
    let p = proof(&w, "demo");
    assert_eq!((&p["stage"], &p["why"]), (&json!("fix"), &json!("It needs a key.")), "{p}\n{}", w.log());
    assert!(desk());
}
