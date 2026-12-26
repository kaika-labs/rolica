//! Role library: Markdown files with a TOML header, reusable across projects.
use crate::{
    config::{Access, Paths, write_private},
    models::{EFFORTS, Level},
    store::{Store, What},
};
use anyhow::{Context, Result, bail, ensure};
use rust_embed::RustEmbed;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf};

#[derive(RustEmbed)]
#[folder = "assets/roles"]
struct Builtin;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Role {
    pub name: String,
    pub title: String,
    /// When to use it, and when not to. This is what the leader chooses by.
    pub description: String,
    #[serde(default)]
    pub access: Access,
    /// Judges other tasks and returns a verdict.
    #[serde(default)]
    pub gate: bool,
    /// CLIs in order of preference; empty means any.
    #[serde(default)]
    pub harnesses: Vec<String>,
    /// Model per CLI.
    #[serde(default)]
    pub models: BTreeMap<String, String>,
    /// How hard to think per CLI, where that differs from `effort`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub efforts: BTreeMap<String, String>,
    /// How difficult its work usually is, which chooses the model where nothing else does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub difficulty: Option<Level>,
    #[serde(default)]
    pub skills: Vec<String>,
    #[serde(default)]
    pub mcps: Vec<String>,
    /// Plugins from the store, whole.
    #[serde(default)]
    pub plugins: Vec<String>,
    /// Tools it may use, besides reading; empty means all that its access permits. See `hooks::matches`.
    #[serde(default)]
    pub tools: Vec<String>,
    /// Tools it may never use.
    #[serde(default)]
    pub deny: Vec<String>,
    /// How hard the model should think, see `models::EFFORTS`; empty leaves it to the difficulty.
    #[serde(default)]
    pub effort: String,
    /// Paths this role may change; empty means the whole project.
    #[serde(default)]
    pub paths: Vec<String>,
    #[serde(default = "one")]
    pub version: u32,
    /// builtin | library
    #[serde(default)]
    pub status: String,
    /// Who wrote this version, and why.
    #[serde(default)]
    pub by: String,
    #[serde(default)]
    pub why: String,
    #[serde(skip_deserializing, default)]
    #[serde(skip_serializing_if = "String::is_empty")]
    pub body: String,
}
fn one() -> u32 {
    1
}

/// As editors on Windows write it, in the form that everything here reads.
pub fn plain_text(text: &str) -> std::borrow::Cow<'_, str> {
    let text = text.trim_start_matches('\u{feff}');
    if text.contains('\r') { text.replace("\r\n", "\n").into() } else { text.into() }
}

pub const SECTIONS: [&str; 4] = ["## Mission", "## Method", "## Quality bar", "## Limits"];

impl Role {
    pub fn parse(text: &str) -> Result<Role> {
        let text = plain_text(text);
        let rest = text.strip_prefix("+++\n").context("a role file starts with +++")?;
        let (head, body) = rest.split_once("\n+++\n").context("the role header is not closed with +++")?;
        let mut r: Role = toml::from_str(head).context("role header")?;
        r.body = body.trim().to_string();
        r.check()?;
        Ok(r)
    }

    pub fn render(&self) -> Result<String> {
        let mut head = self.clone();
        head.body.clear();
        Ok(format!("+++\n{}+++\n\n{}\n", toml::to_string(&head)?, self.body))
    }

    pub fn check(&self) -> Result<()> {
        ensure!(valid_name(&self.name), tr!("role names use a-z, 0-9 and dashes, at most 40 characters"));
        ensure!(!self.title.trim().is_empty(), tr!("a role needs a title"));
        ensure!(self.description.trim().len() >= 40, tr!("describe when to use this role and when not to (at least 40 characters)"));
        for s in SECTIONS {
            ensure!(self.body.contains(s), tr!("the role instructions need a \"{0}\" section", s));
        }
        ensure!(self.body.len() < 16_000, tr!("keep role instructions under 16,000 characters"));
        ensure!(!(self.gate && self.access == Access::Write), tr!("a reviewer must not have write access"));
        for r in self.tools.iter().chain(&self.deny) {
            crate::hooks::valid_rule(r)?;
        }
        for e in self.efforts.values().chain([&self.effort]).filter(|e| !e.is_empty()) {
            ensure!(EFFORTS.contains(&e.as_str()), tr!("how hard to think is one of {0}", EFFORTS.join(", ")));
        }
        Ok(())
    }

