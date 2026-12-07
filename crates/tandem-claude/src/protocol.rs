//! Serde types for wire protocol v1 between Tandem and the Node Claude helper: one JSON
//! object per line, every frame carrying `"v":1` and a `"type"`. The helper's end lives in
//! `helper/src/frames.mjs` and `helper/src/host.mjs`; change both ends together.

use std::collections::BTreeMap;

use anyhow::{Result, anyhow, ensure};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use tandem_core::chat::{PermissionMode, ToolDetail, lenient, lenient_detail};

pub const PROTOCOL_VERSION: u32 = 1;
/// Upper bound for one whole line, newline included.
pub const MAX_FRAME_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OpenSession {
    pub cwd: String,
    /// Exactly one of `session_id` and `resume` is set.
    pub session_id: Option<String>,
    pub resume: Option<String>,
    pub use_my_setup: bool,
    pub model: String,
    pub effort: Option<String>,
    /// The mode of the turns, and the standing mode for work outside a turn of Tandem's.
    pub permission_mode: PermissionMode,
    /// The standing policy: the rules for Claude Code's tool calls outside a turn of
    /// Tandem's (background subagents and workflows, turns it starts by itself).
    pub policy: Policy,
    pub system_append: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Turn {
    pub text: String,
    pub policy: Policy,
    pub model: String,
    pub effort: Option<String>,
    pub permission_mode: PermissionMode,
    /// Absolute paths of the files attached to the message.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<String>,
}

/// A message for the running turn: Claude reads it at its next step.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Steer {
    pub text: String,
    /// Absolute paths of the files attached to the message.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<String>,
}

/// Which tool permissions the helper applies during a turn, and, as the standing policy
/// (`OpenSession::policy`, `Outgoing::SetStanding`), outside turns.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Policy {
    Discuss,
    Guided,
    Check,
    Takeover,
    /// Claude does the work in a conversation where Claude builds.
    Agent,
}

/// Frames Tandem writes to the helper.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Outgoing {
    Hello {
        id: u64,
    },
    OpenSession {
        id: u64,
        #[serde(flatten)]
        open: OpenSession,
    },
    Turn {
        id: u64,
        #[serde(flatten)]
        turn: Turn,
    },
    /// Gives the running turn another user message; the error code `no_turn` means no turn
    /// can take it.
    Steer {
        id: u64,
        #[serde(flatten)]
        steer: Steer,
    },
    Interrupt {
        id: u64,
    },
    /// Asks the helper to fetch the plan's usage limits now. It replies at once; new
    /// figures follow as a `limits` event.
    RefreshUsage {
        id: u64,
    },
    /// Replaces the standing rules, the policy and permission mode for tool calls outside a
    /// turn of Tandem's. The helper replies at once; a running turn keeps its own rules
    /// until it ends.
    SetStanding {
        id: u64,
        policy: Policy,
        permission_mode: PermissionMode,
    },
    CloseSession {
        id: u64,
    },
    Shutdown {
        id: u64,
    },
    /// Asks for a short title for a task from its first message. The reply comes when
    /// Claude answered, with `NameData`, or with an error.
    NameTask {
        id: u64,
        cwd: String,
        text: String,
    },
    /// Asks Claude Code to stop job `job` (`Job::id`). It replies at once; the job leaves
    /// the `jobs` list when Claude Code reports it stopped.
    StopJob {
        id: u64,
        job: String,
    },
    /// Asks for the latest output of job `job`, a shell; the reply carries `JobOutputData`.
    ReadJobOutput {
        id: u64,
        job: String,
    },
    /// Answers a helper `request` with the same id.
    Response {
        id: String,
        #[serde(flatten)]
        body: ResponseBody,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ResponseBody {
    Tool {
        ok: bool,
        text: String,
    },
    Permission {
        allow: bool,
    },
    /// The answer to a `question` request: the answers by question text, and the preview of
    /// each chosen option that has one. A dismissal has no answers and `dismissed: true`.
    Question {
        answers: BTreeMap<String, String>,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        previews: BTreeMap<String, String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        dismissed: bool,
    },
}

impl ResponseBody {
    /// The answer to a `question` request that the user closed without answering.
    pub fn dismissed_question() -> Self {
        ResponseBody::Question {
            answers: BTreeMap::new(),
            previews: BTreeMap::new(),
            dismissed: true,
        }
    }
}

/// Frames the helper writes to Tandem.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Incoming {
    Reply {
        id: u64,
        ok: bool,
        #[serde(default)]
        data: Value,
        #[serde(default)]
        error: Option<WireError>,
    },
    Event(Event),
    Request {
        id: String,
        #[serde(flatten)]
        request: HostRequest,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct WireError {
    /// One of `bad_request`, `no_session`, `busy`, `no_turn`, `auth_refused`,
    /// `resume_failed`, `spawn_failed`, `timeout`, `unsupported`, `attachment`, `internal`.
    pub code: String,
    pub message: String,
}

/// Work Claude Code runs beside the conversation: a subagent, a background shell, a
/// workflow or another task. The helper sends the whole list each time it changes.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Job {
    /// Claude Code's task id.
    pub id: String,
    #[serde(default)]
    pub kind: JobKind,
    #[serde(default)]
    pub description: String,
    /// The tool use id of the Agent or Bash call that started it.
    #[serde(default, deserialize_with = "lenient")]
    pub tool_use_id: Option<String>,
    /// The subagent type, such as "explorer".
    #[serde(default, deserialize_with = "lenient")]
    pub agent_type: Option<String>,
    /// It goes on after the turn.
    #[serde(default)]
    pub background: bool,
    /// When the helper saw it start (epoch ms).
    #[serde(default, deserialize_with = "lenient")]
    pub started_ms: Option<i64>,
    #[serde(default, deserialize_with = "lenient")]
    pub last_tool: Option<String>,
    /// Claude Code's one-line status of it, when it gives one.
    #[serde(default, deserialize_with = "lenient")]
    pub summary: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    pub workflow: Option<WorkflowProgress>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobKind {
    Agent,
    Shell,
    Workflow,
    #[default]
    #[serde(other)]
    Other,
}

/// A workflow's agents so far. A workflow script adds agents as it goes, so `total`
/// grows while it runs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct WorkflowProgress {
    #[serde(default, deserialize_with = "lenient")]
    pub name: Option<String>,
    /// Done or skipped.
    #[serde(default)]
    pub done: u32,
    #[serde(default)]
    pub failed: u32,
    #[serde(default)]
    pub queued: u32,
    #[serde(default)]
    pub total: u32,
    /// Its phases with their agents so far, in phase order; empty when Claude Code gives
    /// its agents no phase numbers.
    #[serde(default, deserialize_with = "lenient_list")]
    pub phases: Vec<WorkflowPhase>,
    /// The agents running now.
    #[serde(default, deserialize_with = "lenient_list")]
    pub agents: Vec<WorkflowAgent>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct WorkflowAgent {
    #[serde(default)]
    pub label: String,
    /// Its agent type, such as "implementer".
    #[serde(default, deserialize_with = "lenient")]
    pub agent_type: Option<String>,
    #[serde(default, deserialize_with = "lenient")]
    pub started_ms: Option<i64>,
    #[serde(default, deserialize_with = "lenient")]
    pub last_tool: Option<String>,
}

/// One phase of a workflow and its agents so far.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct WorkflowPhase {
    #[serde(default)]
    pub title: String,
    /// Done or skipped.
    #[serde(default)]
    pub done: u32,
    #[serde(default)]
    pub failed: u32,
    #[serde(default)]
    pub total: u32,
}

/// A list field read leniently: anything but a list of the right shape is empty.
fn lenient_list<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    Ok(lenient(deserializer)?.unwrap_or_default())
}

