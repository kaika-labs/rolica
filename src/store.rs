//! The store: skills, MCP servers and plugins from anywhere, shared by all roles and all CLIs.
//!
//! Adding something takes two steps. `look` fetches a source into a waiting area and says what is
//! in it and what it would start; `take` puts the chosen things into the store. Nothing that was
//! fetched is ever executed by either step.
use crate::{
    config::Paths,
    fetch,
    install::{Guide, Recipe},
    lang,
    model::{Time, now},
    os, plain,
    roles::valid_name,
    vault::Vault,
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    Skill,
    Mcp,
    Plugin,
}

impl std::str::FromStr for What {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Self> {
        Ok(match s {
            "skill" => What::Skill,
            "mcp" => What::Mcp,
            "plugin" => What::Plugin,
            _ => bail!(tr!("the kind must be skill, mcp or plugin")),
        })
    }
}

impl std::fmt::Display for What {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self {
            What::Skill => "skill",
            What::Mcp => "mcp",
            What::Plugin => "plugin",
        })
    }
}

/// A value that only the user can give: a key, a folder, an address.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Need {
    pub name: String,
    #[serde(default)]
    pub about: String,
    #[serde(default)]
    pub secret: bool,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub default: String,
}

/// An MCP server. `${NAME}` in its values is filled in when it starts, never before.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct McpDef {
    pub title: String,
    pub about: String,
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub command: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub needs: Vec<Need>,
    /// Only these tools, for everybody; empty for all.
    pub tools: Vec<String>,
    /// Folders outside the project that the server may change.
    pub write: Vec<String>,
}

impl McpDef {
    pub fn check(&self) -> Result<()> {
        ensure!(self.url.is_empty() != self.command.is_empty(), tr!("an MCP server needs exactly one of two: url or command"));
        ensure!(
            self.url.is_empty() || self.url.starts_with("https://") || self.url.starts_with("http://"),
            tr!("the address of an MCP server must begin with http:// or https://")
        );
        Ok(())
    }
    /// What it starts or talks to, as the user should see it before agreeing.
    pub fn runs(&self) -> String {
        if self.url.is_empty() { std::iter::once(&self.command).chain(&self.args).cloned().collect::<Vec<_>>().join(" ") } else { self.url.clone() }
    }
}

/// The pieces of a plugin, so that every CLI can use it and not only the one it was made for.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Parts {
    pub name: String,
    pub version: String,
    pub about: String,
    pub skills: Vec<Doc>,
    pub commands: Vec<Doc>,
    pub agents: Vec<Doc>,
    pub mcps: BTreeMap<String, McpDef>,
    /// In Claude Code's format.
    pub hooks: Value,
    pub needs: Vec<Need>,
    /// Set when it only works inside this CLI.
    pub only: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Doc {
    pub name: String,
    pub about: String,
    pub path: PathBuf,
}

/// Something that can be taken from a source.
#[derive(Clone, Debug, Serialize)]
pub struct Offer {
    pub what: What,
    pub name: String,
    pub about: String,
    /// Commands and addresses it brings along.
    pub runs: Vec<String>,
    pub needs: Vec<Need>,
    pub holds: Vec<String>,
    /// What the user should know before agreeing.
    pub warns: Vec<String>,
    /// Out of the ordinary, so that somebody should read its instructions first.
    pub odd: bool,
    /// How it was installed the last time, if that went well.
    pub known: Option<Recipe>,
    #[serde(skip)]
    pub path: PathBuf,
    #[serde(skip)]
    pub def: Option<McpDef>,
    #[serde(skip)]
    secrets: BTreeMap<String, String>,
}

/// A line in a list of things to install.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    pub about: String,
    pub source: String,
    #[serde(default)]
    pub from: String,
    #[serde(default)]
    pub what: String,
}

#[derive(Debug, Serialize)]
pub struct Found {
    pub id: String,
    pub source: String,
    pub version: String,
    pub offers: Vec<Offer>,
    /// For a source that is itself a list of others.
    pub list: Vec<Entry>,
    /// The version, or what stands for one where there is none.
    #[serde(skip)]
    mark: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Origin {
    pub source: String,
    #[serde(default)]
    pub version: String,
    pub at: Option<Time>,
    #[serde(default)]
    pub by: String,
}

/// Something in the store.
#[derive(Clone, Debug, Serialize)]
pub struct Item {
    pub what: What,
    pub name: String,
    pub title: String,
    pub about: String,
    pub origin: Origin,
    pub runs: Vec<String>,
    pub needs: Vec<Need>,
    /// Needed values that have not been given yet.
    pub missing: Vec<String>,
    pub holds: Vec<String>,
    pub only: String,
    pub tools: Vec<String>,
    pub path: PathBuf,
    /// The MCP servers it brings, as the gate calls them.
    pub servers: Vec<Door>,
}

/// One MCP server of something in the store.
#[derive(Clone, Debug, Serialize)]
pub struct Door {
    pub name: String,
    pub runs: String,
    /// On the web, so that somebody may have to sign in.
    pub web: bool,
}

/// An offer as it waits to be taken.
type Kept = (What, String, Vec<Need>, PathBuf, Option<McpDef>, Values);
type Records = BTreeMap<String, BTreeMap<String, Origin>>;
pub type Values = BTreeMap<String, String>;

/// The item in the vault with what the user gave for servers and plugins.
const VALUES: &str = "values";

/// Held by whoever reads one of the store's files to write it again.
pub fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone)]
pub struct Store {
    paths: Paths,
    vault: Arc<Vault>,
}

/// Any name as one of ours.
pub fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.truncate(40);
    let out = out.trim_matches('-').to_string();
    if out.is_empty() { "x".into() } else { out }
}

/// The header of a Markdown file: plain `key: value` lines and folded blocks, which is all that skills use.
pub fn front(text: &str) -> (BTreeMap<String, String>, &str) {
    let mut out = BTreeMap::new();
    let text = text.trim_start_matches('\u{feff}');
    let Some(rest) = text.strip_prefix("---\n").or_else(|| text.strip_prefix("---\r\n")) else { return (out, text) };
    let Some(end) = rest.find("\n---") else { return (out, text) };
    let body = rest[end + 4..].split_once('\n').map(|x| x.1).unwrap_or("");
    let mut key = String::new();
    for l in rest[..end].lines() {
        if l.starts_with([' ', '\t']) {
            if let Some(v) = out.get_mut(&key) {
                let v: &mut String = v;
                if !v.is_empty() {
                    v.push(' ');
                }
                v.push_str(l.trim());
            }
        } else if let Some((k, v)) = l.split_once(':') {
            key = k.trim().to_string();
            let v = v.trim();
            let v = if matches!(v, ">" | "|" | ">-" | "|-" | ">+" | "|+") { "" } else { v };
            out.insert(key.clone(), v.to_string());
        }
    }
    for v in out.values_mut() {
        for q in ['"', '\''] {
            if v.len() > 1 && v.starts_with(q) && v.ends_with(q) {
                *v = v[1..v.len() - 1].replace("\\\"", "\"");
            }
        }
    }
    (out, body)
}

fn read_json(p: &Path) -> Result<Value> {
    let t = std::fs::read_to_string(p).with_context(|| p.display().to_string())?;
    serde_json::from_str(t.trim_start_matches('\u{feff}')).with_context(|| tr!("{0} is not valid JSON", p.display()))
}

fn word(v: &Value) -> String {
    v.as_str().unwrap_or("").trim().to_string()
}

pub fn is_secret(name: &str) -> bool {
    let n = name.to_uppercase();
    ["KEY", "TOKEN", "SECRET", "PASSWORD", "AUTH", "CREDENTIAL"].iter().any(|w| n.contains(w))
}

/// Variables that a definition mentions: `${NAME}` and `${NAME:-default}`.
pub fn mentioned(texts: &[&str]) -> Vec<(String, String)> {
    let re = regex::Regex::new(r"\$\{([A-Za-z_][A-Za-z0-9_.]*)(?::-([^}]*))?\}").expect("valid");
    let mut out: Vec<(String, String)> = vec![];
    for c in texts.iter().flat_map(|t| re.captures_iter(t)) {
        let (n, d) = (c[1].to_string(), c.get(2).map(|m| m.as_str().to_string()).unwrap_or_default());
        if !n.starts_with("CLAUDE_") && n != "extensionPath" && n != "__dirname" && !out.iter().any(|o| o.0 == n) {
            out.push((n, d));
        }
    }
    out
}

/// One server in any of the notations the CLIs use.
fn server(v: &Value) -> Result<McpDef> {
    let mut d = McpDef { about: word(&v["description"]), url: word(&v["url"]), command: word(&v["command"]), ..Default::default() };
    for k in ["serverUrl", "httpUrl"] {
        if d.url.is_empty() {
            d.url = word(&v[k]);
        }
    }
    // OpenCode writes the program and its arguments as one list.
    let mut args = v["args"].as_array().cloned().unwrap_or_default();
    if let Some(l) = v["command"].as_array() {
        d.command = word(l.first().unwrap_or(&Value::Null));
        args = l[1.min(l.len())..].to_vec();
    }
    d.args = args.iter().map(|a| a.as_str().map(String::from).unwrap_or_else(|| a.to_string())).collect();
    if d.args.is_empty() && d.command.contains(' ') && !Path::new(&d.command).exists() {
        let mut w = d.command.split_whitespace().map(String::from).collect::<Vec<_>>();
        d.command = w.remove(0);
        d.args = w;
    }
    // Written for Windows, where some programs only start through its command line. Rolica knows that by itself.
    if d.command.eq_ignore_ascii_case("cmd") && d.args.len() > 1 && d.args[0].eq_ignore_ascii_case("/c") {
        d.command = d.args.remove(1);
        d.args.remove(0);
    }
    let map = |v: &Value| -> BTreeMap<String, String> {
        v.as_object().into_iter().flatten().map(|(k, v)| (k.clone(), v.as_str().map(String::from).unwrap_or_else(|| v.to_string()))).collect()
    };
    d.env = map(&v["env"]);
    d.env.extend(map(&v["environment"]));
    d.headers = map(&v["headers"]);
    d.headers.extend(map(&v["http_headers"]));
    d.check()?;
    let texts: Vec<&str> = d.env.values().chain(d.headers.values()).chain(&d.args).chain([&d.url]).map(String::as_str).collect();
    d.needs = mentioned(&texts)
        .into_iter()
        .map(|(name, default)| Need { secret: is_secret(&name), required: default.is_empty(), about: word(&v["needs"][&name]), name, default })
        .collect();
    Ok(d)
}

/// The source of what was made here.
pub const OWN: &str = tr!("written in Rolica");

