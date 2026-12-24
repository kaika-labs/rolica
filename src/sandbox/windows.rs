//! A job object that holds the whole process tree, and a token of its own for it. The token is on a level below that
//! of everything else the user runs, and Windows lets nobody write to what is above them. It also carries identities
//! that only agents have, by which folders with passwords and other private things refuse them. All of this has been
//! in Windows since Vista and needs no administrator.
use super::Policy;
use crate::os::{job_name, wide};
use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::{
    ffi::c_void,
    io::Error,
    os::windows::{fs::MetadataExt, process::CommandExt},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, LocalFree, SetHandleInformation},
    Security::{
        ACL, AddAccessAllowedAce, AddAccessDeniedAce, AddAce, AddMandatoryAce,
        Authorization::{
            ACCESS_MODE, ConvertSidToStringSidW, ConvertStringSidToSidW, DENY_ACCESS, EXPLICIT_ACCESS_W, GRANT_ACCESS, GetNamedSecurityInfoW,
            SE_FILE_OBJECT, SetEntriesInAclW, SetNamedSecurityInfoW, TRUSTEE_IS_SID, TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
        },
        CreateRestrictedToken, DACL_SECURITY_INFORMATION, DISABLE_MAX_PRIVILEGE, EqualSid, GetAce, GetLengthSid, GetTokenInformation, InitializeAcl,
        LABEL_SECURITY_INFORMATION, PSID, SID_AND_ATTRIBUTES, SUB_CONTAINERS_AND_OBJECTS_INHERIT, SetTokenInformation, TOKEN_ALL_ACCESS,
        TOKEN_DEFAULT_DACL, TOKEN_GROUPS, TOKEN_INFORMATION_CLASS, TOKEN_MANDATORY_LABEL, TOKEN_USER, TokenDefaultDacl, TokenGroups,
        TokenIntegrityLevel, TokenUser,
    },
    Storage::FileSystem::{
        FILE_ALL_ACCESS, FILE_ATTRIBUTE_REPARSE_POINT, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ, FILE_READ_ATTRIBUTES, READ_CONTROL, SYNCHRONIZE,
    },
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
    if probe("logon") && std::env::var_os("ROLICA_STAGE").is_none() {
        std::process::exit(other_session()? as i32);
    }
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

/// While this is tried out: the same again, in a logon session of its own.
fn other_session() -> Result<u32> {
    use windows_sys::Win32::System::Threading::{CreateProcessWithLogonW, LOGON_NETCREDENTIALS_ONLY};
    let mut env: Vec<u16> = vec![];
    for (k, v) in std::env::vars().chain([("ROLICA_STAGE".to_string(), "2".to_string())]) {
        env.extend(wide(format!("{k}={v}")));
    }
    env.push(0);
    let line = std::env::args().map(|a| format!("\"{a}\"")).collect::<Vec<_>>().join(" ");
    // SAFETY: a probe; the pointers outlive the call.
    unsafe {
        let mut si: STARTUPINFOW = std::mem::zeroed();
        si.cb = size_of::<STARTUPINFOW>() as u32;
        si.dwFlags = STARTF_USESTDHANDLES;
        (si.hStdInput, si.hStdOutput, si.hStdError) =
            (GetStdHandle(STD_INPUT_HANDLE), GetStdHandle(STD_OUTPUT_HANDLE), GetStdHandle(STD_ERROR_HANDLE));
        let mut pi: PROCESS_INFORMATION = std::mem::zeroed();
        let ok = CreateProcessWithLogonW(
            wide("agent").as_ptr(),
            wide("rolica").as_ptr(),
            wide("x").as_ptr(),
            LOGON_NETCREDENTIALS_ONLY,
            null(),
            wide(line).as_mut_ptr(),
            CREATE_UNICODE_ENVIRONMENT,
            env.as_ptr() as *const c_void,
            wide(std::env::current_dir()?).as_ptr(),
            &si,
            &mut pi,
        );
        ensure!(ok != 0, last("another session"));
        WaitForSingleObject(pi.hProcess, INFINITE);
        let mut code = 1;
        GetExitCodeProcess(pi.hProcess, &mut code);
        Ok(code)
    }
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
    /// An identity that nobody has but the tokens made here. Naming it in the rights of a folder says something
    /// about agents and nothing about the user.
    fn made_from(text: &str) -> Result<Sid> {
        let h = Sha256::digest(text.as_bytes());
        let n = |i: usize| u32::from_be_bytes([h[i], h[i + 1], h[i + 2], h[i + 3]]);
        Self::parse(&format!("S-1-5-21-{}-{}-{}-{}", n(0), n(4), n(8), n(12) | 1 << 16))
    }
    /// Who is kept out of a place, who may read it, and who may also write there.
    fn of(what: &str, path: &Path) -> Result<Sid> {
        Self::made_from(&format!("rolica {what} {}", path.to_string_lossy().to_lowercase()))
    }
}
impl Drop for Sid {
    fn drop(&mut self) {
        // SAFETY: allocated by ConvertStringSidToSidW.
        unsafe { LocalFree(self.0 as _) };
    }
}

