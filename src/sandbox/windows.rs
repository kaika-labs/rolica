//! A job object that holds the whole process tree, a token that may write only where a folder names it, and an
//! integrity level below that of everything else the user runs. Folders can refuse to be read from below, and
//! processes always do, so passwords, Rolica's own data and the memory of other programs stay closed. All of this
//! has been in Windows since Vista and needs no administrator.
use super::Policy;
use crate::os::{job_name, wide};
use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::{
    ffi::c_void,
    io::Error,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, LocalFree, SetHandleInformation},
    Security::{
        ACL, AddMandatoryAce, AdjustTokenPrivileges,
        Authorization::{
            ConvertSidToStringSidW, ConvertStringSidToSidW, EXPLICIT_ACCESS_W, GRANT_ACCESS, GetNamedSecurityInfoW, SE_FILE_OBJECT, SetEntriesInAclW,
            SetNamedSecurityInfoW, TRUSTEE_IS_SID, TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
        },
        CreateRestrictedToken, DACL_SECURITY_INFORMATION, DISABLE_MAX_PRIVILEGE, EqualSid, GetAce, GetLengthSid, GetTokenInformation, InitializeAcl,
        LABEL_SECURITY_INFORMATION, LookupPrivilegeValueW, PSID, SID_AND_ATTRIBUTES, SUB_CONTAINERS_AND_OBJECTS_INHERIT, SetTokenInformation,
        TOKEN_ALL_ACCESS, TOKEN_DEFAULT_DACL, TOKEN_GROUPS, TOKEN_MANDATORY_LABEL, TOKEN_PRIVILEGES, TOKEN_USER, TokenDefaultDacl, TokenGroups,
        TokenIntegrityLevel, TokenUser, WRITE_RESTRICTED,
    },
    Storage::FileSystem::FILE_ALL_ACCESS,
    System::{
        Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE},
        Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS},
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
        },
        Threading::{
            CREATE_UNICODE_ENVIRONMENT, CreateMutexW, CreateProcessAsUserW, GetCurrentProcess, GetExitCodeProcess, INFINITE, OpenProcess,
            OpenProcessToken, PROCESS_INFORMATION, ReleaseMutex, STARTF_USESTDHANDLES, STARTUPINFOW, WaitForSingleObject,
        },
    },
};

fn last(what: &str) -> anyhow::Error {
    anyhow::Error::from(Error::last_os_error()).context(what.to_string())
}

pub fn exec(policy: &Policy, program: &str, args: &[String]) -> Result<()> {
    let path = std::env::var("PATH").unwrap_or_default();
    let exe = crate::os::which(program, &path).with_context(|| format!("no program named {program}"))?;
    let job = hold_together(&policy.tag)?;
    if !policy.required {
        let (exe, rest) = command_line(&exe, args)?;
        let code = std::process::Command::new(&exe).raw_arg(rest).status().with_context(|| format!("start {program}"))?;
        std::process::exit(code.code().unwrap_or(1));
    }
    let code = confined(policy, &exe, args);
    let code = code?;
    // SAFETY: the job is ours; ending it also ends this process.
    unsafe { TerminateJobObject(job, code) };
    std::process::exit(code as i32)
}

