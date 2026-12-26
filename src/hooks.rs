//! What a role may use, and what the user wants to happen at certain moments.
//!
//! Every CLI names its tools differently and has its own hooks. Here a tool use is described in
//! one way, so that one rule or one hook in `hooks.toml` covers all of them.
use crate::{
    db::blocking,
    engine::Engine,
    gate::Kit,
    harness::clip,
    lang,
    model::Project,
    os,
    sandbox::{self},
};
use anyhow::{Context, Result, ensure};
use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::Duration,
};
use tokio::io::AsyncWriteExt;

/// Rolica's own tools, in the user's words.
const OWN: &[(&str, &str)] = &[
    ("submit_report", tr!("Handing in the report")),
    ("tell_team", tr!("Writing to the team")),
    ("ask_teammate", tr!("Asking a teammate")),
    ("team_status", tr!("Seeing how far the team is")),
    ("project_overview", tr!("Looking at the overall state")),
    ("list_roles", tr!("Seeing who is in the team")),
    ("get_role", tr!("Looking at a role")),
    ("create_role", tr!("Writing a role")),
    ("list_store", tr!("Looking at the store")),
    ("search_store", tr!("Searching the store")),
    ("propose_install", tr!("Suggesting something to install")),
    ("create_skill", tr!("Writing a skill")),
    ("list_projects", tr!("Looking at the projects")),
    ("open_project", tr!("Opening a project")),
    ("propose_plan", tr!("Sending the plan")),
    ("mission_status", tr!("Seeing how the mission is going")),
    ("read_task", tr!("Reading the result of a task")),
    ("read_diff", tr!("Looking at all changes")),
    ("add_tasks", tr!("Adding tasks")),
    ("retry_task", tr!("Sending a task back")),
    ("cancel_task", tr!("Dropping a task")),
    ("message_task", tr!("Writing to somebody at work")),
    ("submit_for_review", tr!("Sending you the result")),
    ("ask_user", tr!("Asking you")),
    ("configure_project", tr!("Setting up the project")),
    ("read_context", tr!("Reading the team's notes")),
    ("propose_preference", tr!("Suggesting a rule for all")),
];

/// One use of a tool, whatever the CLI calls it.
#[derive(Clone, Debug, PartialEq)]
pub struct Use {
    /// shell | edit | read | web | skill | mcp:SERVER/TOOL | another name in lower case
    pub tool: String,
    /// The command, file, address or name it is about.
    pub on: String,
    pub input: Value,
}

/// The files that a patch in Codex's notation is about.
fn patched(patch: &str) -> Vec<&str> {
    patch
        .lines()
        .filter_map(|l| l.strip_prefix("*** "))
        .filter_map(|l| ["Add File: ", "Update File: ", "Delete File: ", "Move to: "].iter().find_map(|k| l.strip_prefix(k)))
        .map(str::trim)
        .collect()
}

