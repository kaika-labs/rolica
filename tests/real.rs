//! The makers' own programs on this system: Rolica installs them, starts them inside its limits, and lets them work
//! against a scripted model. No account and no quota is used, but everything else is as it is for people.
//!
//! cargo test --test real -- --ignored --nocapture
//! With ROLICA_TEST_HERE="claude codex", those that are installed already are used and nothing is fetched.
mod common;
use common::*;
use serde_json::{Value, json};
use std::{
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

const ALL: [&str; 5] = ["claude", "codex", "opencode", "copilot", "agy"];

#[test]
#[ignore = "installs hundreds of megabytes"]
fn the_real_programs_work() {
    let here = std::env::var("ROLICA_TEST_HERE").ok();
    let clis: Vec<&str> = ALL.into_iter().filter(|c| here.as_ref().is_none_or(|h| h.split_whitespace().any(|x| x == *c))).collect();
    // Antigravity speaks only to its maker, so it is started and asked, but has no task.
    let driven: Vec<&str> = clis.iter().copied().filter(|c| *c != "agy").collect();
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let url = format!("http://127.0.0.1:{port}");
    let env = |cli: &str| match cli {
        "claude" => format!("[harness.claude.env]\nANTHROPIC_BASE_URL = {url:?}\nANTHROPIC_API_KEY = \"none\"\n"),
        "copilot" => {
            format!("[harness.copilot.env]\nCOPILOT_PROVIDER_BASE_URL = \"{url}/v1\"\nCOPILOT_MODEL = \"mock\"\nCOPILOT_OFFLINE = \"true\"\n")
        }
        _ => String::new(),
    };
    let tables: String =
        clis.iter().map(|c| format!("[harness.{c}]\nenabled = true\n{}{}", if *c == "agy" { "" } else { "login_check = []\n" }, env(c))).collect();
    let tasks: Vec<Value> = driven
        .iter()
        .map(|c| {
            let mut t = task(c, "dev", &[], &[]);
            t["cli"] = json!(c);
            t["brief"] = json!(format!("KEY={c} NODE Make the file, exactly as this test describes it."));
            t
        })
        .chain([task("check", "qa", &driven, &[])])
        .collect();
    let mut rules = leader(json!(tasks));
    rules.push(json!({"match":"KEY=check","steps":[pass()]}));
    let w = World::prepare(vec![rules], &format!("official_only = {}\n{tables}", here.is_none()), |d| {
        let h = d.join("home");
        for p in [".codex", ".config/opencode"] {
            std::fs::create_dir_all(h.join(p)).unwrap();
        }
        std::fs::write(h.join(".codex/config.toml"), format!("model = \"mock\"\nmodel_provider = \"mock\"\n[model_providers.mock]\nname = \"mock\"\nbase_url = \"{url}/v1\"\nwire_api = \"responses\"\nrequest_max_retries = 0\nstream_max_retries = 0\n")).unwrap();
        std::fs::write(h.join(".config/opencode/opencode.json"), json!({"model":"mock/mock","small_model":"mock/mock","autoupdate":false,"provider":{"mock":{"npm":"@ai-sdk/openai-compatible","name":"mock","options":{"baseURL":format!("{url}/v1"),"apiKey":"x"},"models":{"mock":{"name":"mock","tool_call":true}}}}}).to_string()).unwrap();
    });

    // One command installs them all, and each is what its maker published.
    if here.is_none() {
        w.act("setup.install", json!({"names":clis})).unwrap();
    }
    let of = |s: &Value, c: &str| s["harness"].as_array().unwrap().iter().find(|h| h["name"] == c).cloned().unwrap_or(Value::Null);
    let begun = Instant::now();
    let s = loop {
        let s = w.get("/api/state");
        let done = |c: &&str| of(&s, c)["installed"] == true && of(&s, c)["status"] != "checking";
        if clis.iter().all(done) || begun.elapsed() > Duration::from_secs(900) {
            break s;
        }
        std::thread::sleep(Duration::from_secs(1));
    };
    let mut wrong = vec![];
    for c in &clis {
        let h = of(&s, c);
        println!("{c}: version {} status {} origin {} {}", h["version"], h["status"], h["origin"], h["detail"]);
        // It could only say that nobody is signed in because it works in here.
        let want = if *c == "agy" { "login" } else { "ok" };
        if h["status"] != want || here.is_none() && h["origin"] != "official" {
            wrong.push(*c);
        }
    }
    if !wrong.is_empty() {
        println!("{}\n{}", w.act("setup.status", json!({})).unwrap(), w.log());
        panic!("not ready: {wrong:?}");
    }

    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/mock_model.py");
    let python = if cfg!(windows) { "python" } else { "python3" };
    let mut model = Command::new(python).arg(script).arg(port.to_string()).arg(w.path().join("model.log")).spawn().unwrap();
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let id = w.plan();
        w.act("mission.approve", json!({"id":id,"version":1})).unwrap();
        let begun = Instant::now();
        let s = loop {
            let s = w.get("/api/state");
            if s["mission"][0]["status"] == "in_review" || begun.elapsed() > Duration::from_secs(240) {
                break s;
            }
            std::thread::sleep(Duration::from_millis(500));
        };
        let mut wrong = vec![];
        for c in &driven {
            let runs = World::runs(&s, c);
            let log = runs.last().map(|r| w.act("run.log", json!({"id":r["id"]})).unwrap().to_string()).unwrap_or_default();
            let hidden = !log.contains("PRIVATE") || s["strength"]["reads"] != true;
            let ok =
                hidden && runs.len() == 1 && runs[0]["harness"] == *c && runs[0]["status"] == "completed" && log.contains(&format!("made-by-{c}"));
            let ok = ok && w.diff(&id).contains(&format!("+made-by-{c}"));
            // Said by the scripted model, and not by one that the program found elsewhere.
            let ok = ok && World::task(&s, c)["report"]["summary"] == format!("Made the file for {c} and looked at it.");
            println!("{c}: {}", if ok { "ok" } else { "FAILED" });
            if !ok {
                println!("{runs:?}\n{}\n{log}\n", World::task(&s, c)["report"]);
                wrong.push(*c);
            }
        }
        println!("after {} seconds: {}", begun.elapsed().as_secs(), s["mission"][0]["status"]);
        if s["mission"][0]["status"] != "in_review" {
            for r in World::runs(&s, "check") {
                println!("{r}\n{}\n", w.act("run.log", json!({"id":r["id"]})).unwrap());
            }
            println!("{}\n{}", s["task"], s["message"]);
            wrong.push("the review");
        }
        assert!(wrong.is_empty(), "{wrong:?}");
    }));
    let _ = model.kill();
    let _ = model.wait();
    if let Err(e) = r {
        let asked = std::fs::read_to_string(w.path().join("model.log")).unwrap_or_default();
        asked.lines().take(40).for_each(|l| println!("{}", l.chars().take(400).collect::<String>()));
        println!("{}", w.log());
        std::panic::resume_unwind(e);
    }
}
