//! The commands of the terminal. All but a few are made from the list in `actions`.
use crate::{
    actions::{ACTIONS, Action, K},
    config::{Config, Paths},
    engine::Engine,
    os,
};
use anyhow::{Context, Result, bail};
use clap::{Arg, ArgAction, ArgMatches, Command};
use serde_json::{Value, json};
use std::{
    io::{BufRead, IsTerminal, Write},
    path::Path,
    time::Duration,
};

const NOUNS: &[(&str, &str)] = &[
    ("chat", "Trò chuyện với trưởng nhóm; không ghi gì thêm thì mở cuộc trò chuyện ở đây"),
    ("question", "Câu hỏi đang chờ bạn"),
    ("project", "Dự án"),
    ("mission", "Nhiệm vụ: xem, duyệt, nhận kết quả"),
    ("task", "Từng việc trong nhiệm vụ"),
    ("run", "Từng lần agent chạy"),
    ("role", "Vai trò của agent"),
    ("store", "Kho skill, MCP server và plugin"),
    ("skill", "Nội dung skill"),
    ("hook", "Việc tự chạy khi có sự kiện"),
    ("cli", "Các CLI, hạn mức và model"),
    ("proposal", "Đề xuất của trưởng nhóm"),
    ("setup", "Cài mọi thứ cần thiết và đăng nhập; không ghi gì thêm thì hỏi từng bước"),
    ("settings", "Cài đặt"),
    ("rules", "Quy tắc chung cho mọi agent"),
    ("backup", "Sao lưu"),
    ("files", "Thư mục trên máy"),
];

/// Add a command for each action: `mission.show` becomes `rolica mission show`.
pub fn commands(mut base: Command) -> Command {
    for (noun, about) in NOUNS {
        let mut c = Command::new(*noun).about(*about);
        let alone = matches!(*noun, "chat" | "setup");
        c = c.subcommand_required(!alone).arg_required_else_help(!alone);
        if *noun == "setup" {
            c = c.arg(Arg::new("yes").long("yes").short('y').action(ArgAction::SetTrue).help("Cài tất cả, không hỏi"));
        }
        if *noun == "chat" {
            c = c.arg(Arg::new("project").long("project").help("Tên, mã hoặc thư mục của dự án"));
        }
        for a in ACTIONS.iter().filter(|a| a.name.split('.').next() == Some(noun)) {
            let mut v = Command::new(a.name.split_once('.').map_or(a.name, |n| n.1)).about(a.about);
            for x in a.args {
                let mut arg = Arg::new(x.name).help(x.about);
                if !x.need {
                    arg = arg.long(x.name);
                }
                arg = match x.kind {
                    K::List | K::Pairs => arg.action(ArgAction::Append).num_args(1..),
                    K::Flag => arg.num_args(0..=1).require_equals(true).default_missing_value("true").value_parser(clap::value_parser!(bool)),
                    K::Number => arg.value_parser(clap::value_parser!(i64)),
                    _ => arg,
                };
                v = v.arg(arg.required(x.need));
            }
            if let Some(x) = next(a) {
                v = v.arg(Arg::new("next").value_name(x.name).help(format!("Như --{}", x.name)).conflicts_with(x.name));
            }
            c = c.subcommand(v.arg(Arg::new("json").long("json").action(ArgAction::SetTrue).help("In kết quả dạng JSON")));
        }
        base = base.subcommand(c);
    }
    base
}

/// The optional argument that may also be given by its place, right after the needed ones.
fn next(a: &Action) -> Option<&'static crate::actions::Arg> {
    let open = |k: K| matches!(k, K::List | K::Pairs);
    let x = a.args.iter().find(|x| !x.need)?;
    (x.name != "project" && !matches!(x.kind, K::Flag) && !open(x.kind) && !a.args.iter().any(|x| x.need && open(x.kind))).then_some(x)
}

