use super::{NAME, TAG, quiet};
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs::File,
    os::unix::{fs::OpenOptionsExt, fs::PermissionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

pub fn private_dir(p: &Path) -> Result<()> {
    Ok(std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o700))?)
}

pub fn create_private(p: &Path) -> Result<File> {
    Ok(File::options().create_new(true).write(true).mode(0o600).open(p)?)
}

pub fn make_executable(p: &Path) -> Result<()> {
    Ok(std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755))?)
}

pub(super) fn runnable(p: &Path) -> Option<PathBuf> {
    p.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).then(|| p.into())
}

pub fn free_mb(path: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `path` ends with a NUL and `s` outlives the call.
    let ok = unsafe { libc::statvfs(path.as_ptr(), &mut s) } == 0;
    #[allow(clippy::unnecessary_cast)] // the types differ between systems
    ok.then(|| (s.f_bavail as u64).saturating_mul(s.f_frsize as u64) >> 20)
}

/// When a process began, to tell it from a later one with the same id.
#[cfg(target_os = "linux")]
pub fn process_start(pid: u32) -> Option<u64> {
    let s = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    s.rsplit_once(')')?.1.split_whitespace().nth(19)?.parse().ok()
}
#[cfg(not(target_os = "linux"))]
pub fn process_start(pid: u32) -> Option<u64> {
    let o = Command::new("ps").args(["-o", "lstart=", "-p", &pid.to_string()]).output().ok()?;
    let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
    if s.is_empty() {
        return None;
    }
    use sha2::{Digest, Sha256};
    Some(u64::from_be_bytes(Sha256::digest(s.as_bytes())[..8].try_into().ok()?))
}

/// Let a child lead a process group of its own.
pub fn own_group(c: &mut tokio::process::Command) {
    c.process_group(0);
}
/// Only Windows opens a console for each program.
pub fn no_window(_: &mut tokio::process::Command) {}
pub fn no_window_std(_: &mut Command) {}
/// Whether macOS has the package that holds Git.
pub fn has_developer_tools() -> bool {
    Command::new("xcode-select").arg("-p").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

pub fn detach(c: &mut Command) {
    c.process_group(0);
}

/// End the process group that `pid` leads: politely, or at once.
pub fn end_group(pid: u32, now: bool) {
    if pid > 1 {
        // SAFETY: plain syscall; the group was created for this child.
        unsafe { libc::kill(-(pid as i32), if now { libc::SIGKILL } else { libc::SIGTERM }) };
    }
}

/// Kill what a run left behind: servers it started in the background, for example.
/// Also matches tags that extend `run`, such as those of its checks.
pub fn kill_tagged(run: &str) {
    if run.is_empty() {
        return;
    }
    for pid in tagged(&format!("{TAG}={run}")) {
        if pid != std::process::id() as i32 {
            // SAFETY: plain syscall on a process that carries this run's mark.
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
    }
}

#[cfg(target_os = "linux")]
fn tagged(want: &str) -> Vec<i32> {
    let pids = std::fs::read_dir("/proc").into_iter().flatten().flatten();
    pids.filter_map(|e| {
        let pid = e.file_name().to_str()?.parse::<i32>().ok()?;
        let env = std::fs::read(e.path().join("environ")).ok()?;
        env.split(|b| *b == 0).any(|v| v.starts_with(want.as_bytes())).then_some(pid)
    })
    .collect()
}
#[cfg(not(target_os = "linux"))]
fn tagged(want: &str) -> Vec<i32> {
    let Ok(o) = Command::new("ps").args(["-axwwE", "-o", "pid=,command="]).output() else { return vec![] };
    let want = format!(" {want}");
    String::from_utf8_lossy(&o.stdout).lines().filter(|l| l.contains(&want)).filter_map(|l| l.split_whitespace().next()?.parse().ok()).collect()
}

/// Program and arguments that run a line of shell script, with its errors among its output.
pub fn shell(script: &str) -> (&'static str, Vec<String>) {
    ("sh", vec!["-c".into(), format!("exec 2>&1; {script}")])
}
/// The same with output and errors apart.
pub fn script(line: &str) -> (&'static str, Vec<String>) {
    ("sh", vec!["-c".into(), line.into()])
}

/// A line to run right here.
pub fn line(line: &str) -> tokio::process::Command {
    let mut c = tokio::process::Command::new("sh");
    c.arg("-c").arg(line);
    c
}

pub fn link_dir(src: &Path, dst: &Path) -> Result<()> {
    Ok(std::os::unix::fs::symlink(src, dst)?)
}
/// Make a program available under another path.
pub fn link_program(src: &Path, dst: &Path) -> Result<()> {
    let _ = std::fs::remove_file(dst);
    Ok(std::os::unix::fs::symlink(src, dst)?)
}

pub async fn asked_to_stop() {
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).expect("signal handler");
    tokio::select! { _ = tokio::signal::ctrl_c() => {}, _ = term.recv() => {} }
}

/// By default glibc keeps a separate heap for almost every thread, which doubles the memory of a
/// server that runs for days. Must be called before other threads start.
pub fn few_heaps() {
    #[cfg(target_env = "gnu")]
    // SAFETY: only sets a limit of the allocator, while this is the only thread.
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, 2);
    }
}

