//! Everything Rolica stores. Records are plain JSON so new fields only need a default.
use crate::{
    config::Access,
    models::{Level, Offer, Row},
};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub type Time = Timestamp;
pub fn now() -> Time {
    Timestamp::now()
}
/// A moment with its year.
pub fn day(t: Time) -> String {
    t.to_zoned_datetime(jiff::tz::TimeZone::system()).strftime("%H:%M %d/%m/%Y").to_string()
}
/// A moment as the user's clock shows it.
pub fn clock(t: Time) -> String {
    t.to_zoned_datetime(jiff::tz::TimeZone::system()).strftime("%H:%M %d/%m").to_string()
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

/// Where a team works. Whatever the kind, agents get copies made by Git; the user never has to
/// know about that unless the project is a repository of their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A Git repository of the user's.
    #[default]
    Git,
    /// An ordinary folder. Its history is kept in Rolica's own data.
    Folder,
    /// The desk for work that belongs to no project. There is exactly one.
    Desk,
}

/// Id of the desk.
pub const DESK: &str = "desk";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub path: String,
    #[serde(default)]
    pub kind: Kind,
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
    /// Out of the user's list; everything in it stays.
    #[serde(default)]
    pub archived: bool,
    /// Kept at the top of the list.
    #[serde(default)]
    pub pinned: bool,
}

/// One conversation with a leader of its own. A project has as many as there are things to do in
/// it, and they go on side by side without knowing of each other's words.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Chat {
    pub id: String,
    pub project: String,
    /// Empty until something was said.
    pub title: String,
    /// The user gave it its title, so nothing else changes it.
    #[serde(default)]
    pub named: bool,
    pub created: Time,
    /// When something was last said in it.
    pub active: Time,
    #[serde(default)]
    pub pinned: bool,
    /// The leader said something that the user has not seen.
    #[serde(default)]
    pub unread: bool,
    /// Since when it is put away.
    #[serde(default)]
    pub archived: Option<Time>,
    #[serde(default)]
    pub leader: LeaderMode,
    #[serde(default)]
    pub leader_seen: Option<Time>,
    #[serde(default)]
    pub leader_session: Option<LeaderSession>,
    /// Why the leader is not answering right now.
    #[serde(default)]
    pub leader_note: String,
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
    /// The user has taken the result over.
    Merged,
    Rejected,
    Cancelled,
}
impl MissionStatus {
    pub fn is_open(self) -> bool {
        !matches!(self, Self::Merged | Self::Rejected | Self::Cancelled)
    }
}

/// What a mission does in one project.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Part {
    pub project: String,
    pub branch: String,
    pub base_commit: String,
    pub worktree: String,
    pub review_commit: String,
    pub merge_commit: String,
    /// Project checks that failed before the team changed anything.
    pub broken_before: Vec<String>,
    /// What each of them complained about then (see `checks`).
    pub old_failures: BTreeMap<String, Vec<u32>>,
}

/// A folder outside the project that agents work in directly.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Reach {
    pub path: String,
    #[serde(default)]
    pub write: bool,
}

/// What the user allowed a team by approving its plan. Later tasks must stay within it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Grants {
    pub projects: Vec<String>,
    pub reach: Vec<Reach>,
    pub mcps: Vec<String>,
    pub plugins: Vec<String>,
    /// Some of the work is handed over without anybody judging it.
    pub unchecked: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Mission {
    pub id: String,
    pub project: String,
    /// The conversation it came from, whose leader leads it.
    #[serde(default)]
    pub chat: String,
    pub title: String,
    pub goal: String,
    pub status: MissionStatus,
    #[serde(default)]
    pub paused: bool,
    #[serde(default = "one")]
    pub plan_version: u32,
    #[serde(default)]
    pub approved_version: u32,
    /// One per project it works in; the first belongs to `project`.
    pub parts: Vec<Part>,
    #[serde(default)]
    pub grants: Grants,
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
    /// Names the version the user reviews; taking over anything else is refused.
    #[serde(default)]
    pub review: String,
    /// When the user took the result back out.
    #[serde(default)]
    pub undone: Option<Time>,
    /// Set once the finished work was synced and checked and can be submitted.
    #[serde(default)]
    pub wrap_ready: Option<Time>,
    /// The base moved after the review: submit again with the same summary.
    #[serde(default)]
    pub resubmit: bool,
    #[serde(default)]
    pub changes_requested: bool,
    #[serde(default)]
    pub note: String,
}
fn one() -> u32 {
    1
}

