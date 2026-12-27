//! Everything a person can do with Rolica, once.
//!
//! The window calls these over HTTP and the terminal builds its commands from the same list, so
//! neither can do something the other cannot.
use crate::{
    config::{self, Access},
    context,
    db::blocking,
    engine::Engine,
    harness::clip,
    hooks::{EVENTS, Hook},
    install::Proof,
    mission::Who,
    model::*,
    models::{Level, Pick},
    oauth, os,
    roles::Role,
    sandbox,
    store::{Values, What},
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{path::Path, sync::Arc};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum K {
    Text,
    /// Several texts.
    List,
    Flag,
    Number,
    /// A file or folder on this machine.
    Path,
    /// Files on this machine, several.
    Files,
    /// `NAME=VALUE`, several.
    Pairs,
    /// Anything, as JSON.
    Json,
}
use K::{Flag, Json, List, Number, Pairs, Text};

pub struct Arg {
    pub name: &'static str,
    pub about: &'static str,
    pub kind: K,
    pub need: bool,
}
pub struct Action {
    pub name: &'static str,
    pub about: &'static str,
    pub args: &'static [Arg],
}

const fn must(name: &'static str, about: &'static str) -> Arg {
    Arg { name, about, kind: Text, need: true }
}
const fn may(name: &'static str, kind: K, about: &'static str) -> Arg {
    Arg { name, about, kind, need: false }
}
const fn act(name: &'static str, about: &'static str, args: &'static [Arg]) -> Action {
    Action { name, about, args }
}

const PROJECT: Arg = may("project", Text, tr!("Name, id or folder of the project; leave it out for \"No project\""));
const PROJECT_ALL: Arg = may("project", Text, tr!("Name, id or folder of the project; all projects if left out"));
const CHAT: Arg = must("chat", tr!("Conversation: its id or title, or `last`"));
const IN_CHAT: Arg = may("chat", Text, tr!("Conversation: its id or title; the last one if left out"));
const MISSION: Arg = must("id", tr!("Id of the mission, or `last` for the newest one"));
const EFFORT: &str = tr!("How hard to think: none, minimal, low, medium, high, xhigh, max or ultra; not every model has all of them");
const ULTRACODE: &str = tr!("Claude Code splits the work among many helpers of its own; uses far more of the quota");
const ROLE: Arg = must("name", tr!("Name of the role"));

pub const ACTIONS: &[Action] = &[
    act(
        "chat.send",
        tr!("Write to the leader: hand over work, ask, comment"),
        &[
            must("text", tr!("What to say")),
            PROJECT,
            may("chat", Text, tr!("Conversation to go on with: its id or title, or `last`; a new one if left out")),
            may("files", K::Files, tr!("Files to hand over with it; the team reads a copy")),
        ],
    ),
    act("chat.list", tr!("The conversations"), &[PROJECT_ALL, may("archived", Flag, tr!("Those that were put away"))]),
    act("chat.search", tr!("Find a conversation by its title, project or what was said"), &[must("text", tr!("Words to look for"))]),
    act("chat.show", tr!("One conversation with its missions"), &[CHAT, PROJECT]),
    act("chat.read", tr!("Show the latest messages"), &[PROJECT, IN_CHAT, may("count", Number, tr!("How many messages, 20 if left out"))]),
    act("chat.stop", tr!("Stop the leader's current turn"), &[PROJECT, IN_CHAT]),
    act("chat.release", tr!("Take the lead back from an outside session"), &[PROJECT, IN_CHAT]),
    act(
        "chat.edit",
        tr!("Rename a conversation, pin it, or mark it as new"),
        &[
            CHAT,
            may("title", Text, tr!("New title; an empty one lets Rolica choose")),
            may("pinned", Flag, tr!("Keep it at the top")),
            may("unread", Flag, tr!("Mark it as not read yet")),
            PROJECT,
        ],
    ),
    act("chat.fork", tr!("Begin a second conversation from what was said so far"), &[CHAT, PROJECT]),
    act(
        "chat.archive",
        tr!("Put a conversation away; writing into it brings it back"),
        &[CHAT, may("cancel", Flag, tr!("Cancel what is not finished in it")), PROJECT],
    ),
    act("chat.restore", tr!("Bring back a conversation that was put away"), &[CHAT]),
    act(
        "chat.delete",
        tr!("Delete a conversation for good; results that were taken stay in the project"),
        &[CHAT, may("cancel", Flag, tr!("Cancel what is not finished in it")), PROJECT],
    ),
    act("question.list", tr!("Questions from the leader that wait for your answer"), &[]),
    act("question.answer", tr!("Answer a question"), &[must("id", tr!("Id of the question")), must("text", tr!("Your answer"))]),
    act("project.list", tr!("The projects"), &[may("archived", Flag, tr!("Those hidden from the list"))]),
    act(
        "project.add",
        tr!("Add a folder you already have as a project"),
        &[Arg { name: "path", about: tr!("Path of the folder"), kind: K::Path, need: true }],
    ),
    act(
        "project.new",
        tr!("Create a new project"),
        &[
            must("name", tr!("Name of the project")),
            may("parent", K::Path, tr!("Folder to put it in, ~/Rolica if left out")),
            may("git", Flag, tr!("Manage it with Git, for software projects")),
        ],
    ),
    act(
        "project.edit",
        tr!("Change the settings of a project"),
        &[
            must("project", tr!("Name or id of the project")),
            may("name", Text, tr!("New name")),
            may("checks", List, tr!("Checks that must pass before a result is taken")),
            may("setup", List, tr!("Commands that prepare a fresh copy")),
            may("links", List, tr!("Folders of dependencies to share")),
            may("pinned", Flag, tr!("Keep it at the top")),
            may("archived", Flag, tr!("Hide it from the list")),
        ],
    ),
    act("project.notes", tr!("What the agents have noted about the project"), &[PROJECT]),
    act("project.open", tr!("Open the project's folder on this computer"), &[PROJECT, may("path", Text, tr!("A file or folder inside it"))]),
    act("mission.list", tr!("The missions"), &[PROJECT, may("all", Flag, tr!("Finished missions too"))]),
    act("mission.show", tr!("Plan, progress and result of a mission"), &[MISSION]),
    act(
        "mission.approve",
        tr!("Approve the plan so that the team starts"),
        &[MISSION, may("version", Number, tr!("The version of the plan you have seen"))],
    ),
    act(
        "mission.reject",
        tr!("Turn the plan down; with a comment, the leader revises it"),
        &[MISSION, may("text", Text, tr!("Your comment")), may("version", Number, tr!("The version of the plan you have seen"))],
    ),
    act("mission.diff", tr!("What a mission has changed"), &[MISSION]),
    act(
        "mission.preview",
        tr!("Get the address of a result file"),
        &[MISSION, may("path", Text, tr!("Path of the file")), may("project", Text, tr!("Id of the project, when the mission works in several"))],
    ),
    act("mission.accept", tr!("Take the result into the project"), &[MISSION, may("version", Text, tr!("The version of the result you have seen"))]),
    act(
        "mission.changes",
        tr!("Ask for changes to the result"),
        &[MISSION, may("text", Text, tr!("What should change")), may("comments", Json, tr!("Comments on lines: [{file, line, text}]"))],
    ),
    act("mission.undo", tr!("Undo a result you took"), &[MISSION]),
    act("mission.pause", tr!("Pause"), &[MISSION]),
    act("mission.resume", tr!("Go on"), &[MISSION]),
    act("mission.cancel", tr!("Cancel the mission"), &[MISSION]),
    act(
        "mission.assign",
        tr!("Choose who does a task: role, difficulty, CLI, model, thinking level"),
        &[
            MISSION,
            must("task", tr!("Key of the task")),
            may("role", Text, tr!("Role")),
            may("difficulty", Text, tr!("How difficult it is: easy, normal, hard or hardest")),
            may("cli", Text, "CLI"),
            may("model", Text, "Model"),
            may("effort", Text, EFFORT),
            may("ultracode", Flag, ULTRACODE),
        ],
    ),
    act("task.diff", tr!("Changes made by a task"), &[must("id", tr!("Id of the task"))]),
    act(
        "task.retry",
        tr!("Do a task again with new guidance"),
        &[
            must("id", tr!("Id of the task")),
            may("text", Text, tr!("Guidance")),
            may("difficulty", Text, tr!("How difficult it is: easy, normal, hard or hardest")),
        ],
    ),
    act("run.log", tr!("The record of one agent run"), &[must("id", tr!("Id of the run")), may("before", Number, tr!("Before this line"))]),
    act("run.stop", tr!("Stop an agent; its task is handed out again"), &[must("id", tr!("Id of the run"))]),
    act("role.list", tr!("The roles and how well each one does"), &[]),
    act("role.show", tr!("The whole description of a role"), &[ROLE]),
    act(
        "role.save",
        tr!("Create or change a role; what you leave out stays as it is"),
        &[
            ROLE,
            may("title", Text, tr!("Name to show")),
            may("description", Text, tr!("When to use it and when not to")),
            may("access", Text, tr!("read: look only; verify: try things in a copy; write: may change files")),
            may("gate", Flag, tr!("It judges the work of others")),
            may("body", Text, tr!("Instructions with ## Mission, ## Method, ## Quality bar, ## Limits; or a whole role file")),
            may("harnesses", List, tr!("CLIs in order of preference")),
            may("models", Pairs, tr!("Model for each CLI: claude=opus")),
            may("effort", Text, EFFORT),
            may("efforts", Pairs, tr!("Thinking level for each CLI: claude=high")),
            may("difficulty", Text, tr!("How difficult its work usually is: easy, normal, hard or hardest")),
            may("skills", List, "Skill"),
            may("mcps", List, "MCP server"),
            may("plugins", List, "Plugin"),
            may("tools", List, tr!("Only these tools may be used, for example shell(git *)")),
            may("deny", List, tr!("These tools may not be used")),
            may("paths", List, tr!("Only these paths may be changed: files, folders (docs/) or patterns (**/*.md)")),
        ],
    ),
    act("role.history", tr!("Earlier versions of a role"), &[ROLE]),
    act(
        "role.revert",
        tr!("Go back to an earlier version"),
        &[ROLE, Arg { name: "version", about: tr!("Number of the version"), kind: Number, need: true }],
    ),
    act("role.remove", tr!("Delete a role you made"), &[ROLE]),
    act("store.list", tr!("Installed skills, MCP servers and plugins"), &[]),
    act("store.search", tr!("Find something to install"), &[may("words", Text, tr!("Words to look for"))]),
    act(
        "store.look",
        tr!("See what a source holds before installing"),
        &[must("source", tr!("Web address, GitHub owner/repository, folder, file, npm:package, pypi:package or an MCP configuration"))],
    ),
    act(
        "store.add",
        tr!("Install from a source"),
        &[
            must("source", tr!("The source, or the stg_… id from store.look")),
            may("names", List, tr!("Only these items")),
            may("values", Pairs, tr!("Keys and settings it needs")),
            may("replace", Flag, tr!("Replace an item of the same name")),
        ],
    ),
    act(
        "store.remove",
        tr!("Remove from the store"),
        &[must("name", tr!("Name")), may("what", Text, tr!("skill, mcp or plugin, when names are the same"))],
    ),
    act(
        "store.update",
        tr!("Fetch the new version from the same source"),
        &[may("name", Text, tr!("Name; leave it out for all")), may("what", Text, tr!("skill, mcp or plugin, when names are the same"))],
    ),
    act(
        "store.set",
        tr!("Set keys and settings of an MCP server or plugin"),
        &[must("name", tr!("Name")), Arg { name: "values", about: tr!("NAME=VALUE; an empty value removes it"), kind: Pairs, need: true }],
    ),
    act("store.try", tr!("Try an MCP server and list its tools"), &[must("name", tr!("Name, or PLUGIN-SERVER for one inside a plugin"))]),
    act(
        "store.check",
        tr!("Get an item ready and see whether it works"),
        &[must("name", tr!("Name")), may("what", Text, tr!("skill, mcp or plugin, when names are the same"))],
    ),
    act(
        "store.fix",
        tr!("Agree to the suggested repair of an item that does not start"),
        &[
            must("name", tr!("Name")),
            may("no", Flag, tr!("Decline it instead")),
            may("what", Text, tr!("skill, mcp or plugin, when names are the same")),
        ],
    ),
    act(
        "store.read",
        tr!("Let an AI read the instructions before installing; it runs nothing"),
        &[must("source", tr!("The source, or the stg_… id from store.look"))],
    ),
    act("store.recipes", tr!("How things were installed when they worked"), &[may("name", Text, tr!("Only this item"))]),
    act("store.forget", tr!("Forget how an item was installed"), &[must("id", tr!("Id of the recipe, or the name of the item"))]),
    act(
        "store.tune",
        tr!("Limit the tools and folders of an MCP server"),
        &[must("name", tr!("Name")), may("tools", List, tr!("Only these tools")), may("write", List, tr!("Folders it may change"))],
    ),
    act("store.login", tr!("Sign in to an MCP server on the web"), &[must("name", tr!("Name, or PLUGIN-SERVER for one inside a plugin"))]),
    act("store.logout", tr!("Sign out of an MCP server"), &[must("name", tr!("Name"))]),
    act("skill.show", tr!("The text of a skill"), &[must("name", tr!("Name"))]),
    act(
        "skill.save",
        tr!("Write or change a skill"),
        &[must("name", tr!("Name")), must("about", tr!("When to use it")), must("body", tr!("The text, as Markdown"))],
    ),
    act("hook.list", tr!("The hooks and the events they can use"), &[]),
    act(
        "hook.save",
        tr!("Add or change a hook"),
        &[
            must("on", tr!("The event, see hook.list")),
            may("name", Text, tr!("Name")),
            may("run", Text, tr!("Command to run; it gets JSON, and exit code 2 refuses")),
            may("url", Text, tr!("Address that receives JSON")),
            may("text", Text, tr!("Reminder sent to the agent")),
            may("tool", Text, tr!("Only for this tool, for example shell(rm *)")),
            may("role", Text, tr!("Only for this role")),
            may("project", Text, tr!("Only for this project")),
            may("cli", Text, tr!("Only for this CLI")),
            may("timeout", Number, tr!("Most seconds it may take")),
            may("off", Flag, tr!("Switch it off for now")),
        ],
    ),
    act("hook.remove", tr!("Delete a hook"), &[must("name", tr!("Name"))]),
    act("hook.test", tr!("Try a hook with sample data"), &[must("name", tr!("Name"))]),
    act("cli.list", tr!("The CLIs, their remaining quota and models"), &[]),
    act(
        "cli.models",
        tr!("The models of a CLI, and which of them the team uses for easy, normal, hard and hardest work"),
        &[
            must("name", tr!("Name of the CLI")),
            may(
                "picks",
                List,
                tr!("The new list, for example \"hard opus high\": difficulty, model, thinking level; an empty one goes back to the suggestion"),
            ),
        ],
    ),
    act("cli.check", tr!("Check the CLIs and quotas again now"), &[]),
    act("cli.look", tr!("Ask a CLI in the background for its newest list of models"), &[must("name", tr!("Name of the CLI"))]),
    act("cli.retry", tr!("Use a CLI again that is set aside"), &[must("name", tr!("Name of the CLI"))]),
    act("cli.forget", tr!("Take the login of a CLI away from Rolica"), &[must("name", tr!("Name of the CLI"))]),
    act("proposal.list", tr!("Suggestions that wait for your decision"), &[]),
    act(
        "proposal.accept",
        tr!("Agree to a suggestion"),
        &[must("id", tr!("Id of the suggestion")), may("values", Pairs, tr!("Keys that the thing to install asks for"))],
    ),
    act("proposal.decline", tr!("Decline a suggestion"), &[must("id", tr!("Id of the suggestion"))]),
    act("setup.status", tr!("What this computer needs and how far along it is"), &[]),
    act(
        "setup.install",
        tr!("Fetch from the publisher and install: git, claude, codex, agy, copilot, opencode, node, uv, app"),
        &[Arg { name: "names", about: tr!("What to install or update"), kind: List, need: true }],
    ),
    act(
        "setup.login",
        tr!("Open the sign-in window of a CLI"),
        &[must("name", tr!("Name of the CLI")), may("way", Text, tr!("Which way to sign in, where there are several"))],
    ),
    act("settings.show", tr!("All settings"), &[]),
    act(
        "settings.set",
        tr!("Change a setting"),
        &[
            must("key", tr!("Its name, for example max_agents or harness.claude.model")),
            may("value", Json, tr!("The value; leave it out for the default")),
        ],
    ),
    act("settings.fonts", tr!("Fonts on this computer that can show your language"), &[]),
    act(
        "text.translate",
        tr!("Translate texts with a small AI model; what was translated once is remembered"),
        &[
            may("text", Text, tr!("What to translate")),
            may("texts", List, tr!("Several texts at once")),
            may("to", Text, tr!("Language, for example en; your own if left out")),
        ],
    ),
    act("rules.show", tr!("Rules for every agent"), &[]),
    act("rules.set", tr!("Rewrite the rules"), &[must("text", tr!("What to say"))]),
    act("backup.now", tr!("Back up the data now"), &[]),
    act(
        "update.check",
        tr!("Look for a newer version of Rolica"),
        &[may("known", Flag, tr!("Only what is known already, without asking on the Internet"))],
    ),
    act(
        "update.now",
        tr!("Fetch the newest version and put it in place; if it does not start, the one from before comes back"),
        &[may("again", Flag, tr!("Also when it is the newest already: fetch it again and put it in place"))],
    ),
    act("uninstall.look", tr!("What would go away with Rolica, what is unfinished, and how much room it takes"), &[]),
    act(
        "uninstall.now",
        tr!("Take Rolica off this computer"),
        &[
            must("data", tr!("keep: for the day you install it again; delete: everything of Rolica goes, your projects stay")),
            may("sure", Flag, tr!("Needed to delete the data")),
        ],
    ),
    act("doctor.run", tr!("Check this computer: Git, safety limits, CLIs, roles, store"), &[]),
    act("files.list", tr!("The folders inside a folder, to choose from"), &[may("path", K::Path, tr!("The path, your personal folder if left out"))]),
];

/// Arguments of one call.
struct A<'a>(&'a Value);
impl A<'_> {
    fn text(&self, k: &str) -> Result<&str> {
        self.opt(k).with_context(|| tr!("{0} is missing", k))
    }
    fn opt(&self, k: &str) -> Option<&str> {
        self.0[k].as_str().map(str::trim).filter(|s| !s.is_empty())
    }
    fn list(&self, k: &str) -> Option<Vec<String>> {
        match &self.0[k] {
            Value::Array(a) => Some(a.iter().filter_map(|s| s.as_str()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()),
            Value::String(s) => Some(s.lines().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()),
            _ => None,
        }
    }
    fn flag(&self, k: &str) -> Option<bool> {
        self.0[k].as_bool()
    }
    fn number(&self, k: &str) -> Option<i64> {
        self.0[k].as_i64().or_else(|| self.0[k].as_str()?.parse().ok())
    }
    fn pairs(&self, k: &str) -> Values {
        let line = |s: &str| s.split_once('=').map(|(k, v)| (k.trim().to_string(), v.trim().to_string()));
        match &self.0[k] {
            Value::Object(o) => o.iter().map(|(k, v)| (k.clone(), v.as_str().map(String::from).unwrap_or_else(|| v.to_string()))).collect(),
            Value::Array(a) => a.iter().filter_map(|s| line(s.as_str()?)).collect(),
            _ => Values::new(),
        }
    }
}

