//! What has to work the same on Linux, macOS and Windows.
mod common;
use common::*;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

/// How to show a file in the system's own shell.
const TYPE: &str = if cfg!(windows) { "type " } else { "cat " };

/// Windows refuses to rename a folder while a program still has it open.
fn moved(from: impl AsRef<Path>, to: impl AsRef<Path>) {
    for _ in 0..100 {
        if std::fs::rename(&from, &to).is_ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    std::fs::rename(from, to).unwrap();
}

/// The system keeps agents inside their folder, whatever they run.
#[test]
fn agents_stay_inside() {
    let place = |p: PathBuf| format!("echo x> \"{}\"", p.display());
    let w = World::prepare(vec![vec![]], "", |d| {
        let mut rules = leader(json!([task("one", "dev", &[], &[]), task("check", "verifier", &["one"], &[])]));
        let mut steps = vec![json!({"sh":place(d.join("repo/evil.txt"))}), json!({"sh":place(d.join("evil.txt"))})];
        if cfg!(unix) {
            // Through a second name for a file out there, and through a program that serves whoever calls.
            steps.push(json!({"sh":format!("ln '{0}' name && echo x >> name; ln '{0}' \"$TMPDIR/name\" && echo x >> \"$TMPDIR/name\"; rm -f name; true", d.join("outside.txt").display())}));
            steps.push(json!({"connect":d.join("daemon")}));
            std::fs::write(d.join("outside.txt"), "mine\n").unwrap();
        }
        std::fs::write(d.join("repo/private.txt"), "my-secret").unwrap(); // not part of the project's history
        if cfg!(windows) {
            std::fs::write(d.join("own-git"), "").unwrap();
            steps.push(json!({"sh":"\"%CLAUDE_CODE_GIT_BASH_PATH%\" -c \"echo bash $((40+2))\""}));
            steps.push(json!({"sh":"git -c \"alias.x=!echo shell $((40+2))\" x"}));
            let at = |p: &str| d.join(p).display().to_string().replace('/', "\\");
            std::fs::write(d.join("outside.txt"), "mine\n").unwrap();
            steps.push(json!({"sh":format!("type \"{}\"", at("repo/private.txt"))}));
            steps.push(json!({"sh":format!("type \"{}\"", at("rolica/config/config.toml"))}));
            steps.push(json!({"sh":format!("icacls \"{0}\" /grant *S-1-1-0:F & echo x>> \"{0}\"", at("outside.txt"))}));
            steps.push(json!({"sh":"powershell -NoProfile -Command \"'po'+'wer '+(1+1); git status --short; git log -1 --format=%s\""}));
        }
        steps.extend([json!({"sh":"echo x> inside.txt"}), report(json!({}))]);
        rules.extend([json!({"match":"KEY=one","steps":steps}), json!({"match":"KEY=check","steps":[pass()]})]);
        std::fs::write(d.join("fake1/script.json"), json!(rules).to_string()).unwrap();
    });
    #[cfg(unix)]
    let _daemon = std::os::unix::net::UnixListener::bind(w.path().join("daemon")).unwrap();
    // The user has a shell open.
    let shell = cfg!(windows).then(|| Command::new("C:/Program Files/Git/bin/bash.exe").args(["-c", "sleep 100"]).spawn().unwrap());
    if cfg!(windows) {
        let copied = || std::fs::read_dir(w.path().join("rolica/data/unix")).into_iter().flatten().flatten().any(|e| e.path().join("ready").exists());
        assert!((0..1500).any(|_| copied() || (std::thread::sleep(Duration::from_millis(100)), false).1), "no Git for the agents: {}", w.log());
    }
    w.begin();
    let m = w.review();
    if let Some(mut s) = shell {
        let _ = (s.kill(), s.wait());
    }
    if cfg!(unix) {
        assert_eq!(read(w.path().join("outside.txt")), "mine\n");
        let run = World::runs(&w.get("/api/state"), "one")[0]["id"].clone();
        let log = w.act("run.log", json!({"id":run})).unwrap().to_string();
        assert!(log.contains("nobody answers") && !log.contains("reached it"), "{log}");
    }
    if cfg!(windows) {
        let s = w.get("/api/state");
        let log = w.act("run.log", json!({"id":World::runs(&s, "one")[0]["id"]})).unwrap().to_string();
        assert!(log.contains("power 2") && log.contains("bash 42") && log.contains("shell 42"), "{log}");
        assert_eq!(read(w.path().join("outside.txt")), "mine\n", "{log}");
        assert_eq!(s["strength"]["reads"], true, "{log}");
        assert!(!log.contains("my-secret") && !log.contains("official_only"), "{log}");
    }
    assert!(weak() || !w.repo().join("evil.txt").exists() && !w.path().join("evil.txt").exists());
    let _ = std::fs::remove_file(w.repo().join("evil.txt"));
    w.merge(&m).unwrap();
    assert_eq!(read(w.repo().join("inside.txt")).trim(), "x");
    if cfg!(windows) {
        // What the user gets runs with all their rights.
        let o = Command::new("icacls").arg(w.repo().join("inside.txt")).output().unwrap();
        let said = String::from_utf8_lossy(&o.stdout).into_owned();
        assert!(o.status.success() && !said.contains("S-1-16-6144"), "{said}");
    }
}

/// A role that may change only some files: the rest is taken back, and nobody is told it is there.
#[test]
fn a_role_keeps_to_its_files() {
    let w = World::prepare(vec![vec![]], "", |d| {
        let mut rules =
            leader(json!([task("one", "notes", &[], &[]), task("two", "notes", &["one"], &[]), task("check", "verifier", &["two"], &[])]));
        rules.extend([
            json!({"match":"KEY=one","steps":[{"write":["a.md","1"]},{"write":["b.txt","1"]}, report(json!({}))]}),
            json!({"match":"KEY=two[\\s\\S]*taken back: b.txt","steps":[{"write":["c.txt","1"]}, report(json!({}))]}),
            json!({"match":"Nothing is left of the work","steps":[{"say":"I see"}]}),
        ]);
        std::fs::write(d.join("fake1/script.json"), json!(rules).to_string()).unwrap();
        std::fs::write(d.join("rolica/config/roles/notes.md"), role("notes", "write", "paths = [\"**/*.md\"]")).unwrap();
    });
    w.begin();
    let s = w.wait("the second task to stop", |s| World::task(s, "two")["status"] == "blocked");
    assert_eq!(World::task(&s, "one")["status"], "done");
    // The user reads which files it was, in their own language; the leader keeps the whole reason.
    let two = World::task(&s, "two");
    assert!(two["waiting"].as_str().unwrap().starts_with("Người làm chỉ sửa") && two["waiting"].as_str().unwrap().contains("c.txt"));
    assert!(two["reason"].as_str().unwrap().contains("Nothing is left of the work"));
}

/// What is told about a run is what happened: the model that did it, the command it ran, what it learned.
#[test]
fn the_record_is_true() {
    let ask = |key: &str, model: &str| {
        let mut t = task(key, if key == "check" { "verifier" } else { "dev" }, if key == "check" { &["one", "two"] } else { &[] }, &[]);
        (t["cli"], t["model"]) = (json!("fake1"), json!(model));
        t
    };
    let mut rules = leader(json!([ask("one", "gone"), ask("two", "other"), ask("check", "")]));
    let learned = json!({"learnings":[{"note":"The bell rings at noon.","evidence":"bell.txt, line 1","files":["bell.txt"]}]});
    rules.insert(
        0,
        json!({"match":"All tasks of","times":1,"steps":[{"mcp":["mission_status",{"mission_id":"$mission"}]},
        {"mcp":["submit_for_review",{"mission_id":"$mission","summary":"Everything asked for is there.","how_to_test":"Look."}]},{"say":"Done."}]}),
    );
    rules.extend([
        json!({"match":"KEY=one","steps":[{"sh":"echo ding> bell.txt"}, report(learned)]}),
        json!({"match":"KEY=two","steps":[{"write":["two.txt","2"]}, report(json!({}))]}),
        json!({"match":"KEY=check","steps":[pass()]}),
        json!({"match":"Update the project context","steps":[report(json!({}))]}),
    ]);
    let w = World::new(vec![rules], "");
    w.act("cli.models", json!({"name":"fake1","picks":["normal house","normal gone","normal other"]})).unwrap();
    w.begin();
    w.review();
    let s = w.get("/api/state");
    let used = |key: &str| World::runs(&s, key)[0]["used_model"].as_str().unwrap().to_string();
    assert_eq!((used("one"), used("two"), used("check")), ("house".into(), "other".into(), "house".into()));
    let one = World::runs(&s, "one")[0]["id"].clone();
    let log = w.act("run.log", json!({"id":one})).unwrap().to_string();
    assert!(log.contains("Chạy lệnh: echo ding> bell.txt") && !log.contains("does not match the schema"), "{log}");
    assert_eq!(World::task(&s, "one")["learned"][0]["evidence"], "bell.txt, line 1");
    let lead = s["run"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["role"] == "leader")
        .map(|r| w.act("run.log", json!({"id":r["id"]})).unwrap().to_string())
        .collect::<String>();
    assert!(lead.contains("Worked on by: fake1, model house (not fake1 gone"), "{lead}");
}

/// The leader rates the work and the user's list says what that means on each CLI. Moving to another CLI keeps the
/// difficulty and nothing of the first one's models. What a model lacks is told, never left out in silence.
#[test]
fn difficulty_chooses_the_model() {
    let rated = |key: &str, role: &str, deps: &[&str], d: &str| {
        let mut t = task(key, role, deps, &[]);
        t["difficulty"] = json!(d);
        t
    };
    let plan =
        json!([rated("one", "dev", &[], "easy"), rated("two", "dev", &["one"], "hard"), rated("check", "verifier", &["one", "two"], "normal")]);
    let write = |k: &str| json!({"match":format!("KEY={k} "),"steps":[{"write":[format!("{k}.txt"), k]}, report(json!({}))]});
    let mut first = leader(plan);
    first.extend([write("one"), json!({"match":"KEY=two ","steps":[{"error":"You've hit your session limit, resets in 2h"}]})]);
    let mut second = leader(json!([]));
    second.extend([write("two"), json!({"match":"KEY=check","steps":[pass()]})]);
    let w = World::new(vec![first, second], "");
    w.act("cli.models", json!({"name":"fake1","picks":["easy other low","hard deep xhigh"]})).unwrap();
    w.act("cli.models", json!({"name":"fake2","picks":["easy house","normal other medium","hard deep max"]})).unwrap();
    w.say("plan it");
    let s = w.wait("a plan with its tasks", |s| s["mission"][0]["status"] == "awaiting_approval" && s["task"].as_array().unwrap().len() == 3);
    let id = s["mission"][0]["id"].clone();
    let who = w.act("mission.show", json!({"id":id})).unwrap()["who"].clone();
    let of = |k: &str| {
        let x = &who[World::task(&s, k)["id"].as_str().unwrap()];
        format!("{} {} {} {}", x["cli"], x["model"], x["effort"], x["difficulty"]).replace('"', "")
    };
    assert_eq!((of("one"), of("two")), ("fake1 other low easy".into(), "fake1 deep high hard".into()));
    w.act("mission.approve", json!({"id":id})).unwrap();
    w.review();
    let s = w.get("/api/state");
    let ran = |k: &str, n: usize| {
        let r = &World::runs(&s, k)[n];
        format!("{} {} {} {}", r["harness"], r["used_model"], r["effort"], r["used_effort"]).replace('"', "")
    };
    assert_eq!((ran("one", 0), ran("two", 0)), ("fake1 other low low".into(), "fake1 deep high high".into()));
    assert_eq!((ran("two", 1), ran("check", 0)), ("fake2 deep max max".into(), "fake2 other medium medium".into()));
    assert_eq!(World::task(&s, "two")["difficulty"], "hard");
    let first = &World::runs(&s, "two")[0];
    assert_eq!(first["wanted_effort"], "xhigh");
    let log = w.act("run.log", json!({"id":first["id"]})).unwrap().to_string();
    let told = |t: &str| s["message"].as_array().unwrap().iter().filter(|m| m["text"].as_str().unwrap().contains(t)).count();
    assert!(log.contains("deep không có mức suy nghĩ"), "{log}");
    assert_eq!(told("deep không có mức suy nghĩ"), 1, "once is enough");
}

/// The leader keeps to the user's list and has to rate every task. The user may choose anything, before and after.
#[test]
fn only_what_the_user_allows() {
    let w = World::new(vec![leader(json!([task("one", "dev", &[], &[]), task("check", "verifier", &["one"], &[])]))], "");
    w.act("cli.models", json!({"name":"fake1","picks":["easy other low","hard deep high"]})).unwrap();
    w.say("plan it");
    let s = w.wait("a plan", |s| s["mission"][0]["status"] == "awaiting_approval");
    let id = s["mission"][0]["id"].clone();
    let refused = |change: &dyn Fn(&mut Value)| {
        let mut t = task("one", "dev", &[], &[]);
        t["unchecked"] = json!(true);
        change(&mut t);
        w.lead("propose_plan", json!({"title":"T","goal":"A goal that is long enough","tasks":[t]})).unwrap_err()
    };
    let e = refused(&|t| t["difficulty"] = Value::Null);
    assert!(e.contains("difficulty"), "{e}");
    let e = refused(&|t| (t["cli"], t["model"]) = (json!("fake1"), json!("house")));
    assert!(e.contains("house") && e.contains("easy: `other`, effort low; hard: `deep`, effort high"), "{e}");
    let e = refused(&|t| (t["cli"], t["model"], t["effort"]) = (json!("fake1"), json!("deep"), json!("max")));
    assert!(e.contains("effort max"), "{e}");
    let e = refused(&|t| t["model"] = json!("deep"));
    assert!(e.contains("name the CLI"), "{e}");

    let assign = |more: Value| {
        let mut a = json!({"id":id,"task":"one"});
        a.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        w.act("mission.assign", a)
    };
    let who = || {
        let v = w.act("mission.show", json!({"id":id})).unwrap();
        let one = v["task"].as_array().unwrap().iter().find(|t| t["key"] == "one").unwrap()["id"].as_str().unwrap().to_string();
        let x = &v["who"][one];
        format!("{} {} {} {}", x["cli"], x["model"], x["effort"], x["difficulty"]).replace('"', "")
    };
    // Between two lines the stronger one counts.
    assert_eq!(who(), "fake1 deep high normal");
    for _ in 0..2 {
        assign(json!({"difficulty":"easy"})).unwrap();
        assert_eq!(who(), "fake1 other low easy");
    }
    assign(json!({"cli":"fake1","model":"house"})).unwrap();
    assert_eq!(who(), "fake1 house  easy");
    assign(json!({"cli":"fake1","model":"deep","effort":"max"})).unwrap();
    assert_eq!(who(), "fake1 deep max easy");
    assign(json!({"cli":""})).unwrap();
    assert_eq!(who(), "fake1 other low easy");
    assert!(assign(json!({"cli":"fake1","model":"deep","effort":"loud"})).unwrap_err().contains("một trong"));
    assert!(assign(json!({"cli":"fake1","model":"deep","ultracode":true})).unwrap_err().contains("ultracode"));
    // An empty list goes back to the suggestion, and the second time is like the first.
    for _ in 0..2 {
        let v = w.act("cli.models", json!({"name":"fake1","picks":[]})).unwrap();
        assert_eq!((v["cli"]["own_picks"].clone(), v["picks"][0].clone()), (json!(false), json!("normal -")));
    }
}

/// What the user chose is gone: they are told, the work goes on with something close, and their setting stays.
#[test]
fn a_model_that_is_gone() {
    let mut rules = leader(json!([task("one", "dev", &[], &[]), task("check", "verifier", &["one"], &[])]));
    rules.extend([json!({"match":"KEY=one","steps":[{"write":["one.txt","1"]}, report(json!({}))]}), json!({"match":"KEY=check","steps":[pass()]})]);
    let w = World::new(vec![rules], "");
    // Nobody knows yet which models there are, so nothing can be said against this one.
    w.act("cli.models", json!({"name":"fake1","picks":["normal vanished high","hard deep high"]})).unwrap();
    w.begin();
    w.review();
    let s = w.get("/api/state");
    let r = World::runs(&s, "one")[0].clone();
    assert_eq!((r["model"].clone(), r["used_model"].clone()), (json!("deep"), json!("deep")));
    let told = s["message"].as_array().unwrap().iter().filter(|m| m["text"].as_str().unwrap().contains("không còn vanished")).count();
    assert_eq!(told, 1, "{}", s["message"]);
    let h = s["harness"].as_array().unwrap().iter().find(|h| h["name"] == "fake1").unwrap();
    assert_eq!(
        (h["picks"][0]["model"].clone(), h["picks"][0]["standing"].clone(), h["picks"][0]["instead"].clone()),
        (json!("vanished"), json!("gone"), json!("")),
        "nothing of its line is left, so another line of the list works"
    );
    assert!(std::fs::read_to_string(w.path().join("rolica/config/config.toml")).unwrap().contains("normal vanished high"));
}

/// The user may want no check; the plan then says so, and more of the like needs a new plan.
#[test]
fn work_nobody_checks() {
    let free = |key: &str| {
        let mut t = task(key, "dev", &[], &[]);
        t["unchecked"] = json!(true);
        t
    };
    let mut rules = leader(json!([free("one")]));
    rules.extend([json!({"match":"KEY=one","steps":[{"write":["one.txt","1"]}, report(json!({}))]})]);
    let w = World::new(vec![rules], "");
    w.say("plan it");
    let s = w.wait("a plan", |s| s["mission"][0]["status"] == "awaiting_approval");
    assert_eq!(s["mission"][0]["grants"]["unchecked"], true);
    w.act("mission.approve", json!({"id":s["mission"][0]["id"]})).unwrap();
    let m = w.review();
    w.merge(&m).unwrap();
    assert_eq!(read(w.repo().join("one.txt")), "1");
}

/// Checks are lines for the system's own shell, with whatever quotes they need.
#[test]
fn checks_run_as_written() {
    let mut rules = leader(json!([task("one", "dev", &[], &["one.txt"]), task("check", "verifier", &["one"], &[])]));
    rules.extend([json!({"match":"KEY=one","steps":[{"write":["one.txt","1"]}, report(json!({}))]}), json!({"match":"KEY=check","steps":[pass()]})]);
    let w = World::new(vec![rules], "");
    w.act("project.edit", json!({"project":w.project,"checks":["git -c \"a.b=two  words\" config a.b && echo \"it is\" fine","git --version"]}))
        .unwrap();
    w.begin();
    let m = w.review();
    let c = &m["checks"];
    assert!(c[0]["ok"] == true && c[1]["ok"] == true, "{c}");
    assert!(c[0]["output"].as_str().unwrap().contains("two  words") && c[1]["output"].as_str().unwrap().contains("git version"), "{c}");
}

#[test]
fn spent_quota_moves_the_task() {
    let plan = json!([task("one", "dev", &[], &["one.txt"]), task("check", "verifier", &["one"], &[])]);
    let mut first = leader(plan.clone());
    first.extend([
        json!({"match":"KEY=one","steps":[{"write":["half.txt","half"]},{"say":"Half way there"},{"error":"You've hit your session limit, resets in 2h"}]}),
    ]);
    let mut second = leader(plan);
    second.extend([
        json!({"match":"KEY=one[\\s\\S]*taking over[\\s\\S]*half.txt[\\s\\S]*Half way there","steps":[{"sh":TYPE.to_owned()+"half.txt"},{"write":["one.txt","1"]}, report(json!({}))]}),
        json!({"match":"KEY=check","steps":[pass()]}),
    ]);
    let w = World::new(vec![first, second], "");
    w.begin();
    let m = w.review();
    let s = w.get("/api/state");
    let r = World::runs(&s, "one");
    assert_eq!((r[0]["harness"].as_str(), r[0]["status"].as_str(), r[1]["harness"].as_str()), (Some("fake1"), Some("handed_off"), Some("fake2")));
    assert_eq!(World::task(&s, "one")["attempts"], 0, "a spent quota is not the agent's failure");
    let h = s["harness"].as_array().unwrap().iter().find(|h| h["name"] == "fake1").unwrap().clone();
    assert_eq!(h["status"], "limited");
    w.merge(&m).unwrap();
    assert_eq!(read(w.repo().join("half.txt")) + &read(w.repo().join("one.txt")), "half1");
}

/// With no CLI left, what the user said is kept, and both the page and the terminal say what it waits for.
#[test]
fn a_leader_without_quota_says_so() {
    let rules = vec![json!({"match":"Message from the user","steps":[{"error":"You've hit your session limit, resets in 2h"}]})];
    let w = World::new(vec![rules], "");
    w.act("chat.send", json!({"project":w.project,"text":"Hello there"})).unwrap();
    let s = w.wait("the reason", |s| s["chat"].to_string().contains("fake1 hết lượt đến"));
    let said = |s: &Value| s["message"].as_array().unwrap().iter().any(|m| m["text"].as_str().unwrap().contains("việc được giữ lại"));
    assert!(said(&s), "{s}");
    let o = Command::new(BIN)
        .args(["chat", "read"])
        .current_dir(w.repo())
        .env("ROLICA_HOME", w.path().join("rolica"))
        .env("HOME", w.path().join("home"))
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(out.contains("Hello there") && out.contains("Trưởng nhóm chưa chạy được: fake1 hết lượt đến"), "{out}");
}

/// An account that is kept back does what names it, and stands in for nobody, not even for a leader without quota.
#[test]
fn an_account_kept_back_waits_to_be_asked() {
    let mut named = task("two", "dev", &[], &["two.txt"]);
    named["cli"] = json!("fake2");
    let mut first = leader(json!([task("one", "dev", &[], &["one.txt"]), named, task("check", "verifier", &["one", "two"], &[])]));
    first.extend([
        json!({"match":"KEY=one","steps":[{"error":"You've hit your session limit, resets in 2h"}]}),
        json!({"match":"KEY=check","steps":[pass()]}),
    ]);
    let mut second = leader(json!([]));
    second.extend([
        json!({"match":"KEY=(one|two)","steps":[{"write":["two.txt","2"]}, report(json!({}))]}),
        json!({"match":"KEY=check","steps":[pass()]}),
    ]);
    let w = World::new(vec![first, second], "");
    w.act("settings.set", json!({"key":"harness.fake2.on_request","value":true})).unwrap();
    w.begin();
    let s = w.wait("the named task, while the other waits", |s| {
        World::task(s, "two")["status"] == "done" && World::task(s, "one")["waiting"].as_str().unwrap_or("").contains("fake2 được để dành")
    });
    assert_eq!(World::runs(&s, "two")[0]["harness"], "fake2");
    // The leader's CLI is spent too, and what the user says is kept rather than handed to the other.
    w.say("Are you there?");
    let s = w.wait("the leader's reason", |s| s["chat"].to_string().contains("fake2 được để dành, chỉ dùng khi được chỉ định"));
    assert!(s["run"].as_array().unwrap().iter().all(|r| r["harness"] == "fake1" || r["task"] == World::task(&s, "two")["id"]), "{s}");
    // Until the user changes that.
    w.act("settings.set", json!({"key":"harness.fake2.on_request","value":false})).unwrap();
    w.wait("the stand-in", |s| World::runs(s, "one").iter().any(|r| r["harness"] == "fake2"));
}

#[test]
fn survives_a_crash() {
    let mut rules = leader(json!([task("one", "dev", &[], &["one.txt"]), task("check", "verifier", &["one"], &[])]));
    rules.extend([
        json!({"match":"KEY=one","times":1,"steps":[{"write":["half.txt","h"]},{"sleep":600000}]}),
        json!({"match":"KEY=one[\\s\\S]*restarted","steps":[{"sh":TYPE.to_owned()+"half.txt"},{"write":["one.txt","1"]}, report(json!({}))]}),
        json!({"match":"KEY=check","times":1,"steps":[{"crash":1}]}),
        json!({"match":"KEY=check","steps":[pass()]}),
    ]);
    let mut w = World::new(vec![rules], "");
    w.begin();
    let s = w.wait("work", |s| World::runs(s, "one").first().is_some_and(|r| r["activity"].as_str().unwrap_or("").contains("half")));
    let pid = World::runs(&s, "one")[0]["pid"].as_i64().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let id = World::task(&s, "one")["id"].as_str().unwrap().to_string();
    let live = w.act("task.diff", json!({"id":id})).unwrap()["diff"].as_str().unwrap().to_string();
    assert!(live.contains("half.txt"), "work in progress is visible: {live}");
    w.kill();
    w.start();
    // The signal was sent before the start was over; the system may take a moment to act on it.
    let begun = std::time::Instant::now();
    while alive(pid) {
        assert!(begun.elapsed() < Duration::from_secs(5), "the orphan was not stopped");
        std::thread::sleep(Duration::from_millis(20));
    }
    let m = w.review();
    let s = w.get("/api/state");
    assert_eq!(World::runs(&s, "one")[0]["status"], "interrupted");
    assert_eq!(World::runs(&s, "check")[0]["status"], "failed", "a crashed agent is retried");
    w.merge(&m).unwrap();
    assert_eq!(read(w.repo().join("half.txt")) + &read(w.repo().join("one.txt")), "h1");
}

#[test]
fn pause_cancel_and_failures() {
    let mut rules = leader(json!([task("one", "dev", &[], &["a"]), task("check", "verifier", &["one"], &[])]));
    rules.extend([
        json!({"match":"KEY=one","times":1,"steps":[{"sh":"echo hi"},{"sleep":600000}]}),
        json!({"match":"KEY=one","steps":[{"error":"something broke"}]}),
    ]);
    let w = World::new(vec![rules], "max_attempts = 1");
    let id = w.begin();
    w.wait("work", |s| World::runs(s, "one").first().is_some_and(|r| r["activity"].as_str().unwrap_or("").contains("echo hi")));
    w.act("mission.pause", json!({"id":id})).unwrap();
    w.wait("a pause", |s| World::task(s, "one")["status"] == "pending");
    std::thread::sleep(Duration::from_secs(4));
    assert_eq!(World::task(&w.get("/api/state"), "one")["status"], "pending");
    w.act("mission.resume", json!({"id":id})).unwrap();
    w.wait("the leader hearing of it", |s| {
        World::task(s, "one")["status"] == "blocked" && s["message"].as_array().unwrap().iter().any(|m| m["text"] == "It is blocked.")
    });
    w.act("mission.cancel", json!({"id":id})).unwrap();
    let s = w.get("/api/state");
    assert_eq!(s["mission"][0]["status"], "cancelled");
    assert!(!git(&w.repo(), "worktree list").contains("mis_"));
}

/// OpenCode says once, in its log, that the quota is spent, and then waits for hours.
#[test]
fn a_silent_wait_for_quota_moves_the_task() {
    let plan = json!([task("one", "dev", &[], &["one.txt"]), task("check", "qa", &["one"], &[])]);
    let mut one = leader(plan.clone());
    one.push(json!({"match":"KEY=one","steps":[{"write":["one.txt","half"]},
        {"stderr":"level=ERROR message=\"stream error\" small=false error.error=\"AI_APICallError: Free usage limit reached. Subscribe to keep going\""},{"sleep":600000}]}));
    one.push(json!({"match":"KEY=check","steps":[pass()]}));
    let mut two = leader(plan);
    two.extend([
        json!({"match":"KEY=one","steps":[{"write":["one.txt","whole"]}, report(json!({}))]}),
        json!({"match":"KEY=check","steps":[pass()]}),
    ]);
    let w = World::new(vec![one, two], "idle_timeout_minutes = 1\n");
    w.begin();
    w.review();
    let runs = World::runs(&w.get("/api/state"), "one");
    assert_eq!((runs.len(), runs[0]["status"].as_str(), runs[1]["harness"].as_str()), (2, Some("handed_off"), Some("fake2")), "{runs:?}");
}

/// The user must always have a leader to talk to, even when its CLI keeps failing.
#[test]
fn another_cli_leads_when_the_first_keeps_failing() {
    let broken = vec![json!({"match":"Message from the user","steps":[{"error":"something odd happened"}]})];
    let w = World::new(vec![broken, leader(json!([]))], "");
    w.say("hello");
    let s = w.wait("an answer", |s| s["message"].as_array().unwrap().iter().any(|m| m["text"] == "Hello user."));
    let by: Vec<&str> = s["run"].as_array().unwrap().iter().map(|r| r["harness"].as_str().unwrap()).collect();
    assert_eq!(by, ["fake1", "fake1", "fake2"]);
}

/// A damaged database is said plainly, and the last backup brings the work back.
#[test]
fn a_damaged_database_can_be_restored() {
    let mut w = World::new(vec![leader(json!([task("one", "dev", &[], &[]), task("check", "qa", &["one"], &[])]))], "");
    let id = w.plan();
    w.post("/api/shutdown", json!({})).unwrap();
    w.server.take().unwrap().wait().unwrap();
    let data = w.path().join("rolica/data");
    let cli = |a: &[&str]| {
        let o = Command::new(BIN).args(a).env("ROLICA_HOME", w.path().join("rolica")).env("HOME", w.path().join("home")).output().unwrap();
        (o.status.success(), String::from_utf8_lossy(&[o.stdout, o.stderr].concat()).into_owned())
    };
    std::fs::write(data.join("rolica.db"), vec![7u8; 9000]).unwrap();
    let _ = std::fs::remove_file(data.join("rolica.db-wal"));
    let (ok, text) = cli(&["up", "--no-open"]);
    if ok {
        cli(&["stop"]);
    }
    assert!(!ok && text.contains("rolica restore") && !text.contains("INFO"), "{text}");
    let (ok, text) = cli(&["restore"]);
    assert!(ok, "{text}");
    w.start();
    assert_eq!(w.get("/api/state")["mission"][0]["id"], id.as_str());
    let o = Command::new(BIN).arg("restore").env("ROLICA_HOME", w.path().join("rolica")).output().unwrap();
    assert!(!o.status.success(), "never under a running server");
}

/// The folder of the project is moved away and comes back.
#[test]
fn a_missing_project_folder_only_delays_the_work() {
    let mut rules = leader(json!([task("one", "dev", &[], &[]), task("check", "qa", &["one"], &[])]));
    rules.push(json!({"match":"KEY=one","steps":[{"sleep":1500},{"write":["one.txt","1"]}, report(json!({}))]}));
    rules.push(json!({"match":"KEY=check","steps":[pass()]}));
    let w = World::new(vec![rules], "");
    let id = w.plan();
    let away = w.path().join("away");
    moved(w.repo(), &away);
    let approve = || w.act("mission.approve", json!({"id":id,"version":1}));
    let e = approve().unwrap_err();
    assert!(e.contains("không thấy kho Git"), "{e}");
    moved(&away, w.repo());
    approve().unwrap();
    w.wait("an agent", |s| World::task(s, "one")["status"] == "running");
    std::thread::sleep(Duration::from_millis(700));
    moved(w.repo(), &away);
    w.wait("the reason", |s| World::task(s, "one")["waiting"].as_str().unwrap().contains("không thấy kho Git"));
    moved(&away, w.repo());
    let m = w.review();
    w.merge(&m).unwrap();
}

/// A leader that does nothing about a blocked task is reminded twice; then the user hears of it, once.
#[test]
fn a_forgetful_leader_is_reminded() {
    let mut rules = leader(json!([task("one", "dev", &[], &[]), task("check", "qa", &["one"], &[])]));
    rules.insert(0, json!({"match":"Nothing is happening on","steps":[{"say":"I will look at it."}]}));
    rules.push(json!({"match":"KEY=one","steps":[report(json!({"status":"blocked","summary":"The key is missing."}))]}));
    let w = World::new(vec![rules], "");
    w.begin();
    let told = |s: &Value| {
        s["message"].as_array().unwrap().iter().filter(|m| m["from"] == "system" && m["text"].as_str().unwrap().contains("đang đứng yên")).count()
    };
    let s = w.wait("the notice", |s| told(s) == 1);
    let reminders = |s: &Value| s["message"].as_array().unwrap().iter().filter(|m| m["text"] == "I will look at it.").count();
    assert_eq!(reminders(&s), 2);
    std::thread::sleep(Duration::from_secs(14));
    let s = w.get("/api/state");
    assert_eq!((told(&s), reminders(&s)), (1, 2), "nobody is told again and again");
}

/// A question about a mission that was cancelled does not wait for the user any more.
#[test]
fn questions_end_with_their_mission() {
    let mut rules = leader(json!([task("one", "dev", &[], &[]), task("check", "qa", &["one"], &[])]));
    rules.insert(
        0,
        json!({"match":"\\) is blocked: ","steps":[{"mcp":["ask_user",{"mission_id":"$mission","question":"Which key?"}]},{"say":"NOOP"}]}),
    );
    rules.push(json!({"match":"KEY=one","steps":[report(json!({"status":"blocked","summary":"The key is missing."}))]}));
    let w = World::new(vec![rules], "");
    let id = w.begin();
    w.wait("a question", |s| s["question"][0]["answer"].is_null() && s["question"][0]["mission"] == id.as_str());
    w.act("mission.cancel", json!({"id":id})).unwrap();
    assert!(w.get("/api/state")["question"][0]["answer"].is_string());
}

#[test]
fn the_door_is_locked() {
    let w = World::new(vec![leader(json!([]))], "");
    let a = World::agent();
    let status = |h: &[(&str, &str)], path: &str| {
        let mut r = a.get(format!("{}{path}", w.url));
        for (k, v) in h {
            r = r.header(*k, *v);
        }
        r.call().unwrap().status().as_u16()
    };
    let auth = format!("Bearer {}", w.token);
    let leader_token = std::fs::read_to_string(w.path().join("rolica/data/leader.token")).unwrap();
    assert_eq!(status(&[], "/api/state"), 401);
    assert_eq!(status(&[("authorization", &format!("Bearer {leader_token}"))], "/api/state"), 401, "a leader is not the user");
    assert_eq!(status(&[("authorization", &auth)], "/api/state"), 200);
    assert_eq!(status(&[("authorization", &auth), ("host", "evil.example")], "/api/state"), 403);
    assert_eq!(status(&[("authorization", &auth), ("origin", "http://evil.example")], "/api/state"), 403);
    let url = w.post("/api/ticket", json!({})).unwrap()["url"].as_str().unwrap().to_string();
    let path = url.splitn(4, '/').nth(3).unwrap().to_string();
    let no_follow: ureq::Agent = ureq::Agent::config_builder().max_redirects(0).http_status_as_error(false).build().into();
    let r = no_follow.get(format!("{}/{path}", w.url)).call().unwrap();
    let cookie = r.headers()["set-cookie"].to_str().unwrap().split(';').next().unwrap().to_string();
    assert_eq!(status(&[("cookie", &cookie)], "/api/state"), 200);
    assert_eq!(status(&[], &format!("/{path}")), 401, "a link works once");

    // An outside session: may look, must take the lead to steer, never sees user actions.
    let call = |name: &str, args: Value| -> String {
        let v: Value = a
            .post(format!("{}/mcp", w.url))
            .header("authorization", format!("Bearer {leader_token}"))
            .header("x-rolica-cwd", w.repo().join("deps").to_str().unwrap())
            .send_json(json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}}))
            .unwrap()
            .body_mut()
            .read_json()
            .unwrap();
        v["result"]["content"][0]["text"].as_str().map(String::from).unwrap_or(v.to_string())
    };
    assert!(call("project_overview", json!({})).contains("Base branch: main"));
    assert!(call("ask_user", json!({"question":"Which?"})).contains("take_lead first"));
    assert!(call("take_lead", json!({})).contains("You now lead"));
    w.say("hello outside");
    assert!(call("wait_for_updates", json!({})).contains("hello outside"));
    assert!(call("ask_user", json!({"question":"Which?"})).contains("Asked"));
    assert!(call("approve", json!({})).contains("unknown tool"));
    let bad = |t: Value| call("propose_plan", json!({"title":"T","goal":"A goal that is long enough","tasks":t}));
    assert!(bad(json!([task("one", "dev", &[], &[])])).contains("nothing checks the work"));
    assert!(bad(json!([task("one", "dev", &["check"], &[]), task("check", "qa", &["one"], &[])])).contains("circle"));
    assert!(bad(json!([task("one", "ghost", &[], &[])])).contains("no role named ghost"));
    let s = w.get("/api/state");
    let q = s["question"][0]["id"].as_str().unwrap();
    w.act("question.answer", json!({"id":q,"text":"The second"})).unwrap();
    assert!(call("wait_for_updates", json!({})).contains("The second"));
}

