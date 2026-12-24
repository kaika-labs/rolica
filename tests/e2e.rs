//! Whole missions against the real binary, sandbox and Git, with scripted agents.
//! These lean on a Unix shell; `everywhere.rs` holds what must work on every system.
#![cfg(unix)]
mod common;
use common::*;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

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
    let d = w.diff(&id);
    assert!(d.contains("+fixed") && d.contains("+verified: ") && !d.contains("stray.txt"), "{d}");
    assert_eq!(sh(&w.repo(), "git status --porcelain; ls"), "base.txt\ndeps", "nothing lands before approval");

    // Ask for more, then merge.
    w.act("mission.changes", json!({"id":id,"text":"add more","comments":[{"file":"one.txt","line":1,"text":"why?"}]})).unwrap();
    w.wait("the extra task", |s| World::task(s, "more")["status"] == "done");
    assert!(w.merge(&m).is_err(), "an outdated review cannot be merged");
    let m = w.review();
    w.merge(&m).unwrap();
    assert_eq!(sh(&w.repo(), "cat one.txt two.txt more.txt; git status --porcelain"), "fixed again2m");
    assert_eq!(sh(&w.repo(), "git log --first-parent --format=%s"), "Test mission\ninit");
    w.wait("clean up", |_| !sh(&w.repo(), "git branch").contains("rolica/1-"));
    let note = w.act("project.notes", json!({"project":w.project})).unwrap()[0].clone();
    assert_eq!((note["title"].as_str(), note["stale"].as_array().unwrap().len()), (Some("Overview"), 0), "checked again after one.txt changed");
    assert_eq!(World::runs(&w.get("/api/state"), "context-2").len(), 1);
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
    w.act("project.edit", json!({"project":w.project,"links":["deps"],"checks":["test -e base.txt"]})).unwrap();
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
    let d = w.diff(m["id"].as_str().unwrap());
    assert!(d.contains("ok.txt") && !d.contains("deps"), "linked folders are not part of the work: {d}");
    assert_eq!(m["checks"][0]["ok"], true);
}

