//! Conversations: several at once in one project, and what the user does with them.
mod common;
use common::*;
use serde_json::{Value, json};
use std::time::Duration;

fn chat(s: &Value, id: &str) -> Value {
    s["chat"].as_array().unwrap().iter().find(|c| c["id"] == id).cloned().unwrap_or_default()
}
fn said(s: &Value, chat: &str, text: &str) -> bool {
    s["message"].as_array().unwrap().iter().any(|m| m["chat"] == chat && m["text"].as_str().unwrap().contains(text))
}
fn work() -> Vec<Value> {
    let mut rules = leader(json!([task("one", "dev", &[], &["one.txt"]), task("check", "verifier", &["one"], &[])]));
    rules.push(json!({"match":"KEY=one","steps":[{"write":["one.txt","1"]}, report(json!({}))]}));
    rules.push(json!({"match":"KEY=check","steps":[pass()]}));
    rules
}
fn leads(w: &World) -> usize {
    let all = std::fs::read_dir(w.path().join("rolica/data/worktrees")).unwrap().flatten();
    all.filter(|d| d.file_name().to_string_lossy().ends_with("-lead")).count()
}

/// Each conversation has a leader of its own, who does not wait for the others and does not know what they were told.
#[test]
fn conversations_go_on_side_by_side() {
    let mut rules = vec![
        json!({"match":"Message from the user:\nslow","steps":[{"sleep":600000}]}),
        json!({"match":"Message from the user:\nwhat do you know","steps":[{"say":"Only this."}]}),
    ];
    rules.extend(work());
    let w = World::new(vec![rules], "");
    let slow = w.begin_chat("slow work please");
    w.wait("the first leader", |s| s["run"].as_array().unwrap().iter().any(|r| r["chat"] == slow.as_str() && r["status"] == "running"));
    let plan = w.begin_chat("plan");
    let s = w.wait("a plan from the second", |s| s["mission"][0]["status"] == "awaiting_approval");
    assert!(slow != plan && s["mission"][0]["chat"] == plan.as_str());
    assert!(s["run"].as_array().unwrap().iter().any(|r| r["chat"] == slow.as_str() && r["status"] == "running"), "the first still thinks");
    // It is called what the user said first, and then what the leader made of it.
    assert_eq!((chat(&s, &slow)["title"].as_str(), chat(&s, &plan)["title"].as_str()), (Some("slow work please"), Some("Test mission")));
    let s = w.wait("the news", |s| chat(s, &plan)["unread"] == true);
    assert_eq!(chat(&s, &slow)["unread"], false);
    assert_eq!(leads(&w), 2);

    // Stopping one leaves the other alone, and each is read on its own.
    w.act("chat.stop", json!({"chat":slow})).unwrap();
    w.wait("the stop", |s| said(s, &slow, "Bạn đã dừng"));
    let all = w.act("chat.show", json!({"chat":plan})).unwrap();
    assert!(all["message"].as_array().unwrap().iter().all(|m| m["chat"] == plan.as_str()));
    assert_eq!((all["mission"].as_array().unwrap().len(), all["task"].as_array().unwrap().len()), (1, 2));
    // A third one is told what the others are about, not what was said in them.
    let third = w.begin_chat("what do you know");
    let s = w.wait("an answer", |s| said(s, &third, "Only this."));
    let run = s["run"].as_array().unwrap().iter().find(|r| r["chat"] == third.as_str()).unwrap()["id"].clone();
    let log = w.act("run.log", json!({"id":run})).unwrap()["entries"].to_string();
    assert!(log.contains("Other conversations in this project") && log.contains("Test mission"), "{log}");
    assert!(!log.contains("Conversation so far"), "{log}");
    w.act("mission.approve", json!({"id":all["mission"][0]["id"],"version":1})).unwrap();
    let m = w.review();
    w.merge(&m).unwrap();
    w.hold();
}

