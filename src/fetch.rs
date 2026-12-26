//! Getting files from the internet and out of archives, without trusting either.
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use sha2::{Digest, Sha256, Sha512};
use std::{
    io::{Read, Write},
    path::{Component, Path, PathBuf},
    time::Duration,
};

/// No archive may grow beyond this.
const MOST: u64 = 3 << 30;

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(40)))
        .timeout_recv_body(Some(Duration::from_secs(1800)))
        .user_agent(concat!("rolica/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

pub fn text(url: &str) -> Result<String> {
    let mut r = agent().get(url).call().with_context(|| tr!("fetching {0}", url))?;
    r.body_mut().with_config().limit(20 << 20).read_to_string().with_context(|| tr!("fetching {0}", url))
}

pub fn json(url: &str) -> Result<Value> {
    serde_json::from_str(&text(url)?).with_context(|| tr!("{0} did not answer with JSON", url))
}

/// Ask a maker about an account, with the key that it gave out for this account.
pub fn json_as(url: &str, key: &str) -> Result<Value> {
    let mut r = agent().get(url).header("authorization", &format!("Bearer {key}")).call().with_context(|| tr!("fetching {0}", url))?;
    let text = r.body_mut().with_config().limit(1 << 20).read_to_string().with_context(|| tr!("fetching {0}", url))?;
    serde_json::from_str(&text).with_context(|| tr!("{0} did not answer with JSON", url))
}

/// Sums of a file as hex.
pub struct Sums {
    pub sha256: String,
    pub sha512: String,
}

/// Download to `to`, telling how far it is in bytes and, if known, of how many.
pub fn download(url: &str, to: &Path, progress: &dyn Fn(u64, u64)) -> Result<Sums> {
    let r = agent().get(url).call().with_context(|| tr!("fetching {0}", url))?;
    let all = r.headers().get("content-length").and_then(|v| v.to_str().ok()?.parse().ok()).unwrap_or(0);
    let mut from = r.into_body().into_reader();
    let mut file = std::fs::File::create(to)?;
    let (mut a, mut b, mut done) = (Sha256::new(), Sha512::new(), 0);
    let mut buf = vec![0; 256 << 10];
    loop {
        let n = from.read(&mut buf).with_context(|| tr!("fetching {0}", url))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])?;
        a.update(&buf[..n]);
        b.update(&buf[..n]);
        done += n as u64;
        ensure!(done <= MOST, tr!("{0} is far too large", url));
        progress(done, all);
    }
    ensure!(all == 0 || done == all, tr!("fetching {0} broke off halfway", url));
    file.sync_all()?;
    Ok(Sums { sha256: hex::encode(a.finalize()), sha512: hex::encode(b.finalize()) })
}

pub fn sums(path: &Path) -> Result<Sums> {
    let mut f = std::fs::File::open(path)?;
    let (mut a, mut b) = (Sha256::new(), Sha512::new());
    let mut buf = vec![0; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        a.update(&buf[..n]);
        b.update(&buf[..n]);
    }
    Ok(Sums { sha256: hex::encode(a.finalize()), sha512: hex::encode(b.finalize()) })
}

/// Only names inside the target; no way up, no other root.
fn inside(name: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for c in name.components() {
        match c {
            Component::Normal(n) => out.push(n),
            Component::CurDir => {}
            _ => return None,
        }
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

/// Unpack a zip or a gzipped tar, told apart by their first bytes. Links are left out unless `links`.
pub fn unpack(file: &Path, to: &Path, links: bool) -> Result<()> {
    let mut head = [0; 4];
    std::fs::File::open(file)?.read_exact(&mut head).context(tr!("the file is empty"))?;
    std::fs::create_dir_all(to)?;
    let mut left = MOST;
    let mut spend = |n: u64| -> Result<()> {
        left = left.checked_sub(n).context(tr!("the unpacked content is far too large"))?;
        Ok(())
    };
    if head.starts_with(b"PK") {
        let mut z = zip::ZipArchive::new(std::fs::File::open(file)?)?;
        for i in 0..z.len() {
            let mut e = z.by_index(i)?;
            let Some(rel) = e.enclosed_name().and_then(|n| inside(&n)) else { continue };
            let path = to.join(rel);
            if e.is_dir() {
                std::fs::create_dir_all(&path)?;
                continue;
            }
            if e.is_symlink() {
                continue;
            }
            spend(e.size())?;
            std::fs::create_dir_all(path.parent().context("no parent")?)?;
            let most = e.size() + 1;
            std::io::copy(&mut (&mut e).take(most), &mut std::fs::File::create(&path)?)?;
            #[cfg(unix)]
            if e.unix_mode().is_some_and(|m| m & 0o111 != 0) {
                crate::os::make_executable(&path)?;
            }
        }
        return Ok(());
    }
    if head[..2] != [0x1f, 0x8b] {
        bail!(tr!("only .zip and .tar.gz files can be opened"));
    }
    let mut t = tar::Archive::new(flate2::read::GzDecoder::new(std::fs::File::open(file)?));
    for e in t.entries()? {
        let mut e = e?;
        let kind = e.header().entry_type();
        let link = kind.is_symlink() || kind.is_hard_link();
        if inside(&e.path()?).is_none() || !(kind.is_file() || kind.is_dir() || (link && links)) {
            continue;
        }
        spend(e.size())?;
        e.set_preserve_mtime(false);
        e.unpack_in(to)?; // refuses to leave `to`, also through links
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn archives_stay_where_they_are_put() {
        let d = tempfile::tempdir().unwrap();
        let (z, t) = (d.path().join("a.zip"), d.path().join("a.tgz"));
        let mut w = zip::ZipWriter::new(std::fs::File::create(&z).unwrap());
        for n in ["ok/x", "../evil", "/abs"] {
            w.start_file(n, zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(b"1").unwrap();
        }
        w.finish().unwrap();
        let mut w = tar::Builder::new(flate2::write::GzEncoder::new(std::fs::File::create(&t).unwrap(), Default::default()));
        let mut h = tar::Header::new_gnu();
        h.set_size(1);
        h.set_mode(0o644);
        w.append_data(&mut h.clone(), "ok/x", &b"1"[..]).unwrap();
        h.set_entry_type(tar::EntryType::Symlink);
        h.set_size(0);
        w.append_link(&mut h, "ok/link", "/etc/passwd").unwrap();
        w.into_inner().unwrap().finish().unwrap();
        for (n, f) in [&z, &t].iter().enumerate() {
            let to = d.path().join(format!("out{n}/in"));
            unpack(f, &to, false).unwrap();
            assert!(to.join("ok/x").exists() && to.join("ok/link").symlink_metadata().is_err());
            assert!(!d.path().join(format!("out{n}/evil")).exists() && !d.path().join("evil").exists());
        }
        assert!(unpack(Path::new("/etc/hostname"), d.path(), false).is_err());
    }
}
