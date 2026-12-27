//! The commands of the terminal. All but a few are made from the list in `actions`.
use crate::{
    actions::{ACTIONS, Action, K},
    config::{Config, Paths},
    engine::Engine,
    lang::{self, local},
    launch::Confined,
    os,
};
use anyhow::{Context, Result, bail, ensure};
use clap::{Arg, ArgAction, ArgMatches, Command};
use serde_json::{Value, json};
use std::{
    io::{BufRead, IsTerminal, Write},
    path::Path,
    time::Duration,
};
use unicode_width::UnicodeWidthStr;

/// Everything printed here is for people, so it is said in their language.
macro_rules! println {
    () => { std::println!() };
    ($($x:tt)*) => { std::println!("{}", local(&format!($($x)*))) };
}

const AGAIN: &str = tr!("Also when it is the newest already: fetch it again and put it in place");
const NOUNS: &[(&str, &str)] = &[
    ("chat", tr!("Talk with the leader; alone, it begins a conversation here")),
    ("question", tr!("Questions that wait for you")),
    ("project", tr!("Projects")),
    ("mission", tr!("Missions: look, approve, take results")),
    ("task", tr!("The tasks of a mission")),
    ("run", tr!("Single agent runs")),
    ("role", tr!("Roles of the agents")),
    ("store", tr!("Store of skills, MCP servers and plugins")),
    ("skill", tr!("Text of a skill")),
    ("hook", tr!("Things that run by themselves on an event")),
    ("cli", tr!("The CLIs, their quota and models")),
    ("proposal", tr!("Suggestions from the leader")),
    ("setup", tr!("Install all you need and sign in; alone, it asks step by step")),
    ("settings", tr!("Settings")),
    ("text", tr!("Translation between the team's English and your language")),
    ("rules", tr!("Rules for every agent")),
    ("backup", tr!("Backup")),
    ("files", tr!("Folders on this computer")),
    ("update", tr!("Bring Rolica to its newest version; alone, it does so right away")),
    ("uninstall", tr!("Take Rolica off this computer; alone, it asks what to do with your data")),
];

/// Help in the user's language, with headings of its own instead of those the parser brings along.
/// All commands, described in the user's language.
pub fn whole_command() -> Command {
    in_words(commands(<crate::Cli as clap::CommandFactory>::command()), "rolica")
}

fn in_words(mut c: Command, name: &str) -> Command {
    let names: Vec<String> = c.get_subcommands().map(|s| s.get_name().to_string()).collect();
    for n in names {
        let whole = format!("{name} {n}");
        c = c.mut_subcommand(n, |s| in_words(s, &whole));
    }
    let text = |s: Option<&clap::builder::StyledStr>| s.map(|s| local(&s.ansi().to_string()));
    if let Some(t) = text(c.get_about()) {
        c = c.about(t);
    }
    if let Some(t) = text(c.get_after_help()) {
        c = c.after_help(t);
    }
    c = c.mut_args(|a| {
        let heading = if a.is_positional() { tr!("Values") } else { tr!("Options") };
        let help = local(&a.get_help().map(|h| h.ansi().to_string()).unwrap_or_default());
        a.help(help).help_heading(local(heading))
    });
    let help =
        Arg::new("help").short('h').long("help").action(ArgAction::Help).help(local(tr!("Show this help"))).help_heading(local(tr!("Options")));
    if name == "rolica" {
        c = c.disable_version_flag(true).arg(
            Arg::new("version")
                .short('V')
                .long("version")
                .action(ArgAction::Version)
                .help(local(tr!("Show the version")))
                .help_heading(local(tr!("Options"))),
        );
    }
    c.disable_help_flag(true)
        .disable_help_subcommand(true)
        .arg(help)
        .subcommand_help_heading(local(tr!("Commands")))
        .help_template(format!("{{about-with-newline}}\n{}: {{usage}}\n\n{{all-args}}{{after-help}}", local(tr!("Usage"))))
        .bin_name(name)
}

/// `rolica chat make a poster for me` says it to the leader, without the word `send`.
/// One unknown word alone is rather a slip of the finger.
pub fn spoken(mut args: Vec<std::ffi::OsString>) -> Vec<std::ffi::OsString> {
    let said: Vec<&str> = args.iter().skip(2).filter_map(|a| a.to_str()).collect();
    if args.get(1).is_some_and(|a| a == "chat")
        && let Some(first) = said.first()
        && !first.starts_with('-')
        && !ACTIONS.iter().any(|a| a.name.strip_prefix("chat.") == Some(first))
        && (said.len() > 1 || first.trim().contains(char::is_whitespace))
    {
        args.insert(2, "send".into());
    }
    args
}

/// What was wrong with a command line, in the user's language.
pub fn wrong(e: &clap::Error) -> String {
    use clap::error::{ContextKind as C, ErrorKind as E};
    let get = |k: C| e.get(k).map(|v| v.to_string()).unwrap_or_default();
    let what = match e.kind() {
        E::InvalidSubcommand => tr!("there is no command {0}", get(C::InvalidSubcommand)),
        E::UnknownArgument => tr!("there is no option {0} here", get(C::InvalidArg)),
        E::InvalidValue | E::ValueValidation if !get(C::InvalidValue).is_empty() => {
            tr!("{0} cannot be {1}", get(C::InvalidArg), get(C::InvalidValue))
        }
        E::MissingRequiredArgument => tr!("{0} is missing", get(C::InvalidArg)),
        E::InvalidValue | E::NoEquals | E::TooFewValues | E::WrongNumberOfValues => tr!("{0} needs a value", get(C::InvalidArg)),
        E::ArgumentConflict => tr!("{0} cannot be used here", get(C::InvalidArg)),
        _ => e.to_string(),
    };
    local(&what)
}

/// Add a command for each action: `mission.show` becomes `rolica mission show`.
pub fn commands(mut base: Command) -> Command {
    for (noun, about) in NOUNS {
        let mut c = Command::new(*noun).about(*about);
        let alone = matches!(*noun, "chat" | "setup" | "update" | "uninstall");
        c = c.subcommand_required(!alone).arg_required_else_help(!alone);
        if *noun == "setup" {
            c = c.arg(Arg::new("yes").long("yes").short('y').action(ArgAction::SetTrue).help(tr!("Install everything without asking")));
        }
        let flag = |name: &'static str, about: &'static str| Arg::new(name).long(name).action(ArgAction::SetTrue).help(about);
        if *noun == "update" {
            c = c.arg(flag("again", AGAIN));
        }
        if *noun == "uninstall" {
            c = c
                .arg(flag("keep-data", tr!("Keep conversations, settings and logins, for the day you install it again")))
                .arg(flag("delete-data", tr!("Delete all data of Rolica as well; your projects stay")).conflicts_with("keep-data"))
                .arg(flag("yes", tr!("Do not ask")).short('y'))
                .arg(flag("dry-run", tr!("Only show what would go away")))
                .arg(flag("window", "").hide(true));
        }
        if *noun == "chat" {
            c = c
                .arg(Arg::new("project").long("project").help(tr!("Name, id or folder of the project")))
                .arg(Arg::new("chat").long("chat").help(tr!("Go on with this conversation: its id or title")))
                .arg(Arg::new("continue").long("continue").short('c').action(ArgAction::SetTrue).help(tr!("Go on with the last conversation")));
        }
        for a in ACTIONS.iter().filter(|a| a.name.split('.').next() == Some(noun)) {
            let mut v = Command::new(a.name.split_once('.').map_or(a.name, |n| n.1)).about(a.about);
            for x in a.args {
                let mut arg = Arg::new(x.name).help(x.about);
                if !x.need {
                    arg = arg.long(x.name);
                }
                arg = match x.kind {
                    K::List | K::Files | K::Pairs => arg.action(ArgAction::Append).num_args(1..),
                    K::Flag => arg.num_args(0..=1).require_equals(true).default_missing_value("true").value_parser(clap::value_parser!(bool)),
                    K::Number => arg.value_parser(clap::value_parser!(i64)),
                    _ => arg,
                };
                // Words need no quotation marks, which every shell has its own rules for, and what is missing is asked for.
                v = v.arg(if words(x) { arg.num_args(1..) } else { arg.required(x.need) });
            }
            if let Some(x) = next(a) {
                v = v.arg(Arg::new("next").value_name(x.name).help(tr!("Same as --{0}", x.name)).conflicts_with(x.name));
            }
            c = c.subcommand(v.arg(Arg::new("json").long("json").action(ArgAction::SetTrue).help(tr!("Print the result as JSON"))));
        }
        base = base.subcommand(c);
    }
    base
}

/// What somebody says, as opposed to a name or a number.
fn words(x: &crate::actions::Arg) -> bool {
    x.need && x.name == "text"
}