    /// What this version may do that `old` could not. Giving a role more power is the user's decision.
    pub fn widens(&self, old: &Role) -> Vec<String> {
        let mut out = vec![];
        if self.access > old.access {
            out.push(tr!("\"{0}\" instead of \"{1}\"", crate::actions::access_name(self.access), crate::actions::access_name(old.access)));
        }
        for (what, new, had) in [("MCP server", &self.mcps, &old.mcps), ("plugin", &self.plugins, &old.plugins)] {
            out.extend(new.iter().filter(|n| !had.contains(n)).map(|n| format!("{what} {n}")));
        }
        out.extend(old.deny.iter().filter(|d| !self.deny.contains(d)).map(|d| tr!("no longer forbids {0}", d)));
        if !old.tools.is_empty() {
            if self.tools.is_empty() {
                out.push(tr!("all tools").into());
            }
            out.extend(self.tools.iter().filter(|t| !old.tools.contains(t)).map(|t| tr!("the tool {0}", t)));
        }
        if !old.paths.is_empty() && (self.paths.is_empty() || self.paths.iter().any(|p| !old.paths.contains(p))) {
            out.push(tr!("may change more places").into());
        }
        out
    }
}

pub fn valid_name(n: &str) -> bool {
    (1..=40).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') && !n.starts_with('-')
}

pub struct Library {
    paths: Paths,
    pub store: Store,
}

impl Library {
    pub fn new(paths: &Paths, vault: std::sync::Arc<crate::vault::Vault>) -> Self {
        Library { paths: paths.clone(), store: Store::new(paths, vault) }
    }
    fn file(&self, name: &str) -> PathBuf {
        self.paths.roles().join(format!("{name}.md"))
    }

    /// Built-in roles overlaid with the user's. A broken file is reported, not fatal.
    pub fn all(&self) -> (Vec<Role>, Vec<String>) {
        let mut map = BTreeMap::new();
        let mut errors = vec![];
        for f in Builtin::iter() {
            let d = Builtin::get(&f).expect("embedded");
            match Role::parse(&String::from_utf8_lossy(&d.data)) {
                Ok(mut r) => {
                    r.status = "builtin".into();
                    map.insert(r.name.clone(), r);
                }
                Err(e) => errors.push(format!("{f}: {e:#}")),
            }
        }
        for e in std::fs::read_dir(self.paths.roles()).into_iter().flatten().flatten() {
            let p = e.path();
            if p.extension().is_none_or(|x| x != "md") {
                continue;
            }
            match std::fs::read_to_string(&p).map_err(Into::into).and_then(|t| Role::parse(&t)) {
                Ok(mut r) => {
                    if r.status.is_empty() || r.status == "builtin" {
                        r.status = "library".into();
                    }
                    map.insert(r.name.clone(), r);
                }
                Err(e) => errors.push(format!("{}: {e:#}", p.display())),
            }
        }
        (map.into_values().collect(), errors)
    }

    pub fn get(&self, name: &str) -> Result<Role> {
        self.all().0.into_iter().find(|r| r.name == name).with_context(|| tr!("no role named {0}", name))
    }

    /// Save a role, keeping the previous version. The version number is assigned here.
    pub fn save(&self, mut role: Role) -> Result<Role> {
        role.check()?;
        for (what, names) in [(What::Skill, &role.skills), (What::Mcp, &role.mcps), (What::Plugin, &role.plugins)] {
            if let Some(n) = names.iter().find(|n| !self.store.has(what, n)) {
                bail!(tr!("the store has no {0} named {1}; available: {2}", what, n, self.store.names(what).join(", ")));
            }
        }
        if let Ok(old) = self.get(&role.name) {
            // Saved again without a change: no new version for that.
            let same = Role { version: old.version, status: old.status.clone(), by: old.by.clone(), why: old.why.clone(), ..role.clone() };
            if same.render()? == old.render()? {
                return Ok(old);
            }
            role.version = old.version + 1;
            let dir = self.paths.roles().join(".history");
            std::fs::create_dir_all(&dir)?;
            write_private(&dir.join(format!("{}@v{}.md", old.name, old.version)), old.render()?.as_bytes())?;
        } else {
            role.version = 1;
        }
        role.status = "library".into();
        write_private(&self.file(&role.name), role.render()?.as_bytes())?;
        Ok(role)
    }

