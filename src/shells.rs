//! Shells: every one that a user may have opened finds `rolica`, and completes its commands.
use crate::terminal;
use anyhow::{Context, Result};
#[cfg(unix)]
use std::path::{Path, PathBuf};

#[cfg(unix)]
const MARK: &str = "# added by Rolica";
/// Behind the mark, what the file was like before, so that it can be put back exactly.
#[cfg(unix)]
const WAS_EMPTY: &str = " (this file was empty)";
#[cfg(unix)]
const NO_END: &str = " (the line above had no end)";

#[cfg(unix)]
/// What the shells of this machine read when they start, and the lines that go there.
struct Place {
    /// Also when the file does not exist yet.
    make: bool,
    file: PathBuf,
    lines: String,
}

#[cfg(unix)]
/// Asks for a folder that the user has named in a variable.
type Var<'a> = &'a dyn Fn(&str) -> Option<PathBuf>;

#[cfg(unix)]
/// Lines that put `bin` in front of the search path, for each kind of shell.
fn places(home: &Path, bin: &Path, has: &dyn Fn(&str) -> bool, var: Var) -> Vec<Place> {
    let dir = bin.to_string_lossy().into_owned();
    let config = var("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"));
    // Single quotes hold everything but themselves in all of them; nobody has one in the name of their folder.
    let sh = format!("case \":$PATH:\" in *:'{dir}':*) ;; *) PATH='{dir}':\"$PATH\"; export PATH ;; esac");
    let place = |make: bool, file: PathBuf, lines: String| Place { make, file, lines };
    let zsh = var("ZDOTDIR").unwrap_or_else(|| home.into());
    // The first of these that exists is the only one a login bash reads.
    let login = [".bash_profile", ".bash_login", ".profile"].map(|f| home.join(f));
    let login = login.iter().find(|f| f.exists()).unwrap_or(&login[2]).clone();
    let nu = if cfg!(target_os = "macos") { home.join("Library/Application Support/nushell") } else { config.join("nushell") };
    vec![
        place(true, login, sh.clone()),
        place(has("bash"), home.join(".bashrc"), sh.clone()),
        // zsh looks at `?`, `*` and `[` before the program does, and gives up when no file matches them.
        place(has("zsh"), zsh.join(".zshrc"), format!("{sh}\nalias rolica='noglob rolica'")),
        place(false, home.join(".kshrc"), sh.clone()),
        place(false, home.join(".mkshrc"), sh),
        place(
            has("tcsh") || has("csh"),
            home.join(if home.join(".cshrc").exists() && !home.join(".tcshrc").exists() { ".cshrc" } else { ".tcshrc" }),
            format!("if (\":${{PATH}}:\" !~ *':{dir}:'*) setenv PATH '{dir}':\"${{PATH}}\""),
        ),
        place(has("fish"), config.join("fish/conf.d/rolica.fish"), format!("contains -- '{dir}' $PATH; or set -gx PATH '{dir}' $PATH")),
        place(
            has("nu"),
            nu.join("autoload/rolica.nu"),
            format!("$env.PATH = ($env.PATH | split row (char esep) | where {{|d| $d != '{dir}' }} | prepend '{dir}')"),
        ),
        place(
            has("pwsh"),
            config.join("powershell/profile.ps1"),
            format!("if (($env:PATH -split ':') -notcontains '{dir}') {{ $env:PATH = '{dir}:' + $env:PATH }}"),
        ),
        place(has("elvish"), config.join("elvish/rc.elv"), format!("set paths = ['{dir}' $@paths]")),
        place(has("xonsh"), config.join("xonsh/rc.d/rolica.xsh"), format!("$PATH.add('{dir}', front=True, replace=True)")),
    ]
}

#[cfg(unix)]
/// Tell the shells of this machine where `rolica` is. Returns the files that hold something about it.
pub fn set_up(home: &Path, bin: &Path, has: &dyn Fn(&str) -> bool, var: Var) -> Vec<PathBuf> {
    let mut out = vec![];
    for p in places(home, bin, has, var) {
        let old = std::fs::read_to_string(&p.file).ok();
        if old.as_ref().is_some_and(|o| o.contains(MARK)) {
            out.push(p.file);
            continue;
        }
        if old.is_none() && (!p.make || p.file.exists()) {
            continue;
        }
        let (gap, was) = match &old {
            Some(o) if o.is_empty() => ("", WAS_EMPTY),
            Some(o) if !o.ends_with('\n') => ("\n", NO_END),
            _ => ("", ""),
        };
        let new = format!("{}{gap}{MARK}{was}\n{}\n", old.unwrap_or_default(), p.lines);
        // Through links, as people who keep these files elsewhere have them.
        let to = p.file.canonicalize().unwrap_or(p.file.clone());
        let done = to.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::write(&to, new));
        match done {
            Ok(()) => out.push(p.file),
            Err(e) => tracing::warn!("{}: {e}", to.display()),
        }
    }
    for (shell, file) in completing(home, var) {
        if has(shell)
            && let Ok(text) = completions(shell)
        {
            let _ = file.parent().map(std::fs::create_dir_all);
            let _ = std::fs::write(&file, text);
            out.push(file);
        }
    }
    out
}