/// The optional argument that may also be given by its place, right after the needed ones.
fn next(a: &Action) -> Option<&'static crate::actions::Arg> {
    let open = |k: K| matches!(k, K::List | K::Files | K::Pairs);
    let x = a.args.iter().find(|x| !x.need)?;
    (x.name != "project" && !matches!(x.kind, K::Flag) && !open(x.kind) && !a.args.iter().any(|x| x.need && open(x.kind))).then_some(x)
}

/// One command as it was typed.
pub enum Call {
    Act { action: &'static Action, args: Value, json: bool },
    Talk { project: Option<String>, chat: Option<String> },
    Setup { yes: bool },
    Update { again: bool },
    Uninstall { wish: crate::remove::Wish, window: bool },
}

impl Call {
    pub fn of(noun: &str, m: &ArgMatches) -> Option<Call> {
        NOUNS.iter().find(|n| n.0 == noun)?;
        let Some((verb, m)) = m.subcommand() else {
            return Some(match noun {
                "chat" => Call::Talk {
                    project: m.get_one::<String>("project").cloned(),
                    chat: m.get_one::<String>("chat").cloned().or_else(|| m.get_flag("continue").then(|| "last".into())),
                },
                "update" => Call::Update { again: m.get_flag("again") },
                "uninstall" => Call::Uninstall {
                    wish: crate::remove::Wish {
                        erase: if m.get_flag("delete-data") { Some(true) } else { m.get_flag("keep-data").then_some(false) },
                        yes: m.get_flag("yes"),
                        dry: m.get_flag("dry-run"),
                    },
                    window: m.get_flag("window"),
                },
                _ => Call::Setup { yes: m.get_flag("yes") },
            });
        };
        let action = ACTIONS.iter().find(|a| a.name.split_once('.') == Some((noun, verb)))?;
        let mut args = json!({});
        for x in action.args {
            let v = match x.kind {
                K::Files => m.get_many::<String>(x.name).map(|v| json!(v.map(|v| full(v)).collect::<Vec<_>>())),
                K::List | K::Pairs => m.get_many::<String>(x.name).map(|v| json!(v.collect::<Vec<_>>())),
                K::Flag => m.get_one::<bool>(x.name).map(|v| json!(v)),
                K::Number => m.get_one::<i64>(x.name).map(|v| json!(v)),
                K::Json => m.get_one::<String>(x.name).map(|v| serde_json::from_str(v).unwrap_or(json!(v))),
                K::Path => m.get_one::<String>(x.name).map(|v| json!(full(v))),
                K::Text if words(x) => m.get_many::<String>(x.name).map(|v| json!(v.cloned().collect::<Vec<_>>().join(" "))),
                K::Text => m.get_one::<String>(x.name).map(|v| json!(v)),
            };
            if let Some(v) = v {
                args[x.name] = v;
            }
        }
        if let Some(x) = next(action)
            && let Some(v) = m.get_one::<String>("next")
        {
            args[x.name] = match x.kind {
                K::Json => serde_json::from_str(v).unwrap_or(json!(v)),
                K::Number => v.parse::<i64>().map_or(json!(v), |n| json!(n)),
                K::Path => json!(full(v)),
                _ => json!(v),
            };
        }
        Some(Call::Act { action, args, json: m.get_flag("json") })
    }

    pub fn run(self, paths: &Paths) -> Result<()> {
        let (action, mut args, json) = match self {
            Call::Talk { project, chat } => return talk(paths, project, chat),
            Call::Setup { yes } => return setup(paths, yes),
            Call::Update { again } => return crate::update::from_terminal(paths, again),
            Call::Uninstall { wish, window } => {
                let r = crate::remove::from_terminal(paths, wish);
                if window {
                    if let Err(e) = &r {
                        eprintln!("{}", local(&format!("{e:#}")));
                    }
                    crate::change::wait_for_enter();
                }
                return r;
            }
            Call::Act { action, args, json } => (action, args, json),
        };
        // These end the server, so they are done from here.
        match action.name {
            "update.now" => return crate::update::from_terminal(paths, args["again"] == json!(true)),
            "uninstall.now" => {
                let data = t(&args, "data");
                ensure!(matches!(data, "keep" | "delete"), tr!("{0} cannot be {1}", "data", data));
                let wish = crate::remove::Wish { erase: Some(data == "delete"), yes: args["sure"] == json!(true), dry: false };
                return crate::remove::from_terminal(paths, wish);
            }
            "setup.install" => {
                let mut names = strings(&args["names"]);
                if let Some(i) = names.iter().position(|n| n == "app") {
                    names.remove(i);
                    if !names.is_empty() {
                        args["names"] = json!(names);
                        Call::Act { action, args, json }.run(paths)?;
                    }
                    return crate::update::from_terminal(paths, false);
                }
            }
            _ => {}
        }
        if let Some(x) = action.args.iter().find(|x| words(x) && args[x.name].is_null()) {
            args[x.name] = json!(if std::io::stdin().is_terminal() { line(&format!("{}:", x.about))? } else { "-".into() });
        }
        for (k, v) in args.as_object_mut().into_iter().flatten() {
            let Some(s) = v.as_str() else { continue };
            // Long texts come from a file (@name) or from the input (-).
            if matches!(k.as_str(), "text" | "body") && s == "-" {
                *v = json!(std::io::read_to_string(std::io::stdin())?);
            } else if let Some(f) = s.strip_prefix('@').filter(|f| matches!(k.as_str(), "text" | "body") && Path::new(f).is_file()) {
                *v = json!(std::fs::read_to_string(f)?);
            } else if k == "source" && Path::new(s).exists() {
                *v = json!(full(s));
            }
        }
        let c = Client::ensure(paths)?;
        if action.args.iter().any(|a| a.name == "project" && !a.need)
            && args["project"].is_null()
            && !matches!(action.name, "mission.list" | "chat.list" | "hook.save" | "mission.preview")
            && let Some(p) = project_here(&c)
        {
            args["project"] = p;
        }
        // Whoever sits here sees what will be started before it is.
        if action.name == "store.add" && !json && std::io::stdin().is_terminal() && !t(&args, "source").starts_with("stg_") {
            let found = c.act("store.look", json!({"source":args["source"]}))?;
            show("store.look", &found);
            if found["offers"].as_array().is_none_or(Vec::is_empty) || !yes(tr!("Install it and start it once to see whether it works?"))? {
                return Ok(());
            }
            args["source"] = found["id"].clone();
        }
        let v = c.act(action.name, args.clone())?;
        if json {
            println!("{}", serde_json::to_string_pretty(&v)?);
            return Ok(());
        }
        match action.name {
            "setup.install" => follow(&c, &strings(&args["names"])),
            "store.add" | "store.check" | "store.fix" | "store.update" | "store.set" if args["no"] != json!(true) => {
                if action.name == "store.add" || action.name == "store.update" {
                    show(action.name, &v);
                }
                let named: Vec<String> = match v.as_array() {
                    Some(l) => l.iter().map(|x| t(x, "name").to_string()).collect(),
                    None => vec![t(&args, "name").into()],
                };
                checked(&c, &named)
            }
            "store.login" => {
                let url = v["url"].as_str().unwrap_or("");
                say!("Open this page to sign in:\n{0}", url);
                let _ = os::open_page(url);
                Ok(())
            }
            _ => {
                show(action.name, &v);
                if action.name == "chat.read"
                    && let Some(why) = held_up(&c, args["project"].as_str().unwrap_or(crate::model::DESK), args["chat"].as_str().unwrap_or("last"))?
                {
                    println!("· {why}");
                }
                Ok(())
            }
        }
    }
}

/// Why the leader of a conversation does not work right now, as its page says it.
fn held_up(c: &Client, project: &str, chat: &str) -> Result<Option<String>> {
    let all = c.act("chat.list", json!({"project":project}))?;
    let one = all.as_array().into_iter().flatten().find(|c| chat == "last" || [t(c, "id"), t(c, "title")].contains(&chat));
    Ok(one.map(|c| t(c, "leader_note").to_string()).filter(|n| !n.is_empty()))
}

/// The daemon runs elsewhere, so it needs the whole path.
fn full(p: &str) -> String {
    let home = dirs::home_dir().unwrap_or_default();
    let p = os::expand(p, &home);
    os::real(&p).or_else(|_| std::path::absolute(&p)).unwrap_or(p).to_string_lossy().into_owned()
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(|s| s.as_str()).map(String::from).collect()
}

/// The project whose folder the terminal is in.
fn project_here(c: &Client) -> Option<Value> {
    let here = os::real(&std::env::current_dir().ok()?).ok()?;
    let all = c.act("project.list", json!({})).ok()?;
    let p = all
        .as_array()?
        .iter()
        .filter(|p| p["path"].as_str().is_some_and(|d| here.starts_with(d)))
        .max_by_key(|p| p["path"].as_str().map_or(0, str::len))?;
    Some(p["id"].clone())
}

// ---- output -----------------------------------------------------------------

/// Status words as people say them.
/// The name of a quota window; of those without one, how long it is.
fn window(s: &str) -> String {
    match s.strip_suffix('m').and_then(|n| n.parse::<u64>().ok()) {
        Some(n) if n >= 2880 => tr!("{0} {0:day|days}", (n + 720) / 1440),
        Some(n) if n >= 120 => tr!("{0} {0:hour|hours}", (n + 30) / 60),
        Some(n) => tr!("{0} {0:minute|minutes}", n),
        None => match ["five_hour_", "seven_day_", "month_"].iter().find_map(|k| Some((k.trim_end_matches('_'), s.strip_prefix(k)?))) {
            Some((k, only)) => tr!("{0}, only {1}", word(k), if only.contains('/') { purse_title(only) } else { only.into() }),
            None => word(s).into(),
        },
    }
}

pub fn word(s: &str) -> &str {
    match s {
        "awaiting_approval" => tr!("waits for your approval"),
        "running" => tr!("working"),
        "wrapping_up" => tr!("checking one last time"),
        "in_review" => tr!("done, waits for you to look"),
        "merging" => tr!("going into the project"),
        "merged" => tr!("taken"),
        "rejected" => tr!("dropped"),
        "cancelled" => tr!("cancelled"),
        "pending" => tr!("waits its turn"),
        "integrating" => tr!("merging"),
        "done" => tr!("done"),
        "blocked" => tr!("stuck"),
        "ok" | "ready" => tr!("ready"),
        "limited" => tr!("quota used up"),
        "login" => tr!("not signed in"),
        "missing" => tr!("not installed"),
        "disabled" => tr!("switched off"),
        "checking" => tr!("checking"),
        "read" => tr!("look only"),
        "verify" => tr!("tries things"),
        "write" => tr!("may change files"),
        "five_hour" => tr!("5 hours"),
        "seven_day" => tr!("week"),
        "month" => tr!("month"),
        s => s,
    }
}

fn t<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}