/// What agents are refused where they have nothing to look for: everything but the names and dates of files, which
/// programs ask for on the way to a folder further in.
const CONTENTS: u32 = FILE_ALL_ACCESS & !(FILE_READ_ATTRIBUTES | READ_CONTROL | SYNCHRONIZE);
const READ: u32 = FILE_GENERIC_READ | FILE_GENERIC_EXECUTE;

/// Whether `path` says something about `sid`, by itself or because of a folder around it.
fn names(path: &Path, sid: &Sid) -> Result<bool> {
    let (mut list, mut desc): (*mut ACL, *mut c_void) = (null_mut(), null_mut());
    // SAFETY: the list lies in `desc`, which is freed after the last look at it. In an entry that allows (0) or
    // denies (1), the identity follows the header and the mask.
    unsafe {
        let e = GetNamedSecurityInfoW(
            wide(path).as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            &mut list,
            null_mut(),
            &mut desc,
        );
        ensure!(e == 0, "rights of {}: error {e}", path.display());
        let mut found = false;
        for i in 0..if list.is_null() { 0 } else { (*list).AceCount as u32 } {
            let mut ace: *mut c_void = null_mut();
            found |= GetAce(list, i, &mut ace) != 0 && *(ace as *const u8) < 2 && EqualSid((ace as *mut u8).add(8) as PSID, sid.0) != 0;
        }
        LocalFree(desc as _);
        Ok(found)
    }
}

/// Add an entry for `sid` to `path` and all that is in it, now and later. Done once per folder; it stays that way.
fn rule(path: &Path, sid: &Sid, mode: ACCESS_MODE, mask: u32) -> Result<()> {
    if names(path, sid)? {
        return Ok(());
    }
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
        let inherit = if path.is_dir() { SUB_CONTAINERS_AND_OBJECTS_INHERIT } else { 0 };
        let mut new: *mut ACL = null_mut();
        let mut e = SetEntriesInAclW(1, &entry(sid, mode, mask, inherit), old, &mut new);
        if e == 0 {
            e = SetNamedSecurityInfoW(name.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, null_mut(), null_mut(), new, null_mut());
            LocalFree(new as _);
        }
        LocalFree(desc as _);
        ensure!(e == 0, "rights of {}: error {e}", path.display());
    }
    Ok(())
}

fn entry(sid: &Sid, mode: ACCESS_MODE, mask: u32, inherit: u32) -> EXPLICIT_ACCESS_W {
    // SAFETY: a structure of numbers and pointers, all of which are set or may be zero.
    let mut a: EXPLICIT_ACCESS_W = unsafe { std::mem::zeroed() };
    (a.grfAccessPermissions, a.grfAccessMode, a.grfInheritance) = (mask, mode, inherit);
    a.Trustee = TRUSTEE_W {
        pMultipleTrustee: null_mut(),
        MultipleTrusteeOperation: 0,
        TrusteeForm: TRUSTEE_IS_SID,
        TrusteeType: TRUSTEE_IS_UNKNOWN,
        ptstrName: sid.0 as _,
    };
    a
}

/// Close a place to agents. Some files take no rights from their folder, private keys above all, and are asked one
/// by one: all of them the first time, later as many as fit into a moment.
fn hide(path: &Path) -> Result<Sid> {
    let sid = Sid::of("out", path)?;
    let mut left = if names(path, &sid)? { 500 } else { 200_000 };
    rule(path, &sid, DENY_ACCESS, CONTENTS)?;
    each(path, &mut left, &mut |p| {
        let _ = rule(p, &sid, DENY_ACCESS, CONTENTS);
    });
    Ok(sid)
}

/// Everything below a folder, but not what is only linked there.
fn each(dir: &Path, left: &mut usize, f: &mut dyn FnMut(&Path)) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if *left == 0 {
            return;
        }
        *left -= 1;
        let Ok(m) = e.metadata() else { continue };
        if m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            continue;
        }
        f(&e.path());
        if m.is_dir() {
            each(&e.path(), left, f);
        }
    }
}