#[cfg(unix)]
/// These two look for completions by the name of the program.
fn completing(home: &Path, var: Var) -> [(&'static str, PathBuf); 2] {
    let data = var("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local/share"));
    let config = var("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"));
    [("bash", data.join("bash-completion/completions/rolica")), ("fish", config.join("fish/completions/rolica.fish"))]
}

#[cfg(unix)]
/// Whether Rolica wrote this line. Somebody may have changed what stands below the mark.
fn ours(line: &str) -> bool {
    const BEGIN: [&str; 7] = [
        "case \":$PATH:\" in *:'",
        "if (\":${PATH}:\" !~ *':",
        "contains -- '",
        "$env.PATH = ($env.PATH | split row (char esep) | where {|d| $d != '",
        "if (($env:PATH -split ':') -notcontains '",
        "set paths = ['",
        "$PATH.add('",
    ];
    line == "alias rolica='noglob rolica'" || BEGIN.iter().any(|b| line.starts_with(b)) && line.contains("bin'")
}

#[cfg(unix)]
/// The text without what Rolica added, or nothing where the whole file is from Rolica.
fn without(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let (mut after, mut was_empty) = (false, false);
    for line in text.split_inclusive('\n') {
        let l = line.trim_end_matches(['\n', '\r']);
        if let Some(was) = l.strip_prefix(MARK) {
            was_empty |= was == WAS_EMPTY;
            if was == NO_END && out.ends_with('\n') {
                out.pop();
            }
            after = true;
        } else if !(after && ours(l)) {
            after = false;
            out.push_str(line);
        }
    }
    (!out.is_empty() || was_empty).then_some(out)
}

#[cfg(unix)]
/// Take back what `set_up` did, wherever it may have done it. Returns what could not be done.
pub fn clean_up(home: &Path, placed: &[PathBuf], var: Var) -> Vec<String> {
    let bin = home.join(".local/bin");
    let mut files: Vec<PathBuf> = [".bash_profile", ".bash_login", ".profile", ".cshrc", ".tcshrc"].map(|f| home.join(f)).into();
    let mut whole = vec![];
    // The variables of today, and none, as it was perhaps on that day.
    for v in [var, &|_: &str| None] {
        files.extend(places(home, &bin, &|_| true, v).into_iter().map(|p| p.file));
        whole.extend(completing(home, v).map(|c| c.1));
    }
    files.extend(placed.iter().filter(|p| !whole.contains(p)).cloned());
    files.sort();
    files.dedup();
    let mut left = vec![];
    let mut failed = |f: &Path, e: std::io::Error| left.push(format!("{}: {e}", f.display()));
    for f in files {
        let Ok(text) = std::fs::read_to_string(&f) else { continue };
        if !text.contains(MARK) {
            continue;
        }
        let linked = f.is_symlink();
        let done = match without(&text) {
            // A link of the user's leads to a file of theirs, so that one stays, too.
            None if !linked => std::fs::remove_file(&f).inspect(|_| crate::os::tidy_parents(&f, home)),
            // Written into the same file, which keeps its rights and the links to it.
            rest => std::fs::write(&f, rest.unwrap_or_default()),
        };
        if let Err(e) = done {
            failed(&f, e);
        }
    }
    for f in whole {
        match std::fs::remove_file(&f) {
            Ok(()) => crate::os::tidy_parents(&f, home),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => failed(&f, e),
        }
    }
    left
}

/// The script that completes `rolica` in a shell.
pub fn completions(shell: &str) -> Result<Vec<u8>> {
    let mut out = vec![];
    let mut c = terminal::whole_command();
    if shell == "nushell" || shell == "nu" {
        clap_complete::generate(clap_complete_nushell::Nushell, &mut c, "rolica", &mut out);
    } else {
        let s: clap_complete::Shell =
            shell.parse().ok().with_context(|| tr!("completions exist for {0}", "bash, zsh, fish, nushell, powershell, elvish"))?;
        clap_complete::generate(s, &mut c, "rolica", &mut out);
    }
    Ok(out)
}

