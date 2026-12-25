//! Shells: every one that a user may have opened finds `rolica`, and completes its commands.
use crate::terminal;
use anyhow::{Context, Result};
#[cfg(unix)]
use std::path::{Path, PathBuf};

#[cfg(unix)]
const MARK: &str = "# added by Rolica";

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
/// Tell the shells of this machine where `rolica` is. Returns the files that were changed.
pub fn set_up(home: &Path, bin: &Path, has: &dyn Fn(&str) -> bool, var: Var) -> Vec<PathBuf> {
    let mut out = vec![];
    for p in places(home, bin, has, var) {
        let old = std::fs::read_to_string(&p.file).ok();
        if (old.is_none() && (!p.make || p.file.exists())) || old.as_ref().is_some_and(|o| o.contains(MARK)) {
            continue;
        }
        let old = old.unwrap_or_default();
        let gap = if old.is_empty() || old.ends_with('\n') { "" } else { "\n" };
        let new = format!("{old}{gap}{MARK}\n{}\n", p.lines);
        // Through links, as people who keep these files elsewhere have them.
        let to = p.file.canonicalize().unwrap_or(p.file);
        let done = to.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::write(&to, new));
        match done {
            Ok(()) => out.push(to),
            Err(e) => tracing::warn!("{}: {e}", to.display()),
        }
    }
    // These two look for completions by the name of the program.
    let data = var("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local/share"));
    let config = var("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"));
    for (shell, file) in [("bash", data.join("bash-completion/completions/rolica")), ("fish", config.join("fish/completions/rolica.fish"))] {
        if has(shell)
            && let Ok(text) = completions(shell)
        {
            let _ = file.parent().map(std::fs::create_dir_all);
            let _ = std::fs::write(&file, text);
        }
    }
    out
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
        assert!(!first.is_empty() && set_up(&home, &bin, &has, &|_| None).is_empty(), "{first:?}");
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
