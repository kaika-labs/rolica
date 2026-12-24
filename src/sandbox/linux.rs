//! Landlock for files and other processes, seccomp for sockets that lead out. Landlock came with Linux 5.13 and
//! grew: moving files between folders (ABI 2), emptying them (3), signals to others (6, Linux 6.12). Where it cannot
//! do all of that yet, a view of the disk of its own does, if the system lets everybody have one.
use super::Policy;
use anyhow::{Context, Result, bail};
use landlock::{
    ABI, Access as _, AccessFs, BitFlags, PathBeneath, PathFd, Ruleset, RulesetAttr, RulesetCreated, RulesetCreatedAttr, RulesetStatus, Scope,
};
use std::{
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
};

const TARGET: ABI = ABI::V9;

pub fn exec(policy: &Policy, program: &str, args: &[String]) -> Result<()> {
    let abi = landlock_abi();
    if (abi < 6 || policy.other_way) && super::view::possible() {
        super::view::enter(policy).context("a view of the disk of its own")?;
        no_unix_sockets()?;
        return Err(std::process::Command::new(program).args(args).exec()).with_context(|| format!("start {program}"));
    }
    apply(policy)?;
    Err(std::process::Command::new(program).args(args).exec()).with_context(|| format!("start {program}"))
}

fn landlock_abi() -> i64 {
    // SAFETY: with these arguments the call only reports a version.
    unsafe { libc::syscall(libc::SYS_landlock_create_ruleset, std::ptr::null::<u8>(), 0usize, 1u32) }
}

/// Refuse new Unix sockets for this process and its children. Pipes and
/// socketpair keep working, which is what programs use to talk to their children.
fn no_unix_sockets() -> Result<()> {
    use libc::{BPF_ABS, BPF_JEQ, BPF_JGE, BPF_JMP, BPF_K, BPF_LD, BPF_RET, BPF_W, SECCOMP_RET_ALLOW, SECCOMP_RET_ERRNO, sock_filter};
    #[cfg(target_arch = "x86_64")]
    const ARCH: u32 = 0xC000_003E;
    #[cfg(target_arch = "aarch64")]
    const ARCH: u32 = 0xC000_00B7;
    let op = |code: u32, k: u32, jt: u8, jf: u8| sock_filter { code: code as u16, jt, jf, k };
    let load = |at: u32| op(BPF_LD | BPF_W | BPF_ABS, at, 0, 0);
    let eq = |k: u32, jt: u8, jf: u8| op(BPF_JMP | BPF_JEQ | BPF_K, k, jt, jf);
    let ret = |k: u32| op(BPF_RET | BPF_K, k, 0, 0);
    let deny = SECCOMP_RET_ERRNO | libc::EACCES as u32;
    // Offsets into struct seccomp_data: number 0, architecture 4, first argument 16.
    let mut prog = [
        load(4),
        eq(ARCH, 1, 0),
        ret(deny), // another ABI numbers its calls differently
        load(0),
        op(BPF_JMP | BPF_JGE | BPF_K, 0x4000_0000, 0, 1), // x32 calls
        ret(deny),
        // io_uring opens and connects sockets without the calls checked here.
        eq(libc::SYS_io_uring_setup as u32, 0, 1),
        ret(SECCOMP_RET_ERRNO | libc::ENOSYS as u32),
        eq(libc::SYS_socket as u32, 0, 3),
        load(16),
        eq(libc::AF_UNIX as u32, 0, 1),
        ret(deny),
        ret(SECCOMP_RET_ALLOW),
    ];
    filter(&mut prog).context("block Unix sockets")
}

/// Refuse the two ways to empty a file without the right to write to it: `truncate` by name, and opening for reading
/// with O_TRUNC. `openat2` hides its flags from a filter, and programs do without it.
fn no_emptying() -> Result<()> {
    use libc::{BPF_ALU, BPF_AND, BPF_JEQ, BPF_JMP, BPF_K, BPF_LD, BPF_RET, BPF_W, SECCOMP_RET_ALLOW, SECCOMP_RET_ERRNO, sock_filter};
    let op = |code: u32, k: u32, jt: u8, jf: u8| sock_filter { code: code as u16, jt, jf, k };
    let load = |at: u32| op(BPF_LD | BPF_W | libc::BPF_ABS, at, 0, 0);
    let eq = |k: u32, jt: u8, jf: u8| op(BPF_JMP | BPF_JEQ | BPF_K, k, jt, jf);
    let ret = |k: u32| op(BPF_RET | BPF_K, k, 0, 0);
    let deny = SECCOMP_RET_ERRNO | libc::EACCES as u32;
    let flags = (libc::O_ACCMODE | libc::O_TRUNC) as u32;
    let emptying = (libc::O_RDONLY | libc::O_TRUNC) as u32;
    let mut prog = vec![load(0), eq(libc::SYS_truncate as u32, 0, 1), ret(deny), eq(libc::SYS_openat2 as u32, 0, 1)];
    prog.push(ret(SECCOMP_RET_ERRNO | libc::ENOSYS as u32));
    // The flags are the third argument of `openat`, and the second of the older `open`.
    prog.extend([eq(libc::SYS_openat as u32, 0, 4), load(32), op(BPF_ALU | BPF_AND | BPF_K, flags, 0, 0), eq(emptying, 0, 1), ret(deny)]);
    #[cfg(target_arch = "x86_64")]
    prog.extend([load(0), eq(libc::SYS_open as u32, 0, 4), load(24), op(BPF_ALU | BPF_AND | BPF_K, flags, 0, 0), eq(emptying, 0, 1), ret(deny)]);
    prog.push(ret(SECCOMP_RET_ALLOW));
    filter(&mut prog).context("keep files from being emptied")
}

