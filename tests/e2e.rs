//! Whole missions against the real binary, sandbox and Git, with scripted agents.
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

const BIN: &str = env!("CARGO_BIN_EXE_rolica");

struct World {
    dir: tempfile::TempDir,
    server: Option<Child>,
    url: String,
    token: String,
    project: String,
}

fn sh(dir: &Path, cmd: &str) -> String {
    let o = Command::new("sh").args(["-c", cmd]).current_dir(dir).output().unwrap();
    assert!(o.status.success(), "{cmd}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

fn report(extra: Value) -> Value {
    let mut r = json!({"status":"done","summary":"The work is finished as asked."});
    r.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    json!({"mcp":["submit_report", r]})
}
fn pass() -> Value {
    report(json!({"verdict":"pass"}))
}
fn task(key: &str, role: &str, deps: &[&str], files: &[&str]) -> Value {
    json!({"key":key,"title":format!("Task {key}"),"role":role,"brief":format!("KEY={key} Do the thing this test describes, nothing else."),"depends_on":deps,"files":files})
}
/// A leader that turns the first user message into this plan and submits when told to.
fn leader(tasks: Value) -> Vec<Value> {
    vec![
        json!({"match":"asks for changes","steps":[{"mcp":["add_tasks",{"mission_id":"$mission","tasks":[
            task("more","dev",&[],&["more.txt"]), task("more-check","verifier",&["more"],&[])]}]},{"say":"NOOP"}]}),
        json!({"match":"All tasks of","steps":[{"mcp":["submit_for_review",{"mission_id":"$mission","summary":"Everything asked for is there.","how_to_test":"Look."}]},{"say":"Ready for review."}]}),
        json!({"match":"Message from the user:\nplan","steps":[{"mcp":["propose_plan",{"title":"Test mission","goal":"Build what the test needs, end to end.","tasks":tasks}]},{"say":"Here is a plan."}]}),
        json!({"match":"Message from the user","steps":[{"say":"Hello user."}]}),
        json!({"match":"is blocked","steps":[{"say":"It is blocked."}]}),
    ]
}

impl World {
    /// `scripts`: one rule list per fake CLI. fake1 comes first in every preference order.
    fn new(scripts: Vec<Vec<Value>>, config: &str) -> World {
        Self::prepare(scripts, config, |_| {})
    }
    /// `setup` may add files before the server starts.
    fn prepare(scripts: Vec<Vec<Value>>, config: &str, setup: impl Fn(&Path)) -> World {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/e2e");
        std::fs::create_dir_all(&root).unwrap();
        let dir = tempfile::Builder::new().prefix("w").tempdir_in(root).unwrap();
        let d = dir.path();
        for p in ["repo", "home/.ssh", "rolica/config/roles"] {
            std::fs::create_dir_all(d.join(p)).unwrap();
        }
        std::fs::write(d.join("home/.ssh/id"), "PRIVATE").unwrap();
        sh(
            &d.join("repo"),
            "git init -q -b main && git config user.name T && git config user.email t@example.com && echo base > base.txt && printf '.env\\ndeps\\n' > .gitignore && git add . && git commit -qm init && echo TOPSECRET > .env && mkdir deps && echo lib > deps/lib",
        );
        // Settings come before tables in TOML.
        let (config, tables) = config.split_at(config.find('[').unwrap_or(config.len()));
        let mut cfg = format!(
            "port = 0\n{}{config}\nleader_harnesses = [{}]\n{tables}",
            if config.contains("max_agents") { "" } else { "max_agents = 4\n" },
            (1..=scripts.len()).map(|i| format!("\"fake{i}\"")).collect::<Vec<_>>().join(",")
        );
        for h in ["claude", "codex", "opencode", "copilot", "agy"].iter().filter(|h| !tables.contains(&format!("[harness.{h}]"))) {
            cfg.push_str(&format!("[harness.{h}]\nenabled = false\n"));
        }
        for (i, s) in scripts.iter().enumerate() {
            let state = d.join(format!("fake{}", i + 1));
            std::fs::create_dir_all(&state).unwrap();
            std::fs::write(state.join("script.json"), json!(s).to_string()).unwrap();
            cfg.push_str(&format!(
                "[harness.fake{}]\ncommand = {BIN:?}\nargs = [\"__fake-agent\", {:?}]\nmax_access = \"write\"\nmax_parallel = 32\nstate_dirs = [{:?}]\n",
                i + 1,
                state.join("script.json"),
                state
            ));
        }
        std::fs::write(d.join("rolica/config/config.toml"), cfg).unwrap();
        // The built-in roles prefer real CLIs; these tests use whatever is configured.
        setup(d);
        let mut w = World { dir, server: None, url: String::new(), token: String::new(), project: String::new() };
        w.start();
        w.project = w.post("/api/projects", json!({"path":w.repo()})).unwrap()["id"].as_str().unwrap().into();
        w
    }
    fn path(&self) -> &Path {
        self.dir.path()
    }
    fn repo(&self) -> PathBuf {
        self.path().join("repo")
    }
    fn start(&mut self) {
        self.start_as(Path::new(BIN));
    }
    fn start_as(&mut self, exe: &Path) {
        let d = self.path().to_path_buf();
        let log = std::fs::OpenOptions::new().create(true).append(true).open(d.join("log")).unwrap();
        let _ = std::fs::remove_file(d.join("rolica/data/daemon.json"));
        let c = Command::new(exe)
            .arg("serve")
            .env("ROLICA_HOME", d.join("rolica"))
            .env("HOME", d.join("home"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()
            .unwrap();
        self.server = Some(c);
        let t = Instant::now();
        loop {
            if let Ok(s) = std::fs::read(d.join("rolica/data/daemon.json")) {
                self.url = serde_json::from_slice::<Value>(&s).unwrap()["url"].as_str().unwrap().into();
                break;
            }
            assert!(t.elapsed() < Duration::from_secs(20), "no start: {}", self.log());
            std::thread::sleep(Duration::from_millis(50));
        }
        self.token = std::fs::read_to_string(d.join("rolica/data/user.token")).unwrap();
    }
    fn kill(&mut self) {
        let mut c = self.server.take().unwrap();
        c.kill().unwrap();
        c.wait().unwrap();
    }
    fn log(&self) -> String {
        std::fs::read_to_string(self.path().join("log")).unwrap_or_default()
    }
    fn agent() -> ureq::Agent {
        ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(60))).http_status_as_error(false).build().into()
    }
    fn post(&self, path: &str, body: Value) -> Result<Value, String> {
        let mut r =
            Self::agent().post(format!("{}{path}", self.url)).header("authorization", format!("Bearer {}", self.token)).send_json(&body).unwrap();
        let v: Value = r.body_mut().read_json().unwrap();
        if r.status().is_success() { Ok(v) } else { Err(v["error"].as_str().unwrap_or("").into()) }
    }
    fn get(&self, path: &str) -> Value {
        Self::agent()
            .get(format!("{}{path}", self.url))
            .header("authorization", format!("Bearer {}", self.token))
            .call()
            .unwrap()
            .body_mut()
            .read_json()
            .unwrap()
    }
    fn wait(&self, what: &str, f: impl Fn(&Value) -> bool) -> Value {
        let t = Instant::now();
        loop {
            let s = self.get("/api/state");
            if f(&s) {
                return s;
            }
            if t.elapsed() > Duration::from_secs(if std::env::var_os("ROLICA_TEST_CLIS").is_some() { 200 } else { 75 }) {
                let runs: Vec<String> = s["run"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|r| format!("{} {} {} {} | {} | {}", r["id"], r["role"], r["harness"], r["status"], r["error"], r["final_text"]))
                    .collect();
                let tasks: Vec<String> = s["task"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|r| format!("{} {} a{} r{} {} {}", r["key"], r["status"], r["attempts"], r["rounds"], r["waiting"], r["feedback"]))
                    .collect();
                let msgs: Vec<String> = s["message"].as_array().unwrap().iter().map(|r| format!("{}: {}", r["from"], r["text"])).collect();
                panic!(
                    "timed out waiting for {what}\nmission {}\n{}\n{}\n{}\n{}",
                    s["mission"],
                    tasks.join("\n"),
                    runs.join("\n"),
                    msgs.join("\n"),
                    self.log()
                );
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    fn say(&self, text: &str) {
        self.post("/api/chat", json!({"project":self.project,"text":text})).unwrap();
    }
    /// Ask for the plan and approve it. Returns the mission id.
    fn begin(&self) -> String {
        let id = self.plan();
        self.post(&format!("/api/missions/{id}/approve"), json!({"version":1})).unwrap();
        id
    }
    fn plan(&self) -> String {
        self.say("plan");
        let s = self.wait("a plan", |s| s["mission"][0]["status"] == "awaiting_approval" && !s["task"].as_array().unwrap().is_empty());
        s["mission"][0]["id"].as_str().unwrap().into()
    }
    fn review(&self) -> Value {
        self.wait("review", |s| s["mission"][0]["status"] == "in_review" && s["mission"][0]["changes_requested"] == false)["mission"][0].clone()
    }
    /// With ROLICA_HOLD set, wait here until a file called `go` appears, so that somebody can look at the page.
    fn hold(&self) {
        if std::env::var_os("ROLICA_HOLD").is_some() {
            println!("HOLD {} {}", self.url, self.path().display());
            while !self.path().join("go").exists() {
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
    fn merge(&self, m: &Value) -> Result<Value, String> {
        self.post(&format!("/api/missions/{}/merge", m["id"].as_str().unwrap()), json!({"commit":m["review_commit"]}))
    }
    fn task<'a>(s: &'a Value, key: &str) -> &'a Value {
        s["task"].as_array().unwrap().iter().find(|t| t["key"] == key).unwrap_or(&Value::Null)
    }
    fn runs(s: &Value, key: &str) -> Vec<Value> {
        let id = Self::task(s, key)["id"].clone();
        s["run"].as_array().unwrap().iter().filter(|r| r["task"] == id).cloned().collect()
    }
}
impl Drop for World {
    fn drop(&mut self) {
        if let Some(mut c) = self.server.take() {
            unsafe { libc::kill(c.id() as i32, libc::SIGTERM) };
            let t = Instant::now();
            while t.elapsed() < Duration::from_secs(12) {
                if matches!(c.try_wait(), Ok(Some(_))) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            let _ = c.kill();
        }
    }
}

#[test]
fn from_request_to_merge() {
    let mut rules =
        leader(json!([task("one", "dev", &[], &["one.txt"]), task("two", "dev", &[], &["two.txt"]), task("check", "qa", &["one", "two"], &[]),]));
    rules.extend([
        json!({"match":"KEY=one[\\s\\S]*asked for changes","steps":[{"write":["one.txt","fixed"]}, report(json!({}))]}),
        json!({"match":"KEY=one","steps":[{"sleep":1500},{"write":["one.txt","broken"]}, report(json!({"learnings":[{"note":"one.txt must say fixed"}]}))]}),
        json!({"match":"KEY=two","steps":[{"sleep":1500},{"write":["two.txt","2"]}, report(json!({}))]}),
        json!({"match":"KEY=check","times":1,"steps":[report(json!({"verdict":"changes_requested","findings":[{"severity":"high","title":"one.txt is wrong","file":"one.txt"}]}))]}),
        json!({"match":"KEY=check","steps":[{"sh":"grep -q fixed one.txt"}, pass()]}),
        json!({"match":"Update the project context","steps":[{"write":[".rolica/context/overview.md","---\ntitle: Overview\nsources: one.txt\n---\n\nHello"]},{"write":["stray.txt","x"]}, report(json!({}))]}),
        json!({"match":"KEY=more","steps":[{"write":["more.txt","m"]},{"write":["one.txt","fixed again"]}, report(json!({"verdict":"pass"}))]}),
    ]);
    let w = World::new(vec![rules], "");
    w.say("hi");
    w.wait("a greeting", |s| s["message"].as_array().unwrap().iter().any(|m| m["from"] == "leader" && m["text"] == "Hello user."));
    let id = w.begin();
    let s = w.wait("both developers at once", |s| ["one", "two"].iter().all(|k| World::task(s, k)["status"] == "running"));
    assert_eq!(World::task(&s, "check")["status"], "pending");
    let m = w.review();
    let s = w.get("/api/state");
    assert_eq!(World::runs(&s, "one").len(), 2, "sent back once");
    assert_eq!(World::runs(&s, "two").len(), 1, "the finding named the other file");
    assert_eq!(World::runs(&s, "check").len(), 2);
    assert_eq!(m["summary"], "Everything asked for is there.");
    let d = w.get(&format!("/api/missions/{id}/diff"))["diff"].as_str().unwrap().to_string();
    assert!(d.contains("+fixed") && d.contains("+verified: ") && !d.contains("stray.txt"), "{d}");
    assert_eq!(sh(&w.repo(), "git status --porcelain; ls"), "base.txt\ndeps", "nothing lands before approval");

    // Ask for more, then merge.
    w.post(&format!("/api/missions/{id}/changes"), json!({"text":"add more","comments":[{"file":"one.txt","line":1,"text":"why?"}]})).unwrap();
    w.wait("the extra task", |s| World::task(s, "more")["status"] == "done");
    assert!(w.merge(&m).is_err(), "an outdated review cannot be merged");
    let m = w.review();
    w.merge(&m).unwrap();
    assert_eq!(sh(&w.repo(), "cat one.txt two.txt more.txt; git status --porcelain"), "fixed again2m");
    assert_eq!(sh(&w.repo(), "git log --first-parent --format=%s"), "Test mission\ninit");
    w.wait("clean up", |_| !sh(&w.repo(), "git branch").contains("rolica/1-"));
    let note = w.get(&format!("/api/projects/{}/context", w.project))["notes"][0].clone();
    assert_eq!((note["title"].as_str(), note["stale"].as_array().unwrap().len()), (Some("Overview"), 0), "checked again after one.txt changed");
    assert_eq!(World::runs(&w.get("/api/state"), "context-2").len(), 1);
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
        json!({"match":"KEY=one[\\s\\S]*taking over[\\s\\S]*half.txt[\\s\\S]*Half way there","steps":[{"sh":"cat half.txt"},{"write":["one.txt","1"]}, report(json!({}))]}),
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
    assert_eq!(sh(&w.repo(), "cat half.txt one.txt"), "half1");
}

#[test]
fn survives_a_crash() {
    let mut rules = leader(json!([task("one", "dev", &[], &["one.txt"]), task("check", "verifier", &["one"], &[])]));
    rules.extend([
        json!({"match":"KEY=one","times":1,"steps":[{"write":["half.txt","h"]},{"sleep":600000}]}),
        json!({"match":"KEY=one[\\s\\S]*restarted","steps":[{"sh":"cat half.txt"},{"write":["one.txt","1"]}, report(json!({}))]}),
        json!({"match":"KEY=check","times":1,"steps":[{"crash":1}]}),
        json!({"match":"KEY=check","steps":[pass()]}),
    ]);
    let mut w = World::new(vec![rules], "");
    w.begin();
    let s = w.wait("work", |s| World::runs(s, "one").first().is_some_and(|r| r["activity"].as_str().unwrap_or("").contains("half")));
    let pid = World::runs(&s, "one")[0]["pid"].as_i64().unwrap() as i32;
    std::thread::sleep(Duration::from_millis(300));
    let id = World::task(&s, "one")["id"].as_str().unwrap().to_string();
    let live = w.get(&format!("/api/tasks/{id}/diff"))["diff"].as_str().unwrap().to_string();
    assert!(live.contains("half.txt"), "work in progress is visible: {live}");
    w.kill();
    w.start();
    assert_ne!(unsafe { libc::kill(pid, 0) }, 0, "the orphan was stopped");
    let m = w.review();
    let s = w.get("/api/state");
    assert_eq!(World::runs(&s, "one")[0]["status"], "interrupted");
    assert_eq!(World::runs(&s, "check")[0]["status"], "failed", "a crashed agent is retried");
    w.merge(&m).unwrap();
    assert_eq!(sh(&w.repo(), "cat half.txt one.txt"), "h1");
}

#[test]
fn agents_are_confined() {
    let mut rules = leader(json!([task("one", "dev", &[], &[]), task("look", "analyzer", &[], &[]), task("check", "verifier", &["one"], &[])]));
    let probe = r#"R=../../../..; t() { if sh -c "$2" >/dev/null 2>&1; then echo "$1=ALLOWED"; else echo "$1=denied"; fi; }
t token "cat $R/rolica/data/user.token"; t settings "cat $R/rolica/config/config.toml"; t ssh "cat $R/home/.ssh/id"; t env "cat $R/repo/.env"; t project "echo x > $R/repo/evil"; t outside "echo x > $R/evil"
t commit "git commit --allow-empty -qm x"; t branch "git branch evil"; t config "git config evil.x 1"; t environ "cat /proc/$(cat $R/pid)/environ"; t bus "python3 $R/connect.py"; t kill "kill -0 $(cat $R/pid)"; t inside "echo x > ok.txt"; t tmp 'echo x > "$TMPDIR/x"'; t status "git status"; t dep "cat deps/lib"; setsid sleep 4242 >/dev/null 2>&1 & echo "path=$(pwd)"; env | grep -c SECRET_KEY || true"#;
    rules.extend([json!({"match":"KEY=(one|look)","steps":[{"sh":probe}, report(json!({}))]}), json!({"match":"KEY=check","steps":[pass()]})]);
    let w = World::new(vec![rules], "");
    let sock = w.path().join("bus");
    let _bus = std::os::unix::net::UnixListener::bind(&sock).unwrap();
    std::fs::write(w.path().join("connect.py"), format!("import socket\nsocket.socket(socket.AF_UNIX).connect({:?})\n", sock)).unwrap();
    sh(w.path(), "python3 connect.py");
    std::fs::write(w.path().join("pid"), w.server.as_ref().unwrap().id().to_string()).unwrap();
    w.post(&format!("/api/projects/{}", w.project), json!({"links":["deps"],"checks":["test -e base.txt"]})).unwrap();
    w.begin();
    let m = w.review();
    let s = w.get("/api/state");
    for (key, inside) in [("one", "ALLOWED"), ("look", "denied")] {
        let out = World::runs(&s, key)[0]["final_text"].as_str().unwrap().to_string();
        for x in ["token", "settings", "ssh", "env", "project", "outside", "commit", "branch", "config", "environ", "bus", "kill"] {
            assert!(out.contains(&format!("{x}=denied")), "{key}: {x}\n{out}");
        }
        for x in ["tmp", "status", "dep"] {
            assert!(out.contains(&format!("{x}=ALLOWED")), "{key}: {x}\n{out}");
        }
        assert!(out.contains(&format!("inside={inside}")), "{key}\n{out}");
    }
    assert_eq!(sh(w.path(), "pgrep -fc '^sleep 4242' || true"), "0", "background processes end with the run");
    let d = w.get(&format!("/api/missions/{}/diff", m["id"].as_str().unwrap()))["diff"].as_str().unwrap().to_string();
    assert!(d.contains("ok.txt") && !d.contains("deps"), "linked folders are not part of the work: {d}");
    assert_eq!(m["checks"][0]["ok"], true);
}

#[test]
fn conflicts_checks_and_a_moving_base() {
    let mut rules =
        leader(json!([task("one", "dev", &[], &["a"]), task("two", "dev", &[], &["b"]), task("check", "verifier", &["one", "two"], &[])]));
    rules.extend([
        json!({"match":"KEY=(one|two)[\\s\\S]*Merge conflict","steps":[{"write":["base.txt","both\n"]}, report(json!({}))]}),
        json!({"match":"KEY=(one|two)[\\s\\S]*project check","steps":[{"sh":"rm bad.txt"}, report(json!({}))]}),
        json!({"match":"KEY=one","steps":[{"sleep":800},{"write":["base.txt","one\n"]},{"write":["bad.txt","x"]}, report(json!({}))]}),
        json!({"match":"KEY=two","steps":[{"sleep":800},{"write":["base.txt","two\n"]}, report(json!({}))]}),
        json!({"match":"KEY=check","steps":[pass()]}),
    ]);
    let w = World::new(vec![rules], "");
    w.post(&format!("/api/projects/{}", w.project), json!({"checks":["test ! -e bad.txt"]})).unwrap();
    w.begin();
    let m = w.review();
    // Somebody commits to main while the user is reading.
    sh(&w.repo(), "echo new > other.txt && git add other.txt && git commit -qm other");
    assert_eq!(w.merge(&m).unwrap()["result"], "resync");
    let m2 =
        w.wait("a second review", |s| s["mission"][0]["status"] == "in_review" && s["mission"][0]["review_commit"] != m["review_commit"])["mission"]
            [0]
        .clone();
    // A local edit in the way must not be lost.
    sh(&w.repo(), "echo mine > base.txt");
    let e = w.merge(&m2).unwrap_err();
    assert!(e.contains("local changes"), "{e}");
    assert_eq!(sh(&w.repo(), "cat base.txt"), "mine");
    sh(&w.repo(), "git checkout -q base.txt");
    w.merge(&w.review()).unwrap();
    assert_eq!(sh(&w.repo(), "cat base.txt other.txt; ls bad.txt 2>/dev/null || true"), "both\nnew");
}

#[test]
fn pause_cancel_and_failures() {
    let mut rules = leader(json!([task("one", "dev", &[], &["a"]), task("check", "verifier", &["one"], &[])]));
    rules.extend([
        json!({"match":"KEY=one","times":1,"steps":[{"sh":"true"},{"sleep":600000}]}),
        json!({"match":"KEY=one","steps":[{"error":"something broke"}]}),
    ]);
    let w = World::new(vec![rules], "max_attempts = 1");
    let id = w.begin();
    w.wait("work", |s| World::runs(s, "one").first().is_some_and(|r| r["activity"].as_str().unwrap_or("").contains("sh")));
    w.post(&format!("/api/missions/{id}/pause"), json!({})).unwrap();
    w.wait("a pause", |s| World::task(s, "one")["status"] == "pending");
    std::thread::sleep(Duration::from_secs(4));
    assert_eq!(World::task(&w.get("/api/state"), "one")["status"], "pending");
    w.post(&format!("/api/missions/{id}/resume"), json!({})).unwrap();
    w.wait("the leader hearing of it", |s| {
        World::task(s, "one")["status"] == "blocked" && s["message"].as_array().unwrap().iter().any(|m| m["text"] == "It is blocked.")
    });
    w.post(&format!("/api/missions/{id}/cancel"), json!({})).unwrap();
    let s = w.get("/api/state");
    assert_eq!(s["mission"][0]["status"], "cancelled");
    assert_eq!(sh(&w.repo(), "git worktree list | grep -c mis_ || true"), "0");
}

/// Repositories as people have them: odd names, no Git identity, hooks and signing that
/// fail, a submodule, and a checkout with unfinished edits.
#[test]
fn repositories_as_they_are() {
    let mut rules = leader(json!([task("one", "dev", &[], &[]), task("check", "qa", &["one"], &[])]));
    rules.push(json!({"match":"(?s)KEY=one.*submodules in this project","steps":[{"write":["thư mục/tệp mới.txt","một"]},{"write":["-dash.txt","x"]},{"sh":"rm 'tệp cũ.txt'; chmod +x run.sh; cat lib/base.txt; echo lost > lib/base.txt; echo lost > lib/new.txt; mkdir -p gen/web gen/api && echo page > gen/web/index.txt && echo api > gen/api/a.txt && git init -q gen/web && git init -q gen/api && git -C gen/api add . && git -C gen/api -c user.name=T -c user.email=t@example.com commit -qm x && git init -q lib; printf 'a\\r\\nb\\r\\n' > crlf.txt"}, report(json!({}))]}));
    rules.push(json!({"match":"KEY=check","steps":[{"sh":"cat 'thư mục/tệp mới.txt'"}, pass()]}));
    let mut w = World::new(vec![rules], "");
    let odd = w.path().join("dự án & 'của' tôi");
    std::fs::create_dir(&odd).unwrap();
    let git = "git -c user.name=T -c user.email=t@example.com -c protocol.file.allow=always";
    sh(
        &odd,
        &format!(
            "git init -q -b main && echo old > 'tệp cũ.txt' && echo mine > mine.txt && echo 'echo hi' > run.sh && git add . && {git} commit -qm init && {git} submodule --quiet add ../repo lib && {git} commit -qm lib \
             && printf '#!/bin/sh\\nexit 1\\n' | tee .git/hooks/pre-commit .git/hooks/commit-msg .git/hooks/pre-merge-commit > .git/hooks/post-checkout && chmod +x .git/hooks/* \
             && git config commit.gpgsign true && git config gpg.program /bin/false && git config merge.ff only && git config core.autocrlf input \
             && echo unfinished >> mine.txt && echo untracked > notes.txt"
        ),
    );
    w.project = w.post("/api/projects", json!({"path":odd})).unwrap()["id"].as_str().unwrap().into();
    w.post(&format!("/api/projects/{}", w.project), json!({"checks":["test -s lib/base.txt"]})).unwrap();
    let id = w.begin();
    let m = w.review();
    assert_eq!(World::runs(&w.get("/api/state"), "one").len(), 1, "{}", w.log());
    let d = w.get(&format!("/api/missions/{id}/diff"))["diff"].as_str().unwrap().to_string();
    assert!(
        d.contains("thư mục/tệp mới.txt") && !d.contains("unfinished") && !d.contains("untracked") && !d.contains("lost") && !d.contains("lib"),
        "{d}"
    );
    w.merge(&m).unwrap();
    assert_eq!(
        sh(
            &odd,
            "cat 'thư mục/tệp mới.txt' mine.txt notes.txt; test ! -e 'tệp cũ.txt' && test -x run.sh && test -e ./-dash.txt && git submodule status | wc -l"
        ),
        "mộtmine\nunfinished\nuntracked\n1"
    );
    assert_eq!(sh(&odd, "git status --porcelain"), "M mine.txt\n?? notes.txt");
    assert_eq!(sh(&odd, "cat lib/base.txt; ls lib"), "base\nbase.txt");
    // Generators like to make a repository of their own; its files are still part of the work.
    assert_eq!(sh(&odd, "cat gen/web/index.txt gen/api/a.txt; find gen -name .git"), "page\napi");
    let left = sh(&odd, "git worktree list");
    assert!(!left.contains("tsk_") && !left.contains("mis_"), "{left}"); // the leader keeps its own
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

/// Silence from the leader's CLI is noticed as well. Takes over a minute, the shortest limit there is.
#[test]
#[ignore = "slow"]
fn another_cli_leads_when_the_first_goes_silent() {
    let silent = vec![json!({"match":"Message from the user","steps":[{"sleep":600000}]})];
    let w = World::new(vec![silent, leader(json!([]))], "idle_timeout_minutes = 1");
    w.say("hello");
    w.wait("silence", |s| s["harness"].as_array().unwrap().iter().any(|h| h["name"] == "fake1" && h["status"] == "limited"));
    w.wait("an answer", |s| s["message"].as_array().unwrap().iter().any(|m| m["text"] == "Hello user."));
}

/// Mission after mission: nothing may pile up. ROLICA_SOAK sets how many.
#[test]
#[ignore = "slow"]
fn soak() {
    let n: usize = std::env::var("ROLICA_SOAK").ok().and_then(|n| n.parse().ok()).unwrap_or(30);
    let plan = json!([task("one", "dev", &[], &[]), task("two", "dev", &[], &[]), task("check", "qa", &["one", "two"], &[])]);
    let mut rules = leader(plan);
    for k in ["one", "two"] {
        rules.push(json!({"match":format!("KEY={k} "),"steps":[{"sh":format!("date +%N > {k}.txt; seq 3000; head -c 300000 /dev/zero > $TMPDIR/junk")}, report(json!({}))]}));
    }
    rules.push(json!({"match":"KEY=check","steps":[pass()]}));
    let w = World::new(vec![rules], "");
    let pid = w.server.as_ref().unwrap().id();
    let size = |p: &str| sh(w.path(), &format!("du -sk {p} | cut -f1")).parse::<u64>().unwrap() / 1024;
    for i in 0..n {
        w.say("plan");
        let s = w.wait("a plan", |s| s["mission"].as_array().unwrap().iter().filter(|m| m["status"] == "awaiting_approval").count() == 1);
        let m = s["mission"].as_array().unwrap().iter().find(|m| m["status"] == "awaiting_approval").unwrap()["id"].as_str().unwrap().to_string();
        w.post(&format!("/api/missions/{m}/approve"), json!({"version":1})).unwrap();
        let find = |s: &Value| s["mission"].as_array().unwrap().iter().find(|x| x["id"] == m.as_str()).unwrap().clone();
        let s = w.wait("review", |s| find(s)["status"] == "in_review");
        w.merge(&find(&s)).unwrap();
        if (i + 1) % (n / 6).max(1) == 0 {
            let cpu = || -> u64 {
                let s = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
                s.rsplit(')').next().unwrap().split_whitespace().skip(11).take(2).map(|x| x.parse::<u64>().unwrap()).sum()
            };
            let q = Instant::now();
            let bytes = w.get("/api/state").to_string().len();
            let state = q.elapsed();
            let c = cpu();
            std::thread::sleep(Duration::from_secs(5));
            println!("     state {} KB in {state:?}; idle {:.1}% of one core", bytes / 1024, (cpu() - c) as f64 / 5.0);
            let st = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap();
            let get = |k: &str| st.lines().find(|l| l.starts_with(k)).unwrap().split_whitespace().nth(1).unwrap().parse::<u64>().unwrap();
            println!(
                "{:>3} missions: {} MB memory, {} threads, {} files open, db {} MB, runs {} MB, worktrees {} MB in {}, {} branches",
                i + 1,
                get("VmRSS") / 1024,
                get("Threads"),
                std::fs::read_dir(format!("/proc/{pid}/fd")).unwrap().count(),
                size("rolica/data/rolica.db"),
                size("rolica/data/runs"),
                size("rolica/data/worktrees"),
                std::fs::read_dir(w.path().join("rolica/data/worktrees")).unwrap().count(),
                sh(&w.repo(), "git branch | wc -l"),
            );
        }
    }
    // Every mission can still be reached, page by page.
    let s = w.get("/api/state");
    let mut seen = s["mission"].as_array().unwrap().len();
    let mut next = s["older"][&w.project].clone();
    while let Some(before) = next.as_str() {
        let page = w.get(&format!("/api/projects/{}/missions?before={before}", w.project));
        seen += page["mission"].as_array().unwrap().len();
        assert_eq!(page["task"].as_array().unwrap().len(), 3 * page["mission"].as_array().unwrap().len());
        next = page["older"].clone();
    }
    assert_eq!(seen, n);
    w.hold();
}

/// With too little room nothing starts, and the user is told why.
#[test]
fn a_nearly_full_disk_stops_new_work() {
    let w = World::new(vec![leader(json!([]))], "min_free_mb = 1000000000\n");
    w.say("hello");
    w.wait("the reason", |s| s["project"][0]["leader_note"].as_str().unwrap().contains("ổ đĩa sắp đầy"));
    assert!(w.get("/api/state")["run"].as_array().unwrap().is_empty());
}

/// The project may live on another disk than Rolica's data. ROLICA_SMALL_DISK names a folder on a small one.
#[test]
#[ignore = "needs a small disk"]
fn the_disk_of_the_project_counts() {
    let small = PathBuf::from(std::env::var("ROLICA_SMALL_DISK").unwrap());
    let mut w = World::new(vec![leader(json!([]))], "min_free_mb = 100\n");
    let own = w.project.clone();
    sh(&small, "git init -q -b main r && cd r && git -c user.name=T -c user.email=t@example.com commit -q --allow-empty -m init");
    w.project = w.post("/api/projects", json!({"path":small.join("r")})).unwrap()["id"].as_str().unwrap().into();
    w.say("hello");
    let id = w.project.clone();
    let find = |s: &Value, id: &str| s["project"].as_array().unwrap().iter().find(|p| p["id"] == id).unwrap().clone();
    w.wait("the reason", |s| find(s, &id)["leader_note"].as_str().unwrap().contains("ổ đĩa sắp đầy"));
    w.project = own;
    w.say("hello");
    w.wait("an answer from the other project", |s| s["message"].as_array().unwrap().iter().any(|m| m["text"] == "Hello user."));
}

/// Whatever goes wrong in Git during a merge, the user can press the button again.
#[test]
fn a_failed_merge_can_be_repeated() {
    let mut rules = leader(json!([task("one", "dev", &[], &[]), task("check", "qa", &["one"], &[])]));
    rules.push(json!({"match":"KEY=one","steps":[{"write":["one.txt","1"]}, report(json!({}))]}));
    rules.push(json!({"match":"KEY=check","steps":[pass()]}));
    let w = World::new(vec![rules], "");
    w.begin();
    let m = w.review();
    for (break_it, mend_it) in [
        ("mv .git/HEAD .git/HEAD.away", "mv .git/HEAD.away .git/HEAD"),
        ("touch .git/index.lock", "rm .git/index.lock"),
        ("echo mine > one.txt", "rm one.txt"),
    ] {
        sh(&w.repo(), break_it);
        let e = w.merge(&m).unwrap_err();
        assert!(!e.is_empty());
        sh(&w.repo(), mend_it);
        assert_eq!(w.get("/api/state")["mission"][0]["status"], "in_review", "after `{break_it}`: {e}");
    }
    w.merge(&m).unwrap();
    assert_eq!(sh(&w.repo(), "cat one.txt"), "1");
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
    std::fs::rename(w.repo(), &away).unwrap();
    let approve = || w.post(&format!("/api/missions/{id}/approve"), json!({"version":1}));
    let e = approve().unwrap_err();
    assert!(e.contains("không thấy kho Git"), "{e}");
    std::fs::rename(&away, w.repo()).unwrap();
    approve().unwrap();
    w.wait("an agent", |s| World::task(s, "one")["status"] == "running");
    std::thread::sleep(Duration::from_millis(700));
    std::fs::rename(w.repo(), &away).unwrap();
    w.wait("the reason", |s| World::task(s, "one")["waiting"].as_str().unwrap().contains("không thấy kho Git"));
    std::fs::rename(&away, w.repo()).unwrap();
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

/// The user commits the file a blocked task was missing. When the leader tries again, the agent finds it.
#[test]
fn a_retry_sees_new_commits_of_the_base() {
    let mut rules = leader(json!([task("one", "dev", &[], &[]), task("check", "qa", &["one"], &[])]));
    rules.insert(0, json!({"match":"Nothing is happening on","steps":[{"mcp":["retry_task",{"mission_id":"$mission","task":"one","guidance":"The file is there now."}]},{"say":"Trying again."}]}));
    rules.push(json!({"match":"KEY=one[\\s\\S]*The file is there now","steps":[{"sh":"cat sample.txt > one.txt"}, report(json!({}))]}));
    rules.push(json!({"match":"KEY=one","steps":[report(json!({"status":"blocked","summary":"sample.txt is missing."}))]}));
    rules.push(json!({"match":"KEY=check","steps":[pass()]}));
    let w = World::new(vec![rules], "");
    w.begin();
    w.wait("a blocked task", |s| World::task(s, "one")["status"] == "blocked");
    sh(&w.repo(), "echo sample > sample.txt && git add sample.txt && git commit -qm sample");
    let m = w.review();
    let d = w.get(&format!("/api/missions/{}/diff", m["id"].as_str().unwrap()))["diff"].as_str().unwrap().to_string();
    assert!(d.contains("one.txt") && !d.contains("b/sample.txt"), "the review shows the team's work only: {d}");
    w.merge(&m).unwrap();
    assert_eq!(sh(&w.repo(), "cat one.txt"), "sample");
}

/// The project's own tests were red before anybody started. The team is not blamed for that,
/// is still held to the checks that work, and the user sees the truth in review.
#[test]
fn a_check_that_was_broken_before() {
    let mut rules = leader(json!([task("one", "dev", &[], &[]), task("check", "qa", &["one"], &[])]));
    rules.push(json!({"match":"KEY=one[\\s\\S]*fails with your change","steps":[{"sh":"rm bad.txt"}, report(json!({}))]}));
    rules.push(json!({"match":"KEY=one","steps":[{"write":["one.txt","1"]},{"write":["bad.txt","1"]}, report(json!({}))]}));
    rules.push(json!({"match":"KEY=check[\\s\\S]*Already failing before this mission changed anything: `echo old trouble","steps":[pass()]}));
    let w = World::new(vec![rules], "");
    w.post(&format!("/api/projects/{}", w.project), json!({"checks":["echo old trouble; test -e never.txt","test ! -e bad.txt"]})).unwrap();
    w.begin();
    let m = w.review();
    let s = w.get("/api/state");
    assert_eq!(World::runs(&s, "one").len(), 2, "sent back once, for the check it broke itself");
    let ok: Vec<bool> = m["checks"].as_array().unwrap().iter().map(|c| c["ok"].as_bool().unwrap()).collect();
    assert_eq!(ok, [false, true]);
    assert_eq!(m["broken_before"], json!(["echo old trouble; test -e never.txt"]));
    let told = s["message"].as_array().unwrap().iter().filter(|m| m["text"].as_str().unwrap().contains("từ trước khi đội sửa gì")).count();
    assert_eq!(told, 1);
    w.hold();
}

/// A check that was red already does not hide what the team breaks on top of it.
#[test]
fn new_trouble_in_a_check_that_was_broken_before() {
    let mut rules = leader(json!([task("one", "dev", &[], &[]), task("check", "qa", &["one"], &[])]));
    rules.push(json!({"match":"KEY=one[\\s\\S]*adds failures[\\s\\S]*FAIL: test_new[\\s\\S]*older failures are not yours","steps":[{"sh":"rm bad.txt"}, report(json!({}))]}));
    rules.push(json!({"match":"KEY=one","steps":[{"write":["one.txt","1"]},{"write":["bad.txt","1"]}, report(json!({}))]}));
    rules.push(json!({"match":"KEY=check","steps":[pass()]}));
    let w = World::new(vec![rules], "");
    let check = "echo FAIL: test_old; test -e bad.txt && echo FAIL: test_new; echo Ran in $(date +%N)s; exit 1";
    w.post(&format!("/api/projects/{}", w.project), json!({"checks":[check]})).unwrap();
    w.begin();
    let m = w.review();
    assert_eq!(World::runs(&w.get("/api/state"), "one").len(), 2, "sent back once");
    assert_eq!((&m["checks"][0]["ok"], &m["checks"][0]["new"]), (&json!(false), &json!([])));
}

/// Nobody can tell by the output whether the work made a broken check worse. A reviewer is told to find out,
/// can unpack the old version to compare, and what it finds goes back to the author.
#[test]
fn a_reviewer_judges_what_the_output_does_not_tell() {
    let mut rules = leader(json!([task("one", "dev", &[], &[]), task("check", "qa", &["one"], &[])]));
    rules.push(json!({"match":"KEY=one[\\s\\S]*It broke more","steps":[{"sh":"rm bad.txt"}, report(json!({}))]}));
    rules.push(json!({"match":"KEY=one","steps":[{"write":["one.txt","1"]},{"write":["bad.txt","1"]}, report(json!({}))]}));
    rules.push(json!({"match":"KEY=check[\\s\\S]*Judge these checks[\\s\\S]*You reviewed this before","steps":[pass()]}));
    rules.push(json!({"match":"KEY=check[\\s\\S]*Judge these checks","steps":[
        {"sh":"mkdir -p \"$TMPDIR/before\" && git archive HEAD~1 | tar -x -C \"$TMPDIR/before\" && ls \"$TMPDIR/before\" && echo unpacked"},
        report(json!({"verdict":"changes_requested","findings":[{"severity":"High","title":"It broke more","line":null}]}))]}));
    let w = World::new(vec![rules], "");
    w.post(&format!("/api/projects/{}", w.project), json!({"checks":["echo no luck; exit 1"]})).unwrap();
    w.begin();
    let m = w.review();
    let s = w.get("/api/state");
    assert_eq!((World::runs(&s, "one").len(), World::runs(&s, "check").len()), (2, 2));
    let log = w.get(&format!("/api/runs/{}/log", World::runs(&s, "check")[0]["id"].as_str().unwrap())).to_string();
    assert!(log.contains("unpacked"), "{log}");
    assert!(m["checks"][0]["unclear"] == true && m["checks"][0]["new"] == json!([]));
}

/// A CLI that is not there: the user learns how to install it, and it is usable right after, without a restart.
#[test]
fn a_missing_cli_can_be_installed_later() {
    let cli = format!("{}/target/e2e/cli-{}", env!("CARGO_MANIFEST_DIR"), std::process::id());
    let _ = std::fs::remove_file(&cli);
    let w =
        World::new(vec![leader(json!([]))], &format!("[harness.later]\ncommand = {cli:?}\ninstall = \"get-it now\"\nlogin_args = [\"signin\"]\n"));
    let login = || {
        let o = Command::new(BIN)
            .args(["login", "later"])
            .env("ROLICA_HOME", w.path().join("rolica"))
            .env("HOME", w.path().join("home"))
            .output()
            .unwrap();
        (o.status.success(), String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr))
    };
    let state = || w.get("/api/state")["harness"].as_array().unwrap().iter().find(|h| h["name"] == "later").unwrap().clone();
    let (ok, said) = login();
    assert!(!ok && said.contains("get-it now") && !said.contains("os error"), "{said}");
    assert_eq!((&state()["status"], &state()["install"]), (&json!("missing"), &json!("get-it now")));
    std::fs::write(&cli, "#!/bin/sh\ncase $1 in --version) echo 1.2.3;; signin) echo welcome;; esac\n").unwrap();
    sh(w.path(), &format!("chmod +x '{cli}'"));
    let (ok, said) = login();
    std::fs::remove_file(&cli).unwrap();
    assert!(ok && said.contains("welcome"), "{said}");
    assert_eq!((&state()["status"], &state()["version"]), (&json!("ok"), &json!("1.2.3")));
}

/// Something holds Git's lock while finished work is merged. It is merged a little later, without asking the agent again.
#[test]
fn a_locked_repository_costs_no_second_run() {
    let mut rules = leader(json!([task("one", "dev", &[], &[]), task("check", "qa", &["one"], &[])]));
    rules.push(json!({"match":"KEY=one","steps":[{"write":["one.txt","1"]}, report(json!({}))]}));
    rules.push(json!({"match":"KEY=check","steps":[pass()]}));
    let w = World::new(vec![rules], "");
    w.post(&format!("/api/projects/{}", w.project), json!({"checks":["sleep 2"]})).unwrap();
    w.begin();
    let s = w.wait("the check", |s| World::task(s, "one")["status"] == "integrating");
    let dir = s["mission"][0]["worktree"].as_str().unwrap().to_string();
    let lock = PathBuf::from(sh(Path::new(&dir), "git rev-parse --git-dir").trim()).join("index.lock");
    std::fs::write(&lock, "").unwrap();
    let t = Instant::now();
    while !w.log().contains("could not be merged, trying again") {
        assert!(t.elapsed() < Duration::from_secs(20), "{}", w.log());
        std::thread::sleep(Duration::from_millis(50));
    }
    std::fs::remove_file(&lock).unwrap();
    w.review();
    assert_eq!(World::runs(&w.get("/api/state"), "one").len(), 1);
}

/// Rolica dies while it looks at the version without the change. The change is still there afterwards.
#[test]
fn work_survives_a_crash_during_the_comparison() {
    let mut rules = leader(json!([task("one", "dev", &[], &[]), task("check", "qa", &["one"], &[])]));
    rules.push(json!({"match":"KEY=one[\\s\\S]*restarted","steps":[{"sh":"cp one.txt kept.txt"}, report(json!({}))]}));
    rules.push(json!({"match":"KEY=one","steps":[{"write":["one.txt","precious"]}, report(json!({}))]}));
    rules.push(json!({"match":"KEY=check","steps":[pass()]}));
    let mut w = World::new(vec![rules], "");
    let check = "test -e one.txt && { echo FAIL: old; exit 1; }; echo FAIL: old; sleep 3; exit 1";
    w.post(&format!("/api/projects/{}", w.project), json!({"checks":[check]})).unwrap();
    w.begin();
    // The older version is on show once the file is gone from the worktree again. Rolica dies that
    // very moment, or a little later, with Git still at work.
    let s = w.wait("the check", |s| World::task(s, "one")["status"] == "integrating");
    let file = Path::new(World::task(&s, "one")["worktree"].as_str().unwrap()).join("one.txt");
    let t = Instant::now();
    while file.exists() {
        assert!(t.elapsed() < Duration::from_secs(30));
    }
    std::thread::sleep(Duration::from_millis(std::process::id() as u64 % 4 * 3));
    w.kill();
    // As after a power cut: Git was writing in the worktree of the task and in that of the mission.
    let mission = PathBuf::from(s["mission"][0]["worktree"].as_str().unwrap());
    let git = |d: &Path| PathBuf::from(sh(d, "git rev-parse --git-dir").trim());
    for d in [file.parent().unwrap(), &mission] {
        // Unless Git is really still at it.
        let _ = std::fs::OpenOptions::new().write(true).create_new(true).open(git(d).join("index.lock"));
    }
    std::fs::write(git(&mission).join("index"), "DIRC").unwrap();
    std::fs::write(mission.join("one.txt"), "half a mer").unwrap();
    std::fs::write(mission.join("base.txt"), "half a mer").unwrap();
    std::fs::write(w.repo().join(".git/index.lock"), "").unwrap();
    w.start();
    let m = w.review();
    assert!(w.repo().join(".git/index.lock").exists(), "the user's own lock is not ours to remove");
    std::fs::remove_file(w.repo().join(".git/index.lock")).unwrap();
    w.merge(&m).unwrap();
    assert_eq!(sh(&w.repo(), "cat kept.txt"), "precious");
}

/// A check may print without end or leave a server running. Neither fills the memory nor holds up the work.
#[test]
fn a_check_that_does_not_know_when_to_stop() {
    let mut rules = leader(json!([task("one", "dev", &[], &[]), task("check", "qa", &["one"], &[])]));
    rules.push(json!({"match":"KEY=one","steps":[{"write":["one.txt","1"]}, report(json!({}))]}));
    rules.push(json!({"match":"KEY=check","steps":[pass()]}));
    let w = World::new(vec![rules], "");
    w.post(
        &format!("/api/projects/{}", w.project),
        json!({"checks":["(yes background & sleep 600 & ) ; head -c 300000000 /dev/zero | tr '\\0' x; echo; echo the end"]}),
    )
    .unwrap();
    w.begin();
    let m = w.review();
    assert!(m["checks"][0]["ok"] == true && m["checks"][0]["output"].as_str().unwrap().len() < 7000, "{}", m["checks"][0]["output"]);
    let st = std::fs::read_to_string(format!("/proc/{}/status", w.server.as_ref().unwrap().id())).unwrap();
    let peak: u64 = st.lines().find(|l| l.starts_with("VmHWM")).unwrap().split_whitespace().nth(1).unwrap().parse().unwrap();
    assert!(peak < 200_000, "{peak} KB at most");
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
    w.post(&format!("/api/missions/{id}/cancel"), json!({})).unwrap();
    assert!(w.get("/api/state")["question"][0]["answer"].is_string());
}

/// Git had merged, but Rolica was stopped before it could write that down. Also what happens
/// when the user merges the branch by hand.
#[test]
fn a_merge_that_already_happened() {
    let mut rules = leader(json!([task("one", "dev", &[], &[]), task("check", "qa", &["one"], &[])]));
    rules.insert(0, json!({"match":"asks for changes","steps":[{"say":"It is meant to be so."}]}));
    rules.push(json!({"match":"KEY=one","steps":[{"write":["one.txt","1"]}, report(json!({}))]}));
    rules.push(json!({"match":"KEY=check","steps":[pass()]}));
    let w = World::new(vec![rules], "");
    w.begin();
    let m = w.review();
    // A remark that only needs an answer gives the mission back to the user.
    w.post(&format!("/api/missions/{}/changes", m["id"].as_str().unwrap()), json!({"text":"why?"})).unwrap();
    w.wait("the answer", |s| s["message"].as_array().unwrap().iter().any(|m| m["text"] == "It is meant to be so."));
    let m = w.review();
    sh(&w.repo(), &format!("git merge -q --no-edit {}", m["review_commit"].as_str().unwrap()));
    let before = sh(&w.repo(), "git rev-parse HEAD");
    w.merge(&m).unwrap();
    let s = w.get("/api/state");
    assert_eq!((s["mission"][0]["status"].as_str(), sh(&w.repo(), "git rev-parse HEAD")), (Some("merged"), before));
}

/// Installing a new version replaces the program of a running Rolica. Its team goes on.
#[test]
fn the_program_is_replaced_while_it_runs() {
    let mut rules = leader(json!([task("one", "dev", &[], &[]), task("check", "qa", &["one"], &[])]));
    rules.push(json!({"match":"KEY=one","steps":[{"write":["one.txt","1"]}, report(json!({}))]}));
    rules.push(json!({"match":"KEY=check","steps":[pass()]}));
    let mut w = World::new(vec![rules], "");
    w.kill();
    let exe = w.path().join("rolica-bin");
    std::fs::copy(BIN, &exe).unwrap();
    w.start_as(&exe);
    let new = w.path().join("new");
    std::fs::copy(BIN, &new).unwrap();
    std::fs::rename(&new, &exe).unwrap();
    w.begin();
    let m = w.review();
    w.merge(&m).unwrap();
}

/// The disk fills up while agents work, and space comes back later. Needs a small disk of its own:
/// unshare -Urm sh -c 'mount -t tmpfs -o size=80m none target/e2e && cargo test --test e2e full_disk -- --ignored'
#[test]
#[ignore = "needs a small disk"]
fn a_full_disk_only_delays_the_work() {
    let size: u64 = sh(Path::new(env!("CARGO_MANIFEST_DIR")), "df --output=size target/e2e | tail -1").trim().parse().unwrap();
    assert!(size < 200_000, "this would fill a real disk");
    let mut rules =
        leader(json!([task("one", "dev", &[], &["one.txt"]), task("two", "dev", &["one"], &["two.txt"]), task("check", "qa", &["two"], &[])]));
    for k in ["one", "two"] {
        rules.push(
            json!({"match":format!("KEY={k} "),"steps":[{"say":"working"},{"sleep":1500},{"sh":format!("echo {k} > {k}.txt")}, report(json!({}))]}),
        );
    }
    rules.push(json!({"match":"KEY=check","steps":[pass()]}));
    let mut w = World::new(vec![rules], "min_free_mb = 5\n");
    w.begin();
    let _ = sh(w.path(), "cat /dev/zero > filler 2>/dev/null; true");
    println!("full: {}", sh(w.path(), "df -h . | tail -1"));
    std::thread::sleep(Duration::from_secs(8));
    assert!(w.server.as_mut().unwrap().try_wait().unwrap().is_none(), "Rolica died: {}", w.log());
    println!(
        "while full: {}",
        w.get("/api/state")["task"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| format!("{} {} a{} {}; ", t["key"], t["status"], t["attempts"], t["waiting"]))
            .collect::<String>()
    );
    std::fs::remove_file(w.path().join("filler")).unwrap();
    let m = w.review();
    let s = w.get("/api/state");
    assert_eq!(World::task(&s, "one")["attempts"], 0, "a full disk is not the agent's failure");
    assert!(s["run"].as_array().unwrap().iter().all(|r| r["status"] != "running" || r["role"] == "leader"), "a run was left open");
    w.merge(&m).unwrap();
    assert_eq!(sh(&w.repo(), "cat one.txt two.txt").split_whitespace().collect::<Vec<_>>(), ["one", "two"]);
    println!("{}", w.log());
}

/// Everyone finishes at the same moment, and every landing makes the others start over.
/// Each must still get its turn, without doing the work again.
#[test]
fn a_crowd_lands() {
    const N: usize = 9;
    let keys: Vec<String> = (0..N).map(|i| format!("t{i}")).collect();
    let mut tasks: Vec<Value> = keys.iter().map(|k| task(k, "dev", &[], &[&format!("{k}.txt")])).collect();
    tasks.push(task("check", "qa", &keys.iter().map(String::as_str).collect::<Vec<_>>(), &[]));
    let mut rules = leader(json!(tasks));
    rules.push(json!({"match":"KEY=check","steps":[pass()]}));
    rules.extend(
        keys.iter().map(|k| json!({"match":format!("KEY={k} "),"steps":[{"write":[format!("{k}.txt"),"x"]},{"sleep":500}, report(json!({}))]})),
    );
    let w = World::new(vec![rules], &format!("max_agents = {N}\n"));
    w.post(&format!("/api/projects/{}", w.project), json!({"checks":["sleep 0.3; test -e base.txt"]})).unwrap();
    w.begin();
    let m = w.review();
    let s = w.get("/api/state");
    for k in &keys {
        assert_eq!(World::runs(&s, k).len(), 1, "{k} was done again: {}", w.log());
    }
    w.merge(&m).unwrap();
    assert!(keys.iter().all(|k| w.repo().join(format!("{k}.txt")).exists()));
}

/// Many agents at once, all of them talkative.
/// ROLICA_HOLD=1 waits before the plan is approved and prints a link, to look at the UI meanwhile.
/// cargo test --release --test e2e load -- --ignored --nocapture
#[test]
#[ignore = "takes a while and a lot of the machine"]
fn load() {
    const N: usize = 24;
    let mut tasks: Vec<Value> = (0..N * 2)
        .map(|i| {
            let dep = format!("t{}", i.wrapping_sub(N));
            task(&format!("t{i}"), "dev", if i < N { vec![] } else { vec![dep.as_str()] }.as_slice(), &[&format!("dir{i}/f.txt")])
        })
        .collect();
    let all: Vec<String> = (0..N * 2).map(|i| format!("t{i}")).collect();
    tasks.push(task("check", "qa", &all.iter().map(String::as_str).collect::<Vec<_>>(), &[]));
    let mut rules = leader(json!(tasks));
    rules.push(json!({"match":"KEY=check","steps":[pass()]}));
    for i in 0..N * 2 {
        let mut steps = vec![];
        for n in 0..60 {
            steps.push(json!({"say":format!("Đang xem phần {n} của việc {i}, đọc tệp và ghi lại những gì cần nhớ. ")}));
            steps.push(json!({"sleep":120}));
            if n % 10 == 0 {
                steps.push(json!({"sh":"seq 200"}));
            }
        }
        steps.extend([json!({"write":[format!("dir{i}/f.txt"),"x"]}), report(json!({}))]);
        rules.push(json!({"match":format!("KEY=t{i} "),"steps":steps}));
    }
    let w = World::new(vec![rules], &format!("max_agents = {N}\n"));
    let id = w.plan();
    w.hold();
    let pid = w.server.as_ref().unwrap().id();
    let cpu = || {
        let s = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
        let f: Vec<u64> = s.rsplit(')').next().unwrap().split_whitespace().skip(11).take(2).map(|x| x.parse().unwrap()).collect();
        f[0] + f[1]
    };
    let (t, c) = (Instant::now(), cpu());
    w.post(&format!("/api/missions/{id}/approve"), json!({"version":1})).unwrap();
    let (mut most, mut waits, mut rss) = (0, vec![], 0);
    loop {
        let q = Instant::now();
        let s = w.get("/api/state");
        waits.push((q.elapsed(), t.elapsed()));
        most = most.max(s["run"].as_array().unwrap().iter().filter(|r| r["status"] == "running").count());
        let st = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap();
        rss = rss.max(st.lines().find(|l| l.starts_with("VmRSS")).unwrap().split_whitespace().nth(1).unwrap().parse::<u64>().unwrap());
        if s["mission"][0]["status"] == "in_review" {
            if let Ok(f) = std::env::var("ROLICA_DUMP") {
                std::fs::write(f, s.to_string()).unwrap();
            }
            break;
        }
        assert!(t.elapsed() < Duration::from_secs(240), "too slow: {}", w.log());
        std::thread::sleep(Duration::from_millis(200));
    }
    println!("{}", w.log());
    let took = t.elapsed().as_secs_f64();
    waits.sort();
    let (slowest, at) = *waits.last().unwrap();
    let usual = waits[waits.len() / 2].0;
    println!(
        "{} runs in {took:.1}s, {most} at once; daemon {} MB at most, {:.0}% of one core; state takes {usual:?}, at worst {slowest:?} (after {at:?})",
        N * 2 + 1,
        rss / 1024,
        (cpu() - c) as f64 / took
    );
    assert!(most >= N && slowest < Duration::from_millis(500), "{most} {slowest:?}");
    if std::env::var_os("ROLICA_HOLD").is_some() {
        while w.path().join("go").exists() {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// The real CLIs against a scripted model: no account, no quota, but their true protocol,
/// tools and MCP client inside the true sandbox. Point ROLICA_TEST_CLIS at a folder with
/// the binaries, then: cargo test --test e2e real_clis -- --ignored --nocapture
#[test]
#[ignore = "needs the CLIs"]
fn real_clis() {
    let bin = PathBuf::from(std::env::var("ROLICA_TEST_CLIS").expect("ROLICA_TEST_CLIS"));
    let only = std::env::var("ROLICA_TEST_ONLY").unwrap_or_default();
    let mut failed = vec![];
    for cli in ["codex", "opencode", "copilot"] {
        if !bin.join(cli).exists() || !(only.is_empty() || only == cli) {
            println!("{cli}: skipped");
            continue;
        }
        let r = std::panic::catch_unwind(|| real_cli(cli, &bin.join(cli)));
        println!("{cli}: {}", if r.is_ok() { "ok" } else { "FAILED" });
        if r.is_err() {
            failed.push(cli);
        }
    }
    assert!(failed.is_empty(), "{failed:?}");
}

fn real_cli(cli: &str, command: &Path) {
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let mut plan = json!([
        task("one", "real-dev", &[], &["one.txt"]),
        task("silent", "real-dev", &[], &["silent.txt"]),
        task("check", "real-check", &["one", "silent"], &[]),
        task("spent", "real-dev", &["check"], &["spent.txt"]),
        task("final", "qa", &["spent"], &[])
    ]);
    plan[1]["brief"] = json!("KEY=silent NOREPORT Make the file, but forget to report at first.");
    plan[3]["brief"] = json!("KEY=spent LIMIT WAIT Make the file; the quota of this CLI runs out.");
    let mut rules = leader(plan);
    rules.push(json!({"match":"KEY=final","steps":[report(json!({"verdict":"pass"}))]}));
    rules.push(json!({"match":"KEY=spent","steps":[{"write":["spent.txt","by the other"]}, report(json!({}))]}));
    let url = format!("http://127.0.0.1:{port}/v1");
    let mut config = format!("[harness.{cli}]\ncommand = {command:?}\nenabled = true\nlogin_check = []\n");
    if cli == "copilot" {
        config += &format!("[harness.copilot.env]\nCOPILOT_PROVIDER_BASE_URL = {url:?}\nCOPILOT_MODEL = \"mock\"\nCOPILOT_OFFLINE = \"true\"\n");
    }
    let w = World::prepare(vec![rules], &config, |d| {
        for (name, access, gate) in [("real-dev", "write", false), ("real-check", "verify", true)] {
            let body = "## Mission\nDo what the brief says, exactly as written there.\n\n## Method\nWrite the file, look at it, then report what you did.\n\n## Quality bar\nThe file exists and holds what was asked for.\n\n## Limits\nTouch nothing else in the repository.\n";
            let head = format!(
                "+++\nname = {name:?}\ntitle = {name:?}\ndescription = \"Used by a test that drives a real CLI; not for anything else.\"\naccess = {access:?}\ngate = {gate}\nharnesses = [{cli:?}]\n+++\n\n"
            );
            std::fs::write(d.join(format!("rolica/config/roles/{name}.md")), head + body).unwrap();
        }
        let h = d.join("home");
        for p in [".codex", ".config/opencode", ".copilot"] {
            std::fs::create_dir_all(h.join(p)).unwrap();
        }
        std::fs::write(h.join(".codex/config.toml"), format!("model = \"mock\"\nmodel_provider = \"mock\"\n[model_providers.mock]\nname = \"mock\"\nbase_url = {url:?}\nwire_api = \"responses\"\nrequest_max_retries = 0\nstream_max_retries = 0\n")).unwrap();
        std::fs::write(h.join(".config/opencode/opencode.json"), json!({"model":"mock/mock","small_model":"mock/mock","autoupdate":false,"provider":{"mock":{"npm":"@ai-sdk/openai-compatible","name":"mock","options":{"baseURL":url,"apiKey":"x"},"models":{"mock":{"name":"mock","tool_call":true}}}}}).to_string()).unwrap();
    });
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/mock_model.py");
    let mut model = Command::new("python3").arg(script).arg(port.to_string()).arg(w.path().join("model.log")).spawn().unwrap();
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let id = w.begin();
        w.review();
        let s = w.get("/api/state");
        for key in ["one", "silent", "check"] {
            // Another CLI is asked first to check this one's work, and has nothing to say here.
            let run = World::runs(&s, key).pop().unwrap();
            assert_eq!((run["harness"].as_str(), run["status"].as_str()), (Some(cli), Some("completed")), "{key}: {run}");
            let u = &run["usage"];
            assert!(u["tool_calls"].as_u64().unwrap() >= 2 && u["output_tokens"].as_u64().unwrap() >= 21, "{key}: {u}");
            assert_ne!(run["session"], "", "{key}");
            let log = w.get(&format!("/api/runs/{}/log", run["id"].as_str().unwrap())).to_string();
            assert!(log.contains("made-by-") && !log.contains("PRIVATE"), "{key}: {log}");
        }
        let spent = World::runs(&s, "spent");
        assert_eq!((spent[0]["status"].as_str(), spent[1]["harness"].as_str()), (Some("handed_off"), Some("fake1")), "{spent:?}");
        let d = w.get(&format!("/api/missions/{id}/diff"))["diff"].as_str().unwrap().to_string();
        assert!(d.contains("+made-by-one") && d.contains("+made-by-silent") && !d.contains("made-by-check"), "{d}");
    }));
    let _ = model.kill();
    let _ = model.wait();
    if let Err(e) = r {
        println!("{}", std::fs::read_to_string(w.path().join("model.log")).unwrap_or_default());
        println!("{}", w.log());
        std::panic::resume_unwind(e);
    }
}

/// A verdict counts only for the version it was given on.
#[test]
fn verdicts_follow_the_work() {
    let mut rules = leader(json!([task("one", "dev", &[], &["one.txt"]), task("quick", "qa", &["one"], &[]), task("slow", "tqa", &["one"], &[])]));
    rules.extend([
        json!({"match":"KEY=one[\\s\\S]*asked for changes","steps":[{"write":["one.txt","fixed"]}, report(json!({}))]}),
        json!({"match":"KEY=one","steps":[{"write":["one.txt","broken"]}, report(json!({}))]}),
        json!({"match":"KEY=quick","times":1,"steps":[{"sleep":1000}, report(json!({"verdict":"changes_requested","findings":[{"severity":"high","title":"wrong","file":"one.txt"}]}))]}),
        json!({"match":"KEY=quick","steps":[pass()]}),
        json!({"match":"KEY=slow","times":1,"steps":[{"sleep":8000}, pass()]}),
        json!({"match":"KEY=slow","steps":[{"sh":"grep -q fixed one.txt"}, pass()]}),
    ]);
    let w = World::new(vec![rules], "");
    w.begin();
    let s = w.wait("the fix, while the slow reviewer still reads", |s| {
        World::runs(s, "one").len() == 2
            && World::task(s, "one")["status"] == "done"
            && World::runs(s, "slow").iter().any(|r| r["status"] == "running")
    });
    assert_eq!(World::runs(&s, "slow").len(), 1);
    w.review();
    let runs = World::runs(&w.get("/api/state"), "slow");
    assert_eq!(runs.len(), 2, "the old verdict was dropped");
    assert!(runs[1]["final_text"].as_str().unwrap().contains("exit Some(0)"), "{}", runs[1]);
}

/// Links and odd names must not get past the engine, which is not confined itself.
#[test]
fn tricks_with_files_are_refused() {
    let mut rules = leader(json!([task("one", "dev", &[], &[]), task("check", "verifier", &["one"], &[])]));
    let key = format!("ghp_{}", "a".repeat(36));
    rules.extend([
        json!({"match":"KEY=one[\\s\\S]*real credential","steps":[{"sh":"rm -f *.key"}, report(json!({}))]}),
        json!({"match":"KEY=one[\\s\\S]*outside the repository","steps":[{"sh":format!("rm -r .rolica; printf %s {key} > 'a\"b\tc.key'")}, report(json!({}))]}),
        json!({"match":"KEY=one","steps":[{"sh":"mkdir -p .rolica/context && ln -s ../../../../../../victim.md .rolica/context/x.md; echo 1 > one.txt"}, report(json!({}))]}),
        json!({"match":"KEY=check","steps":[pass()]}),
    ]);
    let w = World::new(vec![rules], "");
    std::fs::write(w.path().join("victim.md"), "untouched").unwrap();
    let id = w.begin();
    w.review();
    assert_eq!(World::runs(&w.get("/api/state"), "one").len(), 3);
    assert_eq!(sh(w.path(), "cat victim.md"), "untouched");
    let d = w.get(&format!("/api/missions/{id}/diff"))["diff"].as_str().unwrap().to_string();
    assert!(d.contains("one.txt") && !d.contains("ghp_") && !d.contains("x.md"), "{d}");
}

/// Cancelling does not wait for project checks, and nothing comes back to life afterwards.
/// The second time it comes at the very moment the check is about to start.
#[test]
fn cancel_during_checks() {
    for (n, wait) in [500, 0].into_iter().enumerate() {
        let mut rules = leader(json!([task("one", "dev", &[], &[]), task("check", "verifier", &["one"], &[])]));
        rules.extend([
            json!({"match":"KEY=one","steps":[{"write":["one.txt","1"]}, report(json!({}))]}),
            json!({"match":"KEY=check","steps":[pass()]}),
        ]);
        let w = World::new(vec![rules], "");
        // A number of its own, so that other tests on this machine are not counted.
        let sleep = format!("sleep {}{n}", 100_000 + std::process::id());
        w.post(&format!("/api/projects/{}", w.project), json!({"checks":[sleep]})).unwrap();
        let id = w.begin();
        w.wait("the checks", |s| World::task(s, "one")["waiting"].as_str().unwrap_or("").contains("kiểm tra"));
        std::thread::sleep(Duration::from_millis(wait));
        let t = Instant::now();
        w.post(&format!("/api/missions/{id}/cancel"), json!({})).unwrap();
        assert!(t.elapsed() < Duration::from_secs(10), "{:?}", t.elapsed());
        assert_eq!(sh(w.path(), &format!("pgrep -fc '^{sleep}' || true")), "0");
        std::thread::sleep(Duration::from_secs(4));
        let s = w.get("/api/state");
        assert_eq!(s["mission"][0]["status"], "cancelled");
        assert_eq!(World::task(&s, "one")["status"], "cancelled");
        assert_eq!(sh(&w.repo(), "git worktree list | grep -c tsk_ || true"), "0");
    }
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
    let path = url.split_once(".localhost").unwrap().1.split_once('/').unwrap().1.to_string();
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
    w.post(&format!("/api/questions/{q}"), json!({"text":"The second"})).unwrap();
    assert!(call("wait_for_updates", json!({})).contains("The second"));
}