fn cut(s: &str, n: usize) -> String {
    let s = local(s).split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() <= n { s } else { s.chars().take(n - 1).collect::<String>() + "…" }
}

fn table(rows: &[Vec<String>]) {
    let rows: Vec<Vec<String>> = rows.iter().map(|r| r.iter().map(|c| local(c)).collect()).collect();
    let n = rows.iter().map(Vec::len).max().unwrap_or(0);
    let wide: Vec<usize> = (0..n).map(|i| rows.iter().map(|r| r.get(i).map_or(0, |c| c.width())).max().unwrap_or(0)).collect();
    for r in &rows {
        let line: String = r
            .iter()
            .enumerate()
            .map(|(i, c)| if i + 1 == r.len() { c.clone() } else { format!("{c}{}  ", " ".repeat(wide[i] - c.width())) })
            .collect();
        println!("{}", line.trim_end());
    }
    if rows.is_empty() {
        say!("(empty)");
    }
}

fn quota(h: &Value) -> String {
    let one = |w: &Value| {
        let left = 100.0 - w["used_percent"].as_f64().unwrap_or(0.0);
        let at = w["resets"].as_str().and_then(|r| r.parse::<jiff::Timestamp>().ok()).map(|r| tr!(", renewed {0}", crate::model::clock(r)));
        tr!("{0}: {1}% left{2}", window(t(w, "name")), format!("{:.0}", left.floor()), at.unwrap_or_default())
    };
    h["windows"].as_array().into_iter().flatten().map(one).collect::<Vec<_>>().join("; ")
}

fn cli_lines(all: &[Value]) {
    let rows: Vec<Vec<String>> = all
        .iter()
        .map(|h| {
            vec![
                t(h, "name").into(),
                if h["on_request"] == json!(true) && t(h, "status") == "ok" { tr!("kept back") } else { word(t(h, "status")) }.into(),
                t(h, "version").into(),
                match t(h, "until").parse().ok().filter(|_| t(h, "status") == "limited") {
                    Some(until) => tr!("can be used again from {0}", crate::model::clock(until)),
                    None if t(h, "detail").is_empty() => {
                        let empty = h["empty"].as_array().into_iter().flatten().filter_map(|e| {
                            let until: crate::model::Time = t(e, "until").parse().ok()?;
                            Some(tr!("{0}: no turns left until {1}", purse_title(t(e, "purse")), crate::model::clock(until)))
                        });
                        let all: Vec<String> = std::iter::once(local(t(h, "account"))).chain(empty).chain([quota(h)]).collect();
                        all.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("; ")
                    }
                    None => cut(t(h, "detail"), 120),
                },
            ]
        })
        .collect();
    table(&rows);
}

/// A part of OpenCode with an account of its own.
fn purse_title(purse: &str) -> String {
    match purse {
        "free" => tr!("Free models").into(),
        "opencode-go/" => "OpenCode Go".into(),
        "opencode/" => "OpenCode Zen".into(),
        p => p.trim_end_matches('/').into(),
    }
}

/// "Opus 5.6, high, ultracode": a model and how hard it thinks.
fn with_what(x: &Value) -> String {
    let title = [t(x, "title"), t(x, "model")].into_iter().find(|s| !s.is_empty()).unwrap_or(tr!("the maker's own choice"));
    let effort = crate::choose::effort_title(t(x, "effort"));
    let ultracode = if x["ultracode"] == json!(true) { "ultracode" } else { "" };
    [title, &effort, ultracode].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ")
}

/// What a CLI offers, and what the user lets the team use of it.
fn cli_models(v: &Value) {
    let st: crate::model::HarnessState = serde_json::from_value(v["cli"].clone()).unwrap_or_default();
    println!("{}\n", tr!("What {0} works with", crate::setup::title(&st.name)));
    let of = |l: crate::models::Level| st.picks.iter().filter(move |r| r.level == l);
    let mut rows = vec![];
    for l in [crate::models::Level::Easy, crate::models::Level::Normal, crate::models::Level::Hard, crate::models::Level::Hardest] {
        for r in of(l) {
            let note = match r.standing {
                crate::models::Standing::Ok => String::new(),
                crate::models::Standing::Unproven => tr!("not confirmed yet").into(),
                crate::models::Standing::Gone if r.instead.is_empty() => tr!("not offered any more").into(),
                crate::models::Standing::Gone => tr!("not offered any more; {0} works in its place", r.instead),
            };
            rows.push(vec![l.title().to_string(), with_what(&json!(r)), note]);
        }
    }
    table(&rows);
    if !st.own_picks {
        say!("\nThis is a suggestion; you have not chosen anything yet.");
    }
    match st.listed_at {
        Some(t) => say!("\nWhat it offered at {0}:", crate::model::clock(t)),
        None => say!("\nWhat it offers:"),
    }
    let rows: Vec<Vec<String>> = st
        .models
        .iter()
        .map(|o| {
            let levels: Vec<String> = o.efforts.iter().map(|e| if *e == o.effort { tr!("{0} (usual)", e) } else { e.clone() }).collect();
            let levels = if o.open { tr!("does not tell its thinking levels").into() } else { levels.join(" ") };
            let pays = match o.pays.as_str() {
                "free" => tr!("free"),
                "plan" => tr!("in your subscription"),
                "paid" => tr!("pays for each use"),
                _ => "",
            };
            vec![o.id.clone(), if o.latest { tr!("Always the newest ({0})", o.title()) } else { o.title() }, levels, pays.into()]
        })
        .collect();
    table(&rows);
    let now: Vec<String> = v["picks"].as_array().into_iter().flatten().filter_map(Value::as_str).map(|p| format!("--picks \"{p}\"")).collect();
    say!(
        "\nTo change it, name all lines: rolica cli models {0} {1}\nDifficulties: easy, normal, hard, hardest. A - leaves the model to the maker.",
        st.name,
        now.join(" ")
    );
}