/// A desktop launcher starts programs without the PATH that the user's shell
/// sets up, and then the CLIs cannot be found. Ask the shell once.
pub fn login_path() -> String {
    let have = std::env::var("PATH").unwrap_or_default();
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
    let mut dirs: Vec<String> = have.split(':').filter(|d| !d.is_empty()).map(String::from).collect();
    let child = Command::new(shell)
        .args(["-lic", "printf '\\n__PATH__%s\\n' \"$PATH\""])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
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

pub fn notify(title: &str, text: &str) {
    let _ = match NAME {
        "macOS" => {
            let q = |s: &str| s.replace(['\\', '"'], " ");
            quiet("osascript", &["-e", &format!("display notification \"{}\" with title \"{}\"", q(text), q(title))])
        }
        _ => quiet("notify-send", &["-a", "Rolica", title, text]),
    };
}

/// Show a page, in a window of its own where a browser offers that.
pub fn open_page(url: &str) -> Result<()> {
    if NAME == "macOS" {
        for b in ["Google Chrome", "Microsoft Edge", "Brave Browser", "Chromium"] {
            if Path::new(&format!("/Applications/{b}.app")).exists() {
                return Ok(quiet("open", &["-na", b, "--args", &format!("--app={url}")])?);
            }
        }
        return Ok(quiet("open", &[url])?);
    }
    for b in ["google-chrome", "google-chrome-stable", "chromium", "chromium-browser", "microsoft-edge", "brave-browser"] {
        if quiet(b, &[&format!("--app={url}")]).is_ok() {
            return Ok(());
        }
    }
    Ok(quiet("xdg-open", &[url])?)
}

/// Show a file or folder in the program the user has for it.
pub fn open_path(p: &Path) -> Result<()> {
    Ok(quiet(if NAME == "macOS" { "open" } else { "xdg-open" }, &[&p.to_string_lossy()])?)
}

/// Run a command in a terminal window that the user can see and type in.
pub fn open_terminal(exe: &Path, args: &[&str], title: &str) -> Result<()> {
    let q = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
    let line = std::iter::once(q(&exe.to_string_lossy())).chain(args.iter().map(|a| q(a))).collect::<Vec<_>>().join(" ");
    let script = format!("printf '\\033]0;{title}\\007'; {line}; printf '\\nCó thể đóng cửa sổ này. Nhấn Enter để đóng.'; read _");
    if NAME == "macOS" {
        let esc = script.replace('\\', "\\\\").replace('"', "\\\"");
        return Ok(quiet(
            "osascript",
            &["-e", &format!("tell application \"Terminal\" to do script \"{esc}\""), "-e", "tell application \"Terminal\" to activate"],
        )?);
    }
    // Without a screen, as over SSH, a window would be promised that never comes.
    ensure!(["DISPLAY", "WAYLAND_DISPLAY"].iter().any(|v| std::env::var_os(v).is_some()), "máy này không có màn hình để mở cửa sổ");
    let path = std::env::var("PATH").unwrap_or_default();
    // Each has its own way to be told what to run.
    for (term, before) in [
        ("gnome-terminal", &["--"][..]),
        ("ptyxis", &["--"]),
        ("kgx", &["--"]),
        ("konsole", &["-e"]),
        ("xfce4-terminal", &["-x"]),
        ("mate-terminal", &["-x"]),
        ("tilix", &["-e"]),
        ("alacritty", &["-e"]),
        ("kitty", &[]),
        ("wezterm", &["start", "--"]),
        ("foot", &[]),
        ("x-terminal-emulator", &["-e"]),
        ("xterm", &["-e"]),
    ] {
        if super::which(term, &path).is_some() {
            let args: Vec<&str> = before.iter().copied().chain(["sh", "-c", &script]).collect();
            return Ok(quiet(term, &args)?);
        }
    }
    bail!("không tìm thấy cửa sổ dòng lệnh nào trên máy")
}

/// Put the binary and a launcher where the desktop finds them. Returns where the binary is.
pub fn install_app(home: &Path, exe: &Path, icon: &str, about: &str) -> Result<PathBuf> {
    let bin = home.join(".local/bin");
    std::fs::create_dir_all(&bin)?;
    let to = bin.join("rolica");
    if exe.canonicalize().ok() != to.canonicalize().ok() || !to.exists() {
        // Written beside it and renamed, because a running binary cannot be overwritten.
        let tmp = bin.join(".rolica.new");
        std::fs::copy(exe, &tmp).with_context(|| format!("copy {}", exe.display()))?;
        make_executable(&tmp)?;
        std::fs::rename(&tmp, &to)?;
    }
    if NAME == "macOS" {
        let app = home.join("Applications/Rolica.app/Contents");
        std::fs::create_dir_all(app.join("MacOS"))?;
        std::fs::write(
            app.join("Info.plist"),
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict><key>CFBundleName</key><string>Rolica</string><key>CFBundleIdentifier</key><string>app.rolica</string><key>CFBundleExecutable</key><string>rolica</string><key>CFBundlePackageType</key><string>APPL</string><key>LSUIElement</key><true/></dict></plist>\n",
        )?;
        let start = app.join("MacOS/rolica");
        std::fs::write(&start, format!("#!/bin/sh\nexec '{}' up\n", to.display()))?;
        make_executable(&start)?;
        return Ok(to);
    }
    let (apps, icons) = (home.join(".local/share/applications"), home.join(".local/share/icons/hicolor/scalable/apps"));
    std::fs::create_dir_all(&apps)?;
    std::fs::create_dir_all(&icons)?;
    std::fs::write(icons.join("rolica.svg"), icon)?;
    let entry = format!(
        "[Desktop Entry]\nType=Application\nName=Rolica\nComment={about}\nExec=\"{}\"\nIcon=rolica\nCategories=Office;Utility;Development;\nTerminal=false\n",
        to.display()
    );
    std::fs::write(apps.join("rolica.desktop"), entry)?;
    Ok(to)
}