/// One command as it was typed.
pub enum Call {
    Act { action: &'static Action, args: Value, json: bool },
    Talk { project: Option<String> },
    Setup { yes: bool },
}

impl Call {
    pub fn of(noun: &str, m: &ArgMatches) -> Option<Call> {
        NOUNS.iter().find(|n| n.0 == noun)?;
        let Some((verb, m)) = m.subcommand() else {
            return Some(match noun {
                "chat" => Call::Talk { project: m.get_one::<String>("project").cloned() },
                _ => Call::Setup { yes: m.get_flag("yes") },
            });
        };
        let action = ACTIONS.iter().find(|a| a.name.split_once('.') == Some((noun, verb)))?;
        let mut args = json!({});
        for x in action.args {
            let v = match x.kind {
                K::List | K::Pairs => m.get_many::<String>(x.name).map(|v| json!(v.collect::<Vec<_>>())),
                K::Flag => m.get_one::<bool>(x.name).map(|v| json!(v)),
                K::Number => m.get_one::<i64>(x.name).map(|v| json!(v)),
                K::Json => m.get_one::<String>(x.name).map(|v| serde_json::from_str(v).unwrap_or(json!(v))),
                K::Path => m.get_one::<String>(x.name).map(|v| json!(full(v))),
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
            Call::Talk { project } => return talk(paths, project),
            Call::Setup { yes } => return setup(paths, yes),
            Call::Act { action, args, json } => (action, args, json),
        };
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
            && !matches!(action.name, "mission.list" | "hook.save" | "mission.preview")
            && let Some(p) = project_here(&c)
        {
            args["project"] = p;
        }
        let v = c.act(action.name, args.clone())?;
        if json {
            println!("{}", serde_json::to_string_pretty(&v)?);
            return Ok(());
        }
        match action.name {
            "setup.install" => follow(&c, &strings(&args["names"])),
            "store.login" => {
                let url = v["url"].as_str().unwrap_or("");
                println!("Mở trang này để đăng nhập:\n{url}");
                let _ = os::open_page(url);
                Ok(())
            }
            _ => {
                show(action.name, &v);
                if action.name == "chat.read"
                    && let Some(why) = held_up(&c, args["project"].as_str().unwrap_or(crate::model::DESK))?
                {
                    println!("· {why}");
                }
                Ok(())
            }
        }
    }
}

/// Why the leader of a project does not work right now, as its page says it.
fn held_up(c: &Client, project: &str) -> Result<Option<String>> {
    let all = c.act("project.list", json!({}))?;
    let p = all.as_array().into_iter().flatten().find(|p| [t(p, "id"), t(p, "name"), t(p, "path")].contains(&project));
    Ok(p.map(|p| t(p, "leader_note").to_string()).filter(|n| !n.is_empty()))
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
        Some(n) if n >= 2880 => format!("{} ngày", (n + 720) / 1440),
        Some(n) if n >= 120 => format!("{} giờ", (n + 30) / 60),
        Some(n) => format!("{n} phút"),
        None => word(s).into(),
    }
}

pub fn word(s: &str) -> &str {
    match s {
        "awaiting_approval" => "chờ bạn duyệt",
        "running" => "đang làm",
        "wrapping_up" => "đang kiểm tra lần cuối",
        "in_review" => "xong, chờ bạn xem",
        "merging" => "đang đưa vào dự án",
        "merged" => "đã nhận",
        "rejected" => "đã bỏ",
        "cancelled" => "đã huỷ",
        "pending" => "chờ tới lượt",
        "integrating" => "đang gộp",
        "done" => "xong",
        "blocked" => "bị kẹt",
        "ok" | "ready" => "sẵn sàng",
        "limited" => "hết hạn mức",
        "login" => "chưa đăng nhập",
        "missing" => "chưa cài",
        "disabled" => "đang tắt",
        "checking" => "đang kiểm tra",
        "read" => "chỉ xem",
        "verify" => "chạy thử",
        "write" => "được sửa",
        "five_hour" => "5 giờ",
        "seven_day" => "tuần",
        "month" => "tháng",
        s => s,
    }
}

fn t<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}

