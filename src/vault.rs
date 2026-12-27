//! What must not lie on the disk for everybody to read: logins of the CLIs and keys for MCP servers.
//!
//! One file, each item encrypted on its own (AES-256-GCM). The key to it is kept by what the system has for that:
//! the password store of the desktop, systemd, the macOS keychain or Windows' data protection. Where there is
//! nothing of the kind, it lies in a file of its own, and Rolica says so.
use crate::{config::Paths, os};
use anyhow::{Context, Result, bail, ensure};
use aws_lc_rs::{
    aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey},
    rand,
};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf, sync::Mutex, time::Duration};

type Key = [u8; 32];

/// Who keeps the key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Keeper {
    /// The password store of the desktop: GNOME Keyring, KWallet, KeePassXC.
    Keyring,
    Systemd,
    Keychain,
    Dpapi,
    File,
}

impl Keeper {
    /// For people.
    pub fn describe(self) -> &'static str {
        match self {
            Keeper::Keyring => tr!("encrypted; the key is in this computer's password store"),
            Keeper::Systemd => tr!("encrypted; the system itself guards the key"),
            Keeper::Keychain => tr!("encrypted; the key is in the macOS keychain"),
            Keeper::Dpapi => tr!("encrypted; Windows guards the key with your Windows account"),
            Keeper::File => tr!("encrypted; this computer has no password store, so the key is in a file that only your account may read"),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Safe {
    v: u8,
    id: String,
    keeper: Keeper,
    /// The key as its keeper wants it back, when the keeper does not store it itself.
    #[serde(default)]
    key: String,
    /// Proves that a key is the right one.
    proof: String,
    #[serde(default)]
    items: BTreeMap<String, String>,
}

pub struct Vault {
    file: PathBuf,
    lock: PathBuf,
    /// Not among the data, so that a copy of those is of no use to anybody.
    key_file: PathBuf,
    /// Only the file, as tests want it.
    simple: bool,
    known: Mutex<Option<(String, Key)>>,
}

const PROOF: &str = "rolica";

impl Vault {
    pub fn new(paths: &Paths, simple: bool) -> Vault {
        Vault {
            file: paths.data.join("vault.json"),
            lock: paths.data.join("vault.lock"),
            key_file: paths.config.join("vault.key"),
            simple,
            known: Default::default(),
        }
    }

    pub fn get(&self, name: &str) -> Result<Option<Vec<u8>>> {
        let Some(s) = self.read()? else { return Ok(None) };
        let Some(sealed) = s.items.get(name) else { return Ok(None) };
        Ok(Some(open(&self.key(&s)?, name, sealed)?))
    }

    pub fn names(&self) -> Vec<String> {
        self.read().ok().flatten().map(|s| s.items.into_keys().collect()).unwrap_or_default()
    }

    /// Who keeps the key, once there is one.
    pub fn keeper(&self) -> Option<Keeper> {
        self.read().ok().flatten().map(|s| s.keeper)
    }

    /// Change one item; `None` takes it out.
    pub fn put(&self, name: &str, value: Option<&[u8]>) -> Result<()> {
        // The server and a command in a terminal may both be at it.
        let lock = std::fs::File::create(&self.lock)?;
        lock.lock()?;
        let mut s = match self.read()? {
            Some(s) => s,
            None if value.is_none() => return Ok(()),
            None => self.create()?,
        };
        match value {
            Some(v) => s.items.insert(name.into(), seal(&self.key(&s)?, name, v)?),
            None => s.items.remove(name),
        };
        os::write_private(&self.file, &serde_json::to_vec_pretty(&s)?)
    }

    /// Have the keeper throw the key away. What is encrypted with it can never be read again.
    pub fn throw_away(&self) -> Result<()> {
        let Some(s) = self.read()? else { return Ok(()) };
        match s.keeper {
            Keeper::Keyring | Keeper::Keychain => lose(&s.id),
            // It is in the two files themselves.
            Keeper::File | Keeper::Systemd | Keeper::Dpapi => Ok(()),
        }
    }

    fn read(&self) -> Result<Option<Safe>> {
        match std::fs::read(&self.file) {
            Ok(b) => {
                let s: Safe = serde_json::from_slice(&b).context(tr!("the file with the encrypted logins is damaged"))?;
                ensure!(s.v == 1, tr!("the encrypted logins were written by a newer Rolica"));
                Ok(Some(s))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e).context("vault.json"),
        }
    }

    fn create(&self) -> Result<Safe> {
        let (mut key, mut id) = ([0u8; 32], [0u8; 8]);
        rand::fill(&mut key)?;
        rand::fill(&mut id)?;
        let id = hex::encode(id);
        let order: &[Keeper] = if self.simple {
            &[]
        } else if cfg!(windows) {
            &[Keeper::Dpapi]
        } else if cfg!(target_os = "macos") {
            &[Keeper::Keychain]
        } else {
            &[Keeper::Keyring, Keeper::Systemd]
        };
        for k in order.iter().copied().chain([Keeper::File]) {
            // It must also come back, or everything would be lost with the next start.
            let kept = self.hand_over(k, &id, &key).and_then(|w| Ok((self.ask_back(k, &id, &w)?, w)));
            match kept {
                Ok((back, wrapped)) if back == key => {
                    *self.known.lock().unwrap() = Some((id.clone(), key));
                    return Ok(Safe { v: 1, id, keeper: k, key: wrapped, proof: seal(&key, PROOF, PROOF.as_bytes())?, items: BTreeMap::new() });
                }
                Ok(_) => tracing::warn!("{k:?} gives back another key"),
                Err(e) => tracing::info!("{k:?} cannot keep the key: {e:#}"),
            }
        }
        bail!(tr!("there is no place to keep the key for the encrypted logins"))
    }

    fn key(&self, s: &Safe) -> Result<Key> {
        let mut known = self.known.lock().unwrap();
        if let Some((id, k)) = &*known
            && *id == s.id
        {
            return Ok(*k);
        }
        let k = self.ask_back(s.keeper, &s.id, &s.key).with_context(|| {
            tr!(
                "the key for the encrypted logins cannot be reached; unlock this computer's password store and try again, or sign in to the assistants again"
            )
        })?;
        ensure!(open(&k, PROOF, &s.proof).is_ok_and(|p| p == PROOF.as_bytes()), tr!("the key for the encrypted logins is another one now"));
        *known = Some((s.id.clone(), k));
        Ok(k)
    }

    fn hand_over(&self, keeper: Keeper, id: &str, key: &Key) -> Result<String> {
        match keeper {
            Keeper::File => {
                os::write_private(&self.key_file, BASE64.encode(key).as_bytes())?;
                Ok(String::new())
            }
            _ => keep(keeper, id, key),
        }
    }

    fn ask_back(&self, keeper: Keeper, id: &str, wrapped: &str) -> Result<Key> {
        let k = match keeper {
            Keeper::File => BASE64.decode(std::fs::read_to_string(&self.key_file)?.trim())?,
            _ => give(keeper, id, wrapped)?,
        };
        k.try_into().ok().context("not a key")
    }

    /// Whether everything in there can be read.
    pub fn check(&self) -> Result<()> {
        self.read()?.map(|s| self.key(&s)).transpose().map(drop)
    }

    /// Begin anew when the key is gone for good. What was in there is of no use to anybody.
    pub fn start_over(&self) -> Result<()> {
        *self.known.lock().unwrap() = None;
        match std::fs::remove_file(&self.file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }
}

fn cipher(key: &Key) -> Result<LessSafeKey> {
    Ok(LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key)?))
}

/// The name goes into the seal, so that nobody can put one item in the place of another.
fn seal(key: &Key, name: &str, plain: &[u8]) -> Result<String> {
    let mut nonce = [0u8; NONCE_LEN];
    rand::fill(&mut nonce)?;
    let mut text = plain.to_vec();
    cipher(key)?.seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::from(name.as_bytes()), &mut text)?;
    Ok(BASE64.encode([&nonce[..], &text].concat()))
}

