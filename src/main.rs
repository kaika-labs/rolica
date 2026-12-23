//! Rolica: one leader, many agents, any project.
mod api;
mod checks;
mod config;
mod context;
mod db;
mod engine;
mod fake;
mod git;
mod harness;
mod leader;
mod mcp;
mod mission;
mod model;
mod prompts;
mod roles;
mod sandbox;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use config::{Config, Paths};
use serde_json::{Value, json};
use std::{
    io::{BufRead, IsTerminal},
    path::PathBuf,
    time::Duration,
};

#[derive(Parser)]
#[command(name = "rolica", version, about = "Điều phối nhiều agent, nhiều vai trò, trên mọi dự án")]
struct Cli {
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Khởi động nền (nếu chưa chạy) và mở cửa sổ theo dõi
    Up {
        /// Chỉ in liên kết đăng nhập, không mở trình duyệt
        #[arg(long)]
        no_open: bool,
    },
    /// Chạy máy chủ ở cửa sổ này
    Serve,
    /// Dừng máy chủ nền
    Stop,
    /// Tình trạng máy chủ, nhiệm vụ và CLI
    Status,
    /// Thêm một repo Git
    Add {
        #[arg(default_value = ".")]
        path: PathBuf,
    },
    /// Kiểm tra máy: sandbox, git, các CLI
    Doctor,
    /// Lấy lại dữ liệu từ bản sao lưu gần nhất (tệp hiện tại được giữ lại)
    Restore,
    /// Cài vào ~/.local/bin và menu ứng dụng
    Install,
    /// Đăng nhập một CLI bằng lệnh gốc của nó, trong cùng môi trường mà agent chạy
    Login { cli: String },
    /// Cầu nối MCP để Claude Code của bạn làm leader
    Mcp,
    #[command(name = "__sandbox", hide = true)]
    Sandbox {
        policy: PathBuf,
        #[arg(last = true)]
        cmd: Vec<String>,
    },
    #[command(name = "__fake-agent", hide = true)]
    Fake { script: PathBuf },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    // These run inside an agent's process tree and must stay free of threads and side effects.
    match &cli.cmd {
        Some(Cmd::Sandbox { policy, cmd }) => return sandbox::exec(policy, cmd),
        Some(Cmd::Fake { script }) => return fake::run(script),
        _ => {}
    }
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_env("ROLICA_LOG").unwrap_or_else(|_| "rolica=info".into()))
        .with_writer(std::io::stderr)
        .with_ansi(std::io::stderr().is_terminal())
        .init();
    let paths = Paths::resolve()?;
    match cli.cmd.unwrap_or(Cmd::Up { no_open: false }) {
        Cmd::Up { no_open } => up(&paths, no_open).inspect_err(|e| {
            // Started from the application menu there is no terminal to show this in.
            if !std::io::stderr().is_terminal() {
                let _ = std::process::Command::new("notify-send").args(["-u", "critical", "-a", "Rolica", "Rolica"]).arg(format!("{e:#}")).status();
            }
        }),
        Cmd::Serve => {
            few_heaps();
            serve(paths.clone()).map_err(|e| match db::is_damage(&e) {
                true if paths.backup().exists() => e.context("tệp dữ liệu bị hỏng; chạy `rolica restore` để dùng bản sao lưu gần nhất"),
                true => e.context(format!("tệp dữ liệu bị hỏng và chưa có bản sao lưu; đổi tên {} để bắt đầu lại từ đầu", paths.db().display())),
                false => e,
            })
        }
        Cmd::Restore => restore(&paths),
        Cmd::Stop => match Client::connect(&paths) {
            Some(c) => {
                c.post("/api/shutdown", json!({}))?;
                for _ in 0..150 {
                    if Client::connect(&paths).is_none() {
                        println!("Đã dừng.");
                        return Ok(());
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                bail!("Rolica chưa dừng hẳn, hãy thử lại")
            }
            None => {
                println!("Rolica không chạy.");
                Ok(())
            }
        },
        Cmd::Status => status(&paths),
        Cmd::Add { path } => {
            let p = Client::ensure(&paths)?.post("/api/projects", json!({"path":path.canonicalize()?}))?;
            println!("Đã thêm {} ({}).", p["name"].as_str().unwrap_or(""), p["path"].as_str().unwrap_or(""));
            Ok(())
        }
        Cmd::Doctor => doctor(&paths),
        Cmd::Install => install(&paths),
        Cmd::Login { cli } => login(&paths, &cli),
        Cmd::Mcp => bridge(&paths),
        Cmd::Sandbox { .. } | Cmd::Fake { .. } => unreachable!(),
    }
}

fn restore(paths: &Paths) -> Result<()> {
    let lock = std::fs::File::create(paths.data.join("lock"))?;
    if lock.try_lock().is_err() {
        bail!("Rolica đang chạy; hãy chạy `rolica stop` trước");
    }
    let from = paths.backup();
    let made = from.metadata().and_then(|m| m.modified()).context("chưa có bản sao lưu nào")?;
    db::check(&from).context("bản sao lưu cũng bị hỏng")?;
    let aside = format!("rolica.db.cu-{}", std::time::UNIX_EPOCH.elapsed()?.as_secs());
    for end in ["", "-wal", "-shm"] {
        let old = paths.data.join(format!("rolica.db{end}"));
        if old.exists() {
            std::fs::rename(&old, paths.data.join(format!("{aside}{end}")))?;
        }
    }
    std::fs::copy(&from, paths.db())?;
    let minutes = made.elapsed().unwrap_or_default().as_secs() / 60;
    let age = if minutes < 120 { format!("{minutes} phút") } else { format!("{} giờ", minutes / 60) };
    println!("Đã lấy lại dữ liệu sao lưu cách đây {age}. Tệp trước đó được giữ ở {}.", paths.data.join(aside).display());
    Ok(())
}

/// By default glibc keeps a separate heap for almost every thread, which doubles the memory of a
/// server that runs for days. Must be called before other threads start.
fn few_heaps() {
    #[cfg(target_env = "gnu")]
    // SAFETY: only sets a limit of the allocator, while this is the only thread.
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, 2);
    }
}