fn cut(s: &str, n: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() <= n { s } else { s.chars().take(n - 1).collect::<String>() + "…" }
}

fn table(rows: &[Vec<String>]) {
    let n = rows.iter().map(Vec::len).max().unwrap_or(0);
    let wide: Vec<usize> = (0..n).map(|i| rows.iter().map(|r| r.get(i).map_or(0, |c| c.chars().count())).max().unwrap_or(0)).collect();
    for r in rows {
        let line: String = r
            .iter()
            .enumerate()
            .map(|(i, c)| if i + 1 == r.len() { c.clone() } else { format!("{c}{}  ", " ".repeat(wide[i] - c.chars().count())) })
            .collect();
        println!("{}", line.trim_end());
    }
    if rows.is_empty() {
        println!("(trống)");
    }
}

fn quota(h: &Value) -> String {
    let one = |w: &Value| {
        let left = 100.0 - w["used_percent"].as_f64().unwrap_or(0.0);
        let at = w["resets"].as_str().and_then(|r| r.parse::<jiff::Timestamp>().ok()).map(|r| format!(", làm mới {}", crate::model::clock(r)));
        format!("{} còn {:.0}%{}", window(t(w, "name")), left.floor(), at.unwrap_or_default())
    };
    h["windows"].as_array().into_iter().flatten().map(one).collect::<Vec<_>>().join("; ")
}

fn cli_lines(all: &[Value]) {
    let rows: Vec<Vec<String>> = all
        .iter()
        .map(|h| {
            vec![
                t(h, "name").into(),
                if h["on_request"] == json!(true) && t(h, "status") == "ok" { "để dành" } else { word(t(h, "status")) }.into(),
                t(h, "version").into(),
                match t(h, "until").parse().ok().filter(|_| t(h, "status") == "limited") {
                    Some(until) => format!("dùng lại được từ {}", crate::model::clock(until)),
                    None if t(h, "detail").is_empty() => quota(h),
                    None => cut(t(h, "detail"), 120),
                },
            ]
        })
        .collect();
    table(&rows);
}

fn mission(m: &Value, tasks: &[Value]) {
    println!("{}  [{}]  {}", t(m, "title"), word(t(m, "status")), t(m, "id"));
    println!("{}\n", t(m, "goal"));
    for x in tasks {
        let who = [t(x, "role"), t(x, "cli"), t(x, "model")].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" · ");
        println!("  {} {}  ({who}, {})", if t(x, "status") == "done" { "✓" } else { "·" }, t(x, "title"), word(t(x, "status")));
        let after = strings(&x["depends_on"]);
        if !after.is_empty() {
            println!("      sau: {}", after.join(", "));
        }
        if !t(x, "waiting").is_empty() {
            println!("      {}", t(x, "waiting"));
        }
    }
    for r in m["grants"]["reach"].as_array().into_iter().flatten() {
        println!(
            "  ! làm trực tiếp trong {} ({})",
            t(r, "path"),
            if r["write"] == json!(true) { "được sửa, không hoàn tác được" } else { "chỉ xem" }
        );
    }
    if m["grants"]["unchecked"] == json!(true) {
        println!("  ! không có người soát lại kết quả");
    }
    if !t(m, "summary").is_empty() {
        println!("\n{}", t(m, "summary"));
    }
    if !t(m, "how_to_test").is_empty() {
        println!("\nCách xem thử: {}", t(m, "how_to_test"));
    }
    if !t(m, "note").is_empty() {
        println!("\nLưu ý: {}", t(m, "note"));
    }
    match t(m, "status") {
        "awaiting_approval" => println!("\nĐồng ý: rolica mission approve {0}\nGóp ý:  rolica mission reject {0} --text \"...\"", t(m, "id")),
        "in_review" => println!(
            "\nXem thay đổi: rolica mission diff {0}\nNhận kết quả: rolica mission accept {0}\nYêu cầu sửa:  rolica mission changes {0} --text \"...\"",
            t(m, "id")
        ),
        _ => {}
    }
}