fn mission(m: &Value, tasks: &[Value], who: &Value) {
    println!("{}  [{}]  {}", t(m, "title"), word(t(m, "status")), t(m, "id"));
    println!("{}\n", t(m, "goal"));
    for x in tasks {
        let w = &who[t(x, "id")];
        let cli = [t(w, "cli"), t(x, "cli")].into_iter().find(|c| !c.is_empty()).map(crate::setup::title).unwrap_or_default();
        let level = crate::models::Level::parse(t(w, "difficulty")).map(|l| l.title().to_string()).unwrap_or_default();
        let who = [t(x, "role").to_string(), level, cli.to_string(), if w.is_null() { String::new() } else { with_what(w) }];
        let who = who.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
        println!("  {} {}  ({who}, {})", if t(x, "status") == "done" { "✓" } else { "·" }, t(x, "title"), word(t(x, "status")));
        if !t(x, "about").is_empty() {
            println!("      {}", t(x, "about"));
        }
        // The other tasks by their titles, as they stand in this list.
        let name = |k: &String| tasks.iter().find(|o| t(o, "key") == k).map_or(k.clone(), |o| t(o, "title").to_string());
        let after: Vec<String> = strings(&x["depends_on"]).iter().map(name).collect();
        if !after.is_empty() {
            say!("      after: {0}", after.join(", "));
        }
        if !t(x, "waiting").is_empty() {
            println!("      {}", t(x, "waiting"));
        }
    }
    for r in m["grants"]["reach"].as_array().into_iter().flatten() {
        say!(
            "  ! works directly in {0} ({1})",
            t(r, "path"),
            if r["write"] == json!(true) { tr!("may change files, cannot be undone") } else { tr!("look only") }
        );
    }
    if m["grants"]["unchecked"] == json!(true) {
        say!("  ! nobody checks the result");
    }
    if !t(m, "summary").is_empty() {
        println!("\n{}", t(m, "summary"));
    }
    if !t(m, "how_to_test").is_empty() {
        say!("\nHow to try it: {0}", t(m, "how_to_test"));
    }
    if !t(m, "note").is_empty() {
        say!("\nNote: {0}", t(m, "note"));
    }
    match t(m, "status") {
        "awaiting_approval" => say!("\nApprove: rolica mission approve {0}\nComment: rolica mission reject {0} --text \"...\"", t(m, "id")),
        "in_review" => say!(
            "\nSee the changes:  rolica mission diff {0}\nTake the result:  rolica mission accept {0}\nAsk for changes:  rolica mission changes {0} --text \"...\"",
            t(m, "id")
        ),
        _ => {}
    }
}

/// Conversations, the one with the latest news first.
fn chats(all: &[Value]) {
    let rows: Vec<Vec<String>> = all
        .iter()
        .map(|c| {
            let at = t(c, "active").parse().map(crate::model::clock).unwrap_or_default();
            let mark = if c["pinned"] == json!(true) {
                "▲"
            } else if c["unread"] == json!(true) {
                "●"
            } else {
                " "
            };
            vec![mark.into(), t(c, "id").into(), at, cut(titled(c), 90)]
        })
        .collect();
    table(&rows);
}
fn titled(c: &Value) -> &str {
    if t(c, "title").is_empty() { tr!("New conversation") } else { t(c, "title") }
}

fn message(m: &Value) {
    let who = match t(m, "from") {
        "user" => tr!("You"),
        "leader" => tr!("Leader"),
        _ => "·",
    };
    println!("{who}: {}", t(m, "text"));
}

/// An answer for people. What has no form of its own is shown by its fields.
fn show(name: &str, v: &Value) {
    let all = v.as_array().cloned().unwrap_or_default();
    match name {
        "chat.read" => all.iter().for_each(message),
        "chat.send" => {
            say!("Sent. To read the answer: rolica chat read --chat {0}\nTo go on with this conversation: rolica chat --chat {0}", t(v, "chat"))
        }
        "chat.list" => chats(&all),
        "chat.search" => {
            for x in &all {
                println!("{}  {} · {}", t(&x["chat"], "id"), local(titled(&x["chat"])), local(t(x, "project_name")));
                if !t(x, "said").is_empty() {
                    println!("    {}", cut(t(x, "said"), 160));
                }
            }
            if all.is_empty() {
                say!("(empty)");
            }
        }
        "chat.show" => {
            println!("{}  {}\n", local(titled(&v["chat"])), t(&v["chat"], "id"));
            v["message"].as_array().into_iter().flatten().for_each(message);
            for m in v["mission"].as_array().into_iter().flatten() {
                println!("\n{}  [{}]  {}", t(m, "title"), word(t(m, "status")), t(m, "id"));
            }
        }
        "chat.edit" | "chat.fork" | "chat.restore" => chats(std::slice::from_ref(v)),
        "mission.show" => mission(&v["mission"], v["task"].as_array().map_or(&[], Vec::as_slice), &v["who"]),
        "cli.models" => cli_models(v),
        "mission.diff" => {
            for p in v["parts"].as_array().into_iter().flatten() {
                println!("# {}\n{}", t(p, "name"), t(p, "diff"));
            }
        }
        "task.diff" => println!("{}", t(v, "diff")),
        "mission.accept" => println!(
            "{}",
            if v["result"] == "resync" {
                tr!("The project has just changed; Rolica merges and checks again and will then ask you once more.")
            } else {
                tr!("The result is taken.")
            }
        ),
        "mission.preview" => {
            println!("{}", t(v, "url"));
            let _ = os::open_page(t(v, "url"));
        }
        "cli.list" => cli_lines(&all.iter().map(|x| x["cli"].clone()).collect::<Vec<_>>()),
        "cli.check" => cli_lines(&all),
        "doctor.run" => {
            let mut rows = vec![];
            for l in v["lines"].as_array().into_iter().flatten() {
                rows.push(vec![format!("{} {}", if l["ok"] == json!(true) { "✓" } else { "✗" }, t(l, "name")), t(l, "text").into()]);
            }
            table(&rows);
            say!("\n  settings: {0}\n  data: {1}", t(v, "config"), t(v, "data"));
        }
        "role.show" => {
            say!(
                "{0} ({1}, {2}, version {3})\n{4}\n\n{5}",
                t(&v["shown"], "title"),
                t(v, "name"),
                word(t(v, "access")),
                v["version"],
                t(&v["shown"], "description"),
                t(v, "body")
            );
            for (k, about) in [
                ("harnesses", "CLI"),
                ("skills", "Skill"),
                ("mcps", "MCP"),
                ("plugins", "Plugin"),
                ("tools", tr!("Only uses")),
                ("deny", tr!("Never uses")),
                ("paths", tr!("Only changes")),
            ] {
                if v[k].as_array().is_some_and(|a| !a.is_empty()) {
                    println!("{about}: {}", strings(&v[k]).join(", "));
                }
            }
        }
        "role.list" => {
            let rows: Vec<Vec<String>> = v["roles"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|r| {
                    vec![t(r, "name").into(), t(&r["shown"], "title").into(), word(t(r, "access")).into(), cut(t(&r["shown"], "description"), 90)]
                })
                .collect();
            table(&rows);
            strings(&v["errors"]).iter().for_each(|e| say!("Error: {0}", e));
        }
        "proposal.list" => {
            for x in &all {
                say!(
                    "{0}: {1}\nAgree: rolica proposal accept {2}\nDecline: rolica proposal decline {2}\n",
                    t(x, "title"),
                    t(x, "reason"),
                    t(x, "id")
                );
            }
            if all.is_empty() {
                say!("(empty)");
            }
        }
        "question.list" => {
            for x in &all {
                println!("{}", t(x, "question"));
                strings(&x["options"]).iter().for_each(|o| println!("  - {o}"));
                say!("Answer: rolica question answer {0} \"...\"\n", t(x, "id"));
            }
            if all.is_empty() {
                say!("(empty)");
            }
        }
        "skill.show" => println!("{}: {}\n\n{}", t(v, "name"), t(v, "about"), t(v, "body")),
        "rules.show" => println!("{}", t(v, "text")),
        "settings.fonts" => strings(&v["fonts"]).iter().for_each(|x| println!("{x}")),
        "text.translate" => strings(&v["texts"]).iter().for_each(|x| println!("{x}")),
        "setup.status" => pieces(v),
        "settings.show" => {
            let line = |s: &Value| vec![t(s, "key").to_string(), cut(&s["value"].to_string(), 60), t(s, "about").to_string()];
            table(&v["settings"].as_array().into_iter().flatten().map(line).collect::<Vec<_>>());
            say!("\nFile: {0}", t(v, "file"));
        }
        "store.list" => items(&v["items"], &v["errors"]),
        "store.search" => {
            for x in v["list"].as_array().into_iter().flatten().take(40) {
                println!("{} {}: {}\n    rolica store add {}", t(x, "what"), t(x, "name"), cut(t(x, "about"), 160), t(x, "source"));
            }
            strings(&v["errors"]).iter().for_each(|e| println!("{e}"));
        }
        "store.look" => {
            println!("{} ({})", t(v, "source"), t(v, "id"));
            let offers = v["offers"].as_array().cloned().unwrap_or_default();
            // A list of many things is only of use where nothing was found directly.
            let list = v["list"].as_array().filter(|_| offers.is_empty()).cloned().unwrap_or_default();
            for o in offers.iter().chain(&list) {
                println!("- {} {}: {}", t(o, "what"), t(o, "name"), cut(t(o, "about"), 160));
                if !strings(&o["holds"]).is_empty() {
                    say!("    contains: {0}", strings(&o["holds"]).join(", "));
                }
                // In full, whatever its length: this is what one agrees to.
                strings(&o["runs"]).iter().for_each(|r| say!("    will run or connect to: {0}", r));
                for n in o["needs"].as_array().into_iter().flatten() {
                    say!("    needs {0}: {1}", t(n, "name"), t(n, "about"));
                }
                strings(&o["warns"]).iter().for_each(|w| println!("    ! {w}"));
                if o["known"].is_object() {
                    say!("    It was installed before, like this:");
                    strings(&o["known"]["steps"]).iter().enumerate().for_each(|(i, s)| println!("      {}. {s}", i + 1));
                }
            }
            if !offers.is_empty() {
                if offers.iter().any(|o| o["odd"] == json!(true)) {
                    say!("Something here is out of the ordinary. Let an AI read its instructions first: rolica store read {0}", t(v, "id"));
                }
                say!("Install: rolica store add {0}", t(v, "id"));
            }
        }
        "store.read" => {
            for (k, g) in v["guides"].as_object().into_iter().flatten() {
                println!("{k}: {}", t(g, "about"));
                for s in g["software"].as_array().into_iter().flatten() {
                    println!("  {} {}: {}", if s["here"] == json!(true) { "✓" } else { "✗" }, t(s, "name"), t(s, "why"));
                }
                for n in g["keys"].as_array().into_iter().flatten() {
                    say!("    needs {0}: {1}", t(n, "name"), [t(n, "about"), t(n, "where")].join(" ").trim());
                }
                strings(&g["warnings"]).iter().for_each(|w| println!("  ! {w}"));
                if !t(g, "test").is_empty() {
                    say!("  How to see that it works: {0}", t(g, "test"));
                }
            }
            say!("Install: rolica store add {0}", t(v, "id"));
        }
        "store.recipes" => {
            for r in &all {
                println!("{} {} ({})", t(r, "what"), t(r, "name"), t(r, "id"));
                strings(&r["steps"]).iter().enumerate().for_each(|(i, s)| println!("  {}. {s}", i + 1));
                if !strings(&r["trouble"]).is_empty() {
                    say!("  What went wrong on the way:");
                    strings(&r["trouble"]).iter().for_each(|s| println!("  - {s}"));
                }
            }
            if all.is_empty() {
                say!("(empty)");
            }
        }
        "store.try" => table(&all.iter().map(|x| vec![t(x, "name").into(), cut(t(x, "about"), 120)]).collect::<Vec<_>>()),
        "hook.list" => {
            let what = |h: &Value| [t(h, "run"), t(h, "url"), t(h, "text")].iter().find(|s| !s.is_empty()).map(|s| cut(s, 80)).unwrap_or_default();
            table(&v["hooks"].as_array().into_iter().flatten().map(|h| vec![t(h, "name").into(), t(h, "on").into(), what(h)]).collect::<Vec<_>>());
            say!("\nEvents:");
            table(
                &v["events"].as_array().into_iter().flatten().map(|h| vec![format!("  {}", t(h, "name")), t(h, "about").into()]).collect::<Vec<_>>(),
            );
        }
        "hook.test" => say!("Exit code {0}\n{1}{2}", v["code"], t(v, "out"), t(v, "err")),
        "run.log" => {
            for l in v["entries"].as_array().into_iter().flatten() {
                println!("[{}] {}", t(l, "kind"), t(l, "text"));
            }
        }
        _ if v["ok"] == json!(true) => say!("Done."),
        _ if v.is_array() => {
            const COLUMNS: [&str; 8] = ["id", "what", "name", "title", "question", "status", "path", "error"];
            table(&all.iter().map(|x| COLUMNS.iter().filter(|k| x[**k].is_string()).map(|k| cut(word(t(x, k)), 80)).collect()).collect::<Vec<_>>());
        }
        _ => {
            for (k, v) in v.as_object().into_iter().flatten().filter(|(_, v)| !v.is_null() && **v != json!("") && **v != json!([])) {
                println!("{k}: {}", v.as_str().map(String::from).unwrap_or_else(|| v.to_string()));
            }
        }
    }
}