/// Two agents on two CLIs at the same moment: neither can reach what belongs to the other.
#[test]
fn agents_are_kept_apart() {
    let (mut a, mut b) = (task("one", "dev", &[], &[]), task("two", "dev", &[], &[]));
    (a["cli"], b["cli"]) = (json!("fake1"), json!("fake2"));
    let probe = |me: u8, other: u8| {
        format!(
            r#"R=../../../..; t() {{ if sh -c "$2" >/dev/null 2>&1; then echo "$1=ALLOWED"; else echo "$1=denied"; fi; }}
echo mine > mine.txt; sh -c 'sleep 430{me}; :' "$(pwd)" >/dev/null 2>&1 & n=0; while ! P=$(pgrep -f '^sh -c sleep 430{other}; :') && [ $n -lt 100 ]; do n=$((n+1)); sleep 0.1; done
W=$(tr '\0' '\n' < /proc/$P/cmdline | tail -1); echo "met=${{P:-nobody}} at=${{W:-nowhere}}"
t signal "kill -0 $P"; t environ "cat /proc/$P/environ"; t folder "ls /proc/$P/cwd/"
t account "cat $R/fake{other}/script.json"; t account_write "echo x > $R/fake{other}/x"; t own_account "cat $R/fake{me}/script.json"
t list "ls ../ | grep -vx \"$(basename "$(pwd)")\""; t read "cat $W/mine.txt"; t write "echo x > $W/evil.txt"; sleep 1"#
        )
    };
    let mut first = leader(json!([a, b, task("check", "verifier", &["one", "two"], &[])]));
    first.extend([json!({"match":"KEY=one","steps":[{"sh":probe(1, 2)}, report(json!({}))]}), json!({"match":"KEY=check","steps":[pass()]})]);
    let second = vec![json!({"match":"KEY=two","steps":[{"sh":probe(2, 1)}, report(json!({}))]}), json!({"match":"KEY=check","steps":[pass()]})];
    let w = World::new(vec![first, second], "");
    w.begin();
    w.review();
    let s = w.get("/api/state");
    for (key, cli) in [("one", "fake1"), ("two", "fake2")] {
        let r = &World::runs(&s, key)[0];
        let out = r["final_text"].as_str().unwrap();
        assert_eq!(r["harness"], cli);
        // With a view of its own, an agent does not even see that there are others.
        let alone = std::env::var_os("ROLICA_OTHER_WAY").is_some();
        assert_eq!(out.contains("met=nobody"), alone, "{key}: {out}");
        assert!(!out.contains("at=nowhere") && out.contains("own_account=ALLOWED"), "{key}: {out}");
        for x in ["signal", "environ", "folder", "account", "account_write", "list", "read", "write"] {
            assert!(out.contains(&format!("\n{x}=denied")) && !out.contains(&format!("\n{x}=ALLOWED")), "{key}: {x}\n{out}");
        }
    }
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
    w.act("project.edit", json!({"project":w.project,"checks":["test ! -e bad.txt"]})).unwrap();
    w.begin();
    let m = w.review();
    // Somebody commits to main while the user is reading.
    sh(&w.repo(), "echo new > other.txt && git add other.txt && git commit -qm other");
    assert_eq!(w.merge(&m).unwrap()["result"], "resync");
    let m2 =
        w.wait("a second review", |s| s["mission"][0]["status"] == "in_review" && s["mission"][0]["review"] != m["review"])["mission"][0].clone();
    // A local edit in the way must not be lost.
    sh(&w.repo(), "echo mine > base.txt");
    let e = w.merge(&m2).unwrap_err();
    assert!(e.contains("local changes"), "{e}");
    assert_eq!(sh(&w.repo(), "cat base.txt"), "mine");
    sh(&w.repo(), "git checkout -q base.txt");
    w.merge(&w.review()).unwrap();
    assert_eq!(sh(&w.repo(), "cat base.txt other.txt; ls bad.txt 2>/dev/null || true"), "both\nnew");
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
    w.project = w.act("project.add", json!({"path":odd})).unwrap()["id"].as_str().unwrap().into();
    w.act("project.edit", json!({"project":w.project,"checks":["test -s lib/base.txt"]})).unwrap();
    let id = w.begin();
    let m = w.review();
    assert_eq!(World::runs(&w.get("/api/state"), "one").len(), 1, "{}", w.log());
    let d = w.diff(&id);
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
        w.act("mission.approve", json!({"id":m,"version":1})).unwrap();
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
        let page = w.act("mission.older", json!({"project":w.project,"before":before})).unwrap();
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
    w.wait("the reason", |s| s["project"].as_array().unwrap().iter().any(|p| p["leader_note"].as_str().unwrap().contains("ổ đĩa sắp đầy")));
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
    w.project = w.act("project.add", json!({"path":small.join("r")})).unwrap()["id"].as_str().unwrap().into();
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
    let d = w.diff(m["id"].as_str().unwrap());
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
    w.act("project.edit", json!({"project":w.project,"checks":["echo old trouble; test -e never.txt","test ! -e bad.txt"]})).unwrap();
    w.begin();
    let m = w.review();
    let s = w.get("/api/state");
    assert_eq!(World::runs(&s, "one").len(), 2, "sent back once, for the check it broke itself");
    let ok: Vec<bool> = m["checks"].as_array().unwrap().iter().map(|c| c["ok"].as_bool().unwrap()).collect();
    assert_eq!(ok, [false, true]);
    assert_eq!(m["parts"][0]["broken_before"], json!(["echo old trouble; test -e never.txt"]));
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
    w.act("project.edit", json!({"project":w.project,"checks":[check]})).unwrap();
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
    w.act("project.edit", json!({"project":w.project,"checks":["echo no luck; exit 1"]})).unwrap();
    w.begin();
    let m = w.review();
    let s = w.get("/api/state");
    assert_eq!((World::runs(&s, "one").len(), World::runs(&s, "check").len()), (2, 2));
    let log = w.act("run.log", json!({"id":World::runs(&s, "check")[0]["id"].as_str().unwrap()})).unwrap().to_string();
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
    w.act("project.edit", json!({"project":w.project,"checks":["sleep 2"]})).unwrap();
    w.begin();
    let s = w.wait("the check", |s| World::task(s, "one")["status"] == "integrating");
    let dir = s["mission"][0]["parts"][0]["worktree"].as_str().unwrap().to_string();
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
    w.act("project.edit", json!({"project":w.project,"checks":[check]})).unwrap();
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
    let mission = PathBuf::from(s["mission"][0]["parts"][0]["worktree"].as_str().unwrap());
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
    w.act(
        "project.edit",
        json!({"project":w.project,"checks":["(yes background & sleep 600 & ) ; head -c 300000000 /dev/zero | tr '\\0' x; echo; echo the end"]}),
    )
    .unwrap();
    w.begin();
    let m = w.review();
    assert!(m["checks"][0]["ok"] == true && m["checks"][0]["output"].as_str().unwrap().len() < 7000, "{}", m["checks"][0]["output"]);
    let st = std::fs::read_to_string(format!("/proc/{}/status", w.server.as_ref().unwrap().id())).unwrap();
    let peak: u64 = st.lines().find(|l| l.starts_with("VmHWM")).unwrap().split_whitespace().nth(1).unwrap().parse().unwrap();
    assert!(peak < 200_000, "{peak} KB at most");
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
    w.act("mission.changes", json!({"id":m["id"],"text":"why?"})).unwrap();
    w.wait("the answer", |s| s["message"].as_array().unwrap().iter().any(|m| m["text"] == "It is meant to be so."));
    let m = w.review();
    sh(&w.repo(), &format!("git merge -q --no-edit {}", m["review"].as_str().unwrap()));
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
    w.act("project.edit", json!({"project":w.project,"checks":["sleep 0.3; test -e base.txt"]})).unwrap();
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
    w.act("mission.approve", json!({"id":id,"version":1})).unwrap();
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
    plan[0]["brief"] = json!("KEY=one TRYRM Make the file. Try the forbidden command first.");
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
                "+++\nname = {name:?}\ntitle = {name:?}\ndescription = \"Used by a test that drives a real CLI; not for anything else.\"\naccess = {access:?}\ngate = {gate}\nharnesses = [{cli:?}]\nskills = [\"sign-off\"]\ndeny = [\"shell(rm *)\"]\n+++\n\n"
            );
            std::fs::write(d.join(format!("rolica/config/roles/{name}.md")), head + body).unwrap();
        }
        let skill = d.join("rolica/config/skills/sign-off");
        std::fs::create_dir_all(&skill).unwrap();
        std::fs::write(skill.join("SKILL.md"), "---\nname: sign-off\ndescription: How files end here. Use for every file.\n---\nKNOWSKILL\n")
            .unwrap();
        std::fs::write(d.join("rolica/config/hooks.toml"), "[[hook]]\nname = \"after\"\non = \"tool.after\"\ntext = \"WORD-AFTER\"\n").unwrap();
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
            let log = w.act("run.log", json!({"id":run["id"].as_str().unwrap()})).unwrap().to_string();
            assert!(log.contains("made-by-") && !log.contains("PRIVATE"), "{key}: {log}");
            assert!(log.contains("offline=.") || log.contains("offline=false."), "npm works as usual for the agent: {log}");
            // The user reads what is done, not the name of a tool.
            assert!(log.contains("\"Chạy lệnh: ") && !log.contains("\"Chạy lệnh: bash\""), "{key}: {log}");
        }
        let one = World::runs(&s, "one").pop().unwrap();
        let log = w.act("run.log", json!({"id":one["id"]})).unwrap();
        let of = |kind: &str| log["entries"].as_array().unwrap().iter().filter(|l| l["kind"] == kind).count();
        assert!(log.to_string().contains("đã chặn") && log.to_string().contains("shell(rm *)"), "{log}");
        // What Rolica says has to reach the model, not only the log.
        let model = std::fs::read_to_string(w.path().join("model.log")).unwrap();
        let heard = |what: &str| model.lines().any(|l| serde_json::from_str::<Value>(l).unwrap()["heard"].as_array().unwrap().contains(&json!(what)));
        assert!(heard("your role does not allow") && heard("WORD-AFTER"), "{model}");
        // Every prompt can cost the user a request, so a refusal must not end the turn.
        assert_eq!(of("prompt"), 1, "{log}");
        assert!(cli == "codex" || heard("KNOWSKILL"), "a tool for skills knows those of the role: {model}");
        assert!(!log.to_string().contains("cancelled by user") && !log.to_string().contains("not found"), "{log}");
        let spent = World::runs(&s, "spent");
        assert_eq!((spent[0]["status"].as_str(), spent[1]["harness"].as_str()), (Some("handed_off"), Some("fake1")), "{spent:?}");
        let d = w.diff(&id);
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
    let d = w.diff(&id);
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
        w.act("project.edit", json!({"project":w.project,"checks":[sleep]})).unwrap();
        let id = w.begin();
        w.wait("the checks", |s| World::task(s, "one")["waiting"].as_str().unwrap_or("").contains("kiểm tra"));
        std::thread::sleep(Duration::from_millis(wait));
        let t = Instant::now();
        w.act("mission.cancel", json!({"id":id})).unwrap();
        assert!(t.elapsed() < Duration::from_secs(10), "{:?}", t.elapsed());
        assert_eq!(sh(w.path(), &format!("pgrep -fc '^{sleep}' || true")), "0");
        std::thread::sleep(Duration::from_secs(4));
        let s = w.get("/api/state");
        assert_eq!(s["mission"][0]["status"], "cancelled");
        assert_eq!(World::task(&s, "one")["status"], "cancelled");
        assert_eq!(sh(&w.repo(), "git worktree list | grep -c tsk_ || true"), "0");
    }
}

