//! Rolica: one leader, many agents, any project.
mod actions;
mod api;
mod checks;
mod clis;
mod config;
mod context;
mod db;
mod engine;
mod fake;
mod fetch;
mod gate;
mod git;
mod harness;
mod hooks;
mod integrate;
mod launch;
mod leader;
mod learn;
mod mcp;
mod mission;
mod model;
mod oauth;
mod official;
mod os;
mod plain;
mod prompts;
mod roles;
mod sandbox;
mod setup;
mod store;
mod team;
mod terminal;

use anyhow::{Context, Result, bail};
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use config::{Config, Paths};
use serde_json::json;
use std::{io::IsTerminal, path::PathBuf};

#[derive(Parser)]
#[command(
    name = "rolica",
    version,
    about = "Đội AI làm việc trên máy của bạn",
    after_help = "Mở giao diện: rolica\nCài mọi thứ cần thiết: rolica setup\nTrò chuyện ngay ở đây: rolica chat"
)]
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
    /// Đưa Rolica vào máy: lệnh `rolica` và biểu tượng trong danh sách ứng dụng
    Install,
    /// Chạy máy chủ ở cửa sổ này
    Serve,
    /// Dừng máy chủ nền
    Stop,
    /// Tình trạng máy chủ, nhiệm vụ và CLI
    Status,
    /// Kiểm tra máy: Git, giới hạn an toàn, các CLI
    Doctor,
    /// Lấy lại dữ liệu từ bản sao lưu gần nhất (tệp hiện tại được giữ lại)
    Restore,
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
    #[command(name = "__probe", hide = true)]
    Probe { dir: PathBuf },
    #[command(name = "__hook", hide = true)]
    Hook { event: String, call: PathBuf },
    #[command(name = "__fake-server", hide = true)]
    FakeServer,
    #[command(name = "__fake-agent", hide = true)]
    Fake { script: PathBuf },
}

fn main() -> Result<()> {
    // `rolica … | head` closes the pipe when it has seen enough. That is no crash.
    let report = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |p| {
        if p.payload().downcast_ref::<String>().is_some_and(|m| m.starts_with("failed printing to std")) {
            std::process::exit(0);
        }
        report(p)
    }));
    let all = terminal::commands(Cli::command()).get_matches();
    if let Some((noun, m)) = all.subcommand()
        && let Some(call) = terminal::Call::of(noun, m)
    {
        return call.run(&Paths::resolve()?);
    }
    let cli = Cli::from_arg_matches(&all)?;
    // These run inside an agent's process tree and must stay free of threads and side effects.
    match &cli.cmd {
        Some(Cmd::Sandbox { policy, cmd }) => return sandbox::exec(policy, cmd),
        Some(Cmd::Probe { dir }) => {
            sandbox::probe(dir);
            return Ok(());
        }
        Some(Cmd::Hook { event, call }) => return hooks::forward(event, call),
        Some(Cmd::Fake { script }) => return fake::run(script),
        Some(Cmd::FakeServer) => return fake::serve(),
        _ => {}
    }
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_env("ROLICA_LOG").unwrap_or_else(|_| "rolica=info".into()))
        .with_writer(std::io::stderr)
        .with_ansi(std::io::stderr().is_terminal())
        .init();
    let paths = Paths::resolve()?;
    match cli.cmd.unwrap_or(Cmd::Up { no_open: false }) {
        Cmd::Up { no_open } => terminal::up(&paths, no_open).inspect_err(|e| {
            // Started from the application menu there is no terminal to show this in.
            if !std::io::stderr().is_terminal() {
                os::notify("Rolica", &format!("{e:#}"));
            }
        }),
        Cmd::Serve => {
            os::few_heaps();
            serve(paths.clone()).map_err(|e| match db::is_damage(&e) {
                true if paths.backup().exists() => e.context("tệp dữ liệu bị hỏng; chạy `rolica restore` để dùng bản sao lưu gần nhất"),
                true => e.context(format!("tệp dữ liệu bị hỏng và chưa có bản sao lưu; đổi tên {} để bắt đầu lại từ đầu", paths.db().display())),
                false => e,
            })
        }
        Cmd::Install => {
            // An older one that still runs would keep the page of its own version.
            if terminal::running(&paths) {
                terminal::stop(&paths)?;
            }
            let to = setup::install_self(&paths)?;
            println!("Đã đưa Rolica vào {}", to.display());
            if os::which("rolica", &std::env::var("PATH").unwrap_or_default()).is_none() {
                println!(
                    "Mở Rolica từ danh sách ứng dụng. Để gõ được lệnh `rolica`, hãy mở lại cửa sổ dòng lệnh hoặc thêm {} vào PATH.",
                    to.parent().unwrap_or(&to).display()
                );
            }
            Ok(())
        }
        Cmd::Restore => restore(&paths),
        Cmd::Stop => terminal::stop(&paths),
        Cmd::Status => terminal::status(&paths),
        Cmd::Doctor => terminal::doctor(&paths),
        Cmd::Login { cli } => terminal::login(&paths, &cli),
        Cmd::Mcp => terminal::bridge(&paths),
        Cmd::Sandbox { .. } | Cmd::Probe { .. } | Cmd::Hook { .. } | Cmd::Fake { .. } | Cmd::FakeServer => unreachable!(),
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

/// Whether the system finds this machine under a name. A slow answer is as good as none.
async fn knows(name: &str) -> bool {
    let ask = tokio::time::timeout(std::time::Duration::from_secs(1), tokio::net::lookup_host((name, 80)));
    ask.await.is_ok_and(|r| r.is_ok_and(|all| all.into_iter().all(|a| a.ip().is_loopback())))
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
    let port = listener.local_addr()?.port();
    let url = format!("http://127.0.0.1:{port}");
    let mut second = None;
    if !knows(api::NAME).await {
        second = tokio::net::TcpListener::bind(("::1", port)).await.ok();
    }
    let host = if second.is_some() { api::NUMBER } else { api::NAME };
    let e = engine::Engine::new(cfg, paths.clone(), url.clone(), host.into())?;
    git::use_program(os::which("git", &e.path()));
    // Half a download from a check that was cut short.
    let _ = std::fs::remove_dir_all(paths.data.join("check"));
    if e.db.list::<model::HarnessState>("", "")?.is_empty() {
        e.probe_all().await;
    }
    e.start()?;
    config::write_private(&paths.daemon_file(), json!({"url":url,"pid":std::process::id()}).to_string().as_bytes())?;
    tracing::info!("Rolica {} at {url}", env!("CARGO_PKG_VERSION"));
    let stop = e.clone();
    let signals = async move {
        os::asked_to_stop().await;
        stop.shutdown().await;
        std::process::exit(0);
    };
    tokio::spawn(signals);
    let app = api::router(e);
    if let Some(l) = second {
        tokio::spawn(axum::serve(l, app.clone()).into_future());
    }
    axum::serve(listener, app).await?;
    drop(lock);
    Ok(())
}