fn items(list: &Value, errors: &Value) {
    let missing = |i: &Value| {
        let m = strings(&i["missing"]);
        let p = &i["proof"];
        if m.is_empty() && !matches!(t(p, "stage"), "" | "works") {
            return stage(p, t(i, "name"));
        }
        if m.is_empty() { cut(t(i, "about"), 90) } else { tr!("needs: {0} (rolica store set {1} NAME=VALUE)", m.join(", "), t(i, "name")) }
    };
    table(&list.as_array().into_iter().flatten().map(|i| vec![t(i, "what").into(), t(i, "name").into(), missing(i)]).collect::<Vec<_>>());
    strings(errors).iter().for_each(|e| say!("Error: {0}", e));
}

/// How something fares, in one line.
fn stage(p: &Value, name: &str) -> String {
    match t(p, "stage") {
        "checking" => tr!("being checked… {0}", t(p, "why")),
        "works" => tr!("works").into(),
        "key" => tr!("{0} (rolica store set {1} NAME=VALUE)", t(p, "why"), name),
        "login" => tr!("{0} (rolica store login SERVER)", t(p, "why")),
        "fix" => tr!("does not start yet; a repair waits for you (rolica store fix {0})", name),
        "failed" => tr!("does not work: {0}", t(p, "why")),
        _ => String::new(),
    }
}

/// Wait until things are checked and say how it went.
fn checked(c: &Client, names: &[String]) -> Result<()> {
    let begun = std::time::Instant::now();
    let mut said = String::new();
    loop {
        let list = c.act("store.list", json!({}))?;
        let mine: Vec<&Value> =
            list["items"].as_array().into_iter().flatten().filter(|i| i["proof"].is_object() && names.iter().any(|n| n == t(i, "name"))).collect();
        if let Some(i) = mine.iter().find(|i| t(&i["proof"], "stage") == "checking") {
            let now = t(&i["proof"], "why").to_string();
            if !now.is_empty() && now != said {
                println!("{}: {now}", t(i, "name"));
                said = now;
            }
            anyhow::ensure!(begun.elapsed() < Duration::from_secs(1200), tr!("The check goes on in the background: rolica store list"));
            std::thread::sleep(Duration::from_millis(500));
            continue;
        }
        for i in mine {
            let (p, name) = (&i["proof"], t(i, "name"));
            println!("{} {name}: {}", if t(p, "stage") == "works" { "✓" } else { "✗" }, stage(p, name));
            strings(&p["notes"]).iter().for_each(|n| println!("  {n}"));
            let f = &p["fix"];
            if f.is_object() {
                println!("  {}", t(f, "why"));
                say!("  now:   {0}", t(f, "was"));
                say!("  after: {0}", t(f, "now"));
                strings(&f["env"]).iter().chain(&strings(&f["headers"])).for_each(|e| println!("         {e}"));
            } else if t(p, "stage") == "failed" && !t(p, "detail").is_empty() {
                println!("{}", cut(t(p, "detail"), 800));
            }
        }
        return Ok(());
    }
}

// ---- setup ------------------------------------------------------------------

fn pieces(v: &Value) {
    let mut rows = vec![];
    for p in v["pieces"].as_array().into_iter().flatten() {
        let ok = t(p, "state") == "ready";
        let more = if t(p, "detail").is_empty() || t(p, "state") == "login" { t(p, "version") } else { t(p, "detail") };
        rows.push(vec![format!("  {} {}", if ok { "✓" } else { "✗" }, t(p, "title")), word(t(p, "state")).into(), more.into()]);
    }
    table(&rows);
}

/// Show how far the installation is until all of it has ended.
fn follow(c: &Client, names: &[String]) -> Result<()> {
    let live = std::io::stdout().is_terminal();
    let mut ended: Vec<String> = vec![];
    let mut failed = vec![];
    while ended.len() < names.len() {
        std::thread::sleep(Duration::from_millis(if live { 300 } else { 1000 }));
        let s = c.act("setup.status", json!({}))?;
        let mut now = vec![];
        for p in s["pieces"].as_array().into_iter().flatten().filter(|p| names.iter().any(|n| n == t(p, "name"))) {
            let (g, title) = (&p["progress"], t(p, "title"));
            if ended.iter().any(|n| n == t(p, "name")) {
                continue;
            }
            let mb = |k: &str| g[k].as_u64().unwrap_or(0) >> 20;
            match t(g, "stage") {
                "done" | "failed" => {
                    ended.push(t(p, "name").into());
                    let bad = t(g, "stage") == "failed";
                    println!(
                        "{}{} {title}{}",
                        if live { "\r\x1b[K" } else { "" },
                        if bad { "✗" } else { "✓" },
                        if bad {
                            format!(": {}", t(g, "error"))
                        } else {
                            if g["same"] == json!(true) {
                                format!(" {} · {}", t(p, "version"), local(tr!("nothing newer to fetch")))
                            } else {
                                format!(" {}", t(p, "version"))
                            }
                        }
                    );
                    if bad {
                        failed.push(title.to_string());
                    }
                }
                "download" if mb("total") > 0 => now.push(format!("{title} {}/{} MB", mb("done"), mb("total"))),
                "install" => now.push(tr!("{0} is being installed", title)),
                "download" => now.push(tr!("{0} is being fetched", title)),
                "check" => now.push(tr!("{0}: looking for a new version", title)),
                _ => {}
            }
        }
        if live && !now.is_empty() {
            print!("\r\x1b[K{}", local(&now.join("  ·  ")));
            let _ = std::io::stdout().flush();
        }
    }
    if !failed.is_empty() {
        bail!(tr!("not installed: {0}", failed.join(", ")));
    }
    Ok(())
}