impl Use {
    /// From Claude Code's or Codex's name of the tool. Copilot uses the former's, too, and OpenCode
    /// the same in small letters.
    pub fn named(name: &str, input: &Value) -> Use {
        let s = |k: &str| {
            let v = &input[k];
            v.as_str()
                .map(String::from)
                .or_else(|| v.as_array().map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(" ")))
                .unwrap_or_default()
        };
        let first = |keys: &[&str]| keys.iter().map(|k| s(k)).find(|v| !v.is_empty()).unwrap_or_default();
        let (tool, on) = match name {
            "Bash" | "PowerShell" | "Monitor" | "shell" | "local_shell" | "exec_command" | "bash" => ("shell".into(), first(&["command", "cmd"])),
            "Edit" | "Write" | "NotebookEdit" | "MultiEdit" | "edit" | "write" | "multiedit" => {
                ("edit".into(), first(&["file_path", "notebook_path", "path", "filePath"]))
            }
            "apply_patch" => {
                let text = input.as_str().map(String::from).unwrap_or_else(|| first(&["path", "command", "input", "patch", "patchText"]));
                let files = patched(&text).join("\n");
                ("edit".into(), if files.is_empty() { text } else { files })
            }
            "Read" | "Glob" | "Grep" | "LS" | "read" | "glob" | "grep" | "list" => {
                ("read".into(), first(&["file_path", "filePath", "path", "pattern"]))
            }
            "WebFetch" | "WebSearch" | "web_search" | "webfetch" | "websearch" => ("web".into(), first(&["url", "query"])),
            "Skill" | "skill" => ("skill".into(), first(&["skill", "name"])),
            // Words typed into a shell that already runs; without any, it only looks at the output.
            "write_stdin" | "write_bash" => match first(&["chars", "input", "text"]) {
                s if s.trim().is_empty() => ("other".into(), s),
                s => ("shell".into(), s),
            },
            // Notes that an agent keeps for itself, and looking at what it already started.
            "TodoWrite" | "todowrite" | "todoread" | "update_plan" | "report_intent" | "BashOutput" | "KillShell" | "read_bash" | "stop_bash"
            | "list_bash" | "view_image"
            // Only there when the user asked for ultracode; what its helpers do is judged one by one.
            | "Workflow" | "StructuredOutput" => ("other".into(), String::new()),
            n => match n.strip_prefix("mcp__").and_then(|r| r.split_once("__")) {
                Some((server, tool)) => (format!("mcp:{server}/{tool}"), String::new()),
                None => (n.to_lowercase(), String::new()),
            },
        };
        Use { tool, on, input: input.clone() }
    }

    /// From an ACP permission request.
    pub fn asked(call: &Value) -> Use {
        let raw = &call["rawInput"];
        let path = call["locations"][0]["path"].as_str().map(String::from);
        let files = || {
            let all: Vec<&str> = call["locations"].as_array().into_iter().flatten().filter_map(|l| l["path"].as_str()).collect();
            let all = if all.is_empty() { patched(raw.as_str().unwrap_or("")) } else { all };
            (!all.is_empty()).then(|| all.join("\n"))
        };
        let get = |k: &str| raw[k].as_str().map(String::from);
        let title = call["title"].as_str().unwrap_or("").to_string();
        let (tool, on) = match call["kind"].as_str().unwrap_or("") {
            "execute" => ("shell".into(), get("command").or_else(|| get("cmd")).unwrap_or(title)),
            "edit" | "delete" | "move" => {
                ("edit".into(), files().or_else(|| get("filePath")).or_else(|| get("fileName")).or_else(|| get("path")).unwrap_or(title))
            }
            "read" | "search" => ("read".into(), path.or_else(|| get("filePath")).unwrap_or(title)),
            "fetch" => ("web".into(), get("url").or_else(|| get("query")).unwrap_or(title)),
            k => (if k.is_empty() { "other".into() } else { k.to_string() }, title),
        };
        Use { tool, on, input: raw.clone() }
    }

    /// What the user reads while it happens.
    pub fn plain(&self, cwd: &Path) -> String {
        let on = self.on.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
        let near = |p: &str| {
            let p = ['/', std::path::MAIN_SEPARATOR].iter().fold(p.to_string(), |p, sep| p.replace(&format!("{}{sep}", cwd.display()), ""));
            if p == cwd.to_string_lossy() { tr!("the work folder").to_string() } else { p }
        };
        let seek = self.input["pattern"].as_str().or(self.input["query"].as_str());
        // Copilot calls Rolica's own tools a way of reading or searching.
        let own = on.strip_prefix("rolica-").and_then(|on| OWN.iter().find(|(n, _)| *n == on));
        let text = match self.tool.as_str() {
            _ if own.is_some() => own.map(|(_, say)| say.to_string()).unwrap_or_default(),
            "shell" => tr!("Running: {0}", near(on)),
            "edit" if on.is_empty() => tr!("Changing files").into(),
            "edit" => {
                let new = self.input["content"].is_string() || self.input["file_text"].is_string();
                let more = self.on.lines().count() - 1;
                format!(
                    "{} {}{}",
                    if new { tr!("Writing") } else { tr!("Changing") },
                    near(on),
                    if more > 0 { tr!(" and {0} more {0:file|files}", more) } else { String::new() }
                )
            }
            "read" => match seek {
                Some(p) => tr!("Looking for “{0}”", p),
                None if on.is_empty() => tr!("Reading a file").into(),
                None => tr!("Reading {0}", near(on)),
            },
            "web" if on.starts_with("http") => tr!("Opening {0}", on.split('/').nth(2).unwrap_or(on)),
            "web" => tr!("Searching the web: {0}", on),
            "skill" => tr!("Looking at the skill {0}", on),
            "think" => tr!("Thinking").into(),
            "todowrite" | "update_plan" => tr!("Ordering the steps").into(),
            "toolsearch" => tr!("Looking for a fitting tool").into(),
            "other" if on.is_empty() && self.input["script"].is_string() => tr!("Giving parts of the work to helpers").into(),
            t => {
                let own = OWN.iter().find(|(n, _)| t.ends_with(n) || on.contains(n)).map(|(_, say)| say.to_string());
                own.unwrap_or_else(|| match t.strip_prefix("mcp:").and_then(|r| r.split_once('/')) {
                    Some((server, tool)) => tr!("Using {0}: {1}", server, tool.replace(['_', '-'], " ")),
                    None if on.is_empty() => t.to_string(),
                    None => near(on),
                })
            }
        };
        clip(&text, 160)
    }

    /// The name Claude Code would use, for hooks that plugins bring along.
    fn claude_name(&self) -> String {
        match self.tool.as_str() {
            "shell" => "Bash".into(),
            "edit" if self.input["content"].is_string() => "Write".into(),
            "edit" => "Edit".into(),
            "read" => "Read".into(),
            "web" if self.on.starts_with("http") => "WebFetch".into(),
            "web" => "WebSearch".into(),
            "skill" => "Skill".into(),
            t => t.strip_prefix("mcp:").and_then(|r| r.split_once('/')).map(|(s, t)| format!("mcp__{s}__{t}")).unwrap_or_else(|| t.into()),
        }
    }
}

/// `*` stands for anything.
fn like(pattern: &str, text: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == text;
    }
    let (first, last) = (parts[0], parts[parts.len() - 1]);
    if text.len() < first.len() + last.len() || !text.starts_with(first) || !text.ends_with(last) {
        return false;
    }
    let mut rest = &text[first.len()..text.len() - last.len()];
    for p in &parts[1..parts.len() - 1] {
        match rest.find(p) {
            Some(i) => rest = &rest[i + p.len()..],
            None => return false,
        }
    }
    true
}

/// `like` for paths: `**/` may also stand for no folder at all, so `**/*.md` covers `a.md`.
pub fn like_path(pattern: &str, path: &str) -> bool {
    like(pattern, path) || pattern.split_once("**/").is_some_and(|(a, b)| like_path(&format!("{a}{b}"), path))
}

/// The commands in one line of shell; a rule about `git push` must also see `cd x && git push`.
fn commands(line: &str) -> Vec<String> {
    let mut out = vec![];
    let (mut cur, mut quote) = (String::new(), None);
    // Brackets and backticks that are open, with the quotes around them.
    let mut open: Vec<(char, Option<char>)> = vec![];
    let mut it = line.chars().peekable();
    while let Some(c) = it.next() {
        match (quote, c) {
            // What follows is no quote and no separator. On Windows this is how paths are written.
            (Some('"') | None, '\\') if !cfg!(windows) => {
                cur.push(c);
                cur.extend(it.next());
            }
            (Some(q), c) if c == q => {
                quote = None;
                cur.push(c);
            }
            // Substitutions run inside double quotes too.
            (Some('"') | None, '`') => {
                out.push(std::mem::take(&mut cur));
                quote = if open.last().is_some_and(|o| o.0 == '`') {
                    open.pop().and_then(|o| o.1)
                } else {
                    open.push(('`', quote));
                    None
                };
            }
            (Some('"') | None, '$') if it.peek() == Some(&'(') => {
                it.next();
                out.push(std::mem::take(&mut cur));
                open.push(('(', quote));
                quote = None;
            }
            (Some(_), c) => cur.push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                cur.push(c);
            }
            (None, '(') => {
                out.push(std::mem::take(&mut cur));
                open.push(('(', None));
            }
            (None, ')') => {
                out.push(std::mem::take(&mut cur));
                quote = open.pop().and_then(|o| o.1);
            }
            (None, ';' | '|' | '&' | '\n' | '{' | '}') => out.push(std::mem::take(&mut cur)),
            (None, c) => cur.push(c),
        }
    }
    out.push(cur);
    let words = out.iter().map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "));
    // What is left of a quote around a substitution is no command.
    words.filter(|s| !s.trim_matches(['"', ' ']).is_empty()).collect()
}