/// Put this process, and with it all it will start, into a job that ends when we or our parent do.
fn hold_together(tag: &str) -> Result<HANDLE> {
    // SAFETY: plain calls with checked results; the handles live as long as this process.
    unsafe {
        let job = CreateJobObjectW(null(), wide(job_name(tag)).as_ptr());
        if job.is_null() {
            return Err(last("create a job"));
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let ok = SetInformationJobObject(job, JobObjectExtendedLimitInformation, &info as *const _ as *const c_void, size_of_val(&info) as u32);
        ensure!(ok != 0, last("set up the job"));
        ensure!(AssignProcessToJobObject(job, GetCurrentProcess()) != 0, last("join the job"));
        const SYNCHRONIZE: u32 = 0x0010_0000;
        let parent = OpenProcess(SYNCHRONIZE, 0, parent_id());
        if !parent.is_null() {
            let (job, parent) = (job as usize, parent as usize);
            std::thread::spawn(move || {
                WaitForSingleObject(parent as HANDLE, INFINITE);
                TerminateJobObject(job as HANDLE, 1);
            });
        }
        Ok(job)
    }
}

fn parent_id() -> u32 {
    // SAFETY: the snapshot is checked and closed, and the entry says how large it is.
    unsafe {
        let all = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if all == INVALID_HANDLE_VALUE {
            return 0;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(all, &mut e);
        let mut found = 0;
        while more != 0 {
            if e.th32ProcessID == std::process::id() {
                found = e.th32ParentProcessID;
                break;
            }
            more = Process32NextW(all, &mut e);
        }
        CloseHandle(all);
        found
    }
}

struct Sid(PSID);
impl Sid {
    fn parse(s: &str) -> Result<Sid> {
        let mut p: PSID = null_mut();
        // SAFETY: the text ends with a NUL and the result is freed on drop.
        ensure!(unsafe { ConvertStringSidToSidW(wide(s).as_ptr(), &mut p) } != 0, last("identity"));
        Ok(Sid(p))
    }
    /// An identity that stands for one folder. Nobody else has it, so naming it there gives
    /// rights only to processes whose token carries it.
    fn of(path: &Path) -> Result<Sid> {
        Self::made_from(&path.to_string_lossy().to_lowercase())
    }
    fn made_from(text: &str) -> Result<Sid> {
        let h = Sha256::digest(text.as_bytes());
        let n = |i: usize| u32::from_be_bytes([h[i], h[i + 1], h[i + 2], h[i + 3]]);
        Self::parse(&format!("S-1-5-21-{}-{}-{}-{}", n(0), n(4), n(8), n(12) | 1 << 16))
    }
}
impl Drop for Sid {
    fn drop(&mut self) {
        // SAFETY: allocated by ConvertStringSidToSidW.
        unsafe { LocalFree(self.0 as _) };
    }
}

/// Let `sid` change `path` and what is in it. Done once per folder; it stays that way.
fn grant(path: &Path, sid: &Sid) -> Result<()> {
    let name = wide(path);
    // SAFETY: every pointer comes from the call before it, whose result was checked.
    unsafe {
        let (mut old, mut desc): (*mut ACL, *mut c_void) = (null_mut(), null_mut());
        let e =
            GetNamedSecurityInfoW(name.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, null_mut(), null_mut(), &mut old, null_mut(), &mut desc);
        ensure!(e == 0, "rights of {}: error {e}", path.display());
        if old.is_null() {
            // No list means that everybody may do everything; a list with one entry would shut out the owner.
            LocalFree(desc as _);
            return Ok(());
        }
        let mut have = false;
        for i in 0..(*old).AceCount as u32 {
            let mut ace: *mut c_void = null_mut();
            // In an entry that allows, the identity follows the header and the mask.
            have |= GetAce(old, i, &mut ace) != 0 && *(ace as *const u8) == 0 && EqualSid((ace as *mut u8).add(8) as PSID, sid.0) != 0;
        }
        let mut e = 0;
        if !have {
            let mut a: EXPLICIT_ACCESS_W = std::mem::zeroed();
            a.grfAccessPermissions = FILE_ALL_ACCESS;
            a.grfAccessMode = GRANT_ACCESS;
            a.grfInheritance = if path.is_dir() { SUB_CONTAINERS_AND_OBJECTS_INHERIT } else { 0 };
            a.Trustee = TRUSTEE_W {
                pMultipleTrustee: null_mut(),
                MultipleTrusteeOperation: 0,
                TrusteeForm: TRUSTEE_IS_SID,
                TrusteeType: TRUSTEE_IS_UNKNOWN,
                ptstrName: sid.0 as _,
            };
            let mut new: *mut ACL = null_mut();
            e = SetEntriesInAclW(1, &a, old, &mut new);
            if e == 0 {
                e = SetNamedSecurityInfoW(name.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, null_mut(), null_mut(), new, null_mut());
                LocalFree(new as _);
            }
        }
        LocalFree(desc as _);
        ensure!(e == 0, "rights of {}: error {e}", path.display());
    }
    Ok(())
}

/// Below everything the user starts, and above what browsers give to web pages.
const LEVEL: &str = "S-1-16-6144";
const MEDIUM: &str = "S-1-16-8192";
/// What a label refuses to those below it.
const NO_WRITE_UP: u32 = 1;
const NO_READ_UP: u32 = 2;
const NO_EXECUTE_UP: u32 = 4; // for a folder: nor a way through it

/// While this is tried out: the ways that differ from the plan.
fn probe(way: &str) -> bool {
    cfg!(debug_assertions) && std::env::var("ROLICA_PROBE").is_ok_and(|v| v.split(',').any(|w| w == way))
}

/// Say what processes below the ordinary level are refused at `path`. The level itself stays the ordinary one: a
/// program from a folder with a lower one would run with fewer rights for the user, too.
fn label(path: &Path, refuse: u32, all_below: bool) -> Result<()> {
    if labelled(path) == Some(refuse) {
        return Ok(());
    }
    let (name, mut level) = (wide(path), Sid::parse(MEDIUM)?);
    let mut refuse = refuse;
    if refuse == 8 {
        (refuse, level) = (NO_WRITE_UP, Sid::parse(LEVEL)?);
    }
    let mut room = [0u32; 32];
    let list = room.as_mut_ptr() as *mut ACL;
    let inherit = if all_below && path.is_dir() { SUB_CONTAINERS_AND_OBJECTS_INHERIT } else { 0 };
    // SAFETY: the list has room for one short entry and outlives the calls.
    unsafe {
        ensure!(InitializeAcl(list, size_of_val(&room) as u32, 2) != 0, last("a label"));
        ensure!(AddMandatoryAce(list, 2, inherit, refuse, level.0) != 0, last("a label"));
        let set = || SetNamedSecurityInfoW(name.as_ptr(), SE_FILE_OBJECT, LABEL_SECURITY_INFORMATION, null_mut(), null_mut(), null_mut(), list);
        let mut e = set();
        if e == 5 {
            // On a second disk, people own what they made without the right to change its label. They may give it to themselves.
            grant(path, &user_sid()?)?;
            e = set();
        }
        ensure!(e == 0, "label of {}: error {e}", path.display());
    }
    Ok(())
}

/// What was said about `path` itself, not about a folder around it.
fn labelled(path: &Path) -> Option<u32> {
    let name = wide(path);
    let (mut list, mut desc): (*mut ACL, *mut c_void) = (null_mut(), null_mut());
    // SAFETY: the list lies in `desc`, which is freed after the last look at it. In this kind of entry (0x11), the
    // flags are the second byte and the mask follows after four.
    unsafe {
        let what = LABEL_SECURITY_INFORMATION;
        if GetNamedSecurityInfoW(name.as_ptr(), SE_FILE_OBJECT, what, null_mut(), null_mut(), null_mut(), &mut list, &mut desc) != 0 {
            return None;
        }
        let mut found = None;
        for i in 0..if list.is_null() { 0 } else { (*list).AceCount as u32 } {
            let mut ace: *mut c_void = null_mut();
            if GetAce(list, i, &mut ace) != 0 && *(ace as *const u8) == 0x11 && *(ace as *const u8).add(1) & 0x10 == 0 {
                found = Some(*(ace as *const u32).add(1));
            }
        }
        LocalFree(desc as _);
        found
    }
}

/// Close `path` to agents, except for the places in `open`. What another run has opened stays open for it.
fn hide(path: &Path, open: &[PathBuf]) {
    if open.iter().any(|o| o == path) {
        return;
    }
    if !open.iter().any(|o| o.starts_with(path)) {
        if labelled(path).is_none_or(|l| l & NO_READ_UP != 0) {
            let _ = label(path, NO_WRITE_UP | NO_READ_UP | NO_EXECUTE_UP, false);
        }
        return;
    }
    if !probe("around") {
        let _ = label(path, NO_WRITE_UP | NO_READ_UP, false);
    }
    for e in std::fs::read_dir(path).into_iter().flatten().flatten() {
        if e.file_type().is_ok_and(|t| !t.is_symlink()) {
            hide(&e.path(), open);
        }
    }
}

/// Prepare the folders for a process of a lower level. An error means that it could not work in one of its own.
fn levels(policy: &Policy) -> Result<()> {
    let real = |v: &[PathBuf]| -> Vec<PathBuf> { v.iter().filter_map(|p| crate::os::real(p).ok()).collect() };
    let (write, reveal) = (real(&policy.write), real(&policy.reveal));
    // SAFETY: the handle is checked, and closed after the last use.
    unsafe {
        // Two runs that begin at the same moment must not undo what the other one says.
        let turn = CreateMutexW(null(), 0, wide("Local\\rolica-labels").as_ptr());
        let mine = !turn.is_null() && WaitForSingleObject(turn, 60_000) == 0;
        let open_label = if probe("low") { 8 } else { 0 };
        let r = if probe("unlabelled") { Ok(()) } else { write.iter().try_for_each(|p| label(p, open_label, true)) };
        if r.is_ok() {
            reveal.iter().filter(|p| !write.contains(p)).for_each(|p| drop(label(p, NO_WRITE_UP, false)));
            let open = [write, reveal].concat();
            if !probe("bare") {
                real(&policy.hidden).iter().for_each(|h| hide(h, &open));
            }
        }
        if mine {
            ReleaseMutex(turn);
        }
        if !turn.is_null() {
            CloseHandle(turn);
        }
        r
    }
}

/// Take a token down to the lower level, and take away the right to pass through folders that refuse it.
unsafe fn lower(token: HANDLE) -> Result<()> {
    let level = Sid::parse(LEVEL)?;
    // SAFETY: the structures live through the calls and their sizes are true.
    unsafe {
        let mut p: TOKEN_PRIVILEGES = std::mem::zeroed();
        p.PrivilegeCount = 1;
        p.Privileges[0].Attributes = 4; // removed
        if probe("pass") {
            p.Privileges[0].Attributes = 2; // kept, to see what changes
        }
        ensure!(LookupPrivilegeValueW(null(), wide("SeChangeNotifyPrivilege").as_ptr(), &mut p.Privileges[0].Luid) != 0, last("rights"));
        ensure!(AdjustTokenPrivileges(token, 0, &p, 0, null_mut(), null_mut()) != 0, last("rights"));
        let l = TOKEN_MANDATORY_LABEL { Label: SID_AND_ATTRIBUTES { Sid: level.0, Attributes: 0x20 } };
        let size = size_of_val(&l) as u32 + GetLengthSid(level.0);
        ensure!(SetTokenInformation(token, TokenIntegrityLevel, &l as *const _ as *const c_void, size) != 0, last("level"));
    }
    Ok(())
}

/// The user's own identity.
fn user_sid() -> Result<Sid> {
    let (mut token, mut n, mut buf): (HANDLE, u32, Vec<u64>) = (null_mut(), 0, vec![]);
    // SAFETY: the buffer is as large as asked for, and the identity is copied out of it as text.
    unsafe {
        ensure!(OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, &mut token) != 0, last("own token"));
        GetTokenInformation(token, TokenUser, null_mut(), 0, &mut n);
        buf.resize(n as usize / 8 + 1, 0);
        let ok = GetTokenInformation(token, TokenUser, buf.as_mut_ptr() as _, n, &mut n);
        CloseHandle(token);
        ensure!(ok != 0, last("own identity"));
        let mut text = null_mut();
        ensure!(ConvertSidToStringSidW((*(buf.as_ptr() as *const TOKEN_USER)).User.Sid, &mut text) != 0, last("own identity"));
        let len = (0..).take_while(|i| *text.add(*i) != 0).count();
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
        LocalFree(text as _);
        Sid::parse(&s)
    }
}

/// The identity of this sign-in; the console and the desktop belong to it.
unsafe fn logon_sid(token: HANDLE, buf: &mut Vec<u64>) -> PSID {
    const SE_GROUP_LOGON_ID: u32 = 0xC000_0000;
    let mut n = 0u32;
    unsafe {
        GetTokenInformation(token, TokenGroups, null_mut(), 0, &mut n);
        buf.resize(n as usize / 8 + 1, 0);
        if GetTokenInformation(token, TokenGroups, buf.as_mut_ptr() as _, n, &mut n) == 0 {
            return null_mut();
        }
        let g = &*(buf.as_ptr() as *const TOKEN_GROUPS);
        let all = std::slice::from_raw_parts(g.Groups.as_ptr(), g.GroupCount as usize);
        all.iter().find(|g| g.Attributes & SE_GROUP_LOGON_ID == SE_GROUP_LOGON_ID).map_or(null_mut(), |g| g.Sid)
    }
}

/// A process with this token must be able to use the pipes and events it makes itself, for
/// example between PowerShell and what it starts. By default they name only the user, whom
/// the restricted token does not count for writing. `run` belongs to this run alone, so that
/// another run cannot reach into them.
unsafe fn open_own_objects(token: HANDLE, run: &Sid) -> Result<()> {
    const GENERIC_ALL: u32 = 0x1000_0000;
    let (mut n, mut buf) = (0u32, vec![]);
    // SAFETY: the buffer is as large and as aligned as asked for; the list is freed at the end.
    unsafe {
        GetTokenInformation(token, TokenDefaultDacl, null_mut(), 0, &mut n);
        buf.resize(n as usize / 8 + 1, 0u64);
        if GetTokenInformation(token, TokenDefaultDacl, buf.as_mut_ptr() as _, n, &mut n) == 0 {
            return Err(last("default rights"));
        }
        let old = (*(buf.as_ptr() as *const TOKEN_DEFAULT_DACL)).DefaultDacl;
        if old.is_null() {
            return Ok(());
        }
        let mut a: EXPLICIT_ACCESS_W = std::mem::zeroed();
        (a.grfAccessPermissions, a.grfAccessMode) = (GENERIC_ALL, GRANT_ACCESS);
        a.Trustee = TRUSTEE_W {
            pMultipleTrustee: null_mut(),
            MultipleTrusteeOperation: 0,
            TrusteeForm: TRUSTEE_IS_SID,
            TrusteeType: TRUSTEE_IS_UNKNOWN,
            ptstrName: run.0 as _,
        };
        let mut new: *mut ACL = null_mut();
        let e = SetEntriesInAclW(1, &a, old, &mut new);
        ensure!(e == 0, "default rights: error {e}");
        let d = TOKEN_DEFAULT_DACL { DefaultDacl: new };
        let ok = SetTokenInformation(token, TokenDefaultDacl, &d as *const _ as *const c_void, size_of_val(&d) as u32);
        let failed = last("default rights");
        LocalFree(new as _);
        if ok == 0 { Err(failed) } else { Ok(()) }
    }
}

/// A token of the lower level. Everything on this computer that says nothing else refuses to be changed from there.
unsafe fn lower_token(policy: &Policy, own: HANDLE) -> Result<HANDLE> {
    levels(policy)?;
    let mut token: HANDLE = null_mut();
    // SAFETY: the results are checked.
    unsafe {
        let ok = CreateRestrictedToken(own, DISABLE_MAX_PRIVILEGE, 0, null(), 0, null(), 0, null(), &mut token);
        ensure!(ok != 0, last("restricted token"));
        lower(token)?;
    }
    Ok(token)
}

/// A token that may only write where it is named. It leaves everything readable, and programs that talk to their
/// children through named pipes, as Node.js does, cannot start any.
unsafe fn write_token(policy: &Policy, own: HANDLE) -> Result<HANDLE> {
    let mut sids = vec![];
    for p in &policy.write {
        let Ok(p) = crate::os::real(p) else { continue };
        let sid = Sid::of(&p)?;
        match grant(&p, &sid) {
            Ok(()) => sids.push(sid),
            Err(e) => eprintln!("rolica: {e:#}"),
        }
    }
    ensure!(!sids.is_empty() || policy.write.is_empty(), "no folder could be opened for writing");
    // Without this one not even the NUL device could be written to. What everybody on the
    // computer may change therefore stays open to agents as well.
    let everyone = Sid::parse("S-1-1-0")?;
    let when = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
    let run = Sid::made_from(&format!("run {} {} {when}", policy.tag, std::process::id()))?;
    // SAFETY: what the pointers lead to outlives the calls.
    unsafe {
        let mut buf = vec![];
        let logon = logon_sid(own, &mut buf);
        let mut limits: Vec<SID_AND_ATTRIBUTES> =
            sids.iter().map(|s| s.0).chain([everyone.0, run.0]).map(|s| SID_AND_ATTRIBUTES { Sid: s, Attributes: 0 }).collect();
        if !logon.is_null() {
            limits.push(SID_AND_ATTRIBUTES { Sid: logon, Attributes: 0 });
        }
        let mut token: HANDLE = null_mut();
        let ok = CreateRestrictedToken(
            own,
            DISABLE_MAX_PRIVILEGE | WRITE_RESTRICTED,
            0,
            null(),
            0,
            null(),
            limits.len() as u32,
            limits.as_ptr(),
            &mut token,
        );
        ensure!(ok != 0, last("restricted token"));
        open_own_objects(token, &run)?;
        Ok(token)
    }
}

fn confined(policy: &Policy, exe: &Path, args: &[String]) -> Result<u32> {
    // SAFETY: handles are checked before use, and what they point to outlives the calls.
    unsafe {
        let mut own: HANDLE = null_mut();
        ensure!(OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, &mut own) != 0, last("own token"));
        let token = if policy.other_way {
            write_token(policy, own)?
        } else {
            match lower_token(policy, own) {
                Ok(t) => t,
                Err(e) => {
                    eprintln!("rolica: private files are not hidden: {e:#}");
                    write_token(policy, own)?
                }
            }
        };

        let mut si: STARTUPINFOW = std::mem::zeroed();
        si.cb = size_of::<STARTUPINFOW>() as u32;
        si.dwFlags = STARTF_USESTDHANDLES;
        (si.hStdInput, si.hStdOutput, si.hStdError) =
            (GetStdHandle(STD_INPUT_HANDLE), GetStdHandle(STD_OUTPUT_HANDLE), GetStdHandle(STD_ERROR_HANDLE));
        for h in [si.hStdInput, si.hStdOutput, si.hStdError].into_iter().filter(|h| !h.is_null() && *h != INVALID_HANDLE_VALUE) {
            SetHandleInformation(h, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT);
        }
        let (exe, rest) = command_line(exe, args)?;
        let mut line = wide(format!("\"{}\" {rest}", exe.display()));
        let mut pi: PROCESS_INFORMATION = std::mem::zeroed();
        let ok = CreateProcessAsUserW(token, null(), line.as_mut_ptr(), null(), null(), 1, CREATE_UNICODE_ENVIRONMENT, null(), null(), &si, &mut pi);
        if ok == 0 {
            bail!(last(&format!("start {}", exe.display())));
        }
        WaitForSingleObject(pi.hProcess, INFINITE);
        let mut code = 1;
        GetExitCodeProcess(pi.hProcess, &mut code);
        Ok(code)
    }
}