/// Put away, brought back, deleted: work is never lost by the way, and folders go with their conversation.
#[test]
fn conversations_are_put_away() {
    let w = World::new(vec![work()], "");
    let id = w.plan();
    let c = w.get("/api/state")["chat"][0]["id"].as_str().unwrap().to_string();
    let e = w.act("chat.archive", json!({"chat":c})).unwrap_err();
    assert!(e.contains("Test mission") && !e.contains("mis_"), "{e}");
    w.act("chat.edit", json!({"chat":c,"title":"  My   poster ","pinned":true})).unwrap();
    assert_eq!(
        (chat(&w.get("/api/state"), &c)["title"].as_str(), chat(&w.get("/api/state"), &c)["pinned"].as_bool()),
        (Some("My poster"), Some(true))
    );
    w.act("mission.approve", json!({"id":id,"version":1})).unwrap();
    let m = w.review();
    assert_eq!(chat(&w.get("/api/state"), &c)["title"], "My poster", "the user's title stays");
    w.act("chat.edit", json!({"chat":c,"title":""})).unwrap();
    assert_eq!(chat(&w.get("/api/state"), &c)["title"], "Test mission");
    w.merge(&m).unwrap();
    let quiet = |s: &Value| s["run"].as_array().unwrap().iter().all(|r| r["status"] != "running");
    w.wait("quiet", quiet);
    assert_eq!(leads(&w), 1);

    w.act("chat.archive", json!({"chat":c})).unwrap();
    assert!(chat(&w.get("/api/state"), &c).is_null());
    assert_eq!(w.act("chat.list", json!({"archived":true})).unwrap()[0]["id"], c.as_str());
    let t = std::time::Instant::now();
    while leads(&w) > 0 {
        assert!(t.elapsed() < Duration::from_secs(20), "the leader's folder stays");
        std::thread::sleep(Duration::from_millis(50));
    }
    // Writing brings it back, and the leader knows what it was about.
    w.act("chat.send", json!({"chat":c,"text":"hello again"})).unwrap();
    let s = w.wait("an answer", |s| said(s, &c, "Hello user."));
    assert!(chat(&s, &c)["archived"].is_null());
    w.wait("quiet", quiet);

    // Not finished work goes only when that is what the user wants.
    let other = w.begin_chat("plan");
    let mine = |s: &Value| s["mission"].as_array().unwrap().iter().find(|m| m["chat"] == other.as_str()).cloned().unwrap_or_default();
    w.wait("a plan", |s| mine(s)["status"] == "awaiting_approval");
    assert!(w.act("chat.delete", json!({"chat":other})).is_err());
    w.act("chat.delete", json!({"chat":other,"cancel":true})).unwrap();
    let s = w.get("/api/state");
    assert!(chat(&s, &other).is_null() && mine(&s).is_null() && !s["message"].to_string().contains(&other));
    assert!(w.act("chat.show", json!({"chat":other})).is_err());
    // The result of the first one is still there, and can still be undone.
    assert!(w.repo().join("one.txt").exists());
    w.act("chat.archive", json!({"chat":c})).unwrap();
    w.act("chat.restore", json!({"chat":c})).unwrap();
    w.act("mission.undo", json!({"id":id})).unwrap();
    assert!(!w.repo().join("one.txt").exists());
    w.hold();
}

#[test]
fn conversations_are_found_and_copied() {
    let w = World::new(vec![work()], "");
    let a = w.begin_chat("Thiệp mời đám cưới màu xanh");
    let b = w.begin_chat("Something else");
    w.wait("both answers", |s| said(s, &a, "Hello user.") && said(s, &b, "Hello user."));
    let find = |t: &str| -> Vec<String> {
        let r = w.act("chat.search", json!({"text":t})).unwrap();
        r.as_array().unwrap().iter().map(|x| x["chat"]["id"].as_str().unwrap().to_string()).collect()
    };
    assert_eq!(find("dam CUOI"), std::slice::from_ref(&a));
    assert_eq!(find("hello user").len(), 2);
    assert_eq!(find("repo").len(), 2, "by the name of the project");
    assert!(find("nowhere to be found").is_empty());

    let n = w.act("chat.fork", json!({"chat":a})).unwrap()["id"].as_str().unwrap().to_string();
    w.act("chat.send", json!({"chat":n,"text":"plan"})).unwrap();
    let s = w.wait("a plan in the copy", |s| s["mission"][0]["status"] == "awaiting_approval");
    assert_eq!(s["mission"][0]["chat"], n.as_str());
    assert!(said(&s, &n, "Thiệp mời đám cưới") && !said(&s, &a, "plan"));
    let run = s["run"].as_array().unwrap().iter().find(|r| r["chat"] == n.as_str()).unwrap()["id"].clone();
    assert!(w.act("run.log", json!({"id":run})).unwrap()["entries"].to_string().contains("Conversation so far"), "its leader knows what was said");
}

/// A leader steers its own missions and only looks at those of others.
#[test]
fn leaders_keep_to_their_own() {
    let w = World::new(vec![work()], "");
    let id = w.plan();
    let theirs = w.get("/api/state")["chat"][0]["id"].as_str().unwrap().to_string();
    let token = std::fs::read_to_string(w.path().join("rolica/data/leader.token")).unwrap();
    let call = |name: &str, args: Value| -> String {
        let v: Value = World::agent()
            .post(format!("{}/mcp", w.url))
            .header("authorization", format!("Bearer {token}"))
            .header("x-rolica-cwd", w.repo().to_str().unwrap())
            .send_json(json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}}))
            .unwrap()
            .body_mut()
            .read_json()
            .unwrap();
        v["result"]["content"][0]["text"].as_str().unwrap().into()
    };
    assert!(call("take_lead", json!({})).contains("You now lead"));
    assert_eq!(w.get("/api/state")["chat"].as_array().unwrap().len(), 2, "it begins a conversation of its own");
    assert!(call("mission_status", json!({"mission_id":id})).contains("Task one"));
    assert!(call("read_conversation", json!({"conversation":theirs})).contains("Test mission"));
    assert!(call("cancel_task", json!({"mission_id":id,"task":"one","reason":"x"})).contains("another conversation"));
    assert!(call("take_lead", json!({"conversation":theirs})).contains("You now lead"));
    assert!(call("cancel_task", json!({"mission_id":id,"task":"one","reason":"x"})).contains("Cancelled"));
    let s = w.get("/api/state");
    assert_eq!(s["chat"].as_array().unwrap().iter().filter(|c| c["leader"] == "external").count(), 1);
    w.act("chat.release", json!({"chat":theirs})).unwrap();
    assert_eq!(chat(&w.get("/api/state"), &theirs)["leader"], "builtin");
}