/// The words of a simple command, without their quotes.
fn words(cmd: &str) -> Vec<String> {
    let (mut out, mut cur, mut quote) = (vec![], None::<String>, None);
    let mut it = cmd.chars();
    while let Some(c) = it.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"') | None, '\\') if !cfg!(windows) => cur.get_or_insert_default().extend(it.next()),
            (None, '"' | '\'') => {
                quote = Some(c);
                cur.get_or_insert_default();
            }
            (None, c) if c.is_whitespace() => out.extend(cur.take()),
            (_, c) => cur.get_or_insert_default().push(c),
        }
    }
    out.extend(cur);
    out
}

fn program(word: &str) -> String {
    let name = word.rsplit(['/', std::path::MAIN_SEPARATOR]).next().unwrap_or(word);
    if cfg!(windows) { name.to_lowercase().trim_end_matches(".exe").to_string() } else { name.to_string() }
}

/// What a shell is told to run: `rm x` in `bash -lc 'rm x'`.
fn script_in(w: &[String]) -> Option<String> {
    let at = |fits: &dyn Fn(&str) -> bool| w.iter().skip(1).position(|a| fits(a)).map(|i| i + 2).filter(|i| *i < w.len());
    match program(w.first()?).as_str() {
        "sh" | "bash" | "zsh" | "dash" | "ksh" | "fish" | "ash" => {
            at(&|a| a.starts_with('-') && !a.starts_with("--") && a.contains('c') || a == "--command").map(|i| w[i].clone())
        }
        "powershell" | "pwsh" => at(&|a| ["-command", "-c"].contains(&a.to_lowercase().as_str())).map(|i| w[i..].join(" ")),
        "cmd" => at(&|a| a.eq_ignore_ascii_case("/c")).map(|i| w[i..].join(" ")),
        "eval" => (w.len() > 1).then(|| w[1..].join(" ")),
        _ => None,
    }
}

/// Without the shell that Codex puts around every command.
pub fn bare(line: &str) -> String {
    let w = words(line);
    let shell = w.first().is_some_and(|p| p.contains(['/', '\\']) || cfg!(windows));
    script_in(&w).filter(|_| shell && w.len() == 3).unwrap_or_else(|| line.into())
}

/// One command, as written and in the ways it could have been written.
struct Command {
    said: Vec<String>,
    /// Only a shell around other commands, which are judged themselves.
    around: bool,
}

/// These run what comes after them.
const CARRIERS: &[&str] =
    &["sudo", "doas", "env", "nohup", "time", "nice", "ionice", "command", "exec", "builtin", "timeout", "xargs", "stdbuf", "setsid", "busybox"];

fn judged(line: &str, depth: u8, out: &mut Vec<Command>) {
    for c in commands(line) {
        let all = words(&c);
        let start =
            all.iter().position(|w| !w.split_once('=').is_some_and(|(k, _)| !k.is_empty() && k.chars().all(|c| c.is_alphanumeric() || c == '_')));
        let w = &all[start.unwrap_or(all.len())..];
        let mut starts = vec![0];
        let carries = |p: &String| CARRIERS.contains(&program(p).as_str());
        if w.first().is_some_and(|p| program(p) == "find") {
            starts.extend((1..w.len()).filter(|i| w[i - 1].starts_with("-exec") || w[i - 1].starts_with("-ok")));
        } else if w.first().is_some_and(carries) {
            // Past its options, and what may be the value of one, up to the first thing that is a command.
            let option = |s: &str| s.starts_with(['-', '+']) || s.contains('=') || s.starts_with(|c: char| c.is_ascii_digit());
            let end = (1..w.len()).find(|i| !option(&w[*i]) && !w[i - 1].starts_with('-') && !carries(&w[*i]));
            starts.extend(1..=end.unwrap_or(w.len()));
        }
        let (mut said, mut around) = (vec![c.clone()], false);
        for i in starts.into_iter().filter(|i| *i < w.len()) {
            said.push(std::iter::once(program(&w[i])).chain(w[i + 1..].iter().cloned()).collect::<Vec<_>>().join(" "));
            if let Some(s) = script_in(&w[i..]).filter(|_| depth < 5) {
                around |= i == 0 && start == Some(0);
                judged(&s, depth + 1, out);
            }
        }
        out.push(Command { said, around });
    }
}

/// What a rule says about this tool: nothing, or for which commands or files it is.
fn about<'a>(rule: &'a str, u: &Use) -> Option<Option<&'a str>> {
    let (tool, on) = match rule.split_once('(') {
        Some((t, r)) => (t.trim(), Some(r.trim_end_matches(')').trim())),
        None => (rule.trim(), None),
    };
    let server = tool.starts_with("mcp:") && !tool.contains('/') && u.tool.split('/').next() == Some(tool);
    (tool == "*" || like(tool, &u.tool) || server).then_some(on)
}

/// `git push *` also means `git push` alone.
fn like_command(on: &str, c: &str) -> bool {
    like(on, c) || on.strip_suffix(" *").is_some_and(|b| b == c)
}

fn like_file(on: &str, f: &str) -> bool {
    like_path(on, f) || like_path(&format!("*/{on}"), f)
}

/// `shell`, `shell(git *)`, `edit(docs/*)`, `mcp:github`, `mcp:github/get_*`:
/// whether anything in this use is what the rule is about.
fn matches(rule: &str, u: &Use) -> bool {
    let Some(on) = about(rule, u) else { return false };
    let Some(on) = on else { return true };
    if u.tool != "shell" {
        // A patch may be about several files.
        return u.on.lines().any(|f| !f.is_empty() && like_file(on, f));
    }
    let mut c = vec![];
    judged(&u.on, 0, &mut c);
    c.iter().any(|c| c.said.iter().any(|s| like_command(on, s)))
}

/// Which of several commands in a line the rule is about, so that nobody has to guess.
fn culprit(rule: &str, u: &Use) -> String {
    let mut c = vec![];
    if u.tool == "shell" {
        judged(&u.on, 0, &mut c);
    }
    let one = |c: &&Command| about(rule, u).flatten().is_some_and(|on| c.said.iter().any(|s| like_command(on, s)));
    match c.iter().find(one) {
        Some(found) if c.len() > 1 => format!(", because of `{}`", clip(&found.said[0], 200)),
        _ => String::new(),
    }
}