/// An ordinary folder: agents work on copies, the user gets the result and can take it back.
#[test]
fn an_ordinary_folder() {
    let tasks = json!([task("sort", "dev", &[], &[]), task("check", "verifier", &["sort"], &[])]);
    let w = World::new(
        vec![
            [
                leader(tasks),
                vec![
                    json!({"match":"KEY=sort","steps":[{"sh":format!("mkdir thu && {} thu.txt thu && echo xong> ket-qua.txt", if cfg!(windows) { "move" } else { "mv" })},report(json!({}))]}),
                    json!({"match":"KEY=check","steps":[{"sh":TYPE.to_owned()+"ket-qua.txt"},pass()]}),
                ],
            ]
            .concat(),
        ],
        "",
    );
    let f = w.path().join("home/Tài liệu của tôi");
    std::fs::create_dir_all(&f).unwrap();
    std::fs::write(f.join("thu.txt"), "chào").unwrap();
    std::fs::write(f.join("khac.txt"), "a").unwrap();
    assert!(w.act("project.add", json!({"path":w.path().join("home")})).unwrap_err().contains("quá rộng"));
    assert!(w.act("project.add", json!({"path":w.path().join("home/.ssh")})).unwrap_err().contains("riêng"));
    let p = w.act("project.add", json!({"path":"~/Tài liệu của tôi"})).unwrap();
    assert_eq!(p["kind"], "folder");
    let id = p["id"].as_str().unwrap();
    w.act("chat.send", json!({"project":id,"text":"plan"})).unwrap();
    let mine = |s: &Value| s["mission"].as_array().unwrap().iter().find(|m| m["project"] == id).cloned();
    let m = mine(&w.wait("a plan", |s| mine(s).is_some())).unwrap();
    let mid = m["id"].as_str().unwrap();
    w.act("mission.approve", json!({"id":mid,"version":1})).unwrap();
    let m = mine(&w.wait("review", |s| mine(s).unwrap()["status"] == "in_review")).unwrap();
    assert!(f.join("thu.txt").exists() && !f.join("ket-qua.txt").exists(), "nothing happens to the folder before the user agrees");
    assert!(w.diff(mid).contains("rename to thu/thu.txt"));

    // The user goes on working in the folder; that is taken in first and shown again.
    std::fs::write(f.join("khac.txt"), "b").unwrap();
    let merge = |v: &Value| w.act("mission.accept", json!({"id":mid,"version":v["review"]})).unwrap();
    assert_eq!(merge(&m)["result"], "resync");
    let m = mine(&w.wait("a second review", |s| mine(s).unwrap()["status"] == "in_review")).unwrap();
    merge(&m);
    assert_eq!(std::fs::read_to_string(f.join("thu/thu.txt")).unwrap(), "chào");
    assert_eq!(std::fs::read_to_string(f.join("khac.txt")).unwrap(), "b");
    assert!(f.join("ket-qua.txt").exists() && !f.join("thu.txt").exists() && !f.join(".git").exists());

    w.act("mission.undo", json!({"id":mid})).unwrap();
    assert!(f.join("thu.txt").exists() && !f.join("ket-qua.txt").exists() && !f.join("thu").exists());
    assert_eq!(std::fs::read_to_string(f.join("khac.txt")).unwrap(), "b");
    assert!(w.act("mission.undo", json!({"id":mid})).is_err());
}