impl Engine {
    /// A project as people name it.
    pub fn find_project(&self, name: Option<&str>) -> Result<Project> {
        let Some(name) = name else { return self.project(DESK) };
        let path = os::real(&os::expand(name, &self.paths.home)).ok().map(|p| p.to_string_lossy().into_owned());
        let all = self.db.list::<Project>("", "")?;
        let hits: Vec<&Project> = all.iter().filter(|p| p.id == name || p.name == name || path.as_ref() == Some(&p.path)).collect();
        match hits.as_slice() {
            [p] => Ok((*p).clone()),
            [] => bail!(tr!("there is no project {0}", name)),
            _ => bail!(tr!("several projects are called {0}; use the id instead", name)),
        }
    }

    fn find_mission(&self, id: &str) -> Result<Mission> {
        if id == "last" {
            return self.db.list::<Mission>("", "")?.into_iter().max_by_key(|m| m.created).context(tr!("there is no mission yet"));
        }
        self.db.find::<Mission>(id)?.with_context(|| tr!("there is no mission {0}", id))
    }

    /// Things in the open that the page shows at once.
    fn roles_changed(&self) {
        self.db.publish(json!({"type":"roles"}));
    }
}

fn work(e: &Engine, m: &Mission) -> Result<Value> {
    let (tasks, runs) = (e.db.list::<Task>(&m.project, &m.id)?, e.db.list::<Run>(&m.project, &m.id)?);
    let who = e.who(m, &tasks);
    Ok(json!({"mission":m,"task":tasks,"run":runs,"note":e.notes(&m.id, &m.project),"who":who}))
}