/// Whether every command or file in this use is allowed by one of the rules.
fn allowed(rules: &[String], u: &Use) -> bool {
    let on: Vec<Option<&str>> = rules.iter().filter_map(|r| about(r, u)).collect();
    if on.contains(&None) {
        return true;
    }
    let any = |fits: fn(&str, &str) -> bool, what: &str| on.iter().flatten().any(|r| fits(r, what));
    if u.tool != "shell" {
        let mut files = u.on.lines().filter(|f| !f.is_empty()).peekable();
        return files.peek().is_some() && files.all(|f| any(like_file, f));
    }
    let mut c = vec![];
    judged(&u.on, 0, &mut c);
    // To be allowed, it must be written the way the rule is.
    c.retain(|c| !c.around);
    !c.is_empty() && c.iter().all(|c| any(like_command, &c.said[0]))
}

pub fn valid_rule(rule: &str) -> Result<()> {
    let tool = rule.split('(').next().unwrap_or("").trim();
    ensure!(
        ["*", "shell", "edit", "read", "web", "skill"].contains(&tool) || tool.starts_with("mcp:") && tool.len() > 4,
        "\"{rule}\" is not a tool rule. Use shell, shell(git *), edit, edit(docs/*), read, web, skill, mcp:SERVER or mcp:SERVER/TOOL"
    );
    ensure!(!rule.contains('(') || rule.ends_with(')'), tr!("\"{0}\" is missing its closing bracket", rule));
    Ok(())
}

/// Why the role may not do this, if it may not. A list of allowed tools speaks only about the
/// kinds of tools it mentions or, for kinds it leaves out, forbids them.
pub fn refusal(allow: &[String], deny: &[String], u: &Use) -> Option<String> {
    if let Some(r) = deny.iter().find(|r| matches(r, u)) {
        return Some(format!("your role does not allow this (rule: not {r}{})", culprit(r, u)));
    }
    // Reading, skills and Rolica's own tools are part of every role.
    if allow.is_empty() || matches!(u.tool.as_str(), "read" | "skill" | "think" | "other") || u.tool.starts_with("mcp:rolica/") {
        return None;
    }
    // Servers are given to a role by name; a rule is only needed to narrow that.
    if let Some(server) = u.tool.strip_prefix("mcp:").and_then(|t| t.split('/').next())
        && !allow.iter().any(|r| r.starts_with(&format!("mcp:{server}")))
    {
        return None;
    }
    (!allowed(allow, u)).then(|| format!("your role only allows: {}", allow.join(", ")))
}

/// A line in hooks.toml.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Hook {
    pub name: String,
    /// See `EVENTS`.
    pub on: String,
    /// Only for these tools: the same notation as in roles. For tool.before and tool.after.
    pub tool: String,
    /// Only for this role, project or CLI (name or id); empty for all.
    pub role: String,
    pub project: String,
    pub cli: String,
    /// Shell command. Gets the event as JSON on its input. Exit code 2 refuses.
    pub run: String,
    /// Address that gets the event as JSON.
    pub url: String,
    /// Text the agent is given.
    pub text: String,
    pub timeout: u64,
    pub off: bool,
}

/// Moments a hook can wait for: name, explanation, whether the hook may refuse.
pub const EVENTS: &[(&str, &str, bool)] = &[
    ("mission.proposed", tr!("the leader has sent a plan for you to approve"), false),
    ("mission.approved", tr!("you have approved a plan"), false),
    ("mission.review", tr!("the team is done and waits for you to look"), false),
    ("merge.before", tr!("before a result goes into the project"), true),
    ("mission.merged", tr!("a result has gone into the project"), false),
    ("mission.undone", tr!("you have undone a result"), false),
    ("mission.cancelled", tr!("a mission was cancelled"), false),
    ("task.before", tr!("before a task goes to an agent"), true),
    ("task.done", tr!("a task is done"), false),
    ("task.blocked", tr!("a task is stuck"), false),
    ("tool.before", tr!("before each use of a tool"), true),
    ("tool.after", tr!("after each use of a tool"), false),
    ("question", tr!("the leader asks you something"), false),
    ("quota", tr!("a CLI has used up its quota"), false),
];

#[derive(Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    hook: Vec<Hook>,
}

impl Hook {
    pub fn check(&self) -> Result<()> {
        let e = EVENTS.iter().find(|e| e.0 == self.on);
        ensure!(e.is_some(), tr!("there is no event \"{0}\"; there are: {1}", self.on, EVENTS.iter().map(|e| e.0).collect::<Vec<_>>().join(", ")));
        let n = [&self.run, &self.url, &self.text].iter().filter(|s| !s.trim().is_empty()).count();
        ensure!(n == 1, tr!("each hook needs exactly one of three: run, url or text"));
        ensure!(
            self.url.is_empty() || self.url.starts_with("https://") || self.url.starts_with("http://"),
            tr!("the url of a hook must begin with http:// or https://")
        );
        ensure!(
            self.text.is_empty() || matches!(self.on.as_str(), "task.before" | "tool.after"),
            tr!("text only works with task.before and tool.after")
        );
        if !self.tool.is_empty() {
            ensure!(self.on.starts_with("tool."), tr!("tool only works with tool.before and tool.after"));
            valid_rule(&self.tool)?;
        }
        Ok(())
    }
}

/// What the hooks for one moment say together.
#[derive(Debug, Default, PartialEq)]
pub struct Said {
    pub refused: Option<String>,
    pub text: Vec<String>,
}

/// Who or what an event is about.
#[derive(Clone, Default)]
pub struct About<'a> {
    pub project: &'a str,
    pub role: &'a str,
    pub cli: &'a str,
}

