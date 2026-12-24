//! A view of the disk of its own, for Linux kernels whose Landlock is missing or cannot do enough yet.
//!
//! In a namespace of its own, a process may mount as it likes without any rights on the machine. Everything becomes
//! read-only there, except the folders an agent may change, and an empty folder lies over each hidden one. It also
//! sees no process but its own.
use super::Policy;
use anyhow::{Context, Result, ensure};
use std::{
    ffi::{CStr, CString},
    io::Error,
    os::{
        fd::{AsRawFd, OwnedFd},
        unix::{ffi::OsStrExt, fs::OpenOptionsExt},
    },
    path::{Path, PathBuf},
};

fn text(p: &Path) -> Result<CString> {
    Ok(CString::new(p.as_os_str().as_bytes())?)
}

fn mount(from: Option<&Path>, to: &Path, kind: Option<&CStr>, flags: libc::c_ulong, data: Option<&CStr>) -> Result<()> {
    let (from, at) = (from.map(text).transpose()?, text(to)?);
    let p = |s: Option<&CStr>| s.map_or(std::ptr::null(), CStr::as_ptr);
    // SAFETY: all texts end with a zero and live through the call.
    let r = unsafe { libc::mount(p(from.as_deref()), at.as_ptr(), p(kind), flags, p(data) as _) };
    if r == 0 { Ok(()) } else { Err(Error::last_os_error()).with_context(|| format!("mount {}", to.display())) }
}

/// A handle that keeps a place reachable after something else was mounted over it.
fn hold(p: &Path) -> Option<OwnedFd> {
    std::fs::File::options().read(true).custom_flags(libc::O_PATH | libc::O_CLOEXEC).open(p).ok().map(Into::into)
}
fn held(fd: &OwnedFd) -> PathBuf {
    format!("/proc/self/fd/{}", fd.as_raw_fd()).into()
}

/// Every mount there is, with the options that must stay as they are.
fn mounts() -> Result<Vec<(PathBuf, libc::c_ulong)>> {
    let list = std::fs::read("/proc/self/mountinfo")?;
    let mut out = vec![];
    for l in list.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
        let mut f = l.split(|b| *b == b' ').skip(4);
        let (Some(at), Some(opts)) = (f.next(), f.next()) else { continue };
        let mut flags = 0;
        for o in opts.split(|b| *b == b',') {
            flags |= match o {
                b"ro" => libc::MS_RDONLY,
                b"nosuid" => libc::MS_NOSUID,
                b"nodev" => libc::MS_NODEV,
                b"noexec" => libc::MS_NOEXEC,
                b"noatime" => libc::MS_NOATIME,
                b"nodiratime" => libc::MS_NODIRATIME,
                b"relatime" => libc::MS_RELATIME,
                _ => 0,
            };
        }
        out.push((PathBuf::from(std::ffi::OsString::from_encoded(at)), flags));
    }
    Ok(out)
}

trait Encoded {
    fn from_encoded(b: &[u8]) -> std::ffi::OsString;
}
impl Encoded for std::ffi::OsString {
    /// Blanks and the like are written as `\040` there.
    fn from_encoded(b: &[u8]) -> std::ffi::OsString {
        use std::os::unix::ffi::OsStringExt;
        let (mut out, mut i) = (vec![], 0);
        while i < b.len() {
            let code = b.get(i + 1..i + 4).filter(|_| b[i] == b'\\').and_then(|d| u8::from_str_radix(std::str::from_utf8(d).ok()?, 8).ok());
            out.push(code.unwrap_or(b[i]));
            i += if code.is_some() { 4 } else { 1 };
        }
        std::ffi::OsString::from_vec(out)
    }
}

/// Whether the system lets everybody have one. Some forbid it, and some let it begin and then refuse to mount, so
/// a process that is good for nothing else tries.
pub fn possible() -> bool {
    // SAFETY: there is only one thread, and the copy ends right here.
    unsafe {
        let child = libc::fork();
        if child == 0 {
            let ok = libc::unshare(libc::CLONE_NEWUSER | libc::CLONE_NEWNS | libc::CLONE_NEWPID) == 0
                && mount(None, Path::new("/"), None, libc::MS_REC | libc::MS_PRIVATE, None).is_ok();
            libc::_exit(!ok as i32);
        }
        let mut status = 0;
        child > 0 && libc::waitpid(child, &mut status, 0) == child && libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0
    }
}