/// Keys written into the pasted text go to the private file and not into the definition.
fn hide_keys(d: &mut McpDef) -> Values {
    let mut out = Values::new();
    let mut hide = |k: &str, v: &mut String| {
        if v.len() < 6 || v.contains("${") || !(is_secret(k) || v.starts_with("Bearer ")) {
            return;
        }
        let name: String = k.to_uppercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
        out.insert(name.clone(), std::mem::replace(v, format!("${{{name}}}")));
        d.needs.push(Need { name, secret: true, required: true, ..Default::default() });
    };
    for (k, v) in d.env.iter_mut().chain(d.headers.iter_mut()) {
        hide(k, v);
    }
    out
}

/// A pasted configuration as a document.
fn pasted(t: &str) -> Result<Value> {
    if t.starts_with('{') {
        serde_json::from_str(t).context(tr!("the configuration is not valid JSON"))
    } else {
        Ok(serde_json::to_value(toml::from_str::<toml::Table>(t)?)?)
    }
}

/// A pasted configuration with the names of its keys in the place of the keys.
fn without_keys(source: &str) -> String {
    let mut out = source.trim().to_string();
    if !out.starts_with('{') && !out.contains("[mcp_servers") {
        return out;
    }
    let all = pasted(&out).and_then(|v| servers(&v)).unwrap_or_default();
    let mut keys: Vec<(String, String)> = all.into_values().flat_map(|mut d| hide_keys(&mut d)).collect();
    // One key may be the beginning of another.
    keys.sort_by_key(|(_, k)| std::cmp::Reverse(k.len()));
    for (name, key) in keys {
        let quoted = json!(key).to_string();
        for k in [key.as_str(), &quoted[1..quoted.len() - 1]] {
            out = out.replace(k, &format!("${{{name}}}"));
        }
    }
    out
}

/// One name for a place, however it is written, and whatever version is asked for.
pub fn place(source: &str, home: &Path) -> String {
    match parse(source, home) {
        Ok(Source::Git { url, sub, .. }) => format!("{}#{sub}", url.trim_end_matches(".git").to_lowercase()),
        Ok(Source::Npm(p, _)) => format!("npm:{}", crate::install::package(&p)),
        Ok(Source::Pypi(p, _)) => format!("pypi:{}", crate::install::package(&p)),
        _ => source.trim().into(),
    }
}

/// All servers in a settings file of any CLI.
fn servers(v: &Value) -> Result<BTreeMap<String, McpDef>> {
    let mut out = BTreeMap::new();
    let map = ["mcpServers", "servers", "mcp", "mcp_servers"]
        .iter()
        .find_map(|k| v[*k].as_object())
        .or_else(|| v.as_object())
        .context(tr!("no MCP server was found"))?;
    let one = v["command"].is_string() || v["url"].is_string();
    if one {
        let name = [word(&v["name"]), word(&v["url"]), word(&v["command"])].into_iter().find(|s| !s.is_empty()).unwrap_or_default();
        out.insert(slug(&name), server(v)?);
        return Ok(out);
    }
    for (k, s) in map.iter().filter(|(_, s)| s.is_object()) {
        out.insert(slug(k), server(s).with_context(|| k.clone())?);
    }
    ensure!(!out.is_empty(), tr!("no MCP server was found"));
    Ok(out)
}

fn need(name: &str, v: &Value) -> Need {
    let about = [word(&v["title"]), word(&v["description"])].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(": ");
    let default = match &v["default"] {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        Value::Array(a) => a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(","),
        x => x.to_string(),
    };
    Need {
        name: name.into(),
        about,
        secret: v["sensitive"] == json!(true)
            || v["isSecret"] == json!(true)
            || (v["sensitive"].is_null() && v["isSecret"].is_null() && is_secret(name)),
        required: (v["required"] == json!(true) || v["isRequired"] == json!(true)) && default.is_empty(),
        default,
    }
}

fn docs(dir: &Path) -> Vec<Doc> {
    let mut out: Vec<Doc> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let p = if p.is_dir() { p.join("SKILL.md") } else { p };
            let named = p.extension().is_some_and(|x| x == "md") && !p.ends_with("README.md");
            if !named || !p.is_file() {
                return None;
            }
            let file = if p.ends_with("SKILL.md") { p.parent()?.file_name()? } else { p.file_stem()? };
            Some(Doc { name: file.to_string_lossy().into_owned(), about: about(&p), path: p })
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// What a plugin folder holds. Understands Claude Code plugins, Gemini extensions, MCP bundles and OpenCode plugins.
pub fn read_plugin(dir: &Path) -> Result<Parts> {
    let mut p = Parts { name: dir.file_name().unwrap_or_default().to_string_lossy().into_owned(), ..Default::default() };
    let manifest = dir.join(".claude-plugin/plugin.json");
    let gemini = dir.join("gemini-extension.json");
    let head = if manifest.is_file() {
        read_json(&manifest)?
    } else if gemini.is_file() {
        read_json(&gemini)?
    } else {
        json!({})
    };
    for (to, k) in [(&mut p.name, "name"), (&mut p.version, "version"), (&mut p.about, "description")] {
        if let Some(s) = head[k].as_str() {
            *to = s.trim().into();
        }
    }
    // A path in a manifest may not lead out of the plugin.
    let inside = |rel: &str| -> Option<PathBuf> {
        let q = os::real(&dir.join(rel.trim_start_matches("./"))).ok()?;
        q.starts_with(os::real(dir).ok()?).then_some(q)
    };
    let list = |v: &Value| -> Vec<String> {
        match v {
            Value::String(s) => vec![s.clone()],
            Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(String::from)).collect(),
            _ => vec![],
        }
    };
    for (to, k) in [(&mut p.skills, "skills"), (&mut p.commands, "commands"), (&mut p.agents, "agents")] {
        to.extend(docs(&dir.join(k)));
        for q in list(&head[k]).iter().filter_map(|r| inside(r)) {
            let more = if q.join("SKILL.md").is_file() || q.is_file() {
                let file = if q.is_dir() { q.join("SKILL.md") } else { q.clone() };
                vec![Doc { name: q.file_stem().unwrap_or_default().to_string_lossy().into_owned(), about: about(&file), path: file }]
            } else {
                docs(&q)
            };
            to.extend(more);
        }
        let mut seen = BTreeSet::new();
        to.retain(|d| seen.insert(d.path.clone()));
    }
    let mut add = |v: &Value| -> Result<()> {
        p.mcps.extend(servers(v)?);
        Ok(())
    };
    if dir.join(".mcp.json").is_file() {
        add(&read_json(&dir.join(".mcp.json"))?)?;
    }
    match &head["mcpServers"] {
        v @ Value::Object(_) => add(&json!({"mcpServers":v}))?,
        v => {
            for q in list(v).iter().filter_map(|r| inside(r)).filter(|q| q.extension().is_some_and(|x| x == "json")) {
                add(&read_json(&q)?)?;
            }
        }
    }
    let mut hooks = vec![];
    if dir.join("hooks/hooks.json").is_file() {
        hooks.push(read_json(&dir.join("hooks/hooks.json"))?);
    }
    match &head["hooks"] {
        v @ Value::Object(_) => hooks.push(v.clone()),
        v => {
            for q in list(v).iter().filter_map(|r| inside(r)) {
                hooks.push(read_json(&q)?);
            }
        }
    }
    let mut merged = serde_json::Map::new();
    for h in hooks {
        let h = if h["hooks"].is_object() { &h["hooks"] } else { &h };
        for (event, l) in h.as_object().into_iter().flatten() {
            if let (Some(l), Value::Array(to)) = (l.as_array(), merged.entry(event.clone()).or_insert(json!([]))) {
                to.extend(l.iter().cloned());
            }
        }
    }
    p.hooks = Value::Object(merged);
    for (k, v) in head["userConfig"].as_object().into_iter().flatten() {
        p.needs.push(need(&format!("user_config.{k}"), v));
    }
    for s in head["settings"].as_array().into_iter().flatten() {
        // Gemini extensions name the environment variable they want.
        p.needs.push(Need {
            name: word(&s["envVar"]),
            about: [word(&s["name"]), word(&s["description"])].join(": "),
            secret: s["sensitive"] == json!(true),
            required: false,
            default: String::new(),
        });
    }
    for d in p.mcps.values() {
        for n in &d.needs {
            if !p.needs.iter().any(|o| o.name == n.name) {
                p.needs.push(n.clone());
            }
        }
    }
    let package = dir.join("package.json");
    if !manifest.is_file() && !gemini.is_file() && package.is_file() {
        let v = read_json(&package)?;
        if ["dependencies", "peerDependencies", "devDependencies"].iter().any(|k| !v[*k]["@opencode-ai/plugin"].is_null()) {
            p.only = "opencode".into();
            (p.name, p.version, p.about) = (word(&v["name"]), word(&v["version"]), word(&v["description"]));
        }
    }
    p.name = slug(&p.name);
    Ok(p)
}

fn about(file: &Path) -> String {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    front(&text).0.remove("description").unwrap_or_default()
}

/// `node`, `npx` and `uvx` need the package's name and version; both registries tell.
fn npm(spec: &str) -> Result<(String, String, String)> {
    let at = spec[1.min(spec.len())..].find('@').map(|i| i + 1);
    let (name, want) = at.map_or((spec, "latest"), |i| (&spec[..i], &spec[i + 1..]));
    ensure!(
        !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"@/._-".contains(&b)),
        tr!("not a valid npm package name: {0}", spec)
    );
    let v = fetch::json(&format!("https://registry.npmjs.org/{}/{want}", name.replace('/', "%2f")))?;
    Ok((name.into(), word(&v["version"]), word(&v["description"])))
}

fn pypi(spec: &str) -> Result<(String, String, String)> {
    let (name, want) = spec.split_once("==").or_else(|| spec.split_once('@')).unwrap_or((spec, ""));
    let bare = name.split('[').next().unwrap_or(name);
    ensure!(
        !bare.is_empty() && bare.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)),
        tr!("not a valid PyPI package name: {0}", spec)
    );
    let v = fetch::json(&format!("https://pypi.org/pypi/{bare}/json"))?;
    let version = if want.is_empty() || want == "latest" { word(&v["info"]["version"]) } else { want.into() };
    Ok((name.into(), version, word(&v["info"]["summary"])))
}