fn open(key: &Key, name: &str, sealed: &str) -> Result<Vec<u8>> {
    let all = BASE64.decode(sealed)?;
    let (nonce, text) = all.split_at_checked(NONCE_LEN).context("too short")?;
    let mut text = text.to_vec();
    let plain = cipher(key)?
        .open_in_place(Nonce::try_assume_unique_for_key(nonce)?, Aad::from(name.as_bytes()), &mut text)
        .map_err(|_| anyhow::anyhow!(tr!("an encrypted login was changed by somebody or does not fit the key")))?;
    Ok(plain.to_vec())
}

/// Services of the desktop may ask the user something, or never answer.
#[allow(dead_code)]
fn in_time<T: Send + 'static>(limit: Duration, f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || tx.send(f()));
    rx.recv_timeout(limit).context("no answer")?
}

/// Run a program that reads a secret from its input, never from its arguments, which others can see.
#[allow(dead_code)]
fn through(program: &str, args: &[&str], input: &[u8]) -> Result<Vec<u8>> {
    use std::{io::Write, process::*};
    let mut c = Command::new(program).args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    c.stdin.take().unwrap().write_all(input)?;
    let o = c.wait_with_output()?;
    ensure!(o.status.success(), "{program}: {}", String::from_utf8_lossy(&o.stderr).trim());
    Ok(o.stdout)
}