/// `rolica __hook EVENT FILE`: what a CLI runs that has only commands for hooks. Passes the event on
/// to Rolica and prints the answer. An error refuses the call, as it should.
pub fn forward(event: &str, call: &Path) -> Result<()> {
    let to: Value = serde_json::from_slice(&std::fs::read(call)?)?;
    let said: Value = serde_json::from_reader(std::io::stdin().lock())?;
    let url = format!("{}/{event}", to["url"].as_str().context("no address")?);
    let mut r = ureq::post(&url).header("Authorization", &format!("Bearer {}", to["token"].as_str().unwrap_or(""))).send_json(said)?;
    let mut out: Value = r.body_mut().read_json()?;
    // Nothing but the name of the event is no answer.
    if out["hookSpecificOutput"].as_object().is_none_or(|o| o.len() < 2) {
        return Ok(());
    }
    // Codex wants the answer as Claude Code has it, Copilot only what is inside.
    if to["bare"] == json!(true) {
        out = out["hookSpecificOutput"].take();
        out.as_object_mut().map(|o| o.remove("hookEventName"));
    }
    println!("{out}");
    Ok(())
}

/// Asked by the adapters before a tool is used, with the CLI's own number of that call.
pub type Guard = Arc<dyn Fn(Use, String) -> BoxFuture<'static, Option<String>> + Send + Sync>;

/// Read what a hook printed: Rolica's own short form or Claude Code's.
fn answer(code: i32, out: &str, err: &str, said: &mut Said) {
    let reason = |s: &str, or: &str| clip(if s.trim().is_empty() { or } else { s.trim() }, 2000);
    if code == 2 {
        said.refused.get_or_insert(reason(err, "refused by a hook"));
        return;
    }
    let Ok(v) = serde_json::from_str::<Value>(out.trim()) else {
        return;
    };
    let h = &v["hookSpecificOutput"];
    let why = [&h["permissionDecisionReason"], &v["reason"], &v["stopReason"]].iter().find_map(|x| x.as_str()).unwrap_or("");
    if let Some(b) = v["block"].as_str() {
        said.refused.get_or_insert(reason(b, "refused by a hook"));
    } else if v["block"] == json!(true) || h["permissionDecision"] == "deny" || v["decision"] == "block" {
        said.refused.get_or_insert(reason(why, "refused by a hook"));
    }
    if let Some(t) = [&v["text"], &h["additionalContext"], &v["additionalContext"]].iter().find_map(|x| x.as_str()).filter(|t| !t.trim().is_empty()) {
        said.text.push(clip(t.trim(), 10_000));
    }
}

/// Run a command to its end with `input` on its standard input.
async fn command(mut c: tokio::process::Command, input: &str, limit: Duration) -> Result<(i32, String, String)> {
    c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    os::own_group(&mut c);
    let mut child = c.spawn()?;
    let pid = child.id().unwrap_or(0);
    let mut stdin = child.stdin.take().context("stdin")?;
    let text = input.to_string();
    // Hooks that do not read their input close it, which is no error.
    tokio::spawn(async move {
        let _ = stdin.write_all(text.as_bytes()).await;
    });
    let r = tokio::time::timeout(limit, child.wait_with_output()).await;
    os::end_group(pid, true);
    let o = r.map_err(|_| anyhow::anyhow!(tr!("took longer than {0} seconds", limit.as_secs())))??;
    let text = |b: &[u8]| clip(&String::from_utf8_lossy(b), 100_000);
    Ok((o.status.code().unwrap_or(-1), text(&o.stdout), text(&o.stderr)))
}

impl Engine {
    fn hooks_file(&self) -> PathBuf {
        self.paths.config.join("hooks.toml")
    }

    pub fn hooks(&self) -> Result<Vec<Hook>> {
        match std::fs::read_to_string(self.hooks_file()) {
            Ok(t) => {
                let f: File = toml::from_str(&t).context("hooks.toml")?;
                for h in &f.hook {
                    h.check().with_context(|| format!("hooks.toml: {}", h.name))?;
                }
                Ok(f.hook)
            }
            Err(_) => Ok(vec![]),
        }
    }

    /// Add a hook or replace the one with its name.
    pub fn save_hook(&self, mut h: Hook) -> Result<()> {
        if h.name.trim().is_empty() {
            h.name = format!("{} {}", h.on, self.hooks()?.len() + 1);
        }
        h.check()?;
        let mut all = self.hooks()?;
        match all.iter_mut().find(|o| o.name == h.name) {
            Some(o) => *o = h,
            None => all.push(h),
        }
        self.write_hooks(all)
    }
    pub fn remove_hook(&self, name: &str) -> Result<()> {
        let mut all = self.hooks()?;
        let n = all.len();
        all.retain(|h| h.name != name);
        ensure!(all.len() < n, tr!("there is no hook called {0}", name));
        self.write_hooks(all)
    }
    fn write_hooks(&self, hook: Vec<Hook>) -> Result<()> {
        os::write_private(&self.hooks_file(), toml::to_string_pretty(&File { hook })?.as_bytes())
    }

    fn hooks_for(&self, event: &str, about: &About, u: Option<&Use>) -> Vec<Hook> {
        let all = self.hooks().unwrap_or_else(|e| {
            tracing::warn!("{e:#}");
            vec![]
        });
        let name = || self.project(about.project).map(|p| p.name).unwrap_or_default();
        all.into_iter()
            .filter(|h| !h.off && h.on == event)
            .filter(|h| h.role.is_empty() || h.role == about.role)
            .filter(|h| h.cli.is_empty() || h.cli == about.cli)
            .filter(|h| h.project.is_empty() || h.project == about.project || h.project == name())
            .filter(|h| h.tool.is_empty() || u.is_some_and(|u| matches(&h.tool, u)))
            .collect()
    }

