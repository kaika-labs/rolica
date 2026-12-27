//! A job object that holds the whole process tree, and a token of its own for it. The token is on a level below that
//! of everything else the user runs, and Windows lets nobody write to what is above them. Private folders are marked
//! so that nobody on a lower level may read them either. All of this needs no administrator.
//!
//! That separates agents from the user but not from each other. For that, each of them gives up some groups that every
//! user is in and that hardly anything asks for, always in a different combination, and the folders of an agent say
//! which combination they are for. (A token with a second list of identities would be simpler, but Windows' own
//! encryption refuses those, and with them `curl`, .NET and `cargo` could not open any page.)
use super::Policy;
use crate::os::{job_name, wide};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    ffi::c_void,
    io::Error,
    os::windows::{fs::MetadataExt, process::CommandExt},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, LocalFree, SetHandleInformation},
    Security::{
        ACL,
        Authorization::{
            ConvertSecurityDescriptorToStringSecurityDescriptorW, ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
            ConvertStringSidToSidW, GetNamedSecurityInfoW, SE_FILE_OBJECT, SetNamedSecurityInfoW,
        },
        CreateRestrictedToken, DACL_SECURITY_INFORMATION, DISABLE_MAX_PRIVILEGE, GetLengthSid, GetSecurityDescriptorDacl, GetSecurityDescriptorSacl,
        GetTokenInformation, LABEL_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION, PSID, SID_AND_ATTRIBUTES, SetTokenInformation,
        TOKEN_ALL_ACCESS, TOKEN_DEFAULT_DACL, TOKEN_GROUPS, TOKEN_INFORMATION_CLASS, TOKEN_MANDATORY_LABEL, TOKEN_OWNER, TOKEN_USER,
        TokenDefaultDacl, TokenGroups, TokenIntegrityLevel, TokenOwner, TokenUser, UNPROTECTED_DACL_SECURITY_INFORMATION,
    },
    Storage::FileSystem::{FILE_ATTRIBUTE_REPARSE_POINT, SYNCHRONIZE},
    System::{
        Console::{GetConsoleMode, GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE},
        Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS},
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
        },
        Threading::{
            CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateMutexW, CreateProcessAsUserW, GetCurrentProcess, GetExitCodeProcess, INFINITE,
            OpenMutexW, OpenProcess, OpenProcessToken, PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOW, SYNCHRONIZATION_SYNCHRONIZE,
            WaitForSingleObject,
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
    let code = confined(policy, &exe, args)?;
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
}
impl Drop for Sid {
    fn drop(&mut self) {
        // SAFETY: allocated by ConvertStringSidToSidW.
        unsafe { LocalFree(self.0 as _) };
    }
}

/// Text that Windows allocated.
unsafe fn take(text: *mut u16) -> String {
    // SAFETY: the caller has a text that ends with a NUL and gives it away.
    unsafe {
        let len = (0..).take_while(|i| *text.add(*i) != 0).count();
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
        LocalFree(text as _);
        s
    }
}

/// Rights in the way Windows writes them down (SDDL), taken apart: who may do what, and the level of the place.
#[derive(Default, Debug)]
struct Rights {
    /// Takes nothing from the folder around it.
    alone: bool,
    /// No list at all: everybody may do everything.
    open: bool,
    who: Vec<String>,
    level: Vec<String>,
}

/// Whether an entry has one of the flags that come in pairs of letters, such as ID: taken from the folder around it.
fn flag(entry: &str, f: &str) -> bool {
    entry.split(';').nth(1).is_some_and(|all| all.as_bytes().chunks(2).any(|c| c == f.as_bytes()))
}