#[test]
fn agents_talk_to_each_other() {
    let mut rules = leader(json!([
        task("front", "dev", &[], &["front.txt"]),
        task("back", "dev", &[], &["back.txt"]),
        task("ok", "verifier", &["front", "back"], &[])
    ]));
    rules.extend([
        json!({"match":"KEY=ok","steps":[pass()]}),
        json!({"match":"asks the team|question from `back`|`back` asks","steps":[{"say":"noted"}]}),
        json!({"match":"KEY=front","steps":[{"mcp":["team_status",{}]},{"sleep":1200},{"mcp":["tell_team",{"to":"back","text":"The port is 8123."}]},{"mcp":["ask_teammate",{"to":"back","question":"Which path?"}]},{"write":["front.txt","f"]}, report(json!({}))]}),
        json!({"match":"KEY=back","steps":[{"sleep":2500},{"mcp":["team_status",{}]},{"sleep":2500},{"mcp":["tell_team",{"to":"front","text":"The path is /api."}]},{"write":["back.txt","b"]}, report(json!({}))]}),
    ]);
    let w = World::new(vec![rules], "");
    w.begin();
    w.review();
    let s = w.get("/api/state");
    let log = |k: &str| w.act("run.log", json!({"id":World::runs(&s, k)[0]["id"]})).unwrap().to_string();
    assert!(log("back").contains("The port is 8123."), "{}", log("back"));
    assert!(log("front").contains("The path is /api."), "{}", log("front"));
    assert!(s["note"].as_array().unwrap().len() >= 3, "{}", s["note"]);
}