    /// Tell the hooks what happens and hear what they say. A hook that fails is reported and ignored.
    pub async fn fire(&self, event: &str, about: &About<'_>, u: Option<&Use>, mut data: Value) -> Said {
        let mut said = Said::default();
        let hooks = self.hooks_for(event, about, u);
        if hooks.is_empty() {
            return said;
        }
        let p = self.project(about.project).ok();
        data["event"] = json!(event);
        data["project"] = json!(p.as_ref().map(|p| json!({"id":p.id,"name":p.name,"path":p.path})));
        data["role"] = json!(about.role);
        data["cli"] = json!(about.cli);
        if let Some(u) = u {
            (data["tool"], data["on"], data["input"]) = (json!(u.tool), json!(u.on), u.input.clone());
        }
        let may_refuse = EVENTS.iter().any(|e| e.0 == event && e.2);
        for h in hooks {
            if !h.text.is_empty() {
                said.text.push(h.text.clone());
                continue;
            }
            let r = self.call(&h, p.as_ref(), &data).await;
            match r {
                Ok((code, out, err)) => {
                    let mut s = Said::default();
                    answer(code, &out, &err, &mut s);
                    if code != 0 && code != 2 {
                        tracing::warn!("hook {} ended with code {code}: {}", h.name, clip(&err, 500));
                    }
                    if let Some(r) = s.refused.filter(|_| may_refuse) {
                        let of = u.map(|u| culprit(&h.tool, u)).unwrap_or_default();
                        said.refused.get_or_insert(format!("{r} (hook: {}{of})", h.name));
                    }
                    said.text.extend(s.text);
                }
                Err(e) => {
                    tracing::warn!("hook {}: {e:#}", h.name);
                    let _ = self.say(
                        &self.chat_about(about.project, &data),
                        "",
                        "system",
                        "notice",
                        &tr!("The hook \"{0}\" did not run: {1}", h.name, clip(&format!("{e:#}"), 300)),
                        Value::Null,
                    );
                }
            }
            if said.refused.is_some() {
                break;
            }
        }
        said
    }