/// If the user wants it so, a conversation is put away once its result was taken, but not one that is pinned or has news.
#[test]
fn finished_conversations_go_by_themselves() {
    let mut w = World::new(vec![work()], "archive_when_taken = true");
    let mut done = vec![];
    for _ in 0..2 {
        let c = w.begin_chat("plan");
        let mine = |s: &Value| s["mission"].as_array().unwrap().iter().find(|m| m["chat"] == c.as_str()).cloned().unwrap_or_default();
        let s = w.wait("a plan", |s| mine(s)["status"] == "awaiting_approval");
        w.act("mission.approve", json!({"id":mine(&s)["id"],"version":1})).unwrap();
        let s = w.wait("review", |s| mine(s)["status"] == "in_review");
        w.merge(&mine(&s)).unwrap();
        done.push(c);
    }
    let idle = w.begin_chat("hello");
    w.wait("an answer and quiet", |s| said(s, &idle, "Hello user.") && s["run"].as_array().unwrap().iter().all(|r| r["status"] != "running"));
    for c in done.iter().chain([&idle]) {
        w.act("chat.edit", json!({"chat":c,"unread":false,"pinned":*c == done[1]})).unwrap();
    }
    w.kill();
    w.start();
    let s = w.wait("the finished one to go", |s| chat(s, &done[0]).is_null());
    assert!(!chat(&s, &done[1]).is_null() && !chat(&s, &idle).is_null());
}

/// Files go along with a message: the team reads a copy, wherever they came from, and they go with the conversation.
#[test]
fn files_come_with_a_message() {
    // The folder of a leader is called PROJECT-CONVERSATION-lead.
    let read = if cfg!(windows) {
        r#"cmd /v:on /c "for %I in (.) do (set N=%~nxI& set N=!N:*cht_=cht_!& set F=..\..\attached\!N:-lead=!\numbers.csv& type !F!& (echo x>> !F!) || echo refused)""#
    } else {
        r#"cd ../../attached/$(basename "$PWD" | grep -o 'cht_[a-z0-9]*') && cat numbers.csv; echo x >> numbers.csv || echo refused"#
    };
    let mut rules = vec![json!({"match":"Message from the user:\nread it[\\s\\S]*numbers.csv[\\s\\S]*whole path","steps":[{"sh":read}]})];
    rules.extend(leader(json!([])));
    let mut w = World::new(vec![rules], "");
    let from = w.path().join("numbers.csv");
    std::fs::write(&from, "a,b\n1,2\n").unwrap();
    let c = w.act("chat.send", json!({"project":w.project,"text":"read it","files":[from]})).unwrap()["chat"].as_str().unwrap().to_string();
    let s = w.wait("an answer", |s| said(s, &c, "a,b") && said(s, &c, "refused"));
    let m = s["message"].as_array().unwrap().iter().find(|m| m["from"] == "user").unwrap().clone();
    assert_eq!(m["data"]["files"], json!([{"name":"numbers.csv","size":8}]));
    let kept = w.path().join("rolica/data/attached").join(&c);
    assert_eq!(std::fs::read_to_string(kept.join("numbers.csv")).unwrap(), "a,b\n1,2\n");
    // As the page does it: bring the file first. The same name is no trouble, a path in it goes nowhere.
    let mut r = World::agent()
        .post(format!("{}/api/attach?name=..%2F..%2Fnumbers.csv", w.url))
        .header("authorization", format!("Bearer {}", w.token))
        .send("x")
        .unwrap();
    let up: Value = r.body_mut().read_json().unwrap();
    assert_eq!((up["name"].as_str(), up["size"].as_u64()), (Some("numbers.csv"), Some(1)));
    w.act("chat.send", json!({"chat":c,"text":"","files":[up["path"]]})).unwrap();
    assert_eq!(std::fs::read_to_string(kept.join("numbers (2).csv")).unwrap(), "x");
    assert!(w.act("chat.send", json!({"chat":c,"text":"x","files":["/nowhere"]})).is_err());
    w.wait("quiet", |s| s["run"].as_array().unwrap().iter().all(|r| r["status"] != "running"));
    let n = w.act("chat.fork", json!({"chat":c})).unwrap()["id"].as_str().unwrap().to_string();
    assert!(w.path().join("rolica/data/attached").join(n).join("numbers.csv").exists());
    w.act("chat.delete", json!({"chat":c})).unwrap();
    assert!(!kept.exists());
    w.kill();
}