/// Work that takes long or waits for others, off the threads that serve everybody.
async fn slow<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(f).await?
}

pub async fn run(e: &Arc<Engine>, name: &str, args: &Value) -> Result<Value> {
    let a = A(args);
    let ok = || Ok(json!({"ok":true}));
    let store = || e.roles.store.clone();
    let this_chat = || e.find_chat(a.opt("project"), a.opt("chat").unwrap_or("last"));
    match name {
        "chat.send" => {
            let c = match a.opt("chat") {
                // Whoever goes on with the last one means the first, too.
                Some("last") => e.last_chat(&e.find_project(a.opt("project"))?.id)?,
                Some(name) => Some(e.find_chat(a.opt("project"), name)?),
                None => None,
            };
            let p = match &c {
                Some(c) => e.project(&c.project)?,
                None => e.find_project(a.opt("project"))?,
            };
            let c = e.user_says(&p, c, args["text"].as_str().unwrap_or(""), &a.list("files").unwrap_or_default())?;
            Ok(json!({"project":p.id,"chat":c.id}))
        }
        "chat.list" => {
            let p = a.opt("project").map(|p| e.find_project(Some(p))).transpose()?;
            let away = a.flag("archived").unwrap_or(false);
            let mut all = e.db.list::<Chat>(p.as_ref().map_or("", |p| &p.id), "")?;
            all.retain(|c| c.archived.is_some() == away);
            all.sort_by_key(|c| std::cmp::Reverse(c.archived.unwrap_or(c.active)));
            Ok(json!(all))
        }
        "chat.search" => {
            let (me, words) = (e.clone(), a.text("text")?.to_string());
            Ok(json!(slow(move || me.search_chats(&words)).await?))
        }
        "chat.show" => e.whole_chat(&this_chat()?),
        "chat.read" => {
            // A project where nobody has talked yet has nothing to read.
            let c = match a.opt("chat") {
                Some(name) => Some(e.find_chat(a.opt("project"), name)?),
                None => e.last_chat(&e.find_project(a.opt("project"))?.id)?,
            };
            let count = a.number("count").unwrap_or(20).clamp(1, 1000) as usize;
            Ok(json!(c.map(|c| e.db.said(&c, count)).transpose()?.unwrap_or_default()))
        }
        "chat.stop" => {
            let c = this_chat()?;
            e.stop_runs(|l| l.chat == c.id && l.task.is_empty());
            ok()
        }
        "chat.release" => {
            e.release_lead(&this_chat()?.id, tr!("You gave the conversation back to Rolica's own leader."))?;
            ok()
        }
        "chat.edit" => {
            let c = this_chat()?;
            // Without a title of the user's it goes back to the one it would have had.
            let mut first = String::new();
            if args["title"].as_str().is_some_and(|t| t.trim().is_empty()) {
                let said =
                    || Ok::<_, anyhow::Error>(e.db.said(&c, 3000)?.into_iter().find(|m| m.from == "user").map(|m| crate::chats::title_of(&m.text)));
                first = e.missions_of(&c)?.into_iter().next().map(|m| m.title).map_or_else(said, |t| Ok(Some(t)))?.unwrap_or_default();
            }
            Ok(json!(e.db.update::<Chat>(&c.id, |c| {
                if let Some(t) = args["title"].as_str().map(str::trim) {
                    c.named = !t.is_empty();
                    c.title = if c.named { clip(&t.split_whitespace().collect::<Vec<_>>().join(" "), 200) } else { first };
                }
                c.pinned = a.flag("pinned").unwrap_or(c.pinned);
                c.unread = a.flag("unread").unwrap_or(c.unread);
            })?))
        }
        "chat.fork" => Ok(json!(e.fork_chat(&this_chat()?.id)?)),
        "chat.archive" => {
            e.archive_chat(&this_chat()?.id, a.flag("cancel").unwrap_or(false)).await?;
            ok()
        }
        "chat.restore" => Ok(json!(e.restore_chat(&this_chat()?.id)?)),
        "chat.delete" => {
            e.delete_chat(&this_chat()?.id, a.flag("cancel").unwrap_or(false)).await?;
            ok()
        }
        "question.list" => Ok(json!(e.db.list::<Question>("", "")?.into_iter().filter(|q| q.answer.is_none()).collect::<Vec<_>>())),
        "question.answer" => {
            e.answer(a.text("id")?, a.text("text")?)?;
            ok()
        }

        "project.list" => {
            let away = a.flag("archived").unwrap_or(false);
            Ok(json!(e.db.list::<Project>("", "")?.into_iter().filter(|p| p.archived == away).collect::<Vec<_>>()))
        }
        "project.add" => Ok(json!(e.add_project(&os::expand(a.text("path")?, &e.paths.home)).await?)),
        "project.new" => {
            let parent = a.opt("parent").map(|s| os::expand(s, &e.paths.home));
            Ok(json!(e.create_project(a.text("name")?, parent.as_deref(), a.flag("git").unwrap_or(false)).await?))
        }
        "project.edit" => {
            let p = e.find_project(Some(a.text("project")?))?;
            Ok(json!(e.db.update::<Project>(&p.id, |p| {
                if let Some(n) = a.opt("name") {
                    p.name = n.into();
                }
                for (to, k) in [(&mut p.checks, "checks"), (&mut p.setup, "setup")] {
                    if let Some(v) = a.list(k) {
                        *to = v;
                    }
                }
                if let Some(v) = a.list("links") {
                    p.links = v.into_iter().filter(|l| Path::new(l).is_relative() && !l.split(['/', '\\']).any(|c| c == "..")).collect();
                }
                if let Some(v) = a.flag("archived").filter(|_| p.kind != Kind::Desk) {
                    p.archived = v;
                }
                p.pinned = a.flag("pinned").unwrap_or(p.pinned);
            })?))
        }
        "project.notes" => {
            let p = e.find_project(a.opt("project"))?;
            Ok(json!(context::load(&e.repo(&p), &format!("refs/heads/{}", p.base_branch)).await?))
        }
        "project.open" => {
            let p = e.find_project(a.opt("project"))?;
            let root = os::real(Path::new(&p.path)).with_context(|| tr!("{0} was not found", p.path))?;
            let at = match a.opt("path") {
                Some(rel) => os::real(&root.join(rel)).with_context(|| tr!("{0} was not found", rel))?,
                None => root.clone(),
            };
            ensure!(at.starts_with(&root), tr!("the path is outside the project"));
            // Only show; a file made by an agent is never started from here.
            os::open_path(if at.is_dir() { &at } else { at.parent().unwrap_or(&root) })?;
            ok()
        }

        "mission.list" => {
            let p = a.opt("project").map(|p| e.find_project(Some(p))).transpose()?;
            let all = a.flag("all").unwrap_or(false);
            Ok(json!(
                e.db.list::<Mission>(p.as_ref().map_or("", |p| &p.id), "")?.into_iter().filter(|m| all || m.status.is_open()).collect::<Vec<_>>()
            ))
        }
        "mission.show" => work(e, &e.find_mission(a.text("id")?)?),
        "mission.approve" => {
            let m = e.find_mission(a.text("id")?)?;
            e.approve_plan(&m.id, a.number("version").map_or(m.plan_version, |v| v as u32)).await?;
            ok()
        }
        "mission.reject" => {
            e.reject_plan(&e.find_mission(a.text("id")?)?.id, a.number("version").map(|v| v as u64), a.opt("text").unwrap_or(""))?;
            ok()
        }
        "mission.diff" => {
            let m = e.find_mission(a.text("id")?)?;
            let parts: Vec<Value> = e
                .mission_diff(&m)
                .await?
                .into_iter()
                .map(|(p, d)| json!({"project":p.id,"name":p.name,"kind":p.kind,"diff":clip(&d, 3_000_000),"cut":d.len() > 3_000_000}))
                .collect();
            Ok(json!({"version":m.review,"parts":parts}))
        }
        "mission.preview" => {
            let m = e.find_mission(a.text("id")?)?;
            let project = a.opt("project").or(m.parts.first().map(|p| p.project.as_str())).context(tr!("this mission has no files"))?.to_string();
            ensure!(m.part(&project).is_some(), tr!("this mission does not work in that project"));
            let mut all = e.previews.lock().unwrap();
            let token = match all.iter().find(|v| v.1 == m.id && v.2 == project) {
                Some(v) => v.0.clone(),
                None => {
                    let t = crate::engine::random_token();
                    all.push((t.clone(), m.id.clone(), project));
                    if all.len() > 200 {
                        all.remove(0);
                    }
                    t
                }
            };
            Ok(
                json!({"url":format!("{}/view/{token}/{}", e.base_url.replace("127.0.0.1", &e.host), a.opt("path").unwrap_or("").split('/').map(crate::oauth::enc).collect::<Vec<_>>().join("/"))}),
            )
        }
        "mission.accept" => {
            let m = e.find_mission(a.text("id")?)?;
            let version = a.opt("version").unwrap_or(&m.review).to_string();
            Ok(json!({"result":e.merge(&m.id, &version).await?}))
        }
        "mission.changes" => {
            let comments = args["comments"].as_array().map(Vec::as_slice).unwrap_or(&[]);
            e.request_changes(&e.find_mission(a.text("id")?)?.id, a.opt("text").unwrap_or(""), comments)?;
            ok()
        }
        "mission.undo" => {
            e.undo(&e.find_mission(a.text("id")?)?.id).await?;
            ok()
        }
        "mission.pause" | "mission.resume" => {
            e.pause(&e.find_mission(a.text("id")?)?.id, name == "mission.pause")?;
            ok()
        }
        "mission.cancel" => {
            e.cancel_mission(&e.find_mission(a.text("id")?)?.id).await?;
            ok()
        }
        "mission.assign" => {
            let who = Who {
                role: a.opt("role"),
                cli: args["cli"].as_str(),
                model: args["model"].as_str(),
                effort: args["effort"].as_str(),
                difficulty: a.opt("difficulty").map(Level::parse).transpose()?,
                ultracode: a.flag("ultracode"),
            };
            Ok(json!(e.assign(&e.find_mission(a.text("id")?)?.id, a.text("task")?, who)?))
        }
        "task.diff" => {
            let t = e.db.get::<Task>(a.text("id")?)?;
            Ok(json!({"diff":clip(&e.task_diff(&t).await?, 1_000_000)}))
        }
        "task.retry" => {
            let said = e.in_english(a.opt("text").unwrap_or("")).await;
            let said = if said.is_empty() { said } else { format!("(from the user) {said}") };
            e.retry_task(&e.db.get::<Task>(a.text("id")?)?, &said, a.opt("difficulty").map(Level::parse).transpose()?)?;
            ok()
        }
        "run.log" => Ok(json!({"entries":e.db.logs(a.text("id")?, a.number("before").unwrap_or(i64::MAX), 300)?})),
        "run.stop" => {
            let id = a.text("id")?;
            ensure!(e.live.lock().unwrap().contains_key(id), tr!("this agent is no longer running"));
            e.live.lock().unwrap().get(id).map(|l| l.ctl.send(crate::harness::Ctl::Stop));
            ok()
        }

        "role.list" => {
            let (roles, errors) = e.roles.all();
            let roles: Vec<Value> = roles.iter().map(|r| e.role_for_user(r)).collect();
            Ok(json!({"roles":roles,"errors":errors,"stats":e.role_stats()?}))
        }
        "role.show" => Ok(e.role_for_user(&e.roles.get(a.text("name")?)?)),
        "role.save" => {
            let name = a.text("name")?;
            let mut had = e.roles.get(name).unwrap_or_else(|_| Role { name: name.into(), ..Default::default() });
            // A whole role file, such as one from somebody else.
            let file = a.opt("body").filter(|b| b.starts_with("+++")).map(Role::parse).transpose()?;
            let whole = file.is_some();
            if let Some(f) = file {
                ensure!(f.name == name, tr!("this file describes the role {0}", f.name));
                had = f;
            }
            let list = |k: &str, had: &Vec<String>| a.list(k).unwrap_or_else(|| had.clone());
            // An empty text is a wish to clear it, a missing one is not.
            let text = |k: &str, had: &str| args[k].as_str().map(str::trim).unwrap_or(had).to_string();
            let r = Role {
                title: text("title", if had.title.is_empty() { name } else { &had.title }),
                description: text("description", &had.description),
                access: match a.opt("access") {
                    Some(x) => serde_json::from_value(json!(x)).context(tr!("access must be read, verify or write"))?,
                    None => had.access,
                },
                gate: a.flag("gate").unwrap_or(had.gate),
                body: if whole { had.body.clone() } else { text("body", &had.body) },
                harnesses: list("harnesses", &had.harnesses),
                models: if args["models"].is_null() {
                    had.models.clone()
                } else {
                    a.pairs("models").into_iter().filter(|(_, v)| !v.is_empty()).collect()
                },
                effort: text("effort", &had.effort),
                efforts: if args["efforts"].is_null() {
                    had.efforts.clone()
                } else {
                    a.pairs("efforts").into_iter().filter(|(_, v)| !v.is_empty()).collect()
                },
                difficulty: match args["difficulty"].as_str().map(str::trim) {
                    Some("") => None,
                    Some(d) => Some(Level::parse(d)?),
                    None => had.difficulty,
                },
                skills: list("skills", &had.skills),
                mcps: list("mcps", &had.mcps),
                plugins: list("plugins", &had.plugins),
                tools: list("tools", &had.tools),
                deny: list("deny", &had.deny),
                paths: list("paths", &had.paths),
                by: "user".into(),
                why: String::new(),
                ..had
            };
            // Agents read it, so it is kept in English whatever it was written in.
            let r = Role {
                title: e.in_english(&r.title).await,
                description: e.in_english(&r.description).await,
                body: e.sections_in_english(&r.body).await,
                ..r
            };
            e.can_be_given(&r)?;
            let r = blocking(|| e.roles.save(r))?;
            e.roles_changed();
            Ok(json!(r))
        }
        "role.history" => Ok(json!(e.roles.history(a.text("name")?))),
        "role.revert" => {
            let r = e.roles.revert(a.text("name")?, a.number("version").context(tr!("version is missing"))? as u32)?;
            e.roles_changed();
            Ok(json!(r))
        }
        "role.remove" => {
            e.roles.remove(a.text("name")?)?;
            e.roles_changed();
            ok()
        }

        "store.list" => {
            let s = store();
            let (items, errors) = slow(move || Ok(s.items())).await?;
            let signed: Vec<&str> =
                items.iter().flat_map(|i| &i.servers).filter(|d| d.web && oauth::has(&e.roles.store, &d.name)).map(|d| d.name.as_str()).collect();
            let used = |i: &crate::store::Item| -> Vec<String> {
                let has = |r: &Role| match i.what {
                    What::Skill => r.skills.contains(&i.name),
                    What::Mcp => r.mcps.contains(&i.name),
                    What::Plugin => r.plugins.contains(&i.name),
                };
                e.roles.all().0.iter().filter(|r| has(r)).map(|r| r.name.clone()).collect()
            };
            let used: std::collections::BTreeMap<String, Vec<String>> =
                items.iter().map(|i| (format!("{}:{}", i.what, i.name), used(i))).filter(|(_, v)| !v.is_empty()).collect();
            let recipes = e.roles.store.recipes();
            let mut shown = familiar(json!(items));
            for (v, i) in shown.as_array_mut().into_iter().flatten().zip(&items) {
                v["proof"] = e.proof(i.what, &i.name).map_or(Value::Null, |p| proof(&p));
                v["recipe"] = json!(recipes.iter().find(|r| r.name == i.name && r.what == i.what.to_string() && r.source == i.origin.source));
            }
            Ok(json!({"items":shown,"errors":errors,"signed_in":signed,"used_by":used,"recipes":recipes.len()}))
        }
        "store.search" => {
            let (s, words, lists) = (store(), a.opt("words").unwrap_or("").to_string(), e.cfg.marketplaces.clone());
            let (list, errors) = slow(move || Ok(s.search(&words, &lists))).await?;
            Ok(json!({"list":list.into_iter().take(200).collect::<Vec<_>>(),"errors":errors}))
        }
        "store.look" => {
            let (s, source) = (store(), a.text("source")?.to_string());
            let mut found = json!(slow(move || s.look(&source)).await?);
            found["offers"] = familiar(found["offers"].take());
            Ok(found)
        }
        "store.add" => {
            let (s, source, names, values, replace) =
                (store(), a.text("source")?.to_string(), a.list("names").unwrap_or_default(), a.pairs("values"), a.flag("replace").unwrap_or(false));
            let got = slow(move || {
                let id = if s.waits(&source) {
                    source
                } else {
                    let f = s.look(&source)?;
                    ensure!(!f.offers.is_empty(), tr!("that is a list of many things; pick one source from it with `store search` or `store look`"));
                    f.id
                };
                s.take(&id, &names, &values, "user", replace)
            })
            .await?;
            for i in &got {
                e.check_new(i.what, &i.name, "");
            }
            e.roles_changed();
            Ok(json!(got))
        }
        "store.remove" => {
            let name = a.text("name")?;
            let what = e.roles.store.kind_of(name, a.opt("what"))?;
            blocking(|| e.roles.store.remove(what, name))?;
            e.db.delete::<Proof>(&format!("{what}:{name}"))?;
            e.roles_changed();
            ok()
        }
        "store.update" => {
            let s = store();
            let one = a.opt("name").map(|n| Ok::<_, anyhow::Error>((s.kind_of(n, a.opt("what"))?, n.to_string()))).transpose()?;
            let r = slow(move || {
                let all = match one {
                    Some(x) => vec![x],
                    None => s
                        .items()
                        .0
                        .into_iter()
                        .filter(|i| i.origin.at.is_some() && i.origin.source != crate::store::OWN)
                        .map(|i| (i.what, i.name))
                        .collect(),
                };
                Ok(s.update(&all))
            })
            .await?;
            for (w, n, _) in r.iter().filter(|(_, _, r)| matches!(r, Ok(true))) {
                e.check_soon(*w, n, "", true);
            }
            e.roles_changed();
            Ok(json!(
                r.into_iter()
                    .map(|(w, n, r)| match r {
                        Ok(new) => json!({"what":w,"name":n,"updated":new}),
                        Err(e) => json!({"what":w,"name":n,"error":crate::plain::error(&e)}),
                    })
                    .collect::<Vec<_>>()
            ))
        }
        "store.set" => {
            let name = a.text("name")?;
            let s = store();
            let item = [What::Mcp, What::Plugin].into_iter().find(|w| s.has(*w, name)).map(|w| (w, name.to_string()));
            // A server inside a plugin has a sign-in of its own.
            let item = item.or_else(|| s.server(name).ok()?.1.map(|(_, p)| (What::Plugin, p.name)));
            let (what, owner) = item.with_context(|| tr!("the store has no {0}", name))?;
            let had = s.values(name);
            blocking(|| s.set_values(name, &a.pairs("values")))?;
            if s.values(name) != had {
                e.check_soon(what, &owner, "", true);
            }
            e.roles_changed();
            ok()
        }
        "store.try" => {
            let name = a.text("name")?;
            let r = e.try_server(name).await;
            // What is written about it has to go with what just happened.
            let what = if e.roles.store.has(What::Mcp, name) { What::Mcp } else { What::Plugin };
            let owner = e.roles.store.owner(name);
            if r.is_ok() != e.proof(what, &owner).is_some_and(|p| p.stage == "works") && e.roles.store.has(what, &owner) {
                e.check_soon(what, &owner, "", true);
            }
            Ok(json!(
                r?.tools.iter().map(|t| json!({"name":t["name"],"about":clip(t["description"].as_str().unwrap_or(""), 600)})).collect::<Vec<_>>()
            ))
        }
        "store.check" => {
            let name = a.text("name")?;
            let what = e.roles.store.kind_of(name, a.opt("what"))?;
            // Pressed again while it is under way, nothing more is to be done.
            if e.proof(what, name).is_none_or(|p| p.stage != "checking") {
                e.check_soon(what, name, "", true);
            }
            ok()
        }
        "store.fix" => {
            let name = a.text("name")?;
            let what = e.roles.store.kind_of(name, a.opt("what"))?;
            blocking(|| e.decide_fix(what, name, !a.flag("no").unwrap_or(false)))?;
            ok()
        }
        "store.read" => {
            let (s, source) = (store(), a.text("source")?.to_string());
            let id = slow(move || if s.waits(&source) { Ok(source) } else { Ok(s.look(&source)?.id) }).await?;
            let read = e.read_guides(&id).await?;
            Ok(json!({"id":id,"guides":read}))
        }
        "store.recipes" => {
            let all = blocking(|| e.roles.store.recipes());
            Ok(json!(all.into_iter().filter(|r| a.opt("name").is_none_or(|n| r.name == n)).map(|r| json!(r)).collect::<Vec<_>>()))
        }
        "store.forget" => {
            blocking(|| e.roles.store.forget_recipe(a.text("id")?))?;
            e.roles_changed();
            ok()
        }
        "store.tune" => {
            blocking(|| e.roles.store.tune(a.text("name")?, a.list("tools"), a.list("write")))?;
            ok()
        }
        "store.login" => {
            let (s, name, base) = (store(), a.text("name")?.to_string(), e.base_url.clone());
            Ok(json!({"url":slow(move || oauth::begin(&s, &name, &base)).await?}))
        }
        "store.logout" => {
            oauth::forget(&e.roles.store, a.text("name")?)?;
            e.roles_changed();
            ok()
        }
        "skill.show" => {
            let name = a.text("name")?;
            let d = e.roles.store.skill_dir(name, None).with_context(|| tr!("there is no skill {0}", name))?;
            let text = std::fs::read_to_string(d.join("SKILL.md"))?;
            let (head, body) = crate::store::front(&text);
            Ok(json!({"name":name,"about":head.get("description"),"body":body,"path":d,"own":d.starts_with(e.paths.skills())}))
        }
        "skill.save" => {
            let (about, body) = (e.in_english(a.text("about")?).await, e.in_english(a.text("body")?).await);
            blocking(|| e.roles.store.write_skill(a.text("name")?, &about, &body, "user"))?;
            e.roles_changed();
            ok()
        }

        "hook.list" => {
            let events: Vec<Value> = EVENTS.iter().map(|(n, about, refuse)| json!({"name":n,"about":about,"may_refuse":refuse})).collect();
            Ok(json!({"hooks":e.hooks()?,"events":events}))
        }
        "hook.save" => {
            let mut v = args.clone();
            if let Some(o) = v.as_object_mut() {
                o.retain(|_, v| !v.is_null());
            }
            let mut h = serde_json::from_value::<Hook>(v).context("hook")?;
            h.text = e.in_english(&h.text).await;
            e.save_hook(h)?;
            ok()
        }
        "hook.remove" => {
            e.remove_hook(a.text("name")?)?;
            ok()
        }
        "hook.test" => {
            let name = a.text("name")?;
            let h = e.hooks()?.into_iter().find(|h| h.name == name).with_context(|| tr!("there is no hook {0}", name))?;
            let (code, out, err) = e.try_hook(&h).await?;
            Ok(json!({"code":code,"out":clip(&out, 4000),"err":clip(&err, 4000)}))
        }

        "cli.list" => {
            let used = e.used_tokens()?;
            Ok(json!(e.db.list::<HarnessState>("", "")?.into_iter().map(|h| json!({"cli":h,"tokens":used.get(&h.name)})).collect::<Vec<_>>()))
        }
        "cli.models" => {
            let name = a.text("name")?;
            let cfg = e.cfg.harness.get(name).with_context(|| tr!("there is no CLI called {0}", name))?;
            if let Some(lines) = a.list("picks") {
                let picks: Vec<Pick> = lines.iter().map(|l| Pick::parse(l)).collect::<Result<_>>()?;
                // What was on the list already may stay, whatever became of it since.
                for p in picks.iter().filter(|p| !cfg.picks.iter().any(|h| h.model == p.model)) {
                    e.can_be_chosen(name, &p.model, &p.effort, p.ultracode)?;
                }
                for p in picks.iter().filter(|p| p.ultracode) {
                    e.can_be_chosen(name, &p.model, &p.effort, true)?;
                }
                change_settings(e, &format!("harness.{name}.picks"), &if picks.is_empty() { Value::Null } else { json!(picks) })?;
                e.renew_picks(name)?;
                e.poke();
            } else if let Some(look) = e.look_again(name) {
                look.await?;
            }
            let st = e.cli(name);
            let picks: Vec<String> = e.picks(&st).iter().map(Pick::line).collect();
            Ok(json!({"cli":st,"picks":picks}))
        }
        "cli.look" => {
            drop(e.look_again(a.text("name")?));
            ok()
        }
        "cli.check" => {
            tokio::join!(e.probe_all(), e.look_for_news(true));
            e.poke();
            Ok(json!(e.db.list::<HarnessState>("", "")?))
        }
        "cli.retry" => {
            let name = a.text("name")?;
            ensure!(e.cfg.harness.contains_key(name), tr!("there is no CLI called {0}", name));
            e.probe_all().await;
            e.retry_harness(name)?;
            ok()
        }
        "cli.forget" => {
            let name = a.text("name")?;
            ensure!(e.cfg.harness.contains_key(name), tr!("there is no CLI called {0}", name));
            let busy = e.live.lock().unwrap().values().any(|l| l.harness == name);
            ensure!(!busy, tr!("{0} is working right now; stop its work first", crate::setup::title(name)));
            blocking(|| e.logins.forget(name))?;
            e.probe_all().await;
            ok()
        }

        "proposal.list" => Ok(json!(e.db.list::<Proposal>("", "")?.into_iter().filter(|p| p.status == "open").collect::<Vec<_>>())),
        "proposal.accept" | "proposal.decline" => {
            e.decide_proposal(a.text("id")?, name == "proposal.accept", &a.pairs("values"))?;
            ok()
        }

        "setup.status" => e.setup_status().await,
        "setup.install" => {
            e.setup_install(&a.list("names").unwrap_or_default())?;
            ok()
        }
        "setup.login" => {
            e.setup_login(a.text("name")?, args["way"].as_str().unwrap_or(""))?;
            ok()
        }

        "settings.show" => settings(e),
        "settings.set" => {
            let key = a.text("key")?;
            // From the terminal everything arrives as text.
            let value = match &args["value"] {
                Value::String(s) => serde_json::from_str(s).unwrap_or_else(|_| json!(s)),
                v => v.clone(),
            };
            let restart = change_settings(e, key, &value).or_else(|er| match &args["value"] {
                Value::String(s) if !value.is_string() => change_settings(e, key, &json!(s)),
                _ => Err(er),
            })?;
            if let Some((name, what)) = key.strip_prefix("harness.").and_then(|k| k.split_once('.')) {
                // Which models are used is no question to the CLIs.
                if ["model", "picks"].contains(&what) { e.renew_picks(name)? } else { e.probe_all().await }
            }
            e.poke();
            Ok(json!({"ok":true,"restart":restart}))
        }
        "settings.fonts" => {
            let (home, language) = (e.paths.home.clone(), e.cfg.language.clone());
            Ok(json!({"fonts":slow(move || Ok(crate::fonts::installed(&home, &language))).await?}))
        }
        "text.translate" => {
            let texts = a.list("texts").or_else(|| a.opt("text").map(|t| vec![t.to_string()])).with_context(|| tr!("{0} is missing", "text"))?;
            Ok(json!({"texts":e.translate(&texts, a.opt("to").unwrap_or(&crate::lang::current())).await?}))
        }
        "rules.show" => Ok(json!({"text":e.app_context()})),
        "rules.set" => {
            let text = e.in_english(args["text"].as_str().unwrap_or("")).await;
            config::write_private(&e.paths.app_context(), text.as_bytes())?;
            e.roles_changed();
            ok()
        }
        "backup.now" => {
            blocking(|| e.db.backup(&e.paths.backup()))?;
            Ok(json!({"path":e.paths.backup()}))
        }
        "update.check" => crate::update::check(e, args["known"] == json!(true)).await,
        "update.now" => {
            e.update_now(args["again"] == json!(true))?;
            ok()
        }
        "uninstall.look" => {
            let p = e.paths.clone();
            slow(move || crate::remove::look(&p)).await
        }
        "uninstall.now" => {
            let data = a.text("data")?;
            ensure!(matches!(data, "keep" | "delete"), tr!("{0} cannot be {1}", "data", data));
            ensure!(data == "keep" || args["sure"] == json!(true), tr!("to delete all data, say so once more: sure"));
            let (p, erase) = (e.paths.clone(), data == "delete");
            slow(move || crate::remove::from_server(&p, erase)).await?;
            ok()
        }
        "doctor.run" => doctor(e).await,
        "files.list" => {
            let at = a.opt("path").map(|p| os::expand(p, &e.paths.home)).unwrap_or_else(|| e.paths.home.clone());
            slow(move || files(&at)).await
        }
        _ => bail!(tr!("there is no action {0}", name)),
    }
}

