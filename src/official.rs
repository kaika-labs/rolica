//! Where the publishers of the CLIs release them, and whether a program is what they released.
//!
//! Only addresses of the publishers themselves are used, and every download is compared with
//! the checksum they publish next to it.
use crate::{fetch, os};
use anyhow::{Context, Result, bail, ensure};
use base64::Engine as _;
use serde_json::Value;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

#[derive(Debug, PartialEq)]
pub enum Sum {
    Sha256(String),
    Sha512(String),
}

/// One download.
#[derive(Debug)]
pub struct Release {
    pub version: String,
    pub url: String,
    pub sum: Sum,
    /// Name of the program inside the archive; empty when the download is the program.
    pub program: &'static str,
}

const CLAUDE: &str = "https://downloads.claude.ai/claude-code-releases";
const AGY: &str = "https://antigravity-cli-auto-updater-974169037036.us-central1.run.app/manifests";
const NPM: &str = "https://registry.npmjs.org";

fn musl() -> bool {
    os::OS == "linux" && ["x86_64", "aarch64"].iter().any(|a| Path::new(&format!("/lib/ld-musl-{a}.so.1")).exists())
}
fn arch(x64: &'static str) -> &'static str {
    if os::ARM { "arm64" } else { x64 }
}
/// As Node names systems.
fn node_os() -> &'static str {
    match os::OS {
        "windows" => "win32",
        "macos" => "darwin",
        _ => "linux",
    }
}
/// Old processors need another build of OpenCode.
fn old_cpu() -> bool {
    #[cfg(target_arch = "x86_64")]
    return !std::arch::is_x86_feature_detected!("avx2");
    #[cfg(not(target_arch = "x86_64"))]
    false
}

/// The packages on npm that hold a CLI for this system, the fitting one first, and the one that starts them.
fn packages(cli: &str) -> Option<(Vec<String>, &'static str)> {
    let a = arch("x64");
    Some(match cli {
        "claude" => (vec![format!("@anthropic-ai/claude-code-{}-{a}{}", node_os(), if musl() { "-musl" } else { "" })], "@anthropic-ai/claude-code"),
        "codex" => (vec![format!("@openai/codex@{}-{a}", node_os())], "@openai/codex"),
        "copilot" => (vec![format!("@github/copilot-{}{}-{a}", node_os(), if musl() { "musl" } else { "" })], "@github/copilot"),
        "opencode" => {
            let os = if os::OS == "windows" { "windows" } else { node_os() };
            let name = |old: bool, musl: bool| format!("opencode-{os}-{a}{}{}", if old { "-baseline" } else { "" }, if musl { "-musl" } else { "" });
            let mut v = vec![name(old_cpu(), musl())];
            for (o, m) in [(false, false), (true, false), (false, true), (true, true)] {
                let n = name(o, m);
                if (os == "linux" || !m) && (a == "x64" || !o) && !v.contains(&n) {
                    v.push(n);
                }
            }
            (v, "opencode-ai")
        }
        _ => return None,
    })
}

fn npm(package: &str, version: Option<&str>, program: &'static str) -> Result<Release> {
    // Codex keeps the builds for each system as versions of one package.
    let (name, tail) = match package[1..].split_once('@') {
        Some((n, t)) => (format!("{}{n}", &package[..1]), Some(t)),
        None => (package.to_string(), None),
    };
    let version = match (version, tail) {
        (Some(v), None) => v.to_string(),
        (Some(v), Some(t)) => format!("{v}-{t}"),
        (None, None) => "latest".into(),
        (None, Some(t)) => {
            format!("{}-{t}", fetch::json(&format!("{NPM}/{name}/latest"))?["version"].as_str().context("npm không trả về phiên bản")?)
        }
    };
    let v = fetch::json(&format!("{NPM}/{name}/{version}"))?;
    let url = v["dist"]["tarball"].as_str().filter(|u| u.starts_with(&format!("{NPM}/"))).context("npm không cho biết tệp cần tải")?;
    let sum = v["dist"]["integrity"].as_str().and_then(|s| s.strip_prefix("sha512-")).context("npm không cho biết mã kiểm tra")?;
    let sum = hex::encode(base64::engine::general_purpose::STANDARD.decode(sum)?);
    let version = v["version"].as_str().context("npm không trả về phiên bản")?;
    let version = tail.map_or(version, |t| version.trim_end_matches(&format!("-{t}")));
    Ok(Release { version: version.into(), url: url.into(), sum: Sum::Sha512(sum), program })
}

fn claude_manifest(version: &str) -> Result<Value> {
    ensure!(version.chars().all(|c| c.is_ascii_alphanumeric() || ".-".contains(c)), "phiên bản lạ: {version}");
    fetch::json(&format!("{CLAUDE}/{version}/manifest.json"))
}

fn agy_manifest() -> Result<Value> {
    let os = if os::OS == "macos" { "darwin" } else { os::OS };
    fetch::json(&format!("{AGY}/{os}_{}.json", arch("amd64")))
}