impl Rights {
    fn parse(text: &str) -> Rights {
        let (mut r, mut in_level, mut depth, mut from) = (Rights::default(), false, 0, 0);
        for (i, c) in text.char_indices() {
            match c {
                '(' => {
                    if depth == 0 {
                        from = i;
                    }
                    depth += 1;
                }
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        if in_level { &mut r.level } else { &mut r.who }.push(text[from..=i].into());
                    }
                }
                ':' if depth == 0 => in_level = text[..i].ends_with('S'),
                'P' if depth == 0 && !in_level => r.alone = true,
                _ => {}
            }
        }
        r.open = text.starts_with("D:NO_ACCESS_CONTROL");
        r
    }
    fn of(path: &Path) -> Result<Rights> {
        let mut desc: *mut c_void = null_mut();
        let what = DACL_SECURITY_INFORMATION | LABEL_SECURITY_INFORMATION;
        // SAFETY: the description is freed after it was turned into text.
        unsafe {
            let e = GetNamedSecurityInfoW(wide(path).as_ptr(), SE_FILE_OBJECT, what, null_mut(), null_mut(), null_mut(), null_mut(), &mut desc);
            if matches!(e, 1 | 50) {
                // A disk without rights.
                return Ok(Rights { open: true, ..Default::default() });
            }
            ensure!(e == 0, "rights of {}: error {e}", path.display());
            let mut text = null_mut();
            let ok = ConvertSecurityDescriptorToStringSecurityDescriptorW(desc, 1, what, &mut text, null_mut());
            LocalFree(desc as _);
            ensure!(ok != 0, last("rights as text"));
            Ok(Self::parse(&take(text)))
        }
    }
    /// What is said about this place itself and not about one around it.
    fn own(&self) -> impl Iterator<Item = &String> {
        self.who.iter().filter(|e| !flag(e, "ID"))
    }
    /// The entry that sets the level; without one it is the ordinary level.
    fn effective(&self) -> &str {
        self.level.iter().find(|e| !flag(e, "IO")).map_or("", |e| e)
    }
    fn hidden(&self) -> bool {
        self.effective().split(';').nth(2).is_some_and(|r| r.contains("NR"))
    }
    fn lowered(&self) -> bool {
        self.effective().contains(LEVEL)
    }
}

/// A description that Windows made from text.
struct Described(*mut c_void);
impl Described {
    fn parse(text: &str) -> Result<Described> {
        let mut d = null_mut();
        // SAFETY: the text ends with a NUL and the result is freed on drop.
        let ok = unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(wide(text).as_ptr(), 1, &mut d, null_mut()) };
        ensure!(ok != 0, last(text));
        Ok(Described(d))
    }
    /// The lists of who may do what, and of the level. They live as long as this.
    fn lists(&self) -> (*mut ACL, *mut ACL) {
        let (mut there, mut usual, mut who, mut level) = (0, 0, null_mut(), null_mut());
        // SAFETY: the description is valid, and a list that is not there stays null.
        unsafe {
            GetSecurityDescriptorDacl(self.0, &mut there, &mut who, &mut usual);
            GetSecurityDescriptorSacl(self.0, &mut there, &mut level, &mut usual);
        }
        (who, level)
    }
    /// As Windows would write it, to compare it with what it says about a file.
    fn text(&self) -> Result<Rights> {
        let mut text = null_mut();
        let what = DACL_SECURITY_INFORMATION | LABEL_SECURITY_INFORMATION;
        // SAFETY: the description is valid, and the text is freed by `take`.
        unsafe {
            ensure!(ConvertSecurityDescriptorToStringSecurityDescriptorW(self.0, 1, what, &mut text, null_mut()) != 0, last("rights as text"));
            Ok(Rights::parse(&take(text)))
        }
    }
}
impl Drop for Described {
    fn drop(&mut self) {
        // SAFETY: allocated by the conversion.
        unsafe { LocalFree(self.0 as _) };
    }
}

/// Say who may do what in `path` ("D:"), and on which level it is ("S:"), there and in everything it holds.
fn say(path: &Path, text: &str) -> Result<()> {
    #[cfg(debug_assertions)]
    if std::env::var_os("ROLICA_SAY").is_some() {
        eprintln!("rights of {}: {text}", path.display());
    }
    // A list that is missing would let everybody do everything; an empty one says nothing.
    let mut empty = ACL { AclRevision: 2, Sbz1: 0, AclSize: size_of::<ACL>() as u16, AceCount: 0, Sbz2: 0 };
    // Only folders have something to hand on.
    let text = if path.is_dir() { text.to_string() } else { text.replace(";OICI;", ";;") };
    let d = Described::parse(&text)?;
    let (who, level) = d.lists();
    let (who, level) = (if who.is_null() { &mut empty } else { who }, if level.is_null() { &mut empty } else { level });
    let mut what = 0;
    if text.contains("D:") {
        what |= DACL_SECURITY_INFORMATION;
        what |= if text.contains("D:P") { PROTECTED_DACL_SECURITY_INFORMATION } else { UNPROTECTED_DACL_SECURITY_INFORMATION };
    }
    if text.contains("S:") {
        what |= LABEL_SECURITY_INFORMATION;
    }
    // SAFETY: the lists live as long as `d`.
    let set = || unsafe { SetNamedSecurityInfoW(wide(path).as_ptr(), SE_FILE_OBJECT, what, null_mut(), null_mut(), who, level) };
    let mut e = set();
    if e == 5 && !text.contains("D:") {
        // On a second disk, people own what they made without the right to change its level. They may give it to themselves.
        let r = Rights::of(path)?;
        if !r.open {
            allow(path, &r, &me()?.user)?;
            e = set();
        }
    }
    // Disks without rights, such as a memory stick, refuse nothing to anybody.
    ensure!(matches!(e, 0 | 1 | 50), "rights of {}: error {e}", path.display());
    Ok(())
}