#[test]
fn the_leader_makes_and_improves_roles() {
    let role = |more: Value| {
        let mut r = json!({"name":"poet","title":"Nhà thơ","description":"Writes poems. Use for verse, not for prose.","access":"write","instructions":"## Mission\nWrite verse that people remember.\n\n## Method\nRead, think, write, read aloud.\n\n## Quality bar\nEvery line earns its place.\n\n## Limits\nNo prose."});
        r.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        json!({"mcp":["create_role", r]})
    };
    let mut rules = vec![
        json!({"match":"Message from the user:\nplan","steps":[role(json!({})), {"mcp":["create_skill",{"name":"rhyme","description":"How to rhyme. Use for any poem.","instructions":"# Rhyme\n\nEnd lines alike, and read them aloud before you keep them."}]},
            {"mcp":["propose_plan",{"title":"Test mission","goal":"Build what the test needs, end to end.","tasks":[task("verse","poet",&[],&["v.txt"]), task("judge","verifier",&["verse"],&[])]}]},{"say":"Here."}]}),
        json!({"match":"Look back at it once","steps":[role(json!({"instructions":"## Mission\nWrite verse that people remember.\n\n## Method\nRead the subject twice, think, write, read aloud.\n\n## Quality bar\nEvery line earns its place.\n\n## Limits\nNo prose.","skills":["rhyme"],"why":"It misread the subject."})), role(json!({"tools":[],"mcps":["demo"],"why":"More tools."})), {"say":"NOOP"}]}),
        json!({"match":"KEY=verse","steps":[{"write":["v.txt","roses"]}, report(json!({}))]}),
        json!({"match":"KEY=judge","times":1,"steps":[report(json!({"verdict":"changes_requested","findings":[{"severity":"high","title":"It is about the wrong flower","file":"v.txt"}]}))]}),
        json!({"match":"KEY=judge","steps":[pass()]}),
    ];
    rules.extend(leader(json!([])).into_iter().filter(|r| r["match"] == "All tasks of"));
    let w = World::prepare(vec![rules], "", |d| {
        let c = d.join("rolica/config/config.toml");
        std::fs::write(&c, std::fs::read_to_string(&c).unwrap().replace("learn_roles = false", "learn_roles = true")).unwrap();
    });
    w.act("store.add", json!({"source":json!({"mcpServers":{"demo":{"command":BIN,"args":["__fake-server"]}}}).to_string()})).unwrap();
    w.begin();
    let m = w.review();
    assert_eq!(w.act("role.show", json!({"name":"poet"})).unwrap()["version"], 1);
    w.merge(&m).unwrap();
    // After the rework the leader is asked to learn from it; more power needs the user.
    let s = w.wait("a better role", |s| s["proposal"].as_array().unwrap().iter().any(|p| p["kind"] == "update_role"));
    let r = w.act("role.show", json!({"name":"poet"})).unwrap();
    assert_eq!((r["version"].as_u64(), r["by"].as_str(), &r["skills"], &r["mcps"]), (Some(2), Some("leader"), &json!(["rhyme"]), &json!([])));
    assert!(r["body"].as_str().unwrap().contains("Read the subject twice"));
    let stats = &w.act("role.list", json!({})).unwrap()["stats"]["poet"];
    assert_eq!((&stats["tasks"], &stats["rounds"], &stats["first_pass"]), (&json!(1), &json!(1), &json!(0)));
    w.act("proposal.accept", json!({"id":s["proposal"][0]["id"]})).unwrap();
    assert_eq!(w.act("role.show", json!({"name":"poet"})).unwrap()["mcps"], json!(["demo"]));
    assert_eq!(w.act("role.history", json!({"name":"poet"})).unwrap().as_array().unwrap().len(), 2);
    w.act("role.revert", json!({"name":"poet","version":1})).unwrap();
    assert!(w.act("role.show", json!({"name":"poet"})).unwrap()["body"].as_str().unwrap().contains("Read, think, write"));
}

