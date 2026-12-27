//! Paths and user configuration (`~/.config/rolica/config.toml`).
use crate::models::Pick;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf};

#[derive(Clone, Debug)]
pub struct Paths {
    pub home: PathBuf,
    pub config: PathBuf,
    pub data: PathBuf,
}

impl Paths {
    /// `ROLICA_HOME` moves everything under one directory (tests, portable installs).
    pub fn resolve() -> Result<Self> {
        // One that was called just before it was uninstalled must not make the folders again.
        anyhow::ensure!(crate::os::self_exe().map_or(true, |p| p.exists()), tr!("Rolica has been taken off this computer"));
        // On Windows the CLIs ask the environment first, and Rolica has to look where they do.
        let asked = std::env::var_os("USERPROFILE").map(PathBuf::from).filter(|p| cfg!(windows) && p.is_dir());
        let home = asked.or_else(dirs::home_dir).context("no home directory")?;
        let (config, data) = Self::named()?;
        for d in [&config, &data] {
            std::fs::create_dir_all(d).with_context(|| format!("create {}", d.display()))?;
        }
        // Git and the sandbox report real paths, so these must be real as well to compare with them.
        let real = |p: PathBuf| crate::os::real(&p).unwrap_or(p);
        let p = Paths { home: real(home), config: real(config), data: real(data) };
        for d in [&p.roles(), &p.skills(), &p.worktrees(), &p.runs(), &p.views(), &p.folders(), &p.tools()] {
            std::fs::create_dir_all(d).with_context(|| format!("create {}", d.display()))?;
        }
        crate::os::private_dir(&p.data)?;
        Ok(p)
    }
    /// Where settings and data are, by name. The user may have made these links to somewhere else.
    pub fn named() -> Result<(PathBuf, PathBuf)> {
        Ok(match std::env::var_os("ROLICA_HOME") {
            Some(root) => {
                let root = PathBuf::from(root);
                (root.join("config"), root.join("data"))
            }
            None => (
                dirs::config_dir().context("no config directory")?.join("rolica"),
                dirs::data_local_dir().context("no data directory")?.join("rolica"),
            ),
        })
    }
    pub fn roles(&self) -> PathBuf {
        self.config.join("roles")
    }
    pub fn skills(&self) -> PathBuf {
        self.config.join("skills")
    }
    pub fn mcps(&self) -> PathBuf {
        self.config.join("mcps.toml")
    }
    pub fn app_context(&self) -> PathBuf {
        self.config.join("context.md")
    }
    pub fn worktrees(&self) -> PathBuf {
        self.data.join("worktrees")
    }
    /// What the user handed over with a message, one folder for each conversation.
    pub fn attached(&self, chat: &str) -> PathBuf {
        self.data.join("attached").join(chat)
    }
    /// Copies of other projects that a leader looks at.
    pub fn views(&self) -> PathBuf {
        self.data.join("views")
    }
    /// Programs that `setup` installed.
    pub fn tools(&self) -> PathBuf {
        self.data.join("tools")
    }
    /// The history of ordinary folders.
    pub fn folders(&self) -> PathBuf {
        self.data.join("folders")
    }
    pub fn runs(&self) -> PathBuf {
        self.data.join("runs")
    }
    pub fn db(&self) -> PathBuf {
        self.data.join("rolica.db")
    }
    /// A copy made every hour and when Rolica stops.
    pub fn backup(&self) -> PathBuf {
        self.data.join("rolica.db.bak")
    }
    pub fn token(&self, name: &str) -> PathBuf {
        self.data.join(format!("{name}.token"))
    }
    pub fn daemon_file(&self) -> PathBuf {
        self.data.join("daemon.json")
    }
}