/// The user may do everything in `path`, in addition to what is said there.
fn allow(path: &Path, r: &Rights, user: &str) -> Result<()> {
    let own: String = r.own().cloned().collect();
    say(path, &format!("D:{}{own}(A;OICI;FA;;;{user})", if r.alone { "P" } else { "" }))
}

/// Everything below a folder, but not what is only linked there, nor what is in a folder for which `f` says no.
fn each(dir: &Path, left: &mut usize, f: &mut dyn FnMut(&Path) -> bool) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if *left == 0 {
            return;
        }
        *left -= 1;
        let Ok(m) = e.metadata() else { continue };
        if m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 && f(&e.path()) && m.is_dir() {
            each(&e.path(), left, f);
        }
    }
}

/// Agents run below everything else that the user starts, and above what browsers give to web pages.
const LEVEL: &str = "S-1-16-6144";
const LOWERED: &str = "S:(ML;OICI;NW;;;S-1-16-6144)";
const READABLE: &str = "S:(ML;OICI;NW;;;ME)";
const HIDDEN: &str = "S:(ML;OICI;NWNRNX;;;ME)";
/// For a folder on the way to one that agents may open: it can be passed, and its other contents are hidden.
const PASSED: &str = "S:(ML;OICIIO;NWNRNX;;;ME)";

/// Close a place to agents, but for the way to what is `open` further in. This also holds for files that take no other
/// rights from their folder, as private keys do.
fn hide(path: &Path, open: &[&PathBuf]) -> Result<()> {
    let r = Rights::of(path)?;
    let inner: Vec<_> = open.iter().filter(|o| o.starts_with(path) && **o != path).collect();
    let passed = |r: &Rights| !r.hidden() && r.level.iter().any(|e| !flag(e, "ID") && flag(e, "IO") && e.contains("NR"));
    if !(r.hidden() || passed(&r)) {
        say(path, if inner.is_empty() { HIDDEN } else { PASSED })?;
    }
    for o in inner {
        for a in o.ancestors().skip(1).take_while(|a| a.starts_with(path)) {
            if !passed(&Rights::of(a)?) {
                say(a, PASSED)?;
            }
        }
    }
    Ok(())
}

/// Open a folder of the user for writing. A program on a lower level would run with fewer rights for the user, too; in
/// folders that stay open, those that are there already keep theirs, and agents cannot change them.
fn lend(path: &Path, kept: bool, me: &Me) -> Result<()> {
    let r = Rights::of(path)?;
    let all = Described::parse(&format!("D:(A;;FA;;;{})", me.user))?.text()?.who.concat();
    let own = r.who.iter().any(|e| e.starts_with("(A;") && !flag(e, "IO") && e.split(';').skip(2).eq(all.split(';').skip(2)));
    if me.groups.iter().any(|g| g == ADMINISTRATORS[0]) && !r.open && !own {
        // Started as an administrator, Rolica sees folders that are open to nobody else, and no agent is one.
        allow(path, &r, &me.user)?;
    }
    if r.lowered() {
        return Ok(());
    }
    say(path, LOWERED)?;
    if kept && path.is_dir() {
        each(path, &mut 200_000, &mut |p| {
            let ends = |e: &str| p.extension().is_some_and(|x| x.eq_ignore_ascii_case(e));
            if ["exe", "com", "scr"].iter().any(|e| ends(e)) {
                let _ = say(p, READABLE);
            }
            true
        });
    }
    Ok(())
}

/// Take back what was said about the level of a folder of the user.
fn take_back(path: &Path) {
    let said = || -> Result<()> {
        if path.exists() && Rights::of(path)?.level.iter().any(|e| !flag(e, "ID")) {
            say(path, "S:")?;
        }
        Ok(())
    };
    if let Err(e) = said() {
        tracing::warn!("{e:#}");
    }
}

/// The user as Windows knows them.
struct Me {
    user: String,
    /// The groups they are in here and now.
    groups: Vec<String>,
}