/// The newest release of a CLI for this system.
pub fn latest(cli: &str) -> Result<Release> {
    let exe = |unix: &'static str, windows: &'static str| if cfg!(windows) { windows } else { unix };
    match cli {
        "claude" => {
            let version = fetch::text(&format!("{CLAUDE}/latest"))?.trim().to_string();
            let platform = format!("{}-{}{}", node_os(), arch("x64"), if musl() { "-musl" } else { "" });
            let m = claude_manifest(&version)?;
            let sum =
                m["platforms"][&platform]["checksum"].as_str().with_context(|| format!("Anthropic không phát hành Claude Code cho {platform}"))?;
            Ok(Release {
                url: format!("{CLAUDE}/{version}/{platform}/{}", exe("claude", "claude.exe")),
                sum: Sum::Sha256(sum.into()),
                program: "",
                version,
            })
        }
        "agy" => {
            ensure!(!musl(), "Antigravity CLI không chạy trên bản Linux dùng musl");
            let m = agy_manifest()?;
            let get = |k: &str| m[k].as_str().map(String::from).with_context(|| format!("Google không cho biết {k}"));
            let url = get("url")?;
            ensure!(url.starts_with("https://storage.googleapis.com/antigravity-public/"), "địa chỉ tải lạ: {url}");
            let program = if url.contains(".tar.gz") || url.contains(".zip") { exe("antigravity", "antigravity.exe") } else { "" };
            Ok(Release { version: get("version")?, sum: Sum::Sha512(get("sha512")?), url, program })
        }
        _ => {
            let (names, _) = packages(cli).with_context(|| format!("Rolica không biết nơi phát hành {cli}"))?;
            let program = match cli {
                "codex" => exe("codex", "codex.exe"),
                "copilot" => exe("copilot", "copilot.exe"),
                _ => exe("opencode", "opencode.exe"),
            };
            npm(&names[0], None, program)
        }
    }
}

/// Download a release into `dir` and compare it with its checksum. Returns the program, unpacked if need be.
pub fn get(r: &Release, dir: &Path, progress: &dyn Fn(u64, u64)) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let file = dir.join("download");
    let s = fetch::download(&r.url, &file, progress)?;
    let same = match &r.sum {
        Sum::Sha256(w) => s.sha256.eq_ignore_ascii_case(w),
        Sum::Sha512(w) => s.sha512.eq_ignore_ascii_case(w),
    };
    if !same {
        let _ = std::fs::remove_file(&file);
        bail!("tệp tải từ {} không khớp mã kiểm tra của nhà phát hành nên đã bị bỏ", r.url);
    }
    if r.program.is_empty() {
        let to = dir.join(if cfg!(windows) { "program.exe" } else { "program" });
        std::fs::rename(&file, &to)?;
        os::make_executable(&to)?;
        return Ok(to);
    }
    let all = dir.join("files");
    fetch::unpack(&file, &all, true)?;
    let _ = std::fs::remove_file(&file);
    let p = find(&all, r.program).with_context(|| format!("không thấy {} trong tệp tải về", r.program))?;
    os::make_executable(&p)?;
    Ok(p)
}

/// The least deep file of that name.
pub fn find(dir: &Path, name: &str) -> Option<PathBuf> {
    let mut level = vec![dir.to_path_buf()];
    for _ in 0..8 {
        let mut next = vec![];
        for d in level {
            for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
                let Ok(t) = e.file_type() else { continue };
                if t.is_file() && e.file_name() == name {
                    return Some(e.path());
                }
                if t.is_dir() {
                    next.push(e.path());
                }
            }
        }
        level = next;
    }
    None
}

/// All files that belong to an installed CLI and would run: the program, and for one from npm its starter and the build it starts.
fn parts(cli: &str, program: &Path) -> Vec<PathBuf> {
    let mut out = vec![program.to_path_buf()];
    let Some((builds, main)) = packages(cli) else { return out };
    let real = os::real(program).unwrap_or(program.into());
    // Beside a .cmd that npm made on Windows, or somewhere above the starter.
    let beside = program.parent().map(|d| d.join("node_modules").join(main)).filter(|d| d.is_dir());
    let above = real.ancestors().find(|d| d.ends_with(Path::new("node_modules").join(main))).map(Path::to_path_buf);
    let Some(home) = beside.or(above) else {
        out[0] = real;
        return out;
    };
    out.clear();
    if real.starts_with(&home) {
        out.push(real);
    } else if let Some(bin) = std::fs::read(home.join("package.json")).ok().and_then(|t| serde_json::from_slice::<Value>(&t).ok()) {
        out.extend(bin["bin"].as_object().into_iter().flatten().filter_map(|(_, p)| p.as_str()).map(|p| home.join(p)));
    }
    let around = home.ancestors().find(|d| d.ends_with("node_modules")).unwrap_or(&home).to_path_buf();
    for b in builds {
        // "@openai/codex@linux-x64" is installed as "@openai/codex-linux-x64".
        let b = format!("{}{}", &b[..1], b[1..].replacen('@', "-", 1));
        for d in [home.join("node_modules").join(&b), around.join(&b)] {
            for name in ["claude", "codex", "copilot", "opencode"].iter().flat_map(|n| [n.to_string(), format!("{n}.exe")]) {
                out.extend(find(&d, &name));
            }
        }
    }
    out
}