pub use crate::os::write_private;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    /// Read the project; no writes to it at all.
    #[default]
    Read,
    /// May write inside a private worktree (builds, tests); changes are thrown away.
    Verify,
    /// Changes inside the private worktree are kept and integrated.
    Write,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Protocol {
    Claude,
    Acp,
    Codex,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HarnessConfig {
    pub enabled: bool,
    pub protocol: Protocol,
    pub command: String,
    pub args: Vec<String>,
    /// The most a role may ask of this CLI.
    pub max_access: Access,
    pub max_parallel: usize,
    /// Keep this account back: only a task that names it gets it, never as a stand-in for another.
    /// It leads only when it is the first of `leader_harnesses`.
    pub on_request: bool,
    pub model: String,
    /// Which models the team may use for work of which difficulty, a line each: "hard opus high".
    /// Empty follows a suggestion that keeps `model` for ordinary work.
    pub picks: Vec<Pick>,
    /// Models to choose from, for when the CLI does not tell.
    pub models: Vec<String>,
    /// Login directories the CLI must be able to update, relative to home.
    pub state_dirs: Vec<String>,
    /// Command that installs it, shown to the user.
    pub install: String,
    /// Command that signs in, shown to the user. Rolica never runs it.
    pub login: String,
    /// Arguments of the CLI's own sign-in command, for `rolica login`.
    pub login_args: Vec<String>,
    /// Arguments of a command that succeeds when signed in; empty when the CLI has none.
    pub login_check: Vec<String>,
    /// Extra environment for this CLI. Variables that look like credentials are not passed on
    /// from Rolica's own environment, so whoever needs one names it here.
    pub env: BTreeMap<String, String>,
}

impl Default for HarnessConfig {
    fn default() -> Self {
        HarnessConfig {
            enabled: true,
            protocol: Protocol::Acp,
            command: String::new(),
            args: vec![],
            max_access: Access::Read,
            max_parallel: 3,
            on_request: false,
            model: String::new(),
            picks: vec![],
            models: vec![],
            state_dirs: vec![],
            install: String::new(),
            login: String::new(),
            login_args: vec![],
            login_check: vec![],
            env: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Of the page, the terminal and everything the leader tells the user. See `lang`.
    pub language: String,
    /// Size of all text on the page, in percent.
    pub text_size: u16,
    /// Of the page: one of its own (`standard`, `system`, `serif`, `mono`) or the name of an installed one.
    pub font: String,
    /// Show the agents' English texts in the user's language without being asked.
    pub auto_translate: bool,
    /// Who translates: a CLI, or a CLI and a model as in `claude:haiku`. Empty picks a small model by itself.
    pub translator: String,
    pub port: u16,
    /// Folder for new projects and for work without a project, relative to home or absolute.
    pub home_folder: String,
    pub max_agents: usize,
    /// Stop handing new work to an account past this share of its quota.
    pub quota_reserve_percent: u8,
    pub max_attempts: u32,
    pub max_review_rounds: u32,
    /// Tasks the leader may add to an approved mission without asking again.
    pub max_extra_tasks: u32,
    /// Start no agent while the disk with Rolica's data has less room than this.
    pub min_free_mb: u64,
    /// Show a desktop notification when a plan, a result or a question waits for the user.
    pub notify: bool,
    /// Use a CLI only when it is exactly what its publisher released.
    pub official_only: bool,
    /// Keep the key to the encrypted logins in a file, although this computer has a better place.
    pub key_in_file: bool,
    /// Lists of plugins and skills that the store searches.
    pub marketplaces: Vec<String>,
    /// Put a conversation away once nothing was said in it for this many days; 0 never does.
    pub archive_after_days: u32,
    /// Put a conversation away once the user took its result.
    pub archive_when_taken: bool,
    /// Improve roles after a mission that did not go smoothly.
    pub learn_roles: bool,
    /// Let an AI read the instructions of what is installed, and suggest a change when it does not start.
    pub read_guides: bool,
    pub idle_timeout_minutes: u64,
    pub run_timeout_minutes: u64,
    pub check_timeout_minutes: u64,
    /// Hand the lead back to the built-in leader when an external one goes quiet.
    pub external_leader_timeout_minutes: u64,
    pub leader_harnesses: Vec<String>,
    /// Let runs start without the kernel sandbox when Landlock is missing.
    pub allow_unsandboxed: bool,
    /// Extra directories agents may write to (package caches), relative to home or absolute.
    pub cache_dirs: Vec<String>,
    /// Paths agents may never read, relative to home or absolute.
    pub hidden_paths: Vec<String>,
    /// Environment variables passed to agents even though they look like credentials.
    pub pass_env: Vec<String>,
    pub harness: BTreeMap<String, HarnessConfig>,
}

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

impl Default for Config {
    fn default() -> Self {
        Config {
            language: crate::lang::DEFAULT.into(),
            text_size: 100,
            font: "standard".into(),
            auto_translate: false,
            translator: String::new(),
            port: 4747,
            home_folder: "Rolica".into(),
            max_agents: 4,
            quota_reserve_percent: 95,
            max_attempts: 3,
            max_review_rounds: 3,
            max_extra_tasks: 8,
            min_free_mb: 500,
            archive_after_days: 0,
            archive_when_taken: false,
            notify: true,
            official_only: true,
            key_in_file: false,
            marketplaces: strings(&["anthropics/claude-plugins-official", "anthropics/skills"]),
            learn_roles: true,
            read_guides: true,
            idle_timeout_minutes: 20,
            run_timeout_minutes: 90,
            check_timeout_minutes: 20,
            external_leader_timeout_minutes: 10,
            leader_harnesses: strings(&["claude", "codex", "copilot", "opencode", "agy"]),
            allow_unsandboxed: false,
            // On Windows agents have caches of their own, see `Engine::env`.
            cache_dirs: strings(if cfg!(windows) {
                &[]
            } else {
                &[
                    ".cache",
                    ".npm",
                    ".cargo/registry",
                    ".cargo/git",
                    ".local/share/pnpm",
                    ".bun/install/cache",
                    ".local/share/uv",
                    "go/pkg",
                    ".gradle/caches",
                    ".m2/repository",
                ]
            }),
            hidden_paths: strings(&[
                ".ssh",
                ".gnupg",
                ".aws",
                ".azure",
                ".kube",
                ".docker",
                ".netrc",
                ".git-credentials",
                ".npmrc",
                ".pypirc",
                ".password-store",
                ".mozilla",
                ".thunderbird",
                ".config/gh",
                ".config/gcloud",
                ".config/google-chrome",
                ".config/chromium",
                ".config/BraveSoftware",
                ".config/Claude",
                ".local/share/keyrings",
                ".bash_history",
                ".zsh_history",
                ".local/share/fish/fish_history",
                ".local/share/kwalletd",
                ".config/Bitwarden",
                ".config/1Password",
                ".config/keepassxc",
                ".config/microsoft-edge",
                ".config/vivaldi",
                ".config/opera",
                ".config/op",
                ".config/rclone",
                ".vault-token",
                ".terraform.d/credentials.tfrc.json",
                "snap/firefox",
                ".var/app/org.mozilla.firefox",
                ".var/app/com.google.Chrome",
                // macOS; its keychain is encrypted, and some CLIs have their login in there
                "Library/Cookies",
                "Library/Messages",
                "Library/Mail",
                "Library/Safari",
                "Library/Application Support/Google/Chrome",
                "Library/Application Support/Firefox",
                "Library/Application Support/Microsoft Edge",
                "Library/Application Support/BraveSoftware",
                "Library/Application Support/Arc",
                "Library/Application Support/Claude",
                "Library/Application Support/1Password",
                "Library/Application Support/Bitwarden",
                "Library/Group Containers/2BUA8C4S2C.com.1password",
                // Windows
                "AppData/Local/Google/Chrome/User Data",
                "AppData/Local/Microsoft/Edge/User Data",
                "AppData/Local/BraveSoftware",
                "AppData/Local/Microsoft/Credentials",
                "AppData/Roaming/Microsoft/Credentials",
                "AppData/Roaming/Microsoft/Protect",
                "AppData/Roaming/Mozilla/Firefox",
                "AppData/Roaming/Claude",
                "AppData/Roaming/Bitwarden",
                "AppData/Roaming/gnupg",
                "AppData/Roaming/GitHub CLI",
            ]),
            pass_env: vec![],
            harness: default_harnesses(),
        }
    }
}

fn default_harnesses() -> BTreeMap<String, HarnessConfig> {
    let mut m = BTreeMap::new();
    m.insert(
        "claude".into(),
        HarnessConfig {
            protocol: Protocol::Claude,
            command: "claude".into(),
            max_access: Access::Write,
            max_parallel: 4,
            model: "sonnet".into(),
            models: strings(&["fable", "opus", "sonnet", "haiku"]),
            state_dirs: strings(&[".claude"]),
            install: "rolica setup install claude".into(),
            login: "claude auth login".into(),
            login_args: strings(&["auth", "login"]),
            login_check: strings(&["auth", "status"]),
            ..Default::default()
        },
    );
    m.insert(
        "codex".into(),
        HarnessConfig {
            protocol: Protocol::Codex,
            command: "codex".into(),
            args: strings(&["app-server"]),
            max_access: Access::Write,
            state_dirs: strings(&[".codex"]),
            install: "rolica setup install codex".into(),
            login: "codex login".into(),
            login_args: strings(&["login"]),
            login_check: strings(&["login", "status"]),
            ..Default::default()
        },
    );
    m.insert(
        "opencode".into(),
        HarnessConfig {
            command: "opencode".into(),
            // It retries a spent quota for ever and says so only in its log.
            args: strings(&["acp", "--print-logs", "--log-level", "ERROR"]),
            max_access: Access::Write,
            state_dirs: strings(&[".local/share/opencode", ".local/state/opencode", ".config/opencode"]),
            install: "rolica setup install opencode".into(),
            login: "opencode auth login".into(),
            login_args: strings(&["auth", "login"]),
            ..Default::default()
        },
    );
    m.insert(
        "copilot".into(),
        HarnessConfig {
            command: "copilot".into(),
            args: strings(&["--acp", "--disable-builtin-mcps"]),
            max_access: Access::Write,
            state_dirs: strings(&[".copilot"]),
            // Kept in the system keyring by default, which agents cannot open. Signing in
            // through `rolica login` makes the CLI use a file in its own folder instead.
            install: "rolica setup install copilot".into(),
            login: "rolica login copilot".into(),
            login_args: strings(&["login", "--device-code"]),
            ..Default::default()
        },
    );
    m.insert(
        "agy".into(),
        HarnessConfig {
            command: "agy".into(),
            args: strings(&["acp", "--process-per-session"]),
            max_access: Access::Write,
            state_dirs: strings(&[".gemini"]),
            install: "rolica setup install agy".into(),
            login: "rolica login agy".into(),
            login_args: strings(&["login"]),
            login_check: strings(&["login", "--status"]),
            ..Default::default()
        },
    );
    m
}

/// The language alone, for texts that come before anything else. Creates no files.
pub fn language() -> String {
    let dir = match std::env::var_os("ROLICA_HOME") {
        Some(r) => Some(PathBuf::from(r).join("config")),
        None => dirs::config_dir().map(|d| d.join("rolica")),
    };
    let text = dir.and_then(|d| std::fs::read_to_string(d.join("config.toml")).ok()).unwrap_or_default();
    let t: toml::Table = toml::from_str(&text).unwrap_or_default();
    t.get("language").and_then(|l| l.as_str()).unwrap_or(crate::lang::DEFAULT).into()
}

impl Config {
    pub fn load(paths: &Paths) -> Result<Self> {
        let file = paths.config.join("config.toml");
        if !file.exists() {
            std::fs::write(&file, TEMPLATE)?;
        }
        let text = std::fs::read_to_string(&file)?;
        let mut cfg = Self::parse(&text).with_context(|| format!("invalid {}", file.display()))?;
        if let Ok(p) = std::env::var("ROLICA_PORT") {
            cfg.port = p.parse().context("ROLICA_PORT")?;
        }
        Ok(cfg)
    }

    /// Settings in the file are laid over the defaults, key by key, so a
    /// `[harness.agy]` section with one line keeps every other default.
    pub fn parse(text: &str) -> Result<Self> {
        let over: toml::Table = toml::from_str(text)?;
        let mut base = toml::Table::try_from(Config::default())?;
        merge(&mut base, over);
        let cfg: Config = base.try_into()?;
        anyhow::ensure!(cfg.max_agents >= 1, "max_agents must be at least 1");
        anyhow::ensure!(cfg.max_attempts >= 1, "max_attempts must be at least 1");
        anyhow::ensure!(
            crate::lang::known(&cfg.language),
            tr!("language must be one of {0}", crate::lang::LANGUAGES.map(|l| format!("{} ({})", l.0, l.1)).join(", "))
        );
        anyhow::ensure!((70..=250).contains(&cfg.text_size), tr!("text_size must be between 70 and 250"));
        Ok(cfg)
    }
}

/// The settings in use. They can change while Rolica runs; whoever reads them sees one version as a whole.
pub struct Settings(std::sync::RwLock<&'static Config>);
impl Settings {
    pub fn new(c: Config) -> Self {
        Settings(std::sync::RwLock::new(Box::leak(Box::new(c))))
    }
    /// The old version stays in memory for those who still read it; a few kilobytes for each change by hand.
    pub fn replace(&self, c: Config) {
        *self.0.write().unwrap_or_else(|e| e.into_inner()) = Box::leak(Box::new(c));
    }
}
impl std::ops::Deref for Settings {
    type Target = Config;
    fn deref(&self) -> &Config {
        *self.0.read().unwrap_or_else(|e| e.into_inner())
    }
}

/// Change one setting in the file, keeping its comments. `value` as JSON; null takes the default back.
pub fn change(text: &str, key: &str, value: &serde_json::Value) -> Result<String> {
    let mut doc: toml_edit::DocumentMut = text.parse()?;
    let path: Vec<&str> = key.split('.').collect();
    let (last, tables) = path.split_last().context("no key")?;
    let mut t = doc.as_table_mut();
    for name in tables {
        t = t
            .entry(name)
            .or_insert_with(|| toml_edit::Item::Table(Default::default()))
            .as_table_mut()
            .with_context(|| format!("{name} is not a section"))?;
    }
    if value.is_null() {
        t.remove(last);
    } else {
        #[derive(Serialize)]
        struct One<'a> {
            v: &'a serde_json::Value,
        }
        let line = toml::to_string(&One { v: value })?;
        let parsed: toml_edit::DocumentMut = line.parse()?;
        t[last] = parsed["v"].clone();
    }
    let out = doc.to_string();
    Config::parse(&out)?;
    Ok(out)
}

fn merge(base: &mut toml::Table, over: toml::Table) {
    for (k, v) in over {
        match (base.get_mut(&k), v) {
            (Some(toml::Value::Table(b)), toml::Value::Table(o)) => merge(b, o),
            (_, v) => {
                base.insert(k, v);
            }
        }
    }
}

const TEMPLATE: &str = r#"# Rolica settings. Every line is optional; the values shown are the defaults.
# max_agents = 4
# min_free_mb = 500
# quota_reserve_percent = 95
#
# Who does easy, normal, hard and hardest work: model and thinking level.
# Without this Rolica suggests a list. See it with: rolica cli models claude
# [harness.claude]
# picks = ["easy haiku low", "normal opus", "hard opus high", "hardest claude-opus-5-6 max"]
# max_parallel = 4
#
# Every CLI may do any kind of work. "read" keeps one to reading and checking.
# [harness.agy]
# max_access = "write"
"#;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn partial_override_keeps_defaults() {
        let c = Config::parse("max_agents = 2\n[harness.agy]\nmax_access = \"read\"\n").unwrap();
        assert_eq!(c.max_agents, 2);
        assert_eq!(c.harness["agy"].max_access, Access::Read);
        assert_eq!(Config::parse("").unwrap().harness["agy"].max_access, Access::Write);
        assert_eq!(c.harness["agy"].command, "agy");
        assert_eq!(c.harness["claude"].model, "sonnet");
    }
    #[test]
    fn one_setting_at_a_time() {
        let t = change("# mine\nmax_agents = 2 # few\n", "harness.claude.model", &"opus".into()).unwrap();
        assert!(t.starts_with("# mine\nmax_agents = 2 # few\n"));
        assert_eq!(Config::parse(&t).unwrap().harness["claude"].model, "opus");
        let t = change(&t, "marketplaces", &serde_json::json!(["a/b"])).unwrap();
        assert_eq!(Config::parse(&t).unwrap().marketplaces, ["a/b"]);
        assert_eq!(Config::parse(&change(&t, "max_agents", &serde_json::Value::Null).unwrap()).unwrap().max_agents, 4);
        assert!(change(&t, "max_agents", &0.into()).is_err() && change(&t, "nope", &1.into()).is_err());
    }
    #[test]
    fn typos_are_errors() {
        assert!(Config::parse("max_agent = 2").is_err());
        assert!(Config::parse("max_agents = 0").is_err());
    }
    #[test]
    fn template_parses() {
        Config::parse(TEMPLATE).unwrap();
    }
}