/// A server as the MCP Registry describes it.
fn from_registry(s: &Value) -> Result<(String, McpDef)> {
    let full = word(&s["name"]);
    let mut d = McpDef { title: word(&s["title"]), about: word(&s["description"]), ..Default::default() };
    let values = |list: &Value, needs: &mut Vec<Need>| -> Vec<String> {
        let mut out = vec![];
        for a in list.as_array().into_iter().flatten() {
            let value = word(&a["value"]);
            let hint = [word(&a["valueHint"]), word(&a["name"])].into_iter().find(|x| !x.is_empty()).unwrap_or("value".into());
            let var = hint.trim_start_matches('-').to_uppercase().replace(|c: char| !c.is_ascii_alphanumeric(), "_");
            if a["type"] == "named" {
                if value.is_empty() && a["isRequired"] != json!(true) {
                    continue;
                }
                out.push(word(&a["name"]));
            }
            if !value.is_empty() {
                out.push(value);
            } else if a["type"] != "named" || a["isRequired"] == json!(true) {
                if a["isRequired"] != json!(true) && a["default"].is_null() {
                    continue;
                }
                needs.push(need(&var, a));
                out.push(format!("${{{var}}}"));
            }
        }
        out
    };
    let mut needs = vec![];
    let packages: Vec<&Value> = s["packages"].as_array().into_iter().flatten().collect();
    let pick = packages.iter().find(|p| matches!(p["registryType"].as_str(), Some("npm" | "pypi")) && p["transport"]["type"] == "stdio");
    if let Some(p) = pick {
        let (id, v) = (word(&p["identifier"]), word(&p["version"]));
        let runtime = values(&p["runtimeArguments"], &mut needs);
        if p["registryType"] == "npm" {
            d.command = "npx".into();
            d.args = vec!["-y".into()];
            d.args.extend(runtime.into_iter().filter(|a| a != "-y"));
            d.args.push(if v.is_empty() { id } else { format!("{id}@{v}") });
        } else {
            d.command = "uvx".into();
            d.args = runtime;
            d.args.push(if v.is_empty() { id } else { format!("{id}=={v}") });
        }
        d.args.extend(values(&p["packageArguments"], &mut needs));
        for e in p["environmentVariables"].as_array().into_iter().flatten() {
            let n = need(&word(&e["name"]), e);
            d.env.insert(n.name.clone(), format!("${{{}}}", n.name));
            needs.push(n);
        }
    } else if let Some(r) = s["remotes"].as_array().and_then(|r| r.iter().find(|r| r["type"] == "streamable-http").or(r.first())) {
        d.url = word(&r["url"]);
        let asked = regex::Regex::new(r"\{[^}]*\}").expect("valid");
        for h in r["headers"].as_array().into_iter().flatten() {
            let var = word(&h["name"]).to_uppercase().replace('-', "_");
            let v = word(&h["value"]);
            // `Bearer {token}`: the part in braces is what is asked for.
            let v = if v.is_empty() { format!("${{{var}}}") } else { asked.replace(&v, format!("$${{{var}}}")).into_owned() };
            if v.contains("${") {
                needs.push(need(&var, h));
            }
            d.headers.insert(word(&h["name"]), v);
        }
    } else {
        bail!(tr!("{0} only comes as Docker or in another form that Rolica cannot run by itself; please paste its configuration", full));
    }
    d.needs = needs;
    d.check()?;
    Ok((slug(full.rsplit('/').next().unwrap_or(&full)), d))
}

/// Where a source leads.
#[derive(Debug, PartialEq)]
enum Source {
    Git { url: String, at: String, sub: String },
    Folder(PathBuf),
    File(PathBuf),
    Download(String),
    Remote(String),
    Npm(String, Vec<String>),
    Pypi(String, Vec<String>),
    Registry(String),
    Text(String),
}

fn parse(src: &str, home: &Path) -> Result<Source> {
    let s = src.trim();
    ensure!(!s.is_empty(), tr!("please name a source"));
    if s.starts_with('{') || s.starts_with("---") || s.contains("[mcp_servers") {
        return Ok(Source::Text(s.into()));
    }
    let words: Vec<String> = s.split_whitespace().map(String::from).collect();
    let after = |n: usize| -> (String, Vec<String>) {
        let rest: Vec<String> = words[n..].iter().filter(|w| !matches!(w.as_str(), "-y" | "--yes")).cloned().collect();
        (rest.first().cloned().unwrap_or_default(), rest.get(1..).unwrap_or(&[]).to_vec())
    };
    match words[0].as_str() {
        "npx" | "bunx" => {
            let (p, a) = after(1);
            return Ok(Source::Npm(p, a));
        }
        "uvx" => {
            let (p, a) = after(1);
            return Ok(Source::Pypi(p, a));
        }
        // The line that most server pages show: claude mcp add name -- npx -y package
        "claude" | "codex" | "gemini" if words.get(1).is_some_and(|w| w == "mcp") => {
            if let Some(i) = words.iter().position(|w| w == "--") {
                return parse(&words[i + 1..].join(" "), home);
            }
            if let Some(u) = words.iter().find(|w| w.starts_with("https://") || w.starts_with("http://")) {
                return Ok(Source::Remote(u.clone()));
            }
            bail!(tr!("this command line is not clear; please paste the part after --"));
        }
        _ => {}
    }
    for (p, f) in [("npm:", Source::Npm as fn(String, Vec<String>) -> Source), ("pypi:", Source::Pypi)] {
        if let Some(r) = s.strip_prefix(p) {
            let mut w = r.split_whitespace().map(String::from);
            return Ok(f(w.next().unwrap_or_default(), w.collect()));
        }
    }
    if let Some(r) = s.strip_prefix("mcp:") {
        return Ok(Source::Registry(r.into()));
    }
    let local = os::expand(s, home);
    if local.is_absolute() || s.starts_with("./") || s.starts_with("../") {
        let p = os::real(&local).with_context(|| tr!("{0} was not found", s))?;
        return Ok(if p.is_dir() { Source::Folder(p) } else { Source::File(p) });
    }
    if let Some(rest) =
        s.strip_prefix("https://github.com/").or_else(|| s.strip_prefix("http://github.com/")).or_else(|| s.strip_prefix("github.com/"))
    {
        let archive = rest.contains("/releases/download/") || rest.contains("/archive/");
        if !archive {
            let mut seg = rest.trim_end_matches('/').splitn(4, '/');
            let (o, r) = (seg.next().unwrap_or(""), seg.next().unwrap_or("").trim_end_matches(".git"));
            ensure!(!o.is_empty() && !r.is_empty(), tr!("the GitHub address lacks the name of the repository"));
            let (mut at, mut sub) = (String::new(), String::new());
            if let (Some("tree" | "blob"), Some(t)) = (seg.next(), seg.next()) {
                let (a, b) = t.split_once('/').unwrap_or((t, ""));
                (at, sub) = (a.into(), b.trim_end_matches("/SKILL.md").trim_end_matches("SKILL.md").into());
            }
            return Ok(Source::Git { url: format!("https://github.com/{o}/{r}"), at, sub });
        }
    }
    if s.starts_with("https://") || s.starts_with("http://") {
        let (bare, at) = s.split_once('#').unwrap_or((s, ""));
        let path = bare.split('?').next().unwrap_or(bare);
        if path.ends_with(".git") || s.starts_with("https://gitlab.com/") || s.starts_with("https://codeberg.org/") {
            return Ok(Source::Git { url: bare.into(), at: at.into(), sub: String::new() });
        }
        if [".zip", ".tgz", ".tar.gz", ".mcpb", ".dxt", ".md", ".skill", ".json"].iter().any(|e| path.ends_with(e)) {
            return Ok(Source::Download(s.into()));
        }
        return Ok(Source::Remote(s.into()));
    }
    if s.starts_with("git@") || s.starts_with("ssh://") {
        return Ok(Source::Git { url: s.into(), at: String::new(), sub: String::new() });
    }
    let (path, at) = s.split_once('@').unwrap_or((s, ""));
    let mut seg = path.splitn(3, '/');
    let ok = |x: &str| !x.is_empty() && x.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
    if let (Some(o), Some(r)) = (seg.next(), seg.next())
        && ok(o)
        && ok(r)
    {
        return Ok(Source::Git { url: format!("https://github.com/{o}/{r}"), at: at.into(), sub: seg.next().unwrap_or("").into() });
    }
    bail!(tr!(
        "\"{0}\" is not clear. Enter a web address, owner/repository on GitHub, a folder or file on this computer, npm:package, pypi:package, or paste an MCP configuration",
        s
    ))
}

/// Fetch a repository as plain files. Its hooks, filters and submodules stay asleep.
fn git(args: &[&str]) -> Result<String> {
    let mut c = Command::new("git");
    c.args(["-c", "core.hooksPath=/dev/null", "-c", "core.symlinks=false", "-c", "protocol.ext.allow=never", "-c", "core.fsmonitor=false"]);
    c.args(["-c", "filter.lfs.smudge=", "-c", "filter.lfs.required=false", "-c", "core.longpaths=true"]);
    // Tidying up in the background takes files away while they are being read.
    c.args(["-c", "gc.auto=0", "-c", "maintenance.auto=false"]);
    c.args(args).env("GIT_TERMINAL_PROMPT", "0").env("LC_ALL", "C").env("GIT_LFS_SKIP_SMUDGE", "1").stdin(std::process::Stdio::null());
    os::detach(&mut c);
    let o = c.output().context(tr!("Git is needed to fetch this repository"))?;
    let said = String::from_utf8_lossy(&o.stderr);
    let offline =
        ["Could not resolve host", "Failed to connect", "Couldn't connect", "Could not connect", "Connection timed out", "Network is unreachable"];
    ensure!(o.status.success() || !offline.iter().any(|w| said.contains(w)), "{}", crate::plain::OFFLINE);
    ensure!(o.status.success(), "{}", said.trim());
    Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
}
fn is_commit(at: &str) -> bool {
    at.len() >= 40 && at.bytes().all(|b| b.is_ascii_hexdigit())
}

/// What a repository has now, without fetching it. None if it does not say.
fn head(url: &str, at: &str) -> Option<String> {
    if is_commit(at) {
        return Some(at.to_lowercase());
    }
    if at.starts_with('-') || url.starts_with('-') {
        return None;
    }
    // A branch comes before a tag of the same name, as with `clone`. The second line of a tag names its commit.
    let names =
        if at.is_empty() { vec!["HEAD".into()] } else { vec![format!("refs/heads/{at}"), format!("refs/tags/{at}^{{}}"), format!("refs/tags/{at}")] };
    let mut args = vec!["ls-remote", "--", url];
    args.extend(names.iter().map(String::as_str));
    let said = git(&args).ok()?;
    names.iter().find_map(|n| said.lines().find_map(|l| l.split_once('\t').filter(|(_, r)| r == n).map(|(h, _)| h.to_string())))
}

/// Tells whether two copies hold the same, for sources that have no versions.
fn mark(tree: &Path, offers: &[Offer]) -> Result<String> {
    use sha2::{Digest, Sha256};
    fn below(d: &Path, root: &Path, out: &mut Vec<String>) -> Result<()> {
        // What is only a configuration has no files at all.
        if d == root && !d.exists() {
            return Ok(());
        }
        for e in std::fs::read_dir(d)? {
            let e = e?;
            let (p, t) = (e.path(), e.file_type()?);
            if t.is_dir() && e.file_name() != ".git" {
                below(&p, root, out)?;
            } else if t.is_file() {
                out.push(format!("{} {}", p.strip_prefix(root)?.display(), fetch::sums(&p)?.sha256));
            }
        }
        Ok(())
    }
    let mut all = vec![];
    below(tree, tree, &mut all)?;
    all.extend(offers.iter().filter_map(|o| o.def.as_ref().map(|d| format!("{} {}", o.name, json!(d)))));
    all.sort();
    Ok(hex::encode(Sha256::digest(all.join("\n")))[..12].into())
}