fn me() -> Result<Me> {
    // SAFETY: the handle is checked, and what is needed is copied out of the buffers as text.
    unsafe {
        let mut token: HANDLE = null_mut();
        ensure!(OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, &mut token) != 0, last("own token"));
        let (user, groups) = (about(token, TokenUser), about(token, TokenGroups));
        CloseHandle(token);
        let (user, groups) = (user?, groups?);
        let text = |sid: PSID| {
            let mut t = null_mut();
            ensure!(ConvertSidToStringSidW(sid, &mut t) != 0, last("identity"));
            Ok(take(t))
        };
        let g = &*(groups.as_ptr() as *const TOKEN_GROUPS);
        const ENABLED: u32 = 4;
        let all = std::slice::from_raw_parts(g.Groups.as_ptr(), g.GroupCount as usize);
        let groups = all.iter().filter(|g| g.Attributes & ENABLED != 0).map(|g| text(g.Sid)).collect::<Result<_>>()?;
        Ok(Me { user: text((*(user.as_ptr() as *const TOKEN_USER)).User.Sid)?, groups })
    }
}

/// Everybody who signs in to Windows is in this group, "This Organization". Agents are not, which tells them from the user.
const PEOPLE: &str = "S-1-5-15";
/// Groups about the way somebody signed in: at the computer itself, with which kind of account, from afar.
const SIGNS: [&str; 8] = ["S-1-2-0", "S-1-2-1", "S-1-5-113", "S-1-5-64-10", "S-1-5-64-36", "S-1-18-1", "S-1-18-2", "S-1-5-14"];
const ADMINISTRATORS: [&str; 2] = ["S-1-5-32-544", "S-1-5-114"];

/// What is open to which agents. Each combination of `signs` that can be given up is a mark, and agents with the same
/// places share one. It is written down, so that what an agent leaves behind is closed before another one gets its mark.
#[derive(Default, Serialize, Deserialize)]
struct Book {
    signs: Vec<String>,
    /// The latest last.
    holders: Vec<Holder>,
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Holder {
    id: String,
    mark: usize,
    /// Whether it may also write there.
    places: BTreeMap<PathBuf, bool>,
}

impl Holder {
    fn name(home: &Path, id: &str) -> Vec<u16> {
        wide(format!("Global\\rolica-{}-{id}", short(&home.to_string_lossy().to_lowercase())))
    }
    /// Whether one of its processes is still there.
    fn lives(&self, home: &Path) -> bool {
        // SAFETY: the handle is checked and closed.
        unsafe {
            let h = OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, 0, Self::name(home, &self.id).as_ptr());
            !h.is_null() && CloseHandle(h) != 0
        }
    }
}

fn short(text: &str) -> String {
    Sha256::digest(text.as_bytes())[..8].iter().map(|b| format!("{b:02x}")).collect()
}

/// The condition under which an entry holds for the agents of one mark.
fn only(signs: &[String], mark: usize) -> String {
    let all = signs.iter().enumerate().map(|(i, s)| format!(" && {}Member_of {{SID({s})}}", if mark >> i & 1 == 0 { "" } else { "Not_" }));
    format!("(Not_Member_of {{SID({PEOPLE})}}{})", all.collect::<String>())
}

impl Book {
    fn at(home: &Path) -> PathBuf {
        home.join("places.json")
    }

    /// Make a place in Rolica's own folder say what the book says.
    fn write(&self, place: &Path, user: &str) -> Result<()> {
        if !place.exists() {
            return Ok(());
        }
        let mut marks: BTreeMap<usize, bool> = BTreeMap::new();
        for (mark, w) in self.holders.iter().filter_map(|h| Some((h.mark, *h.places.get(place)?))) {
            *marks.entry(mark).or_default() |= w;
        }
        let mut text = "D:".to_string();
        for (mark, w) in &marks {
            text += &format!("(XA;OICI;{};;;{user};{})", if *w { "FA" } else { "FRFX" }, only(&self.signs, *mark));
        }
        if !marks.is_empty() {
            // Otherwise whoever owns a file may change its rights, and all agents are the same user.
            text += "(A;OICI;RC;;;OW)";
        }
        text += if marks.values().any(|w| *w) { LOWERED } else { "S:" };
        settle(place, &text)
    }