    /// Earlier versions, newest first.
    pub fn history(&self, name: &str) -> Vec<Role> {
        let mut out: Vec<Role> = std::fs::read_dir(self.paths.roles().join(".history"))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().rsplit_once("@v").is_some_and(|(n, _)| n == name))
            .filter_map(|e| Role::parse(&std::fs::read_to_string(e.path()).ok()?).ok())
            .collect();
        out.sort_by_key(|r| std::cmp::Reverse(r.version));
        out
    }

    /// Bring back an earlier version, as a new one.
    pub fn revert(&self, name: &str, version: u32) -> Result<Role> {
        let old = self
            .history(name)
            .into_iter()
            .find(|r| r.version == version)
            .with_context(|| tr!("there is no version {0} of the role {1}", version, name))?;
        self.save(Role { by: "user".into(), why: tr!("Back to version {0}", version), ..old })
    }

    /// Remove the user's role. A built-in one of that name comes back as it was.
    pub fn remove(&self, name: &str) -> Result<()> {
        ensure!(valid_name(name), tr!("this is not a valid role name"));
        let r = self.get(name)?;
        ensure!(self.file(name).exists(), tr!("a built-in role cannot be deleted"));
        let dir = self.paths.roles().join(".history");
        std::fs::create_dir_all(&dir)?;
        Ok(std::fs::rename(self.file(name), dir.join(format!("{name}@v{}.md", r.version)))?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn lib() -> (tempfile::TempDir, Library) {
        let t = tempfile::tempdir().unwrap();
        let paths = Paths { home: t.path().into(), config: t.path().join("c"), data: t.path().join("d") };
        std::fs::create_dir_all(paths.roles()).unwrap();
        {
            let vault = std::sync::Arc::new(crate::vault::Vault::new(&paths, true));
            (t, Library::new(&paths, vault))
        }
    }
    #[test]
    fn as_an_editor_on_windows_saves_it() {
        let (_t, l) = lib();
        let text = l.get("dev").unwrap().render().unwrap();
        let there = Role::parse(&format!("\u{feff}{}", text.replace('\n', "\r\n"))).unwrap();
        assert_eq!(there.render().unwrap(), text);
    }
    #[test]
    fn builtins_are_valid() {
        let (_t, l) = lib();
        let (roles, errors) = l.all();
        assert!(errors.is_empty(), "{errors:?}");
        for n in [
            "leader",
            "analyzer",
            "architect",
            "dev",
            "qa",
            "tqa",
            "verifier",
            "doc-writer",
            "context-keeper",
            "researcher",
            "writer",
            "data-analyst",
            "translator",
            "operator",
            "assistant",
            "reviewer",
            "fact-checker",
        ] {
            assert!(roles.iter().any(|r| r.name == n), "{n} missing");
        }
    }
    #[test]
    fn save_versions() {
        let (_t, l) = lib();
        let mut r = l.get("dev").unwrap();
        r.name = "db-expert".into();
        assert_eq!(l.save(r.clone()).unwrap().version, 1);
        assert_eq!(l.save(r.clone()).unwrap().version, 1, "nothing changed");
        r.title = "Other".into();
        assert_eq!(l.save(r).unwrap().version, 2);
        assert_eq!(l.get("db-expert").unwrap().status, "library");
        assert_eq!(l.history("db-expert").iter().map(|r| r.version).collect::<Vec<_>>(), [1]);
        assert_eq!(l.revert("db-expert", 1).unwrap().version, 3);
        assert_eq!(l.revert("db-expert", 1).unwrap().version, 3, "already there");
        l.remove("db-expert").unwrap();
        assert!(l.get("db-expert").is_err() && l.remove("dev").is_err());
    }
    #[test]
    fn more_power_is_noticed() {
        let (_t, l) = lib();
        let old = Role { deny: vec!["web".into()], tools: vec!["shell(git *)".into()], ..l.get("qa").unwrap() };
        assert!(old.widens(&old).is_empty());
        let less = Role { access: Access::Read, tools: vec![], deny: vec!["web".into(), "shell".into()], ..old.clone() };
        assert_eq!(less.widens(&old), [tr!("all tools")]);
        let more = Role { access: Access::Write, mcps: vec!["x".into()], deny: vec![], ..old.clone() };
        assert_eq!(more.widens(&old).len(), 3);
    }
    #[test]
    fn weak_roles_are_refused() {
        let (_t, l) = lib();
        let mut r = l.get("dev").unwrap();
        r.name = "../evil".into();
        assert!(l.save(r.clone()).is_err());
        r.name = "ok".into();
        r.mcps = vec!["nope".into()];
        assert!(l.save(r.clone()).is_err());
        r.mcps.clear();
        r.body = "do stuff".into();
        assert!(l.save(r).is_err());
        let mut q = l.get("qa").unwrap();
        q.access = Access::Write;
        assert!(q.check().is_err());
    }
}