/// Write one setting down and use it. Says whether Rolica has to start again for it.
fn change_settings(e: &Arc<Engine>, key: &str, value: &Value) -> Result<bool> {
    let file = e.paths.config.join("config.toml");
    let new = config::change(&std::fs::read_to_string(&file)?, key, value)?;
    let mut cfg = config::Config::parse(&new)?;
    crate::lang::set(&cfg.language);
    let restart = cfg.port != e.cfg.port;
    cfg.port = e.cfg.port;
    config::write_private(&file, new.as_bytes())?;
    e.cfg.replace(cfg);
    e.db.publish(json!({"type":"settings"}));
    Ok(restart)
}

/// Folders to choose from; hidden ones only confuse.
fn files(at: &Path) -> Result<Value> {
    let at = os::real(at).with_context(|| tr!("{0} was not found", at.display()))?;
    let mut dirs: Vec<String> = std::fs::read_dir(&at)
        .with_context(|| tr!("{0} could not be opened", at.display()))?
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| !n.starts_with(['.', '$']))
        .collect();
    dirs.sort_by_key(|d| d.to_lowercase());
    dirs.truncate(1000);
    Ok(json!({"path":at,"parent":at.parent(),"folders":dirs,"git":at.join(".git").exists(),"sep":std::path::MAIN_SEPARATOR.to_string()}))
}