fn ask(text: &str) -> Result<String> {
    Ok(line(text)?.to_lowercase())
}
pub fn line(text: &str) -> Result<String> {
    print!("{} ", local(text));
    std::io::stdout().flush()?;
    let mut s = String::new();
    std::io::stdin().read_line(&mut s)?;
    Ok(s.trim().into())
}
/// What is typed stays off the screen where the terminal can do that.
fn secret(text: impl AsRef<str>) -> Result<String> {
    let echo = |on: bool| {
        if cfg!(unix) && std::io::stdin().is_terminal() {
            let _ = std::process::Command::new("stty").arg(if on { "echo" } else { "-echo" }).status();
        }
    };
    echo(false);
    let said = line(text.as_ref());
    echo(true);
    println!();
    let said = said?;
    ensure!(!said.is_empty(), tr!("nothing was changed"));
    Ok(said)
}

/// How to sign in: as named, or as the user answers where no way is the usual one.
fn choose_way(cli: &str, way: &str) -> Result<Option<&'static crate::setup::Way>> {
    let ways = crate::setup::ways(cli);
    if !way.is_empty() {
        let names = || ways.iter().map(|w| w.key).collect::<Vec<_>>().join(", ");
        let w = ways.iter().find(|w| w.key == way);
        ensure!(w.is_some(), tr!("{0} has no way to sign in called {1}; choose: {2}", crate::setup::title(cli), way, names()));
        return Ok(w);
    }
    if cli != "opencode" || !std::io::stdin().is_terminal() {
        if ways.len() > 1 {
            say!("Other ways to sign in:");
            for w in &ways[1..] {
                println!("  rolica login {cli} {:<8} {}", w.key, local(w.title));
            }
            println!();
        }
        return Ok(None);
    }
    say!("OpenCode works without an account, on its free models. To use more, how do you want to sign in?\n");
    for (i, w) in ways.iter().enumerate() {
        println!("  {}. {}", i + 1, local(w.title));
    }
    println!();
    loop {
        match line(tr!("Number:"))?.parse::<usize>().ok().and_then(|n| ways.get(n.wrapping_sub(1))) {
            Some(w) => return Ok(Some(w)),
            None => say!("Type a number from 1 to {0}.", ways.len()),
        }
    }
}

/// Enter means yes.
pub fn yes(text: &str) -> Result<bool> {
    let keys = tr!("[Y/n]");
    let no = local(keys).to_lowercase().split('/').nth(1).and_then(|k| k.chars().next()).unwrap_or('n');
    Ok(!ask(&format!("{text} {keys}"))?.starts_with([no, 'n']))
}

/// Whether somebody typed one of these words, in their language, in English or without its accents.
pub fn is(said: &str, words: &[&str]) -> bool {
    let plain = |s: &str| lang::bare(&s.to_lowercase());
    words.iter().any(|w| [local(w).as_str(), &lang::english(w)].iter().any(|w| plain(w) == plain(said)))
}

/// Everything from an empty machine to the first conversation.
fn setup(paths: &Paths, all: bool) -> Result<()> {
    let talk = std::io::stdin().is_terminal() && !all;
    let c = Client::ensure(paths)?;
    let s = c.act("setup.status", json!({}))?;
    say!("Rolica needs the following. All of it comes straight from its publishers.\n");
    pieces(&s);
    println!();
    let list = s["pieces"].as_array().cloned().unwrap_or_default();
    let missing = |p: &&Value| matches!(t(p, "state"), "missing" | "blocked");
    let mut names: Vec<String> = list.iter().filter(missing).map(|p| t(p, "name").to_string()).collect();
    let clis: Vec<&Value> = list.iter().filter(|p| t(p, "kind") == "cli").filter(missing).collect();
    if talk && !clis.is_empty() {
        say!("Which accounts do you have? Each is a source of AI for the team; the more there are, the less a used-up quota matters.");
        for (i, p) in clis.iter().enumerate() {
            println!("  {}. {} — {}", i + 1, t(p, "title"), t(p, "about"));
        }
        let a = ask(tr!("Enter the numbers, with spaces between. Enter: all. 0: install nothing more."))?;
        if !a.is_empty() {
            let picked: Vec<usize> = a.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).collect();
            let out: Vec<&str> = clis.iter().enumerate().filter(|(i, _)| !picked.contains(&(i + 1))).map(|(_, p)| t(p, "name")).collect();
            names.retain(|n| !out.contains(&n.as_str()));
        }
    }
    if !names.is_empty() {
        c.act("setup.install", json!({"names":names}))?;
        if let Err(e) = follow(&c, &names) {
            say!("\n{0}\nYou can run `rolica setup` again at any time.", format!("{:#}", e));
        }
    }
    let s = c.act("setup.status", json!({}))?;
    for p in s["pieces"].as_array().into_iter().flatten().filter(|p| t(p, "kind") == "cli" && t(p, "state") != "missing") {
        let sure = p["sure"] == json!(true);
        let new = names.iter().any(|n| n == t(p, "name"));
        if t(p, "state") == "login" || (!sure && new) {
            if !talk {
                say!("Sign in to {0}: rolica login {1}", t(p, "title"), t(p, "name"));
            } else if yes(&tr!("\nSign in to {0} now?", t(p, "title")))?
                && let Err(e) = login(paths, t(p, "name"), "")
            {
                say!("{0}\nTo do it later: rolica login {1}", format!("{:#}", e), t(p, "name"));
            }
        }
    }
    let s = c.act("setup.status", json!({}))?;
    if s["ready"] != json!(true) {
        say!("\nNot enough to begin yet: Git and at least one signed-in CLI are needed.");
        return Ok(());
    }
    let ready = s["pieces"].as_array().into_iter().flatten().filter(|p| t(p, "kind") == "cli" && t(p, "state") == "ready");
    let names: Vec<&str> = ready.map(|p| t(p, "title")).collect();
    say!("\nEverything is ready.{0}", if names.is_empty() { String::new() } else { tr!(" Your team uses: {0}.", names.join(", ")) });
    if talk && yes(tr!("Open Rolica?"))? {
        return up(paths, false);
    }
    say!("Open the window: rolica\nTalk here: rolica chat");
    Ok(())
}

// ---- conversation -----------------------------------------------------------

