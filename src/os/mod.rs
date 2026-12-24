//! What differs between Linux, macOS and Windows, apart from the sandbox.
use anyhow::{Context, Result};
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::*;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

/// Name of the variable that marks every process of a run, whatever it does to its process group.
pub const TAG: &str = "ROLICA_RUN";

/// Platform and processor as the publishers of the CLIs name them.
pub const OS: &str = if cfg!(windows) {
    "windows"
} else if cfg!(target_os = "macos") {
    "macos"
} else {
    "linux"
};
pub const ARM: bool = cfg!(target_arch = "aarch64");

/// The system as people call it.
pub const NAME: &str = if cfg!(windows) {
    "Windows"
} else if cfg!(target_os = "macos") {
    "macOS"
} else {
    "Linux"
};

/// A path as an address, for programs that take only those.
pub fn file_url(p: &Path) -> String {
    let path = p.to_string_lossy();
    let path = if cfg!(windows) { format!("/{}", path.trim_start_matches(r"\\?\").replace('\\', "/")) } else { path.into_owned() };
    let mut out = String::from("file://");
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || b"/:-_.~".contains(&b) { out.push(b as char) } else { out.push_str(&format!("%{b:02X}")) }
    }
    out
}

/// Write a file only its owner can read, replacing it atomically.
pub fn write_private(path: &Path, data: &[u8]) -> Result<()> {
    use std::io::Write;
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let mut f = create_private(&tmp)?;
    f.write_all(data)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Find a program the way a shell would.
pub fn which(name: &str, path: &str) -> Option<PathBuf> {
    let direct = Path::new(name);
    if direct.components().count() > 1 {
        return runnable(direct);
    }
    std::env::split_paths(path).filter(|d| !d.as_os_str().is_empty()).find_map(|d| runnable(&d.join(name)))
}

/// Start something that outlives us and that nobody listens to.
pub fn quiet(cmd: &str, args: &[&str]) -> std::io::Result<()> {
    let mut c = Command::new(cmd);
    c.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    detach(&mut c);
    c.spawn().map(|_| ())
}

/// The running binary. After an upgrade replaced the file, Linux reports the old
/// path with " (deleted)"; the new file at that path is the right one to start.
pub fn self_exe() -> Result<PathBuf> {
    if let Some(p) = std::env::var_os("ROLICA_EXE") {
        return Ok(p.into());
    }
    let p = std::env::current_exe().context("where this program is")?;
    let s = p.to_string_lossy();
    Ok(s.strip_suffix(" (deleted)").map(PathBuf::from).unwrap_or(p.clone()))
}

/// A path as the user would write it, with `~` for their own folder.
pub fn tilde(p: &Path, home: &Path) -> String {
    match p.strip_prefix(home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
        Ok(rest) => format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display()),
        Err(_) => p.display().to_string(),
    }
}

/// The reverse: what a user typed as a path.
pub fn expand(text: &str, home: &Path) -> PathBuf {
    let t = text.trim().trim_matches(['"', '\'']);
    match t.strip_prefix("~/").or(t.strip_prefix("~\\")) {
        Some(rest) => home.join(rest),
        None if t == "~" => home.into(),
        None => t.strip_prefix("file://").unwrap_or(t).into(),
    }
}

/// `canonicalize`, without the `\\?\` form that many Windows programs do not understand.
pub fn real(p: &Path) -> std::io::Result<PathBuf> {
    let p = p.canonicalize()?;
    let s = p.to_string_lossy();
    Ok(match s.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC") => rest.into(),
        _ => p.clone(),
    })
}

pub fn copy_dir(src: &Path, dst: &Path) -> Result<()> {
    std::fs::create_dir_all(dst)?;
    for e in std::fs::read_dir(src)? {
        let e = e?;
        let to = dst.join(e.file_name());
        let ft = e.file_type()?;
        if ft.is_dir() {
            copy_dir(&e.path(), &to)?;
        } else if ft.is_file() {
            std::fs::copy(e.path(), to)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paths_as_people_write_them() {
        let home = Path::new("/home/an");
        assert_eq!(expand(" ~/Ảnh ", home), home.join("Ảnh"));
        assert_eq!(expand("\"/a b\"", home), Path::new("/a b"));
        assert_eq!(expand("~", home), home);
        assert_eq!(tilde(home, home), "~");
        assert_eq!(tilde(Path::new("/etc"), home), "/etc");
    }
    #[test]
    fn programs_are_found() {
        let path = std::env::var("PATH").unwrap();
        assert!(which(if cfg!(windows) { "cmd" } else { "sh" }, &path).is_some());
        assert!(which("no-such-program-here", &path).is_none());
    }
}