/// Settings most people care about, in the order they matter.
const KNOWN: &[(&str, &str)] = &[
    ("language", tr!("Language of the page and the terminal")),
    ("text_size", tr!("Size of the text, in percent")),
    ("font", tr!("Font of the page: standard, system, serif, mono or one that is installed")),
    ("auto_translate", tr!("Show the agents' English texts in your language without being asked")),
    ("translator", tr!("AI that translates, for example agy or claude:haiku; empty chooses by itself")),
    ("max_agents", tr!("How many team members work at the same time")),
    ("notify", tr!("Show a notification when you need to decide something")),
    ("archive_after_days", tr!("Put conversations away after this many days without a word (0: never)")),
    ("archive_when_taken", tr!("Put a conversation away once you took its result")),
    ("learn_roles", tr!("Improve roles after missions that did not go smoothly")),
    ("read_guides", tr!("Let an AI read instructions in the toolbox and suggest repairs for what does not start")),
    ("quota_reserve_percent", tr!("Give an account no new work once this much of it is used (%)")),
    ("official_only", tr!("Only use genuine AI programs that nobody has altered")),
    ("key_in_file", tr!("Keep the key to the encrypted logins in a file instead of this computer's password store")),
    ("home_folder", tr!("Folder for new projects and for work without a project")),
    ("allow_unsandboxed", tr!("Let the team work even if this computer cannot confine it (less safe)")),
    ("max_attempts", tr!("How often to try again when somebody fails")),
    ("max_review_rounds", tr!("Rounds of changes before asking the leader")),
    ("max_extra_tasks", tr!("Tasks the leader may add without asking you again")),
    ("run_timeout_minutes", tr!("Longest time for one turn of work (minutes)")),
    ("min_free_mb", tr!("Hand out no work when the disk has less room than this (MB)")),
    ("marketplaces", tr!("Lists of plugins and skills to search")),
    ("leader_harnesses", tr!("AI for the leader, in order of preference")),
    ("enabled", tr!("In use")),
    ("model", tr!("Usual model")),
    ("picks", tr!("Models for easy, normal, hard and hardest work, a line each: hard opus high")),
    ("max_parallel", tr!("Agents at the same time on this CLI")),
    ("on_request", tr!("Keep back: only for tasks that name this CLI")),
    ("max_access", tr!("Most it may do: read, verify or write")),
];