fn message(m: &Value) {
    let who = match t(m, "from") {
        "user" => "Bạn",
        "leader" => "Trưởng nhóm",
        _ => "·",
    };
    println!("{who}: {}", t(m, "text"));
}

/// An answer for people. What has no form of its own is shown by its fields.
fn show(name: &str, v: &Value) {
    let all = v.as_array().cloned().unwrap_or_default();
    match name {
        "chat.read" => all.iter().for_each(message),
        "chat.send" => println!("Đã gửi. Xem trả lời: rolica chat read, hoặc trò chuyện trực tiếp: rolica chat"),
        "mission.show" => mission(&v["mission"], v["task"].as_array().map_or(&[], Vec::as_slice)),
        "mission.diff" => {
            for p in v["parts"].as_array().into_iter().flatten() {
                println!("# {}\n{}", t(p, "name"), t(p, "diff"));
            }
        }
        "task.diff" => println!("{}", t(v, "diff")),
        "mission.accept" => println!(
            "{}",
            if v["result"] == "resync" {
                "Dự án vừa thay đổi; Rolica đang gộp và kiểm tra lại, rồi mời bạn xem lần nữa."
            } else {
                "Đã nhận kết quả."
            }
        ),
        "mission.preview" => {
            println!("{}", t(v, "url"));
            let _ = os::open_page(t(v, "url"));
        }
        "cli.list" => cli_lines(&all.iter().map(|x| x["cli"].clone()).collect::<Vec<_>>()),
        "cli.check" => cli_lines(&all),
        "doctor.run" => {
            for l in v["lines"].as_array().into_iter().flatten() {
                println!("{} {:<17} {}", if l["ok"] == json!(true) { "✓" } else { "✗" }, t(l, "name"), t(l, "text"));
            }
            println!("\n  cài đặt: {}\n  dữ liệu: {}", t(v, "config"), t(v, "data"));
        }
        "role.show" => {
            println!(
                "{} ({}, {}, bản {})\n{}\n\n{}",
                t(v, "title"),
                t(v, "name"),
                word(t(v, "access")),
                v["version"],
                t(v, "description"),
                t(v, "body")
            );
            for (k, about) in [
                ("harnesses", "CLI"),
                ("skills", "Skill"),
                ("mcps", "MCP"),
                ("plugins", "Plugin"),
                ("tools", "Chỉ dùng"),
                ("deny", "Không dùng"),
                ("paths", "Chỉ sửa trong"),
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
                .map(|r| vec![t(r, "name").into(), t(r, "title").into(), word(t(r, "access")).into(), cut(t(r, "description"), 90)])
                .collect();
            table(&rows);
            strings(&v["errors"]).iter().for_each(|e| println!("Lỗi: {e}"));
        }
        "proposal.list" => {
            for x in &all {
                println!(
                    "{}: {}\nĐồng ý: rolica proposal accept {2}\nTừ chối: rolica proposal decline {2}\n",
                    t(x, "title"),
                    t(x, "reason"),
                    t(x, "id")
                );
            }
            if all.is_empty() {
                println!("(trống)");
            }
        }
        "question.list" => {
            for x in &all {
                println!("{}", t(x, "question"));
                strings(&x["options"]).iter().for_each(|o| println!("  - {o}"));
                println!("Trả lời: rolica question answer {} \"...\"\n", t(x, "id"));
            }
            if all.is_empty() {
                println!("(trống)");
            }
        }
        "skill.show" => println!("{}: {}\n\n{}", t(v, "name"), t(v, "about"), t(v, "body")),
        "rules.show" => println!("{}", t(v, "text")),
        "setup.status" => pieces(v),
        "settings.show" => {
            let line = |s: &Value| vec![t(s, "key").to_string(), cut(&s["value"].to_string(), 60), t(s, "about").to_string()];
            table(&v["settings"].as_array().into_iter().flatten().map(line).collect::<Vec<_>>());
            println!("\nTệp: {}", t(v, "file"));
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
            for o in v["offers"].as_array().into_iter().flatten().chain(v["list"].as_array().into_iter().flatten()) {
                println!("- {} {}: {}", t(o, "what"), t(o, "name"), cut(t(o, "about"), 160));
                for n in o["needs"].as_array().into_iter().flatten() {
                    println!("    cần {}: {}", t(n, "name"), t(n, "about"));
                }
            }
            println!("Cài: rolica store add {}", t(v, "id"));
        }
        "store.try" => table(&all.iter().map(|x| vec![t(x, "name").into(), cut(t(x, "about"), 120)]).collect::<Vec<_>>()),
        "hook.list" => {
            let what = |h: &Value| [t(h, "run"), t(h, "url"), t(h, "text")].iter().find(|s| !s.is_empty()).map(|s| cut(s, 80)).unwrap_or_default();
            table(&v["hooks"].as_array().into_iter().flatten().map(|h| vec![t(h, "name").into(), t(h, "on").into(), what(h)]).collect::<Vec<_>>());
            println!("\nSự kiện:");
            table(
                &v["events"].as_array().into_iter().flatten().map(|h| vec![format!("  {}", t(h, "name")), t(h, "about").into()]).collect::<Vec<_>>(),
            );
        }
        "hook.test" => println!("Mã thoát {}\n{}{}", v["code"], t(v, "out"), t(v, "err")),
        "run.log" => {
            for l in v["entries"].as_array().into_iter().flatten() {
                println!("[{}] {}", t(l, "kind"), t(l, "text"));
            }
        }
        _ if v["ok"] == json!(true) => println!("Xong."),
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
        if m.is_empty() {
            cut(t(i, "about"), 90)
        } else {
            format!("cần điền: {} (rolica store set {} TÊN=GIÁ_TRỊ)", m.join(", "), t(i, "name"))
        }
    };
    table(&list.as_array().into_iter().flatten().map(|i| vec![t(i, "what").into(), t(i, "name").into(), missing(i)]).collect::<Vec<_>>());
    strings(errors).iter().for_each(|e| println!("Lỗi: {e}"));
}

// ---- setup ------------------------------------------------------------------

fn pieces(v: &Value) {
    for p in v["pieces"].as_array().into_iter().flatten() {
        let ok = t(p, "state") == "ready";
        let more = if t(p, "detail").is_empty() || t(p, "state") == "login" { t(p, "version") } else { t(p, "detail") };
        println!("  {} {:<16} {:<15} {}", if ok { "✓" } else { "✗" }, t(p, "title"), word(t(p, "state")), more);
    }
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
                        if bad { format!(": {}", t(g, "error")) } else { format!(" {}", t(p, "version")) }
                    );
                    if bad {
                        failed.push(title.to_string());
                    }
                }
                "download" if mb("total") > 0 => now.push(format!("{title} {}/{} MB", mb("done"), mb("total"))),
                "install" => now.push(format!("{title} đang cài")),
                "download" => now.push(format!("{title} đang tải")),
                _ => {}
            }
        }
        if live && !now.is_empty() {
            print!("\r\x1b[K{}", now.join("  ·  "));
            let _ = std::io::stdout().flush();
        }
    }
    if !failed.is_empty() {
        bail!("chưa cài được: {}", failed.join(", "));
    }
    Ok(())
}