/// A list field read entry by entry: an entry of the wrong shape is dropped, and anything
/// but a list is `None`.
fn lenient_entries<'de, D, T>(deserializer: D) -> Result<Option<Vec<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    Ok(match Value::deserialize(deserializer)? {
        Value::Array(items) => Some(
            items
                .into_iter()
                .filter_map(|item| serde_json::from_value(item).ok())
                .collect(),
        ),
        _ => None,
    })
}

/// The fields events added after the first protocol release are read leniently (see
/// `tandem_core::chat::lenient`): a damaged field is dropped instead of making the frame
/// undecodable, which would close the connection.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    TurnStarted {
        turn: u64,
    },
    TextDelta {
        text: String,
    },
    AssistantText {
        text: String,
    },
    /// A tool call. `kind` is one of `read`, `search`, `web_search`, `web_fetch`, `command`,
    /// `edit`, `tool`. An older helper sends only `kind` and `label`.
    Activity {
        kind: String,
        label: String,
        /// The tool use id, which the call's `tool_result` names.
        #[serde(default, deserialize_with = "lenient")]
        id: Option<String>,
        #[serde(default, deserialize_with = "lenient")]
        tool: Option<String>,
        /// The tool use id of the subagent call that made this call.
        #[serde(default, deserialize_with = "lenient")]
        parent: Option<String>,
        #[serde(default, deserialize_with = "lenient_detail")]
        detail: Option<ToolDetail>,
    },
    /// What a shown tool call returned.
    ToolResult {
        id: String,
        #[serde(default)]
        output: String,
        #[serde(default)]
        is_error: bool,
        #[serde(default)]
        truncated: bool,
    },
    /// The work Claude Code runs beside the conversation, all of it.
    Jobs {
        #[serde(default, deserialize_with = "lenient_list")]
        jobs: Vec<Job>,
    },
    /// A subagent's prompt, text, thinking, report or end. `parent` is the tool use id of
    /// the Agent call that started it.
    SubagentText {
        #[serde(default)]
        parent: String,
        #[serde(default)]
        kind: SubagentKind,
        #[serde(default)]
        text: String,
    },
    /// Claude Code started a turn of its own, one Tandem did not send, such as after a
    /// background task finished. `unprompted_turn_finished` follows when it ends.
    UnpromptedTurnStarted,
    UnpromptedTurnFinished,
    /// What Claude is doing in the running turn; `tool` names the tool being called.
    Progress {
        #[serde(default)]
        state: ProgressState,
        #[serde(default, deserialize_with = "lenient")]
        tool: Option<String>,
    },
    /// How full the context is: `used` of `max` tokens, `percent` used. A figure from
    /// Claude Code's own count also says what fills the window (`categories`) and where
    /// auto-compact runs (`auto_compact_at`); a live figure from a running turn, and an
    /// older helper, send neither.
    UsageContext {
        #[serde(default, deserialize_with = "lenient")]
        used: Option<u64>,
        #[serde(default, deserialize_with = "lenient")]
        max: Option<u64>,
        #[serde(default, deserialize_with = "lenient")]
        percent: Option<f64>,
        #[serde(default, deserialize_with = "lenient")]
        model: Option<String>,
        #[serde(default, deserialize_with = "lenient_entries")]
        categories: Option<Vec<WireContextCategory>>,
        #[serde(default, deserialize_with = "lenient")]
        auto_compact_at: Option<u64>,
    },
    /// The prompt cache after a main-conversation response requested at `at_ms`: warm for
    /// `ttl` (`5m` or `1h`) from then, or cold when `ttl` is null.
    Cache {
        #[serde(default, deserialize_with = "lenient")]
        at_ms: Option<i64>,
        #[serde(default, deserialize_with = "lenient")]
        ttl: Option<String>,
    },
    /// The plan's usage limits known so far. `source` is `rate_limit_event` or `usage`.
    Limits {
        #[serde(default, deserialize_with = "lenient")]
        five_hour: Option<WireLimit>,
        #[serde(default, deserialize_with = "lenient")]
        seven_day: Option<WireLimit>,
        #[serde(default, deserialize_with = "lenient_list")]
        scoped: Vec<WireScopedLimit>,
        #[serde(default, deserialize_with = "lenient")]
        source: Option<String>,
    },
    /// The model the session runs on, from Claude Code's start-up message.
    SessionInfo {
        #[serde(default, deserialize_with = "lenient")]
        model: Option<String>,
    },
    Notice {
        text: String,
    },
    AuthRefused {
        reason: String,
        detail: String,
    },
    PermissionCancelled {
        id: String,
    },
    /// Claude Code withdrew a question request, as when the turn was interrupted.
    QuestionCancelled {
        id: String,
    },
    TurnFinished {
        turn: u64,
        status: TurnStatus,
        error: Option<String>,
    },
    SessionClosed {
        reason: String,
    },
    /// Claude Code refused the turn's permission mode; the helper runs the turn in Ask.
    PermissionModeFallback {
        wanted: PermissionMode,
        reason: String,
    },
    /// Claude Code's slash commands changed: the list replaces the one Tandem has.
    Commands {
        #[serde(default, deserialize_with = "lenient_list")]
        commands: Vec<SlashCommand>,
    },
    #[serde(other)]
    Unknown,
}