#[cfg(target_os = "linux")]
mod system {
    use super::*;
    use secret_service::{EncryptionType, SecretService};
    use std::collections::HashMap;

    /// Talk to the password store on a thread of its own, because this is also called from within the server.
    fn talk<T: Send + 'static>(limit: Duration, f: impl AsyncFnOnce(SecretService) -> Result<T> + Send + 'static) -> Result<T> {
        in_time(limit, || {
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
            rt.block_on(async { f(SecretService::connect(EncryptionType::Dh).await?).await })
        })
    }

    pub fn keep(keeper: Keeper, id: &str, key: &Key) -> Result<String> {
        let (id, key) = (id.to_string(), *key);
        if keeper == Keeper::Systemd {
            return in_time(Duration::from_secs(20), move || {
                let o = through("systemd-creds", &["--user", "--name=rolica", "encrypt", "-", "-"], BASE64.encode(key).as_bytes())?;
                Ok(String::from_utf8(o)?.split_whitespace().collect())
            });
        }
        talk(Duration::from_secs(20), async move |s| {
            let c = s.get_default_collection().await?;
            // One that needs a password now would need it at every start as well.
            ensure!(!c.is_locked().await?, "the password store is locked");
            let about = HashMap::from([("application", "rolica"), ("vault", id.as_str())]);
            c.create_item("Rolica", about, BASE64.encode(key).as_bytes(), true, "text/plain").await?;
            Ok(String::new())
        })
    }

    pub fn give(keeper: Keeper, id: &str, wrapped: &str) -> Result<Vec<u8>> {
        let (id, wrapped) = (id.to_string(), wrapped.to_string());
        if keeper == Keeper::Systemd {
            return in_time(Duration::from_secs(20), move || {
                Ok(BASE64.decode(through("systemd-creds", &["--user", "--name=rolica", "decrypt", "-", "-"], wrapped.as_bytes())?)?)
            });
        }
        // Long enough for somebody to type the password of the store.
        talk(Duration::from_secs(120), async move |s| {
            let found = s.search_items(HashMap::from([("application", "rolica"), ("vault", id.as_str())])).await?;
            if let Some(i) = found.locked.first() {
                i.unlock().await?;
            }
            let i = found.unlocked.first().or(found.locked.first()).context("the password store does not have it")?;
            Ok(BASE64.decode(i.get_secret().await?)?)
        })
    }

    pub fn lose(id: &str) -> Result<()> {
        let id = id.to_string();
        talk(Duration::from_secs(120), async move |s| {
            let found = s.search_items(HashMap::from([("application", "rolica"), ("vault", id.as_str())])).await?;
            for i in found.locked.iter().chain(&found.unlocked) {
                i.unlock().await?;
                i.delete().await?;
            }
            Ok(())
        })
    }
}

#[cfg(target_os = "macos")]
mod system {
    use super::*;

    /// `security` reads whole commands from its input, so the key is in nobody's list of processes.
    pub fn keep(_: Keeper, id: &str, key: &Key) -> Result<String> {
        let line = format!("add-generic-password -U -a {id} -s rolica -l Rolica -w {}\n", BASE64.encode(key));
        in_time(Duration::from_secs(20), move || through("/usr/bin/security", &["-i"], line.as_bytes()))?;
        Ok(String::new())
    }

    pub fn give(_: Keeper, id: &str, _: &str) -> Result<Vec<u8>> {
        let id = id.to_string();
        let o = in_time(Duration::from_secs(120), move || {
            through("/usr/bin/security", &["find-generic-password", "-a", &id, "-s", "rolica", "-w"], b"")
        })?;
        Ok(BASE64.decode(String::from_utf8(o)?.trim())?)
    }

    pub fn lose(id: &str) -> Result<()> {
        let id = id.to_string();
        let r = in_time(Duration::from_secs(120), move || through("/usr/bin/security", &["delete-generic-password", "-a", &id, "-s", "rolica"], b""));
        // One that is not there any more needs no deleting.
        r.map(drop).or_else(|e| if format!("{e:#}").contains("could not be found") { Ok(()) } else { Err(e) })
    }
}

