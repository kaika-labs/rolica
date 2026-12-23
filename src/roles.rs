//! Role library: Markdown files with a TOML header, reusable across projects.
use crate::config::{Access, Paths, write_private};
use anyhow::{Context, Result, bail, ensure};
use rust_embed::RustEmbed;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf};

#[derive(RustEmbed)]
#[folder = "assets/roles"]
struct Builtin;

#[derive(Clone, Debug, Serialize, Deserialize)]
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
    #[serde(default)]
    pub skills: Vec<String>,
    #[serde(default)]
    pub mcps: Vec<String>,
    /// Paths this role may change; empty means the whole project.
    #[serde(default)]
    pub paths: Vec<String>,
    #[serde(default = "one")]
    pub version: u32,
    /// builtin | library | draft
    #[serde(default)]
    pub status: String,
    #[serde(skip_deserializing, default)]
    #[serde(skip_serializing_if = "String::is_empty")]
    pub body: String,
}
fn one() -> u32 {
    1
}

pub const SECTIONS: [&str; 4] = ["## Mission", "## Method", "## Quality bar", "## Limits"];

impl Role {
    pub fn parse(text: &str) -> Result<Role> {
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
        ensure!(valid_name(&self.name), "role names use a-z, 0-9 and dashes, 2 to 40 characters");
        ensure!(!self.title.trim().is_empty(), "a role needs a title");
        ensure!(self.description.trim().len() >= 40, "describe when to use this role and when not to (at least 40 characters)");
        for s in SECTIONS {
            ensure!(self.body.contains(s), "the role instructions need a \"{s}\" section");
        }
        ensure!(self.body.len() < 16_000, "keep role instructions under 16,000 characters");
        ensure!(!(self.gate && self.access == Access::Write), "a reviewer must not have write access");
        Ok(())
    }
}

pub fn valid_name(n: &str) -> bool {
    (2..=40).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') && !n.starts_with('-')
}

pub struct Library {
    paths: Paths,
}

impl Library {
    pub fn new(paths: &Paths) -> Self {
        Library { paths: paths.clone() }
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
        self.all().0.into_iter().find(|r| r.name == name).with_context(|| format!("no role named {name}"))
    }

    /// Save a role, keeping the previous version. The version number is assigned here.
    pub fn save(&self, mut role: Role, status: &str) -> Result<Role> {
        role.check()?;
        for s in &role.skills {
            ensure!(self.skill_dir(s, None).is_some(), "no skill named {s}; available: {}", self.skills().join(", "));
        }
        let mcps = self.mcps()?;
        for m in &role.mcps {
            ensure!(mcps.contains_key(m), "no MCP server named {m} in mcps.toml; available: {}", mcps.keys().cloned().collect::<Vec<_>>().join(", "));
        }
        if let Ok(old) = self.get(&role.name) {
            role.version = old.version + 1;
            let dir = self.paths.roles().join(".history");
            std::fs::create_dir_all(&dir)?;
            write_private(&dir.join(format!("{}@v{}.md", old.name, old.version)), old.render()?.as_bytes())?;
        } else {
            role.version = 1;
        }
        role.status = status.into();
        write_private(&self.file(&role.name), role.render()?.as_bytes())?;
        Ok(role)
    }

    pub fn promote(&self, name: &str) -> Result<()> {
        let mut r = self.get(name)?;
        if r.status != "draft" {
            return Ok(());
        }
        r.status = "library".into();
        write_private(&self.file(name), r.render()?.as_bytes())
    }

    /// Named skills live in Rolica's own folder, the project, or Claude's folder.
    pub fn skill_dir(&self, name: &str, project: Option<&std::path::Path>) -> Option<PathBuf> {
        if !valid_name(name) {
            return None;
        }
        let mut roots = vec![self.paths.skills()];
        if let Some(p) = project {
            roots.push(p.join(".claude/skills"));
            roots.push(p.join(".agents/skills"));
        }
        roots.push(self.paths.home.join(".claude/skills"));
        roots.into_iter().map(|r| r.join(name)).find(|d| d.join("SKILL.md").is_file())
    }

    pub fn skills(&self) -> Vec<String> {
        let mut v: Vec<String> = [self.paths.skills(), self.paths.home.join(".claude/skills")]
            .iter()
            .flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten())
            .filter(|e| e.path().join("SKILL.md").is_file())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v.dedup();
        v
    }

    pub fn mcps(&self) -> Result<BTreeMap<String, McpDef>> {
        match std::fs::read_to_string(self.paths.mcps()) {
            Ok(t) => toml::from_str(&t).context("mcps.toml"),
            Err(_) => Ok(BTreeMap::new()),
        }
    }
}

/// A server the user made available to roles, by name.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct McpDef {
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
}

impl McpDef {
    pub fn resolve(&self, name: &str) -> Result<crate::harness::Mcp> {
        use crate::harness::Mcp;
        let v = |m: &BTreeMap<String, String>| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        match (self.url.is_empty(), self.command.is_empty()) {
            (false, true) => Ok(Mcp::Http { name: name.into(), url: self.url.clone(), headers: v(&self.headers) }),
            (true, false) => Ok(Mcp::Stdio { name: name.into(), command: self.command.clone(), args: self.args.clone(), env: v(&self.env) }),
            _ => bail!("MCP server {name} needs either url or command"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn lib() -> (tempfile::TempDir, Library) {
        let t = tempfile::tempdir().unwrap();
        let paths = Paths { home: t.path().into(), config: t.path().join("c"), data: t.path().join("d") };
        std::fs::create_dir_all(paths.roles()).unwrap();
        (t, Library::new(&paths))
    }
    #[test]
    fn builtins_are_valid() {
        let (_t, l) = lib();
        let (roles, errors) = l.all();
        assert!(errors.is_empty(), "{errors:?}");
        for n in ["leader", "analyzer", "architect", "dev", "qa", "tqa", "verifier", "doc-writer", "context-keeper"] {
            assert!(roles.iter().any(|r| r.name == n), "{n} missing");
        }
    }
    #[test]
    fn save_versions_and_promotes() {
        let (_t, l) = lib();
        let mut r = l.get("dev").unwrap();
        r.name = "db-expert".into();
        assert_eq!(l.save(r.clone(), "draft").unwrap().version, 1);
        assert_eq!(l.save(r, "draft").unwrap().version, 2);
        l.promote("db-expert").unwrap();
        assert_eq!(l.get("db-expert").unwrap().status, "library");
        assert!(l.paths.roles().join(".history/db-expert@v1.md").exists());
    }
    #[test]
    fn weak_roles_are_refused() {
        let (_t, l) = lib();
        let mut r = l.get("dev").unwrap();
        r.name = "../evil".into();
        assert!(l.save(r.clone(), "draft").is_err());
        r.name = "ok".into();
        r.mcps = vec!["nope".into()];
        assert!(l.save(r.clone(), "draft").is_err());
        r.mcps.clear();
        r.body = "do stuff".into();
        assert!(l.save(r, "draft").is_err());
        let mut q = l.get("qa").unwrap();
        q.access = Access::Write;
        assert!(q.check().is_err());
    }
}
