//! MCP over HTTP: the only way agents act on Rolica. What a caller sees depends on its token.
use crate::{
    config::Access,
    context,
    db::blocking,
    engine::{Engine, Scope},
    harness::clip,
    lang,
    mission::{TaskSpec, word},
    model::*,
    models::Level,
    roles::Role,
    translate::check_english,
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{path::Path, sync::Arc, time::Duration};

const EXTERNAL: &str = "Rolica runs teams of agents for any kind of task. When the user asks you to lead work through Rolica, call take_lead first and follow the instructions it returns. \
The user approves plans and merges in the Rolica window; you cannot do that for them.";

pub async fn handle(e: &Arc<Engine>, scope: &Scope, cwd: &str, req: Value) -> Option<Value> {
    let id = req.get("id").cloned()?;
    let ok = |r: Value| Some(json!({"jsonrpc":"2.0","id":id,"result":r}));
    let err = |code: i64, m: &str| Some(json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":m}}));
    let p = &req["params"];
    match req["method"].as_str().unwrap_or("") {
        "initialize" => {
            let v = p["protocolVersion"]
                .as_str()
                .filter(|v| ["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"].contains(v))
                .unwrap_or("2025-06-18");
            let mut r = json!({"protocolVersion":v,"capabilities":{"tools":{}},"serverInfo":{"name":"rolica","version":env!("CARGO_PKG_VERSION")}});
            if *scope == (Scope::Leader { chat: None }) {
                r["instructions"] = json!(EXTERNAL);
            }
            ok(r)
        }
        "ping" => ok(json!({})),
        "tools/list" => ok(json!({"tools":tools(scope)})),
        "tools/call" => {
            let name = p["name"].as_str().unwrap_or("");
            if !tools(scope).iter().any(|t| t["name"] == name) {
                return err(-32602, &format!("unknown tool {name}"));
            }
            let r = call(e, scope, cwd, name, &p["arguments"]).await;
            let (text, bad) = match r {
                Ok(t) => (t, false),
                Err(e) => (format!("{e:#}"), true),
            };
            let text = lang::english(&text);
            ok(json!({"content":[{"type":"text","text":text}],"isError":bad}))
        }
        m => err(-32601, &format!("unknown method {m}")),
    }
}

fn tool(name: &str, desc: &str, props: Value, required: &[&str]) -> Value {
    json!({"name":name,"description":desc,"inputSchema":{"type":"object","properties":props,"required":required}})
}

/// What agents write for each other is in English. The leader gives what the user reads as well in
/// their language, in fields that end in `_local`; with a user who reads English there are none.
fn tools(scope: &Scope) -> Vec<Value> {
    let mut all = all_tools(scope);
    fn strip(v: &mut Value) {
        match v {
            Value::Object(o) => {
                o.retain(|k, _| !k.ends_with("_local"));
                o.values_mut().for_each(strip);
            }
            Value::Array(a) => a.iter_mut().for_each(strip),
            _ => {}
        }
    }
    if lang::current() == lang::ENGLISH {
        all.iter_mut().for_each(strip);
    }
    all
}

fn all_tools(scope: &Scope) -> Vec<Value> {
    let lang = lang::english_name(&lang::current());
    let s = |d: &str| json!({"type":"string","description":d});
    let yours = |what: &str| json!({"type":"string","description":format!("{what} in {lang}, for the user")});
    let list = |d: &str| json!({"type":"array","items":{"type":"string"},"description":d});
    let task = json!({"type":"object","properties":{
        "key":s("Short unique name, a-z 0-9 and dashes"),
        "title":s("Short name of the task"),"title_local":yours("The title"),
        "role":s("Name of a role from list_roles"),
        "brief":s("Everything the agent needs to work alone: goal, constraints, where to look, what to leave alone"),
        "about_local":yours("What this task does, in one plain sentence,"),
        "depends_on":list("Keys of tasks that must finish first"),
        "files":list("Files or folders the task is expected to change. Tasks that overlap never run together"),
        "acceptance":list("Facts that can be checked when the task is done"),
        "project":s("Name or id of another project, or the absolute path of a folder, that this task works in. Leave out for the current one"),
        "reach":{"type":"array","description":"Folders of the user's computer the agent works in directly, without a copy and without undo. Only when the task is about those very files, such as sorting the Downloads folder; the user sees and approves each","items":{"type":"object","properties":{"path":s("Absolute path, or ~/..."),"write":{"type":"boolean","description":"May it change things there?"}},"required":["path"]}},
        "difficulty":{"type":"string","enum":["easy","normal","hard","hardest"],"description":"How difficult this work is. It decides which model does it and how hard that thinks, from the user's own list for each CLI. easy: routine with one obvious way. normal: ordinary work with a clear goal. hard: needs judgement, design, or an unknown cause to be found. hardest: a mistake is very expensive or strong models have failed at it"},
        "cli":s("Preferred CLI for this task. Leave out to use the role's own order"),
        "model":s("Only with `cli`, and only one of the models that project_overview lists for it. Leave out to let the difficulty decide, which is nearly always right"),
        "effort":s("Only together with `model`: the effort of that line in the list. Leave out otherwise"),
        "unchecked":{"type":"boolean","description":"Only when the user said that nobody needs to check this work: it then needs no gate task. The user sees this in the plan"}
    },"required":["key","title","role","brief","difficulty"]});
    let tasks = json!({"type":"array","items":task});
    match scope {
        Scope::User => vec![],
        Scope::Worker { .. } => vec![
            tool(
                "tell_team",
                "Tell another agent of this mission, or all of them, something they need for their work: a decision, a changed interface, where you left a file. They read it while they work.",
                json!({"to":s("Task key from team_status, `all`, or `leader`"),"text":s("What they need to know, in a few sentences"),"answers":s("Only when replying: the id of the question")}),
                &["to", "text"],
            ),
            tool(
                "ask_teammate",
                "Ask the agent of another task and wait up to 3 minutes for the answer. For what only they can know; not for what is in the files or in their report.",
                json!({"to":s("Task key from team_status"),"question":s("One clear question")}),
                &["to", "question"],
            ),
            tool("team_status", "The tasks of this mission: who works on what, and what is finished.", json!({}), &[]),
            tool(
                "submit_report",
                "Hand in your result. Call this exactly once, when the work is finished or you are truly blocked.",
                json!({
                    "status":{"type":"string","enum":["done","blocked"],"description":"blocked: you cannot finish without a decision or a change outside your task"},
                    "summary":s("Result first: what you did or found, how you know it works, what remains uncertain. The next agents and the leader read this"),
                    "summary_local":yours("The result in one plain sentence"),
                    "verdict":{"type":"string","enum":["pass","changes_requested"],"description":"Required for reviewing roles"},
                    "findings":{"type":"array","description":"Problems found. Required with changes_requested","items":{"type":"object","properties":{
                        "severity":{"type":"string","enum":["high","medium","low"]},"title":s("One sentence"),"detail":s("How it goes wrong and how to see it"),
                        "file":s("Path in the project"),"line":{"type":"integer"}},"required":["severity","title"]}},
                    "evidence":list("Commands you ran and what they showed"),
                    "learnings":{"type":"array","description":"Durable facts about this project that would have saved you time and are not obvious from the code. Not limits of your own environment or of this one task. Usually none","items":{"type":"object","properties":{
                        "note":s("The fact"),"evidence":s("Where it can be verified"),"files":list("Files it is about")},"required":["note"]}}
                }),
                &["status", "summary"],
            ),
        ],
        Scope::Leader { chat } => {
            let mission = s("Mission id");
            let mut v = vec![
                tool(
                    "project_overview",
                    "Current state: project settings, missions, open questions, available CLIs with their quota, and recorded context.",
                    json!({}),
                    &[],
                ),
                tool("list_roles", "All roles with what they are for, their access and whether they are gates.", json!({}), &[]),
                tool("get_role", "Full definition of one role.", json!({"name":s("Role name")}), &["name"]),
                tool(
                    "create_role",
                    "Add a reusable role to the library, or improve an existing one. Write it as a professional job description that holds for any project; leave out anything about the current task. Fields you leave out keep their value when the role exists. The new version is used from then on; giving an existing role more power than it had waits for the user.",
                    json!({
                        "name":s("a-z, 0-9 and dashes"),"title":s("Display name"),"title_local":yours("The title"),
                        "description":s("When to use it and when not to"),"description_local":yours("The description"),
                        "access":{"type":"string","enum":["read","verify","write"],"description":"read: look only. verify: build and run in a throwaway copy. write: changes are kept"},
                        "gate":{"type":"boolean","description":"It judges other tasks and returns a verdict"},
                        "instructions":s("Markdown with the sections ## Mission, ## Method, ## Quality bar and ## Limits"),
                        "harnesses":list("CLIs in order of preference; empty for any"),
                        "difficulty":{"type":"string","enum":["easy","normal","hard","hardest"],"description":"How difficult the work of this role usually is. Each task has its own; this is for work that nobody rated"},
                        "models":{"type":"object","description":"Only when this role must always have the same model: a model for each CLI, from the lists in project_overview, for example {\"claude\":\"opus\"}. It then ignores the difficulty of the task. Usually leave it out","additionalProperties":{"type":"string"}},
                        "skills":list("Skills from the store"),"mcps":list("MCP servers from the store"),"plugins":list("Plugins from the store"),
                        "tools":list("The only tools it may use besides reading, for example shell(git *), edit(docs/*), web, mcp:github/get_*. Leave empty for all that its access permits"),
                        "deny":list("Tools it may never use, in the same notation, for example shell(git push *) or web"),
                        "paths":list("Only files it may change: a file, a folder (docs/) or a pattern (**/*.md); empty for all"),
                        "why":s(&format!("For the user, in {lang}: what this version does better, in one sentence"))
                    }),
                    &["name"],
                ),
                tool("list_store", "Skills, MCP servers and plugins that roles can be given.", json!({}), &[]),
                tool(
                    "search_store",
                    "Look for skills, MCP servers and plugins that could be installed, in the lists Rolica knows and the public MCP Registry.",
                    json!({"words":s("What it should do, in English, one to three words")}),
                    &["words"],
                ),
                tool(
                    "propose_install",
                    "Ask the user to install something into the store. They see what it is and what it would run. You are told when they decide.",
                    json!({"source":s("The source from search_store, or owner/repo/path on GitHub, a web address, npm:package or pypi:package"),"reason":s(&format!("For the user, in {lang}: what the team can do with it"))}),
                    &["source", "reason"],
                ),
                tool(
                    "create_skill",
                    "Write a skill: a guide for one kind of work that several roles can use. Replaces the one of that name; the old text is kept.",
                    json!({"name":s("a-z, 0-9 and dashes"),"description":s("What it is for and when to use it"),"description_local":yours("The description"),"instructions":s("Markdown")}),
                    &["name", "description", "instructions"],
                ),
                tool("list_projects", "The user's projects, also those you can plan tasks in.", json!({}), &[]),
                tool(
                    "open_project",
                    "Get a current copy of another project, or of a folder on this computer, to read. Returns where it is.",
                    json!({"project":s("Name, id or absolute path")}),
                    &["project"],
                ),
                tool(
                    "propose_plan",
                    "Propose a mission for the user to approve. Pass mission_id to revise a plan that is still waiting. End your turn afterwards.",
                    json!({
                        "title":s("Short name of the mission"),"title_local":yours("The title"),
                        "goal":s("What the user asked for and what done looks like"),"goal_local":yours("The goal, as the user reads it before they approve,"),
                        "tasks":tasks,"mission_id":s("Only when revising")
                    }),
                    &["title", "goal", "tasks"],
                ),
                tool("mission_status", "Tasks, reports and problems of a mission.", json!({"mission_id":mission}), &["mission_id"]),
                tool(
                    "read_task",
                    "Full brief, report and recent log of one task, optionally with its diff.",
                    json!({"mission_id":mission,"task":s("Task key"),"diff":{"type":"boolean"}}),
                    &["mission_id", "task"],
                ),
                tool("read_diff", "The whole change of a mission so far.", json!({"mission_id":mission}), &["mission_id"]),
                tool(
                    "add_tasks",
                    "Add tasks to an approved mission, within its goal.",
                    json!({"mission_id":mission,"tasks":tasks}),
                    &["mission_id", "tasks"],
                ),
                tool(
                    "retry_task",
                    "Run a finished or blocked task again with new guidance. Reviews of it are repeated. New commits of the base branch are brought in first, so files the user committed meanwhile are there.",
                    json!({"mission_id":mission,"task":s("Task key"),"guidance":s("What to do differently"),
                        "difficulty":{"type":"string","enum":["easy","normal","hard","hardest"],"description":"Only when it turned out to be harder or easier than planned: another model then works on it"}}),
                    &["mission_id", "task", "guidance"],
                ),
                tool(
                    "cancel_task",
                    "Drop a task that is not done. Tasks after it go ahead without it. The user sees the reason in review.",
                    json!({"mission_id":mission,"task":s("Task key"),"reason":s("Why")}),
                    &["mission_id", "task", "reason"],
                ),
                tool(
                    "message_task",
                    "Tell a running or waiting agent something new.",
                    json!({"mission_id":mission,"task":s("Task key"),"text":s("Message")}),
                    &["mission_id", "task", "text"],
                ),
                tool(
                    "submit_for_review",
                    "Hand a finished mission to the user.",
                    json!({
                        "mission_id":mission,"summary":s(&format!("For the user, in {lang}, about the whole mission and not only the latest round: what changed for them, what was checked and how, what was not verified or left out")),
                        "how_to_test":s(&format!("Steps to try it, in {lang}"))
                    }),
                    &["mission_id", "summary"],
                ),
                tool(
                    "ask_user",
                    "Ask the user one question that blocks progress. The answer arrives as a later event.",
                    json!({"question":s(&format!("The question, in {lang}")),"options":list(&format!("Suggested answers in {lang}, best first")),"mission_id":mission}),
                    &["question"],
                ),
                tool(
                    "configure_project",
                    "Set how the project is prepared and checked. Omitted fields stay as they are.",
                    json!({
                        "checks":list("Shell commands that must pass before work is merged"),
                        "setup":list("Shell commands that prepare a fresh checkout"),
                        "links":list("Dependency folders outside version control to share with working copies, for example node_modules")
                    }),
                    &[],
                ),
                tool(
                    "read_conversation",
                    "What was said in another conversation of this project, and what became of its missions.",
                    json!({"conversation":s("Id from the overview")}),
                    &["conversation"],
                ),
                tool("read_context", "One note from the project context.", json!({"file":s("File name from the overview")}), &["file"]),
                tool(
                    "propose_preference",
                    "Suggest a standing rule for all projects, when the user states a lasting preference. The user confirms it.",
                    json!({"text":s("One sentence"),"reason":s(&format!("What the user said, in {lang}"))}),
                    &["text", "reason"],
                ),
            ];
            if chat.is_none() {
                for t in &mut v {
                    t["inputSchema"]["properties"]["project"] =
                        s("Project name or id. Defaults to the project of the current folder, or to work without a project");
                }
                let p = json!({"project":s("Project name or id. Defaults to the project of the current folder, or to work without a project")});
                v.insert(0, tool("add_project", "Register a folder or Git repository.", json!({"path":s("Absolute path")}), &["path"]));
                v.insert(1, tool(
                    "take_lead",
                    "Become the leader of a conversation in a project. Returns your instructions and the current state.",
                    json!({"project":p["project"],"conversation":s("Id of a conversation to take over, with its missions. Leave it out to begin a new one")}),
                    &[],
                ));
                v.push(tool(
                    "wait_for_updates",
                    "Wait up to 50 seconds for messages from the user and news about missions. Call it again while work is running.",
                    p.clone(),
                    &[],
                ));
                v.push(tool(
                    "reply_user",
                    "Write to the user in the Rolica chat.",
                    json!({"text":s(&format!("Message, in {lang}")),"project":p["project"]}),
                    &["text"],
                ));
                v.push(tool("release_lead", "Give the lead back to the built-in leader.", p, &[]));
            }
            v
        }
    }
}

fn arg<'a>(a: &'a Value, k: &str) -> Result<&'a str> {
    a[k].as_str().map(str::trim).filter(|s| !s.is_empty()).with_context(|| format!("{k} is required"))
}
fn texts(v: &Value) -> Option<Vec<String>> {
    v.as_array().map(|a| a.iter().filter_map(|s| s.as_str()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
}

async fn call(e: &Arc<Engine>, scope: &Scope, cwd: &str, name: &str, a: &Value) -> Result<String> {
    if let Scope::Worker { task, run } = scope {
        let t = e.db.get::<Task>(task)?;
        let m = e.db.get::<Mission>(&t.mission)?;
        let mut out = match name {
            "submit_report" => return submit_report(e, task, run, a),
            "tell_team" => {
                check_english("the message", arg(a, "text")?)?;
                e.tell(&m, &t.key, arg(a, "to")?, arg(a, "text")?, false, a["answers"].as_str().unwrap_or(""))?;
                "Sent.".to_string()
            }
            "ask_teammate" => {
                check_english("the question", arg(a, "question")?)?;
                e.ask_teammate(&m, &t, arg(a, "to")?, arg(a, "question")?).await?
            }
            _ => e.team_status(&m, &t.key)?,
        };
        if let Some(news) = e.news_for(task) {
            out.push_str(&format!("\n\n{news}"));
        }
        return Ok(out);
    }
    let Scope::Leader { chat } = scope else { bail!("not allowed") };
    match name {
        "list_projects" => {
            let kind = |p: &Project| match p.kind {
                Kind::Git => "Git repository",
                Kind::Folder => "folder",
                Kind::Desk => "work without a project",
            };
            return Ok(e
                .db
                .list::<Project>("", "")?
                .iter()
                .filter(|p| !p.archived)
                .map(|p| format!("- {} ({}), {}: {}", p.name, p.id, kind(p), p.path))
                .collect::<Vec<_>>()
                .join("\n"));
        }
        "add_project" => {
            let p = e.add_project(Path::new(arg(a, "path")?)).await?;
            return Ok(format!("Registered {} ({}).", p.name, p.id));
        }
        _ => {}
    }
    let own = chat.as_ref().map(|c| e.db.get::<Chat>(c)).transpose()?;
    let p = match &own {
        Some(c) => e.project(&c.project)?,
        None => resolve(e, a["project"].as_str().unwrap_or(""), cwd)?,
    };
    // From outside at most one conversation of a project is led, so its name is not needed.
    let led = || -> Result<Option<Chat>> { Ok(e.db.list::<Chat>(&p.id, "")?.into_iter().find(|c| c.leader == LeaderMode::External)) };
    let c = match own {
        Some(c) => Some(c),
        None => led()?,
    };
    if chat.is_none() {
        if name == "take_lead" {
            let c = {
                // Neither a second session nor Rolica's own leader begins in between.
                let _g = e.decide.lock().unwrap_or_else(|e| e.into_inner());
                let mut had: Vec<Chat> = e.db.list::<Chat>(&p.id, "")?.into_iter().filter(|c| c.leader == LeaderMode::External).collect();
                let c = match a["conversation"].as_str().filter(|s| !s.is_empty()) {
                    Some(id) => e.db.get::<Chat>(id)?,
                    None if had.is_empty() => e.new_chat(&p, "")?,
                    None => had.remove(0),
                };
                ensure!(c.project == p.id, "that conversation belongs to another project");
                for h in had.iter().filter(|h| h.id != c.id) {
                    e.settle_inbox(&h.id, "external")?;
                    e.release_lead(&h.id, tr!("Rolica's own leader has this conversation again."))?;
                }
                e.db.update::<Chat>(&c.id, |c| {
                    c.leader = LeaderMode::External;
                    c.leader_seen = Some(now());
                    c.leader_note.clear();
                    c.archived = None;
                })?
            };
            e.stop_runs(|l| l.chat == c.id && l.task.is_empty());
            e.say(&c.id, "", "system", "notice", tr!("An outside session is the leader now."), Value::Null)?;
            let repo = e.repo(&p);
            let notes = context::load(&repo, &format!("refs/heads/{}", p.base_branch)).await.unwrap_or_default();
            return Ok(format!(
                "You now lead a conversation of this project.\n\n{}\n\nWhile missions run, call wait_for_updates in a loop. Use reply_user for messages that belong in the Rolica chat. Call release_lead when you stop leading.\n\n{}",
                e.leader_system(&p, &notes, false)?,
                overview(e, &p, Some(&c)).await?
            ));
        }
        // Looking is free; steering needs the lead, so that two leaders never pull in different directions.
        let looking = [
            "project_overview",
            "read_conversation",
            "list_roles",
            "get_role",
            "mission_status",
            "read_task",
            "read_diff",
            "read_context",
            "list_store",
            "search_store",
        ]
        .contains(&name);
        if let Some(c) = &c {
            e.db.update::<Chat>(&c.id, |c| c.leader_seen = Some(now()))?;
        } else if !looking {
            bail!("call take_lead first");
        }
    }
    let looking = matches!(name, "mission_status" | "read_task" | "read_diff");
    let mission = || -> Result<Mission> {
        let m = e.db.get::<Mission>(arg(a, "mission_id")?)?;
        ensure!(m.project == p.id, "that mission belongs to another project");
        ensure!(looking || c.as_ref().is_some_and(|c| c.id == m.chat), "that mission belongs to another conversation, whose leader steers it");
        Ok(m)
    };
    let here = || c.as_ref().map(|c| c.id.as_str()).context("call take_lead first");
    let task = || -> Result<Task> { e.task_by_key(&p, &mission()?.id, arg(a, "task")?) };
    let specs = || -> Result<Vec<TaskSpec>> {
        let mut all: Vec<TaskSpec> = serde_json::from_value(a["tasks"].clone()).context("tasks")?;
        for t in &mut all {
            check_english(&format!("the brief of `{}`", t.key), &t.brief)?;
            check_english(&format!("the title of `{}`", t.key), &t.title)?;
            check_english(&format!("the acceptance criteria of `{}`", t.key), &t.acceptance.join("\n"))?;
            t.title = lang::both(&t.title, &t.title_local);
        }
        Ok(all)
    };
    Ok(match name {
        "project_overview" => overview(e, &p, c.as_ref()).await?,
        "read_conversation" => e.retell(&p, arg(a, "conversation")?)?,
        "list_roles" => {
            let (roles, errors) = e.roles.all();
            let stats = e.role_stats()?;
            let mut s = String::new();
            for r in roles.iter().filter(|r| !matches!(r.name.as_str(), "leader" | "context-keeper")) {
                s.push_str(&format!(
                    "- `{}` {} [{}{}]: {}{}\n",
                    r.name,
                    r.title,
                    word(&r.access),
                    if r.gate { ", gate" } else { "" },
                    r.description,
                    stats.get(&r.name).filter(|x| x.tasks > 2).map(|x| format!(" ({})", x.line())).unwrap_or_default()
                ));
            }
            for x in errors {
                s.push_str(&format!("Broken role file: {x}\n"));
            }
            s
        }
        "get_role" => e.roles.get(arg(a, "name")?)?.render()?,
        "create_role" => {
            let name = arg(a, "name")?;
            let old = e.roles.get(name).ok();
            let had = old.clone().unwrap_or_else(|| Role { name: name.into(), ..Default::default() });
            let text = |k: &str, had: &str| a[k].as_str().map(str::trim).filter(|s| !s.is_empty()).unwrap_or(had).to_string();
            let list = |k: &str, had: &[String]| texts(&a[k]).unwrap_or_else(|| had.to_vec());
            let role = Role {
                title: text("title", &had.title),
                description: text("description", &had.description),
                access: if a["access"].is_null() { had.access } else { serde_json::from_value(a["access"].clone()).context("access")? },
                gate: a["gate"].as_bool().unwrap_or(had.gate),
                harnesses: list("harnesses", &had.harnesses),
                models: if a["models"].is_object() { serde_json::from_value(a["models"].clone()).context("models")? } else { had.models.clone() },
                skills: list("skills", &had.skills),
                mcps: list("mcps", &had.mcps),
                plugins: list("plugins", &had.plugins),
                tools: list("tools", &had.tools),
                deny: list("deny", &had.deny),
                difficulty: a["difficulty"].as_str().map(Level::parse).transpose()?.or(had.difficulty),
                paths: list("paths", &had.paths),
                body: text("instructions", &had.body),
                by: "leader".into(),
                why: text("why", ""),
                ..had
            };
            role.check()?;
            check_english("the instructions", &role.body)?;
            check_english("the title and the description", &format!("{}. {}", role.title, role.description))?;
            e.remember_words(&role.title, a["title_local"].as_str().unwrap_or(""));
            e.remember_words(&role.description, a["description_local"].as_str().unwrap_or(""));
            let shown = lang::both(&role.title, &e.for_user(&role.title));
            if let Some(h) = role.harnesses.iter().chain(role.models.keys()).find(|h| !e.cfg.harness.contains_key(*h)) {
                bail!("no CLI named {h}; available: {}", none(&e.cfg.harness.keys().cloned().collect::<Vec<_>>()));
            }
            for (cli, model) in role.models.iter().filter(|(c, m)| old.as_ref().and_then(|o| o.models.get(*c)) != Some(m)) {
                e.on_the_list(cli, model, "")?;
            }
            let more = old.as_ref().map(|o| role.widens(o)).unwrap_or_default();
            if !more.is_empty() {
                e.propose(
                    here()?,
                    "update_role",
                    shown,
                    role.render()?,
                    tr!("{0} The role would gain: {1}.", role.why, more.join(", ")).trim().into(),
                )?;
                return Ok(format!(
                    "The new version would give the role more power ({}), so the user has to agree first. The current version stays in use until then.",
                    more.join(", ")
                ));
            }
            e.can_be_given(&role)?;
            let r = e.roles.save(role)?;
            e.db.publish(json!({"type":"roles"}));
            let what = if old.is_some() {
                tr!("The leader improved the role {0}, now version {1}. {2}", shown, r.version, r.why)
            } else {
                tr!("The leader made a new role: {0}.", shown)
            };
            e.say(here()?, "", "system", "notice", what.trim(), json!({"role":r.name}))?;
            format!("Role `{}` version {} is saved and in use.", r.name, r.version)
        }
        "list_store" => {
            let (items, bad) = blocking(|| e.roles.store.items());
            let mut s = String::new();
            for i in &items {
                let more = [
                    i.holds.join(", "),
                    if i.missing.is_empty() { String::new() } else { format!("not usable until the user gives {}", i.missing.join(", ")) },
                    match e.proof(i.what, &i.name) {
                        Some(p) if p.stage == "works" => "checked: it works".into(),
                        Some(p) if p.stage == "checking" => "being checked right now".into(),
                        Some(p) if p.stage == "login" => "not usable until the user signs in to it in the toolbox".into(),
                        Some(p) if p.stage == "fix" => "does not start; a repair waits for the user's yes in the toolbox".into(),
                        Some(p) if p.stage == "failed" => format!("does NOT work, so give it to nobody: {}", clip(&lang::english(&p.why), 300)),
                        _ => String::new(),
                    },
                ];
                let more = more.iter().filter(|x| !x.is_empty()).cloned().collect::<Vec<_>>().join("; ");
                s.push_str(&format!(
                    "- {} `{}`: {}{}\n",
                    i.what,
                    i.name,
                    clip(&i.about, 400),
                    if more.is_empty() { String::new() } else { format!(" ({more})") }
                ));
            }
            for b in bad {
                s.push_str(&format!("Broken: {b}\n"));
            }
            if s.is_empty() { "The store is empty. Look for something with search_store.".into() } else { s }
        }
        "search_store" => {
            let (words, lists, store) = (arg(a, "words")?.to_string(), e.cfg.marketplaces.clone(), e.roles.store.clone());
            let (found, bad) = tokio::task::spawn_blocking(move || store.search(&words, &lists)).await?;
            let mut s: String =
                found.iter().take(25).map(|f| format!("- {} `{}`: {}\n  source: {}\n", f.what, f.name, clip(&f.about, 300), f.source)).collect();
            for b in bad {
                s.push_str(&format!("Could not look in {b}\n"));
            }
            if s.is_empty() { "Nothing found. Try another word.".into() } else { s }
        }
        "propose_install" => {
            let (source, store) = (arg(a, "source")?.to_string(), e.roles.store.clone());
            let found = tokio::task::spawn_blocking(move || store.look(&source)).await??;
            ensure!(
                !found.offers.is_empty(),
                "that is a list of many things; choose one of: {}",
                found.list.iter().take(40).map(|l| l.source.as_str()).collect::<Vec<_>>().join(", ")
            );
            let names: Vec<String> = found.offers.iter().map(|o| format!("{} {}", o.what, o.name)).collect();
            e.propose(here()?, "install", clip(&names.join(", "), 200), serde_json::to_string(&found)?, arg(a, "reason")?.into())?;
            format!("Asked the user to install: {}. End your turn; their decision will reach you as an event.", names.join(", "))
        }
        "create_skill" => {
            let name = arg(a, "name")?;
            check_english("the skill", &format!("{}\n{}", arg(a, "description")?, arg(a, "instructions")?))?;
            e.remember_words(arg(a, "description")?, a["description_local"].as_str().unwrap_or(""));
            blocking(|| e.roles.store.write_skill(name, arg(a, "description")?, arg(a, "instructions")?, "leader"))?;
            e.db.publish(json!({"type":"roles"}));
            e.say(here()?, "", "system", "notice", &tr!("The leader wrote the skill {0}.", name), json!({"skill":name}))?;
            format!("Skill `{name}` is in the store. Give it to roles with create_role.")
        }
        "open_project" => {
            let o = e.place(&p, arg(a, "project")?).await?;
            ensure!(o.id != p.id, "that is the project you are in");
            let dir = e.open_view(here()?, &o).await?;
            format!("{} ({}) can be read in `{}`.", o.name, o.id, dir.display())
        }
        "propose_plan" => {
            check_english("the goal", arg(a, "goal")?)?;
            check_english("the title", arg(a, "title")?)?;
            let twice = |k: &str| -> Result<String> { Ok(lang::both(arg(a, k)?, a[&format!("{k}_local")].as_str().unwrap_or(""))) };
            let m =
                e.propose_plan(&p, here()?, a["mission_id"].as_str().filter(|s| !s.is_empty()), &twice("title")?, &twice("goal")?, specs()?).await?;
            format!("Plan version {} is with the user (mission_id {}). Work starts when they approve it.", m.plan_version, m.id)
        }
        "mission_status" => e.describe(&mission()?)?,
        "read_task" => {
            let t = task()?;
            let mut s = format!(
                "# `{}` {} [{}] {}\nAttempts: {}, rounds: {}, last CLI: {}\n{}\n\n## Brief\n{}\n",
                t.key,
                t.title,
                t.role,
                word(&t.status),
                t.attempts,
                t.rounds,
                t.last_harness,
                t.why(),
                t.brief
            );
            if let Some(r) = &t.report {
                // The user's copy of the first sentence tells the leader nothing new.
                let r = Report { summary_local: String::new(), ..r.clone() };
                s.push_str(&format!("\n## Report\n{}\n", serde_json::to_string_pretty(&r)?));
            }
            if let Some(r) = e.db.list::<Run>(&p.id, &t.mission)?.iter().rfind(|r| r.task == t.id) {
                s.push_str(&format!("\n## Last run: {} {}\n", word(&r.status), r.error));
                for l in e.db.logs(&r.id, i64::MAX, 40)?.iter().filter(|l| l.kind != "prompt" && l.kind != "tool_end") {
                    s.push_str(&format!("[{}] {}\n", l.kind, clip(&l.text, 500)));
                }
            }
            if a["diff"].as_bool() == Some(true) {
                s.push_str(&format!("\n## Diff\n{}", clip(&e.task_diff(&t).await?, 60_000)));
            }
            s
        }
        "read_diff" => {
            clip(&e.mission_diff(&mission()?).await?.iter().map(|(p, d)| format!("# {}\n{d}", p.name)).collect::<Vec<_>>().join("\n"), 120_000)
        }
        "add_tasks" => format!("Added: {}", e.add_tasks(&p, &mission()?.id, specs()?).await?.join(", ")),
        "retry_task" => {
            check_english("the guidance", arg(a, "guidance")?)?;
            e.retry_task(&task()?, arg(a, "guidance")?, a["difficulty"].as_str().map(Level::parse).transpose()?)?;
            "It will run again.".into()
        }
        "cancel_task" => {
            e.cancel_task(&task()?, arg(a, "reason")?)?;
            "Cancelled.".into()
        }
        "message_task" => {
            check_english("the message", arg(a, "text")?)?;
            e.message_task(&task()?, arg(a, "text")?)?.into()
        }
        "submit_for_review" => {
            e.submit(&mission()?.id, arg(a, "summary")?, a["how_to_test"].as_str().unwrap_or("")).await?;
            "The user sees your summary on the review card. Do not repeat it: end your turn with NOOP unless something important is missing from it."
                .into()
        }
        "ask_user" => {
            let mission = match a["mission_id"].as_str() {
                Some(id) if !id.is_empty() => mission()?.id,
                _ => String::new(),
            };
            let q = Question {
                id: new_id("ask"),
                project: p.id.clone(),
                chat: here()?.into(),
                mission: mission.clone(),
                question: arg(a, "question")?.into(),
                options: texts(&a["options"]).unwrap_or_default(),
                answer: None,
                at: now(),
            };
            e.db.put(&q)?;
            e.say(here()?, &mission, "leader", "question", &q.question, json!({"question":q.id}))?;
            e.announce("question", &p.id, json!({"id":q.id,"chat":q.chat,"title":q.question,"options":q.options}));
            "Asked. End your turn; the answer will reach you as an event.".into()
        }
        "configure_project" => {
            let links = texts(&a["links"]);
            for l in links.iter().flatten() {
                let path = Path::new(&p.path).join(l);
                ensure!(!l.starts_with('/') && !l.split('/').any(|c| c == ".." || c == ".git"), "links must be relative paths inside the project");
                ensure!(
                    path.is_dir() && path.canonicalize()?.starts_with(&p.path),
                    "{l} is not a folder in the user's checkout; only dependency folders can be linked"
                );
                let name = l.trim_end_matches('/').rsplit('/').next().unwrap_or("");
                ensure!(
                    DEPENDENCIES.contains(&name),
                    "{l} does not look like a dependency folder ({}); only the user can share it, in the project's settings",
                    DEPENDENCIES.join(", ")
                );
                ensure!(e.repo(&p).try_git(&["check-ignore", "-q", "--", l]).await?.ok, "{l} is not ignored by Git, so it needs no link");
            }
            let old = e.project(&p.id)?;
            let n = e.db.update::<Project>(&p.id, |p| {
                if let Some(c) = texts(&a["checks"]) {
                    p.checks = c;
                }
                if let Some(c) = texts(&a["setup"]) {
                    p.setup = c;
                }
                if let Some(c) = links {
                    p.links = c;
                }
            })?;
            let mut news = vec![];
            for (what, a, b) in [
                (tr!("checks"), &old.checks, &n.checks),
                (tr!("setup commands"), &old.setup, &n.setup),
                (tr!("shared folders"), &old.links, &n.links),
            ] {
                if a != b {
                    let list = |v: &[String]| if v.is_empty() { tr!("none").into() } else { format!("`{}`", v.join("`, `")) };
                    news.push(if a.is_empty() { format!("{what}: {}", list(b)) } else { tr!("{0}: {1} (before: {2})", what, list(b), list(a)) });
                }
            }
            if !news.is_empty() {
                e.say(here()?, "", "system", "notice", &tr!("The leader changed the project's settings. {0}", news.join("; ")), Value::Null)?;
            }
            format!("Checks: {}\nSetup: {}\nLinks: {}", none(&n.checks), none(&n.setup), none(&n.links))
        }
        "read_context" => {
            let f = arg(a, "file")?;
            let notes = context::load(&e.repo(&p), &format!("refs/heads/{}", p.base_branch)).await?;
            notes.into_iter().find(|n| n.file == f).with_context(|| format!("no note named {f}"))?.body
        }
        "propose_preference" => {
            check_english("the rule", arg(a, "text")?)?;
            e.propose(here()?, "app_context", tr!("A new rule for all").into(), arg(a, "text")?.into(), arg(a, "reason")?.into())?;
            "Proposed to the user.".into()
        }
        "wait_for_updates" => {
            // What the previous call returned has been received by now.
            e.settle_inbox(here()?, "external")?;
            for _ in 0..50 {
                if let Some(t) = e.take_inbox(here()?, "external")? {
                    return Ok(t);
                }
                ensure!(
                    led()?.is_some_and(|l| here().is_ok_and(|c| c == l.id)),
                    "you no longer lead this conversation; call take_lead to lead again"
                );
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            let active: Vec<String> =
                e.db.list::<Mission>(&p.id, "")?
                    .iter()
                    .filter(|m| m.status.is_open() && here().is_ok_and(|c| c == m.chat))
                    .map(|m| format!("{}: {}", m.title, word(&m.status)))
                    .collect();
            format!("Nothing new. {}", if active.is_empty() { "No mission is open.".into() } else { active.join("; ") })
        }
        "reply_user" => {
            e.say(here()?, "", "leader", "text", arg(a, "text")?, Value::Null)?;
            "Sent.".into()
        }
        "release_lead" => {
            e.settle_inbox(here()?, "external")?;
            e.release_lead(here()?, tr!("Rolica's own leader has this conversation again."))?;
            "Released.".into()
        }
        _ => bail!("unknown tool {name}"),
    })
}

/// Folders a leader may share from the user's checkout without asking.
const DEPENDENCIES: &[&str] =
    &["node_modules", "vendor", ".venv", "venv", "deps", "Pods", ".bundle", "bower_components", "elm-stuff", "third_party", ".yarn"];

fn none(v: &[String]) -> String {
    if v.is_empty() { "none".into() } else { v.join(", ") }
}

fn resolve(e: &Engine, name: &str, cwd: &str) -> Result<Project> {
    let all: Vec<Project> = e.db.list::<Project>("", "")?.into_iter().filter(|p| !p.archived).collect();
    if name.is_empty() {
        let cwd = crate::os::real(Path::new(cwd)).unwrap_or_default();
        let here = all.iter().filter(|p| cwd.starts_with(&p.path)).max_by_key(|p| p.path.len());
        // Work does not need a project.
        return here.or_else(|| all.iter().find(|p| p.id == DESK)).cloned().context("pass project; list_projects shows them");
    }
    let hits: Vec<&Project> = all.iter().filter(|p| p.id == name || p.name == name || p.path == name).collect();
    match hits.as_slice() {
        [p] => Ok((*p).clone()),
        [] => bail!("no project named {name}"),
        _ => bail!("several projects are named {name}; use the id from list_projects"),
    }
}

async fn overview(e: &Engine, p: &Project, c: Option<&Chat>) -> Result<String> {
    let mut s = format!(
        "# {} ({})\nPath: {}\nBase branch: {}\nChecks: {}\nSetup: {}\nLinks: {}\n",
        p.name,
        p.id,
        p.path,
        p.base_branch,
        none(&p.checks),
        none(&p.setup),
        none(&p.links)
    );
    if p.kind == Kind::Desk {
        s.push_str("Work here belongs to no project. Agents put what the user gets into a folder named after the mission's title, so briefs give file names only and no other place.\n");
    }
    s.push_str("\n## Missions\n");
    let ms = e.db.list::<Mission>(&p.id, "")?;
    for m in ms[ms.len().saturating_sub(15)..].iter().rev() {
        let t = e.db.list::<Task>(&p.id, &m.id)?;
        s.push_str(&format!(
            "- {} \"{}\": {} ({}/{} tasks done){}\n",
            m.id,
            m.title,
            word(&m.status),
            t.iter().filter(|t| t.status == TaskStatus::Done).count(),
            t.len(),
            if c.is_some_and(|c| c.id == m.chat) { "" } else { ", from another conversation" }
        ));
    }
    if ms.is_empty() {
        s.push_str("None yet.\n");
    }
    let others = e.others(p, c)?;
    if !others.is_empty() {
        s.push_str(&format!("\n## Other conversations\n{others}"));
    }
    for q in e.db.list::<Question>(&p.id, "")?.iter().filter(|q| q.answer.is_none() && c.is_some_and(|c| c.id == q.chat)) {
        s.push_str(&format!("Unanswered question: {}\n", q.question));
    }
    s.push_str("\n## CLIs\n");
    for h in e.db.list::<HarnessState>("", "")?.iter().filter(|h| h.installed && h.status != "disabled") {
        let q: Vec<String> = h.windows.iter().map(|w| format!("{} {:.0}% used", w.name, w.used_percent)).collect();
        s.push_str(&format!(
            "- {}: {}, up to {} access{}{}\n  Models by difficulty, as the user wants it: {}\n",
            h.name,
            h.status,
            word(&h.max_access),
            if h.on_request { ", kept back by the user: name it in a task only when the user asks for this CLI" } else { "" },
            if q.is_empty() { String::new() } else { format!(", {}", q.join(", ")) },
            e.picks_for_leader(h)
        ));
    }
    let notes = context::load(&e.repo(p), &format!("refs/heads/{}", p.base_branch)).await.unwrap_or_default();
    s.push_str(&format!("\n## Context\n{}", context::brief(&e.app_context(), &notes)));
    Ok(s)
}

/// A report as models really write it: empty strings and nulls for fields they mean to leave
/// out, lists and numbers in quotes, "High" or "critical" for a severity.
fn tidy(v: Value) -> Value {
    tidy_part(v, &["findings", "evidence", "learnings"], &["summary"])
}
/// `lists` and `texts` are what the schema wants in this part; `evidence` is a list in the report
/// itself and a text in what was learned.
fn tidy_part(mut v: Value, lists: &[&str], texts: &[&str]) -> Value {
    let Some(o) = v.as_object_mut() else { return v };
    o.retain(|_, v| !v.is_null() && v != "");
    for k in texts {
        if let Some(l) = o.get(*k).and_then(Value::as_array) {
            let lines: Vec<String> = l.iter().map(|x| x.as_str().map(String::from).unwrap_or_else(|| x.to_string())).collect();
            o.insert(k.to_string(), json!(lines.join("\n")));
        }
    }
    for k in lists.iter().copied() {
        let Some(v) = o.get_mut(k) else { continue };
        if let Some(s) = v.as_str() {
            *v = match serde_json::from_str::<Value>(s) {
                Ok(l @ Value::Array(_)) => l,
                _ if k == "evidence" || k == "files" => json!([s]),
                _ => continue,
            };
        }
        if let Some(l) = v.as_array_mut() {
            l.iter_mut().for_each(|v| *v = tidy_part(v.take(), &["files"], &["title", "detail", "file", "note", "evidence"]));
        }
    }
    for k in ["status", "verdict", "severity"] {
        if let Some(Value::String(s)) = o.get_mut(k) {
            *s = s.trim().to_lowercase().replace([' ', '-'], "_");
        }
    }
    if let Some(Value::String(s)) = o.get_mut("severity") {
        *s = match s.as_str() {
            "low" | "minor" | "info" | "nit" | "trivial" => "low",
            "medium" | "moderate" => "medium",
            _ => "high", // critical, blocker, major: better taken too seriously than overlooked
        }
        .into();
    }
    if let Some(l) = o.get_mut("line") {
        let first = |s: &str| s.split(|c: char| !c.is_ascii_digit()).find(|s| !s.is_empty())?.parse::<u64>().ok();
        *l = json!(l.as_u64().or_else(|| first(l.as_str()?)).unwrap_or(0).min(u32::MAX.into()));
    }
    v
}

/// How long an agent may take to end its turn once its report is in.
const AFTER_REPORT: std::time::Duration = std::time::Duration::from_secs(if cfg!(debug_assertions) { 8 } else { 90 });

fn submit_report(e: &Arc<Engine>, task: &str, run: &str, a: &Value) -> Result<String> {
    let t = e.db.get::<Task>(task)?;
    ensure!(t.status == TaskStatus::Running, "this task is no longer running");
    ensure!(!e.db.get::<Run>(run)?.reported, "you already submitted your report");
    let clean = tidy(a.clone());
    // Which part is wrong helps more than what the parser made of it.
    let wrong = |c: &Value| {
        let bad = |(k, v): (&String, &Value)| {
            let mut one = json!({"status":"done","summary":"x"});
            one[k] = v.clone();
            serde_json::from_value::<Report>(one).err().map(|e| format!("`{k}`: {e}"))
        };
        c.as_object().into_iter().flatten().filter_map(bad).collect::<Vec<_>>().join("; ")
    };
    let mut r: Report = serde_json::from_value(clean.clone()).with_context(|| format!("the report does not match the schema. {}", wrong(&clean)))?;
    ensure!(r.summary.trim().len() >= 10, "the summary is empty; the leader and later agents depend on it");
    check_english("the summary", &r.summary)?;
    for f in &r.findings {
        check_english("each finding", &format!("{}. {}", f.title, f.detail))?;
    }
    for l in &r.learnings {
        check_english("each learning", &l.note)?;
    }
    if t.gate && r.status == ReportStatus::Done {
        ensure!(r.verdict.is_some(), "your role must give a verdict: pass or changes_requested");
        if r.verdict == Some(Verdict::ChangesRequested) {
            ensure!(!r.findings.is_empty(), "list at least one finding so the author knows what to change");
        } else if r.findings.iter().any(|f| f.severity == "high") {
            bail!("a high severity finding and a pass contradict each other");
        }
    } else if !t.gate {
        r.verdict = None;
    }
    r.summary = clip(&r.summary, 20_000);
    r.findings.truncate(50);
    r.learnings.truncate(20);
    e.db.update::<Task>(task, |t| {
        for l in &r.learnings {
            if !t.learned.iter().any(|o| o.note == l.note) {
                t.learned.push(l.clone());
            }
        }
        t.report = Some(r);
    })?;
    e.db.update::<Run>(run, |r| r.reported = true)?;
    // Whoever goes on after this only spends the user's quota.
    let (me, run) = (e.clone(), run.to_string());
    tokio::spawn(async move {
        tokio::time::sleep(AFTER_REPORT).await;
        if let Some(l) = me.live.lock().unwrap().get(&run) {
            let _ = l.ctl.send(crate::harness::Ctl::Stop);
        }
    });
    Ok("Report received. You are finished; end your turn now without further work.".into())
}

impl Engine {
    /// What a mission changed in each of its projects.
    pub async fn mission_diff(&self, m: &Mission) -> Result<Vec<(Project, String)>> {
        let mut out = vec![];
        for part in m.parts.iter().filter(|_| m.approved_version > 0) {
            let p = self.project(&part.project)?;
            let (from, to) = range_of(m, part);
            let d = if to.is_empty() { String::new() } else { self.repo(&p).diff(&from, &to).await? };
            out.push((p, d));
        }
        Ok(out)
    }

    /// A file of a result, or as it was before.
    pub async fn result_file(&self, mission: &str, project: &str, path: &str, old: bool) -> Result<Vec<u8>> {
        let m = self.db.get::<Mission>(mission)?;
        let part = m.part(project).context(tr!("this mission does not work in that project"))?;
        let (from, to) = range_of(&m, part);
        let rev = if old { from } else { to };
        ensure!(!rev.is_empty() && !path.contains('\\'), tr!("there is nothing to look at yet"));
        self.repo(&self.project(project)?).blob(&rev, path).await
    }

    pub async fn task_diff(&self, t: &Task) -> Result<String> {
        if t.access != Access::Write || t.worktree.is_empty() {
            return Ok(String::new());
        }
        let repo = self.repo(&self.project(&t.place)?);
        let m = self.db.get::<Mission>(&t.mission)?;
        let wt = Path::new(&t.worktree);
        let done = if t.commit.is_empty() {
            String::new()
        } else {
            repo.git(&["show", "-m", "--first-parent", "--no-ext-diff", "--no-textconv", "--format=", &t.commit]).await.unwrap_or_default()
        };
        if !m.status.is_open() || !wt.join(".git").exists() {
            return Ok(done);
        }
        let live = repo.wt_diff(wt).await.unwrap_or_default();
        Ok(if live.is_empty() { done } else { live })
    }
}

/// The commits between which a mission's work in one project lies.
pub fn range_of(m: &Mission, part: &Part) -> (String, String) {
    match m.status {
        MissionStatus::Merged if part.merge_commit.is_empty() => Default::default(),
        MissionStatus::Merged => (format!("{}^1", part.merge_commit), part.merge_commit.clone()),
        MissionStatus::InReview if !part.review_commit.is_empty() => (part.base_commit.clone(), part.review_commit.clone()),
        _ => (part.base_commit.clone(), part.branch.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reports_as_models_write_them() {
        let r: Report = serde_json::from_value(tidy(json!({
            "status":"Done","summary":"Found something.","verdict":"changes requested","evidence":"cargo test: ok","learnings":null,
            "findings":[{"severity":"Critical","title":"a","detail":null,"file":"","line":null},{"severity":"minor","title":"b","line":"L12-14"},{"severity":"Medium","title":"c","line":7}]
        })))
        .unwrap();
        assert!(r.verdict == Some(Verdict::ChangesRequested) && r.evidence == ["cargo test: ok"]);
        let f: Vec<_> = r.findings.iter().map(|f| (f.severity.as_str(), f.line)).collect();
        assert_eq!(f, [("high", 0), ("low", 12), ("medium", 7)]);
        let r: Report =
            serde_json::from_value(tidy(json!({"status":"done","summary":"x","findings":"[{\"severity\":\"low\",\"title\":\"t\"}]"}))).unwrap();
        assert_eq!(r.findings.len(), 1);
        let r: Report = serde_json::from_value(tidy(json!({"status":"done","summary":["One.","Two."],"evidence":["ran it"],"learnings":[
            {"note":"a","evidence":"src/a.rs","files":"src/a.rs"},{"note":"b","evidence":["x","y"],"files":["b"]}]})))
        .unwrap();
        assert_eq!((r.summary.as_str(), r.evidence.len(), r.learnings[0].evidence.as_str()), ("One.\nTwo.", 1, "src/a.rs"));
        assert_eq!((r.learnings[0].files.len(), r.learnings[1].evidence.as_str()), (1, "x\ny"));
    }
}
