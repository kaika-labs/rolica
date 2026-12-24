use super::quiet;
use anyhow::{Context, Result, ensure};
use std::{
    collections::BTreeSet,
    fs::File,
    os::windows::{ffi::OsStrExt, process::CommandExt},
    path::{Path, PathBuf},
    process::Command,
    sync::Mutex,
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, FILETIME},
    Storage::FileSystem::GetDiskFreeSpaceExW,
    System::{
        JobObjects::{OpenJobObjectW, TerminateJobObject},
        Threading::{CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
    },
};

pub fn wide(s: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

/// The user's own folders are closed to other accounts already.
pub fn private_dir(_: &Path) -> Result<()> {
    Ok(())
}
pub fn create_private(p: &Path) -> Result<File> {
    Ok(File::options().create_new(true).write(true).open(p)?)
}
pub fn make_executable(_: &Path) -> Result<()> {
    Ok(())
}

pub(super) fn runnable(p: &Path) -> Option<PathBuf> {
    const ENDS: [&str; 4] = ["exe", "cmd", "bat", "com"];
    if p.extension().and_then(|e| e.to_str()).is_some_and(|e| ENDS.contains(&e.to_lowercase().as_str())) {
        return p.is_file().then(|| p.into());
    }
    ENDS.iter().map(|e| PathBuf::from(format!("{}.{e}", p.display()))).find(|p| p.is_file())
}

pub fn free_mb(path: &Path) -> Option<u64> {
    let mut free = 0u64;
    // SAFETY: the path ends with a NUL and `free` outlives the call.
    let ok = unsafe { GetDiskFreeSpaceExW(wide(path).as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
    (ok != 0).then_some(free >> 20)
}

pub fn process_start(pid: u32) -> Option<u64> {
    // SAFETY: the handle is checked, used and closed here.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let (mut a, mut b, mut c, mut d): (FILETIME, FILETIME, FILETIME, FILETIME) = std::mem::zeroed();
        let ok = GetProcessTimes(h, &mut a, &mut b, &mut c, &mut d);
        CloseHandle(h);
        (ok != 0).then_some((a.dwHighDateTime as u64) << 32 | a.dwLowDateTime as u64)
    }
}

pub fn own_group(c: &mut tokio::process::Command) {
    c.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
}
pub fn detach(c: &mut Command) {
    c.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
}

/// Every run has a job of this name, made by its wrapper (see `sandbox::windows`), and all
/// that it starts belongs to it.
pub fn job_name(tag: &str) -> String {
    format!("Local\\rolica-{tag}")
}
static TAGS: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
/// Remember a tag, so that `kill_tagged` can find those that extend another.
pub fn note_tag(tag: &str) {
    TAGS.lock().unwrap().insert(tag.into());
}

/// Processes are ended through their job; a group has no meaning here.
pub fn end_group(_: u32, _: bool) {}

pub fn kill_tagged(run: &str) {
    if run.is_empty() {
        return;
    }
    let mut all = TAGS.lock().unwrap();
    let mut tags: Vec<String> = all.iter().filter(|t| t.starts_with(run)).cloned().collect();
    all.retain(|t| !t.starts_with(run));
    drop(all);
    tags.push(run.into()); // from before a restart, perhaps
    for t in tags {
        // SAFETY: the name ends with a NUL; the handle is checked and closed.
        unsafe {
            const JOB_OBJECT_TERMINATE: u32 = 8;
            let h = OpenJobObjectW(JOB_OBJECT_TERMINATE, 0, wide(job_name(&t)).as_ptr());
            if !h.is_null() {
                TerminateJobObject(h, 1);
                CloseHandle(h);
            }
        }
    }
}

pub fn shell(script: &str) -> (&'static str, Vec<String>) {
    ("cmd", vec!["/d".into(), "/s".into(), "/c".into(), format!("({script}) 2>&1")])
}
pub fn script(line: &str) -> (&'static str, Vec<String>) {
    ("cmd", vec!["/d".into(), "/s".into(), "/c".into(), line.into()])
}

/// A line to run right here. cmd does not follow the usual quoting, hence `raw_arg`.
pub fn line(line: &str) -> tokio::process::Command {
    let mut c = tokio::process::Command::new("cmd");
    c.raw_arg(format!("/d /s /c \"{line}\""));
    c
}

pub fn no_window(c: &mut tokio::process::Command) {
    c.creation_flags(CREATE_NO_WINDOW);
}
pub fn no_window_std(c: &mut Command) {
    c.creation_flags(CREATE_NO_WINDOW);
}
pub fn memory_dir() -> Option<PathBuf> {
    None
}
pub fn is_admin() -> bool {
    false
}
pub fn has_screen() -> bool {
    std::env::var_os("SSH_CONNECTION").is_none()
}

pub fn has_developer_tools() -> bool {
    true
}

/// A junction needs no special right, unlike a symbolic link.
pub fn link_dir(src: &Path, dst: &Path) -> Result<()> {
    let o = Command::new("cmd").args(["/d", "/c", "mklink", "/J"]).arg(dst).arg(src).creation_flags(CREATE_NO_WINDOW).output()?;
    ensure!(o.status.success(), "mklink: {}", String::from_utf8_lossy(&o.stderr));
    Ok(())
}
/// The programs of Git for Windows, MSYS2 and Cygwin share a place in memory, named after the folder they lie in. Agents
/// do not get into the one that a shell of the user made, and then theirs would not even start. So each agent goes to
/// these folders by a way of its own, in `tmp`. Returns its PATH, and where its Bash is.
pub fn apart(path: &str, tmp: &Path) -> (String, Option<PathBuf>) {
    let mut ways: Vec<(PathBuf, PathBuf)> = vec![];
    let mut dirs: Vec<PathBuf> = vec![];
    for d in std::env::split_paths(path) {
        let shares = |r: &&Path| r.join("usr/bin/msys-2.0.dll").is_file() || r.join("bin/cygwin1.dll").is_file();
        let Some(root) = d.ancestors().take(4).find(shares) else {
            dirs.push(d);
            continue;
        };
        if !ways.iter().any(|w| w.0 == root) {
            let way = tmp.join(format!("unix{}", ways.len()));
            let there = way.exists() || link_dir(root, &way).is_ok();
            ways.push((root.into(), if there { way } else { root.into() }));
        }
        let way = &ways.iter().find(|w| w.0 == root).unwrap().1;
        dirs.push(way.join(d.strip_prefix(root).unwrap()));
    }
    let bash = ways.iter().map(|w| w.1.join("bin").join("bash.exe")).find(|b| b.is_file());
    (std::env::join_paths(dirs).map_or(path.into(), |p| p.to_string_lossy().into_owned()), bash)
}
pub fn link_program(src: &Path, dst: &Path) -> Result<()> {
    let _ = std::fs::remove_file(dst);
    if std::fs::hard_link(src, dst).is_err() {
        std::fs::copy(src, dst)?;
    }
    Ok(())
}

pub async fn asked_to_stop() {
    let mut close = tokio::signal::windows::ctrl_close().expect("signal handler");
    let mut off = tokio::signal::windows::ctrl_shutdown().expect("signal handler");
    tokio::select! { _ = tokio::signal::ctrl_c() => {}, _ = close.recv() => {}, _ = off.recv() => {} }
}
pub fn few_heaps() {}

/// Programs started from the desktop have the user's whole PATH here. Installers change it
/// for new programs only, so the current value is read as well.
pub fn login_path(_: &Path) -> String {
    let have = std::env::var("PATH").unwrap_or_default();
    let ask = "[Environment]::GetEnvironmentVariable('Path','User') + ';' + [Environment]::GetEnvironmentVariable('Path','Machine')";
    let o = Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command", ask]).creation_flags(CREATE_NO_WINDOW).output();
    let more = o.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
    let mut dirs: Vec<&str> = vec![];
    for d in have.split(';').chain(more.split(';')).filter(|d| !d.is_empty()) {
        if !dirs.iter().any(|x| x.eq_ignore_ascii_case(d)) {
            dirs.push(d);
        }
    }
    dirs.join(";")
}

pub fn notify(title: &str, text: &str) {
    let q = |s: &str| s.replace('\'', "''");
    let script = format!(
        "Add-Type -AssemblyName System.Windows.Forms; $n = New-Object System.Windows.Forms.NotifyIcon; $n.Icon = [System.Drawing.SystemIcons]::Information; $n.Visible = $true; $n.ShowBalloonTip(8000, '{}', '{}', 'Info'); Start-Sleep 9; $n.Dispose()",
        q(title),
        q(text)
    );
    let _ = quiet("powershell", &["-NoProfile", "-NonInteractive", "-Command", &script]);
}

pub fn open_page(url: &str) -> Result<()> {
    let dirs = ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"].map(|v| std::env::var(v).unwrap_or_default());
    for b in ["Google\\Chrome\\Application\\chrome.exe", "Microsoft\\Edge\\Application\\msedge.exe"] {
        for d in dirs.iter().filter(|d| !d.is_empty()) {
            let exe = Path::new(d).join(b);
            if exe.is_file() {
                return Ok(quiet(&exe.to_string_lossy(), &[&format!("--app={url}")])?);
            }
        }
    }
    Ok(quiet("rundll32", &["url.dll,FileProtocolHandler", url])?)
}
pub fn open_path(p: &Path) -> Result<()> {
    Ok(quiet("explorer", &[&p.to_string_lossy()])?)
}

pub fn open_terminal(exe: &Path, args: &[&str], title: &str, _: &Path) -> Result<()> {
    const CREATE_NEW_CONSOLE: u32 = 0x10;
    let mut c = Command::new("cmd");
    // `raw_arg`, because cmd does not follow the usual quoting of arguments.
    let line = args.iter().fold(format!("\"{}\"", exe.display()), |s, a| format!("{s} \"{a}\""));
    c.raw_arg(format!("/d /s /k \"title {title} & {line} & echo.\"")).creation_flags(CREATE_NEW_CONSOLE);
    c.spawn()?;
    Ok(())
}

pub fn install_app(home: &Path, exe: &Path, _icon: &str, about: &str) -> Result<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| home.join("AppData\\Local"));
    let bin = local.join("Programs\\Rolica");
    std::fs::create_dir_all(&bin)?;
    let to = bin.join("rolica.exe");
    if exe.canonicalize().ok() != to.canonicalize().ok() || !to.exists() {
        // A running program can be renamed but not overwritten.
        let old = bin.join("rolica.old.exe");
        let _ = std::fs::remove_file(&old);
        let _ = std::fs::rename(&to, &old);
        std::fs::copy(exe, &to).with_context(|| format!("copy {}", exe.display()))?;
    }
    let q = |s: &str| s.replace('\'', "''");
    let (dir, prog) = (q(&bin.to_string_lossy()), q(&to.to_string_lossy()));
    let script = format!(
        "$p = [Environment]::GetEnvironmentVariable('Path','User'); if (($p -split ';') -notcontains '{dir}') {{ [Environment]::SetEnvironmentVariable('Path', \"$p;{dir}\", 'User') }}; \
         $s = (New-Object -ComObject WScript.Shell).CreateShortcut([Environment]::GetFolderPath('Programs') + '\\Rolica.lnk'); $s.TargetPath = '{prog}'; $s.Arguments = 'up'; $s.WindowStyle = 7; $s.Description = '{}'; $s.Save()",
        q(about)
    );
    let o = Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command", &script]).creation_flags(CREATE_NO_WINDOW).output()?;
    ensure!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr).trim());
    Ok(to)
}