    /// Forget what those who are gone had, where `gone` says so, and close it.
    fn close(&mut self, home: &Path, user: &str, gone: impl Fn(&Holder, &Path) -> bool) -> Result<()> {
        let mut closed = vec![];
        for h in &mut self.holders {
            if h.places.keys().any(|p| gone(h, p)) && !h.lives(home) {
                let id = h.clone();
                h.places.retain(|p, _| {
                    !gone(&id, p) || {
                        closed.push(p.clone());
                        false
                    }
                });
            }
        }
        self.holders.retain(|h| !h.places.is_empty());
        for p in closed {
            if p.starts_with(home) {
                self.write(&p, user)?;
            } else if !self.holders.iter().any(|h| h.places.contains_key(&p)) {
                take_back(&p);
            }
        }
        Ok(())
    }

    /// The mark for whoever `id` is, and nobody else as long as there are enough.
    fn mark(&self, id: &str, home: &Path) -> usize {
        if let Some(h) = self.holders.iter().find(|h| h.id == id) {
            return h.mark;
        }
        let all = 1 << self.signs.len();
        let last_use = |m: usize| self.holders.iter().rposition(|h| h.mark == m);
        let taken = |m: usize| self.holders.iter().filter(|h| h.mark == m && h.lives(home)).count();
        (0..all).min_by_key(|m| (taken(*m), last_use(*m))).unwrap_or(0)
    }
}

/// Say it if that is not what is said already: it can take long, as every file further in hears of it.
fn settle(place: &Path, text: &str) -> Result<()> {
    if says(place, text)? { Ok(()) } else { say(place, text) }
}
fn says(place: &Path, text: &str) -> Result<bool> {
    let (is, wanted) = (Rights::of(place)?, Described::parse(text)?.text()?);
    let plain = |e: &String| if place.is_dir() { e.clone() } else { e.replacen(";OICI;", ";;", 1) };
    let same_who = is.alone == wanted.alone && is.own().cloned().eq(wanted.who.iter().map(plain));
    let own_level: Vec<_> = is.level.iter().filter(|e| !flag(e, "ID")).cloned().collect();
    Ok(same_who && own_level.iter().cloned().eq(wanted.level.iter().map(plain)))
}

/// Only the user, and Windows itself, get into Rolica's folder. Agents may ask for the dates of a file whose name they
/// know, as programs do on the way to a folder further in.
fn guard(home: &Path, me: &Me) -> Result<()> {
    let user = &me.user;
    if !me.groups.iter().any(|g| g == PEOPLE) {
        // Without the group that tells them from agents, the user would be shut out as well.
        settle(home, &format!("D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;{user})"))?;
        bail!("this way of signing in to Windows does not allow to tell agents from the user");
    }
    let text = format!("D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(XA;OICI;FA;;;{user};(Member_of {{SID({PEOPLE})}}))(A;OICI;0x120080;;;{user})");
    if Rights::of(home)?.alone {
        return settle(home, &text);
    }
    settle(home, &text)?;
    // What is in there takes its rights from here, and only from here.
    let mut all = usize::MAX;
    each(home, &mut all, &mut |p| {
        if Rights::of(p).is_ok_and(|r| r.alone || r.own().next().is_some()) {
            let _ = say(p, "D:");
        }
        true
    });
    Ok(())
}

/// What was moved into a folder for all agents still has the rights of where it was unpacked: they see that it is there
/// and cannot open it. The CLI itself runs, as Rolica starts it, but not the programs that the CLI brings along.
fn welcome(place: &Path, user: &str) -> Result<()> {
    let all = Described::parse(&format!("D:(A;;FRFX;;;{user})"))?.text()?.who.concat();
    let open = |p: &Path| Rights::of(p).is_ok_and(|r| r.who.iter().any(|e| e.starts_with("(A;") && e.split(';').skip(2).eq(all.split(';').skip(2))));
    // Each tool has a folder, and in there one for each version.
    each(place, &mut 2_000, &mut |p| {
        if !open(p) {
            let _ = say(p, "D:");
        }
        p.parent() == Some(place)
    });
    Ok(())
}

/// Only one process at a time changes the rights of places. The lock ends with the file, or with the process.
fn turn(home: &Path) -> Result<std::fs::File> {
    let f = std::fs::File::options().create(true).truncate(false).write(true).open(home.join("places.lock"))?;
    f.lock()?;
    Ok(f)
}

/// The groups that tell the agents of this policy from the user and from other agents.
struct Mark {
    user: String,
    signs: Vec<String>,
    mark: usize,
}