#[cfg(unix)]
/// How to have a shell run one program, after it has read what it reads for its user.
pub fn login_args(shell: &str) -> &'static [&'static str] {
    match Path::new(shell).file_name().and_then(|n| n.to_str()).unwrap_or("") {
        "tcsh" | "csh" => &["-c", "/usr/bin/env"],
        "nu" => &["--login", "--commands", "^/usr/bin/env"],
        "pwsh" => &["-Login", "-Command", "/usr/bin/env"],
        // Reads its file only when somebody types.
        "elvish" => &["-c", "eval (slurp < ~/.config/elvish/rc.elv); /usr/bin/env"],
        "xonsh" => &["-l", "-i", "-c", "/usr/bin/env"],
        _ => &["-l", "-i", "-c", "/usr/bin/env"],
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::process::Command;

    /// What belongs to the user is there afterwards as it was, to the letter, and nothing else is.
    #[test]
    fn nothing_of_ours_stays_behind() {
        let t = tempfile::tempdir().unwrap();
        let (home, dots) = (t.path().join("home"), t.path().join("dots"));
        let bin = home.join(".local/bin");
        for d in [&bin, &dots, &home.join("zdot")] {
            std::fs::create_dir_all(d).unwrap();
        }
        // No line end, an empty file, one that lies elsewhere, and one with lines of the user behind ours.
        std::fs::write(home.join(".bashrc"), "# mine, without a line end").unwrap();
        std::fs::write(home.join(".kshrc"), "").unwrap();
        std::fs::write(dots.join("zshrc"), "export A=1\r\n\n").unwrap();
        std::os::unix::fs::symlink(dots.join("zshrc"), home.join(".zshrc")).unwrap();
        std::fs::write(home.join(".mkshrc"), "a=b\n").unwrap();
        let list = |d: &Path| {
            let mut all = vec![];
            fn walk(d: &Path, all: &mut Vec<(PathBuf, bool, Vec<u8>)>) {
                for e in std::fs::read_dir(d).unwrap().flatten() {
                    let p = e.path();
                    if p.is_dir() && !p.is_symlink() { walk(&p, all) } else { all.push((p.clone(), p.is_symlink(), std::fs::read(&p).unwrap())) }
                }
            }
            walk(d, &mut all);
            all.sort();
            all
        };
        let before = list(t.path());
        // Once as today, and once with a folder that nobody names any more when it is taken back.
        let zdot = home.join("zdot");
        let mut placed = set_up(&home, &bin, &|_| true, &|_| None);
        placed.extend(set_up(&home, &bin, &|_| true, &|v| (v == "ZDOTDIR").then(|| zdot.clone())));
        assert!(list(t.path()).len() > before.len() + 6);
        std::fs::write(home.join(".mkshrc"), std::fs::read_to_string(home.join(".mkshrc")).unwrap() + "later=1\ncase x in x) ;; esac\n").unwrap();
        assert_eq!(clean_up(&home, &placed, &|_| None), Vec::<String>::new());
        assert_eq!(std::fs::read_to_string(home.join(".mkshrc")).unwrap(), "a=b\nlater=1\ncase x in x) ;; esac\n");
        std::fs::write(home.join(".mkshrc"), "a=b\n").unwrap();
        assert_eq!(list(t.path()), before);
        // The second time there is nothing left to do.
        assert!(clean_up(&home, &placed, &|_| None).is_empty() && list(t.path()) == before);
        // Rolica 1.0.1 wrote only the mark. Whoever took its line away keeps what stands there now.
        assert_eq!(without("x\n# added by Rolica\nmine\n").as_deref(), Some("x\nmine\n"));
        assert_eq!(without("# added by Rolica\ncase \":$PATH:\" in *:'/h/.local/bin':*) ;; esac\nalias rolica='noglob rolica'\n"), None);
    }

    /// Every shell that is installed here finds the program afterwards, says nothing about the new lines and gets them once.
    #[test]
    fn shells_find_the_program() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().join("Nhà của tôi");
        let bin = home.join(".local/bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(home.join(".bashrc"), "# mine, without a line end").unwrap();
        let prog = bin.join("rolica");
        std::fs::write(&prog, "#!/bin/sh\necho \"found:$*\"\n").unwrap();
        crate::os::make_executable(&prog).unwrap();
        let path = std::env::var("PATH").unwrap();
        let has = |s: &str| crate::os::which(s, &path).is_some();
        let first = set_up(&home, &bin, &has, &|_| None);
        let read = || first.iter().map(|f| std::fs::read(f).unwrap()).collect::<Vec<_>>();
        let once = read();
        assert!(!first.is_empty() && set_up(&home, &bin, &has, &|_| None) == first && read() == once, "{first:?}");
        for (shell, args) in [
            ("bash", &["-l", "-c"][..]),
            ("bash", &["-i", "-c"]),
            ("sh", &["-l", "-c"]),
            ("ksh", &["-l", "-c"]),
            ("zsh", &["-i", "-c"]),
            ("fish", &["-c"]),
            ("tcsh", &["-c"]),
            // It reads its autoload folder only for somebody who types, and runs this just before it asks for a terminal.
            ("nu", &["--execute"]),
            ("pwsh", &["-Command"]),
            ("xonsh", &["-i", "-c"]),
        ] {
            let Some(exe) = crate::os::which(shell, &path) else { continue };
            // A shell that came through npm needs what lies next to it.
            let near = format!("/usr/bin:/bin:{}", exe.parent().unwrap().display());
            let mut c = Command::new(exe);
            c.args(args).arg("rolica status").env_clear().env("HOME", &home).env("PATH", near).env("TERM", "dumb").env("USER", "an");
            let o = c.stdin(std::process::Stdio::null()).output().unwrap();
            let (out, err) = (String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
            assert!(out.contains("found:status"), "{shell} {args:?}: {out} {err}");
            assert!(!err.contains("olica"), "{shell} {args:?}: {err}");
        }
        for s in ["bash", "zsh", "fish", "nushell", "powershell", "elvish"] {
            assert!(completions(s).unwrap().len() > 2000, "{s}");
        }
    }
}