/// The window's conversation, in the terminal: say what you want, approve the plan, take the result.
fn talk(paths: &Paths, project: Option<String>, chat: Option<String>) -> Result<()> {
    let c = Client::ensure(paths)?;
    let going = |p: &Value, chat: &str| -> Result<Value> { c.act("chat.show", json!({"project":p,"chat":chat})).map(|v| v["chat"].clone()) };
    // A conversation brings its project along.
    let known = match chat.as_deref() {
        Some("last") | None => None,
        Some(name) => Some(going(&Value::Null, name)?),
    };
    let project = known.as_ref().map(|k| t(k, "project").to_string()).or(project);
    let project = match project {
        Some(p) => json!(p),
        None => project_here(&c).unwrap_or(json!(crate::model::DESK)),
    };
    let all = c.act("project.list", json!({}))?;
    let home = dirs::home_dir().unwrap_or_default();
    let path = project.as_str().map(full);
    let p = all
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| p["id"] == project || p["name"] == project || p["path"].as_str() == path.as_deref())
        .context(tr!("there is no such project"))?;
    let id = t(p, "id").to_string();
    let known = if chat.as_deref() == Some("last") { Some(going(&p["id"], "last")?) } else { known };
    // Empty until the first words begin it.
    let mut chat = known.as_ref().map_or(String::new(), |k| t(k, "id").to_string());
    say!(
        "{0} ({1})\nWhat would you like to do? Write it and press Enter. Type /exit to leave; the team keeps working.\n",
        t(p, "name"),
        os::tilde(Path::new(t(p, "path")), &home)
    );
    match &known {
        Some(k) => {
            println!("{}\n", local(titled(k)));
            let last = c.act("chat.read", json!({"chat":chat,"count":6}))?;
            last.as_array().into_iter().flatten().filter(|m| !matches!(t(m, "kind"), "plan" | "review")).for_each(message);
            println!();
        }
        None => {
            let had = c.act("chat.list", json!({"project":id}))?;
            if let Some(l) = had.as_array().and_then(|a| a.first()) {
                say!("This is a new conversation. To go on with the last one, \"{0}\": rolica chat --continue\n", titled(l));
            }
        }
    }
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for l in std::io::stdin().lock().lines() {
            if tx.send(l.unwrap_or_default()).is_err() {
                return;
            }
        }
        let _ = tx.send("/exit".into());
    });
    let read = |chat: &str, count: u32| -> Result<Vec<Value>> {
        if chat.is_empty() {
            return Ok(vec![]);
        }
        Ok(c.act("chat.read", json!({"chat":chat,"count":count}))?.as_array().cloned().unwrap_or_default())
    };
    let mut seen: std::collections::HashSet<String> = read(&chat, 200)?.iter().map(|m| t(m, "id").to_string()).collect();
    let mut told = String::new();
    let mut held = None;
    loop {
        for m in &read(&chat, 50)? {
            if seen.insert(t(m, "id").into()) && t(m, "from") != "user" && !matches!(t(m, "kind"), "plan" | "review") {
                message(m);
                println!();
            }
        }
        let why = if chat.is_empty() { None } else { held_up(&c, &id, &chat)? };
        if let Some(w) = why.as_ref().filter(|_| why != held) {
            println!("· {w}\n");
        }
        held = why;
        let waiting = |l: Value, f: &dyn Fn(&Value) -> bool| l.as_array().into_iter().flatten().find(|x| f(x)).cloned();
        let q = waiting(c.act("question.list", json!({}))?, &|q| !chat.is_empty() && t(q, "chat") == chat);
        let m = waiting(c.act("mission.list", json!({"project":id}))?, &|m| {
            !chat.is_empty()
                && t(m, "chat") == chat
                && matches!(t(m, "status"), "awaiting_approval" | "in_review")
                && m["changes_requested"] != json!(true)
        });
        // What the next line answers: a plan, a result or a question.
        let open: Option<(String, String)> = match (&q, &m) {
            (Some(q), _) => Some(("question".into(), t(q, "id").into())),
            (_, Some(m)) => Some((t(m, "status").into(), t(m, "id").into())),
            _ => None,
        };
        let mark = format!("{open:?}{}", m.as_ref().map_or(String::new(), |m| format!("{}{}", m["plan_version"], m["review"])));
        if let Some((kind, what)) = open.as_ref().filter(|_| mark != told) {
            if kind == "question" {
                let q = q.as_ref().context("no question")?;
                println!("? {}", t(q, "question"));
                strings(&q["options"]).iter().enumerate().for_each(|(i, o)| println!("  {}. {o}", i + 1));
            } else {
                let w = c.act("mission.show", json!({"id":what}))?;
                mission(&w["mission"], w["task"].as_array().map_or(&[], Vec::as_slice), &w["who"]);
                println!(
                    "\n{}",
                    if kind == "in_review" {
                        tr!("Type \"take\" to take the result, or write what should change.")
                    } else {
                        tr!("Type \"approve\" to start, \"drop\" to leave it, or write a comment.")
                    }
                );
            }
        }
        told = mark;
        let Ok(line) = rx.recv_timeout(Duration::from_millis(1200)) else { continue };
        let line = line.trim().to_string();
        let said = line.to_lowercase();
        let r = match (&open, said.as_str()) {
            (_, "") => continue,
            (_, "/thoat" | "/exit" | "/quit") => return Ok(()),
            (Some((k, i)), w) if k == "awaiting_approval" && is(w, &[tr!("approve"), tr!("yes"), tr!("agree"), "ok"]) => {
                c.act("mission.approve", json!({"id":i,"version":m.as_ref().map(|m| m["plan_version"].clone())}))
            }
            (Some((k, i)), w) if k == "awaiting_approval" && is(w, &[tr!("drop"), tr!("no")]) => c.act("mission.reject", json!({"id":i})),
            (Some((k, i)), _) if k == "awaiting_approval" => c.act("mission.reject", json!({"id":i,"text":line})),
            (Some((k, i)), w) if k == "in_review" && is(w, &[tr!("take"), tr!("yes"), tr!("agree"), "ok"]) => {
                c.act("mission.accept", json!({"id":i,"version":m.as_ref().map(|m| m["review"].clone())}))
            }
            (Some((k, i)), _) if k == "in_review" => c.act("mission.changes", json!({"id":i,"text":line})),
            (Some((_, i)), _) => {
                // A number picks one of the options.
                let options = q.as_ref().map(|q| strings(&q["options"])).unwrap_or_default();
                let text = said.parse::<usize>().ok().and_then(|n| options.get(n.wrapping_sub(1)).cloned()).unwrap_or(line);
                c.act("question.answer", json!({"id":i,"text":text}))
            }
            _ => {
                let to = if chat.is_empty() { Value::Null } else { json!(chat) };
                c.act("chat.send", json!({"project":id,"chat":to,"text":line})).inspect(|v| chat = t(v, "chat").into())
            }
        };
        if let Err(e) = r {
            println!("{e:#}");
        }
    }
}

// ---- the daemon -------------------------------------------------------------