/// Quote arguments the way the C runtime takes them apart. Batch files go through cmd, which has
/// rules of its own; what cannot be passed safely is refused. Returns the program and the rest.
fn command_line(exe: &Path, args: &[String]) -> Result<(PathBuf, String)> {
    let is = |ends: &[&str]| ends.iter().any(|e| exe.to_string_lossy().to_lowercase().ends_with(e));
    // A line for cmd itself: it takes off the outer quotes and reads the rest as it stands.
    if let (true, [switches @ .., line]) = (is(&["\\cmd.exe", "\\cmd"]), args)
        && switches.last().is_some_and(|s| s.eq_ignore_ascii_case("/c"))
    {
        return Ok((exe.into(), format!("{} \"{line}\"", switches.join(" "))));
    }
    let batch = is(&[".cmd", ".bat"]);
    let mut s = String::new();
    for a in args {
        ensure!(!batch || !a.contains(['"', '%', '\n', '\r', '!']), "this argument cannot be passed to a batch file: {a}");
        if !s.is_empty() {
            s.push(' ');
        }
        if !batch && !a.is_empty() && !a.contains([' ', '\t', '"', '\n']) {
            s.push_str(a);
            continue;
        }
        s.push('"');
        let mut slashes = 0;
        for c in a.chars() {
            match c {
                '\\' => slashes += 1,
                '"' => {
                    s.push_str(&"\\".repeat(slashes + 1));
                    slashes = 0;
                }
                _ => slashes = 0,
            }
            s.push(c);
        }
        s.push_str(&"\\".repeat(slashes));
        s.push('"');
    }
    if !batch {
        return Ok((exe.into(), s));
    }
    let cmd = crate::os::which("cmd", &std::env::var("PATH").unwrap_or_default()).context("no cmd.exe")?;
    Ok((cmd, format!("/d /s /c \"\"{}\" {s}\"", exe.display())))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn arguments_survive() {
        let line = |exe: &str, a: &[&str]| command_line(Path::new(exe), &a.iter().map(|s| s.to_string()).collect::<Vec<_>>()).map(|(_, s)| s);
        assert_eq!(line("a.exe", &["x", "a b", "q\"q", "end\\ "]).unwrap(), "x \"a b\" \"q\\\"q\" \"end\\ \"");
        assert_eq!(line("C:\\Windows\\System32\\cmd.exe", &["/d", "/s", "/c", "(echo \"a b\") 2>&1"]).unwrap(), "/d /s /c \"(echo \"a b\") 2>&1\"");
        assert!(line("a.cmd", &["%PATH%"]).is_err());
    }
}