fn filter(prog: &mut [libc::sock_filter]) -> Result<()> {
    let f = libc::sock_fprog { len: prog.len() as u16, filter: prog.as_mut_ptr() };
    // SAFETY: `f` points at a valid program that outlives both calls.
    let ok = unsafe {
        libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) == 0
            && libc::prctl(libc::PR_SET_SECCOMP, libc::SECCOMP_MODE_FILTER as libc::c_ulong, &f as *const _, 0, 0) == 0
    };
    if !ok {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

fn apply(policy: &Policy) -> Result<()> {
    let read = AccessFs::from_read(TARGET);
    let all = AccessFs::from_all(TARGET);
    let hidden: Vec<PathBuf> = policy.hidden.iter().filter_map(|p| p.canonicalize().ok()).collect();
    let mut rules = Ruleset::default().handle_access(all)?.scope(Scope::from_all(ABI::V6))?.create()?;
    rules = grant_except(rules, Path::new("/"), &hidden, read)?;
    for p in &policy.reveal {
        rules = grant(rules, p, read)?;
    }
    for p in &policy.write {
        rules = grant(rules, p, all)?;
    }
    rules = grant(rules, Path::new("/dev"), all & !BitFlags::from(AccessFs::ResolveUnix))?;
    let status = rules.restrict_self()?;
    // The first versions of Landlock let anybody empty a file that may only be read.
    if policy.required && landlock_abi() < 3 {
        no_emptying()?;
    }
    // Reaching the session bus means reaching the keyring and systemd, and with
    // them a way out. Kernels before Landlock ABI 9 cannot refuse that by path.
    if policy.required && landlock_abi() < 9 {
        no_unix_sockets()?;
    }
    if policy.required && status.ruleset == RulesetStatus::NotEnforced {
        bail!(
            "this kernel has neither Landlock nor namespaces for everybody, so agents cannot be confined; \
             set allow_unsandboxed = true in config.toml to run them anyway"
        );
    }
    Ok(())
}

fn grant(rules: RulesetCreated, path: &Path, access: BitFlags<AccessFs>) -> Result<RulesetCreated> {
    // Paths can vanish between listing and opening, and some are not ours to open.
    let Ok(fd) = PathFd::new(path) else { return Ok(rules) };
    let access = if path.is_dir() { access } else { access & AccessFs::from_file(TARGET) };
    Ok(rules.add_rule(PathBeneath::new(fd, access))?)
}

/// Landlock only adds rights, so "everything but X" means granting X's siblings
/// at every level on the way down to it.
fn grant_except(mut rules: RulesetCreated, dir: &Path, hidden: &[PathBuf], access: BitFlags<AccessFs>) -> Result<RulesetCreated> {
    if hidden.iter().any(|h| h == dir) {
        return Ok(rules);
    }
    if !hidden.iter().any(|h| h.starts_with(dir)) {
        return grant(rules, dir, access);
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return Ok(rules) };
    for e in entries.flatten() {
        // A symlink's target is covered where it really lives.
        if e.file_type().is_ok_and(|t| t.is_symlink()) {
            continue;
        }
        rules = grant_except(rules, &e.path(), hidden, access)?;
    }
    Ok(rules)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{ffi::CString, os::unix::ffi::OsStrExt};

    #[test]
    fn files_cannot_be_emptied_by_readers() {
        let t = tempfile::tempdir().unwrap();
        let f = t.path().join("f");
        std::fs::write(&f, "text").unwrap();
        // A filter holds for the thread that sets it.
        std::thread::scope(|s| {
            s.spawn(|| {
                no_emptying().unwrap();
                let p = CString::new(f.as_os_str().as_bytes()).unwrap();
                // SAFETY: the path ends with a zero.
                unsafe {
                    assert_eq!(libc::truncate(p.as_ptr(), 0), -1);
                    assert_eq!(libc::open(p.as_ptr(), libc::O_RDONLY | libc::O_TRUNC), -1);
                }
                assert_eq!(std::fs::read_to_string(&f).unwrap(), "text");
                std::fs::write(&f, "new").unwrap(); // which empties it with the right to write
            });
        });
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "new");
    }
}