fn ask(text: &str) -> Result<String> {
    print!("{text} ");
    std::io::stdout().flush()?;
    let mut s = String::new();
    std::io::stdin().read_line(&mut s)?;
    Ok(s.trim().to_lowercase())
}
/// Enter means yes.
fn yes(text: &str) -> Result<bool> {
    Ok(!ask(&format!("{text} [C/k]"))?.starts_with(['k', 'n']))
}

/// Everything from an empty machine to the first conversation.
fn setup(paths: &Paths, all: bool) -> Result<()> {
    let talk = std::io::stdin().is_terminal() && !all;
    let c = Client::ensure(paths)?;
    let s = c.act("setup.status", json!({}))?;
    println!("Rolica cần những thứ sau. Mọi thứ đều tải từ chính nhà phát hành.\n");
    pieces(&s);
    println!();
    let list = s["pieces"].as_array().cloned().unwrap_or_default();
    let missing = |p: &&Value| matches!(t(p, "state"), "missing" | "blocked");
    let mut names: Vec<String> = list.iter().filter(missing).map(|p| t(p, "name").to_string()).collect();
    let clis: Vec<&Value> = list.iter().filter(|p| t(p, "kind") == "cli").filter(missing).collect();
    if talk && !clis.is_empty() {
        println!("Bạn có tài khoản nào? Mỗi tài khoản là một nguồn AI cho đội; càng nhiều càng ít lo hết hạn mức.");
        for (i, p) in clis.iter().enumerate() {
            println!("  {}. {} — {}", i + 1, t(p, "title"), t(p, "about"));
        }
        let a = ask("Nhập các số, cách nhau bằng dấu cách. Enter: tất cả. 0: không cài thêm.")?;
        if !a.is_empty() {
            let picked: Vec<usize> = a.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).collect();
            let out: Vec<&str> = clis.iter().enumerate().filter(|(i, _)| !picked.contains(&(i + 1))).map(|(_, p)| t(p, "name")).collect();
            names.retain(|n| !out.contains(&n.as_str()));
        }
    }
    if !names.is_empty() {
        c.act("setup.install", json!({"names":names}))?;
        if let Err(e) = follow(&c, &names) {
            println!("\n{e:#}\nBạn có thể chạy lại `rolica setup` bất cứ lúc nào.");
        }
    }
    let s = c.act("setup.status", json!({}))?;
    for p in s["pieces"].as_array().into_iter().flatten().filter(|p| t(p, "kind") == "cli" && t(p, "state") != "missing") {
        let sure = p["sure"] == json!(true);
        let new = names.iter().any(|n| n == t(p, "name"));
        if t(p, "state") == "login" || (!sure && new) {
            if !talk {
                println!("Đăng nhập {}: rolica login {}", t(p, "title"), t(p, "name"));
            } else if yes(&format!("\nĐăng nhập {} bây giờ?", t(p, "title")))?
                && let Err(e) = login(paths, t(p, "name"))
            {
                println!("{e:#}\nLàm lại sau bằng: rolica login {}", t(p, "name"));
            }
        }
    }
    let s = c.act("setup.status", json!({}))?;
    if s["ready"] != json!(true) {
        println!("\nChưa đủ để bắt đầu: cần Git và ít nhất một CLI đã đăng nhập.");
        return Ok(());
    }
    let ready = s["pieces"].as_array().into_iter().flatten().filter(|p| t(p, "kind") == "cli" && t(p, "state") == "ready");
    let names: Vec<&str> = ready.map(|p| t(p, "title")).collect();
    println!("\nMọi thứ đã sẵn sàng.{}", if names.is_empty() { String::new() } else { format!(" Đội của bạn dùng: {}.", names.join(", ")) });
    if talk && yes("Mở Rolica?")? {
        return up(paths, false);
    }
    println!("Mở giao diện: rolica\nTrò chuyện ở đây: rolica chat");
    Ok(())
}