/// Did the publisher release exactly this program as this version? An error means that it could not be found out.
pub fn genuine(cli: &str, program: &Path, version: &str, scratch: &Path) -> Result<bool> {
    let files = parts(cli, program);
    let have: Vec<String> = files.iter().map(|f| Ok(fetch::sums(f)?.sha256)).collect::<Result<_>>()?;
    ensure!(!have.is_empty(), "không thấy chương trình");
    if cli == "claude" {
        let m = claude_manifest(version)?;
        let known: HashSet<&str> = m["platforms"].as_object().into_iter().flatten().filter_map(|(_, p)| p["checksum"].as_str()).collect();
        if have.iter().all(|h| known.contains(h.as_str())) {
            return Ok(true);
        }
    }
    let _ = std::fs::remove_dir_all(scratch);
    let add = |r: Release, known: &mut HashSet<String>| -> Result<()> {
        let dir = scratch.join("check");
        get(&Release { program: "", ..r }, &dir, &|_, _| {})?;
        let file = dir.join(if cfg!(windows) { "program.exe" } else { "program" });
        known.insert(fetch::sums(&file)?.sha256);
        // A release that is no archive is the program itself.
        if fetch::unpack(&file, &dir.join("files"), false).is_ok() {
            sums_below(&dir.join("files"), known)?;
        }
        Ok(std::fs::remove_dir_all(&dir)?)
    };
    let r = (|| {
        let mut known = HashSet::new();
        if cli == "agy" {
            let r = latest(cli)?;
            ensure!(r.version == version, "Google chỉ công bố mã kiểm tra của bản mới nhất ({}), máy này có bản {version}", r.version);
            add(r, &mut known)?;
        } else {
            let (builds, main) = packages(cli).with_context(|| format!("Rolica không biết nơi phát hành {cli}"))?;
            if files.len() > 1 || !files[0].file_name().is_some_and(|n| n == cli || n == format!("{cli}.exe").as_str()) {
                add(npm(main, Some(version), "")?, &mut known)?;
            }
            for b in builds {
                match npm(&b, Some(version), "") {
                    Ok(r) => add(r, &mut known)?,
                    Err(e) if format!("{e:#}").contains("404") => continue,
                    Err(e) => return Err(e),
                }
                if have.iter().all(|h| known.contains(h)) {
                    break;
                }
            }
        }
        Ok(have.iter().all(|h| known.contains(h)))
    })();
    let _ = std::fs::remove_dir_all(scratch);
    r
}

fn sums_below(dir: &Path, out: &mut HashSet<String>) -> Result<()> {
    for e in std::fs::read_dir(dir)?.flatten() {
        let t = e.file_type()?;
        if t.is_dir() {
            sums_below(&e.path(), out)?;
        } else if t.is_file() {
            out.insert(fetch::sums(&e.path())?.sha256);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_npm_install_is_checked_as_a_whole() {
        let d = tempfile::tempdir().unwrap();
        let d = os::real(d.path()).unwrap();
        let (builds, _) = packages("codex").unwrap();
        let build = builds[0].replacen("codex@", "codex-", 1);
        let native = d.join("lib/node_modules/@openai/codex/node_modules").join(build).join("vendor/x/bin/codex");
        let starter = d.join("lib/node_modules/@openai/codex/bin/codex.js");
        for f in [&native, &starter] {
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, "x").unwrap();
        }
        #[cfg(unix)]
        {
            std::fs::create_dir_all(d.join("bin")).unwrap();
            std::os::unix::fs::symlink(&starter, d.join("bin/codex")).unwrap();
            assert_eq!(parts("codex", &d.join("bin/codex")), [starter.clone(), native.clone()]);
        }
        // On its own, a program is only itself.
        std::fs::write(d.join("other"), "x").unwrap();
        assert_eq!(parts("codex", &d.join("other")).len(), 1);
    }

    /// Asks the publishers; run by hand when their addresses may have changed.
    #[test]
    #[ignore]
    fn publishers_answer() {
        for cli in ["claude", "codex", "opencode", "copilot", "agy"] {
            let r = latest(cli).unwrap_or_else(|e| panic!("{cli}: {e:#}"));
            println!("{cli}: {} {}", r.version, r.url);
            assert!(r.url.starts_with("https://") && !r.version.is_empty());
        }
    }

    /// ROLICA_CHECK="claude=/path/to/claude=2.1.0 ...": are these genuine?
    #[test]
    #[ignore]
    fn installed_programs_are_genuine() {
        for one in std::env::var("ROLICA_CHECK").unwrap().split_whitespace() {
            let [cli, path, version] = one.split('=').collect::<Vec<_>>()[..] else { panic!("{one}") };
            let d = tempfile::tempdir().unwrap();
            println!("{cli}: {:?}", genuine(cli, Path::new(path), version, &d.path().join("s")));
        }
    }
}
