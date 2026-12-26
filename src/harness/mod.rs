//! One interface over the agent CLIs. Each adapter drives the CLI's own
//! machine protocol; nothing here types into a terminal or touches a login.
pub mod acp;
pub mod claude;
pub mod codex;

use crate::{
    config::{Access, Protocol},
    lang,
    model::{QuotaWindow, Time, Usage, now},
    models::{self, Offer},
    os::{self, TAG},
    sandbox::{self, Policy},
};
use anyhow::{Context, Result};
use jiff::SignedDuration;
use regex::Regex;
use serde_json::Value;
use std::{
    collections::HashMap,
    path::PathBuf,
    process::Stdio,
    sync::{Arc, LazyLock},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines},
    process::{Child, ChildStdin, ChildStdout},
    sync::{Mutex, OwnedMutexGuard, mpsc},
};

pub struct Spec {
    pub protocol: Protocol,
    pub program: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: Vec<(String, String)>,
    pub system: String,
    pub prompt: String,
    pub model: String,
    pub effort: String,
    pub access: Access,
    pub mcp: Vec<Mcp>,
    /// Asked before a tool is used, by adapters whose CLI asks them.
    pub guard: Option<crate::hooks::Guard>,
    /// Commands for the CLI to run at its own events, for Codex: (event, command).
    pub hooks: Vec<(String, String)>,
    pub resume: Option<String>,
    pub policy: Policy,
    /// The login that Rolica keeps for the CLI, for as long as it runs.
    #[allow(dead_code)]
    pub seat: Option<crate::logins::Seat>,
    pub run_dir: PathBuf,
    pub idle: Duration,
    pub total: Duration,
}

/// A server as agents see it: always over HTTP, always on this machine. See `gate`.
#[derive(Clone, Debug)]
pub struct Mcp {
    pub name: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
}

#[derive(Clone, Debug)]
pub enum Event {
    Started {
        pid: u32,
    },
    Session(String),
    /// Live text, not stored.
    Delta(String),
    Text(String),
    Thinking(String),
    Tool {
        id: String,
        name: String,
        title: String,
        input: Value,
    },
    ToolEnd {
        id: String,
        ok: bool,
        output: String,
    },
    Usage(Usage),
    Quota(Vec<QuotaWindow>),
    /// Models that the CLI offers.
    Models(Vec<Offer>),
    /// The levels of thinking that this model has.
    Levels(String, Vec<String>),
    /// The model that really works on this; the one asked for may be gone.
    Model(String),
    /// The one asked for cannot be used, and why.
    NoModel(String),
    /// How hard it really thinks.
    Effort(String),
    Notice(String),
    /// Another turn begins in the same run, with these words. On some accounts each one counts.
    Again(String),
}

pub enum Ctl {
    /// Delivered as the next turn once the current one ends.
    Say(String),
    Stop,
}

#[derive(Clone, Debug, PartialEq)]
pub enum End {
    Done(String),
    Limited { until: Option<Time>, detail: String },
    Login(String),
    Failed(String),
    Stopped,
}

/// Called after each turn with the agent's last text; returns a follow-up prompt or None to finish.
pub type NextTurn = Box<dyn FnMut(&str) -> Option<String> + Send>;

pub async fn run(mut spec: Spec, events: mpsc::UnboundedSender<Event>, mut ctl: mpsc::UnboundedReceiver<Ctl>, mut next: NextTurn) -> End {
    // Agents work in English, whatever the page speaks.
    spec.prompt = lang::english(&spec.prompt).into();
    let next: NextTurn = Box::new(move |said| next(said).map(|t| lang::english(&t).into()));
    let total = spec.total;
    let protocol = spec.protocol;
    let turn = if protocol == Protocol::Acp { start_turn(&spec.program).await } else { None };
    let mut proc = match Proc::start(&spec, &events) {
        Ok(p) => p,
        Err(e) => return End::Failed(format!("{e:#}")),
    };
    proc.starting = turn;
    let work = async {
        match protocol {
            Protocol::Claude => claude::drive(&spec, &mut proc, &events, &mut ctl, next).await,
            Protocol::Acp => acp::drive(&spec, &mut proc, &events, &mut ctl, next).await,
            Protocol::Codex => codex::drive(&spec, &mut proc, &events, &mut ctl, next).await,
        }
    };
    let end = match tokio::time::timeout(total, work).await {
        Ok(Ok(end)) => end,
        Ok(Err(e)) => {
            // The process often explains on stderr why the conversation broke off.
            tokio::time::sleep(Duration::from_millis(100)).await;
            let tail = proc.stderr_tail();
            let msg = if tail.is_empty() { format!("{e:#}") } else { format!("{e:#}\n{tail}") };
            classify(&msg)
        }
        Err(_) => End::Failed(format!("stopped after {} minutes", total.as_secs() / 60)),
    };
    proc.shutdown().await;
    end
}