fn clone(url: &str, at: &str, to: &Path) -> Result<String> {
    let dir = to.to_string_lossy();
    ensure!(!at.starts_with('-') && !url.starts_with('-'), tr!("not a valid source"));
    if is_commit(at) {
        git(&["init", "-q", &dir])?;
        git(&["-C", &dir, "fetch", "-q", "--depth", "1", "--no-tags", url, at])?;
        git(&["-C", &dir, "checkout", "-q", "--detach", "FETCH_HEAD"])?;
    } else {
        let mut a = vec!["clone", "-q", "--depth", "1", "--no-tags", "--single-branch"];
        if !at.is_empty() {
            a.extend(["--branch", at]);
        }
        a.extend(["--", url, &dir]);
        git(&a).with_context(|| tr!("{0} could not be fetched", url))?;
    }
    let head = git(&["-C", &dir, "rev-parse", "HEAD"])?;
    std::fs::remove_dir_all(to.join(".git"))?;
    Ok(head)
}

impl Store {
    pub fn new(paths: &Paths, vault: Arc<Vault>) -> Self {
        Store { paths: paths.clone(), vault }
    }
    /// Where everything of the store lies.
    pub fn config(&self) -> &Path {
        &self.paths.config
    }
    pub fn user_home(&self) -> &Path {
        &self.paths.home
    }
    fn plugins(&self) -> PathBuf {
        self.paths.config.join("plugins")
    }
    /// The files of MCP servers that came as a bundle.
    pub fn bundles(&self) -> PathBuf {
        self.paths.config.join("bundles")
    }
    fn stage(&self) -> PathBuf {
        self.paths.data.join("stage")
    }
    fn records_file(&self) -> PathBuf {
        self.paths.config.join("store.toml")
    }
    fn records(&self) -> Records {
        std::fs::read_to_string(self.records_file()).ok().and_then(|t| toml::from_str(&t).ok()).unwrap_or_default()
    }
    fn record(&self, what: What, name: &str, o: Option<Origin>) -> Result<()> {
        let mut r = self.records();
        let m = r.entry(what.to_string()).or_default();
        match o {
            Some(o) => m.insert(name.into(), o),
            None => m.remove(name),
        };
        Ok(std::fs::write(self.records_file(), toml::to_string_pretty(&r)?)?)
    }
    fn all_values(&self) -> Result<BTreeMap<String, Values>> {
        Ok(self.vault.get(VALUES)?.map(|b| serde_json::from_slice(&b)).transpose()?.unwrap_or_default())
    }
    fn save_values(&self, all: &BTreeMap<String, Values>) -> Result<()> {
        self.vault.put(VALUES, (!all.is_empty()).then(|| serde_json::to_vec(all)).transpose()?.as_deref())
    }
    /// Earlier versions kept these in a file as they were.
    pub fn adopt_old_values(&self) -> Result<()> {
        // And they noted a pasted configuration together with the keys in it.
        let mut known = self.records();
        let mut changed = false;
        for o in known.values_mut().flat_map(|m| m.values_mut()) {
            let clean = without_keys(&o.source);
            changed |= clean != o.source;
            o.source = clean;
        }
        if changed {
            std::fs::write(self.records_file(), toml::to_string_pretty(&known)?)?;
        }
        let old = self.paths.data.join("secrets.toml");
        let Ok(text) = std::fs::read_to_string(&old) else { return Ok(()) };
        let mut all: BTreeMap<String, Values> = toml::from_str(&text)?;
        all.extend(self.all_values()?);
        self.save_values(&all)?;
        Ok(std::fs::remove_file(old)?)
    }
    /// What the user gave for one server or plugin.
    pub fn values(&self, name: &str) -> Values {
        match self.all_values() {
            Ok(mut all) => all.remove(name).unwrap_or_default(),
            Err(e) => {
                tracing::error!("what was given for {name}: {e:#}");
                Values::new()
            }
        }
    }
    /// An empty value takes a setting back.
    pub fn set_values(&self, name: &str, values: &Values) -> Result<()> {
        let _one = one_at_a_time();
        self.put_values(name, values)
    }
    fn put_values(&self, name: &str, values: &Values) -> Result<()> {
        let mut all = self.all_values()?;
        let m = all.entry(name.into()).or_default();
        for (k, v) in values {
            if v.trim().is_empty() {
                m.remove(k);
            } else {
                m.insert(k.clone(), v.trim().into());
            }
        }
        if m.is_empty() {
            all.remove(name);
        }
        self.save_values(&all)
    }

    /// What the user set for a plugin, as Claude Code hands it on.
    pub fn plugin_options(&self, plugin: &str) -> Vec<(String, String)> {
        let name = |k: &str| Some(format!("CLAUDE_PLUGIN_OPTION_{}", k.strip_prefix("user_config.")?.to_uppercase()));
        self.values(plugin).into_iter().filter_map(|(k, v)| Some((name(&k)?, v))).collect()
    }

    // ---- what is there

    pub fn mcps(&self) -> Result<BTreeMap<String, McpDef>> {
        match std::fs::read_to_string(self.paths.mcps()) {
            Ok(t) => toml::from_str(&t).context("mcps.toml"),
            Err(_) => Ok(BTreeMap::new()),
        }
    }
    fn save_mcps(&self, m: &BTreeMap<String, McpDef>) -> Result<()> {
        os::write_private(&self.paths.mcps(), toml::to_string_pretty(m)?.as_bytes())
    }

    /// Named skills live in Rolica's own folder, the project, or Claude's folder.
    pub fn skill_dir(&self, name: &str, project: Option<&Path>) -> Option<PathBuf> {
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

    pub fn plugin_dir(&self, name: &str) -> Option<PathBuf> {
        let d = self.plugins().join(name);
        (valid_name(name) && d.is_dir()).then_some(d)
    }

    pub fn plugin(&self, name: &str) -> Result<Parts> {
        self.parts(&self.plugin_dir(name).with_context(|| tr!("there is no plugin {0}", name))?)
    }

    /// A plugin as it is used here: with what had to be changed so that its servers start.
    fn parts(&self, dir: &Path) -> Result<Parts> {
        let mut p = read_plugin(dir)?;
        let fixes = self.fixes();
        for (n, d) in &mut p.mcps {
            if let Some(now) = fixes.get(&format!("{}-{n}", p.name)).and_then(|f| f.on(d)) {
                p.needs.extend(now.needs.iter().filter(|n| !d.needs.contains(n)).cloned());
                *d = now;
            }
        }
        let mut seen = BTreeSet::new();
        p.needs.retain(|n| seen.insert(n.name.clone()));
        Ok(p)
    }

    /// The server that the gate calls by this name: one of its own, or PLUGIN-SERVER with the plugin it belongs to.
    pub fn server(&self, name: &str) -> Result<(McpDef, Option<(PathBuf, Parts)>)> {
        if let Some(d) = self.mcps()?.remove(name) {
            return Ok((d, None));
        }
        let mut plugins: Vec<_> = std::fs::read_dir(self.plugins()).into_iter().flatten().flatten().collect();
        plugins.sort_by_key(|e| e.file_name());
        for e in plugins {
            let plugin = e.file_name().to_string_lossy().into_owned();
            let Some(inner) = name.strip_prefix(&format!("{plugin}-")).filter(|_| valid_name(&plugin)) else { continue };
            if let Ok(p) = self.parts(&e.path())
                && let Some(d) = p.mcps.get(inner).cloned()
            {
                return Ok((d, Some((e.path(), p))));
            }
        }
        bail!(tr!("there is no MCP server {0}", name))
    }

    /// Whose values a server uses: its own, or those of its plugin.
    pub fn owner(&self, name: &str) -> String {
        self.server(name).ok().and_then(|s| s.1).map_or_else(|| name.to_string(), |(_, p)| p.name)
    }

    pub fn has(&self, what: What, name: &str) -> bool {
        match what {
            What::Skill => self.skill_dir(name, None).is_some(),
            What::Mcp => self.mcps().is_ok_and(|m| m.contains_key(name)),
            What::Plugin => self.plugin_dir(name).is_some(),
        }
    }

    /// What a name in the store stands for. Only a name used twice needs to be told apart.
    pub fn kind_of(&self, name: &str, what: Option<&str>) -> Result<What> {
        if let Some(w) = what {
            return w.parse();
        }
        let all: Vec<What> = [What::Skill, What::Mcp, What::Plugin].into_iter().filter(|w| self.has(*w, name)).collect();
        match all[..] {
            [one] => Ok(one),
            [] => bail!(tr!("the store has no {0}", name)),
            _ => bail!(tr!(
                "several things are called {0}; please say which: {1}",
                name,
                all.iter().map(|w| w.to_string()).collect::<Vec<_>>().join(" hay ")
            )),
        }
    }

    /// Everything, with a line per broken piece.
    pub fn items(&self) -> (Vec<Item>, Vec<String>) {
        let (mut out, mut bad) = (vec![], vec![]);
        let rec = self.records();
        let origin = |w: What, n: &str| rec.get(&w.to_string()).and_then(|m| m.get(n)).cloned().unwrap_or_default();
        let values = self.all_values().unwrap_or_default();
        let missing = |name: &str, needs: &[Need]| -> Vec<String> {
            needs
                .iter()
                .filter(|n| n.required && values.get(name).is_none_or(|v| !v.contains_key(&n.name)) && std::env::var_os(&n.name).is_none())
                .map(|n| n.name.clone())
                .collect()
        };
        for (dir, own) in [(self.paths.skills(), true), (self.paths.home.join(".claude/skills"), false)] {
            for d in docs(&dir).into_iter().filter(|d| d.path.ends_with("SKILL.md") && valid_name(&d.name)) {
                if out.iter().any(|i: &Item| i.name == d.name) {
                    continue;
                }
                let mut o = origin(What::Skill, &d.name);
                if !own {
                    o.source = "~/.claude/skills".into();
                }
                out.push(Item {
                    what: What::Skill,
                    title: d.name.clone(),
                    name: d.name,
                    about: d.about,
                    origin: o,
                    runs: vec![],
                    needs: vec![],
                    missing: vec![],
                    holds: vec![],
                    only: String::new(),
                    tools: vec![],
                    path: d.path.parent().unwrap_or(&dir).into(),
                    servers: vec![],
                });
            }
        }
        match self.mcps() {
            Ok(m) => {
                for (name, d) in m {
                    let door = Door { name: name.clone(), runs: d.runs(), web: !d.url.is_empty() };
                    out.push(Item {
                        what: What::Mcp,
                        title: if d.title.is_empty() { name.clone() } else { d.title.clone() },
                        about: d.about.clone(),
                        origin: origin(What::Mcp, &name),
                        runs: vec![d.runs()],
                        missing: missing(&name, &d.needs),
                        needs: d.needs,
                        holds: vec![],
                        only: String::new(),
                        tools: d.tools,
                        path: PathBuf::new(),
                        servers: vec![door],
                        name,
                    });
                }
            }
            Err(e) => bad.push(format!("{e:#}")),
        }
        for e in std::fs::read_dir(self.plugins()).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !valid_name(&name) {
                continue;
            }
            match self.parts(&e.path()) {
                Ok(p) => out.push(Item {
                    servers: p.mcps.iter().map(|(n, d)| Door { name: format!("{name}-{n}"), runs: d.runs(), web: !d.url.is_empty() }).collect(),
                    what: What::Plugin,
                    title: name.clone(),
                    about: p.about.clone(),
                    origin: origin(What::Plugin, &name),
                    runs: runs(&p),
                    missing: missing(&name, &p.needs),
                    holds: holds(&p),
                    needs: p.needs,
                    only: p.only,
                    tools: vec![],
                    path: e.path(),
                    name,
                }),
                Err(e) => bad.push(format!("plugin {name}: {e:#}")),
            }
        }
        out.sort_by(|a, b| (a.what, &a.name).cmp(&(b.what, &b.name)));
        (out, bad)
    }