// ---- conversation -----------------------------------------------------------

/// The window's conversation, in the terminal: say what you want, approve the plan, take the result.
fn talk(paths: &Paths, project: Option<String>) -> Result<()> {
    let c = Client::ensure(paths)?;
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
        .context("không có dự án này")?;
    let id = t(p, "id").to_string();
    println!(
        "{} ({})\nBạn muốn làm gì? Viết rồi nhấn Enter. Gõ /thoat để ra; đội vẫn làm tiếp.\n",
        t(p, "name"),
        os::tilde(Path::new(t(p, "path")), &home)
    );
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for l in std::io::stdin().lock().lines() {
            if tx.send(l.unwrap_or_default()).is_err() {
                return;
            }
        }
        let _ = tx.send("/thoat".into());
    });
    let mut seen: std::collections::HashSet<String> =
        c.act("chat.read", json!({"project":id,"count":200}))?.as_array().into_iter().flatten().map(|m| t(m, "id").to_string()).collect();
    let mut told = String::new();
    let mut held = None;
    loop {
        for m in c.act("chat.read", json!({"project":id,"count":50}))?.as_array().into_iter().flatten() {
            if seen.insert(t(m, "id").into()) && t(m, "from") != "user" && !matches!(t(m, "kind"), "plan" | "review") {
                message(m);
                println!();
            }
        }
        let why = held_up(&c, &id)?;
        if let Some(w) = why.as_ref().filter(|_| why != held) {
            println!("· {w}\n");
        }
        held = why;
        let waiting = |l: Value, f: &dyn Fn(&Value) -> bool| l.as_array().into_iter().flatten().find(|x| f(x)).cloned();
        let q = waiting(c.act("question.list", json!({}))?, &|q| t(q, "project") == id);
        let m = waiting(c.act("mission.list", json!({"project":id}))?, &|m| {
            matches!(t(m, "status"), "awaiting_approval" | "in_review") && m["changes_requested"] != json!(true)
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
                mission(&w["mission"], w["task"].as_array().map_or(&[], Vec::as_slice));
                println!(
                    "\n{}",
                    if kind == "in_review" {
                        "Gõ \"nhận\" để nhận kết quả, hoặc viết điều cần sửa."
                    } else {
                        "Gõ \"duyệt\" để bắt đầu, \"bỏ\" để thôi, hoặc viết góp ý."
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
            (Some((k, i)), "duyệt" | "duyet" | "ok" | "có" | "co" | "đồng ý") if k == "awaiting_approval" => {
                c.act("mission.approve", json!({"id":i,"version":m.as_ref().map(|m| m["plan_version"].clone())}))
            }
            (Some((k, i)), "bỏ" | "bo" | "không" | "khong") if k == "awaiting_approval" => c.act("mission.reject", json!({"id":i})),
            (Some((k, i)), _) if k == "awaiting_approval" => c.act("mission.reject", json!({"id":i,"text":line})),
            (Some((k, i)), "nhận" | "nhan" | "ok" | "có" | "co" | "đồng ý") if k == "in_review" => {
                c.act("mission.accept", json!({"id":i,"version":m.as_ref().map(|m| m["review"].clone())}))
            }
            (Some((k, i)), _) if k == "in_review" => c.act("mission.changes", json!({"id":i,"text":line})),
            (Some((_, i)), _) => {
                // A number picks one of the options.
                let options = q.as_ref().map(|q| strings(&q["options"])).unwrap_or_default();
                let text = said.parse::<usize>().ok().and_then(|n| options.get(n.wrapping_sub(1)).cloned()).unwrap_or(line);
                c.act("question.answer", json!({"id":i,"text":text}))
            }
            _ => c.act("chat.send", json!({"project":id,"text":line})),
        };
        if let Err(e) = r {
            println!("{e:#}");
        }
    }
}

// ---- the daemon -------------------------------------------------------------

pub fn running(paths: &Paths) -> bool {
    Client::connect(paths).is_some()
}
pub fn stop(paths: &Paths) -> Result<()> {
    let Some(c) = Client::connect(paths) else {
        println!("Rolica không chạy.");
        return Ok(());
    };
    c.post("/api/shutdown", json!({}))?;
    for _ in 0..150 {
        if Client::connect(paths).is_none() {
            println!("Đã dừng.");
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    bail!("Rolica chưa dừng hẳn, hãy thử lại")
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
        Ok(()) => println!("Rolica đang chạy tại {}", url.split("/login").next().unwrap_or(url)),
        Err(_) => println!("Mở liên kết này trong trình duyệt:\n{url}"),
    }
    Ok(())
}

pub fn status(paths: &Paths) -> Result<()> {
    let Some(c) = Client::connect(paths) else {
        println!("Rolica không chạy.");
        return Ok(());
    };
    let s = c.state()?;
    let arr = |k: &str| s[k].as_array().cloned().unwrap_or_default();
    println!("Rolica {} tại {}", t(&s, "version"), c.url);
    for p in arr("project").iter().filter(|p| p["archived"] != json!(true)) {
        println!("\n{}  {}", t(p, "name"), t(p, "path"));
        for m in arr("mission").iter().filter(|m| m["project"] == p["id"] && !matches!(t(m, "status"), "merged" | "rejected" | "cancelled")) {
            let tasks: Vec<_> = arr("task").into_iter().filter(|t| t["mission"] == m["id"]).collect();
            println!(
                "  {} [{}] {}/{} việc xong",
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

/// The daemon as seen from the command line.
pub struct Client {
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
        Some(Client { url, token: read("user")?, leader: read("leader")? })
    }
    pub fn ensure(paths: &Paths) -> Result<Client> {
        if let Some(c) = Self::connect(paths) {
            return Ok(c);
        }
        let log_path = paths.data.join("rolica.log");
        if log_path.metadata().is_ok_and(|m| m.len() > 5_000_000) {
            let _ = std::fs::rename(&log_path, paths.data.join("rolica.old.log"));
        }
        let log = std::fs::OpenOptions::new().create(true).append(true).open(&log_path)?;
        let before = log.metadata()?.len() as usize;
        let mut c = std::process::Command::new(os::self_exe()?);
        c.arg("serve").current_dir(&paths.home).env("PATH", os::login_path()).stdin(std::process::Stdio::null()).stdout(log.try_clone()?).stderr(log);
        os::detach(&mut c);
        let mut child = c.spawn()?;
        // A busy hard disk can hold up the first write for half a minute, so give up late.
        for n in 0..1800 {
            std::thread::sleep(Duration::from_millis(100));
            if n == 150 {
                eprintln!("Ổ đĩa đang chậm, Rolica vẫn đang khởi động…");
            }
            if let Some(c) = Self::connect(paths) {
                return Ok(c);
            }
            if child.try_wait()?.is_some() {
                break;
            }
        }
        let text = std::fs::read(&log_path).unwrap_or_default();
        let text = String::from_utf8_lossy(text.get(before..).unwrap_or_default());
        let text = text.find("Error: ").map_or(&*text, |i| &text[i + 7..]).trim();
        bail!("Rolica không khởi động được: {}", if text.is_empty() { "không rõ lý do" } else { text })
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
            bail!("{}", v["error"].as_str().unwrap_or("lỗi không rõ"));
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
pub fn login(paths: &Paths, cli: &str) -> Result<()> {
    let e = Engine::new(Config::load(paths)?, paths.clone(), String::new(), String::new())?;
    let Some(h) = e.cfg.harness.get(cli).filter(|h| !h.login_args.is_empty()) else {
        bail!("không có CLI tên {cli}; chọn: {}", e.cfg.harness.keys().cloned().collect::<Vec<_>>().join(", "));
    };
    if tokio::runtime::Runtime::new()?.block_on(e.version(&h.command)).is_none() {
        let how = if h.install.is_empty() {
            String::new()
        } else {
            format!(" Cài bằng lệnh này rồi chạy lại `rolica login {cli}`:\n  {}", h.install)
        };
        bail!("{cli} chưa được cài.{how}");
    }
    println!("Chạy `{} {}`. Rolica không đọc hay lưu thông tin đăng nhập.\n", h.command, h.login_args.join(" "));
    let mut c = e.confined(cli, &h.login_args)?.into_std();
    let ok = c.status().with_context(|| format!("chạy {}", h.command))?.success();
    if !ok {
        bail!("{cli} chưa đăng nhập xong");
    }
    if let Some(c) = Client::connect(paths) {
        c.act("cli.retry", json!({"name":cli}))?;
    }
    println!("\nXong. Rolica dùng được {cli}.");
    Ok(())
}

/// stdio MCP for a Claude Code session of the user's own.
pub fn bridge(paths: &Paths) -> Result<()> {
    let cwd = std::env::current_dir()?.to_string_lossy().into_owned();
    let mut client = Client::ensure(paths)?;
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
