//! Kernel-enforced limits for everything an agent starts.
//!
//! The CLIs have their own permission prompts, but they differ and at least one
//! of them edits files without asking. Landlock applies to the whole process
//! tree and cannot be lifted from inside, so it is the boundary Rolica trusts.
use anyhow::{Context, Result, bail};
use landlock::{
    ABI, Access as _, AccessFs, BitFlags, PathBeneath, PathFd, Ruleset, RulesetAttr, RulesetCreated, RulesetCreatedAttr, RulesetStatus, Scope,
};
use serde::{Deserialize, Serialize};
use std::{
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
};

const TARGET: ABI = ABI::V9;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Policy {
    /// Read and write.
    pub write: Vec<PathBuf>,
    /// Not readable, even though the rest of the disk is.
    pub hidden: Vec<PathBuf>,
    /// Readable although a hidden path contains them.
    pub reveal: Vec<PathBuf>,
    /// Refuse to start when the kernel cannot enforce this.
    pub required: bool,
}

pub fn supported() -> bool {
    std::fs::read_to_string("/sys/kernel/security/lsm").map(|s| s.split(',').any(|m| m.trim() == "landlock")).unwrap_or(false)
}

/// Entry point of `rolica __sandbox POLICY -- CMD...`: restrict this process, then become CMD.
pub fn exec(policy_file: &Path, cmd: &[String]) -> Result<()> {
    let policy: Policy = serde_json::from_slice(&std::fs::read(policy_file)?)?;
    let (program, args) = cmd.split_first().context("no command to run")?;
    apply(&policy)?;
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
    let f = libc::sock_fprog { len: prog.len() as u16, filter: prog.as_mut_ptr() };
    // SAFETY: `f` points at a valid program that outlives both calls.
    let ok = unsafe {
        libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) == 0
            && libc::prctl(libc::PR_SET_SECCOMP, libc::SECCOMP_MODE_FILTER as libc::c_ulong, &f as *const _, 0, 0) == 0
    };
    if !ok {
        return Err(std::io::Error::last_os_error()).context("block Unix sockets");
    }
    Ok(())
}

pub fn apply(policy: &Policy) -> Result<()> {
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
    // Reaching the session bus means reaching the keyring and systemd, and with
    // them a way out. Kernels before Landlock ABI 9 cannot refuse that by path.
    if policy.required && landlock_abi() < 9 {
        no_unix_sockets()?;
    }
    if policy.required && status.ruleset == RulesetStatus::NotEnforced {
        bail!(
            "this kernel does not enforce Landlock, so agents cannot be confined; \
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

/// Wrap a command so that it starts inside `policy`.
pub fn command(policy: &Policy, policy_file: &Path, program: &str) -> Result<tokio::process::Command> {
    crate::config::write_private(policy_file, &serde_json::to_vec(policy)?)?;
    let mut c = tokio::process::Command::new(self_exe()?);
    c.arg("__sandbox").arg(policy_file).arg("--").arg(program);
    Ok(c)
}

/// The running binary. After an upgrade replaced the file, Linux reports the old
/// path with " (deleted)"; the new file at that path is the right one to start.
pub fn self_exe() -> Result<PathBuf> {
    if let Some(p) = std::env::var_os("ROLICA_EXE") {
        return Ok(p.into());
    }
    let p = std::env::current_exe()?;
    let s = p.to_string_lossy();
    Ok(s.strip_suffix(" (deleted)").map(PathBuf::from).unwrap_or(p.clone()))
}
