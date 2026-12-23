//! Paths and user configuration (`~/.config/rolica/config.toml`).
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug)]
pub struct Paths {
    pub home: PathBuf,
    pub config: PathBuf,
    pub data: PathBuf,
}

impl Paths {
    /// `ROLICA_HOME` moves everything under one directory (tests, portable installs).
    pub fn resolve() -> Result<Self> {
        let home = dirs::home_dir().context("no home directory")?;
        let (config, data) = match std::env::var_os("ROLICA_HOME") {
            Some(root) => {
                let root = PathBuf::from(root);
                (root.join("config"), root.join("data"))
            }
            None => (
                dirs::config_dir().context("no config directory")?.join("rolica"),
                dirs::data_local_dir().context("no data directory")?.join("rolica"),
            ),
        };
        let p = Paths { home, config, data };
        for d in [&p.config, &p.data, &p.roles(), &p.skills(), &p.worktrees(), &p.runs()] {
            std::fs::create_dir_all(d).with_context(|| format!("create {}", d.display()))?;
        }
        private_dir(&p.data)?;
        Ok(p)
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

fn private_dir(p: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o700))?;
    Ok(())
}

/// Write a file only its owner can read, replacing it atomically.
pub fn write_private(path: &Path, data: &[u8]) -> Result<()> {
    use std::{io::Write, os::unix::fs::OpenOptionsExt};
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let mut f = std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&tmp)?;
    f.write_all(data)?;
    f.sync_all()?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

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
    pub model: String,
    /// Login directories the CLI must be able to update, relative to home.
    pub state_dirs: Vec<String>,
    /// Command that installs it, shown to the user. Rolica never runs it.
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
            model: String::new(),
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
    pub port: u16,
    pub max_agents: usize,
    /// Stop handing new work to an account past this share of its quota.
    pub quota_reserve_percent: u8,
    pub max_attempts: u32,
    pub max_review_rounds: u32,
    /// Tasks the leader may add to an approved mission without asking again.
    pub max_extra_tasks: u32,
    /// Start no agent while the disk with Rolica's data has less room than this.
    pub min_free_mb: u64,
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
            port: 4747,
            max_agents: 4,
            quota_reserve_percent: 95,
            max_attempts: 3,
            max_review_rounds: 3,
            max_extra_tasks: 8,
            min_free_mb: 500,
            idle_timeout_minutes: 20,
            run_timeout_minutes: 90,
            check_timeout_minutes: 20,
            external_leader_timeout_minutes: 10,
            leader_harnesses: strings(&["claude", "codex", "copilot", "opencode", "agy"]),
            allow_unsandboxed: false,
            cache_dirs: strings(&[
                ".cache",
                ".npm",
                ".cargo/registry",
                ".cargo/git",
                ".local/share/pnpm",
                ".bun/install/cache",
                "go/pkg",
                ".gradle/caches",
                ".m2/repository",
            ]),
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
            state_dirs: strings(&[".claude"]),
            install: "npm install -g @anthropic-ai/claude-code".into(),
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
            install: "npm install -g @openai/codex".into(),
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
            install: "npm install -g opencode-ai".into(),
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
            install: "npm install -g @github/copilot".into(),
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
            max_access: Access::Read,
            state_dirs: strings(&[".gemini"]),
            login: "rolica login agy".into(),
            login_args: strings(&["login", "--no-browser"]),
            login_check: strings(&["login", "--status"]),
            ..Default::default()
        },
    );
    m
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
        Ok(cfg)
    }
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
# [harness.claude]
# model = "sonnet"
# max_parallel = 4
#
# Antigravity only reads and reviews by default. "write" lets it take over
# developer tasks when Claude runs out of quota.
# [harness.agy]
# max_access = "read"
"#;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn partial_override_keeps_defaults() {
        let c = Config::parse("max_agents = 2\n[harness.agy]\nmax_access = \"write\"\n").unwrap();
        assert_eq!(c.max_agents, 2);
        assert_eq!(c.harness["agy"].max_access, Access::Write);
        assert_eq!(c.harness["agy"].command, "agy");
        assert_eq!(c.harness["claude"].model, "sonnet");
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