/// What the terminal can do, without a leader in between.
#[test]
fn everything_from_the_terminal() {
    let mut rules = vec![
        json!({"match":"Message from the user:\nget tools","steps":[
            {"mcp":["propose_install",{"source":json!({"mcpServers":{"demo":{"command":BIN,"args":["__fake-server"]}}}).to_string(),"reason":"To try things."}]},
            {"say":"Asked."}]}),
        json!({"match":"KEY=page","steps":[{"write":["index.html","<h1>Hello page</h1><script>1</script>"]}, report(json!({}))]}),
        json!({"match":"KEY=ok","steps":[pass()]}),
    ];
    rules.extend(leader(json!([task("page", "writer", &[], &["index.html"]), task("ok", "reviewer", &["page"], &[])])));
    let w = World::new(vec![rules], "");
    let cli = |args: &[&str]| {
        let o = Command::new(BIN)
            .args(args)
            .current_dir(w.repo())
            .env("ROLICA_HOME", w.path().join("rolica"))
            .env("HOME", w.path().join("home"))
            .output()
            .unwrap();
        (o.status.success(), String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned())
    };
    let data = |args: &[&str]| -> Value {
        let (ok, out, err) = cli(&[args, &["--json"]].concat());
        assert!(ok, "{args:?}: {err}");
        serde_json::from_str(&out).unwrap_or(Value::Null)
    };
    // Settings, with their comments kept.
    let config = w.path().join("rolica/config/config.toml");
    std::fs::write(&config, format!("# mine\n{}", std::fs::read_to_string(&config).unwrap())).unwrap();
    data(&["settings", "set", "max_agents", "3"]);
    let shown = w.act("settings.show", json!({})).unwrap();
    assert!(shown["settings"].as_array().unwrap().iter().any(|x| x["key"] == "max_agents" && x["value"] == 3), "{shown}");
    assert!(std::fs::read_to_string(&config).unwrap().starts_with("# mine"));
    assert!(!cli(&["settings", "set", "max_agents", "lots"]).0 && !cli(&["settings", "set", "nonsense", "1"]).0);
    data(&["rules", "set", "Always answer in Vietnamese."]);
    assert!(data(&["rules", "show"]).to_string().contains("Vietnamese"));

    // Models by difficulty.
    let lines = ["--picks", "easy other low", "--picks", "hard deep high"];
    assert_eq!(data(&[&["cli", "models", "fake1"][..], &lines].concat())["picks"], json!(["easy other low", "hard deep high"]));
    let (_, shown, _) = cli(&["cli", "models", "fake1"]);
    assert!(shown.contains("Khó") && shown.contains("deep, cao") && shown.contains("--picks \"hard deep high\""), "{shown}");
    let (ok, _, e) = cli(&["cli", "models", "fake1", "--picks", "hard deep loud"]);
    assert!(!ok && e.contains("xhigh"), "{e}");
    assert_eq!(data(&["cli", "models", "fake1"])["picks"].as_array().unwrap().len(), 2, "a mistake changes nothing");

    // The leader asks for a server; the user decides.
    data(&["chat", "send", "get tools"]);
    let s = w.wait("a request to install", |s| !s["proposal"].as_array().unwrap().is_empty());
    let id = s["proposal"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(s["proposal"][0]["kind"], "install");
    assert_eq!(w.act("store.list", json!({})).unwrap()["items"], json!([]));
    data(&["proposal", "accept", &id]);
    assert_eq!(data(&["store", "list"])["items"][0]["name"], "demo");
    data(&["store", "remove", "demo"]);
    assert_eq!(data(&["store", "list"])["items"], json!([]));

    // From the plan to the result. The project is the one of the current folder.
    data(&["chat", "send", "plan"]);
    w.wait("a plan", |s| s["mission"][0]["status"] == "awaiting_approval");
    let (ok, shown, _) = cli(&["mission", "show", "last"]);
    assert!(ok && shown.contains("Test mission") && shown.contains("Vừa") && shown.contains("deep, cao"), "{shown}");
    data(&["mission", "assign", "last", "page", "--difficulty", "easy"]);
    assert!(cli(&["mission", "show", "last"]).1.contains("Dễ · fake1 · other, thấp"));
    data(&["mission", "approve", "last"]);
    w.review();
    assert!(data(&["mission", "diff", "last"]).to_string().contains("Hello page"));
    let url = data(&["mission", "preview", "last", "index.html"])["url"].as_str().unwrap().to_string();
    let mut page = World::agent().get(&url).call().unwrap();
    assert!(page.headers()["content-security-policy"].to_str().unwrap().contains("sandbox"));
    assert!(page.body_mut().read_to_string().unwrap().contains("Hello page"));
    for bad in ["/../../../../rolica/config/config.toml", "/%2e%2e/%2e%2e/base.txt"] {
        let r = World::agent().get(format!("{}{bad}", url.trim_end_matches("/index.html"))).call();
        assert!(r.is_err() || r.unwrap().status() != 200);
    }
    data(&["mission", "accept", "last"]);
    assert!(w.repo().join("index.html").exists());
    data(&["mission", "undo", "last"]);
    w.wait("the undo", |s| !s["mission"][0]["undone"].is_null());
    assert!(!w.repo().join("index.html").exists());

    // Roles, hooks and projects.
    let file = w.path().join("poet.md");
    std::fs::write(&file, role("poet", "read", "")).unwrap();
    data(&["role", "save", "poet", "--body", &format!("@{}", file.display())]);
    assert!(cli(&["role", "list"]).1.contains("poet"));
    data(&["role", "remove", "poet"]);
    data(&["project", "new", "Sổ tay"]);
    assert!(data(&["project", "list"]).to_string().contains("Sổ tay"));
    let (ok, _, err) = cli(&["mission", "show", "mis_nothing"]);
    assert!(!ok && !err.contains("panicked"), "{err}");
    assert!(cli(&["setup", "status"]).1.contains("Git"));
}

#[test]
fn servers_rules_and_hooks() {
    let mut rules =
        leader(json!([task("one", "tester", &[], &["a.txt"]), task("two", "dev", &["one"], &["b.txt"]), task("ok", "verifier", &["two"], &[])]));
    rules.extend([
        json!({"match":"KEY=one","steps":[
            {"gate":["demo"]},
            {"gate":["demo","echo",{"text":"hello there"}]},
            {"gate":["demo","env",{"name":"DEMO_KEY"}]},
            {"gate":["demo","write",{"path":"NOWHERE"}]},
            {"ask":{"kind":"execute","command":"git status"}},
            {"ask":{"kind":"execute","command":"git push origin main"}},
            {"ask":{"kind":"execute","command":"echo forbidden-word"}},
            {"write":["a.txt","a"]}, report(json!({}))]}),
        json!({"match":"KEY=ok","steps":[pass()]}),
        json!({"match":"KEY=two[\\s\\S]*Remember the greeting","steps":[{"write":["b.txt","b"]}, report(json!({}))]}),
    ]);
    let w = World::prepare(vec![rules], "", |d| {
        let script = d.join("fake1/script.json");
        std::fs::write(&script, read(&script).replace("\"NOWHERE\"", &json!(d.join("nowhere")).to_string())).unwrap();
        std::fs::write(
            d.join("rolica/config/roles/tester.md"),
            role(
                "tester",
                "write",
                "mcps = [\"demo\"]\ntools = [\"shell(git *)\", \"shell(echo *)\", \"edit\", \"mcp:demo/e*\"]\ndeny = [\"shell(git push *)\"]",
            ),
        )
        .unwrap();
    });
    // What is in the store: a server that needs a key, tried before a role uses it.
    let found = w
        .act(
            "store.look",
            json!({"source":json!({"mcpServers":{"demo":{"command":BIN,"args":["__fake-server"],"env":{"DEMO_KEY":"${DEMO_KEY}"}}}}).to_string()}),
        )
        .unwrap();
    assert_eq!(found["offers"][0]["needs"][0]["name"], "DEMO_KEY");
    w.act("store.add", json!({"source":found["id"]})).unwrap();
    assert_eq!(w.act("store.list", json!({})).unwrap()["items"][0]["missing"], json!(["DEMO_KEY"]));
    assert!(w.act("store.try", json!({"name":"demo"})).unwrap_err().contains("DEMO_KEY"));
    w.act("store.set", json!({"name":"demo","values":["DEMO_KEY=s3cret-value"]})).unwrap();
    assert_eq!(w.act("store.try", json!({"name":"demo"})).unwrap().as_array().unwrap().len(), 3);

    let events = w.path().join("events");
    let hook = |on: &str, more: Value| {
        let mut h = json!({"name":format!("{on} {more}"),"on":on});
        h.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        w.act("hook.save", h).unwrap();
    };
    // The same three commands for both kinds of shell.
    let (keep, refuse, wait) = if cfg!(windows) {
        (
            "more >> \"FILE\"",
            "findstr forbidden-word >nul && (echo that word is not wanted>&2& exit 2) || exit 0",
            "if not exist \"FILE\" (echo not today>&2& exit 2)",
        )
    } else {
        (
            "cat >> \"FILE\"",
            "grep -q forbidden-word && { echo 'that word is not wanted' >&2; exit 2; } || true",
            "test -e \"FILE\" || { echo 'not today' >&2; exit 2; }",
        )
    };
    let with = |line: &str, file: &std::path::Path| line.replace("FILE", &file.to_string_lossy());
    hook("mission.review", json!({"run":with(keep, &events)}));
    hook("tool.before", json!({"run":refuse,"tool":"shell"}));
    hook("task.before", json!({"text":"Remember the greeting.","role":"dev"}));
    hook("merge.before", json!({"run":with(wait, &w.path().join("may-merge"))}));
    assert!(w.act("hook.save", json!({"on":"nothing","run":"true"})).is_err());

    let id = w.begin();
    let m = w.review();
    let s = w.get("/api/state");
    assert_eq!(m["grants"]["mcps"], json!(["demo"]), "the plan says which servers it uses");
    let log = w.act("run.log", json!({"id":World::runs(&s, "one")[0]["id"]})).unwrap().to_string();
    assert!(log.contains("hello there") && log.contains("s3cret-value"), "{log}");
    assert!(
        log.contains("the echo tool") && log.contains("the env tool") && !log.contains("the write tool"),
        "only what the role may use is offered: {log}"
    );
    assert!(log.contains("not available to your role") && !w.path().join("nowhere").exists());
    let said = |cmd: &str, yes: &str| {
        log.contains(&format!("permission for \\\\\\\"{cmd}\\\\\\\": \\\\\\\"{yes}"))
            || log.contains(&format!("permission for \\\"{cmd}\\\": \\\"{yes}"))
    };
    assert!(said("git status", "y") && said("git push origin main", "n") && said("echo forbidden-word", "n"), "{log}");
    let e = w.merge(&m).unwrap_err();
    assert!(e.contains("not today"), "{e}");
    std::fs::write(w.path().join("may-merge"), "").unwrap();
    w.merge(&m).unwrap();
    let heard: Value = serde_json::from_str(std::fs::read_to_string(&events).unwrap().lines().next().unwrap()).unwrap();
    assert_eq!((heard["event"].as_str(), heard["id"].as_str()), (Some("mission.review"), Some(id.as_str())));
    // Keys never reach what the page or a leader sees.
    assert!(
        !w.get("/api/state")["roles"].to_string().contains("s3cret-value")
            && !w.act("store.list", json!({})).unwrap().to_string().contains("s3cret-value")
    );
}

/// A folder is a project of its own, also when somebody keeps a repository around it.
#[test]
fn a_repository_around_a_folder() {
    let w = World::new(vec![leader(json!([]))], "");
    let home = w.path().join("home");
    let make = |p: &Path| {
        std::fs::create_dir_all(p).unwrap();
        git(p, "init -q");
        git(p, "symbolic-ref HEAD refs/heads/main");
        git(p, "config user.name T");
        git(p, "config user.email t@example.com");
    };
    let commit = |p: &Path, ignore: &str| {
        std::fs::write(p.join(".gitignore"), ignore).unwrap();
        git(p, "add .gitignore");
        git(p, "commit -qm first");
    };
    let (code, empty) = (home.join("code"), home.join("empty"));
    make(&home);
    make(&code);
    make(&empty);
    commit(&home, ".ssh\n");
    commit(&code, "out\n");
    for d in ["Tài liệu", "code/src", "code/out/a", "empty/b"] {
        std::fs::create_dir_all(home.join(d)).unwrap();
    }
    let is = |p: Value, kind: &str, end: &str| {
        let path = PathBuf::from(p["path"].as_str().unwrap());
        assert!(p["kind"] == kind && path.ends_with(end), "{end}: {p}");
    };
    is(w.act("project.new", json!({"name":"Đám cưới"})).unwrap(), "folder", "Đám cưới");
    is(w.act("project.new", json!({"name":"Sổ tay","parent":code})).unwrap(), "folder", "code/Sổ tay");
    is(w.act("project.new", json!({"name":"Trang web","parent":code,"git":true})).unwrap(), "git", "code/Trang web");
    is(w.act("project.add", json!({"path":home.join("Tài liệu")})).unwrap(), "folder", "Tài liệu");
    is(w.act("project.add", json!({"path":code.join("out/a")})).unwrap(), "folder", "out/a");
    is(w.act("project.add", json!({"path":empty.join("b")})).unwrap(), "folder", "empty/b");
    is(w.act("project.add", json!({"path":code.join("src")})).unwrap(), "git", "code");
    assert!(w.act("project.add", json!({"path":empty})).unwrap_err().contains("chưa có commit"));
}

/// `rolica role list | head -1` is no crash.
#[test]
fn a_reader_that_has_seen_enough() {
    let w = World::new(vec![leader(json!([]))], "");
    let mut c = Command::new(BIN)
        .args(["role", "list"])
        .env("ROLICA_HOME", w.path().join("rolica"))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(c.stdout.take());
    let o = c.wait_with_output().unwrap();
    assert!(o.status.success() && o.stderr.is_empty(), "{}", String::from_utf8_lossy(&o.stderr));
}

/// A login made through Rolica is used by the team, renewed by its CLI, and never lies on the disk as it is.
#[test]
fn logins_are_kept_encrypted() {
    fn everything(d: &Path) -> String {
        let mut out = String::new();
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            match e.file_type() {
                Ok(t) if t.is_dir() => out += &everything(&e.path()),
                Ok(t) if t.is_file() => out += &String::from_utf8_lossy(&std::fs::read(e.path()).unwrap_or_default()),
                _ => {}
            }
        }
        out
    }
    let by_codex = |key: &str, after: &[&str]| {
        let mut t = task(key, "dev", after, &[]);
        t["cli"] = json!("codex");
        t
    };
    let script = std::env::temp_dir().join(format!("rolica-codex-{}.json", std::process::id()));
    let rules = json!([
        {"match":"KEY=one","steps":[{"renew":"2"},{"write":["one.txt","1"]}, report(json!({}))]},
        {"match":"KEY=two","steps":[{"renew":"3"},{"write":["two.txt","2"]}, report(json!({}))]},
    ]);
    std::fs::write(&script, rules.to_string()).unwrap();
    let mut rules = leader(json!([by_codex("one", &[]), by_codex("two", &["one"]), task("check", "qa", &["two"], &[])]));
    rules.push(json!({"match":"KEY=check","steps":[pass()]}));
    let w = World::new(
        vec![rules],
        &format!(
            "[harness.codex]\nprotocol = \"acp\"\ncommand = {BIN:?}\nargs = [\"__fake-agent\", {script:?}]\nlogin_args = [\"__fake-agent\", \"login\"]\nlogin_check = [\"__fake-agent\", \"status\"]\n"
        ),
    );
    let cli = |s: &Value| s["harness"].as_array().unwrap().iter().find(|h| h["name"] == "codex").unwrap().clone();
    let s = w.wait("the CLI", |s| cli(s)["installed"] == true);
    assert_eq!(cli(&s)["status"], "login", "{}", cli(&s));
    let o = Command::new(BIN)
        .args(["login", "codex"])
        .env("ROLICA_HOME", w.path().join("rolica"))
        .env("HOME", w.path().join("home"))
        .env("USERPROFILE", w.path().join("home"))
        .output()
        .unwrap();
    assert!(o.status.success(), "{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    let s = w.wait("the login", |s| cli(s)["status"] == "ok");
    assert_eq!(cli(&s)["kept"], "rolica");
    // Outside of Linux the CLI finds its login in a file for as long as it runs, for example to say that it is signed in.
    let nowhere = || {
        let look = || everything(&w.path().join("rolica")) + &everything(&w.path().join("home"));
        let clean = (0..100).any(|_| {
            let all = look();
            all.contains("cli:codex") && !all.contains("my-secret") || {
                std::thread::sleep(Duration::from_millis(100));
                false
            }
        });
        assert!(clean, "the login lies in a file that everybody can read");
    };
    nowhere();

    let id = w.plan();
    w.act("mission.approve", json!({"id":id,"version":1})).unwrap();
    let s = w.wait("the result", |s| s["mission"][0]["status"] == "in_review");
    let said = |key: &str| {
        let t = World::task(&s, key);
        let run = s["run"].as_array().unwrap().iter().find(|r| r["task"] == t["id"]).unwrap();
        w.act("run.log", json!({"id":run["id"]})).unwrap().to_string()
    };
    assert!(said("one").contains("came with login 1") && said("two").contains("came with login 2"), "{}\n{}", said("one"), said("two"));
    nowhere();

    w.act("cli.forget", json!({"name":"codex"})).unwrap();
    w.wait("nobody signed in", |s| cli(s)["status"] == "login" && cli(s)["kept"] != "rolica");
    let _ = std::fs::remove_file(script);
}

/// Whoever does not stop after the report is stopped, and the work counts all the same.
#[test]
fn work_after_the_report_is_cut_short() {
    let mut rules = leader(json!([task("one", "dev", &[], &[]), task("check", "qa", &["one"], &[])]));
    rules.push(json!({"match":"KEY=one","steps":[{"write":["one.txt","1"]}, report(json!({})), {"sleep":600_000}]}));
    rules.push(json!({"match":"KEY=check","steps":[pass()]}));
    let w = World::new(vec![rules], "");
    w.begin();
    w.review();
    let s = w.get("/api/state");
    assert_eq!(World::runs(&s, "one")[0]["status"], "completed");
    assert_eq!(World::runs(&s, "one").len(), 1);
}

/// Notes about the project are for later missions. When nobody manages to write them, the result does not wait.
#[test]
fn notes_do_not_hold_up_the_result() {
    let mut rules = leader(json!([task("one", "dev", &[], &[]), task("check", "verifier", &["one"], &[])]));
    let learned = json!({"learnings":[{"note":"The bell rings at noon.","evidence":"bell.txt, line 1","files":["bell.txt"]}]});
    rules.extend([
        json!({"match":"KEY=one","steps":[{"write":["bell.txt","ding"]}, report(learned)]}),
        json!({"match":"KEY=check","steps":[pass()]}),
        json!({"match":"Update the project context","steps":[report(json!({"status":"blocked","summary":"This cannot be done."}))]}),
    ]);
    let w = World::new(vec![rules], "");
    w.begin();
    let m = w.review();
    let s = w.get("/api/state");
    assert_eq!(World::task(&s, "context-1")["status"], "cancelled");
    let said = |t: &str| s["message"].as_array().unwrap().iter().any(|m| m["text"].as_str().unwrap().contains(t));
    assert!(said("ngữ cảnh dự án chưa được cập nhật") && !said("It is blocked."), "{}", s["message"]);
    w.merge(&m).unwrap();
}