/// While this is tried out: the ways that differ from the plan.
fn probe(way: &str) -> bool {
    cfg!(debug_assertions) && std::env::var("ROLICA_PROBE").is_ok_and(|v| v.split(',').any(|w| w == way))
}

/// Agents run below everything else that the user starts, and above what browsers give to web pages.
const LEVEL: u32 = 6144;
const MEDIUM: u32 = 8192;

/// Put `path`, and with a folder what is in it now and later, on a level that agents may write to. `None` takes that back.
fn label(path: &Path, level: Option<u32>) -> Result<()> {
    let name = wide(path);
    let mut room = [0u32; 32];
    let list = room.as_mut_ptr() as *mut ACL;
    // SAFETY: the list has room for one short entry and outlives the calls.
    unsafe {
        ensure!(InitializeAcl(list, size_of_val(&room) as u32, 2) != 0, last("a label"));
        if let Some(level) = level {
            let sid = Sid::parse(&format!("S-1-16-{level}"))?;
            let inherit = if path.is_dir() { SUB_CONTAINERS_AND_OBJECTS_INHERIT } else { 0 };
            const NO_WRITE_UP: u32 = 1;
            ensure!(AddMandatoryAce(list, 2, inherit, NO_WRITE_UP, sid.0) != 0, last("a label"));
        }
        let set = || SetNamedSecurityInfoW(name.as_ptr(), SE_FILE_OBJECT, LABEL_SECURITY_INFORMATION, null_mut(), null_mut(), null_mut(), list);
        let mut e = set();
        if e == 5 {
            rule(path, &user_sid()?, GRANT_ACCESS, FILE_ALL_ACCESS)?;
            e = set();
        }
        // Disks without rights, such as a memory stick, refuse nothing to anybody.
        ensure!(matches!(e, 0 | 1 | 50), "label of {}: error {e}", path.display());
    }
    Ok(())
}

/// The level of `path`, which is the ordinary one where nothing is said.
fn level(path: &Path) -> u32 {
    let (mut list, mut desc): (*mut ACL, *mut c_void) = (null_mut(), null_mut());
    // SAFETY: the list lies in `desc`, which is freed after the last look at it. A label (0x11) holds an identity
    // whose one number, after eight bytes, is the level.
    unsafe {
        let what = LABEL_SECURITY_INFORMATION;
        if GetNamedSecurityInfoW(wide(path).as_ptr(), SE_FILE_OBJECT, what, null_mut(), null_mut(), null_mut(), &mut list, &mut desc) != 0 {
            return MEDIUM;
        }
        let mut found = MEDIUM;
        for i in 0..if list.is_null() { 0 } else { (*list).AceCount as u32 } {
            let mut ace: *mut c_void = null_mut();
            if GetAce(list, i, &mut ace) != 0 && *(ace as *const u8) == 0x11 {
                found = *(ace as *const u32).add(4);
            }
        }
        LocalFree(desc as _);
        found
    }
}

/// Open a place for writing. A program with a lower level than usual would run with fewer rights for the user, too,
/// so in the user's own folders programs keep theirs.
fn open(path: &Path, own: bool) -> Result<()> {
    if level(path) == LEVEL {
        return Ok(());
    }
    label(path, Some(LEVEL))?;
    if !own && path.is_dir() {
        each(path, &mut 200_000, &mut |p| {
            let ends = |e: &str| p.extension().is_some_and(|x| x.eq_ignore_ascii_case(e));
            if ["exe", "com", "scr"].iter().any(|e| ends(e)) {
                let _ = label(p, Some(MEDIUM));
            }
        });
    }
    Ok(())
}

/// Take back what `open` did in folders of the user that agents worked in directly.
pub fn give_back(paths: &[PathBuf]) {
    for p in paths.iter().filter(|p| level(p) == LEVEL) {
        if let Err(e) = label(p, None) {
            tracing::warn!("{e:#}");
        }
    }
}