fn settings(e: &Engine) -> Result<Value> {
    let flat = |c: &config::Config| -> Result<Vec<(String, Value)>> {
        fn walk(at: &str, v: Value, out: &mut Vec<(String, Value)>) {
            match v {
                Value::Object(o) if !o.is_empty() => {
                    o.into_iter().for_each(|(k, v)| walk(&if at.is_empty() { k } else { format!("{at}.{k}") }, v, out))
                }
                v => out.push((at.into(), v)),
            }
        }
        let mut out = vec![];
        walk("", serde_json::to_value(c)?, &mut out);
        Ok(out)
    };
    let defaults: std::collections::HashMap<String, Value> = flat(&config::Config::default())?.into_iter().collect();
    let mut list: Vec<Value> = flat(&e.cfg)?
        .into_iter()
        .map(|(k, v)| {
            let last = k.rsplit('.').next().unwrap_or(&k);
            let about = KNOWN.iter().find(|(n, _)| *n == last).map(|(_, a)| *a);
            json!({"key":k,"value":v,"default":defaults.get(&k),"about":about})
        })
        .collect();
    list.sort_by_key(|v| {
        let k = v["key"].as_str().unwrap_or("");
        let rank = KNOWN.iter().position(|(n, _)| Some(*n) == k.rsplit('.').next()).unwrap_or(99);
        (k.contains('.'), rank, k.to_string())
    });
    Ok(json!({"settings":list,"file":e.paths.config.join("config.toml"),"data":e.paths.data}))
}