#[tokio::main]
async fn serve(paths: Paths) -> Result<()> {
    let cfg = Config::load(&paths)?;
    // The bound port is the lock: a second server cannot start on the same data.
    let lock = std::fs::File::create(paths.data.join("lock"))?;
    if lock.try_lock().is_err() {
        bail!("Rolica đang chạy rồi");
    }
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", cfg.port))
        .await
        .with_context(|| format!("cổng {} đang bận; đổi `port` trong config.toml", cfg.port))?;
    let url = format!("http://127.0.0.1:{}", listener.local_addr()?.port());
    let e = engine::Engine::new(cfg, paths.clone(), url.clone())?;
    if e.db.list::<model::HarnessState>("", "")?.is_empty() {
        e.probe_all().await;
    }
    e.start()?;
    config::write_private(&paths.daemon_file(), json!({"url":url,"pid":std::process::id()}).to_string().as_bytes())?;
    tracing::info!("Rolica {} at {url}", env!("CARGO_PKG_VERSION"));
    let stop = e.clone();
    let signals = async move {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).expect("signal handler");
        tokio::select! { _ = tokio::signal::ctrl_c() => {}, _ = term.recv() => {} }
        stop.shutdown().await;
        std::process::exit(0);
    };
    tokio::spawn(signals);
    axum::serve(listener, api::router(e)).await?;
    drop(lock);
    Ok(())
}

/// The daemon as seen from the command line.
struct Client {
    url: String,
    token: String,
    leader: String,
}