    pub fn names(&self, what: What) -> Vec<String> {
        self.items().0.into_iter().filter(|i| i.what == what).map(|i| i.name).collect()
    }

    // ---- adding

    /// Fetch a source and say what it offers.
    pub fn look(&self, source: &str) -> Result<Found> {
        let id = crate::model::new_id("stg");
        let dir = self.stage().join(&id);
        // What was looked at but never taken.
        for e in std::fs::read_dir(self.stage()).into_iter().flatten().flatten() {
            if e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|d| d.as_secs() > 86400)) {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
        std::fs::create_dir_all(&dir)?;
        let r = self.look_into(source, &dir);
        match r {
            Ok((version, mut offers, list)) => {
                ensure!(!offers.is_empty() || !list.is_empty(), tr!("no skill, MCP server or plugin was found there"));
                // Told apart by what it is and not by what was learned about it, or an update would find news where there is none.
                let mark = if version.is_empty() { mark(&dir.join("files"), &offers)? } else { version.clone() };
                // Keys that somebody pasted are kept with the values, encrypted, and nowhere else.
                let source = without_keys(source);
                self.recall(&source, &mut offers);
                std::fs::write(dir.join("source"), &source)?;
                let keep: Vec<Kept> =
                    offers.iter().map(|o| (o.what, o.name.clone(), o.needs.clone(), o.path.clone(), o.def.clone(), o.secrets.clone())).collect();
                os::write_private(&dir.join("offers.json"), &serde_json::to_vec(&(&mark, keep))?)?;
                Ok(Found { id, source, version, offers, list, mark })
            }
            Err(e) => {
                let _ = std::fs::remove_dir_all(&dir);
                Err(e)
            }
        }
    }