/// Copies of one CLI start one after another: OpenCode, for one, prepares a shared database
/// and dies when another copy is doing the same. A copy that hangs holds up the rest only briefly.
pub async fn start_turn(program: &str) -> Option<OwnedMutexGuard<()>> {
    static TURNS: LazyLock<std::sync::Mutex<HashMap<String, Arc<Mutex<()>>>>> = LazyLock::new(Default::default);
    let turn = TURNS.lock().unwrap().entry(program.into()).or_default().clone();
    tokio::time::timeout(Duration::from_secs(15), turn.lock_owned()).await.ok()
}

pub struct Proc {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Lines<BufReader<ChildStdout>>,
    stderr: Arc<std::sync::Mutex<String>>,
    idle: Duration,
    pid: u32,
    tag: String,
    /// Held until the CLI is up; see `start_turn`.
    starting: Option<OwnedMutexGuard<()>>,
    /// Log lines saying that the model turned a request down for lack of quota.
    refused: mpsc::UnboundedReceiver<String>,
    /// How many of them came since the CLI last did something, when the first did, and the latest.
    refusals: u32,
    refused_since: Option<(Instant, String)>,
}

/// What woke the adapter.
pub enum In {
    Line(Value),
    Say(String),
    Stop,
    Closed,
}

impl Proc {
    fn start(spec: &Spec, events: &mpsc::UnboundedSender<Event>) -> Result<Self> {
        let mut c = sandbox::command(&spec.policy, &spec.run_dir.join("policy.json"), &spec.program)?;
        c.args(&spec.args)
            .current_dir(&spec.cwd)
            .env_clear()
            .envs(spec.env.iter().cloned())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        os::own_group(&mut c);
        let mut child = c.spawn().with_context(|| format!("start {}", spec.program))?;
        let pid = child.id().unwrap_or(0);
        let _ = events.send(Event::Started { pid });
        let stderr = Arc::new(std::sync::Mutex::new(String::new()));
        let (buf, err) = (stderr.clone(), child.stderr.take().context("stderr")?);
        let (refused_tx, refused) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            let mut l = BufReader::new(err).lines();
            while let Ok(Some(line)) = l.next_line().await {
                if is_refusal(&line) {
                    let _ = refused_tx.send(line.clone());
                }
                let mut b = buf.lock().unwrap();
                b.push_str(&line);
                b.push('\n');
                if b.len() > 8000 {
                    let cut = b.char_indices().map(|(i, _)| i).find(|i| *i >= b.len() - 4000).unwrap_or(0);
                    b.drain(..cut);
                }
            }
        });
        Ok(Proc {
            stdin: child.stdin.take(),
            lines: BufReader::new(child.stdout.take().context("stdout")?).lines(),
            child,
            stderr,
            idle: spec.idle,
            pid,
            tag: spec.env.iter().find(|(k, _)| k == TAG).map(|(_, v)| v.clone()).unwrap_or_default(),
            starting: None,
            refused,
            refusals: 0,
            refused_since: None,
        })
    }

    /// Start over, for a CLI that failed before it did anything.
    async fn restart(&mut self, spec: &Spec, events: &mpsc::UnboundedSender<Event>) -> Result<()> {
        self.shutdown().await;
        let turn = self.starting.take();
        *self = Self::start(spec, events)?;
        self.starting = turn;
        Ok(())
    }

    pub async fn send(&mut self, v: &Value) -> Result<()> {
        let stdin = self.stdin.as_mut().context("the agent's input is closed")?;
        stdin.write_all(format!("{v}\n").as_bytes()).await.context("the agent stopped reading")?;
        stdin.flush().await?;
        Ok(())
    }

    pub async fn recv(&mut self, ctl: &mut mpsc::UnboundedReceiver<Ctl>) -> Result<In> {
        loop {
            // After a refusal some CLIs retry, others wait silently until the quota returns.
            let patience = self.refused_since.as_ref().map_or(self.idle, |(at, _)| (self.idle / 20).saturating_sub(at.elapsed()));
            tokio::select! {
                biased;
                c = ctl.recv() => match c {
                    Some(Ctl::Say(s)) => return Ok(In::Say(lang::english(&s).into())),
                    // A dropped controller means the engine is gone: stop as well.
                    Some(Ctl::Stop) | None => return Ok(In::Stop),
                },
                l = tokio::time::timeout(patience, self.lines.next_line()) => match l {
                    Err(_) if self.refused_since.is_some() => {
                        let line = &self.refused_since.as_ref().unwrap().1;
                        anyhow::bail!("the CLI is waiting for a spent quota: {}", line.split("error.error=").last().unwrap_or(line));
                    }
                    Err(_) => anyhow::bail!("{SILENT} for {} minutes", self.idle.as_secs() / 60),
                    Ok(Ok(Some(line))) => {
                        if let Ok(v) = serde_json::from_str::<Value>(&line) {
                            self.refusals = 0;
                            self.refused_since = None;
                            return Ok(In::Line(v));
                        }
                    }
                    Ok(Ok(None)) => return Ok(In::Closed),
                    Ok(Err(e)) => return Err(e.into()),
                },
                Some(line) = self.refused.recv() => {
                    self.refusals += 1;
                    let since = self.refused_since.take().map_or_else(Instant::now, |(at, _)| at);
                    self.refused_since = Some((since, line.clone()));
                    // A short burst limit passes by itself; the CLI waits longer each time.
                    if self.refusals >= 4 {
                        anyhow::bail!("the CLI keeps retrying a spent quota: {}", line.split("error.error=").last().unwrap_or(&line));
                    }
                }
            }
        }
    }

    fn stderr_tail(&self) -> String {
        let b = self.stderr.lock().unwrap();
        let t = b.trim();
        let start = t.char_indices().rev().nth(1500).map(|(i, _)| i).unwrap_or(0);
        t[start..].to_string()
    }

    /// Let the CLI save its session, then make sure nothing it started is left.
    async fn shutdown(&mut self) {
        drop(self.stdin.take());
        if tokio::time::timeout(Duration::from_secs(4), self.child.wait()).await.is_err() {
            os::end_group(self.pid, false);
            if tokio::time::timeout(Duration::from_secs(4), self.child.wait()).await.is_err() {
                os::end_group(self.pid, true);
                let _ = self.child.start_kill();
                let _ = self.child.wait().await;
            }
        }
        os::end_group(self.pid, true);
        let tag = self.tag.clone();
        let _ = tokio::task::spawn_blocking(move || os::kill_tagged(&tag)).await;
    }
}