/// Prepare the folders for an agent. With `stay`, they are its own until this process ends.
fn places(policy: &Policy, stay: bool) -> Result<Mark> {
    let real = |v: &[PathBuf]| -> Vec<PathBuf> { v.iter().filter_map(|p| crate::os::real(p).ok()).collect() };
    let (write, reveal, hidden) = (real(&policy.write), real(&policy.reveal), real(&policy.hidden));
    let home = crate::os::real(&policy.home).context("no folder for the agents")?;
    let me = me()?;
    let user = me.user.clone();
    let turn = turn(&home)?;
    guard(&home, &me)?;
    let common: BTreeMap<PathBuf, bool> = policy.common.iter().filter_map(|(p, w)| Some((crate::os::real(p).ok()?, *w))).collect();
    for (p, w) in &common {
        settle(p, &format!("D:(A;OICI;{};;;{user}){}", if *w { "FA" } else { "FRFX" }, if *w { LOWERED } else { "S:" }))?;
        if !w {
            welcome(p, &user)?;
        }
    }
    let mut book: Book = std::fs::read(Book::at(&home)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let signs: Vec<String> = SIGNS.iter().filter(|s| me.groups.iter().any(|g| g == *s)).take(5).map(|s| s.to_string()).collect();
    if book.signs != signs {
        book.close(&home, &user, |_, _| true)?;
        book.signs = signs;
    }
    let mut own: BTreeMap<PathBuf, bool> = reveal.iter().map(|p| (p.clone(), false)).collect();
    own.extend(write.iter().map(|p| (p.clone(), true)));
    own.retain(|p, _| !common.contains_key(p));
    let id = short(&serde_json::to_string(&(&own, &hidden))?);
    let mark = book.mark(&id, &home);
    if stay {
        // SAFETY: held until this process ends, on purpose; that is how others know that it is there.
        ensure!(!unsafe { CreateMutexW(null(), 0, Holder::name(&home, &id).as_ptr()) }.is_null(), last("own name"));
    }

    // Nobody new may find what somebody else left open: not in Rolica's folder under the same mark, nor in a folder
    // of the user that is hidden from them.
    for h in book.holders.iter_mut().filter(|h| h.id != id && h.mark == mark && !h.lives(&home)) {
        h.places.retain(|p, _| !own.contains_key(p));
    }
    let covered = |p: &Path| hidden.iter().any(|h| p.starts_with(h));
    book.close(&home, &user, |h, p| {
        h.id != id && !own.contains_key(p) && if p.starts_with(&home) { h.mark == mark || !p.exists() } else { covered(p) }
    })?;
    book.holders.retain(|h| h.id != id);
    if stay {
        book.holders.push(Holder { id, mark, places: own.clone() });
    }
    // Before anything is opened: if this ends halfway, the next one knows what to close.
    crate::os::write_private(&Book::at(&home), &serde_json::to_vec_pretty(&book)?)?;

    let used: Vec<PathBuf> = book.holders.iter().flat_map(|h| h.places.keys()).filter(|p| !p.starts_with(&home)).cloned().collect();
    let used: Vec<&PathBuf> = used.iter().collect();
    for h in hidden.iter().filter(|h| !h.starts_with(&home) && !used.contains(h)) {
        hide(h, &used)?;
    }
    for (p, w) in &own {
        if p.starts_with(&home) {
            book.write(p, &user)?;
        } else if *w {
            lend(p, policy.kept.iter().any(|k| crate::os::real(k).is_ok_and(|k| k == *p)), &me)?;
        } else if Rights::of(p)?.hidden() {
            say(p, READABLE)?;
        }
    }
    drop(turn);
    Ok(Mark { user, signs: book.signs, mark })
}

pub fn prepare(policy: &Policy) {
    if let Err(e) = places(policy, false) {
        tracing::warn!("private folders: {e:#}");
    }
}

/// Agents worked in these folders of the user and no longer do.
pub fn give_back(home: &Path, paths: &[PathBuf]) -> Result<()> {
    let home = crate::os::real(home)?;
    let paths: Vec<PathBuf> = paths.iter().filter_map(|p| crate::os::real(p).ok()).filter(|p| !p.starts_with(&home)).collect();
    let _turn = turn(&home)?;
    let Some(mut book) = std::fs::read(Book::at(&home)).ok().and_then(|b| serde_json::from_slice::<Book>(&b).ok()) else { return Ok(()) };
    book.close(&home, &me()?.user, |_, p| paths.iter().any(|x| x == p))?;
    for p in paths.iter().filter(|p| !book.holders.iter().any(|h| h.places.contains_key(*p))) {
        take_back(p);
        // What was moved here from a place of an agent still says who may get in there.
        each(p, &mut 20_000, &mut |f| {
            if Rights::of(f).is_ok_and(|r| r.who.iter().any(|e| e.contains(PEOPLE))) {
                let _ = say(f, "D:");
            }
            true
        });
    }
    crate::os::write_private(&Book::at(&home), &serde_json::to_vec_pretty(&book)?)
}

/// Rolica leaves this computer: nothing of the user's keeps a mark that was for agents. `places` are those that may have
/// one without standing in the book: what is hidden from agents, and what all of them share.
pub fn let_go(home: &Path, places: &[PathBuf], user_home: &Path) -> Result<()> {
    let home = crate::os::real(home)?;
    let book: Book = std::fs::read(Book::at(&home)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let mut all: Vec<PathBuf> = book.holders.iter().flat_map(|h| h.places.keys().cloned()).collect();
    all.extend(places.iter().filter_map(|p| crate::os::real(p).ok()));
    all.retain(|p| !p.starts_with(&home));
    all.sort();
    all.dedup();
    give_back(&home, &all)?;
    for p in &all {
        // Only marks that Rolica sets. The folders on the way there may have one as well.
        for a in p.ancestors().skip(1).take_while(|a| a.starts_with(user_home) && *a != user_home) {
            if Rights::of(a).is_ok_and(|r| r.level.iter().any(|e| !flag(e, "ID") && flag(e, "IO") && e.contains("NR"))) {
                take_back(a);
            }
        }
        each(p, &mut 200_000, &mut |f| {
            if Rights::of(f).is_ok_and(|r| r.level.iter().any(|e| !flag(e, "ID"))) {
                take_back(f);
            }
            true
        });
    }
    Ok(())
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

/// The token of an agent: the user, on a lower level, and without the groups that tell its mark.
unsafe fn token(m: &Mark) -> Result<HANDLE> {
    let off = m.signs.iter().enumerate().filter(|(i, _)| m.mark >> i & 1 == 1).map(|(_, s)| s.as_str());
    // No agent is an administrator, even if Rolica was started as one.
    let off = off.chain([PEOPLE]).chain(ADMINISTRATORS).map(Sid::parse).collect::<Result<Vec<_>>>()?;
    let off: Vec<_> = off.iter().map(|s| SID_AND_ATTRIBUTES { Sid: s.0, Attributes: 0 }).collect();
    // SAFETY: handles are checked before use, and what the pointers lead to outlives the calls.
    unsafe {
        let mut own: HANDLE = null_mut();
        ensure!(OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, &mut own) != 0, last("own token"));
        let mut token: HANDLE = null_mut();
        let ok = CreateRestrictedToken(own, DISABLE_MAX_PRIVILEGE, off.len() as u32, off.as_ptr(), 0, null(), 0, null(), &mut token);
        ensure!(ok != 0, last("restricted token"));
        let set = |what: TOKEN_INFORMATION_CLASS, value: *const c_void, size: usize| {
            ensure!(SetTokenInformation(token, what, value, size as u32) != 0, last("own token"));
            Ok(())
        };
        let user = Sid::parse(&m.user)?;
        let owner = TOKEN_OWNER { Owner: user.0 };
        set(TokenOwner, &owner as *const _ as _, size_of_val(&owner))?;

        // Processes, and what they open for each other, are for the user and for agents of this mark.
        let (u, mine) = (&m.user, only(&m.signs, m.mark));
        let d = Described::parse(&format!("D:(A;;GA;;;SY)(XA;;GA;;;{u};(Member_of {{SID({PEOPLE})}}))(XA;;GA;;;{u};{mine})(A;;RC;;;OW)"))?;
        let list = TOKEN_DEFAULT_DACL { DefaultDacl: d.lists().0 };
        set(TokenDefaultDacl, &list as *const _ as _, size_of_val(&list))?;

        const A_LEVEL: u32 = 0x20;
        let level = Sid::parse(LEVEL)?;
        let l = TOKEN_MANDATORY_LABEL { Label: SID_AND_ATTRIBUTES { Sid: level.0, Attributes: A_LEVEL } };
        set(TokenIntegrityLevel, &l as *const _ as _, size_of_val(&l) + GetLengthSid(level.0) as usize)?;
        Ok(token)
    }
}

fn confined(policy: &Policy, exe: &Path, args: &[String]) -> Result<u32> {
    let mark = places(policy, true)?;
    // SAFETY: handles are checked before use, and what they point to outlives the calls.
    unsafe {
        let token = token(&mark)?;
        let mut si: STARTUPINFOW = std::mem::zeroed();
        si.cb = size_of::<STARTUPINFOW>() as u32;
        si.dwFlags = STARTF_USESTDHANDLES;
        (si.hStdInput, si.hStdOutput, si.hStdError) =
            (GetStdHandle(STD_INPUT_HANDLE), GetStdHandle(STD_OUTPUT_HANDLE), GetStdHandle(STD_ERROR_HANDLE));
        for h in [si.hStdInput, si.hStdOutput, si.hStdError].into_iter().filter(|h| !h.is_null() && *h != INVALID_HANDLE_VALUE) {
            SetHandleInformation(h, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT);
        }
        // Our console is above it, and PowerShell reads from its own when it shows progress. In front of a person it
        // has to be this one.
        let own_console = if GetConsoleMode(si.hStdOutput, &mut 0) == 0 { CREATE_NO_WINDOW } else { 0 };
        let (exe, rest) = command_line(exe, args)?;
        let mut line = wide(format!("\"{}\" {rest}", exe.display()));
        let mut pi: PROCESS_INFORMATION = std::mem::zeroed();
        let how = CREATE_UNICODE_ENVIRONMENT | own_console;
        let ok = CreateProcessAsUserW(token, null(), line.as_mut_ptr(), null(), null(), 1, how, null(), null(), &si, &mut pi);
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
    #[test]
    fn folders_are_lent_closed_and_given_back() {
        let t = tempfile::tempdir().unwrap();
        let t = crate::os::real(t.path()).unwrap();
        let level = |p: &str| Rights::of(&t.join(p)).unwrap();
        for d in ["lent/in", "shut/a/open/in", "shut/b", "link"] {
            std::fs::create_dir_all(t.join(d)).unwrap();
        }
        for f in ["lent/in/f", "lent/tool.exe", "shut/a/open/in/f", "shut/a/f", "shut/b/f", "shut/f", "link/f"] {
            std::fs::write(t.join(f), "x").unwrap();
        }
        crate::os::link_dir(&t.join("link"), &t.join("lent/link")).unwrap();
        let me = me().unwrap();
        lend(&t.join("lent"), true, &me).unwrap();
        std::fs::write(t.join("lent/in/new"), "x").unwrap();
        assert!(level("lent/in/f").lowered() && level("lent/in/new").lowered());
        assert!(!level("lent/tool.exe").lowered() && !level("link/f").lowered() && !level("link").lowered());
        take_back(&t.join("lent"));
        assert!(!level("lent").lowered() && !level("lent/in/f").lowered() && level("lent/in/new").level.is_empty(), "{:?}", level("lent/in/new"));

        let open = t.join("shut/a/open");
        hide(&t.join("shut"), &[&open]).unwrap();
        say(&open, READABLE).unwrap();
        for (p, hidden) in [
            ("shut", false),
            ("shut/a", false),
            ("shut/a/open", false),
            ("shut/a/open/in/f", false),
            ("shut/a/f", true),
            ("shut/b", true),
            ("shut/b/f", true),
            ("shut/f", true),
        ] {
            assert_eq!(level(p).hidden(), hidden, "{p}: {:?}", level(p));
        }
        take_back(&open);
        assert!(level("shut/a/open/in/f").hidden());

        let signs = vec!["S-1-2-0".to_string(), "S-1-2-1".to_string()];
        let text = format!("D:(XA;OICI;FA;;;{};{})(A;OICI;RC;;;OW){LOWERED}", me.user, only(&signs, 1));
        for p in ["lent", "lent/in/f"] {
            say(&t.join(p), &text).unwrap();
            assert!(says(&t.join(p), &text).unwrap(), "{:?}", level(p));
        }
        say(&t.join("lent"), "D:S:").unwrap();
        assert!(level("lent").own().next().is_none() && !level("lent").who.is_empty());
    }
    #[test]
    fn rights_are_read() {
        let r = Rights::parse("D:PAI(A;OICI;FA;;;SY)(XA;ID;FA;;;WD;(Member_of {SID(S-1-5-15)}))S:AI(ML;OICIIO;NWNR;;;ME)(ML;ID;NW;;;S-1-16-6144)");
        assert!(r.alone && !r.open && r.own().count() == 1 && r.who.len() == 2 && r.lowered() && !r.hidden());
        assert!(Rights::parse("D:AI(A;ID;FA;;;SY)S:(ML;OICI;NWNRNX;;;ME)").hidden());
    }
}
