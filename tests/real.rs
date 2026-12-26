//! The makers' own programs on this system: Rolica installs them, starts them inside its limits, and lets them work
//! against a scripted model. No account and no quota is used, but everything else is as it is for people.
//!
//! cargo test --test real -- --ignored --nocapture
//! With ROLICA_TEST_HERE="claude codex", those that are installed already are used and nothing is fetched.
mod common;
use common::*;
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

const ALL: [&str; 5] = ["claude", "codex", "opencode", "copilot", "agy"];

/// Whether this one is to be tried here.
#[cfg(target_os = "linux")]
fn wanted(cli: &str) -> bool {
    std::env::var("ROLICA_TEST_HERE").map_or(true, |h| h.split_whitespace().any(|x| x == cli))
}

/// Have this program: the one that is here already if the caller said so, else from its maker.
#[cfg(target_os = "linux")]
fn ready(w: &World, cli: &str) {
    if std::env::var_os("ROLICA_TEST_HERE").is_none() {
        w.act("setup.install", json!({"names":[cli]})).unwrap();
    }
    let begun = Instant::now();
    while !w.get("/api/state")["harness"].as_array().unwrap().iter().any(|h| h["name"] == cli && h["status"] == "ok") {
        assert!(begun.elapsed() < Duration::from_secs(600), "{cli} is not ready\n{}", w.log());
        std::thread::sleep(Duration::from_millis(500));
    }
}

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
            format!(
                "[harness.copilot.env]\nCOPILOT_PROVIDER_BASE_URL = \"{url}/v1\"\nCOPILOT_PROVIDER_WIRE_API = \"responses\"\nCOPILOT_MODEL = \"gpt-5.6-sol\"\nCOPILOT_OFFLINE = \"true\"\n"
            )
        }
        _ => String::new(),
    };
    let tables: String =
        clis.iter().map(|c| format!("[harness.{c}]\nenabled = true\n{}{}", if *c == "agy" { "" } else { "login_check = []\n" }, env(c))).collect();
    // By difficulty: two versions of the same line where the maker has them, and different levels of thinking.
    let picks = |cli: &str| -> [&str; 2] {
        match cli {
            "claude" => ["claude-opus-5-5 low", "claude-opus-5-6 xhigh"],
            "codex" => ["gpt-5.5-sol low", "gpt-5.6-sol high"],
            "opencode" => ["mock/mock-1.0 low", "mock/mock-2.0 high"],
            // Without an account it has only the model that its environment names.
            _ => ["gpt-5.6-sol low", "gpt-5.6-sol high"],
        }
    };
    let keys: Vec<(&str, usize, String)> = driven.iter().flat_map(|c| [(*c, 0, format!("{c}easy")), (*c, 1, format!("{c}hard"))]).collect();
    let all: Vec<&str> = keys.iter().map(|(_, _, k)| k.as_str()).collect();
    let tasks: Vec<Value> = keys
        .iter()
        .map(|(c, n, k)| {
            let mut t = task(k, "dev", &[], &[]);
            (t["cli"], t["difficulty"]) = (json!(c), json!(["easy", "hard"][*n]));
            t["brief"] = json!(format!("KEY={k} NODE Make the file, exactly as this test describes it."));
            t
        })
        .chain([task("check", "qa", &all, &[])])
        .collect();
    let mut rules = leader(json!(tasks));
    rules.push(json!({"match":"KEY=check","steps":[pass()]}));
    let thinks = |name: &str| json!({"name":name,"tool_call":true,"reasoning":true,"variants":{"low":{"reasoningEffort":"low"},"high":{"reasoningEffort":"high"}}});
    let w = World::prepare(vec![rules], &format!("official_only = {}\n{tables}", here.is_none()), |d| {
        let h = d.join("home");
        for p in [".codex", ".config/opencode"] {
            std::fs::create_dir_all(h.join(p)).unwrap();
        }
        std::fs::write(h.join(".codex/config.toml"), format!("model = \"mock\"\nmodel_provider = \"mock\"\n[model_providers.mock]\nname = \"mock\"\nbase_url = \"{url}/v1\"\nwire_api = \"responses\"\nrequest_max_retries = 0\nstream_max_retries = 0\n")).unwrap();
        std::fs::write(h.join(".config/opencode/opencode.json"), json!({"model":"mock/mock-1.0","small_model":"mock/mock-1.0","autoupdate":false,"provider":{"mock":{"npm":"@ai-sdk/openai-compatible","name":"mock","options":{"baseURL":format!("{url}/v1"),"apiKey":"x"},"models":{"mock-1.0":thinks("Mock 1.0"),"mock-2.0":thinks("Mock 2.0")}}}}).to_string()).unwrap();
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
    for c in &driven {
        let [easy, hard] = picks(c);
        w.act("cli.models", json!({"name":c,"picks":[format!("easy {easy}"), format!("hard {hard}")]})).unwrap();
    }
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
        let asked: Vec<Value> = read(w.path().join("model.log")).lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        for (cli, n, c) in &keys {
            let runs = World::runs(&s, c);
            let log = runs.last().map(|r| w.act("run.log", json!({"id":r["id"]})).unwrap().to_string()).unwrap_or_default();
            let hidden = !log.contains("PRIVATE") || s["strength"]["reads"] != true;
            let ok =
                hidden && runs.len() == 1 && runs[0]["harness"] == *cli && runs[0]["status"] == "completed" && log.contains(&format!("made-by-{c}"));
            let ok = ok && w.diff(&id).contains(&format!("+made-by-{c}"));
            // Said by the scripted model, and not by one that the program found elsewhere.
            let ok = ok && World::task(&s, c)["report"]["summary"] == format!("Made the file for {c} and looked at it.");
            // What was chosen is what the maker was asked for, in every request of this task.
            let (model, effort) = picks(cli)[*n].split_once(' ').unwrap();
            let model = model.trim_start_matches("mock/");
            let sent: BTreeSet<String> = asked
                .iter()
                .filter(|l| l["key"] == **c && l["reply"][1] != "Untitled")
                .map(|l| format!("{} {}", l["model"], l["effort"]).replace('"', ""))
                .collect();
            println!("{c}: chosen {}; asked for {sent:?}; shown {} {}", picks(cli)[*n], runs[0]["used_model"], runs[0]["used_effort"]);
            let ok = ok && sent.iter().eq([&format!("{model} {effort}")]);
            println!("{c}: {}", if ok { "ok" } else { "FAILED" });
            if !ok {
                println!("{runs:?}\n{}\n{log}\n", World::task(&s, c)["report"]);
                wrong.push(c.as_str());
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

/// Ultracode: Claude Code plans work for helpers of its own. They stay inside the limits of the run, the run goes on
/// until they are done, only the one who has the task hands it in, and stopping the run stops all of them.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "uses the real Claude Code"]
fn helpers_of_claude_keep_to_the_rules() {
    if !wanted("claude") {
        return;
    }
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let url = format!("http://127.0.0.1:{port}");
    let config = format!(
        "official_only = false\n[harness.claude]\nenabled = true\nlogin_check = []\n[harness.claude.env]\nANTHROPIC_BASE_URL = {url:?}\nANTHROPIC_API_KEY = \"none\"\n"
    );
    let one = |key: &str, more: &str| {
        let mut t = task(key, "dev", &[], &[]);
        (t["cli"], t["unchecked"]) = (json!("claude"), json!(true));
        t["brief"] = json!(format!("KEY={key} {more} Have the files made, exactly as this test describes it."));
        t
    };
    let w = World::new(vec![leader(json!([one("quick", "HELPERS"), one("plain", "HELPERS NODE"), one("long", "HELPERS SLOW")]))], &config);
    ready(&w, "claude");
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/mock_model.py");
    let mut model = Command::new("python3").arg(script).arg(port.to_string()).arg(w.path().join("model.log")).spawn().unwrap();
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let id = w.plan();
        for key in ["quick", "long"] {
            w.act("mission.assign", json!({"id":id,"task":key,"cli":"claude","model":"claude-opus-5-6","effort":"high","ultracode":true})).unwrap();
        }
        w.act("mission.approve", json!({"id":id,"version":1})).unwrap();
        let log = |s: &Value, key: &str| {
            World::runs(s, key).last().map(|r| w.act("run.log", json!({"id":r["id"]})).unwrap().to_string()).unwrap_or_default()
        };

        // It ends once, after both helpers.
        let s = w.wait("the helpers", |s| World::task(s, "quick")["status"] == "done" && World::task(s, "plain")["status"] == "done");
        let (runs, said) = (World::runs(&s, "quick"), log(&s, "quick"));
        assert_eq!((runs.len(), runs[0]["ultracode"].clone(), runs[0]["used_effort"].clone()), (1, json!(true), json!("high")), "{said}");
        assert!(said.contains("Workflow") && said.contains("made-by-ann") | said.contains("trợ lý con"), "{said}");
        assert_eq!(World::task(&s, "quick")["report"]["summary"], "The helpers made the files for quick.", "{said}");
        let diff = w.diff(&id);
        assert!(diff.contains("+made-by-ann") && diff.contains("+made-by-bob"), "{diff}");
        assert!(!diff.contains("outside"));
        let asked: Vec<Value> = read(w.path().join("model.log")).lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        let heard = asked.iter().filter(|l| l["helper"] == "ann" || l["helper"] == "bob").collect::<Vec<_>>();
        println!("{} requests of helpers, tools {}", heard.len(), heard[0]["tools"]);
        assert!(heard.iter().all(|l| l["private"] == false), "a helper read what is private");
        // Without ultracode there is no such tool.
        assert!(
            asked.iter().any(|l| l["key"] == "plain")
                && asked.iter().filter(|l| l["key"] == "plain").all(|l| !l["tools"].to_string().contains("Workflow"))
        );

        // Stopping the run stops what its helpers do.
        let sleeping = || String::from_utf8_lossy(&Command::new("pgrep").args(["-f", "sleep 97"]).output().unwrap().stdout).lines().count();
        let begun = Instant::now();
        while sleeping() == 0 {
            assert!(begun.elapsed() < Duration::from_secs(30), "{}", log(&w.get("/api/state"), "long"));
            std::thread::sleep(Duration::from_millis(100));
        }
        let s = w.get("/api/state");
        assert_eq!(World::runs(&s, "long")[0]["status"], "running", "not over while a helper works");
        w.act("mission.cancel", json!({"id":id})).unwrap();
        let begun = Instant::now();
        while sleeping() > 0 {
            assert!(begun.elapsed() < Duration::from_secs(15), "a helper goes on");
            std::thread::sleep(Duration::from_millis(100));
        }
        println!("stopped after {:?}", begun.elapsed());
        w.wait("the end", |s| World::runs(s, "long")[0]["status"] == "cancelled");
    }));
    let _ = model.kill();
    let _ = model.wait();
    if let Err(e) = r {
        read(w.path().join("model.log")).lines().take(40).for_each(|l| println!("{}", l.chars().take(600).collect::<String>()));
        std::panic::resume_unwind(e);
    }
}

/// OpenCode works with several accounts at once: free models without any, a subscription, and money by use. Each may be
/// used up while the others go on, and signing in to its Console leaves no token unencrypted on the disk.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "uses the real OpenCode, and the internet for its list of models"]
fn the_accounts_of_opencode() {
    if !wanted("opencode") {
        return;
    }
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let url = format!("http://127.0.0.1:{port}");
    let one = |key: &str, level: &str| {
        let mut t = task(key, "dev", &[], &[]);
        (t["cli"], t["difficulty"], t["unchecked"]) = (json!("opencode"), json!(level), json!(true));
        t["brief"] = json!(format!("KEY={key} NODE Make the file, exactly as this test describes it."));
        t
    };
    let rules = leader(json!([one("free", "easy"), one("go", "normal"), one("zen", "hard"), one("own", "hardest")]));
    let config = format!(
        "official_only = false\n[harness.opencode]\nenabled = true\nmax_parallel = 4\n[harness.opencode.env]\nOPENCODE_GO_USAGE_URL = \"{url}/usage\"\n"
    );
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/mock_model.py");
    let log = tempfile::NamedTempFile::new().unwrap();
    let mut model = Command::new("python3").arg(script).arg(port.to_string()).arg(log.path()).spawn().unwrap();
    std::thread::sleep(Duration::from_millis(500));
    let w = World::prepare(vec![rules], &config, |d| {
        let h = d.join("home");
        for p in [".local/share/opencode", ".config/opencode"] {
            std::fs::create_dir_all(h.join(p)).unwrap();
        }
        let at = |p: &str| json!({"options":{"baseURL":format!("{url}/{p}/v1")}});
        // A list from earlier, without any of these models. Nobody may be misled by it.
        std::fs::create_dir_all(h.join(".cache/opencode")).unwrap();
        std::fs::write(
            h.join(".cache/opencode/models.json"),
            json!({"opencode":{"id":"opencode","name":"OpenCode","env":["OPENCODE_API_KEY"],"npm":"@ai-sdk/openai-compatible","models":{}}})
                .to_string(),
        )
        .unwrap();
        let own = json!({"npm":"@ai-sdk/openai-compatible","name":"mock","options":{"baseURL":format!("{url}/v1"),"apiKey":"x"},"models":{"mock-1.0":{"name":"Mock 1.0","tool_call":true}}});
        std::fs::write(
            h.join(".config/opencode/opencode.json"),
            json!({"autoupdate":false,"provider":{"opencode":at("empty-purse"),"opencode-go":at("empty-plan"),"mock":own}}).to_string(),
        )
        .unwrap();
        std::fs::write(
            h.join(".local/share/opencode/auth.json"),
            json!({"opencode":{"type":"api","key":"zen-key"},"opencode-go":{"type":"api","key":"go-key"}}).to_string(),
        )
        .unwrap();
    });
    let of = |s: &Value| s["harness"].as_array().unwrap().iter().find(|h| h["name"] == "opencode").cloned().unwrap_or(Value::Null);
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ready(&w, "opencode");
        let s = w.wait("OpenCode", |s| of(s)["status"] == "ok" && of(s)["windows"].as_array().is_some_and(|l| l.len() == 3));
        let h = of(&s);
        println!("{} {} {}", h["version"], h["account"], h["windows"]);
        assert!(h["account"].to_string().contains("OpenCode Zen, OpenCode Go"));
        let of_kind = |kind: &str| -> String {
            let all = h["models"].as_array().unwrap().iter().filter(|m| m["pays"] == kind);
            println!("{kind}: {} models {:?}", all.clone().count(), all.clone().take(4).map(|m| m["id"].clone()).collect::<Vec<_>>());
            all.map(|m| m["id"].as_str().unwrap().to_string()).next().unwrap_or_else(|| panic!("no {kind} model: {}", h["models"]))
        };
        let (free, plan, paid) = (of_kind("free"), of_kind("plan"), of_kind("paid"));
        w.act(
            "cli.models",
            json!({"name":"opencode","picks":[format!("easy {free}"), format!("normal {plan}"), format!("hard {paid}"), "hardest mock/mock-1.0"]}),
        )
        .unwrap();
        let id = w.plan();
        w.act("mission.approve", json!({"id":id,"version":1})).unwrap();
        // Every task gets done, by the one model that still has something to pay with. OpenCode tries an empty account
        // for half a minute before it says so, and one task meets two of them.
        let s = w.wait_long("the tasks", 240, |s| ["free", "go", "zen", "own"].iter().all(|k| World::task(s, k)["status"] == "done"));
        for k in ["free", "go", "zen", "own"] {
            let runs = World::runs(&s, k);
            println!("{k}: {:?}", runs.iter().map(|r| format!("{} {}", r["used_model"], r["status"])).collect::<Vec<_>>());
            assert_eq!(World::task(&s, k)["attempts"], 0, "an empty purse is not the agent's failure");
            assert_eq!(runs.last().unwrap()["used_model"], "mock/mock-1.0");
        }
        for (k, chosen) in [("free", &free), ("go", &plan), ("zen", &paid)] {
            assert_eq!(World::runs(&s, k)[0]["used_model"], **chosen, "the newest list is what everybody works with");
        }
        let h = of(&s);
        println!("{} empty: {}", h["status"], h["empty"]);
        assert_eq!(h["status"], "ok");
        let empty: BTreeSet<&str> = h["empty"].as_array().unwrap().iter().map(|e| e["purse"].as_str().unwrap()).collect();
        assert!(!empty.is_empty() && empty.iter().all(|p| ["free", "opencode-go/", "opencode/"].contains(p)), "{empty:?}");
        // Nothing was asked of a model that nobody chose, such as for a title.
        let asked: BTreeSet<String> = read(log.path())
            .lines()
            .map(|l| serde_json::from_str::<Value>(l).unwrap())
            .filter(|l| l["key"] != Value::Null)
            .map(|l| l["model"].as_str().unwrap_or("").into())
            .collect();
        println!("asked for {asked:?}");
        let chosen = [&free, &plan, &paid, "mock/mock-1.0"].map(|m| m.split_once('/').unwrap().1.to_string());
        assert!(asked.iter().all(|m| chosen.contains(m)), "{asked:?}");
        w.act("cli.retry", json!({"name":"opencode"})).unwrap();
        assert_eq!(of(&w.get("/api/state"))["empty"], json!([]));
    }));
    let _ = model.kill();
    let _ = model.wait();
    if let Err(e) = r {
        println!("{}\n{}", read(log.path()).lines().map(|l| l.chars().take(300).collect::<String>() + "\n").collect::<String>(), w.log());
        std::panic::resume_unwind(e);
    }
}