/// How the error of a CLI that stopped talking begins.
pub const SILENT: &str = "no sign of life";

static LIMIT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(hit|reached|exceeded).{0,40}\b(limit|quota)\b|usage limit|quota (exceeded|exhausted|reached)|RESOURCE_EXHAUSTED|rate.?limit|too many requests|\b429\b|out of (your |ai |usage |extra )*(credits|usage|premium requests)|insufficient.{0,12}(credit|quota|balance|funds)|balance is too low|spend(ing)?.(cap|limit)|payment required|usage is exhausted|(error|status|http)( code)?\W{0,2}402\b").unwrap()
});
/// Gone until somebody pays; no hour of the day brings it back.
static MONEY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)out of (your |ai |usage |extra )*(credits|usage)|insufficient.{0,12}(credit|balance|funds)|balance is too low|spend(ing)?.(cap|limit)|payment required|(error|status|http)( code)?\W{0,2}402\b").unwrap()
});
static LOGIN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)not (logged|signed) in|please (run )?/?(log|sign).?in|authentication (required|failed)|unauthori[sz]ed|invalid (api key|authentication)|oauth token|token (has )?expired|\b401\b|no auth(entication)? (info|credentials)").unwrap()
});

/// Turn an error message into what the scheduler should do about it.
pub fn classify(msg: &str) -> End {
    let detail: String = msg.trim().chars().take(1500).collect();
    if models::is_model_trouble(msg) {
        End::Failed(detail)
    } else if LIMIT.is_match(msg) {
        End::Limited { until: reset_time(msg).or_else(|| MONEY.is_match(msg).then(|| now() + SignedDuration::from_hours(12))), detail }
    } else if LOGIN.is_match(msg) {
        End::Login(detail)
    } else {
        End::Failed(detail)
    }
}