pub fn stop(paths: &Paths) -> Result<()> {
    let Some(c) = Client::connect(paths) else {
        say!("Rolica is not running.");
        return Ok(());
    };
    c.shutdown()?;
    for _ in 0..150 {
        if Client::connect(paths).is_none() {
            say!("Stopped.");
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    bail!(tr!("Rolica has not stopped completely, please try again"))
}

pub fn up(paths: &Paths, no_open: bool) -> Result<()> {
    let c = Client::ensure(paths)?;
    let link = c.post("/api/ticket", json!({}))?;
    let url = link["url"].as_str().context("no link")?;
    if no_open {
        println!("{url}");
        return Ok(());
    }
    match os::open_page(url) {
        Ok(()) => say!("Rolica is running at {0}", url.split("/login").next().unwrap_or(url)),
        Err(_) => say!("Open this link in a browser:\n{0}", url),
    }
    Ok(())
}

pub fn status(paths: &Paths) -> Result<()> {
    let Some(c) = Client::connect(paths) else {
        say!("Rolica is not running.");
        return Ok(());
    };
    let s = c.state()?;
    let arr = |k: &str| s[k].as_array().cloned().unwrap_or_default();
    say!("Rolica {0} at {1}", t(&s, "version"), c.url);
    for p in arr("project").iter().filter(|p| p["archived"] != json!(true)) {
        println!("\n{}  {}", t(p, "name"), t(p, "path"));
        for m in arr("mission").iter().filter(|m| m["project"] == p["id"] && !matches!(t(m, "status"), "merged" | "rejected" | "cancelled")) {
            let tasks: Vec<_> = arr("task").into_iter().filter(|t| t["mission"] == m["id"]).collect();
            say!(
                "  {0} [{1}] {2}/{3} tasks done",
                t(m, "title"),
                word(t(m, "status")),
                tasks.iter().filter(|x| t(x, "status") == "done").count(),
                tasks.len()
            );
        }
    }
    println!();
    cli_lines(&arr("harness"));
    Ok(())
}

/// Works without a daemon too, because that may be what is broken.
pub fn doctor(paths: &Paths) -> Result<()> {
    crate::change::settle(paths)?;
    let v = match Client::connect(paths) {
        Some(c) => c.act("doctor.run", json!({}))?,
        None => {
            let e = Engine::new(Config::load(paths)?, paths.clone(), String::new(), String::new())?;
            tokio::runtime::Runtime::new()?.block_on(crate::actions::run(&e, "doctor.run", &json!({})))?
        }
    };
    show("doctor.run", &v);
    Ok(())
}

/// A server that is being started in the background.
pub struct Server {
    child: std::process::Child,
    log: std::path::PathBuf,
    before: usize,
}
impl Server {
    pub fn start(paths: &Paths, exe: &Path) -> Result<Server> {
        let path = paths.data.join("rolica.log");
        if path.metadata().is_ok_and(|m| m.len() > 5_000_000) {
            let _ = std::fs::rename(&path, paths.data.join("rolica.old.log"));
        }
        let log = std::fs::OpenOptions::new().create(true).append(true).open(&path)?;
        let before = log.metadata()?.len() as usize;
        let mut c = std::process::Command::new(exe);
        c.arg("serve")
            .current_dir(&paths.home)
            .env("PATH", os::login_path(&paths.home))
            .stdin(std::process::Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log);
        if exe == os::program(&paths.home) {
            c.env_remove("ROLICA_EXE"); // that one knows where it is
        }
        os::detach(&mut c);
        Ok(Server { child: c.spawn().with_context(|| exe.display().to_string())?, log: path, before })
    }
    pub fn ended(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }
    pub fn end(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
    /// What it said at its end.
    pub fn why(&self) -> String {
        let text = std::fs::read(&self.log).unwrap_or_default();
        let text = String::from_utf8_lossy(text.get(self.before..).unwrap_or_default());
        let text = text.find("Error: ").map_or(&*text, |i| &text[i + 7..]).trim();
        if text.is_empty() { tr!("the reason is not known") } else { text }.into()
    }
}

/// The daemon as seen from the command line.
pub struct Client {
    pub version: String,
    url: String,
    token: String,
    leader: String,
}

impl Client {
    fn agent(timeout: u64) -> ureq::Agent {
        ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(timeout))).http_status_as_error(false).proxy(None).build().into()
    }
    pub fn connect(paths: &Paths) -> Option<Client> {
        let d: Value = serde_json::from_slice(&std::fs::read(paths.daemon_file()).ok()?).ok()?;
        let url = d["url"].as_str()?.to_string();
        let h: Value = Self::agent(3).get(format!("{url}/api/health")).call().ok()?.body_mut().read_json().ok()?;
        (h["app"] == "rolica").then_some(())?;
        let read = |n: &str| std::fs::read_to_string(paths.token(n)).ok().map(|s| s.trim().to_string());
        Some(Client { version: h["version"].as_str().unwrap_or("").into(), url, token: read("user")?, leader: read("leader")? })
    }
    pub fn ensure(paths: &Paths) -> Result<Client> {
        if let Some(c) = Self::connect(paths).filter(|_| crate::change::Journal::read(paths).is_none()) {
            return Ok(c);
        }
        // A change of the program may be going on, or have been cut short. It starts the server itself.
        crate::change::settle(paths)?;
        if let Some(c) = Self::connect(paths) {
            return Ok(c);
        }
        let exe = os::self_exe()?;
        ensure!(exe.exists(), tr!("Rolica has been taken off this computer"));
        let mut server = Server::start(paths, &exe)?;
        // A busy hard disk can hold up the first write for half a minute, so give up late.
        for n in 0..1800 {
            std::thread::sleep(Duration::from_millis(100));
            if n == 150 {
                eprintln!("{}", local(tr!("The disk is slow, Rolica is still starting…")));
            }
            if let Some(c) = Self::connect(paths) {
                return Ok(c);
            }
            if server.ended() {
                break;
            }
        }
        // Another command, or a new version, may have been quicker.
        if let Some(c) = Self::connect(paths) {
            return Ok(c);
        }
        bail!(tr!("Rolica did not start: {0}", server.why()))
    }
    pub fn shutdown(&self) -> Result<Value> {
        self.post("/api/shutdown", json!({}))
    }
    /// How many agents are at work now.
    pub fn busy(&self) -> usize {
        self.act("update.check", json!({"known":true})).ok().and_then(|v| v["busy"].as_u64()).unwrap_or(0) as usize
    }
    pub fn act(&self, name: &str, args: Value) -> Result<Value> {
        self.post(&format!("/api/do/{name}"), args)
    }
    fn post(&self, path: &str, body: Value) -> Result<Value> {
        // Installing something large from a store may take minutes.
        let mut r =
            Self::agent(900).post(format!("{}{path}", self.url)).header("authorization", format!("Bearer {}", self.token)).send_json(&body)?;
        let v: Value = r.body_mut().with_config().limit(200 << 20).read_json()?;
        if !r.status().is_success() {
            bail!("{}", v["error"].as_str().unwrap_or(tr!("unknown error")));
        }
        Ok(v)
    }
    fn state(&self) -> Result<Value> {
        Ok(Self::agent(30)
            .get(format!("{}/api/state", self.url))
            .header("authorization", format!("Bearer {}", self.token))
            .call()?
            .body_mut()
            .with_config()
            .limit(200 << 20)
            .read_json()?)
    }
}

/// Run the CLI's own sign-in, confined like an agent. Where the keyring is out of
/// reach the CLI keeps its login in its own folder, and agents can use it there.
pub fn login(paths: &Paths, cli: &str, way: &str) -> Result<()> {
    crate::change::settle(paths)?;
    let e = Engine::new(Config::load(paths)?, paths.clone(), String::new(), String::new())?;
    let Some(h) = e.cfg.harness.get(cli).filter(|h| !h.login_args.is_empty()) else {
        bail!(tr!("there is no CLI called {0}; choose: {1}", cli, e.cfg.harness.keys().cloned().collect::<Vec<_>>().join(", ")));
    };
    if tokio::runtime::Runtime::new()?.block_on(e.version(&h.command)).is_none() {
        let how = if h.install.is_empty() {
            String::new()
        } else {
            tr!(" Install it with this command, then run `rolica login {0}` again:\n  {1}", cli, h.install)
        };
        bail!(tr!("{0} is not installed.{1}", cli, how));
    }
    let way = choose_way(cli, way)?;
    let args: Vec<String> = way.map_or_else(|| h.login_args.clone(), |w| w.args.iter().map(|a| a.to_string()).collect());
    say!("Running `{0} {1}`. Rolica never sees your password, and keeps the login itself encrypted.\n", h.command, args.join(" "));
    if let Err(why) = e.logins.vault.check() {
        eprintln!("{}", local(&format!("{why:#}")));
        ensure!(
            yes(tr!(
                "Begin anew? Everything Rolica kept encrypted is lost then: sign in to the assistants again, and give the keys of your MCP servers again."
            ))?,
            tr!("nothing was changed")
        );
        e.logins.vault.start_over()?;
    }
    // The user finishes it, however long that takes, and what comes of it goes into the vault at the end.
    let Confined { command, seat } = e.sign_in(cli, &args)?;
    let mut command = command.into_std();
    let ok = if way.is_some_and(|w| w.key_in) {
        let key = secret(tr!("Paste the key and press Enter. It only goes to {0}:", crate::setup::title(cli)))?;
        let mut child = command.stdin(std::process::Stdio::piped()).spawn().with_context(|| tr!("running {0}", h.command))?;
        child.stdin.take().context("stdin")?.write_all(key.as_bytes())?;
        child.wait()?.success()
    } else {
        command.status().with_context(|| tr!("running {0}", h.command))?.success()
    };
    // On the other systems it may have used the system's own store.
    let kept = seat.is_some() && cfg!(target_os = "linux");
    drop(seat);
    ensure!(!ok || !kept || e.logins.has(cli) || cli == "opencode", tr!("{0} did not leave a login where Rolica looks for it", cli));
    if !ok {
        bail!(tr!("{0} is not signed in yet", cli));
    }
    if let Some(c) = Client::connect(paths) {
        c.act("cli.retry", json!({"name":cli}))?;
    }
    say!("\nDone. Rolica can use {0}.", cli);
    Ok(())
}

/// stdio MCP for a Claude Code session of the user's own.
pub fn bridge(paths: &Paths) -> Result<()> {
    let cwd = std::env::current_dir()?.to_string_lossy().into_owned();
    let mut client = Client::ensure(paths)?;
    // This speaks to an agent.
    lang::set(lang::ENGLISH);
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        let Ok(req) = serde_json::from_str::<Value>(&line) else { continue };
        let send = |c: &Client| -> Result<Option<Value>> {
            let mut r = Client::agent(90)
                .post(format!("{}/mcp", c.url))
                .header("authorization", format!("Bearer {}", c.leader))
                .header("x-rolica-cwd", &cwd)
                .send_json(&req)?;
            match r.status().as_u16() {
                200 => Ok(Some(r.body_mut().read_json()?)),
                202 => Ok(None),
                s => bail!("Rolica answered {s}"),
            }
        };
        let out = send(&client).or_else(|_| {
            client = Client::ensure(paths)?;
            send(&client)
        });
        match out {
            Ok(Some(v)) => println!("{v}"),
            Ok(None) => {}
            Err(e) if req.get("id").is_some() => {
                println!("{}", json!({"jsonrpc":"2.0","id":req["id"],"error":{"code":-32000,"message":format!("{e:#}")}}))
            }
            Err(_) => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn talking_needs_no_command() {
        let line = |s: &[&str]| spoken(s.iter().map(|a| a.into()).collect()).join(" ".as_ref()).into_string().unwrap();
        assert_eq!(line(&["rolica", "chat", "make", "a", "poster"]), "rolica chat send make a poster");
        assert_eq!(line(&["rolica", "chat", "make a poster"]), "rolica chat send make a poster");
        assert_eq!(line(&["rolica", "chat", "read", "--count", "3"]), "rolica chat read --count 3");
        assert_eq!(line(&["rolica", "chat", "archive", "last"]), "rolica chat archive last");
        assert_eq!(line(&["rolica", "chat", "sned"]), "rolica chat sned");
        assert_eq!(line(&["rolica", "chat", "--help"]), "rolica chat --help");
    }
}