async fn doctor(e: &Arc<Engine>) -> Result<Value> {
    let git = slow(|| Ok(std::process::Command::new("git").arg("--version").output()?)).await;
    let mut out = vec![];
    let mut line = |ok: bool, name: &str, text: String| out.push(json!({"ok":ok,"name":name,"text":text}));
    line(
        git.is_ok(),
        "Git",
        git.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_else(|_| tr!("not installed; run `rolica setup`").into()),
    );
    line(e.strength.writes, tr!("Safety limits"), sandbox::describe(e.strength).into());
    e.probe_all().await;
    let mut found = e.db.list::<HarnessState>("", "")?;
    found.sort_by(|a, b| a.name.cmp(&b.name));
    for h in found {
        let text = match h.status.as_str() {
            "login" => tr!("{0}: not signed in, run `rolica login {1}`", h.version, h.name),
            "disabled" => tr!("switched off in the settings").into(),
            "blocked" => h.detail.clone(),
            _ if !h.installed => tr!("not installed, run `rolica setup install {0}`", h.name),
            _ => {
                let may = tr!("{0} (may at most: {1})", h.version, access_name(h.max_access));
                if h.kept == "file" {
                    tr!("{0}; it keeps its login unencrypted itself, `rolica login {1}` has Rolica keep an encrypted one", may, h.name)
                } else {
                    may
                }
            }
        };
        line(h.installed && !matches!(h.status.as_str(), "login" | "blocked"), &h.name, text);
    }
    let vault = &e.logins.vault;
    if let Some(k) = vault.keeper() {
        let bad = blocking(|| vault.check()).err();
        line(bad.is_none(), tr!("Logins"), bad.map_or(k.describe().into(), |b| format!("{b:#}")));
    }
    let (roles, errors) = e.roles.all();
    line(errors.is_empty(), tr!("Role"), if errors.is_empty() { tr!("{0} {0:role|roles}", roles.len()) } else { errors.join("; ") });
    let (items, bad) = blocking(|| e.roles.store.items());
    let missing: Vec<String> = items.iter().filter(|i| !i.missing.is_empty()).map(|i| tr!("{0} needs {1}", i.name, i.missing.join(", "))).collect();
    let trouble: Vec<String> = bad.into_iter().chain(missing).collect();
    line(trouble.is_empty(), tr!("Store"), if trouble.is_empty() { tr!("{0} {0:item|items}", items.len()) } else { trouble.join("; ") });
    let hooks = e.hooks();
    line(hooks.is_ok(), "Hook", hooks.map(|h| format!("{} hook", h.len())).unwrap_or_else(|e| format!("{e:#}")));
    let free = os::free_mb(&e.paths.data).unwrap_or(0);
    line(free > e.cfg.min_free_mb, tr!("Disk"), tr!("{0} GB free", format!("{:.1}", free as f64 / 1024.0)));
    Ok(json!({"lines":out,"config":e.paths.config,"data":e.paths.data}))
}

