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
    // It takes a slash for the start of an option.
    let [src, dst] = [src, dst].map(|p| p.to_string_lossy().replace('/', "\\"));
    let o = Command::new("cmd").args(["/d", "/c", "mklink", "/J"]).arg(dst).arg(src).creation_flags(CREATE_NO_WINDOW).output()?;
    ensure!(o.status.success(), "mklink: {}", String::from_utf8_lossy(&o.stderr));
    Ok(())
}
/// Git for Windows, where a folder of `path` belongs to one, and its copy for agents in Rolica's own `home`.
///
/// Its Unix programs, Bash above all, share a place in memory that is named after the folder they lie in. Agents do not
/// get into the one that a shell of the user made, and then theirs would not even start.
fn git_of(dir: &Path, home: &Path) -> Option<(PathBuf, PathBuf)> {
    let root = dir.ancestors().take(4).find(|r| r.join("usr/bin/msys-2.0.dll").is_file() && r.join("cmd/git.exe").is_file())?;
    if root.starts_with(home) {
        return Some((root.into(), root.into()));
    }
    let mut mark = root.to_string_lossy().to_lowercase();
    for f in ["usr/bin/msys-2.0.dll", "cmd/git.exe"] {
        let m = root.join(f).metadata().ok()?;
        mark += &format!(" {} {:?}", m.len(), m.modified().ok()?);
    }
    use sha2::{Digest, Sha256};
    let name: String = Sha256::digest(mark.as_bytes())[..4].iter().map(|b| format!("{b:02x}")).collect();
    Some((root.into(), home.join("unix").join(name)))
}

/// Make the copies that `apart` leads to. That takes a while, and 300 MB.
pub fn copy_git(path: &str, home: &Path) -> Result<()> {
    fn copy(src: &Path, dst: &Path) -> Result<()> {
        std::fs::create_dir_all(dst)?;
        for e in std::fs::read_dir(src)?.flatten() {
            let (kind, name) = (e.file_type()?, e.file_name());
            if kind.is_dir() && !["doc", "man", "info", "locale", "gtk-doc"].iter().any(|d| name == *d) {
                copy(&e.path(), &dst.join(name))?;
            } else if kind.is_file() {
                std::fs::copy(e.path(), dst.join(name))?;
            }
        }
        Ok(())
    }
    let all: BTreeSet<(PathBuf, PathBuf)> = std::env::split_paths(path).filter_map(|d| git_of(&d, home)).filter(|(a, b)| a != b).collect();
    for old in std::fs::read_dir(home.join("unix")).into_iter().flatten().flatten().map(|e| e.path()) {
        if !all.iter().any(|(_, to)| *to == old) {
            let _ = std::fs::remove_dir_all(&old);
        }
    }
    for (from, to) in all.iter().filter(|(_, to)| !to.join("ready").exists()) {
        ensure!(free_mb(home).is_none_or(|mb| mb > 2000), "no room for a copy of {}", from.display());
        let _ = std::fs::remove_dir_all(to);
        copy(from, to).with_context(|| format!("copy {}", from.display()))?;
        std::fs::write(to.join("ready"), "")?;
    }
    Ok(())
}

/// The PATH of an agent: with a Git of its own, if there is one, and for the CLIs that ask for it, where its Bash is.
pub fn apart(path: &str, home: &Path) -> (String, Vec<(&'static str, String)>) {
    let mut more = vec![];
    let dirs: Vec<PathBuf> = std::env::split_paths(path)
        .map(|d| match git_of(&d, home) {
            Some((from, to)) if from == to || to.join("ready").exists() => {
                let bash = to.join("bin").join("bash.exe");
                if more.is_empty() && bash.is_file() {
                    more.extend(["CLAUDE_CODE_GIT_BASH_PATH", "OPENCODE_GIT_BASH_PATH"].map(|k| (k, bash.to_string_lossy().into_owned())));
                }
                to.join(d.strip_prefix(&from).unwrap())
            }
            _ => d,
        })
        .collect();
    (std::env::join_paths(dirs).map_or(path.into(), |p| p.to_string_lossy().into_owned()), more)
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

/// Where the installed program is.
pub fn program(home: &Path) -> PathBuf {
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| home.join("AppData\\Local"));
    local.join("Programs\\Rolica\\rolica.exe")
}

/// Names for a program that has to give way while it runs. A session of Claude Code may hold on to one for days.
fn aside(dir: &Path) -> PathBuf {
    (0..).map(|n| dir.join(format!("rolica.old-{}-{n}.exe", std::process::id()))).find(|p| !p.exists()).unwrap_or_default()
}

/// Put a program in its place. One that runs can be renamed but not overwritten.
pub fn put_program(exe: &Path, to: &Path) -> Result<()> {
    let dir = to.parent().context("no folder")?;
    std::fs::create_dir_all(dir)?;
    for e in std::fs::read_dir(dir)?.flatten() {
        if e.file_name().to_string_lossy().starts_with("rolica.old") {
            let _ = std::fs::remove_file(e.path());
        }
    }
    let tmp = dir.join("rolica.new.exe");
    let _ = std::fs::remove_file(&tmp);
    let copied = std::fs::copy(exe, &tmp).map(|_| ()).or_else(|_| {
        // No room for two: a second name of the same file needs none.
        let _ = std::fs::remove_file(&tmp);
        std::fs::hard_link(exe, &tmp)
    });
    copied.with_context(|| format!("copy {}", exe.display()))?;
    File::options().write(true).open(&tmp)?.sync_all()?;
    let old = aside(dir);
    let had = to.exists();
    if had {
        std::fs::rename(to, &old).with_context(|| format!("rename {}", to.display()))?;
    }
    if let Err(e) = std::fs::rename(&tmp, to) {
        if had {
            let _ = std::fs::rename(&old, to);
        }
        return Err(e).with_context(|| format!("rename {}", tmp.display()));
    }
    let _ = std::fs::remove_file(&old); // unless it runs; then the next time
    Ok(())
}

fn powershell(script: &str) -> Result<()> {
    let o = Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command", script]).creation_flags(CREATE_NO_WINDOW).output()?;
    ensure!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr).trim());
    Ok(())
}
fn quoted(s: &str) -> String {
    s.replace('\'', "''")
}
/// Where the list in Settings > Apps is.
const LISTED: &str = "HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Rolica";

