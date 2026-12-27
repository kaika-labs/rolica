//! Every button and every command, pressed twice. The second time must neither do the work again nor
//! break anything: it either finds that nothing is left to do, or says so.
mod common;
use common::*;
use serde_json::{Value, json};
use std::{cell::RefCell, collections::BTreeSet};

#[test]
fn everything_can_be_pressed_twice() {
    let mut rules = leader(json!([task("one", "dev", &[], &["one.txt"]), task("check", "verifier", &["one"], &[])]));
    for (key, file) in [("one", "one.txt"), ("more", "more.txt")] {
        rules.push(json!({"match":format!("KEY={key} "),"steps":[{"write":[file,"1"]}, report(json!({}))]}));
    }
    for key in ["check", "more-check"] {
        rules.push(json!({"match":format!("KEY={key} "),"steps":[pass()]}));
    }
    // The newest version that is published is this one.
    let shelf = tempfile::tempdir().unwrap();
    std::fs::write(shelf.path().join("VERSION"), env!("CARGO_PKG_VERSION")).unwrap();
    // SAFETY: no other thread of this test runs yet.
    unsafe { std::env::set_var("ROLICA_FROM", format!("file://{}", shelf.path().display())) };
    let w = World::new(vec![rules], "");
    let tried = RefCell::new(BTreeSet::new());
    // Both answers. The first has to work.
    let two = |name: &str, args: Value| -> (Value, Result<Value, String>) {
        tried.borrow_mut().insert(name.to_string());
        let first = w.act(name, args.clone()).unwrap_or_else(|e| panic!("{name} {args}: {e}"));
        (first, w.act(name, args))
    };
    // The same answer again: nothing was done twice.
    let same = |name: &str, args: Value| {
        let (a, b) = two(name, args.clone());
        assert_eq!(Ok(&a), b.as_ref(), "{name} {args}");
        a
    };
    // The second time it says why there is nothing to do.
    let once = |name: &str, args: Value| {
        let (a, b) = two(name, args.clone());
        assert!(b.as_ref().is_err_and(|e| !e.is_empty()), "{name} {args}: {b:?}");
        a
    };
    let all = |s: &Value, k: &str| s[k].as_array().unwrap().clone();
    let mine = |s: &Value, c: &str| all(s, "mission").into_iter().find(|m| m["chat"] == c).unwrap_or_default();

    let c = w.begin_chat("plan");
    let m = mine(&w.wait("a plan", |s| mine(s, &c)["status"] == "awaiting_approval"), &c)["id"].clone();
    same("mission.pause", json!({"id":m}));
    same("mission.resume", json!({"id":m}));
    same("mission.assign", json!({"id":m,"task":"one","role":"dev"}));
    same("mission.assign", json!({"id":m,"task":"one","difficulty":"hard"}));
    same("mission.assign", json!({"id":m,"task":"one","cli":"fake1","model":"deep","effort":"high"}));
    same("mission.assign", json!({"id":m,"task":"one","cli":""}));
    once("mission.approve", json!({"id":m,"version":1}));
    let ready = |s: &Value| mine(s, &c)["status"] == "in_review" && mine(s, &c)["changes_requested"] == false;
    let s = w.wait("the result", ready);
    same("mission.show", json!({"id":m}));
    same("mission.diff", json!({"id":m}));
    same("mission.preview", json!({"id":m,"path":"one.txt"}));
    same("task.diff", json!({"id":World::task(&s, "one")["id"]}));
    same("run.log", json!({"id":World::runs(&s, "one")[0]["id"]}));
    // It has ended by itself.
    assert!(w.act("run.stop", json!({"id":World::runs(&s, "one")[0]["id"]})).is_err());
    once("task.retry", json!({"id":World::task(&s, "one")["id"],"text":"again"}));
    w.wait("it once more", |s| World::runs(s, "one").len() == 2 && ready(s));
    same("mission.changes", json!({"id":m,"text":"more"}));
    let s = w.wait("the change", |s| all(s, "task").len() == 4 && ready(s));
    assert_eq!(all(&s, "message").iter().filter(|x| x["text"] == "more").count(), 1, "said once");
    once("mission.accept", json!({"id":m}));
    assert_eq!(mine(&w.get("/api/state"), &c)["status"], "merged");
    once("mission.undo", json!({"id":m}));
    assert!(!w.repo().join("one.txt").exists());

    same("chat.edit", json!({"chat":c,"title":"T","pinned":true}));
    same("chat.show", json!({"chat":c}));
    same("chat.read", json!({"chat":c}));
    same("chat.search", json!({"text":"plan"}));
    same("chat.list", json!({}));
    same("chat.stop", json!({"chat":c}));
    same("chat.release", json!({"chat":c}));
    same("chat.archive", json!({"chat":c}));
    let (_, b) = two("chat.restore", json!({"chat":c}));
    b.unwrap();
    // Two copies are two copies: that is what was asked for.
    let (a, b) = two("chat.fork", json!({"chat":c}));
    assert_ne!(a["id"], b.unwrap()["id"]);
    once("chat.delete", json!({"chat":c}));

    let c = w.begin_chat("plan");
    let m = mine(&w.wait("a plan", |s| mine(s, &c)["status"] == "awaiting_approval"), &c)["id"].clone();
    once("mission.reject", json!({"id":m}));
    let c = w.begin_chat("plan");
    let m = mine(&w.wait("a plan", |s| mine(s, &c)["status"] == "awaiting_approval"), &c)["id"].clone();
    once("mission.cancel", json!({"id":m}));
    same("mission.list", json!({}));
    w.wait("quiet", |s| all(s, "run").iter().all(|r| r["status"] != "running"));

    once("project.new", json!({"name":"Second one","parent":w.path()}));
    let dir = w.path().join("third");
    std::fs::create_dir_all(&dir).unwrap();
    same("project.add", json!({"path":dir}));
    same("project.edit", json!({"project":w.project,"name":"N","pinned":true}));
    same("project.notes", json!({"project":w.project}));
    same("project.list", json!({}));
    same("question.list", json!({}));
    same("proposal.list", json!({}));

    let role = json!({"name":"baker","title":"Baker","description":"Bakes bread and cakes whenever somebody is hungry","access":"read",
        "body":"## Mission\nBake what is asked for, well.\n## Method\nMix, wait, bake.\n## Quality bar\nIt tastes good.\n## Limits\nNo burning."});
    assert_eq!(same("role.save", role.clone())["version"], 1);
    w.act("role.save", json!({"name":"baker","title":"Baker of cakes"})).unwrap();
    assert_eq!(same("role.revert", json!({"name":"baker","version":1}))["version"], 3);
    same("role.list", json!({}));
    same("role.show", json!({"name":"baker"}));
    assert_eq!(same("role.history", json!({"name":"baker"})).as_array().unwrap().len(), 2);
    once("role.remove", json!({"name":"baker"}));

    let bread = json!({"name":"bread","about":"Use it whenever bread is needed","body":"Mix flour and water, wait for a day, and bake it hot until it is brown."});
    same("skill.save", bread);
    assert!(!w.path().join("rolica/config/skills/.history").exists(), "nothing changed, so there is nothing older");
    same("skill.show", json!({"name":"bread"}));
    once("store.remove", json!({"name":"bread"}));
    // The shortest name there is.
    let source = r#"{"mcpServers":{"x":{"command":"true","env":{"K":"${K}"}}}}"#;
    let (_, b) = two("store.look", json!({"source":source}));
    b.unwrap();
    let (_, b) = two("store.add", json!({"source":source}));
    assert_eq!(b.unwrap().as_array().unwrap().len(), 1);
    // What was installed or changed is tried in the background.
    let quiet = || {
        for _ in 0..600 {
            let l = w.act("store.list", json!({})).unwrap();
            if l["items"].as_array().unwrap().iter().all(|i| i["proof"]["stage"] != "checking") {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!("the check does not end");
    };
    same("store.set", json!({"name":"x","values":{"K":"1"}}));
    same("store.tune", json!({"name":"x","tools":["a"]}));
    for args in [json!({}), json!({"name":"x"})] {
        assert_eq!(same("store.update", args), json!([{"what":"mcp","name":"x","updated":false}]));
    }
    same("store.logout", json!({"name":"x"}));
    same("store.check", json!({"name":"x"}));
    quiet();
    same("store.list", json!({}));
    same("store.recipes", json!({}));
    once("store.remove", json!({"name":"x"}));

    same("hook.save", json!({"on":"mission.approved","name":"h","run":"true"}));
    assert_eq!(same("hook.list", json!({}))["hooks"].as_array().unwrap().len(), 1);
    same("hook.test", json!({"name":"h"}));
    once("hook.remove", json!({"name":"h"}));

    let _ = two("cli.list", json!({})).1.unwrap();
    let _ = two("cli.check", json!({})).1.unwrap();
    same("cli.models", json!({"name":"fake1"}));
    same("cli.look", json!({"name":"fake1"}));
    same("cli.models", json!({"name":"fake1","picks":["hard deep high"]}));
    same("cli.models", json!({"name":"fake1","picks":[]}));
    same("cli.retry", json!({"name":"claude"}));
    same("cli.forget", json!({"name":"claude"}));
    same("setup.install", json!({"names":["git"]}));
    let t = std::time::Instant::now();
    loop {
        let s = w.act("setup.status", json!({})).unwrap();
        let git = s["pieces"].as_array().unwrap().iter().find(|p| p["name"] == "git").unwrap()["progress"].clone();
        if git["stage"] == "done" {
            assert_eq!(git["same"], true, "it was there");
            break;
        }
        assert!(t.elapsed().as_secs() < 20, "{git}");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    same("setup.status", json!({}));

    // It is the newest already: that is said, and nothing is fetched or put in place.
    assert_eq!(same("update.check", json!({}))["update"], false);
    for _ in 0..2 {
        tried.borrow_mut().insert("update.now".into());
        w.act("update.now", json!({})).unwrap();
        let t = std::time::Instant::now();
        while w.act("update.check", json!({"known":true})).unwrap()["progress"]["stage"] != "done" {
            assert!(t.elapsed().as_secs() < 20, "the update does not end");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert_eq!(w.act("update.check", json!({"known":true})).unwrap()["progress"]["same"], true);
    }
    assert!(!w.path().join("rolica/data/backups").exists());
    same("uninstall.look", json!({}));
    // Data is never deleted by one word alone, nor by a wrong one.
    for args in [json!({"data":"delete"}), json!({"data":"all","sure":true}), json!({})] {
        for _ in 0..2 {
            assert!(w.act("uninstall.now", args.clone()).is_err(), "{args}");
        }
    }
    same("settings.set", json!({"key":"max_agents","value":3}));
    same("settings.set", json!({"key":"max_agents"}));
    same("settings.show", json!({}));
    same("settings.fonts", json!({}));
    same("rules.set", json!({"text":"Be kind."}));
    same("rules.show", json!({}));
    same("backup.now", json!({}));
    let _ = two("doctor.run", json!({})).1.unwrap();
    same("files.list", json!({}));

    // No window opens for a way to sign in that does not exist.
    for _ in 0..2 {
        assert!(w.act("setup.login", json!({"name":"claude","way":"nonsense"})).unwrap_err().to_string().contains("nonsense"));
    }

    // No window opens for a way to sign in that does not exist.
    for _ in 0..2 {
        assert!(w.act("setup.login", json!({"name":"claude","way":"nonsense"})).unwrap_err().contains("nonsense"));
    }

    // These have tests of their own, or open a window, or need the internet or an account.
    let elsewhere = [
        "chat.send",
        "project.open",
        "proposal.accept",
        "proposal.decline",
        "question.answer",
        "run.stop",
        "setup.login",
        "store.fix",
        "store.forget",
        "store.login",
        "store.read",
        "store.search",
        "store.try",
        "text.translate",
        "uninstall.now",
    ];
    let page = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/actions.rs")).unwrap();
    let list = page.split("pub const ACTIONS").nth(1).unwrap().split("\n];").next().unwrap();
    for line in list.split("act(").skip(1) {
        let name = line.split('"').nth(1).unwrap();
        assert!(tried.borrow().contains(name) || elsewhere.contains(&name), "{name} is not tried here");
    }
}