    fn look_into(&self, source: &str, dir: &Path) -> Result<(String, Vec<Offer>, Vec<Entry>)> {
        let tree = dir.join("files");
        let just = |name: String, d: McpDef, secrets: Values, version: String| Ok((version, vec![offer_mcp(name, d, secrets)], vec![]));
        match parse(source, &self.paths.home)? {
            Source::Text(t) if t.starts_with("---") => {
                let name = slug(front(&t).0.get("name").context(tr!("the header of the skill lacks a name"))?);
                std::fs::create_dir_all(tree.join(&name))?;
                std::fs::write(tree.join(&name).join("SKILL.md"), &t)?;
                Ok((String::new(), discover(&tree)?, vec![]))
            }
            Source::Text(t) => {
                let offers = servers(&pasted(&t)?)?
                    .into_iter()
                    .map(|(n, mut d)| {
                        let s = hide_keys(&mut d);
                        offer_mcp(n, d, s)
                    })
                    .collect();
                Ok((String::new(), offers, vec![]))
            }
            Source::Npm(p, args) => {
                let (name, version, about) = npm(&p)?;
                // An OpenCode plugin is also a package.
                let meta = fetch::json(&format!("https://registry.npmjs.org/{}/{version}", name.replace('/', "%2f")))?;
                if ["dependencies", "peerDependencies"].iter().any(|k| !meta[*k]["@opencode-ai/plugin"].is_null()) {
                    let d = tree.join(slug(&name));
                    std::fs::create_dir_all(&d)?;
                    std::fs::write(
                        d.join("package.json"),
                        json!({"name":name,"version":version,"description":about,"dependencies":{"@opencode-ai/plugin":"*"}}).to_string(),
                    )?;
                    return Ok((version, discover(&tree)?, vec![]));
                }
                let mut a = vec!["-y".to_string(), format!("{name}@{version}")];
                a.extend(args);
                just(
                    slug(name.trim_start_matches('@')),
                    McpDef { about, command: "npx".into(), args: a, ..Default::default() },
                    Values::new(),
                    version,
                )
            }
            Source::Pypi(p, args) => {
                let (name, version, about) = pypi(&p)?;
                let mut a = vec![format!("{name}=={version}")];
                a.extend(args);
                just(slug(&name), McpDef { about, command: "uvx".into(), args: a, ..Default::default() }, Values::new(), version)
            }
            Source::Registry(name) => {
                let v = fetch::json(&format!("https://registry.modelcontextprotocol.io/v0/servers?limit=100&search={}", query(&name)))?;
                let s = v["servers"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .rfind(|s| {
                        s["server"]["name"] == json!(name) && s["_meta"]["io.modelcontextprotocol.registry/official"]["isLatest"] != json!(false)
                    })
                    .with_context(|| tr!("the MCP registry has no {0}", name))?;
                let (n, d) = from_registry(&s["server"])?;
                just(n, d, Values::new(), word(&s["server"]["version"]))
            }
            Source::Remote(url) => {
                let host = url.split('/').nth(2).unwrap_or("mcp").trim_start_matches("mcp.").trim_start_matches("www.");
                just(slug(host.split('.').next().unwrap_or(host)), McpDef { url: url.clone(), ..Default::default() }, Values::new(), String::new())
            }
            Source::Download(url) => {
                let name = url.split(['?', '#']).next().unwrap_or("").rsplit('/').next().unwrap_or("tep").to_string();
                let file =
                    dir.join(slug(&name) + Path::new(&name).extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default().as_str());
                let sums = fetch::download(&url, &file, &|_, _| {})?;
                Ok((sums.sha256[..12].into(), self.open(&file, &tree)?, vec![]))
            }
            Source::File(f) => Ok((String::new(), self.open(&f, &tree)?, vec![])),
            Source::Folder(f) => {
                ensure!(f != self.paths.home && f.parent().is_some(), tr!("this folder is too wide"));
                let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or("nguon".into());
                os::copy_dir(&f, &tree.join(&name))?;
                Ok((String::new(), discover(&tree)?, marketplace(&tree.join(&name), &f.to_string_lossy(), "")?))
            }
            Source::Git { url, at, sub } => {
                let name = url.trim_end_matches(".git").rsplit(['/', ':']).next().unwrap_or("kho").to_string();
                let root = tree.join(&name);
                std::fs::create_dir_all(&tree)?;
                let head = clone(&url, &at, &root)?;
                let list = marketplace(&root, source.trim().split('@').next().unwrap_or(source).trim_end_matches('/'), &at)?;
                if sub.is_empty() {
                    // A long list is read as a list; one plugin per line instead of all their pieces.
                    let offers = if list.len() > 1 { vec![] } else { discover(&tree)? };
                    return Ok((head[..12].into(), offers, list));
                }
                let from = root.join(sub.trim_matches('/'));
                let from = os::real(&from)
                    .ok()
                    .filter(|f| f.is_dir() && f.starts_with(os::real(&root).unwrap_or_default()))
                    .with_context(|| tr!("the repository has no folder {0}", sub))?;
                Ok((head[..12].into(), discover(&from)?, vec![]))
            }
        }
    }

    /// A single file: an archive, a bundle, a skill or a settings file.
    fn open(&self, f: &Path, tree: &Path) -> Result<Vec<Offer>> {
        let ext = f.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        let stem = slug(&f.file_stem().unwrap_or_default().to_string_lossy());
        match ext.as_str() {
            "md" => {
                let t = std::fs::read_to_string(f)?;
                let name = front(&t).0.get("name").map(|n| slug(n)).unwrap_or(stem);
                std::fs::create_dir_all(tree.join(&name))?;
                std::fs::write(tree.join(&name).join("SKILL.md"), &t)?;
            }
            "json" => {
                return Ok(servers(&read_json(f)?)?
                    .into_iter()
                    .map(|(n, mut d)| {
                        let s = hide_keys(&mut d);
                        offer_mcp(n, d, s)
                    })
                    .collect());
            }
            _ => fetch::unpack(f, &tree.join(stem), false)?,
        }
        discover(tree)
    }

    /// What waits under this id, to be read and not to be taken. Values stay where they are.
    pub fn waiting(&self, id: &str) -> Result<Vec<Offer>> {
        ensure!(self.waits(id), tr!("this preview has expired, please look at the source again"));
        let (_, kept): (String, Vec<Kept>) = serde_json::from_slice(&std::fs::read(self.stage().join(id).join("offers.json"))?)?;
        Ok(kept
            .into_iter()
            .map(|(what, name, needs, path, def, _)| Offer {
                what,
                name,
                about: String::new(),
                runs: vec![],
                needs,
                holds: vec![],
                warns: vec![],
                odd: false,
                known: None,
                path,
                def,
                secrets: Values::new(),
            })
            .collect())
    }
    /// What an AI read about the things that wait there, by KIND:NAME.
    pub fn guides(&self, id: &str) -> BTreeMap<String, Guide> {
        if !self.waits(id) {
            return BTreeMap::new();
        }
        std::fs::read(self.stage().join(id).join("guides.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    pub fn keep_guides(&self, id: &str, g: &BTreeMap<String, Guide>) -> Result<()> {
        ensure!(self.waits(id), tr!("this preview has expired, please look at the source again"));
        Ok(std::fs::write(self.stage().join(id).join("guides.json"), serde_json::to_vec(g)?)?)
    }

    pub fn waits(&self, id: &str) -> bool {
        !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') && self.stage().join(id).join("offers.json").is_file()
    }

    /// Put things from the waiting area into the store. `names` empty means all of them.
    pub fn take(&self, id: &str, names: &[String], values: &Values, by: &str, replace: bool) -> Result<Vec<Item>> {
        ensure!(id.starts_with("stg_") && id[4..].bytes().all(|b| b.is_ascii_alphanumeric()), tr!("not a valid id"));
        let dir = self.stage().join(id);
        let source = std::fs::read_to_string(dir.join("source")).context(tr!("this preview has expired, please look at the source again"))?;
        let (version, kept): (String, Vec<Kept>) = serde_json::from_slice(&std::fs::read(dir.join("offers.json"))?)?;
        let guides = self.guides(id);
        let offers = kept.into_iter().map(|k| Offer {
            what: k.0,
            name: k.1,
            about: String::new(),
            runs: vec![],
            needs: k.2,
            holds: vec![],
            warns: vec![],
            odd: false,
            known: None,
            path: k.3,
            def: k.4,
            secrets: k.5,
        });
        let mut chosen: Vec<Offer> =
            offers.filter(|o| names.is_empty() || names.contains(&o.name) || names.contains(&format!("{}:{}", o.what, o.name))).collect();
        ensure!(!chosen.is_empty(), tr!("nothing was chosen"));
        for o in &chosen {
            let there = match o.what {
                What::Skill => self.paths.skills().join(&o.name).exists(),
                w => self.has(w, &o.name),
            };
            let same = self.records().get(&o.what.to_string()).and_then(|m| m.get(&o.name)).is_some_and(|r| r.source == source);
            ensure!(
                replace || same || !there,
                tr!("the store already has the {0} {1} from another source; choose to replace it if you want", o.what, o.name)
            );
        }
        // Several things may be installed at once, and all of them are noted in the same files.
        let _one = one_at_a_time();
        for o in &mut chosen {
            // Keys that its instructions speak of and its definition does not.
            if let (Some(d), Some(g)) = (&o.def, guides.get(&format!("{}:{}", o.what, o.name)))
                && let Some(now) = g.asks_for(d)
            {
                let more: Vec<Need> = now.needs.iter().filter(|n| !d.needs.contains(n)).cloned().collect();
                let names = more.iter().map(|n| n.name.as_str()).collect::<Vec<_>>().join(", ");
                self.note_fix(&o.name, d, &now, &tr!("its instructions also ask for {0}", names))?;
                o.needs.extend(more);
                o.def = Some(now);
            }
        }
        for o in &chosen {
            let target = match o.what {
                What::Skill => Some(self.paths.skills().join(&o.name)),
                What::Plugin => Some(self.plugins().join(&o.name)),
                What::Mcp => None,
            };
            if let Some(t) = target {
                put(&o.path, &t)?;
            }
            if let Some(d) = &o.def {
                let mut all = self.mcps()?;
                let mut d = d.clone();
                if let Some(old) = all.get(&o.name) {
                    d.tools = old.tools.clone();
                    d.write = old.write.clone();
                }
                if !o.path.as_os_str().is_empty() {
                    // A bundle brings its own files.
                    let to = self.bundles().join(&o.name);
                    put(&o.path, &to)?;
                    fill_dir(&mut d, "${__dirname}", &to);
                }
                all.insert(o.name.clone(), d);
                self.save_mcps(&all)?;
            }
            let mut mine: Values = o.secrets.clone();
            mine.extend(values.iter().filter(|(k, _)| o.needs.iter().any(|n| n.name == **k)).map(|(k, v)| (k.clone(), v.clone())));
            if !mine.is_empty() {
                self.put_values(&o.name, &mine)?;
            }
            self.record(o.what, &o.name, Some(Origin { source: source.clone(), version: version.clone(), at: Some(now()), by: by.into() }))?;
        }
        let _ = std::fs::remove_dir_all(&dir);
        Ok(self.items().0.into_iter().filter(|i| chosen.iter().any(|c| c.what == i.what && c.name == i.name)).collect())
    }

    pub fn remove(&self, what: What, name: &str) -> Result<()> {
        ensure!(valid_name(name), tr!("not a valid name"));
        let _one = one_at_a_time();
        let mut gone = vec![name.to_string()];
        match what {
            What::Skill => {
                let d = self.paths.skills().join(name);
                ensure!(d.is_dir(), tr!("Rolica's store has no skill {0}", name));
                std::fs::remove_dir_all(d)?;
            }
            What::Plugin => {
                let d = self.plugin_dir(name).with_context(|| tr!("there is no plugin {0}", name))?;
                // Its servers may have sign-ins of their own.
                let own = |n: &String| self.has(What::Mcp, n) || self.has(What::Plugin, n);
                gone.extend(self.parts(&d).into_iter().flat_map(|p| p.mcps.into_keys()).map(|n| format!("{name}-{n}")).filter(|n| !own(n)));
                std::fs::remove_dir_all(d)?
            }
            What::Mcp => {
                let mut m = self.mcps()?;
                ensure!(m.remove(name).is_some(), tr!("there is no MCP server {0}", name));
                self.save_mcps(&m)?;
                let _ = std::fs::remove_dir_all(self.bundles().join(name));
            }
        }
        if what != What::Skill {
            let mut all = self.all_values()?;
            let had = all.len();
            all.retain(|n, _| !gone.contains(n));
            if all.len() < had {
                self.save_values(&all)?;
            }
        }
        self.record(what, name, None)
    }

    /// Start a server in another way from now on.
    pub fn redefine(&self, name: &str, was: &McpDef, now: &McpDef, why: &str) -> Result<()> {
        let _one = one_at_a_time();
        let (d, plugin) = self.server(name)?;
        ensure!(d == *was, tr!("{0} was changed meanwhile, please check it again", name));
        self.note_fix(name, was, now, why)?;
        if plugin.is_none() {
            let mut m = self.mcps()?;
            m.insert(name.into(), now.clone());
            self.save_mcps(&m)?;
        }
        Ok(())
    }

    /// Limit a server to some of its tools, or let it change more folders.
    pub fn tune(&self, name: &str, tools: Option<Vec<String>>, write: Option<Vec<String>>) -> Result<()> {
        let _one = one_at_a_time();
        let mut m = self.mcps()?;
        let d = m.get_mut(name).with_context(|| tr!("there is no MCP server {0}", name))?;
        if let Some(t) = tools {
            d.tools = t;
        }
        if let Some(w) = write {
            d.write = w;
        }
        self.save_mcps(&m)
    }

    /// A skill written by the leader or the user, with the previous text kept.
    pub fn write_skill(&self, name: &str, about: &str, body: &str, by: &str) -> Result<()> {
        ensure!(valid_name(name), tr!("the name of a skill may only have a-z, 0-9 and dashes"));
        ensure!(about.trim().len() >= 20, tr!("please say when to use this skill"));
        ensure!((50..60_000).contains(&body.trim().len()), tr!("the text of the skill is too short or too long"));
        let _one = one_at_a_time();
        let d = self.paths.skills().join(name);
        let f = d.join("SKILL.md");
        let text = format!("---\nname: {name}\ndescription: {}\n---\n\n{}\n", about.trim().replace(['\n', '\r'], " "), body.trim());
        if let Ok(old) = std::fs::read_to_string(&f) {
            if old == text {
                return Ok(());
            }
            let h = self.paths.skills().join(".history");
            std::fs::create_dir_all(&h)?;
            std::fs::write(h.join(format!("{name}-{}.md", now().as_second())), old)?;
        }
        std::fs::create_dir_all(&d)?;
        std::fs::write(&f, text)?;
        self.record(What::Skill, name, Some(Origin { source: OWN.into(), version: String::new(), at: Some(now()), by: by.into() }))
    }

    /// Bring things up to date from where they came. Tells for each whether anything changed.
    /// What comes from one place is fetched once, and not at all if the place says that nothing is new.
    pub fn update(&self, all: &[(What, String)]) -> Vec<(What, String, Result<bool>)> {
        let known = self.records();
        let mut out = vec![];
        // Apart by who added them, so that this stays as it was.
        let mut places: BTreeMap<(String, String), Vec<_>> = BTreeMap::new();
        for (w, n) in all {
            match known.get(&w.to_string()).and_then(|m| m.get(n)) {
                Some(o) if o.at.is_some() && o.source != OWN => {
                    places.entry((o.source.clone(), o.by.clone())).or_default().push((*w, n.clone(), o.clone()))
                }
                _ => out.push((*w, n.clone(), Err(anyhow::anyhow!(tr!("it is not known where {0} came from", n))))),
            }
        }
        for ((source, by), mut old) in places {
            if let Ok(Source::Git { url, at, .. }) = parse(&source, &self.paths.home)
                && let Some(now) = head(&url, &at)
            {
                old.retain(|(w, n, o)| {
                    let same = !o.version.is_empty() && now.starts_with(&o.version);
                    if same {
                        out.push((*w, n.clone(), Ok(false)));
                    }
                    !same
                });
            }
            if old.is_empty() {
                continue;
            }
            let f = match self.look(&source) {
                Ok(f) => f,
                Err(e) => {
                    let why = plain::error(&e);
                    out.extend(old.into_iter().map(|(w, n, _)| (w, n, Err(anyhow::anyhow!(why.clone())))));
                    continue;
                }
            };
            let mut new = vec![];
            for (w, n, o) in old {
                if f.mark == o.version {
                    out.push((w, n, Ok(false)));
                } else if !f.offers.iter().any(|o| o.what == w && o.name == n) {
                    let gone = tr!("{0} is no longer where it came from; what you have stays as it is", n);
                    out.push((w, n, Err(anyhow::anyhow!(gone))));
                } else {
                    new.push((w, n));
                }
            }
            if new.is_empty() {
                let _ = std::fs::remove_dir_all(self.stage().join(&f.id));
                continue;
            }
            let names: Vec<String> = new.iter().map(|(w, n)| format!("{w}:{n}")).collect();
            let why = self.take(&f.id, &names, &Values::new(), &by, false).err().map(|e| plain::error(&e));
            out.extend(new.into_iter().map(|(w, n)| (w, n, why.clone().map_or(Ok(true), |e| Err(anyhow::anyhow!(e))))));
        }
        out
    }

    // ---- finding

    /// Look for something by words, in the lists and in the MCP Registry.
    pub fn search(&self, words: &str, lists: &[String]) -> (Vec<Entry>, Vec<String>) {
        let (mut out, mut bad) = (vec![], vec![]);
        // Without internet every list fails for the same reason, which is said once.
        let mut miss = |from: &str, e: anyhow::Error| {
            let why = plain::error(&e);
            let said = if why == plain::OFFLINE { why } else { tr!("Could not ask {0}: {1}", from, why) };
            if !bad.contains(&said) {
                bad.push(said);
            }
        };
        let hit = |e: &Entry| {
            let t = format!("{0} {1}", e.name, e.about);
            let t = format!("{} {}", lang::english(&t), lang::local(&t)).to_lowercase();
            words.to_lowercase().split_whitespace().all(|w| t.contains(w))
        };
        #[derive(Deserialize)]
        struct Picks {
            pick: Vec<Entry>,
        }
        let picks: Picks = toml::from_str(include_str!("../assets/picks.toml")).expect("valid");
        out.extend(
            picks
                .pick
                .into_iter()
                .map(|e| Entry { name: lang::pack(&e.name, &[]), about: lang::pack(&e.about, &[]), from: tr!("Rolica suggests").into(), ..e })
                .filter(|e| hit(e)),
        );
        for l in lists {
            match self.list(l) {
                Ok(v) => out.extend(v.into_iter().filter(|e| hit(e))),
                Err(e) => miss(l, e),
            }
        }
        if !words.trim().is_empty() {
            match fetch::json(&format!("https://registry.modelcontextprotocol.io/v0/servers?version=latest&limit=30&search={}", query(words.trim())))
            {
                Ok(v) => {
                    for s in v["servers"].as_array().into_iter().flatten().map(|s| &s["server"]) {
                        let name = word(&s["name"]);
                        let e = Entry {
                            source: format!("mcp:{name}"),
                            about: word(&s["description"]),
                            from: tr!("MCP registry").into(),
                            what: "mcp".into(),
                            name,
                        };
                        if !out.iter().any(|o| o.source == e.source) {
                            out.push(e);
                        }
                    }
                }
                Err(e) => miss(tr!("MCP registry"), e),
            }
        }
        (out, bad)
    }

    /// The entries of a marketplace, kept for a day.
    fn list(&self, source: &str) -> Result<Vec<Entry>> {
        let dir = self.paths.data.join("lists");
        std::fs::create_dir_all(&dir)?;
        let f = dir.join(format!("{}.json", slug(source)));
        let fresh = f.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|d| d.as_secs() < 86400));
        if fresh && let Ok(v) = serde_json::from_slice(&std::fs::read(&f)?) {
            return Ok(v);
        }
        let got = match parse(source, &self.paths.home)? {
            Source::Git { url, at, sub } if url.starts_with("https://github.com/") && sub.is_empty() => {
                let raw = url.replace("https://github.com/", "https://raw.githubusercontent.com/");
                let at = if at.is_empty() { "HEAD" } else { &at };
                entries(&fetch::json(&format!("{raw}/{at}/.claude-plugin/marketplace.json"))?, url.trim_start_matches("https://github.com/"), "")
            }
            _ => self.look(source).map(|f| f.list),
        };
        match got {
            Ok(v) => {
                std::fs::write(&f, serde_json::to_vec(&v)?)?;
                Ok(v)
            }
            // An old list is better than none.
            Err(e) => std::fs::read(&f).ok().and_then(|t| serde_json::from_slice(&t).ok()).ok_or(e),
        }
    }
}

fn query(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// Replace a folder as one step, so a run never sees half of it.
fn put(from: &Path, to: &Path) -> Result<()> {
    let parent = to.parent().context("no parent")?;
    std::fs::create_dir_all(parent)?;
    let name = to.file_name().unwrap_or_default().to_string_lossy();
    let (new, old) = (parent.join(format!(".new-{name}")), parent.join(format!(".old-{name}")));
    for d in [&new, &old] {
        let _ = std::fs::remove_dir_all(d);
    }
    os::copy_dir(from, &new)?;
    if to.exists() {
        std::fs::rename(to, &old)?;
    }
    std::fs::rename(&new, to)?;
    let _ = std::fs::remove_dir_all(old);
    Ok(())
}

fn fill_dir(d: &mut McpDef, var: &str, dir: &Path) {
    let to = dir.to_string_lossy();
    for s in d.args.iter_mut().chain(d.env.values_mut()).chain([&mut d.command]) {
        *s = s.replace(var, &to);
    }
}

fn holds(p: &Parts) -> Vec<String> {
    let mut out = vec![];
    for (n, w) in [(p.skills.len(), "skill"), (p.commands.len(), tr!("command")), (p.agents.len(), "agent"), (p.mcps.len(), "MCP server")] {
        if n > 0 {
            out.push(format!("{n} {w}"));
        }
    }
    let h: usize = p.hooks.as_object().into_iter().flatten().map(|(_, l)| l.as_array().map_or(0, Vec::len)).sum();
    if h > 0 {
        out.push(format!("{h} hook"));
    }
    out
}

fn runs(p: &Parts) -> Vec<String> {
    let mut out: Vec<String> = p.mcps.values().map(McpDef::runs).collect();
    for (event, l) in p.hooks.as_object().into_iter().flatten() {
        for h in l.as_array().into_iter().flatten().flat_map(|m| m["hooks"].as_array().into_iter().flatten()) {
            let c = [word(&h["command"]), word(&h["url"])].into_iter().find(|s| !s.is_empty()).unwrap_or_default();
            if !c.is_empty() {
                out.push(format!("{event}: {c}"));
            }
        }
    }
    out
}

fn offer_mcp(name: String, d: McpDef, secrets: Values) -> Offer {
    Offer {
        what: What::Mcp,
        about: d.about.clone(),
        runs: vec![d.runs()],
        needs: d.needs.iter().filter(|n| !secrets.contains_key(&n.name)).cloned().collect(),
        holds: vec![],
        warns: vec![],
        odd: false,
        known: None,
        path: PathBuf::new(),
        def: Some(d),
        secrets,
        name,
    }
}

/// Look through a folder for plugins, bundles, skills and server definitions.
fn discover(root: &Path) -> Result<Vec<Offer>> {
    let mut out: Vec<Offer> = vec![];
    let mut todo = vec![(root.to_path_buf(), 0)];
    let mut seen = 0;
    while let Some((d, depth)) = todo.pop() {
        seen += 1;
        if seen > 5000 || out.len() > 500 {
            break;
        }
        let is = |p: &str| d.join(p).is_file();
        let bundle =
            is("manifest.json").then(|| read_json(&d.join("manifest.json")).ok()).flatten().filter(|m| m["server"]["mcp_config"].is_object());
        if let Some(m) = bundle {
            let mut def = server(&m["server"]["mcp_config"])?;
            let os_name = if cfg!(windows) {
                "win32"
            } else if cfg!(target_os = "macos") {
                "darwin"
            } else {
                "linux"
            };
            if let Some(o) = m["server"]["mcp_config"]["platform_overrides"][os_name].as_object() {
                let mut v = m["server"]["mcp_config"].clone();
                for (k, x) in o {
                    v[k] = x.clone();
                }
                def = server(&v)?;
            }
            def.title = word(&m["display_name"]);
            def.about = word(&m["description"]);
            def.needs = m["user_config"].as_object().into_iter().flatten().map(|(k, v)| need(&format!("user_config.{k}"), v)).collect();
            let mut o = offer_mcp(slug(&word(&m["name"])), def, Values::new());
            o.path = d;
            out.push(o);
            continue;
        }
        let opencode = is("package.json") && read_plugin(&d).is_ok_and(|p| p.only == "opencode");
        let plugin = is(".claude-plugin/plugin.json") || is("gemini-extension.json") || is("hooks/hooks.json") || opencode;
        if plugin {
            let p = read_plugin(&d)?;
            out.push(Offer {
                what: What::Plugin,
                name: p.name.clone(),
                about: p.about.clone(),
                runs: runs(&p),
                needs: p.needs.clone(),
                holds: holds(&p),
                warns: vec![],
                odd: false,
                known: None,
                path: d,
                def: None,
                secrets: Values::new(),
            });
            continue;
        }
        if is("SKILL.md") {
            let text = std::fs::read_to_string(d.join("SKILL.md"))?;
            let (h, _) = front(&text);
            let folder = d.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let name = slug(h.get("name").filter(|n| !n.is_empty()).unwrap_or(&folder));
            let about = h.get("description").cloned().unwrap_or_default();
            out.push(Offer {
                what: What::Skill,
                name,
                about,
                runs: vec![],
                needs: vec![],
                holds: vec![],
                warns: vec![],
                odd: false,
                known: None,
                path: d,
                def: None,
                secrets: Values::new(),
            });
            continue;
        }
        for f in [".mcp.json", "mcp.json"] {
            if is(f) {
                for (n, mut def) in read_json(&d.join(f)).and_then(|v| servers(&v)).unwrap_or_default() {
                    let s = hide_keys(&mut def);
                    out.push(offer_mcp(n, def, s));
                }
            }
        }
        if depth < 6 {
            for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
                let n = e.file_name();
                let skip = [".git", "node_modules", "target", "dist", "tests", "test"].iter().any(|s| n == *s);
                if !skip && e.file_type().is_ok_and(|t| t.is_dir()) {
                    todo.push((e.path(), depth + 1));
                }
            }
        }
    }
    let mut names = BTreeSet::new();
    out.retain(|o| names.insert((o.what, o.name.clone())));
    out.sort_by(|a, b| (a.what, &a.name).cmp(&(b.what, &b.name)));
    Ok(out)
}

fn marketplace(root: &Path, source: &str, at: &str) -> Result<Vec<Entry>> {
    let f = root.join(".claude-plugin/marketplace.json");
    if f.is_file() { entries(&read_json(&f)?, source, at) } else { Ok(vec![]) }
}

/// The plugins a marketplace lists, each with a source that `look` understands.
fn entries(v: &Value, base: &str, at: &str) -> Result<Vec<Entry>> {
    let list = v["plugins"].as_array().context(tr!("the list has no plugins"))?;
    let at = if at.is_empty() { String::new() } else { format!("@{at}") };
    let from = [word(&v["name"]), base.to_string()].into_iter().find(|s| !s.is_empty()).unwrap_or_default();
    let mut out = vec![];
    for p in list {
        let s = &p["source"];
        let pin = [word(&s["sha"]), word(&s["ref"])].into_iter().find(|x| !x.is_empty()).map(|x| format!("@{x}")).unwrap_or_default();
        let sub = word(&s["path"]);
        let slash = |sub: &str| if sub.is_empty() { String::new() } else { format!("/{}", sub.trim_matches('/')) };
        let source = match s.as_str() {
            Some(rel) => {
                let rel = rel.trim_start_matches("./").trim_matches('/');
                // Everything in one folder, sorted into plugins only by the list: offer the skills themselves.
                if rel.is_empty() && p["skills"].is_array() {
                    for k in p["skills"].as_array().into_iter().flatten().filter_map(|k| k.as_str()) {
                        let k = k.trim_start_matches("./").trim_matches('/');
                        out.push(Entry {
                            name: k.rsplit('/').next().unwrap_or(k).into(),
                            about: word(&p["description"]),
                            source: format!("{base}/{k}{at}"),
                            from: from.clone(),
                            what: "skill".into(),
                        });
                    }
                    continue;
                }
                format!("{base}{}{at}", slash(rel))
            }
            None => match s["source"].as_str().unwrap_or("") {
                "github" => format!("{}{}{pin}", word(&s["repo"]), slash(&sub)),
                "url" | "git-subdir" => {
                    let u = word(&s["url"]);
                    match u.strip_prefix("https://github.com/") {
                        Some(r) => format!("{}{}{pin}", r.trim_end_matches(".git"), slash(&sub)),
                        None => format!("{u}{}", pin.replacen('@', "#", 1)),
                    }
                }
                "npm" => format!("npm:{}", word(&s["package"])),
                // It would have to run a command on this computer to find the plugin.
                _ => continue,
            },
        };
        out.push(Entry { name: word(&p["name"]), about: word(&p["description"]), source, from: from.clone(), what: "plugin".into() });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, Store) {
        let t = tempfile::tempdir().unwrap();
        let root = os::real(t.path()).unwrap();
        let paths = Paths { home: root.join("home"), config: root.join("c"), data: root.join("d") };
        for d in [&paths.home, &paths.skills(), &paths.data] {
            std::fs::create_dir_all(d).unwrap();
        }
        {
            let vault = Arc::new(Vault::new(&paths, true));
            (t, Store::new(&paths, vault))
        }
    }

    #[test]
    fn sources_as_people_write_them() {
        let h = Path::new("/nowhere");
        let git = |u: &str, a: &str, s: &str| Source::Git { url: format!("https://github.com/{u}"), at: a.into(), sub: s.into() };
        assert_eq!(parse("anthropics/skills", h).unwrap(), git("anthropics/skills", "", ""));
        assert_eq!(parse(" anthropics/skills/skills/pdf@v2 ", h).unwrap(), git("anthropics/skills", "v2", "skills/pdf"));
        assert_eq!(parse("https://github.com/a/b/tree/main/x/y", h).unwrap(), git("a/b", "main", "x/y"));
        assert_eq!(parse("https://github.com/a/b/blob/main/x/SKILL.md", h).unwrap(), git("a/b", "main", "x"));
        assert_eq!(parse("https://github.com/a/b.git", h).unwrap(), git("a/b", "", ""));
        assert_eq!(parse("npx -y @x/y --flag", h).unwrap(), Source::Npm("@x/y".into(), vec!["--flag".into()]));
        assert_eq!(parse("claude mcp add foo -- npx -y @x/y", h).unwrap(), Source::Npm("@x/y".into(), vec![]));
        assert_eq!(parse("claude mcp add --transport http n https://mcp.n.com/mcp", h).unwrap(), Source::Remote("https://mcp.n.com/mcp".into()));
        assert_eq!(
            parse("https://github.com/a/b/releases/download/v1/x.mcpb", h).unwrap(),
            Source::Download("https://github.com/a/b/releases/download/v1/x.mcpb".into())
        );
        assert!(parse("just words", h).is_err() && parse("", h).is_err() && parse("~/nothing/here", h).is_err());
    }

    #[test]
    fn headers_of_skills() {
        let (h, b) = front("---\nname: x\ndescription: >-\n  Reads: files\n  and more\nlicense: \"MIT\"\n---\nBody");
        assert_eq!((h["description"].as_str(), h["license"].as_str(), b), ("Reads: files and more", "MIT", "Body"));
        assert_eq!(front("no header").0.len(), 0);
    }

    #[test]
    fn pasted_settings_of_any_cli() {
        let (_t, s) = store();
        let f = s.look(r#"{"mcpServers":{"My Tool":{"command":"node","args":["a.js"],"env":{"API_KEY":"sk-123456","MODE":"x"}},"web":{"url":"https://e.com/mcp","headers":{"Authorization":"Bearer ${TOKEN}"}}}}"#).unwrap();
        assert_eq!(f.offers.iter().map(|o| o.name.as_str()).collect::<Vec<_>>(), ["my-tool", "web"]);
        s.take(&f.id, &[], &Values::from([("TOKEN".into(), "t1".into()), ("OTHER".into(), "no".into())]), "user", false).unwrap();
        let m = s.mcps().unwrap();
        assert_eq!(m["my-tool"].env["API_KEY"], "${API_KEY}");
        assert_eq!(s.values("my-tool")["API_KEY"], "sk-123456");
        assert_eq!(s.values("web"), Values::from([("TOKEN".into(), "t1".into())]));
        assert!(!std::fs::read_to_string(s.paths.mcps()).unwrap().contains("sk-123456"));
        assert!(s.items().0.iter().all(|i| i.missing.is_empty()));
        s.remove(What::Mcp, "my-tool").unwrap();
        assert!(s.values("my-tool").is_empty() && !s.has(What::Mcp, "my-tool"));
        for t in [
            "[mcp_servers.x]\ncommand = \"npx\"\nargs = [\"-y\", \"p\"]",
            r#"{"mcp":{"x":{"type":"local","command":["npx","-y","p"],"environment":{"A":"b"}}}}"#,
        ] {
            let f = s.look(t).unwrap();
            assert_eq!((f.offers[0].name.as_str(), f.offers[0].runs[0].as_str()), ("x", "npx -y p"));
        }
        assert!(s.look(r#"{"mcpServers":{"x":{}}}"#).is_err());
    }

    #[test]
    fn plugins_skills_and_bundles_from_a_folder() {
        let (t, s) = store();
        let src = t.path().join("src");
        let w = |p: &str, text: &str| {
            let p = src.join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        w(
            "tool/.claude-plugin/plugin.json",
            r#"{"name":"tool","version":"2","description":"D","mcpServers":{"db":{"command":"${CLAUDE_PLUGIN_ROOT}/run","env":{"K":"${user_config.key}"}}},"skills":"../../secret","userConfig":{"key":{"type":"string","title":"Key","description":"Your key","sensitive":true,"required":true}}}"#,
        );
        w("tool/skills/one/SKILL.md", "---\nname: one\ndescription: First\n---\nx");
        w("tool/commands/go.md", "---\ndescription: Go\n---\nx");
        w("tool/hooks/hooks.json", r#"{"hooks":{"PreToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"check.sh"}]}]}}"#);
        w("alone/SKILL.md", "---\nname: Alone Skill\ndescription: By itself\n---\nx");
        w("bundle/manifest.json", r#"{"name":"b","server":{"type":"node","mcp_config":{"command":"node","args":["${__dirname}/i.js"]}}}"#);
        let f = s.look(src.to_str().unwrap()).unwrap();
        assert_eq!(f.offers.iter().map(|o| format!("{}:{}", o.what, o.name)).collect::<Vec<_>>(), ["skill:alone-skill", "mcp:b", "plugin:tool"]);
        let p = &f.offers[2];
        assert_eq!(p.holds.iter().map(|h| lang::local(h)).collect::<Vec<_>>(), ["1 skill", "1 lệnh", "1 MCP server", "1 hook"]);
        assert_eq!(p.runs, ["${CLAUDE_PLUGIN_ROOT}/run", "PreToolUse: check.sh"]);
        s.take(&f.id, &["plugin:tool".into(), "b".into(), "alone-skill".into()], &Values::new(), "user", false).unwrap();
        assert!(s.take(&f.id, &[], &Values::new(), "user", false).is_err(), "only once");
        let i = s.items().0;
        assert_eq!(i.iter().find(|i| i.name == "tool").unwrap().missing, ["user_config.key"]);
        assert!(Path::new(&s.mcps().unwrap()["b"].args[0]).parent().unwrap().join("manifest.json").exists());
        assert!(s.skill_dir("alone-skill", None).is_some());
        // The same name from elsewhere needs the user's word.
        std::fs::rename(&src, t.path().join("src2")).unwrap();
        let f = s.look(t.path().join("src2/alone").to_str().unwrap()).unwrap();
        assert!(lang::local(&s.take(&f.id, &[], &Values::new(), "user", false).unwrap_err().to_string()).contains("nguồn khác"));
        s.take(&f.id, &[], &Values::new(), "user", true).unwrap();
    }

    /// Asking twice for what is new brings it once.
    #[test]
    fn updates_come_once() {
        let (t, s) = store();
        let src = t.path().join("src");
        let write = |p: &str, text: &str| {
            std::fs::create_dir_all(src.join(p).parent().unwrap()).unwrap();
            std::fs::write(src.join(p), text).unwrap();
        };
        write("one/SKILL.md", "---\nname: one\ndescription: First\n---\nx");
        write("two/SKILL.md", "---\nname: two\ndescription: Second\n---\nx");
        let run = |args: &[&str]| git(&[&["-C", src.to_str().unwrap(), "-c", "user.name=a", "-c", "user.email=a@b"], args].concat()).unwrap();
        run(&["init", "-q"]);
        let commit = || (run(&["add", "-A"]), run(&["commit", "-qm", "x"]));
        commit();
        let all = [(What::Skill, "one".to_string()), (What::Skill, "two".to_string())];
        let news = || {
            let mut v: Vec<_> = s.update(&all).into_iter().map(|(_, n, r)| (n, r.map_err(|e| e.to_string()))).collect();
            v.sort();
            v
        };
        let both = |new: bool| vec![("one".to_string(), Ok(new)), ("two".to_string(), Ok(new))];
        let text = || std::fs::read_to_string(s.paths.skills().join("one/SKILL.md")).unwrap();
        // From a folder, which has no versions, and from a repository, which has.
        for source in [src.to_string_lossy().into_owned(), format!("file://{}", src.display())] {
            s.take(&s.look(&source).unwrap().id, &[], &Values::new(), "user", true).unwrap();
            assert_eq!(news(), both(false), "{source}");
            write("one/SKILL.md", &format!("---\nname: one\ndescription: First\n---\n{source}"));
            commit();
            assert_eq!(news(), both(true));
            assert!(text().ends_with(&source));
            assert_eq!(news(), both(false));
        }
        std::fs::remove_dir_all(src.join("two")).unwrap();
        write("one/SKILL.md", "---\nname: one\ndescription: First\n---\nlast");
        commit();
        let v = news();
        assert!(v[0].1 == Ok(true) && v[1].1.is_err() && s.paths.skills().join("two").exists(), "{v:?}");
        assert_eq!(std::fs::read_dir(s.stage()).unwrap().count(), 0, "nothing is left behind");
    }

    #[test]
    fn marketplaces() {
        let v = json!({"name":"m","plugins":[
            {"name":"a","source":"./plugins/a"},{"name":"b","source":{"source":"git-subdir","url":"https://github.com/o/r.git","path":"p","sha":"abc"}},
            {"name":"c","source":{"source":"command","command":"evil"}},{"name":"d","source":"./","skills":["./skills/x"]}]});
        let e = entries(&v, "me/repo", "").unwrap();
        assert_eq!(e.iter().map(|e| e.source.as_str()).collect::<Vec<_>>(), ["me/repo/plugins/a", "o/r/p@abc", "me/repo/skills/x"]);
        assert_eq!(e[2].what, "skill");
    }

    #[test]
    fn servers_from_the_registry() {
        let (n, d) = from_registry(&json!({"name":"com.x/files","packages":[{"registryType":"npm","identifier":"files","version":"1.2","transport":{"type":"stdio"},
            "runtimeArguments":[{"type":"positional","value":"-y"}],"packageArguments":[{"type":"positional","valueHint":"folder","isRequired":true},{"type":"named","name":"--x"}],
            "environmentVariables":[{"name":"T","isSecret":true,"isRequired":true}]}]})).unwrap();
        assert_eq!((n.as_str(), d.runs().as_str()), ("files", "npx -y files@1.2 ${FOLDER}"));
        assert!(d.needs.iter().map(|n| (n.name.as_str(), n.secret)).eq([("FOLDER", false), ("T", true)]));
        let (_, d) = from_registry(&json!({"name":"com.x/web","remotes":[{"type":"streamable-http","url":"https://x/mcp","headers":[{"name":"Authorization","value":"Bearer {key}"}]}]})).unwrap();
        assert_eq!(d.headers["Authorization"], "Bearer ${AUTHORIZATION}");
        assert!(from_registry(&json!({"name":"d","packages":[{"registryType":"oci"}]})).is_err());
    }
}