/// What a `subagent_text` event carries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubagentKind {
    /// What Claude asked the subagent to do.
    Prompt,
    Text,
    Thinking,
    /// A background subagent's final report.
    Report,
    /// How it ended: "completed", "failed" or "stopped".
    Ended,
    #[default]
    #[serde(other)]
    Other,
}

/// What Claude is doing during a turn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProgressState {
    Thinking,
    /// Writing its reply.
    Responding,
    /// Calling a tool.
    Tool,
    /// Compacting the conversation.
    Compacting,
    /// Working without a more precise state, such as waiting for a response; also any
    /// state a newer helper adds.
    #[default]
    #[serde(other)]
    Working,
}

/// One plan limit window: `pct` used (0–100), resetting at `resets_at` (epoch seconds).
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct WireLimit {
    pub pct: f64,
    #[serde(default, deserialize_with = "lenient")]
    pub resets_at: Option<i64>,
}

/// A weekly limit of one model, such as "Fable".
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct WireScopedLimit {
    pub name: String,
    pub pct: f64,
    #[serde(default, deserialize_with = "lenient")]
    pub resets_at: Option<i64>,
}

/// One category of the context window as Claude Code counts it, such as the system
/// prompt or the messages.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct WireContextCategory {
    /// Claude Code's stable id, such as `system_prompt`; absent from an older Claude Code.
    #[serde(default, deserialize_with = "lenient")]
    pub id: Option<String>,
    /// Claude Code's own name for it, such as "MCP server instructions".
    pub name: String,
    pub tokens: u64,
    pub kind: WireCategoryKind,
}

/// What a context category is, as Claude Code classifies it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WireCategoryKind {
    /// Content in the window.
    Used,
    /// The free rest of the window.
    Free,
    /// The room Claude Code keeps for compacting.
    Buffer,
    /// Tool schemas outside the window.
    Deferred,
    /// A kind a newer Claude Code adds.
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnStatus {
    Completed,
    Interrupted,
    Error,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "request", rename_all = "snake_case")]
pub enum HostRequest {
    Tool {
        name: String,
        input: Value,
    },
    Permission {
        tool: String,
        title: String,
        detail: String,
        command: Option<String>,
        path: Option<String>,
    },
    /// Claude asks the user (AskUserQuestion).
    Question {
        questions: Vec<UserQuestion>,
    },
}

/// One of Claude's questions (AskUserQuestion), as the question dialog shows it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct UserQuestion {
    pub question: String,
    /// A short label for the question, such as "Layout"; may be empty.
    #[serde(default)]
    pub header: String,
    /// Whether the user may choose several options.
    #[serde(default)]
    pub multi_select: bool,
    pub options: Vec<QuestionOption>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct QuestionOption {
    pub label: String,
    #[serde(default)]
    pub description: String,
    /// An HTML fragment that shows what the option means.
    #[serde(default)]
    pub preview: Option<String>,
}

/// Reply data for `hello`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct HelloData {
    pub protocol: u32,
    pub helper: String,
    pub sdk: String,
    pub claude_code: String,
    pub node: String,
}

/// Reply data for `name_task`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct NameData {
    pub title: String,
}

/// Reply data for `read_job_output`: the end of the job's output, escape sequences and all.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct JobOutputData {
    #[serde(default)]
    pub output: String,
    /// Earlier output is left out.
    #[serde(default)]
    pub truncated: bool,
}