impl Client {
    fn agent(timeout: u64) -> ureq::Agent {
        ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(timeout))).http_status_as_error(false).proxy(None).build().into()
    }
    fn connect(paths: &Paths) -> Option<Client> {
        let d: Value = serde_json::from_slice(&std::fs::read(paths.daemon_file()).ok()?).ok()?;
        let url = d["url"].as_str()?.to_string();
        let h: Value = Self::agent(3).get(format!("{url}/api/health")).call().ok()?.body_mut().read_json().ok()?;
        (h["app"] == "rolica").then_some(())?;
        let read = |n: &str| std::fs::read_to_string(paths.token(n)).ok().map(|s| s.trim().to_string());
        Some(Client { url, token: read("user")?, leader: read("leader")? })
    }
    fn ensure(paths: &Paths) -> Result<Client> {
        if let Some(c) = Self::connect(paths) {
            return Ok(c);
        }
        use std::os::unix::process::CommandExt;
        let log_path = paths.data.join("rolica.log");
        if log_path.metadata().is_ok_and(|m| m.len() > 5_000_000) {
            let _ = std::fs::rename(&log_path, paths.data.join("rolica.old.log"));
        }
        let log = std::fs::OpenOptions::new().create(true).append(true).open(&log_path)?;
        let before = log.metadata()?.len() as usize;
        let mut child = std::process::Command::new(sandbox::self_exe()?)
            .arg("serve")
            .current_dir(&paths.home)
            .env("PATH", shell_path())
            .stdin(std::process::Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log)
            .process_group(0)
            .spawn()?;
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
    fn post(&self, path: &str, body: Value) -> Result<Value> {
        let mut r = Self::agent(60).post(format!("{}{path}", self.url)).header("authorization", format!("Bearer {}", self.token)).send_json(&body)?;
        let v: Value = r.body_mut().read_json()?;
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

/// A desktop launcher starts programs without the PATH that the user's shell
/// sets up, and then the CLIs cannot be found. Ask the shell once.
fn shell_path() -> String {
    let have = std::env::var("PATH").unwrap_or_default();
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
    let mut dirs: Vec<String> = have.split(':').filter(|d| !d.is_empty()).map(String::from).collect();
    let child = std::process::Command::new(shell)
        .args(["-lic", "printf '\\n__PATH__%s\\n' \"$PATH\""])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn();
    if let Ok(mut c) = child {
        for _ in 0..40 {
            if !matches!(c.try_wait(), Ok(None)) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = c.kill();
        let mut text = String::new();
        if let Some(mut o) = c.stdout.take() {
            let _ = std::io::Read::read_to_string(&mut o, &mut text);
        }
        let _ = c.wait();
        let found = text.lines().find_map(|l| l.strip_prefix("__PATH__")).unwrap_or("").to_string();
        for d in found.split(':').filter(|d| !d.is_empty()) {
            if !dirs.iter().any(|x| x == d) {
                dirs.push(d.into());
            }
        }
    }
    dirs.join(":")
}

/// Put the binary and a launcher where the desktop finds them.
fn install(paths: &Paths) -> Result<()> {
    let bin = paths.home.join(".local/bin");
    let apps = paths.home.join(".local/share/applications");
    let icons = paths.home.join(".local/share/icons/hicolor/scalable/apps");
    for d in [&bin, &apps, &icons] {
        std::fs::create_dir_all(d)?;
    }
    let (from, to) = (sandbox::self_exe()?, bin.join("rolica"));
    if from.canonicalize().ok() != to.canonicalize().ok() || !to.exists() {
        // Written beside it and renamed, because a running binary cannot be overwritten.
        let tmp = bin.join(".rolica.new");
        std::fs::copy(&from, &tmp)?;
        std::fs::rename(&tmp, &to)?;
    }
    std::fs::write(icons.join("rolica.svg"), include_str!("../ui/public/icon.svg"))?;
    std::fs::write(
        apps.join("rolica.desktop"),
        format!(
            "[Desktop Entry]\nType=Application\nName=Rolica\nComment=Điều phối nhiều agent lập trình\nExec={}\nIcon=rolica\nCategories=Development;\nTerminal=false\n",
            to.display()
        ),
    )?;
    println!("Đã cài {} và thêm Rolica vào menu ứng dụng.", to.display());
    if Client::connect(paths).is_some() {
        println!("Rolica đang chạy bản cũ; chạy `rolica stop` rồi `rolica` để dùng bản mới.");
    }
    Ok(())
}

fn up(paths: &Paths, no_open: bool) -> Result<()> {
    let c = Client::ensure(paths)?;
    let link = c.post("/api/ticket", json!({}))?;
    let url = link["url"].as_str().context("no link")?;
    if no_open {
        println!("{url}");
        return Ok(());
    }
    // An app window has no tabs or address bar; any default browser works too.
    for b in ["google-chrome", "google-chrome-stable", "chromium", "chromium-browser", "microsoft-edge", "brave-browser"] {
        if quiet(b, &[&format!("--app={url}")]).is_ok() {
            println!("Rolica đang chạy tại http://{}:{}", api::HOST, c.url.rsplit(':').next().unwrap_or(""));
            return Ok(());
        }
    }
    if quiet("xdg-open", &[url]).is_err() {
        println!("Mở liên kết này trong trình duyệt:\n{url}");
    }
    Ok(())
}

fn quiet(cmd: &str, args: &[&str]) -> std::io::Result<()> {
    use std::{os::unix::process::CommandExt, process::Stdio};
    std::process::Command::new(cmd).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0).spawn().map(|_| ())
}

fn status(paths: &Paths) -> Result<()> {
    let Some(c) = Client::connect(paths) else {
        println!("Rolica không chạy.");
        return Ok(());
    };
    let s = c.state()?;
    let arr = |k: &str| s[k].as_array().cloned().unwrap_or_default();
    println!("Rolica {} tại {}", s["version"].as_str().unwrap_or(""), c.url);
    for p in arr("project") {
        println!("\n{}  {}", p["name"].as_str().unwrap_or(""), p["path"].as_str().unwrap_or(""));
        for m in
            arr("mission").iter().filter(|m| m["project"] == p["id"] && !matches!(m["status"].as_str(), Some("merged" | "rejected" | "cancelled")))
        {
            let t: Vec<_> = arr("task").into_iter().filter(|t| t["mission"] == m["id"]).collect();
            println!(
                "  {} [{}] {}/{} việc xong",
                m["title"].as_str().unwrap_or(""),
                m["status"].as_str().unwrap_or(""),
                t.iter().filter(|t| t["status"] == "done").count(),
                t.len()
            );
        }
    }
    println!();
    harness_lines(&arr("harness"));
    Ok(())
}

fn harness_lines(v: &[Value]) {
    for h in v {
        let q: Vec<String> = h["windows"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|w| format!("{} {:.0}%", w["name"].as_str().unwrap_or(""), w["used_percent"].as_f64().unwrap_or(0.0)))
            .collect();
        println!(
            "{:<9} {:<9} {:<10} {}",
            h["name"].as_str().unwrap_or(""),
            h["status"].as_str().unwrap_or(""),
            h["version"].as_str().unwrap_or(""),
            q.join(", ")
        );
    }
}

#[tokio::main]
async fn doctor(paths: &Paths) -> Result<()> {
    let cfg = Config::load(paths)?;
    let mark = |ok: bool| if ok { "✓" } else { "✗" };
    let git = std::process::Command::new("git").arg("--version").output();
    println!(
        "{} git: {}",
        mark(git.is_ok()),
        git.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_else(|_| "chưa cài".into())
    );
    println!(
        "{} sandbox Landlock: {}",
        mark(sandbox::supported()),
        if sandbox::supported() {
            "kernel hỗ trợ"
        } else {
            "kernel không hỗ trợ; agent sẽ không chạy trừ khi đặt allow_unsandboxed = true"
        }
    );
    println!("  cấu hình: {}\n  dữ liệu:  {}\n", paths.config.display(), paths.data.display());
    let e = engine::Engine::new(cfg, paths.clone(), String::new())?;
    e.probe_all().await;
    let mut found = e.db.list::<model::HarnessState>("", "")?;
    found.sort_by(|a, b| a.name.cmp(&b.name));
    for h in found {
        println!(
            "{} {:<9} {}",
            mark(h.installed && h.status != "login"),
            h.name,
            if h.status == "login" {
                format!("{}  chưa đăng nhập, chạy `{}`", h.version, h.login)
            } else if h.installed {
                format!("{}  (quyền tối đa: {})", h.version, mission::word(&h.max_access))
            } else if h.status == "disabled" {
                "đang tắt trong cấu hình".into()
            } else if h.install.is_empty() {
                "chưa cài".into()
            } else {
                format!("chưa cài; cài bằng `{}` rồi đăng nhập bằng `rolica login {}`", h.install, h.name)
            }
        );
    }
    let (roles, errors) = e.roles.all();
    println!("\n{} {} vai trò", mark(errors.is_empty()), roles.len());
    for x in errors {
        println!("  {x}");
    }
    println!("\nCopilot và OpenCode không có lệnh kiểm tra đăng nhập; Rolica chỉ biết khi chạy lần đầu.");
    Ok(())
}

/// Run the CLI's own sign-in, confined like an agent. Where the keyring is out of
/// reach the CLI keeps its login in its own folder, and agents can use it there.
fn login(paths: &Paths, cli: &str) -> Result<()> {
    let e = engine::Engine::new(Config::load(paths)?, paths.clone(), String::new())?;
    let Some(h) = e.cfg.harness.get(cli).filter(|h| !h.login_args.is_empty()) else {
        bail!("không có CLI tên {cli}; chọn: {}", e.cfg.harness.keys().cloned().collect::<Vec<_>>().join(", "));
    };
    if tokio::runtime::Runtime::new()?.block_on(engine::version(&h.command)).is_none() {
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
        c.post(&format!("/api/harness/{cli}/retry"), json!({}))?;
    }
    println!("\nXong. Rolica dùng được {cli}.");
    Ok(())
}

/// stdio MCP for a Claude Code session of the user's own.
fn bridge(paths: &Paths) -> Result<()> {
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
