use super::{NAME, TAG, quiet};
use crate::lang;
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
/// A folder that exists only in memory and that nobody else can open.
#[cfg(target_os = "linux")]
pub fn memory_dir() -> Option<PathBuf> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    // SAFETY: only asks who runs this.
    let me = unsafe { libc::geteuid() };
    let at = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|p| p.is_absolute());
    let places = [at.map(|p| p.join("rolica")), Some(format!("/run/user/{me}/rolica").into()), Some(format!("/dev/shm/rolica-{me}").into())];
    places.into_iter().flatten().find(|p| {
        let _ = std::fs::DirBuilder::new().mode(0o700).create(p);
        // Somebody else may have made one by that name.
        std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir() && m.uid() == me && m.mode() & 0o077 == 0) && in_memory(p)
    })
}
#[cfg(target_os = "linux")]
fn in_memory(p: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(p) = std::ffi::CString::new(p.as_os_str().as_bytes()) else { return false };
    // SAFETY: the path ends with a zero and the answer is only read after success.
    unsafe {
        let mut s: libc::statfs = std::mem::zeroed();
        libc::statfs(p.as_ptr(), &mut s) == 0 && s.f_type as i64 == 0x0102_1994
    }
}
#[cfg(not(target_os = "linux"))]
pub fn memory_dir() -> Option<PathBuf> {
    None
}

/// Allowed to do everything, as in a container.
pub fn is_admin() -> bool {
    // SAFETY: only asks who runs this.
    unsafe { libc::geteuid() == 0 }
}

/// Whether a browser that is started now would be seen by the user.
pub fn has_screen() -> bool {
    let set = |v: &str| std::env::var_os(v).is_some_and(|v| !v.is_empty());
    if cfg!(target_os = "macos") { !set("SSH_CONNECTION") } else { set("DISPLAY") || set("WAYLAND_DISPLAY") }
}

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

/// Folders where programs are often installed, in case the shell does not tell.
const USUAL: [&str; 14] = [
    "~/.local/bin",
    "/opt/homebrew/bin",
    "/usr/local/bin",
    "/usr/bin",
    "/bin",
    "/snap/bin",
    "/home/linuxbrew/.linuxbrew/bin",
    "~/.nix-profile/bin",
    "/run/current-system/sw/bin",
    "~/.local/share/mise/shims",
    "~/.asdf/shims",
    "~/.volta/bin",
    "~/.bun/bin",
    "~/.npm-global/bin",
];