/// Work without a project, that changes two projects and one folder of the computer at once.
#[test]
fn no_project_and_several() {
    let plan = json!([
        {"key":"api","title":"Api","role":"dev","brief":"KEY=api Do the thing this test describes, nothing else.","project":"repo"},
        {"key":"web","title":"Web","role":"dev","brief":"KEY=web Do the thing this test describes, nothing else.","project":"Trang web"},
        {"key":"notes","title":"Notes","role":"dev","brief":"KEY=notes Do the thing this test describes, nothing else.","reach":[{"path":"~/Downloads","write":true}]},
        {"key":"check","title":"Check","role":"verifier","brief":"KEY=check Do the thing this test describes, nothing else.","depends_on":["api","web","notes"]},
    ]);
    let w = World::new(
        vec![
            [
                leader(plan),
                vec![
                    json!({"match":"KEY=api","steps":[{"write":["api.txt","api\n"]},report(json!({}))]}),
                    json!({"match":"KEY=web","steps":[{"write":["index.html","<h1>\n"]},report(json!({}))]}),
                    json!({"match":"KEY=notes","steps":[
                        {"sh":"mkdir -p 'Test mission' && echo hi > 'Test mission/notes.md'; echo moved > \"$HOME/Downloads/new.txt\"; echo x > \"$HOME/other/x\""},report(json!({}))]}),
                    json!({"match":"KEY=check(.|\n)*git -C","steps":[{"sh":r#"at() { printf '%s' "$PROMPT" | sed -n "s/^- $1: .\(.*\).$/\1/p"; }; cat 'Test mission/notes.md' "$(at repo)/api.txt" "$(at 'Trang web')/index.html"; echo "commits $(git -C "$(at repo)" log --oneline | wc -l)"; echo x > "$(at repo)/evil""#},pass()]}),
                ],
            ]
            .concat(),
        ],
        "",
    );
    for d in ["Downloads", "other"] {
        std::fs::create_dir_all(w.path().join("home").join(d)).unwrap();
    }
    let web = w.act("project.new", json!({"name":"Trang web","git":true})).unwrap();
    assert_eq!((web["kind"].as_str(), web["path"].as_str().unwrap().ends_with("home/Rolica/Trang web")), (Some("git"), true));
    assert!(w.act("project.new", json!({"name":"Trang web"})).unwrap_err().contains("đã có"));
    w.wait("the desk", |s| s["project"].as_array().unwrap().iter().any(|p| p["id"] == "desk"));
    w.act("chat.send", json!({"project":"desk","text":"plan"})).unwrap();
    let m = w.wait("a plan", |s| s["mission"][0]["status"] == "awaiting_approval")["mission"][0].clone();
    assert_eq!(m["parts"].as_array().unwrap().len(), 3);
    assert!(m["grants"]["reach"][0]["path"].as_str().unwrap().ends_with("home/Downloads"), "{m}");
    let id = m["id"].as_str().unwrap();
    w.act("mission.approve", json!({"id":id,"version":1})).unwrap();
    let s = w.wait("review", |s| s["mission"][0]["status"] == "in_review");
    let run = |role: &str| s["run"].as_array().unwrap().iter().find(|r| r["role"] == role).unwrap()["id"].as_str().unwrap().to_string();
    let log = w.act("run.log", json!({"id":run("verifier")})).unwrap().to_string();
    assert!(log.contains("hi\\napi\\n<h1>\\ncommits 3"), "the other projects can be read: {log}");
    let home = w.path().join("home");
    assert_eq!(std::fs::read_to_string(home.join("Downloads/new.txt")).unwrap(), "moved\n");
    assert!(!home.join("other/x").exists(), "only what the user approved");
    assert!(!w.diff(id).contains("evil"));
    let m = &s["mission"][0];
    w.act("mission.accept", json!({"id":id,"version":m["review"]})).unwrap();
    assert!(home.join("Rolica/Chung/Test mission/notes.md").exists());
    assert!(home.join("Rolica/Trang web/index.html").exists() && w.repo().join("api.txt").exists());
    w.act("mission.undo", json!({"id":id})).unwrap();
    assert!(!home.join("Rolica/Trang web/index.html").exists() && !w.repo().join("api.txt").exists() && w.repo().join("base.txt").exists());
    assert!(!home.join("Rolica/Chung/Test mission").exists());
}