impl Mission {
    pub fn part(&self, project: &str) -> Option<&Part> {
        self.parts.iter().find(|p| p.project == project)
    }
    /// Whether this check was failing in one of the projects before the team came.
    pub fn was_broken(&self, c: &CheckResult) -> bool {
        self.part(&c.project).is_some_and(|p| p.broken_before.contains(&c.command))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CheckResult {
    #[serde(default)]
    pub project: String,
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
    /// The project it works in. `project` is where the mission belongs.
    #[serde(default)]
    pub place: String,
    /// Folders outside of it that it works in directly.
    #[serde(default)]
    pub reach: Vec<Reach>,
    /// CLI and model chosen for this task; empty leaves it to the role.
    #[serde(default)]
    pub cli: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub effort: String,
    /// Only the user turns this on.
    #[serde(default)]
    pub ultracode: bool,
    /// How difficult the leader or the user thinks it is. Tasks from before it was asked have none.
    #[serde(default)]
    pub difficulty: Option<Level>,
    /// The user chose CLI, model or effort, so nobody else changes that.
    #[serde(default)]
    pub chosen: bool,
    pub brief: String,
    /// The brief in one sentence in the user's language; empty when that is English.
    #[serde(default)]
    pub about: String,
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
    /// Everything it was sent back for, kept for `learn`.
    #[serde(default)]
    pub lessons: Vec<String>,
    /// What the next run must address: review findings, failed checks, leader notes.
    #[serde(default)]
    pub feedback: Vec<String>,
    #[serde(default)]
    pub handoff: String,
    /// Why it is not running, for the user.
    #[serde(default)]
    pub waiting: String,
    /// Why it is blocked, in full, for the leader.
    #[serde(default)]
    pub reason: String,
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
impl Task {
    /// Why it is not running, for the leader.
    pub fn why(&self) -> &str {
        if self.status == TaskStatus::Blocked && !self.reason.is_empty() { &self.reason } else { &self.waiting }
    }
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
    /// The result in one sentence in the user's language; empty when that is English.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub summary_local: String,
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
    pub chat: String,
    #[serde(default)]
    pub mission: String,
    /// Empty for leader runs.
    #[serde(default)]
    pub task: String,
    pub role: String,
    #[serde(default)]
    pub role_version: u32,
    pub harness: String,
    #[serde(default)]
    pub model: String,
    /// The model the CLI says it really used; empty when it does not tell.
    #[serde(default)]
    pub used_model: String,
    /// How hard it was told to think.
    #[serde(default)]
    pub effort: String,
    /// What was wanted, when this model does not have that level.
    #[serde(default)]
    pub wanted_effort: String,
    /// What the CLI says it really does.
    #[serde(default)]
    pub used_effort: String,
    #[serde(default)]
    pub ultracode: bool,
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
    pub chat: String,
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
    pub chat: String,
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
    pub chat: String,
    #[serde(default)]
    pub mission: String,
    pub text: String,
    /// Delivered to this run; cleared again when the run dies early.
    #[serde(default)]
    pub run: String,
    pub at: Time,
}

/// Something an agent told its team.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Note {
    pub id: String,
    pub project: String,
    pub mission: String,
    /// Task key, or "leader".
    pub from: String,
    /// Task key, "leader" or "all".
    pub to: String,
    pub text: String,
    /// It wants an answer.
    #[serde(default)]
    pub asks: bool,
    /// The question it answers.
    #[serde(default)]
    pub answers: String,
    /// Tasks whose agents have been given it.
    #[serde(default)]
    pub seen: Vec<String>,
    pub at: Time,
}

/// A change to shared assets that waits for the user.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Proposal {
    pub id: String,
    pub project: String,
    #[serde(default)]
    pub chat: String,
    /// update_role | install | hook | app_context
    pub kind: String,
    pub title: String,
    pub body: String,
    pub reason: String,
    /// open | accepted | declined | replaced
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
    /// When the windows were read.
    #[serde(default)]
    pub measured: Option<Time>,
    /// What it offers now.
    #[serde(default, deserialize_with = "crate::models::offers")]
    pub models: Vec<Offer>,
    /// Whether `models` came from the CLI itself.
    #[serde(default)]
    pub listed: bool,
    /// What it offered once and does not any more.
    #[serde(default)]
    pub once: Vec<Offer>,
    /// It also takes names that are not on its list.
    #[serde(default)]
    pub free: bool,
    /// Such names that worked.
    #[serde(default)]
    pub proven: Vec<String>,
    /// Models that the maker turned down when they were used.
    #[serde(default)]
    pub bad: Vec<String>,
    /// What the user was already told about models of theirs that cannot be used as they are.
    #[serde(default)]
    pub told: Vec<String>,
    /// Which models the team uses for work of which difficulty, for people to read.
    #[serde(default)]
    pub picks: Vec<Row>,
    /// The user made that list; otherwise it suggested itself.
    #[serde(default)]
    pub own_picks: bool,
    /// Models on the CLI's own list that a session did not have after all.
    #[serde(default)]
    pub refused: Vec<String>,
    /// Whether this really is the publisher's program: official | unknown | altered.
    #[serde(default)]
    pub origin: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub install: String,
    #[serde(default)]
    pub login: String,
    #[serde(default)]
    pub max_access: Access,
    /// Who has its login: rolica (encrypted), file (the CLI itself, unencrypted), system (some other way).
    #[serde(default)]
    pub kept: String,
    /// Whose account it is and of what kind, for people to read. Empty when the CLI does not tell.
    #[serde(default)]
    pub account: String,
    /// It costs money for each use, so there is no number of turns that could run out.
    #[serde(default)]
    pub per_use: bool,
    /// When its maker last told which models there are.
    #[serde(default)]
    pub listed_at: Option<Time>,
    /// When a model was last turned down. Tomorrow it may work.
    #[serde(default)]
    pub bad_at: Option<Time>,
    /// Parts of it that have no turns left while the others go on.
    #[serde(default)]
    pub empty: Vec<Empty>,
    /// Kept back by the user for tasks that name it.
    #[serde(default)]
    pub on_request: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QuotaWindow {
    pub name: String,
    pub used_percent: f64,
    pub resets: Option<Time>,
}

/// OpenCode works with several accounts at once. When one is used up, the models of the others still work.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Empty {
    /// free, or a provider as in `opencode-go/`.
    pub purse: String,
    pub until: Option<Time>,
    pub detail: String,
    /// The model that works when nobody chooses one is paid with this.
    pub usual: bool,
}

impl QuotaWindow {
    /// Some windows are about one model only, such as `seven_day_opus`.
    pub fn counts_for(&self, model: &str) -> bool {
        let one = ["seven_day_", "five_hour_", "month_"].iter().find_map(|p| self.name.strip_prefix(p));
        one.is_none_or(|one| model.to_lowercase().contains(&one.to_lowercase()))
    }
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
entity!(Note, "note", mission);
entity!(Proposal, "proposal");
entity!(Chat, "chat");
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