#[cfg(windows)]
mod system {
    use super::*;
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData},
    };

    fn call(input: &[u8], protect: bool) -> Result<Vec<u8>> {
        use std::ptr::{null, null_mut};
        let from = CRYPT_INTEGER_BLOB { cbData: input.len() as u32, pbData: input.as_ptr() as *mut u8 };
        let mut to = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
        // SAFETY: both blobs live through the calls; Windows allocates the answer, which is copied and given back.
        unsafe {
            let ok = if protect {
                CryptProtectData(&from, null(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut to)
            } else {
                CryptUnprotectData(&from, null_mut(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut to)
            };
            if ok == 0 {
                return Err(std::io::Error::last_os_error()).context("data protection");
            }
            let out = std::slice::from_raw_parts(to.pbData, to.cbData as usize).to_vec();
            LocalFree(to.pbData as _);
            Ok(out)
        }
    }
    pub fn keep(_: Keeper, _: &str, key: &Key) -> Result<String> {
        Ok(BASE64.encode(call(key, true)?))
    }
    pub fn give(_: Keeper, _: &str, wrapped: &str) -> Result<Vec<u8>> {
        call(&BASE64.decode(wrapped)?, false)
    }
    pub fn lose(_: &str) -> Result<()> {
        Ok(())
    }
}
use system::{give, keep, lose};

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(d: &std::path::Path) -> Paths {
        let p = Paths { home: d.into(), config: d.join("config"), data: d.join("data") };
        std::fs::create_dir_all(&p.config).unwrap();
        std::fs::create_dir_all(&p.data).unwrap();
        p
    }

    #[test]
    fn nothing_readable_is_on_the_disk() {
        let t = tempfile::tempdir().unwrap();
        let p = paths(t.path());
        let v = Vault::new(&p, true);
        assert!(v.get("a").unwrap().is_none() && v.keeper().is_none(), "no key before there is something to keep");
        v.put("a", None).unwrap();
        assert!(!p.config.join("vault.key").exists());
        v.put("a", Some(b"gho_verysecret")).unwrap();
        v.put("b", Some(b"other")).unwrap();
        let file = std::fs::read_to_string(p.data.join("vault.json")).unwrap();
        assert!(!file.contains("verysecret") && !file.contains(&BASE64.encode("gho_verysecret")), "{file}");
        // Another process, later.
        let w = Vault::new(&p, true);
        assert_eq!(w.get("a").unwrap().unwrap(), b"gho_verysecret");
        w.put("a", None).unwrap();
        assert_eq!((v.get("a").unwrap(), v.names()), (None, vec!["b".to_string()]));

        // One item in the place of another, or a changed one, is found out.
        let mut s = v.read().unwrap().unwrap();
        s.items.insert("a".into(), s.items["b"].clone());
        std::fs::write(&v.file, serde_json::to_vec(&s).unwrap()).unwrap();
        assert!(v.get("a").is_err() && v.get("b").is_ok());

        // Without its key it is worth nothing, and it is not overwritten either.
        std::fs::remove_file(p.config.join("vault.key")).unwrap();
        let x = Vault::new(&p, true);
        assert!(x.get("b").is_err() && x.put("c", Some(b"x")).is_err());
        x.start_over().unwrap();
        x.put("c", Some(b"x")).unwrap();
        assert_eq!(x.get("c").unwrap().unwrap(), b"x");
    }

    /// With what the system really has. Leaves an entry in the password store, so only where that is a throwaway one.
    #[test]
    #[ignore]
    fn the_system_keeps_the_key() {
        let t = tempfile::tempdir().unwrap();
        let p = paths(t.path());
        Vault::new(&p, false).put("a", Some(b"secret")).unwrap();
        let v = Vault::new(&p, false);
        assert_eq!(v.get("a").unwrap().unwrap(), b"secret");
        println!("kept by {:?}", v.keeper().unwrap());
        #[cfg(target_os = "linux")]
        println!(
            "the password store: {:?}",
            keep(Keeper::Keyring, "test", &[7; 32]).and_then(|_| give(Keeper::Keyring, "test", "")).map(|k| k == [7; 32])
        );
        assert!(!p.config.join("vault.key").exists() && v.keeper() != Some(Keeper::File));
    }
}