/// OpenCode's log line for a request that its model refused for lack of quota.
/// Side requests, such as for a title, do not count.
fn is_refusal(line: &str) -> bool {
    line.contains("level=ERROR") && line.contains("message=\"stream error\"") && !line.contains("small=true") && LIMIT.is_match(line)
}

/// Best effort: "resets in 2h 15m", "retry after 30s".
fn reset_time(msg: &str) -> Option<Time> {
    static IN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:resets?|retry|again|available)\s+(?:in|after)\s+(?:(\d+)\s*d\w*)?[\s,]*(?:(\d+)\s*h\w*)?[\s,]*(?:(\d+)\s*m\w*)?[\s,]*(?:(\d+)\s*s\w*)?").unwrap()
    });
    let c = IN.captures(msg)?;
    let n = |i: usize| c.get(i).and_then(|m| m.as_str().parse::<i64>().ok()).unwrap_or(0);
    let secs = n(1) * 86400 + n(2) * 3600 + n(3) * 60 + n(4);
    (secs > 0 && secs < 40 * 86400).then(|| now() + SignedDuration::from_secs(secs))
}

pub fn clip(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let end = s.char_indices().map(|(i, _)| i).take_while(|i| *i <= max).last().unwrap_or(0);
    format!("{}\n… ({} more characters)", &s[..end], s[end..].chars().count())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_silent_retry_is_noticed() {
        let l = |small, e| format!("timestamp=2026 level=ERROR message=\"stream error\" small={small} error.error=\"AI_APICallError: {e}\"");
        assert!(is_refusal(&l(false, "You have hit your usage limit. Try again in 3 hours.")));
        assert!(!is_refusal(&l(true, "You have hit your usage limit.")));
        assert!(!is_refusal(&l(false, "socket closed")));
    }
    #[test]
    fn errors_are_sorted_by_remedy() {
        for m in
            ["You've hit your session limit · resets 3pm", "Error 429", "RESOURCE_EXHAUSTED: quota", "You have exceeded your premium request quota"]
        {
            assert!(matches!(classify(m), End::Limited { .. }), "{m}");
        }
        // Each maker's words for an empty purse. Waiting half an hour does not fill it.
        for m in [
            "Insufficient balance. Manage your billing here: https://opencode.ai/workspace/x/billing",
            "Credit balance is too low",
            "You're out of extra usage",
            "You're out of usage credits",
            "Your org is out of usage",
            "Your workspace is out of credits",
            "You hit your spend cap set in your workspace",
            "Your AI credits balance is too low to continue",
            "Out of AI credits",
            "402 Payment Required",
        ] {
            let End::Limited { until: Some(t), .. } = classify(m) else { panic!("{m}") };
            assert!(t.duration_since(now()).as_hours() >= 11, "{m}");
        }
        for m in ["Your included usage is exhausted", "Subscription quota exceeded. You can continue using free models."] {
            assert!(matches!(classify(m), End::Limited { .. }), "{m}");
        }
        for m in ["Not logged in · Please run /login", "Authentication required", "401 Unauthorized"] {
            assert!(matches!(classify(m), End::Login(_)), "{m}");
        }
        for m in ["stream closed", "file has 4290 lines", "stopped at line 402", "the author logged in twice"] {
            assert!(matches!(classify(m), End::Failed(_)), "{m}");
        }
    }
    #[test]
    fn reset_hint() {
        let t = reset_time("limit reached, resets in 2h 15m").unwrap();
        let mins = t.duration_since(now()).as_mins();
        assert!((134..=135).contains(&mins));
        assert!(reset_time("resets in a while").is_none());
    }
    #[test]
    fn clip_respects_utf8() {
        assert!(clip("ăâđêôơư", 4).starts_with('ă'));
    }
}