/// A desktop launcher starts programs without the PATH that the user's shell
/// sets up, and then the CLIs cannot be found. Ask the shell once, whichever it is.
pub fn login_path(home: &Path) -> String {
    let have = std::env::var("PATH").unwrap_or_default();
    let shell = std::env::var("SHELL").ok().filter(|s| runnable(Path::new(s)).is_some()).unwrap_or_else(|| "/bin/sh".into());
    let mut dirs: Vec<String> = have.split(':').filter(|d| !d.is_empty()).map(String::from).collect();
    let child = Command::new(&shell)
        .args(crate::shells::login_args(&shell))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn();
    let mut found = String::new();
    if let Ok(mut c) = child {
        // Something that the shell leaves in the background may keep the pipe open, so nobody waits for its end.
        let (tell, told) = std::sync::mpsc::channel();
        let out = c.stdout.take();
        std::thread::spawn(move || {
            for l in std::io::BufRead::split(std::io::BufReader::new(out.unwrap()), b'\n').map_while(Result::ok) {
                if let Some(p) = String::from_utf8_lossy(&l).strip_prefix("PATH=") {
                    let _ = tell.send(p.to_string());
                }
            }
        });
        let end = std::time::Instant::now() + Duration::from_secs(4);
        while std::time::Instant::now() < end {
            match told.recv_timeout(Duration::from_millis(100)) {
                // What greets the user may print one too; the last one counts.
                Ok(p) => found = p,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                Err(_) if !found.is_empty() || !matches!(c.try_wait(), Ok(None)) => break,
                Err(_) => {}
            }
        }
        let _ = c.kill();
        let _ = c.wait();
    }
    let usual = USUAL.iter().map(|d| super::expand(d, home)).filter(|d| d.is_dir()).map(|d| d.to_string_lossy().into_owned());
    for d in found.split(':').filter(|d| !d.is_empty()).map(String::from).chain(usual) {
        if !dirs.contains(&d) {
            dirs.push(d);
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

/// Terminal programs and what stands before the command to run in them, those of the desktops first.
const TERMINALS: [(&str, &[&str]); 29] = [
    // Knows which one the user prefers.
    ("xdg-terminal-exec", &[]),
    ("gnome-terminal", &["--"]),
    ("ptyxis", &["--"]),
    ("kgx", &["--"]),
    ("konsole", &["-e"]),
    ("xfce4-terminal", &["-x"]),
    ("mate-terminal", &["-x"]),
    ("cosmic-term", &["-e"]),
    ("io.elementary.terminal", &["-x"]),
    ("deepin-terminal", &["-x"]),
    ("qterminal", &["-e"]),
    ("lxterminal", &["-e"]),
    ("terminology", &["-e"]),
    ("tilix", &["-e"]),
    ("terminator", &["-x"]),
    ("ghostty", &["-e"]),
    ("alacritty", &["-e"]),
    ("kitty", &[]),
    ("wezterm", &["start", "--"]),
    ("foot", &[]),
    ("rio", &["-e"]),
    ("contour", &[]),
    ("sakura", &["-x"]),
    ("cool-retro-term", &["-e"]),
    ("x-terminal-emulator", &["-e"]),
    ("urxvt", &["-e"]),
    ("rxvt", &["-e"]),
    ("st", &["-e"]),
    ("xterm", &["-e"]),
];

/// Run a command in a terminal window that the user can see and type in.
pub fn open_terminal(exe: &Path, args: &[&str], title: &str, dir: &Path) -> Result<()> {
    let q = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
    let line = std::iter::once(q(&exe.to_string_lossy())).chain(args.iter().map(|a| q(a))).collect::<Vec<_>>().join(" ");
    let bye = lang::local(tr!("You can close this window. Press Enter to close it."));
    let script = format!("printf '\\033]0;%s\\007' {}\n{line}\nprintf '\\n%s' {}\nread -r _\n", q(title), q(&bye));
    // A file of its own, since terminals take their command apart in different ways. It removes itself.
    // Two windows opened one right after the other must not read each other's.
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let file = dir.join(format!("window-{}-{n}.command", std::process::id()));
    std::fs::write(&file, format!("#!/bin/sh\nrm -f {}\n{script}", q(&file.to_string_lossy())))?;
    make_executable(&file)?;
    let file = file.to_string_lossy();
    if NAME == "macOS" {
        // Opens in the terminal that the user has for such files, and needs no right to control another program.
        return Ok(quiet("open", &[&file])?);
    }
    // Without a screen, as over SSH, a window would be promised that never comes.
    ensure!(has_screen(), tr!("this computer has no screen to open a window on"));
    let path = std::env::var("PATH").unwrap_or_default();
    let own = std::env::var("TERMINAL").unwrap_or_default();
    let own = TERMINALS.iter().find(|(t, _)| !own.is_empty() && Path::new(&own).file_name().is_some_and(|n| n == *t));
    for (term, before) in own.into_iter().chain(&TERMINALS) {
        if super::which(term, &path).is_none() {
            continue;
        }
        let mut c = Command::new(term);
        c.args(*before).args(["sh", &file]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        detach(&mut c);
        // One that gives up at once, such as a leftover without its desktop, is not the last chance.
        if let Ok(mut c) = c.spawn() {
            std::thread::sleep(Duration::from_millis(700));
            if c.try_wait().is_ok_and(|s| s.is_none_or(|s| s.success())) {
                std::thread::spawn(move || c.wait());
                return Ok(());
            }
        }
    }
    bail!(tr!("no terminal window program was found on this computer"))
}

/// Where the installed program is.
pub fn program(home: &Path) -> PathBuf {
    home.join(".local/bin/rolica")
}

/// Put a program in its place in one step: whoever starts it gets the old one or the new one, never half of it.
pub fn put_program(exe: &Path, to: &Path) -> Result<()> {
    let dir = to.parent().context("no folder")?;
    std::fs::create_dir_all(dir)?;
    // A running binary cannot be overwritten, but another one can take its name.
    let tmp = dir.join(".rolica.new");
    let _ = std::fs::remove_file(&tmp);
    let copied = std::fs::copy(exe, &tmp).map(|_| ()).or_else(|_| {
        // No room for two: a second name of the same file needs none.
        let _ = std::fs::remove_file(&tmp);
        std::fs::hard_link(exe, &tmp)
    });
    let done = copied.map_err(anyhow::Error::from).and_then(|_| {
        make_executable(&tmp)?;
        // After a power cut, the name must not lead to a file whose contents never reached the disk.
        File::open(&tmp)?.sync_all()?;
        Ok(std::fs::rename(&tmp, to)?)
    });
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done.with_context(|| format!("copy {}", exe.display()))
}

/// The launcher and its picture.
fn launchers(home: &Path) -> Vec<PathBuf> {
    if NAME == "macOS" {
        return vec![home.join("Applications/Rolica.app")];
    }
    vec![home.join(".local/share/applications/rolica.desktop"), home.join(".local/share/icons/hicolor/scalable/apps/rolica.svg")]
}

/// Tell the shells and the desktop about the program. Returns the files that are there because of it.
pub fn add_app(home: &Path, to: &Path, icon: &str, about: &str) -> Result<Vec<PathBuf>> {
    let path = std::env::var("PATH").unwrap_or_default();
    let mut placed = crate::shells::set_up(home, to.parent().context("no folder")?, &|s| super::which(s, &path).is_some(), &variable);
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
    } else {
        let all = launchers(home);
        for f in &all {
            std::fs::create_dir_all(f.parent().context("no folder")?)?;
        }
        let entry = format!(
            "[Desktop Entry]\nType=Application\nName=Rolica\nComment={about}\nExec=\"{}\"\nIcon=rolica\nCategories=Office;Utility;Development;\nTerminal=false\n",
            to.display()
        );
        std::fs::write(&all[0], entry)?;
        std::fs::write(&all[1], icon)?;
    }
    placed.extend(launchers(home));
    Ok(placed)
}

/// Whether the desktop has an icon for it.
pub fn has_app(home: &Path) -> bool {
    launchers(home).iter().all(|f| f.exists())
}

/// Take back what `add_app` did. `placed` names files from then, which may lie where today's settings do not lead.
/// Returns what could not be done.
pub fn remove_app(home: &Path, placed: &[PathBuf]) -> Vec<String> {
    let mut left = crate::shells::clean_up(home, placed, &variable);
    for f in launchers(home) {
        let gone = match std::fs::symlink_metadata(&f) {
            Err(_) => Ok(()),
            Ok(m) if m.is_dir() => std::fs::remove_dir_all(&f),
            Ok(_) => std::fs::remove_file(&f),
        };
        match gone {
            Ok(()) => super::tidy_parents(&f, home),
            Err(e) => left.push(format!("{}: {e}", f.display())),
        }
    }
    left
}

/// Take the program itself away. One that still runs goes on until it ends.
pub fn remove_program(to: &Path) -> Result<()> {
    match std::fs::remove_file(to) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// A folder that the user has named in a variable.
fn variable(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute())
}

/// From here on, closing the terminal or pressing Ctrl C does not end this process. Programs that it starts are not
/// affected, as they would be if the signals were ignored.
pub fn hold_on() {
    extern "C" fn nothing(_: libc::c_int) {}
    let f = nothing as extern "C" fn(libc::c_int);
    // SAFETY: the handler does nothing at all.
    unsafe {
        libc::signal(libc::SIGHUP, f as libc::sighandler_t);
        libc::signal(libc::SIGINT, f as libc::sighandler_t);
    }
}