/// Prepare the folders, and say by which identities an agent of this policy is known there.
fn places(policy: &Policy) -> Result<Vec<Sid>> {
    let real = |v: &[PathBuf]| -> Vec<PathBuf> { v.iter().filter_map(|p| crate::os::real(p).ok()).collect() };
    let (write, reveal, hidden) = (real(&policy.write), real(&policy.reveal), real(&policy.hidden));
    let inside = |p: &Path| hidden.iter().any(|h| p != h && p.starts_with(h));
    let mut out = vec![];
    // SAFETY: the handle is checked, and closed after the last use.
    unsafe {
        // Two runs that begin at the same moment must not undo what the other one says.
        let turn = CreateMutexW(null(), 0, wide("Local\\rolica-places").as_ptr());
        let mine = !turn.is_null() && WaitForSingleObject(turn, 600_000) == 0;
        let r = (|| -> Result<()> {
            for h in hidden.iter().filter(|h| !write.contains(h) && !reveal.contains(h)) {
                out.push(hide(h)?);
                if write.iter().any(|w| w.starts_with(h)) {
                    // On a second disk, people own what they made without the right to change its level. Said here, below
                    // the refusal, it does not let one agent into the folder of another.
                    rule(h, &user_sid()?, GRANT_ACCESS, FILE_ALL_ACCESS)?;
                }
            }
            for p in &write {
                if inside(p) {
                    // Whoever owns a file may change its rights, and all agents are the same user.
                    rule(p, &Sid::parse("S-1-3-4")?, GRANT_ACCESS, READ_CONTROL)?;
                }
                open(p, inside(p))?;
            }
            for (list, what, mask) in [(&write, "write", FILE_ALL_ACCESS), (&reveal, "read", READ)] {
                for p in list.iter().filter(|p| inside(p)) {
                    let sid = Sid::of(what, p)?;
                    rule(p, &sid, GRANT_ACCESS, mask)?;
                    out.push(sid);
                }
            }
            Ok(())
        })();
        if mine {
            ReleaseMutex(turn);
        }
        if !turn.is_null() {
            CloseHandle(turn);
        }
        r?;
    }
    Ok(out)
}

pub fn prepare(policy: &Policy) {
    if let Err(e) = places(policy) {
        tracing::warn!("private folders: {e:#}");
    }
}

/// What a token says about itself, in a buffer as large and as aligned as it needs.
unsafe fn about(token: HANDLE, what: TOKEN_INFORMATION_CLASS) -> Result<Vec<u64>> {
    let mut n = 0u32;
    // SAFETY: the first call only asks for the size.
    unsafe {
        GetTokenInformation(token, what, null_mut(), 0, &mut n);
        let mut buf = vec![0u64; n as usize / 8 + 1];
        ensure!(GetTokenInformation(token, what, buf.as_mut_ptr() as _, n, &mut n) != 0, last("own token"));
        Ok(buf)
    }
}

/// The user's own identity.
fn user_sid() -> Result<Sid> {
    // SAFETY: the handle is checked, and the identity is copied out of the buffer as text.
    unsafe {
        let mut token: HANDLE = null_mut();
        ensure!(OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, &mut token) != 0, last("own token"));
        let buf = about(token, TokenUser);
        CloseHandle(token);
        let mut text = null_mut();
        ensure!(ConvertSidToStringSidW((*(buf?.as_ptr() as *const TOKEN_USER)).User.Sid, &mut text) != 0, last("own identity"));
        let len = (0..).take_while(|i| *text.add(*i) != 0).count();
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
        LocalFree(text as _);
        Sid::parse(&s)
    }
}

