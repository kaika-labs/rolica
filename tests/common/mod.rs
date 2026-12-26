//! A world of its own for a test: folders, settings, scripted agents and the real binary.
#![allow(dead_code)]
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

pub const BIN: &str = env!("CARGO_BIN_EXE_rolica");

pub struct World {
    pub dir: tempfile::TempDir,
    pub server: Option<Child>,
    pub url: String,
    pub token: String,
    pub project: String,
}

pub fn sh(dir: &Path, cmd: &str) -> String {
    let o = Command::new("sh").args(["-c", cmd]).current_dir(dir).output().unwrap();
    assert!(o.status.success(), "{cmd}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

pub fn git(dir: &Path, args: &str) -> String {
    let o = Command::new("git").args(args.split(' ')).current_dir(dir).output().unwrap();
    assert!(o.status.success(), "git {args}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

pub fn report(extra: Value) -> Value {
    let mut r = json!({"status":"done","summary":"The work is finished as asked."});
    r.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    json!({"mcp":["submit_report", r]})
}
pub fn pass() -> Value {
    report(json!({"verdict":"pass"}))
}
pub fn task(key: &str, role: &str, deps: &[&str], files: &[&str]) -> Value {
    json!({"key":key,"title":format!("Task {key}"),"role":role,"brief":format!("KEY={key} Do the thing this test describes, nothing else."),"depends_on":deps,"files":files,"difficulty":"normal"})
}
/// A leader that turns the first user message into this plan and submits when told to.
pub fn leader(tasks: Value) -> Vec<Value> {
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
    pub fn new(scripts: Vec<Vec<Value>>, config: &str) -> World {
        Self::prepare(scripts, config, |_| {})
    }
    /// `setup` may add files before the server starts.
    pub fn prepare(scripts: Vec<Vec<Value>>, config: &str, setup: impl Fn(&Path)) -> World {
        let root = PathBuf::from(BIN).parent().unwrap().join("../e2e");
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let dir = tempfile::Builder::new().prefix("w").tempdir_in(root).unwrap();
        let d = dir.path();
        for p in ["repo", "home/.ssh", "rolica/config/roles"] {
            std::fs::create_dir_all(d.join(p)).unwrap();
        }
        std::fs::write(d.join("home/.ssh/id"), "PRIVATE").unwrap();
        let r = d.join("repo");
        let put = |f: &str, t: &str| std::fs::write(r.join(f), t).unwrap();
        git(&r, "init -q");
        git(&r, "symbolic-ref HEAD refs/heads/main");
        git(&r, "config user.name T");
        git(&r, "config user.email t@example.com");
        put("base.txt", "base\n");
        put(".gitignore", ".env\ndeps\n");
        git(&r, "add .");
        git(&r, "commit -qm init");
        std::fs::create_dir(r.join("deps")).unwrap();
        put("deps/lib", "lib\n");
        put(".env", "TOPSECRET\n");
        // Settings come before tables in TOML.
        let (config, tables) = config.split_at(config.find('[').unwrap_or(config.len()));
        let mut cfg = format!(
            "port = 0\nnotify = false\nkey_in_file = true\nlearn_roles = false\n{}{config}\nleader_harnesses = [{}]\n{tables}",
            if config.contains("official_only") { "" } else { "official_only = false\n" }.to_string()
                + if config.contains("max_agents") { "" } else { "max_agents = 4\n" },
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
        // Wine does not enforce what `sandbox/windows.rs` asks for; Windows does.
        if weak() {
            cfg.insert_str(0, "allow_unsandboxed = true\n");
        }
        std::fs::write(d.join("rolica/config/config.toml"), cfg).unwrap();
        // The built-in roles prefer real CLIs; these tests use whatever is configured.
        setup(d);
        let mut w = World { dir, server: None, url: String::new(), token: String::new(), project: String::new() };
        w.start();
        w.project = w.act("project.add", json!({"path":w.repo()})).unwrap()["id"].as_str().unwrap().into();
        w
    }
    pub fn path(&self) -> &Path {
        self.dir.path()
    }
    pub fn repo(&self) -> PathBuf {
        self.path().join("repo")
    }
    pub fn start(&mut self) {
        self.start_as(Path::new(BIN));
    }
    pub fn start_as(&mut self, exe: &Path) {
        let d = self.path().to_path_buf();
        let log = std::fs::OpenOptions::new().create(true).append(true).open(d.join("log")).unwrap();
        let _ = std::fs::remove_file(d.join("rolica/data/daemon.json"));
        let mut c = Command::new(exe);
        if !d.join("own-git").exists() {
            // Rolica makes a copy of Git for the agents on Windows, which takes too long to do it for each test.
            c.env("ROLICA_SHARED_GIT", "1");
        }
        // Where a CLI looks for its settings and which account it uses may be set on this computer, too.
        let theirs = ["XDG_", "CLAUDE", "ANTHROPIC_", "CODEX_", "OPENAI_", "OPENCODE", "COPILOT_"];
        for (k, _) in std::env::vars_os().filter(|(k, _)| k != "XDG_RUNTIME_DIR" && theirs.iter().any(|t| k.to_string_lossy().starts_with(t))) {
            c.env_remove(k);
        }
        let c = c
            .arg("serve")
            .env("ROLICA_HOME", d.join("rolica"))
            .env("HOME", d.join("home"))
            .env("USERPROFILE", d.join("home"))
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
    pub fn kill(&mut self) {
        let mut c = self.server.take().unwrap();
        c.kill().unwrap();
        c.wait().unwrap();
    }
    /// What a mission changed, in all its projects.
    pub fn diff(&self, mission: &str) -> String {
        let d = self.act("mission.diff", json!({"id":mission})).unwrap();
        d["parts"].as_array().unwrap().iter().map(|p| p["diff"].as_str().unwrap()).collect()
    }
    pub fn log(&self) -> String {
        std::fs::read_to_string(self.path().join("log")).unwrap_or_default()
    }
    pub fn agent() -> ureq::Agent {
        ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(60))).http_status_as_error(false).build().into()
    }
    pub fn post(&self, path: &str, body: Value) -> Result<Value, String> {
        let mut r =
            Self::agent().post(format!("{}{path}", self.url)).header("authorization", format!("Bearer {}", self.token)).send_json(&body).unwrap();
        let v: Value = r.body_mut().read_json().unwrap();
        if r.status().is_success() { Ok(v) } else { Err(v["error"].as_str().unwrap_or("").into()) }
    }
    /// Do what a button or a command of the terminal does.
    pub fn act(&self, name: &str, args: Value) -> Result<Value, String> {
        self.post(&format!("/api/do/{name}"), args)
    }
    pub fn get(&self, path: &str) -> Value {
        Self::agent()
            .get(format!("{}{path}", self.url))
            .header("authorization", format!("Bearer {}", self.token))
            .call()
            .unwrap()
            .body_mut()
            .read_json()
            .unwrap()
    }
    pub fn wait(&self, what: &str, f: impl Fn(&Value) -> bool) -> Value {
        let slow = std::env::var_os("ROLICA_TEST_CLIS").is_some();
        self.wait_long(
            what,
            if slow {
                200
            } else if cfg!(windows) {
                150
            } else {
                75
            },
            f,
        )
    }
    pub fn wait_long(&self, what: &str, seconds: u64, f: impl Fn(&Value) -> bool) -> Value {
        let t = Instant::now();
        loop {
            let s = self.get("/api/state");
            if f(&s) {
                return s;
            }
            if t.elapsed() > Duration::from_secs(seconds) {
                let runs: Vec<String> = s["run"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|r| {
                        format!(
                            "{} {} {} {} {} to {} | {} | {}",
                            r["id"], r["role"], r["harness"], r["status"], r["started"], r["ended"], r["error"], r["final_text"]
                        )
                    })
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
    /// Go on with the conversation that is under way; the first words begin one.
    /// Use a tool of the leader from outside, which takes the lead.
    pub fn lead(&self, name: &str, args: Value) -> Result<String, String> {
        let token = read(self.path().join("rolica/data/leader.token"));
        let call = |name: &str, args: Value| -> Value {
            let r = Self::agent()
                .post(format!("{}/mcp", self.url))
                .header("authorization", format!("Bearer {token}"))
                .header("x-rolica-cwd", self.repo().to_str().unwrap())
                .send_json(json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}}));
            r.unwrap().body_mut().read_json::<Value>().unwrap()["result"].clone()
        };
        call("take_lead", json!({}));
        let v = call(name, args);
        let text = v["content"][0]["text"].as_str().unwrap_or("").to_string();
        if v["isError"] == true { Err(text) } else { Ok(text) }
    }
    pub fn say(&self, text: &str) {
        self.act("chat.send", json!({"project":self.project,"chat":"last","text":text})).unwrap();
    }
    /// Begin a conversation. Returns its id.
    pub fn begin_chat(&self, text: &str) -> String {
        self.act("chat.send", json!({"project":self.project,"text":text})).unwrap()["chat"].as_str().unwrap().into()
    }
    /// Ask for the plan and approve it. Returns the mission id.
    pub fn begin(&self) -> String {
        let id = self.plan();
        self.act("mission.approve", json!({"id":id,"version":1})).unwrap();
        id
    }
    pub fn plan(&self) -> String {
        self.say("plan");
        let s = self.wait("a plan", |s| s["mission"][0]["status"] == "awaiting_approval" && !s["task"].as_array().unwrap().is_empty());
        s["mission"][0]["id"].as_str().unwrap().into()
    }
    pub fn review(&self) -> Value {
        self.wait("review", |s| s["mission"][0]["status"] == "in_review" && s["mission"][0]["changes_requested"] == false)["mission"][0].clone()
    }
    /// With ROLICA_HOLD set, wait here until a file called `go` appears, so that somebody can look at the page.
    pub fn hold(&self) {
        if std::env::var_os("ROLICA_HOLD").is_some() {
            println!("HOLD {} {}", self.url, self.path().display());
            while !self.path().join("go").exists() {
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
    pub fn merge(&self, m: &Value) -> Result<Value, String> {
        self.act("mission.accept", json!({"id":m["id"],"version":m["review"]}))
    }
    pub fn task<'a>(s: &'a Value, key: &str) -> &'a Value {
        s["task"].as_array().unwrap().iter().find(|t| t["key"] == key).unwrap_or(&Value::Null)
    }
    pub fn runs(s: &Value, key: &str) -> Vec<Value> {
        let id = Self::task(s, key)["id"].clone();
        s["run"].as_array().unwrap().iter().filter(|r| r["task"] == id).cloned().collect()
    }
}
impl Drop for World {
    fn drop(&mut self) {
        if let Some(mut c) = self.server.take() {
            #[cfg(unix)]
            unsafe {
                libc::kill(c.id() as i32, libc::SIGTERM)
            };
            #[cfg(windows)]
            let _ = c.kill();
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

/// A role file as `role save` would write it.
pub fn role(name: &str, access: &str, more: &str) -> String {
    format!(
        "+++\nname = \"{name}\"\ntitle = \"{name}\"\ndescription = \"A role for a test, used only by this test.\"\naccess = \"{access}\"\n{more}\n+++\n\n## Mission\nDo what the test says and nothing else.\n\n## Method\nAs told.\n\n## Quality bar\nIt works.\n\n## Limits\nNone.\n"
    )
}

/// Set where the system cannot hold agents back, to test the rest.
pub fn weak() -> bool {
    std::env::var_os("ROLICA_TEST_WEAK").is_some()
}

/// Is a process with this id there?
pub fn alive(pid: i64) -> bool {
    if cfg!(target_os = "linux") {
        // Containers have no `ps`, and nobody who collects what has ended.
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
        return stat.rsplit(") ").next().is_some_and(|s| !s.is_empty() && !s.starts_with('Z'));
    }
    let (ask, args) = if cfg!(windows) { ("tasklist", vec![]) } else { ("ps", vec!["-A", "-o", "pid="]) };
    let o = Command::new(ask).args(args).output().unwrap();
    String::from_utf8_lossy(&o.stdout).split_whitespace().any(|w| w == pid.to_string())
}
pub fn read(p: impl AsRef<Path>) -> String {
    std::fs::read_to_string(p.as_ref()).unwrap_or_else(|e| panic!("{}: {e}", p.as_ref().display()))
}