/// Move this process into its own view. What it starts afterwards cannot leave it.
pub fn enter(policy: &Policy) -> Result<()> {
    let here = std::env::current_dir();
    // SAFETY: plain calls whose results are checked.
    let (uid, gid) = unsafe { (libc::geteuid(), libc::getegid()) };
    let real = |v: &[PathBuf]| -> Vec<PathBuf> { v.iter().filter_map(|p| p.canonicalize().ok()).collect() };
    let (write, hidden) = (real(&policy.write), real(&policy.hidden));
    let mut open: Vec<(PathBuf, bool)> =
        real(&policy.reveal).into_iter().map(|p| (p, false)).chain(write.iter().map(|p| (p.clone(), true))).collect();
    // From the outside in, so that nothing covers what was opened before.
    open.sort_by_key(|(p, w)| (p.components().count(), *w));

    ensure!(unsafe { libc::unshare(libc::CLONE_NEWUSER | libc::CLONE_NEWNS | libc::CLONE_NEWPID) } == 0, Error::last_os_error());
    std::fs::write("/proc/self/setgroups", "deny").or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) })?;
    std::fs::write("/proc/self/uid_map", format!("{uid} {uid} 1"))?;
    std::fs::write("/proc/self/gid_map", format!("{gid} {gid} 1"))?;
    // The first process that is started now sees only what comes after it.
    become_first()?;

    mount(None, Path::new("/"), None, libc::MS_REC | libc::MS_PRIVATE, None)?;
    mount(Some(Path::new("proc")), Path::new("/proc"), Some(c"proc"), libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC, None)?;
    let open: Vec<(PathBuf, bool, OwnedFd)> = open.into_iter().filter_map(|(p, w)| hold(&p).map(|h| (p, w, h))).collect();
    for h in &hidden {
        if h.is_dir() {
            mount(Some(Path::new("tmpfs")), h, Some(c"tmpfs"), libc::MS_NOSUID | libc::MS_NODEV, Some(c"mode=0700,size=1m"))?;
        } else {
            mount(Some(Path::new("/dev/null")), h, None, libc::MS_BIND, None)?;
        }
    }
    for (p, w, h) in &open {
        // Only what lies in a hidden folder has to be made again.
        if !w && !hidden.iter().any(|h| p.starts_with(h)) {
            continue;
        }
        let from = held(h);
        if !p.exists() {
            if from.is_dir() {
                std::fs::create_dir_all(p)?;
            } else {
                std::fs::create_dir_all(p.parent().context("no folder")?)?;
                std::fs::write(p, "")?;
            }
        }
        mount(Some(&from), p, None, libc::MS_BIND | libc::MS_REC, None)?;
    }
    drop(open);
    let may = |p: &Path| {
        write.iter().any(|w| p.starts_with(w))
            && !hidden.iter().any(|h| p.starts_with(h) && !write.iter().any(|w| w.starts_with(h) && p.starts_with(w)))
    };
    for (at, flags) in mounts()? {
        // Devices are needed for writing, and no mount makes them more dangerous than they are for the user.
        if may(&at) || at.starts_with("/dev") || at.starts_with("/proc") || flags & libc::MS_RDONLY != 0 {
            continue;
        }
        let r = mount(None, &at, None, libc::MS_BIND | libc::MS_REMOUNT | libc::MS_RDONLY | flags, None);
        // One that another covers cannot be reached, by nobody.
        if let Err(e) = r
            && at.exists()
            && std::fs::File::options().write(true).custom_flags(libc::O_TMPFILE).open(&at).is_ok()
        {
            return Err(e);
        }
    }
    // Until now it stood in the folder below the one that was mounted there.
    if let Ok(d) = here {
        std::env::set_current_dir(&d).or_else(|_| std::env::set_current_dir("/"))?;
    }
    // Even as the administrator of a container: nothing of this can be taken back.
    for cap in 0..64 {
        // SAFETY: only takes rights away from this process.
        unsafe { libc::prctl(libc::PR_CAPBSET_DROP, cap, 0, 0, 0) };
    }
    Ok(())
}

/// Go on as a process of the new namespace, while the ones before it wait and hand on how it ended.
fn become_first() -> Result<()> {
    // One stays outside, for those who know its number. The next is the first in the namespace, which has to look
    // after orphans, and with its end the system ends all the others. The third is the program.
    if split()? {
        // It must not outlive the one outside.
        // SAFETY: a plain call.
        unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0) };
        split()?;
    }
    Ok(())
}

/// Copy this process. The copy goes on with `true`; the other one stays here until the copy has ended.
fn split() -> Result<bool> {
    // SAFETY: there is only one thread, so a copy of the process is a whole one.
    unsafe {
        let child = libc::fork();
        ensure!(child >= 0, Error::last_os_error());
        if child == 0 {
            return Ok(true);
        }
        FIRST.store(child, std::sync::atomic::Ordering::Relaxed);
        for s in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP, libc::SIGQUIT] {
            libc::signal(s, pass_on as extern "C" fn(libc::c_int) as libc::sighandler_t);
        }
        loop {
            let mut status = 0;
            let who = libc::waitpid(-1, &mut status, 0);
            if who < 0 && Error::last_os_error().kind() == std::io::ErrorKind::Interrupted || who > 0 && who != child {
                continue;
            }
            if who == child && libc::WIFEXITED(status) {
                libc::_exit(libc::WEXITSTATUS(status));
            }
            libc::_exit(128 + libc::WTERMSIG(status));
        }
    }
}
static FIRST: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
extern "C" fn pass_on(signal: libc::c_int) {
    // SAFETY: `kill` may be called from a signal handler.
    unsafe { libc::kill(FIRST.load(std::sync::atomic::Ordering::Relaxed), signal) };
}