    /// Run a hook's command or call its address: exit code, output, errors.
    async fn call(&self, h: &Hook, p: Option<&Project>, data: &Value) -> Result<(i32, String, String)> {
        let limit = Duration::from_secs(if h.timeout == 0 { 30 } else { h.timeout });
        if h.url.is_empty() {
            let mut c = os::line(&h.run);
            c.env("ROLICA_EVENT", &h.on).env("ROLICA_URL", &self.base_url);
            if let Some(p) = p.filter(|p| std::path::Path::new(&p.path).is_dir()) {
                c.current_dir(&p.path).env("ROLICA_PROJECT", &p.path);
            }
            return command(c, &data.to_string(), limit).await;
        }
        let (url, body) = (h.url.clone(), data.clone());
        tokio::task::spawn_blocking(move || {
            let a: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(limit)).http_status_as_error(false).build().into();
            let mut r = a.post(&url).send_json(body)?;
            ensure!(r.status().is_success(), tr!("{0} answered {1}", url, r.status()));
            Ok((0, r.body_mut().with_config().limit(1 << 20).read_to_string().unwrap_or_default(), String::new()))
        })
        .await?
    }

    /// Try a hook with made-up data, so that its author sees what it does.
    pub async fn try_hook(&self, h: &Hook) -> Result<(i32, String, String)> {
        if !h.text.is_empty() {
            return Ok((0, h.text.clone(), String::new()));
        }
        let p = self.project(crate::model::DESK).ok();
        let data = json!({
            "event":h.on,"test":true,"project":p.as_ref().map(|p| json!({"id":p.id,"name":p.name,"path":p.path})),"role":h.role,"cli":h.cli,
            "id":"mis_test","title":tr!("A test of the hook"),"tool":"shell","on":"echo test","input":{"command":"echo test"},
        });
        self.call(h, p.as_ref(), &data).await
    }

    /// Tell hooks without waiting for them.
    pub fn announce(&self, event: &'static str, project: &str, data: Value) {
        self.db.publish(json!({"type":"event","event":event,"project":project,"data":data}));
        let about = About { project, ..Default::default() };
        if event != "quota" && self.cfg.notify {
            self.pop_up(event, project, &data);
        }
        if self.hooks_for(event, &about, None).is_empty() {
            return;
        }
        let (me, project) = (self.me(), project.to_string());
        tokio::spawn(async move {
            me.fire(event, &About { project: &project, ..Default::default() }, None, data).await;
        });
    }

    /// A note on the desktop when the user is needed and is not looking at Rolica.
    fn pop_up(&self, event: &str, project: &str, data: &Value) {
        let text = match event {
            "mission.proposed" => tr!("The plan is ready for you to look at and approve"),
            "mission.review" => tr!("The team is done, please look at the result"),
            "question" => tr!("The leader has a question for you"),
            _ => return,
        };
        if self.watched() {
            return;
        }
        let name = self.project(project).map(|p| p.name).unwrap_or_default();
        os::notify(&lang::local(&format!("Rolica · {name}")), &lang::local(&format!("{text}: {}", data["title"].as_str().unwrap_or(""))));
    }

    /// Before a tool is used: the role's rules, the user's hooks, then the hooks of its plugins.
    pub async fn may_use_tool(&self, kit: &Kit, u: &Use) -> Option<String> {
        if let Some(r) = refusal(&kit.tools, &kit.deny, u) {
            return Some(r);
        }
        let about = About { project: &kit.project, role: &kit.role, cli: &kit.cli };
        let said = self.fire("tool.before", &about, Some(u), json!({"run":kit.run,"mission":kit.mission,"task":kit.task})).await;
        if said.refused.is_some() {
            return said.refused;
        }
        // Claude Code runs the hooks of its plugins itself.
        if kit.cli == "claude" { None } else { self.plugin_hooks(kit, "PreToolUse", Some(u), json!({})).await.refused }
    }

    /// After a tool was used. What comes back is for the agent to read.
    pub async fn was_used(&self, kit: &Kit, u: &Use, ok: bool, output: &str) -> Vec<String> {
        let about = About { project: &kit.project, role: &kit.role, cli: &kit.cli };
        let mut said = self
            .fire("tool.after", &about, Some(u), json!({"run":kit.run,"mission":kit.mission,"task":kit.task,"ok":ok,"output":clip(output, 20_000)}))
            .await;
        if kit.cli != "claude" {
            said.text.extend(self.plugin_hooks(kit, "PostToolUse", Some(u), json!({"tool_response":clip(output, 20_000)})).await.text);
        }
        said.text
    }

    /// Hooks from Claude Code plugins, for the other CLIs. They come from others, so they run inside the agent's limits.
    pub async fn plugin_hooks(&self, kit: &Kit, event: &str, u: Option<&Use>, mut data: Value) -> Said {
        let mut said = Said::default();
        let name = u.map(Use::claude_name).unwrap_or_default();
        for (dir, parts) in &kit.plugins {
            for group in parts.hooks[event].as_array().into_iter().flatten() {
                let m = group["matcher"].as_str().unwrap_or("");
                let fits = m.is_empty() || m == "*" || u.is_none() || regex::Regex::new(&format!("^(?:{m})$")).is_ok_and(|r| r.is_match(&name));
                if !fits {
                    continue;
                }
                for h in group["hooks"].as_array().into_iter().flatten().filter(|h| h["type"] == "command") {
                    let Some(line) = h["command"].as_str() else { continue };
                    data["hook_event_name"] = json!(event);
                    data["session_id"] = json!(kit.run);
                    data["cwd"] = json!(kit.cwd);
                    if let Some(u) = u {
                        data["tool_name"] = json!(name);
                        data["tool_input"] = u.input.clone();
                        if u.tool == "shell" && !u.input["command"].is_string() {
                            data["tool_input"] = json!({"command":u.on});
                        }
                    }
                    let r = async {
                        let (sh, args) = os::script(line);
                        let file = kit.dir.join(format!("hook-{}.json", crate::model::new_id("")));
                        let mut c = blocking(|| sandbox::command(&kit.policy, &file, sh))?;
                        c.args(args).current_dir(&kit.cwd).env_clear().envs(kit.env.iter().cloned()).envs(kit.plugin_env(dir, &parts.name));
                        let limit = Duration::from_secs(h["timeout"].as_u64().unwrap_or(60).min(600));
                        command(c, &data.to_string(), limit).await
                    };
                    match r.await {
                        Ok((code, out, err)) => answer(code, &out, &err, &mut said),
                        Err(e) => tracing::warn!("a hook of plugin {}: {e:#}", parts.name),
                    }
                    if said.refused.is_some() {
                        return said;
                    }
                }
            }
        }
        said
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::local;
    fn sh(c: &str) -> Use {
        Use::named("Bash", &json!({"command":c}))
    }
    fn v(l: &[&str]) -> Vec<String> {
        l.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn words_for_the_user() {
        let at = Path::new("/w/t1");
        let say = |name: &str, input: Value| local(&Use::named(name, &input).plain(at));
        assert_eq!(say("Read", json!({"file_path":"/w/t1/src/a.rs"})), "Đọc src/a.rs");
        assert_eq!(say("Grep", json!({"pattern":"fn main","path":"/w/t1"})), "Tìm “fn main”");
        assert_eq!(say("Write", json!({"file_path":"/w/t1/b.md","content":"x"})), "Viết b.md");
        assert_eq!(say("Bash", json!({"command":"\ncargo test\nls"})), "Chạy lệnh: cargo test");
        assert_eq!(say("WebFetch", json!({"url":"https://example.com/a?b"})), "Mở trang example.com");
        assert_eq!(say("mcp__rolica__tell_team", json!({})), "Nhắn cho đội");
        assert_eq!(say("mcp__github__get_issue", json!({})), "Dùng github: get issue");
        assert_eq!(say("Workflow", json!({"script":"export const meta = {}"})), "Chia việc cho các trợ lý con");
        let acp = |v: Value| local(&Use::asked(&v).plain(at));
        assert_eq!(acp(json!({"kind":"read","title":"Read file","locations":[{"path":"/w/t1/x.csv"}]})), "Đọc x.csv");
        assert_eq!(acp(json!({"kind":"other","title":"rolica_submit_report"})), "Nộp báo cáo");
        assert_eq!(acp(json!({"kind":"other","title":"Something else"})), "Something else");
    }
    #[test]
    fn one_name_for_the_tools_of_all_clis() {
        assert_eq!(Use::named("mcp__github__get_issue", &json!({})).tool, "mcp:github/get_issue");
        assert_eq!(Use::named("Write", &json!({"file_path":"/a/b"})).on, "/a/b");
        assert_eq!(
            Use::asked(&json!({"kind":"execute","rawInput":{"command":"ls"}})),
            Use { tool: "shell".into(), on: "ls".into(), input: json!({"command":"ls"}) }
        );
        assert_eq!(Use::asked(&json!({"kind":"edit","locations":[{"path":"/x"}]})).tool, "edit");
        assert_eq!(sh("ls").claude_name(), "Bash");
        assert_eq!(Use::named("mcp__a__b", &json!({})).claude_name(), "mcp__a__b");
    }

    #[test]
    fn every_event_happens() {
        let dir = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap().flatten();
        let texts: Vec<String> = dir.filter_map(|f| std::fs::read_to_string(f.path()).ok()).collect();
        for (name, ..) in EVENTS {
            let (row, word) = (format!("(\"{name}\", \""), format!("\"{name}\""));
            let told = |l: &str| l.contains(&word) && !l.trim_start().starts_with(&row);
            assert!(texts.iter().any(|t| t.split("mod tests").next().unwrap().lines().any(told)), "nothing announces {name}");
        }
    }
    #[test]
    fn rules_about_paths() {
        assert!(like_path("**/*.md", "a.md") && like_path("**/*.md", "x/y/a.md") && !like_path("**/*.md", "a.mdx"));
        assert!(like_path("docs/**/*.md", "docs/a.md") && like_path("docs/**/*.md", "docs/x/a.md") && !like_path("docs/**/*.md", "a.md"));
        let secret = Use::named("Write", &json!({"file_path":".env"}));
        assert!(refusal(&[], &v(&["edit(**/.env)"]), &secret).is_some());
        assert!(refusal(&v(&["edit(**/*.md)"]), &[], &Use::named("Write", &json!({"file_path":"a.md"}))).is_none());
        assert!(refusal(&v(&["edit(**/*.md)"]), &[], &Use::named("Write", &json!({"file_path":"a.py"}))).is_some());
    }
    #[test]
    fn rules_of_roles() {
        let no = v(&["shell(git push *)", "web", "mcp:db/drop_*", "edit(secret/*)"]);
        for bad in [
            "git push",
            "git push origin main",
            "cd x && git  push -f",
            "echo \"$(git push)\"",
            "true; git push",
            "(git push)",
            "echo \"a `git push` b\"",
            "echo \"$(date)\"; git push",
            "/usr/bin/zsh -lc 'git push'",
            "bash -c \"cd x && git push\"",
            "sh -c 'echo '\\''a'\\''; git push'",
            "sudo -u bob bash -lc 'eval \"git push\"'",
            "X=1 git push",
            "/usr/bin/git push",
            "\"git\" push origin",
            "env -i A=b git push",
            "timeout 5 git push",
            "ls | xargs -n 1 git push",
            "find . -name x -exec git push {} +",
        ] {
            assert!(refusal(&[], &no, &sh(bad)).is_some(), "{bad}");
        }
        let why = |line: &str| refusal(&[], &no, &sh(line)).unwrap();
        assert!(why("mkdir a && git push -f; ls").ends_with("(rule: not shell(git push *), because of `git push -f`)"));
        assert!(why("git push").ends_with("(rule: not shell(git push *))"));
        for good in
            ["git pull", "echo 'git push'", "git pushx", "bash -c 'git pull'", "echo git push", "xargs echo git push", "find . -name 'git push'"]
        {
            assert!(refusal(&[], &no, &sh(good)).is_none(), "{good}");
        }
        assert!(refusal(&[], &no, &Use::named("WebFetch", &json!({"url":"https://x"}))).is_some());
        assert!(refusal(&[], &no, &Use::named("mcp__db__drop_table", &json!({}))).is_some());
        assert!(refusal(&[], &no, &Use::named("mcp__db__list", &json!({}))).is_none());
        assert!(refusal(&[], &no, &Use::named("Edit", &json!({"file_path":"/work/secret/a"}))).is_some());
        // Copilot's and Codex's ways to say the same.
        assert!(refusal(&[], &no, &Use::named("Write", &json!({"path":"/work/secret/a","file_text":"x"}))).is_some());
        let patch = "*** Begin Patch\n*** Update File: ok.txt\n@@\n-a\n+b\n*** Add File: secret/a\n+x\n*** End Patch";
        for p in [json!(patch), json!({"command":patch}), json!({"input":patch})] {
            let u = Use::named("apply_patch", &p);
            assert_eq!(u.on, "ok.txt\nsecret/a");
            assert!(refusal(&[], &no, &u).is_some());
            assert_eq!(local(&u.plain(Path::new("/work"))), "Sửa ok.txt và 1 tệp khác");
        }
        let u = Use::asked(&json!({"kind":"edit","title":"apply_patch","rawInput":patch}));
        assert!(refusal(&[], &no, &u).is_some() && refusal(&v(&["edit(*.txt)"]), &[], &u).is_some());
        assert!(refusal(&v(&["edit(*.txt)", "edit(secret/*)"]), &[], &u).is_none(), "each file by its own rule");
        assert_eq!(
            local(&Use::asked(&json!({"kind":"read","title":"rolica-list_roles","rawInput":{}})).plain(Path::new("/w"))),
            "Xem đội có những ai"
        );

        assert!(refusal(&[], &no, &Use::named("write_stdin", &json!({"chars":"git push\n"}))).is_some());

        let yes = v(&["shell(git *)", "shell(ls)", "mcp:db/list"]);
        assert!(refusal(&yes, &[], &Use::named("update_plan", &json!({"plan":[]}))).is_none());
        assert!(refusal(&yes, &[], &Use::named("write_stdin", &json!({"chars":""}))).is_none());
        assert!(refusal(&yes, &[], &Use::named("write_stdin", &json!({"chars":"id\n"}))).is_some());
        assert!(refusal(&yes, &[], &sh("git log | git cat-file x")).is_none());
        assert!(refusal(&yes, &[], &sh("bash -lc 'git log; ls'")).is_none(), "a shell around it changes nothing");
        for bad in [
            "git log | sh",
            "bash -lc 'git log; rm x'",
            "./git log",
            "PATH=/tmp git log",
            "sudo git log",
            "sh script.sh",
            "bash -c ''",
            "eval git log; id",
        ] {
            assert!(refusal(&yes, &[], &sh(bad)).is_some(), "every command has to be allowed as the rule has it: {bad}");
        }
        assert_eq!(bare("/usr/bin/zsh -lc 'rm -f \"a b\"'"), "rm -f \"a b\"");
        // On Windows Codex names its shell without a folder, so there it cannot be told apart.
        if cfg!(not(windows)) {
            assert_eq!(bare("bash -lc 'rm x'"), "bash -lc 'rm x'", "the agent's own words stay as they are");
        }
        assert!(refusal(&yes, &[], &Use::named("Edit", &json!({}))).is_some());
        assert!(refusal(&yes, &[], &Use::named("Read", &json!({}))).is_none());
        assert!(refusal(&yes, &[], &Use::named("mcp__db__drop", &json!({}))).is_some());
        assert!(refusal(&yes, &[], &Use::named("mcp__other__x", &json!({}))).is_none());
        assert!(refusal(&yes, &[], &Use::named("mcp__rolica__submit_report", &json!({}))).is_none());
        for r in ["shell", "shell(git *)", "mcp:x", "mcp:x/y*", "edit(docs/*)", "*"] {
            valid_rule(r).unwrap();
        }
        for r in ["bash", "shell(git", "mcp:", ""] {
            assert!(valid_rule(r).is_err(), "{r}");
        }
    }

    #[test]
    fn answers_of_hooks() {
        let ask = |code, out: &str, err: &str| {
            let mut s = Said::default();
            answer(code, out, err, &mut s);
            s
        };
        assert_eq!(ask(2, "", "no\n").refused.unwrap(), "no");
        assert_eq!(ask(0, r#"{"block":"why"}"#, "").refused.unwrap(), "why");
        assert_eq!(ask(0, r#"{"hookSpecificOutput":{"permissionDecision":"deny","permissionDecisionReason":"r"}}"#, "").refused.unwrap(), "r");
        assert_eq!(ask(0, r#"{"decision":"block","reason":"r"}"#, "").refused.unwrap(), "r");
        assert_eq!(ask(0, r#"{"hookSpecificOutput":{"additionalContext":"c"}}"#, "").text, ["c"]);
        assert_eq!(ask(1, "plain words", "x"), Said::default());
    }

    #[test]
    fn hooks_that_make_no_sense() {
        let h = |f: &dyn Fn(&mut Hook)| {
            let mut h = Hook { on: "tool.before".into(), run: "x".into(), ..Default::default() };
            f(&mut h);
            h.check()
        };
        h(&|h| h.tool = "shell(rm *)".into()).unwrap();
        assert!(h(&|h| h.on = "tool.befor".into()).is_err());
        assert!(h(&|h| h.url = "https://x".into()).is_err());
        assert!(h(&|h| h.run.clear()).is_err());
        assert!(h(&|h| (h.on, h.tool) = ("question".into(), "shell".into())).is_err());
    }
}