/// Reply data for `open_session`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct SessionData {
    pub auth: Auth,
    pub account: Account,
    pub claude_code_version: Option<String>,
    pub models: Vec<ModelChoice>,
    #[serde(default, deserialize_with = "lenient_list")]
    pub commands: Vec<SlashCommand>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Auth {
    pub ok: bool,
    /// One of `signed_out`, `provider`, `not_subscription` when `ok` is false.
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub detail: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Account {
    pub subscription: Option<String>,
    pub provider: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct ModelChoice {
    pub value: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub efforts: Vec<String>,
}

/// A slash command Claude Code offers in the session.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct SlashCommand {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub argument_hint: String,
    #[serde(default)]
    pub aliases: Vec<String>,
}

/// One protocol line: the frame as JSON with `"v":1` first, then a newline.
pub fn encode(frame: &Outgoing) -> Result<Vec<u8>> {
    let body = serde_json::to_vec(frame)?;
    // Every Outgoing variant is a non-empty object that starts with its "type" tag, so
    // the version can be spliced in front of the first key.
    let fields = body
        .strip_prefix(b"{")
        .filter(|rest| rest.first() != Some(&b'}'))
        .ok_or_else(|| anyhow!("an outgoing frame must be a non-empty JSON object"))?;
    let mut line = Vec::with_capacity(body.len() + 8);
    line.extend_from_slice(format!("{{\"v\":{PROTOCOL_VERSION},").as_bytes());
    line.extend_from_slice(fields);
    line.push(b'\n');
    ensure!(
        line.len() <= MAX_FRAME_BYTES,
        "frame for the Claude helper exceeds 8 MiB"
    );
    Ok(line)
}

/// Parses one line from the helper. Error texts never include the payload, which may hold
/// the user's code or conversation.
pub fn decode(line: &[u8]) -> Result<Incoming> {
    let value: Value =
        serde_json::from_slice(line).map_err(|_| anyhow!("frame from the helper is not JSON"))?;
    let object = value
        .as_object()
        .ok_or_else(|| anyhow!("frame from the helper is not a JSON object"))?;
    ensure!(
        object.get("v").and_then(Value::as_u64) == Some(u64::from(PROTOCOL_VERSION)),
        "frame from the helper has an unsupported protocol version"
    );
    serde_json::from_value(value)
        .map_err(|_| anyhow!("frame from the helper does not match protocol v1"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn encode_refuses_a_frame_over_the_limit() {
        let frame = Outgoing::Response {
            id: "r1".into(),
            body: ResponseBody::Tool {
                ok: true,
                text: "x".repeat(MAX_FRAME_BYTES),
            },
        };
        assert!(encode(&frame).is_err());
    }

    #[test]
    fn refresh_usage_is_a_frame_of_its_own() {
        assert_eq!(
            encode(&Outgoing::RefreshUsage { id: 7 }).unwrap(),
            b"{\"v\":1,\"type\":\"refresh_usage\",\"id\":7}\n"
        );
    }

    #[test]
    fn set_standing_is_a_frame_of_its_own() {
        let frame = Outgoing::SetStanding {
            id: 7,
            policy: Policy::Agent,
            permission_mode: PermissionMode::Bypass,
        };
        assert_eq!(
            encode(&frame).unwrap(),
            b"{\"v\":1,\"type\":\"set_standing\",\"id\":7,\"policy\":\"agent\",\"permission_mode\":\"bypass\"}\n"
        );
    }

    #[test]
    fn open_session_carries_the_standing_policy() {
        let open = Outgoing::OpenSession {
            id: 2,
            open: OpenSession {
                cwd: "/tmp/project".into(),
                session_id: Some("s".into()),
                resume: None,
                use_my_setup: false,
                model: "default".into(),
                effort: None,
                permission_mode: PermissionMode::Ask,
                policy: Policy::Agent,
                system_append: "x".into(),
            },
        };
        let line: Value = serde_json::from_slice(&encode(&open).unwrap()).unwrap();
        assert_eq!(line["policy"], "agent", "{line}");
    }

    #[test]
    fn encode_writes_the_version_first() {
        let line = encode(&Outgoing::Response {
            id: "r2".into(),
            body: ResponseBody::Permission { allow: true },
        })
        .unwrap();
        assert_eq!(
            line,
            b"{\"v\":1,\"type\":\"response\",\"id\":\"r2\",\"allow\":true}\n"
        );
    }

    #[test]
    fn decode_errors_never_echo_the_payload() {
        for line in [
            &b"secret-token"[..],
            br#"["secret-token"]"#,
            br#"{"v":1,"type":"reply","id":"secret-token","ok":true}"#,
            br#"{"v":1,"type":"secret-token"}"#,
            br#"{"v":"secret-token","type":"reply","id":1,"ok":true}"#,
        ] {
            let error = format!("{:#}", decode(line).unwrap_err());
            assert!(!error.contains("secret-token"), "{error}");
        }
    }

    #[test]
    fn name_task_carries_the_folder_and_the_first_message() {
        let line = encode(&Outgoing::NameTask {
            id: 7,
            cwd: "/tmp/project".into(),
            text: "Add a flag".into(),
        })
        .unwrap();
        assert_eq!(
            line,
            b"{\"v\":1,\"type\":\"name_task\",\"id\":7,\"cwd\":\"/tmp/project\",\"text\":\"Add a flag\"}\n"
        );
        let data: NameData = serde_json::from_value(json!({"title": "Add a CLI flag"})).unwrap();
        assert_eq!(data.title, "Add a CLI flag");
    }

    #[test]
    fn decode_keeps_unknown_events_readable() {
        let frame = decode(br#"{"v":1,"type":"event","event":"later_feature","x":1}"#).unwrap();
        assert_eq!(frame, Incoming::Event(Event::Unknown));
    }

    #[test]
    fn a_tool_request_keeps_its_input() {
        let frame = decode(
            br#"{"v":1,"type":"request","id":"r1","request":"tool","name":"show_step","input":{"step":2}}"#,
        )
        .unwrap();
        let Incoming::Request {
            id,
            request: HostRequest::Tool { name, input },
        } = frame
        else {
            panic!("not a tool request: {frame:?}");
        };
        assert_eq!((id.as_str(), name.as_str()), ("r1", "show_step"));
        assert_eq!(input["step"], 2);
    }

    #[test]
    fn a_question_request_decodes_its_questions_and_previews() {
        let frame = decode(
            br#"{"v":1,"type":"request","id":"r3","request":"question","questions":[{"question":"Which layout?","header":"Layout","multi_select":false,"options":[{"label":"Sidebar","description":"On the left","preview":"<p>Sidebar</p>"},{"label":"Top bar","description":"On top"}]},{"question":"Which checks?","header":"Checks","multi_select":true,"options":[{"label":"Tests","description":"cargo test","preview":null}]}]}"#,
        )
        .unwrap();
        let Incoming::Request {
            id,
            request: HostRequest::Question { questions },
        } = frame
        else {
            panic!("not a question request: {frame:?}");
        };
        assert_eq!(id, "r3");
        assert_eq!(
            questions,
            [
                UserQuestion {
                    question: "Which layout?".into(),
                    header: "Layout".into(),
                    multi_select: false,
                    options: vec![
                        QuestionOption {
                            label: "Sidebar".into(),
                            description: "On the left".into(),
                            preview: Some("<p>Sidebar</p>".into()),
                        },
                        QuestionOption {
                            label: "Top bar".into(),
                            description: "On top".into(),
                            preview: None,
                        },
                    ],
                },
                UserQuestion {
                    question: "Which checks?".into(),
                    header: "Checks".into(),
                    multi_select: true,
                    options: vec![QuestionOption {
                        label: "Tests".into(),
                        description: "cargo test".into(),
                        preview: None,
                    }],
                },
            ]
        );
    }

    #[test]
    fn a_question_answer_carries_answers_and_previews_and_no_dismissed_key() {
        let frame = Outgoing::Response {
            id: "r3".into(),
            body: ResponseBody::Question {
                answers: BTreeMap::from([
                    ("Which layout?".to_owned(), "Sidebar".to_owned()),
                    ("Which checks?".to_owned(), "Tests, Lint".to_owned()),
                ]),
                previews: BTreeMap::from([(
                    "Which layout?".to_owned(),
                    "<p>Sidebar</p>".to_owned(),
                )]),
                dismissed: false,
            },
        };
        let line: Value = serde_json::from_slice(&encode(&frame).unwrap()).unwrap();
        assert_eq!(
            line,
            json!({
                "v": 1,
                "type": "response",
                "id": "r3",
                "answers": {"Which layout?": "Sidebar", "Which checks?": "Tests, Lint"},
                "previews": {"Which layout?": "<p>Sidebar</p>"},
            })
        );
        assert_eq!(serde_json::from_value::<Outgoing>(line).unwrap(), frame);
    }

    #[test]
    fn a_dismissed_question_carries_dismissed_and_no_previews() {
        let frame = Outgoing::Response {
            id: "r9".into(),
            body: ResponseBody::dismissed_question(),
        };
        let line: Value = serde_json::from_slice(&encode(&frame).unwrap()).unwrap();
        assert_eq!(
            line,
            json!({"v": 1, "type": "response", "id": "r9", "answers": {}, "dismissed": true})
        );
        assert_eq!(serde_json::from_value::<Outgoing>(line).unwrap(), frame);
    }

    #[test]
    fn question_cancelled_decodes() {
        assert_eq!(
            event(r#"{"v":1,"type":"event","event":"question_cancelled","id":"r4"}"#),
            Event::QuestionCancelled { id: "r4".into() }
        );
    }

    #[test]
    fn turn_and_open_session_carry_the_permission_mode() {
        for (mode, wire) in [
            (PermissionMode::Ask, "ask"),
            (PermissionMode::Auto, "auto"),
            (PermissionMode::Bypass, "bypass"),
        ] {
            let turn = Outgoing::Turn {
                id: 3,
                turn: Turn {
                    text: "hi".into(),
                    policy: Policy::Discuss,
                    model: "default".into(),
                    effort: None,
                    permission_mode: mode,
                    attachments: Vec::new(),
                },
            };
            let open = Outgoing::OpenSession {
                id: 2,
                open: OpenSession {
                    cwd: "/tmp/project".into(),
                    session_id: Some("s".into()),
                    resume: None,
                    use_my_setup: false,
                    model: "default".into(),
                    effort: None,
                    permission_mode: mode,
                    policy: Policy::Discuss,
                    system_append: "x".into(),
                },
            };
            for frame in [turn, open] {
                let line: Value = serde_json::from_slice(&encode(&frame).unwrap()).unwrap();
                assert_eq!(line["permission_mode"], wire, "{line}");
            }
        }
    }

    #[test]
    fn the_agent_policy_is_agent_on_the_wire() {
        assert_eq!(serde_json::to_value(Policy::Agent).unwrap(), json!("agent"));
        let turn = Outgoing::Turn {
            id: 3,
            turn: Turn {
                text: "hi".into(),
                policy: Policy::Agent,
                model: "default".into(),
                effort: None,
                permission_mode: PermissionMode::Ask,
                attachments: Vec::new(),
            },
        };
        let line: Value = serde_json::from_slice(&encode(&turn).unwrap()).unwrap();
        assert_eq!(line["policy"], "agent", "{line}");
    }

    fn turn_frame(attachments: Vec<String>) -> Outgoing {
        Outgoing::Turn {
            id: 4,
            turn: Turn {
                text: "Read these".into(),
                policy: Policy::Discuss,
                model: "default".into(),
                effort: None,
                permission_mode: PermissionMode::Ask,
                attachments,
            },
        }
    }

    #[test]
    fn a_turn_carries_the_paths_of_its_attachments() {
        let frame = turn_frame(vec!["/tmp/a.txt".into(), "/tmp/shot.png".into()]);
        let line: Value = serde_json::from_slice(&encode(&frame).unwrap()).unwrap();
        assert_eq!(
            line["attachments"],
            json!(["/tmp/a.txt", "/tmp/shot.png"]),
            "{line}"
        );
    }

    #[test]
    fn a_steer_without_attachments_has_only_its_text() {
        let frame = Outgoing::Steer {
            id: 1,
            steer: Steer {
                text: "x".into(),
                attachments: Vec::new(),
            },
        };
        let line = encode(&frame).unwrap();
        assert_eq!(
            line,
            b"{\"v\":1,\"type\":\"steer\",\"id\":1,\"text\":\"x\"}\n"
        );
        let decoded: Outgoing = serde_json::from_slice(&line[..line.len() - 1]).unwrap();
        assert_eq!(decoded, frame);
    }

    #[test]
    fn a_turn_without_attachments_has_no_attachments_key() {
        let line = encode(&turn_frame(Vec::new())).unwrap();
        assert_eq!(
            line,
            b"{\"v\":1,\"type\":\"turn\",\"id\":4,\"text\":\"Read these\",\"policy\":\"discuss\",\"model\":\"default\",\"effort\":null,\"permission_mode\":\"ask\"}\n"
        );
        let frame: Outgoing = serde_json::from_slice(&line[..line.len() - 1]).unwrap();
        assert_eq!(frame, turn_frame(Vec::new()));
    }

    fn event(line: &str) -> Event {
        match decode(line.as_bytes()).unwrap() {
            Incoming::Event(event) => event,
            other => panic!("not an event: {other:?}"),
        }
    }

    #[test]
    fn an_activity_event_from_an_older_helper_still_decodes() {
        assert_eq!(
            event(
                r#"{"v":1,"type":"event","event":"activity","kind":"read","label":"src/cli.rs"}"#
            ),
            Event::Activity {
                kind: "read".into(),
                label: "src/cli.rs".into(),
                id: None,
                tool: None,
                parent: None,
                detail: None,
            }
        );
    }

    #[test]
    fn an_activity_event_carries_its_tool_call() {
        assert_eq!(
            event(
                r#"{"v":1,"type":"event","event":"activity","kind":"command","label":"ls","id":"toolu_1","tool":"Bash","parent":"toolu_0","detail":{"type":"bash","command":"ls","description":null}}"#
            ),
            Event::Activity {
                kind: "command".into(),
                label: "ls".into(),
                id: Some("toolu_1".into()),
                tool: Some("Bash".into()),
                parent: Some("toolu_0".into()),
                detail: Some(ToolDetail::Bash {
                    command: "ls".into(),
                    description: None,
                    truncated: false,
                }),
            }
        );
        let Event::Activity { detail, .. } = event(
            r#"{"v":1,"type":"event","event":"activity","kind":"tool","label":"x","detail":{"type":"later_tool","a":1}}"#,
        ) else {
            panic!("not an activity");
        };
        assert!(
            matches!(detail, Some(ToolDetail::Other { .. })),
            "{detail:?}"
        );
    }

    #[test]
    fn a_tool_result_event_decodes() {
        assert_eq!(
            event(
                r#"{"v":1,"type":"event","event":"tool_result","id":"toolu_1","output":"ok","is_error":true,"truncated":false}"#
            ),
            Event::ToolResult {
                id: "toolu_1".into(),
                output: "ok".into(),
                is_error: true,
                truncated: false,
            }
        );
    }

    #[test]
    fn progress_events_decode_and_an_unknown_state_means_working() {
        for (wire, state) in [
            ("working", ProgressState::Working),
            ("thinking", ProgressState::Thinking),
            ("responding", ProgressState::Responding),
            ("tool", ProgressState::Tool),
            ("compacting", ProgressState::Compacting),
            ("dreaming", ProgressState::Working),
        ] {
            let line = format!(
                r#"{{"v":1,"type":"event","event":"progress","state":"{wire}","tool":null}}"#
            );
            assert_eq!(
                event(&line),
                Event::Progress { state, tool: None },
                "{wire}"
            );
        }
        assert_eq!(
            event(r#"{"v":1,"type":"event","event":"progress","state":"tool","tool":"Bash"}"#),
            Event::Progress {
                state: ProgressState::Tool,
                tool: Some("Bash".into())
            }
        );
    }

    #[test]
    fn usage_events_decode() {
        assert_eq!(
            event(
                r#"{"v":1,"type":"event","event":"usage_context","used":84210,"max":200000,"percent":42.1,"model":"claude-opus-5-5"}"#
            ),
            Event::UsageContext {
                used: Some(84_210),
                max: Some(200_000),
                percent: Some(42.1),
                model: Some("claude-opus-5-5".into()),
                categories: None,
                auto_compact_at: None,
            }
        );
        assert_eq!(
            event(
                r#"{"v":1,"type":"event","event":"usage_context","used":84210,"max":200000,"percent":42.1,"model":"claude-opus-5-5","categories":[{"id":"system_prompt","name":"System prompt","tokens":3100,"kind":"used"},{"id":"autocompact_buffer","name":"Autocompact buffer","tokens":33000,"kind":"buffer"},{"id":null,"name":"MCP tools (deferred)","tokens":5,"kind":"deferred"}],"auto_compact_at":167000}"#
            ),
            Event::UsageContext {
                used: Some(84_210),
                max: Some(200_000),
                percent: Some(42.1),
                model: Some("claude-opus-5-5".into()),
                categories: Some(vec![
                    WireContextCategory {
                        id: Some("system_prompt".into()),
                        name: "System prompt".into(),
                        tokens: 3100,
                        kind: WireCategoryKind::Used,
                    },
                    WireContextCategory {
                        id: Some("autocompact_buffer".into()),
                        name: "Autocompact buffer".into(),
                        tokens: 33_000,
                        kind: WireCategoryKind::Buffer,
                    },
                    WireContextCategory {
                        id: None,
                        name: "MCP tools (deferred)".into(),
                        tokens: 5,
                        kind: WireCategoryKind::Deferred,
                    },
                ]),
                auto_compact_at: Some(167_000),
            }
        );
        assert_eq!(
            event(r#"{"v":1,"type":"event","event":"cache","at_ms":1795029954484,"ttl":"5m"}"#),
            Event::Cache {
                at_ms: Some(1_795_029_954_484),
                ttl: Some("5m".into()),
            }
        );
        assert_eq!(
            event(r#"{"v":1,"type":"event","event":"cache","at_ms":1,"ttl":null}"#),
            Event::Cache {
                at_ms: Some(1),
                ttl: None,
            }
        );
        assert_eq!(
            event(
                r#"{"v":1,"type":"event","event":"limits","five_hour":{"pct":42,"resets_at":1763480000},"seven_day":null,"scoped":[{"name":"Fable","pct":64.5,"resets_at":null}],"source":"usage"}"#
            ),
            Event::Limits {
                five_hour: Some(WireLimit {
                    pct: 42.0,
                    resets_at: Some(1_763_480_000)
                }),
                seven_day: None,
                scoped: vec![WireScopedLimit {
                    name: "Fable".into(),
                    pct: 64.5,
                    resets_at: None
                }],
                source: Some("usage".into()),
            }
        );
        assert_eq!(
            event(r#"{"v":1,"type":"event","event":"session_info","model":"claude-opus-5-5"}"#),
            Event::SessionInfo {
                model: Some("claude-opus-5-5".into())
            }
        );
    }

    #[test]
    fn damaged_usage_fields_are_dropped_instead_of_closing_the_connection() {
        assert_eq!(
            event(
                r#"{"v":1,"type":"event","event":"usage_context","used":"many","max":-1,"percent":null}"#
            ),
            Event::UsageContext {
                used: None,
                max: None,
                percent: None,
                model: None,
                categories: None,
                auto_compact_at: None,
            }
        );
        assert_eq!(
            event(
                r#"{"v":1,"type":"event","event":"usage_context","used":1,"max":2,"categories":"lots","auto_compact_at":-5}"#
            ),
            Event::UsageContext {
                used: Some(1),
                max: Some(2),
                percent: None,
                model: None,
                categories: None,
                auto_compact_at: None,
            }
        );
        assert_eq!(
            event(
                r#"{"v":1,"type":"event","event":"usage_context","used":1,"max":2,"categories":[{"id":"skills","name":"Skills","tokens":900,"kind":"used"},{"name":"Broken","tokens":"many","kind":"used"},{"id":7,"name":"Odd id","tokens":5,"kind":"used"},{"name":"Later","tokens":1,"kind":"reserved"}]}"#
            ),
            Event::UsageContext {
                used: Some(1),
                max: Some(2),
                percent: None,
                model: None,
                categories: Some(vec![
                    WireContextCategory {
                        id: Some("skills".into()),
                        name: "Skills".into(),
                        tokens: 900,
                        kind: WireCategoryKind::Used,
                    },
                    WireContextCategory {
                        id: None,
                        name: "Odd id".into(),
                        tokens: 5,
                        kind: WireCategoryKind::Used,
                    },
                    WireContextCategory {
                        id: None,
                        name: "Later".into(),
                        tokens: 1,
                        kind: WireCategoryKind::Unknown,
                    },
                ]),
                auto_compact_at: None,
            }
        );
        assert_eq!(
            event(
                r#"{"v":1,"type":"event","event":"limits","five_hour":{"pct":"high"},"scoped":"none"}"#
            ),
            Event::Limits {
                five_hour: None,
                seven_day: None,
                scoped: Vec::new(),
                source: None,
            }
        );
        assert_eq!(
            event(r#"{"v":1,"type":"event","event":"cache","at_ms":1.5,"ttl":3}"#),
            Event::Cache {
                at_ms: None,
                ttl: None,
            }
        );
    }

    #[test]
    fn a_commands_event_lists_the_slash_commands() {
        assert_eq!(
            event(
                r#"{"v":1,"type":"event","event":"commands","commands":[{"name":"deploy","description":"Deploy","argument_hint":"<env>","aliases":["ship"]},{"name":"compact"}]}"#
            ),
            Event::Commands {
                commands: vec![
                    SlashCommand {
                        name: "deploy".into(),
                        description: "Deploy".into(),
                        argument_hint: "<env>".into(),
                        aliases: vec!["ship".into()],
                    },
                    SlashCommand {
                        name: "compact".into(),
                        description: String::new(),
                        argument_hint: String::new(),
                        aliases: Vec::new(),
                    },
                ],
            }
        );
    }

    #[test]
    fn a_damaged_commands_list_is_empty_instead_of_unknown() {
        assert_eq!(
            event(r#"{"v":1,"type":"event","event":"commands","commands":5}"#),
            Event::Commands {
                commands: Vec::new()
            }
        );
    }

    #[test]
    fn session_data_without_commands_has_none() {
        let mut data = json!({
            "auth": {"ok": true},
            "account": {"subscription": null, "provider": null},
            "claude_code_version": null,
            "models": [],
        });
        let session: SessionData = serde_json::from_value(data.clone()).unwrap();
        assert!(session.commands.is_empty());
        data["commands"] = json!("compact");
        let session: SessionData = serde_json::from_value(data).unwrap();
        assert!(session.commands.is_empty());
    }

    #[test]
    fn the_permission_mode_fallback_event_decodes() {
        for (wire, wanted) in [
            ("auto", PermissionMode::Auto),
            ("bypass", PermissionMode::Bypass),
        ] {
            let line = format!(
                r#"{{"v":1,"type":"event","event":"permission_mode_fallback","wanted":"{wire}","reason":"x"}}"#
            );
            assert_eq!(
                decode(line.as_bytes()).unwrap(),
                Incoming::Event(Event::PermissionModeFallback {
                    wanted,
                    reason: "x".into(),
                })
            );
        }
    }

    /// The jobs of a `jobs` event.
    fn jobs(line: &str) -> Vec<Job> {
        match event(line) {
            Event::Jobs { jobs } => jobs,
            other => panic!("not a jobs event: {other:?}"),
        }
    }

    #[test]
    fn a_job_of_an_unknown_kind_is_another_task() {
        let cases = [
            ("agent", JobKind::Agent),
            ("shell", JobKind::Shell),
            ("workflow", JobKind::Workflow),
            ("other", JobKind::Other),
            ("teammate", JobKind::Other),
        ];
        for (wire, kind) in cases {
            let line = format!(
                r#"{{"v":1,"type":"event","event":"jobs","jobs":[{{"id":"t1","kind":"{wire}"}}]}}"#
            );
            assert_eq!(jobs(&line)[0].kind, kind, "{wire}");
        }
    }

    #[test]
    fn damaged_job_fields_are_dropped_instead_of_closing_the_connection() {
        let decoded = jobs(
            r#"{"v":1,"type":"event","event":"jobs","jobs":[{"id":"t1","kind":"shell","started_ms":"soon","workflow":5,"tool_use_id":7}]}"#,
        );
        assert_eq!(
            decoded,
            vec![Job {
                id: "t1".into(),
                kind: JobKind::Shell,
                description: String::new(),
                tool_use_id: None,
                agent_type: None,
                background: false,
                started_ms: None,
                last_tool: None,
                summary: None,
                workflow: None,
            }]
        );
    }

    #[test]
    fn a_jobs_value_that_is_not_a_list_is_no_jobs() {
        for value in [r#""many""#, "5", "null", r#"{"id":"t1"}"#] {
            let line = format!(r#"{{"v":1,"type":"event","event":"jobs","jobs":{value}}}"#);
            assert_eq!(event(&line), Event::Jobs { jobs: Vec::new() }, "{value}");
        }
    }

    #[test]
    fn a_workflow_job_carries_its_phases_and_agents() {
        let decoded = jobs(
            r#"{"v":1,"type":"event","event":"jobs","jobs":[{"id":"t1","kind":"workflow","background":true,"started_ms":1000,"workflow":{"name":"build-execute","done":1,"failed":1,"queued":1,"total":4,"phases":[{"title":"plan","done":1,"failed":1,"total":4}],"agents":[{"label":"plan #2 implement","agent_type":"implementer","started_ms":70000,"last_tool":"Edit"}]}}]}"#,
        );
        assert_eq!(
            decoded[0].workflow,
            Some(WorkflowProgress {
                name: Some("build-execute".into()),
                done: 1,
                failed: 1,
                queued: 1,
                total: 4,
                phases: vec![WorkflowPhase {
                    title: "plan".into(),
                    done: 1,
                    failed: 1,
                    total: 4,
                }],
                agents: vec![WorkflowAgent {
                    label: "plan #2 implement".into(),
                    agent_type: Some("implementer".into()),
                    started_ms: Some(70_000),
                    last_tool: Some("Edit".into()),
                }],
            })
        );
        assert!(decoded[0].background);
        assert_eq!(decoded[0].started_ms, Some(1000));
    }

    #[test]
    fn a_workflow_from_an_older_helper_has_no_phases_or_agent_types() {
        let decoded = jobs(
            r#"{"v":1,"type":"event","event":"jobs","jobs":[{"id":"t1","kind":"workflow","workflow":{"name":"flow","total":1,"agents":[{"label":"a","started_ms":5}]}}]}"#,
        );
        let progress = decoded[0].workflow.as_ref().expect("its progress");
        assert!(progress.phases.is_empty());
        assert_eq!(progress.agents[0].label, "a");
        assert_eq!(progress.agents[0].agent_type, None);
    }

    #[test]
    fn damaged_workflow_phases_and_agent_types_are_dropped() {
        let decoded = jobs(
            r#"{"v":1,"type":"event","event":"jobs","jobs":[{"id":"t1","kind":"workflow","workflow":{"name":"flow","done":1,"total":2,"phases":"many","agents":[{"label":"a","agent_type":7}]}}]}"#,
        );
        let progress = decoded[0].workflow.as_ref().expect("its progress");
        assert_eq!((progress.done, progress.total), (1, 2));
        assert!(progress.phases.is_empty());
        assert_eq!(progress.agents[0].label, "a");
        assert_eq!(progress.agents[0].agent_type, None);
    }

    #[test]
    fn the_start_and_end_of_an_unprompted_turn_decode() {
        assert_eq!(
            event(r#"{"v":1,"type":"event","event":"unprompted_turn_started"}"#),
            Event::UnpromptedTurnStarted
        );
        assert_eq!(
            event(r#"{"v":1,"type":"event","event":"unprompted_turn_finished","status":"x"}"#),
            Event::UnpromptedTurnFinished
        );
    }
}