/// The search path, the Start menu, and the entry in Settings > Apps.
pub fn add_app(_: &Path, to: &Path, _icon: &str, about: &str) -> Result<Vec<PathBuf>> {
    let dir = quoted(&to.parent().context("no folder")?.to_string_lossy());
    let prog = quoted(&to.to_string_lossy());
    powershell(&format!(
        "$ErrorActionPreference = 'Stop'; $p = [Environment]::GetEnvironmentVariable('Path','User'); if (($p -split ';') -notcontains '{dir}') {{ [Environment]::SetEnvironmentVariable('Path', \"$p;{dir}\", 'User') }}; \
         $s = (New-Object -ComObject WScript.Shell).CreateShortcut([Environment]::GetFolderPath('Programs') + '\\Rolica.lnk'); $s.TargetPath = '{prog}'; $s.Arguments = 'up'; $s.WindowStyle = 7; $s.Description = '{}'; $s.Save(); \
         New-Item -Path '{LISTED}' -Force | Out-Null; \
         foreach ($v in @(@('DisplayName','Rolica'), @('DisplayVersion','{}'), @('Publisher','Rolica'), @('InstallLocation','{dir}'), @('DisplayIcon','{prog}'), @('UninstallString','\"{prog}\" uninstall --window'), @('QuietUninstallString','\"{prog}\" uninstall --yes --keep-data'))) {{ New-ItemProperty -Path '{LISTED}' -Name $v[0] -Value $v[1] -PropertyType String -Force | Out-Null }}; \
         foreach ($v in 'NoModify', 'NoRepair') {{ New-ItemProperty -Path '{LISTED}' -Name $v -Value 1 -PropertyType DWord -Force | Out-Null }}",
        quoted(about),
        env!("CARGO_PKG_VERSION"),
    ))?;
    Ok(vec![])
}

pub fn has_app(_: &Path) -> bool {
    let menu = std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("Microsoft\\Windows\\Start Menu\\Programs\\Rolica.lnk"));
    menu.is_none_or(|m| m.exists())
}

/// Take back what `add_app` did. Returns what could not be done.
pub fn remove_app(home: &Path, _: &[PathBuf]) -> Vec<String> {
    let dir = quoted(&program(home).parent().unwrap_or(home).to_string_lossy());
    let done = powershell(&format!(
        "$ErrorActionPreference = 'Stop'; $p = [Environment]::GetEnvironmentVariable('Path','User'); $n = (($p -split ';') | Where-Object {{ $_ -ne '{dir}' }}) -join ';'; if ($n -ne $p) {{ [Environment]::SetEnvironmentVariable('Path', $n, 'User') }}; \
         $l = [Environment]::GetFolderPath('Programs') + '\\Rolica.lnk'; if (Test-Path -LiteralPath $l) {{ Remove-Item -LiteralPath $l -Force }}; \
         if (Test-Path '{LISTED}') {{ Remove-Item -Path '{LISTED}' -Recurse -Force }}"
    ));
    done.err().map(|e| format!("{e:#}")).into_iter().collect()
}

/// Take the program itself away, also while it runs, as this process and the bridge of a Claude Code session may: it is
/// moved out of its folder at once, and deleted as soon as nobody uses it any more.
pub fn remove_program(to: &Path) -> Result<()> {
    let dir = to.parent().context("no folder")?;
    let away = std::env::temp_dir().join(format!("rolica-gone-{}", std::process::id()));
    std::fs::create_dir_all(&away)?;
    let mut busy = false;
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("rolica")) {
        if std::fs::remove_file(e.path()).is_err() {
            busy = true;
            // Into the temporary folder if that is on the same disk; elsewhere it at least loses its name.
            if std::fs::rename(e.path(), away.join(e.file_name())).is_err() {
                std::fs::rename(e.path(), aside(dir)).with_context(|| format!("rename {}", e.path().display()))?;
            }
        }
    }
    let _ = std::fs::remove_dir(dir);
    if !busy {
        let _ = std::fs::remove_dir(&away);
        return Ok(());
    }
    let (a, d) = (quoted(&away.to_string_lossy()), quoted(&dir.to_string_lossy()));
    let wait = format!(
        "foreach ($i in 1..720) {{ foreach ($d in '{a}', '{d}') {{ if (Test-Path -LiteralPath $d) {{ Get-ChildItem -LiteralPath $d -Filter 'rolica*' | Remove-Item -Force -ErrorAction SilentlyContinue; if (-not (Get-ChildItem -LiteralPath $d)) {{ Remove-Item -LiteralPath $d -Force -ErrorAction SilentlyContinue }} }} }}; if (-not (Test-Path -LiteralPath '{a}') -and -not (Test-Path -LiteralPath '{d}')) {{ break }}; Start-Sleep 5 }}"
    );
    Ok(quiet("powershell", &["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &wait])?)
}

/// Whoever closes the window ends what runs in it; what was begun is then finished at the next start.
pub fn hold_on() {}