/// The token of an agent: the user, on a lower level, and with the identities of its places.
///
/// Whoever has a token with a second list of identities needs the consent of both lists. The second one repeats the
/// first, so it changes nothing by itself; but it also holds the identities from `places`, and those are refused, or
/// let in, where the folders name them.
unsafe fn token(policy: &Policy) -> Result<HANDLE> {
    let places = places(policy)?;
    let agent = Sid::made_from("rolica agent")?;
    let when = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
    let run = Sid::made_from(&format!("rolica run {} {} {when}", policy.tag, std::process::id()))?;
    // SAFETY: handles are checked before use, and what the pointers lead to outlives the calls.
    unsafe {
        let mut own: HANDLE = null_mut();
        ensure!(OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, &mut own) != 0, last("own token"));
        let (user, groups) = (about(own, TokenUser)?, about(own, TokenGroups)?);
        let user = (*(user.as_ptr() as *const TOKEN_USER)).User.Sid;
        let g = &*(groups.as_ptr() as *const TOKEN_GROUPS);
        const ENABLED: u32 = 4;
        const ONLY_REFUSED: u32 = 0x10;
        const A_LEVEL: u32 = 0x20;
        let groups = std::slice::from_raw_parts(g.Groups.as_ptr(), g.GroupCount as usize);
        let groups = groups.iter().filter(|g| g.Attributes & (ENABLED | ONLY_REFUSED | A_LEVEL) == ENABLED).map(|g| g.Sid);
        let known: Vec<SID_AND_ATTRIBUTES> = std::iter::once(user)
            .chain(groups)
            .chain(places.iter().map(|s| s.0))
            .chain([agent.0, run.0])
            .map(|s| SID_AND_ATTRIBUTES { Sid: s, Attributes: 0 })
            .collect();
        let mut token: HANDLE = null_mut();
        let known = if probe("one-list") { vec![] } else { known };
        let known: Vec<_> = known
            .into_iter()
            .chain(
                probe("restricted")
                    .then(|| SID_AND_ATTRIBUTES { Sid: Sid::parse("S-1-5-12").map(|s| std::mem::ManuallyDrop::new(s).0).unwrap(), Attributes: 0 }),
            )
            .collect();
        let off =
            if probe("bits") { ["S-1-2-0", "S-1-2-1", "S-1-5-15", "S-1-5-64-10", "S-1-5-113", "S-1-5-114", "S-1-5-32-544"].as_slice() } else { &[] };
        let off = off.iter().map(|s| Sid::parse(s)).collect::<Result<Vec<_>>>()?;
        let off: Vec<_> = off.iter().map(|s| SID_AND_ATTRIBUTES { Sid: s.0, Attributes: 0 }).collect();
        let ok = CreateRestrictedToken(
            own,
            DISABLE_MAX_PRIVILEGE,
            off.len() as u32,
            if off.is_empty() { null() } else { off.as_ptr() },
            0,
            null(),
            known.len() as u32,
            if known.is_empty() { null() } else { known.as_ptr() },
            &mut token,
        );
        ensure!(ok != 0, last("restricted token"));

        if probe("bits") {
            let o = windows_sys::Win32::Security::TOKEN_OWNER { Owner: user };
            let what = windows_sys::Win32::Security::TokenOwner;
            ensure!(SetTokenInformation(token, what, &o as *const _ as *const c_void, size_of_val(&o) as u32) != 0, last("owner"));
        }

        // Processes, and what they open for each other, belong to this run: no other agent may reach into them.
        let old = about(token, TokenDefaultDacl)?;
        let old = (*(old.as_ptr() as *const TOKEN_DEFAULT_DACL)).DefaultDacl;
        if !old.is_null() && !probe("usual-rights") {
            let mut list = vec![0u32; (*old).AclSize as usize / 4 + 64];
            let new = list.as_mut_ptr() as *mut ACL;
            const GENERIC_ALL: u32 = 0x1000_0000;
            ensure!(InitializeAcl(new, list.len() as u32 * 4, 2) != 0, last("default rights"));
            ensure!(AddAccessAllowedAce(new, 2, GENERIC_ALL, run.0) != 0, last("default rights"));
            if probe("bits") {
                ensure!(AddAccessAllowedAce(new, 2, GENERIC_ALL, user) != 0, last("default rights"));
            }
            ensure!(AddAccessDeniedAce(new, 2, GENERIC_ALL, agent.0) != 0, last("default rights"));
            for i in 0..(*old).AceCount as u32 {
                let mut ace: *mut c_void = null_mut();
                if GetAce(old, i, &mut ace) != 0 {
                    let size = *(ace as *const u16).add(1) as u32;
                    ensure!(AddAce(new, 2, u32::MAX, ace, size) != 0, last("default rights"));
                }
            }
            let d = TOKEN_DEFAULT_DACL { DefaultDacl: new };
            let ok = SetTokenInformation(token, TokenDefaultDacl, &d as *const _ as *const c_void, size_of_val(&d) as u32);
            ensure!(ok != 0, last("default rights"));
        }

        let level = Sid::parse(&format!("S-1-16-{}", if probe("own-level") { 7001 } else { LEVEL }))?;
        let how = if probe("as-group") { A_LEVEL | 0x47 } else { A_LEVEL };
        let l = TOKEN_MANDATORY_LABEL { Label: SID_AND_ATTRIBUTES { Sid: level.0, Attributes: how } };
        let size = size_of_val(&l) as u32 + GetLengthSid(level.0);
        ensure!(probe("same-level") || SetTokenInformation(token, TokenIntegrityLevel, &l as *const _ as *const c_void, size) != 0, last("level"));
        Ok(token)
    }
}

fn confined(policy: &Policy, exe: &Path, args: &[String]) -> Result<u32> {
    // SAFETY: handles are checked before use, and what they point to outlives the calls.
    unsafe {
        let token = token(policy)?;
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
        let ok = CreateProcessAsUserW(
            token,
            null(),
            line.as_mut_ptr(),
            null(),
            null(),
            1,
            CREATE_UNICODE_ENVIRONMENT | if probe("bits") { windows_sys::Win32::System::Threading::CREATE_NO_WINDOW } else { 0 },
            null(),
            null(),
            &si,
            &mut pi,
        );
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
