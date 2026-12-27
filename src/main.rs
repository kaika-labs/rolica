//! Rolica: one leader, many agents, any project.
#[macro_use]
mod lang;
mod actions;
mod api;
mod change;
mod chats;
mod checks;
mod choose;
mod clis;
mod config;
mod context;
mod db;
mod engine;
mod fake;
mod fetch;
mod fonts;
mod gate;
mod git;
mod harness;
mod hooks;
mod install;
mod integrate;
mod launch;
mod leader;
mod learn;
mod logins;
mod mcp;
mod mission;
mod model;
mod models;
mod oauth;
mod official;
mod os;
mod plain;
mod prompts;
mod remove;
mod roles;
mod sandbox;
mod setup;
mod shells;
mod store;
mod team;
mod terminal;
mod translate;
mod update;
mod vault;

use anyhow::{Context, Result, bail};
use clap::{FromArgMatches, Parser, Subcommand};
use config::{Config, Paths};
use serde_json::json;
use std::{io::IsTerminal, path::PathBuf};

#[derive(Parser)]
#[command(
    name = "rolica",
    version,
    about = tr!("A team of AI agents working on your computer"),
    after_help = tr!("Open the window: rolica\nInstall everything you need: rolica setup\nTalk right here: rolica chat")
)]
struct Cli {
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    #[command(about = tr!("Start in the background, if it is not running, and open the window"))]
    Up {
        #[arg(long, help = tr!("Only print the sign-in link, open no browser"))]
        no_open: bool,
    },
    #[command(about = tr!("Put Rolica on this computer: the command `rolica` and an icon in the list of apps"))]
    Install,
    #[command(about = tr!("Run the server in this window"))]
    Serve,
    #[command(about = tr!("Stop the server in the background"))]
    Stop,
    #[command(about = tr!("State of the server, the missions and the CLIs"))]
    Status,
    #[command(about = tr!("Check this computer: Git, safety limits, CLIs, roles, store"))]
    Doctor,
    #[command(about = tr!("Bring the data back from the latest backup; the present file is kept"))]
    Restore {
        #[arg(help = tr!("One that was made before a change of the version; its name is in the list"))]
        backup: Option<String>,
        #[arg(long, help = tr!("List the backups that were made before a change of the version"))]
        list: bool,
        #[arg(long, requires = "backup", help = tr!("Bring back the program of that time as well"))]
        program: bool,
    },
    #[command(about = tr!("Sign in to a CLI with its own command, where its agents will find the login"))]
    Login {
        #[arg(help = tr!("Name of the CLI"))]
        cli: String,
        #[arg(help = tr!("Which way to sign in, where there are several"))]
        way: Option<String>,
    },
    #[command(about = tr!("Print the completions for a shell: bash, zsh, fish, nushell, powershell or elvish"))]
    Completions {
        #[arg(help = tr!("Name of the shell"))]
        shell: String,
    },
    #[command(about = tr!("MCP bridge, so that your own Claude Code can lead"))]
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
    FakeServer {
        #[arg(long)]
        needs: Option<String>,
    },
    #[command(name = "__fake-agent", hide = true)]
    Fake { script: PathBuf },
}

fn main() -> std::process::ExitCode {
    let Err(e) = start() else { return std::process::ExitCode::SUCCESS };
    if std::env::args().nth(1).as_deref() == Some("serve") {
        // Its reader, `Client::ensure`, says it in the user's language.
        eprintln!("Error: {e:#}");
    } else {
        eprintln!("{}", lang::local(&tr!("Error: {0}", format!("{e:#}"))));
    }
    std::process::ExitCode::FAILURE
}