/// What Rolica suggests itself is described in the user's language.
/// How something in the store fares, for people. The change that waits is shown as the lines before and after.
fn proof(p: &Proof) -> Value {
    let mut v = json!({"stage":p.stage,"why":p.why,"detail":p.detail,"tools":p.tools,"notes":p.notes,"at":p.at});
    if let Some(f) = &p.fix {
        let new = |a: &std::collections::BTreeMap<String, String>, b: &std::collections::BTreeMap<String, String>| -> Vec<String> {
            b.iter().filter(|(k, v)| a.get(*k) != Some(v)).map(|(k, v)| format!("{k}={v}")).collect()
        };
        v["fix"] = json!({
            "server":f.server,"why":f.why,"by":crate::setup::title(&f.by),"was":f.was.runs(),"now":f.now.runs(),
            "env":new(&f.was.env, &f.now.env),"headers":new(&f.was.headers, &f.now.headers),
            "needs":f.now.needs.iter().filter(|n| !f.was.needs.contains(n)).collect::<Vec<_>>(),
        });
    }
    v
}

fn familiar(mut items: Value) -> Value {
    let say = |v: &mut Value| {
        for k in ["title", "about"] {
            if let Some(s) = v[k].as_str() {
                v[k] = json!(crate::lang::perhaps(s));
            }
        }
    };
    for i in items.as_array_mut().into_iter().flatten() {
        say(i);
        i["needs"].as_array_mut().into_iter().flatten().for_each(say);
    }
    items
}

pub fn access_name(a: Access) -> &'static str {
    match a {
        Access::Read => tr!("look only"),
        Access::Verify => tr!("try things in a copy"),
        Access::Write => tr!("may change files"),
    }
}

/// How many missions of a project the page gets at first, besides the open ones.
const PAGE: usize = 30;

/// The newest missions and all open ones. The rest comes with the conversation they belong to.
pub fn recent(mut all: Vec<Mission>) -> Vec<Mission> {
    let mut left = all.len();
    all.retain(|m| {
        left -= 1;
        left < PAGE || m.status.is_open()
    });
    all
}

pub fn work_of(e: &Engine, missions: &[Mission]) -> Result<(Vec<Task>, Vec<Run>)> {
    let (mut tasks, mut runs) = (vec![], vec![]);
    for m in missions {
        tasks.extend(e.db.list::<Task>(&m.project, &m.id)?);
        runs.extend(e.db.list::<Run>(&m.project, &m.id)?);
    }
    Ok((tasks, runs))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whatever the terminal can do, the page can do as well, and the other way round.
    #[test]
    fn the_page_and_the_terminal_can_do_the_same() {
        // These only read what the page already holds, because it follows every change.
        let held = ["chat.read", "cli.list", "mission.list", "project.list", "proposal.list", "question.list", "role.show"];
        let name = regex::Regex::new(r"'([a-z]+\.[a-z_]+)'").unwrap();
        let mut used = std::collections::BTreeSet::new();
        for f in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/ui/src")).unwrap().flatten() {
            let text = std::fs::read_to_string(f.path()).unwrap();
            for c in name.captures_iter(&text) {
                assert!(ACTIONS.iter().any(|a| a.name == &c[1]) || EVENTS.iter().any(|e| e.0 == &c[1]), "{:?} asks for {}", f.path(), &c[1]);
                used.insert(c[1].to_string());
            }
        }
        for a in ACTIONS {
            assert!(used.contains(a.name) != held.contains(&a.name), "{} belongs in the page, or in `held`", a.name);
        }
    }

    #[test]
    fn every_action_is_well_formed() {
        let mut names = std::collections::HashSet::new();
        for a in ACTIONS {
            assert!(names.insert(a.name), "{} is there twice", a.name);
            assert!(a.name.split_once('.').is_some_and(|(n, v)| !n.is_empty() && !v.is_empty() && !v.contains('.')), "{}", a.name);
            // The terminal takes needed ones by position, so they have to come first.
            let first_free = a.args.iter().position(|x| !x.need).unwrap_or(a.args.len());
            assert!(a.args[first_free..].iter().all(|x| !x.need), "{}: needed arguments come first", a.name);
        }
        // Each is answered below, and nothing is answered that is not listed.
        let code = include_str!("actions.rs");
        let body = &code[code.find("pub async fn run(").unwrap()..code.find("/// Folders to choose from").unwrap()];
        for a in ACTIONS {
            assert!(body.contains(&format!("\"{}\"", a.name)), "{} does nothing", a.name);
        }
    }

    #[test]
    fn the_page_begins_with_new_and_open_missions() {
        let all: Vec<Mission> = (0..PAGE + 5)
            .map(|i| {
                serde_json::from_value(json!({
                    "id":format!("m{i}"),"project":"p","title":"","goal":"","parts":[],
                    "status":if i == 2 { "running" } else { "merged" },"created":now(),"updated":now(),
                }))
                .unwrap()
            })
            .collect();
        let some = recent(all);
        assert_eq!((some.len(), some[0].id.as_str(), some[1].id.as_str()), (PAGE + 1, "m2", "m5"));
    }
}
