//! Everything Rolica stores. Records are plain JSON so new fields only need a default.
use crate::config::Access;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub type Time = Timestamp;
pub fn now() -> Time {
    Timestamp::now()
}
pub fn new_id(prefix: &str) -> String {
    let u = uuid::Uuid::new_v4().simple().to_string();
    format!("{prefix}_{}", &u[..10])
}

pub trait Entity: Serialize + for<'a> Deserialize<'a> {
    const KIND: &'static str;
    fn id(&self) -> &str;
    fn project(&self) -> &str;
    fn mission(&self) -> &str {
        ""
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LeaderMode {
    #[default]
    Builtin,
    /// A Claude Code (or other MCP) session holds the lead.
    External,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub path: String,
    pub base_branch: String,
    pub created: Time,
    /// Shell commands that must pass before work is integrated.
    #[serde(default)]
    pub checks: Vec<String>,
    /// Shell commands that prepare a fresh worktree.
    #[serde(default)]
    pub setup: Vec<String>,
    /// Untracked paths linked from the main checkout into worktrees (node_modules).
    #[serde(default)]
    pub links: Vec<String>,
    #[serde(default)]
    pub leader: LeaderMode,
    #[serde(default)]
    pub leader_seen: Option<Time>,
    #[serde(default)]
    pub leader_session: Option<LeaderSession>,
    /// Why the leader is not answering right now.
    #[serde(default)]
    pub leader_note: String,
    #[serde(default)]
    pub archived: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LeaderSession {
    pub harness: String,
    pub session: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MissionStatus {
    AwaitingApproval,
    Running,
    /// Every task is finished; the leader is wrapping up.
    WrappingUp,
    InReview,
    Merging,
    Merged,
    Rejected,
    Cancelled,
}
impl MissionStatus {
    pub fn is_open(self) -> bool {
        !matches!(self, Self::Merged | Self::Rejected | Self::Cancelled)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Mission {
    pub id: String,
    pub project: String,
    pub title: String,
    pub goal: String,
    pub status: MissionStatus,
    #[serde(default)]
    pub paused: bool,
    #[serde(default = "one")]
    pub plan_version: u32,
    #[serde(default)]
    pub approved_version: u32,
    pub branch: String,
    pub base_commit: String,
    pub worktree: String,
    pub created: Time,
    pub updated: Time,
    #[serde(default)]
    pub finished: Option<Time>,
    #[serde(default)]
    pub extra_tasks: u32,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub how_to_test: String,
    #[serde(default)]
    pub checks: Vec<CheckResult>,
    /// Commit the user reviews; merging anything else is refused.
    #[serde(default)]
    pub review_commit: String,
    #[serde(default)]
    pub merge_commit: String,
    /// Set once the finished work was synced and checked and can be submitted.
    #[serde(default)]
    pub wrap_ready: Option<Time>,
    /// The base moved after the review: submit again with the same summary.
    #[serde(default)]
    pub resubmit: bool,
    #[serde(default)]
    pub changes_requested: bool,
    /// Project checks that failed before the team changed anything.
    #[serde(default)]
    pub broken_before: Vec<String>,
    /// What each of them complained about then (see `checks`).
    #[serde(default)]
    pub old_failures: BTreeMap<String, Vec<u32>>,
    #[serde(default)]
    pub note: String,
}
fn one() -> u32 {
    1
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CheckResult {
    pub command: String,
    pub ok: bool,
    pub output: String,
    pub seconds: f64,
    #[serde(skip)]
    pub failures: crate::checks::Failures,
    /// For a check that was broken before: failures that were not there then.
    #[serde(default)]
    pub new: Vec<String>,
    /// It fails, but in a way that could not be compared with before.
    #[serde(default)]
    pub unclear: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Pending,
    Running,
    /// Checks and merge into the mission branch.
    Integrating,
    Done,
    /// Needs the leader.
    Blocked,
    Cancelled,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    pub project: String,
    pub mission: String,
    pub key: String,
    pub title: String,
    pub role: String,
    pub brief: String,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub acceptance: Vec<String>,
    pub access: Access,
    #[serde(default)]
    pub gate: bool,
    pub status: TaskStatus,
    #[serde(default)]
    pub attempts: u32,
    #[serde(default)]
    pub rounds: u32,
    #[serde(default)]
    pub worktree: String,
    #[serde(default)]
    pub branch: String,
    #[serde(default)]
    pub commit: String,
    #[serde(default)]
    pub report: Option<Report>,
    /// Learnings of every run, since a repeated run replaces the report.
    #[serde(default)]
    pub learned: Vec<Learning>,
    /// What the next run must address: review findings, failed checks, leader notes.
    #[serde(default)]
    pub feedback: Vec<String>,
    #[serde(default)]
    pub handoff: String,
    #[serde(default)]
    pub waiting: String,
    #[serde(default)]
    pub not_before: Option<Time>,
    #[serde(default)]
    pub last_harness: String,
    /// Commit to merge into the fresh worktree, leaving its conflicts for the agent.
    #[serde(default)]
    pub merge_rev: String,
    /// Bring new commits of the base branch into the mission before this runs: they may be what it waited for.
    #[serde(default)]
    pub sync: bool,
    /// Checks that were broken before and fail in another way with this work, for its reviewers to judge.
    #[serde(default)]
    pub doubts: String,
    /// All of its work is committed, so files left half-written by a crash can be put right from there.
    #[serde(default)]
    pub committed: bool,
    pub created: Time,
    #[serde(default)]
    pub started: Option<Time>,
    #[serde(default)]
    pub finished: Option<Time>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportStatus {
    Done,
    Blocked,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Pass,
    ChangesRequested,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Report {
    pub status: ReportStatus,
    pub summary: String,
    #[serde(default)]
    pub verdict: Option<Verdict>,
    #[serde(default)]
    pub findings: Vec<Finding>,
    #[serde(default)]
    pub evidence: Vec<String>,
    #[serde(default)]
    pub learnings: Vec<Learning>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Finding {
    pub severity: String,
    pub title: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub file: String,
    #[serde(default)]
    pub line: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Learning {
    pub note: String,
    #[serde(default)]
    pub evidence: String,
    #[serde(default)]
    pub files: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Running,
    Completed,
    Failed,
    /// Stopped by a quota or login problem; the work moved to another CLI.
    HandedOff,
    Cancelled,
    Interrupted,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Run {
    pub id: String,
    pub project: String,
    #[serde(default)]
    pub mission: String,
    /// Empty for leader runs.
    #[serde(default)]
    pub task: String,
    pub role: String,
    pub harness: String,
    #[serde(default)]
    pub model: String,
    pub status: RunStatus,
    #[serde(default)]
    pub session: String,
    #[serde(default)]
    pub pid: u32,
    #[serde(default)]
    pub pid_start: u64,
    pub started: Time,
    #[serde(default)]
    pub ended: Option<Time>,
    #[serde(default)]
    pub activity: String,
    #[serde(default)]
    pub usage: Usage,
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub final_text: String,
    #[serde(default)]
    pub reported: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cached_tokens: u64,
    /// API list price as reported by the CLI; subscription plans are not billed this.
    pub cost_usd: f64,
    pub tool_calls: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Message {
    pub id: String,
    pub project: String,
    #[serde(default)]
    pub mission: String,
    /// user | leader | system
    pub from: String,
    pub text: String,
    /// text | plan | question | review | notice
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub data: Value,
    pub at: Time,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Question {
    pub id: String,
    pub project: String,
    #[serde(default)]
    pub mission: String,
    pub question: String,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub answer: Option<String>,
    pub at: Time,
}

/// Something the leader must hear about, delivered once.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Inbox {
    pub id: String,
    pub project: String,
    #[serde(default)]
    pub mission: String,
    pub text: String,
    /// Delivered to this run; cleared again when the run dies early.
    #[serde(default)]
    pub run: String,
    pub at: Time,
}

/// A change to shared assets that waits for the user.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Proposal {
    pub id: String,
    pub project: String,
    /// promote_role | app_context
    pub kind: String,
    pub title: String,
    pub body: String,
    pub reason: String,
    /// open | accepted | declined
    pub status: String,
    pub at: Time,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct HarnessState {
    pub name: String,
    pub installed: bool,
    #[serde(default)]
    pub version: String,
    /// ok | limited | login | disabled | missing
    pub status: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub until: Option<Time>,
    #[serde(default)]
    pub windows: Vec<QuotaWindow>,
    #[serde(default)]
    pub install: String,
    #[serde(default)]
    pub login: String,
    #[serde(default)]
    pub max_access: Access,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QuotaWindow {
    pub name: String,
    pub used_percent: f64,
    pub resets: Option<Time>,
}

macro_rules! entity {
    ($t:ty, $kind:literal $(, $mission:ident)?) => {
        impl Entity for $t {
            const KIND: &'static str = $kind;
            fn id(&self) -> &str { &self.id }
            fn project(&self) -> &str { &self.project }
            $(fn mission(&self) -> &str { &self.$mission })?
        }
    };
}
entity!(Mission, "mission", id);
entity!(Task, "task", mission);
entity!(Run, "run", mission);
entity!(Message, "message", mission);
entity!(Question, "question", mission);
entity!(Inbox, "inbox", mission);
entity!(Proposal, "proposal");
impl Entity for Project {
    const KIND: &'static str = "project";
    fn id(&self) -> &str {
        &self.id
    }
    fn project(&self) -> &str {
        &self.id
    }
}
impl Entity for HarnessState {
    const KIND: &'static str = "harness";
    fn id(&self) -> &str {
        &self.name
    }
    fn project(&self) -> &str {
        ""
    }
}