fn start() -> Result<()> {
    // `rolica … | head` closes the pipe when it has seen enough. That is no crash.
    let report = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |p| {
        if p.payload().downcast_ref::<String>().is_some_and(|m| m.starts_with("failed printing to std")) {
            std::process::exit(0);
        }
        report(p)
    }));
    lang::set(&config::language());
    if std::env::args().nth(1).as_deref() != Some("serve") {
        lang::for_console();
    }
    let all = match terminal::whole_command().try_get_matches_from(terminal::spoken(std::env::args_os().collect())) {
        Ok(m) => m,
        Err(e) if !e.use_stderr() || e.kind() == clap::error::ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand => e.exit(),
        Err(e) => {
            eprintln!("{}\n{}", terminal::wrong(&e), lang::local(tr!("To see what is possible, add --help.")));
            std::process::exit(2);
        }
    };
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
        Some(Cmd::FakeServer { needs }) => return fake::serve(needs.clone()),
        _ => {}
    }
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_env("ROLICA_LOG").unwrap_or_else(|_| "rolica=info".into()))
        .with_writer(|| lang::Plain(std::io::stderr()))
        .with_ansi(std::io::stderr().is_terminal())
        .init();
    let paths = Paths::resolve()?;
    match cli.cmd.unwrap_or(Cmd::Up { no_open: false }) {
        Cmd::Up { no_open } => terminal::up(&paths, no_open).inspect_err(|e| {
            // Started from the application menu there is no terminal to show this in.
            if !std::io::stderr().is_terminal() {
                os::notify("Rolica", &lang::local(&format!("{e:#}")));
            }
        }),
        Cmd::Serve => {
            os::few_heaps();
            serve(paths.clone()).map_err(|e| match db::is_damage(&e) {
                true if paths.backup().exists() => e.context(tr!("the data file is damaged; run `rolica restore` to use the latest backup")),
                true => e.context(tr!("the data file is damaged and there is no backup yet; rename {0} to start afresh", paths.db().display())),
                false => e,
            })
        }
        Cmd::Install => {
            let to = change::install(&paths)?;
            say!("Rolica is now in {0}", to.display());
            if os::which("rolica", &std::env::var("PATH").unwrap_or_default()).is_none() {
                say!(
                    "Open Rolica from your list of apps. To use the command `rolica`, open a new terminal window or add {0} to PATH.",
                    to.parent().unwrap_or(&to).display()
                );
            }
            Ok(())
        }
        Cmd::Restore { list: true, .. } => {
            let all = change::list(&paths);
            for b in &all {
                println!(
                    "{}  Rolica {}  {}  {} MB",
                    b["id"].as_str().unwrap_or(""),
                    b["version"].as_str().unwrap_or(""),
                    change::day(&b["at"]),
                    b["bytes"].as_u64().unwrap_or(0) >> 20
                );
            }
            if all.is_empty() {
                say!("(empty)");
            }
            Ok(())
        }
        Cmd::Restore { backup: Some(id), program, .. } => change::restore(&paths, &id, program),
        Cmd::Restore { .. } => restore(&paths),
        Cmd::Stop => terminal::stop(&paths),
        Cmd::Status => terminal::status(&paths),
        Cmd::Doctor => terminal::doctor(&paths),
        Cmd::Login { cli, way } => terminal::login(&paths, &cli, way.as_deref().unwrap_or("")),
        Cmd::Completions { shell } => Ok(std::io::Write::write_all(&mut std::io::stdout(), &shells::completions(&shell)?)?),
        Cmd::Mcp => terminal::bridge(&paths),
        Cmd::Sandbox { .. } | Cmd::Probe { .. } | Cmd::Hook { .. } | Cmd::Fake { .. } | Cmd::FakeServer { .. } => unreachable!(),
    }
}

fn restore(paths: &Paths) -> Result<()> {
    change::settle(paths)?;
    let lock = std::fs::File::create(paths.data.join("lock"))?;
    if lock.try_lock().is_err() {
        bail!(tr!("Rolica is running; run `rolica stop` first"));
    }
    let from = paths.backup();
    let made = from.metadata().and_then(|m| m.modified()).context(tr!("there is no backup yet"))?;
    db::check(&from).context(tr!("the backup is damaged too"))?;
    let aside = format!("rolica.db.old-{}", std::time::UNIX_EPOCH.elapsed()?.as_secs());
    for end in ["", "-wal", "-shm"] {
        let old = paths.data.join(format!("rolica.db{end}"));
        if old.exists() {
            std::fs::rename(&old, paths.data.join(format!("{aside}{end}")))?;
        }
    }
    std::fs::copy(&from, paths.db())?;
    let minutes = made.elapsed().unwrap_or_default().as_secs() / 60;
    let age = if minutes < 120 { tr!("{0} {0:minute|minutes}", minutes) } else { tr!("{0} {0:hour|hours}", minutes / 60) };
    say!("The data is back as it was {0} ago. The file from before is kept in {1}.", age, paths.data.join(aside).display());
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
    lang::set(&cfg.language);
    // The bound port is the lock: a second server cannot start on the same data.
    let lock = std::fs::File::create(paths.data.join("lock"))?;
    if lock.try_lock().is_err() {
        bail!(tr!("Rolica is running already"));
    }
    change::may_serve(&paths)?;
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", cfg.port))
        .await
        .with_context(|| tr!("port {0} is taken; change `port` in config.toml", cfg.port))?;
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
    // A window that is open already asks then how it ended.
    let here = e.clone();
    change::proven(paths.clone(), move || here.db.publish(serde_json::json!({"type":"update"})));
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
