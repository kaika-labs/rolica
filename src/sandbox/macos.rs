//! Seatbelt, the system behind the App Sandbox, through `sandbox-exec`.
use super::Policy;
use anyhow::{Context, Result};
use std::{
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
};

pub fn exec(policy: &Policy, program: &str, args: &[String]) -> Result<()> {
    let mut c = std::process::Command::new("/usr/bin/sandbox-exec");
    Err(c.args(["-p", &profile(policy), program]).args(args).exec()).with_context(|| format!("start {program}"))
}

/// The path the kernel goes by. What does not exist yet still lies in a folder that does, and on
/// a Mac `/tmp` and `/var` are links.
fn true_path(p: &Path) -> PathBuf {
    p.canonicalize().unwrap_or_else(|_| match (p.parent(), p.file_name()) {
        (Some(d), Some(n)) => true_path(d).join(n),
        _ => p.into(),
    })
}

/// Rules are read from top to bottom and the last one that fits decides.
fn profile(p: &Policy) -> String {
    let under = |p: &PathBuf| format!("(subpath \"{}\")", true_path(p).to_string_lossy().replace('\\', "\\\\").replace('"', "\\\""));
    let rule = |head: &str, v: &[PathBuf]| match v {
        [] => String::new(),
        v => format!("({head} {})\n", v.iter().map(under).collect::<Vec<_>>().join(" ")),
    };
    let mut s = String::from(
        "(version 1)\n(allow default)\n(deny file-write*)\n\
         (allow file-write* (literal \"/dev/null\") (literal \"/dev/zero\") (literal \"/dev/dtracehelper\") (literal \"/dev/ptmx\") (subpath \"/dev/fd\") (regex #\"^/dev/tty\"))\n",
    );
    s.push_str(&rule("deny file-read* file-write* process-exec*", &p.hidden));
    // Reaching a revealed folder means walking through the hidden one around it.
    s.push_str("(allow file-read-metadata)\n");
    s.push_str(&rule("allow file-read* process-exec*", &p.reveal));
    s.push_str(&rule("allow file-read* file-write* process-exec*", &p.write));
    // A second name in here for a file out there would open it for writing.
    s.push_str("(deny file-link)\n");
    s.push_str(&rule("allow file-link", &p.write));
    // Docker, an SSH agent and the like listen on sockets and act for whoever calls. Names on the
    // internet are looked up through one, too.
    s.push_str("(deny network-outbound (remote unix-socket))\n(allow network-outbound (literal \"/private/var/run/mDNSResponder\"))\n");
    for w in &p.write {
        s.push_str(&format!("(allow network-outbound (remote unix-socket {}))\n", under(w)));
    }
    // Other programs would do outside what is refused in here.
    s.push_str("(deny appleevent-send)\n(deny signal)\n(allow signal (target same-sandbox))\n");
    // Not every version knows all of these.
    for op in ["lsopen", "job-creation", "user-preference-write"] {
        s.push_str(&format!("(when (defined? '{op}) (deny {op}))\n"));
    }
    s.push_str("(deny process-exec (literal \"/bin/launchctl\") (literal \"/usr/bin/open\") (literal \"/usr/bin/osascript\") (literal \"/usr/bin/at\") (literal \"/usr/bin/crontab\"))\n");
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn what_is_allowed_comes_last() {
        let p = Policy { write: vec!["/a/w".into()], hidden: vec!["/a".into()], reveal: vec!["/a/\"r".into()], ..Default::default() };
        let s = profile(&p);
        let at = |t: &str| s.find(t).unwrap_or_else(|| panic!("{t} in {s}"));
        assert!(at("(deny file-read* file-write* process-exec* (subpath \"/a\"))") < at("(allow file-read* process-exec* (subpath \"/a/\\\"r\"))"));
        assert!(at("(subpath \"/a/\\\"r\")") < at("(allow file-read* file-write* process-exec* (subpath \"/a/w\"))"));
        assert!(at("(deny file-link)") < at("(allow file-link (subpath \"/a/w\"))"));
        assert!(at("(deny network-outbound (remote unix-socket))") < at("(allow network-outbound (remote unix-socket (subpath \"/a/w\")))"));
        assert_eq!(s.matches('(').count(), s.matches(')').count());
    }
    #[test]
    fn links_on_the_way_are_followed() {
        assert_eq!(true_path(Path::new("/tmp/not/there")), Path::new("/private/tmp/not/there"));
    }
}
