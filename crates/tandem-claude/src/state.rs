//! What the companion controller publishes for the UI, and what the UI sends it.

use crate::gate::TurnGate;
use crate::install::Launch;
use crate::protocol::{
    Job, ModelChoice, ProgressState, SlashCommand, SubagentKind, UserQuestion, WireLimit,
};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex};
use tandem_core::Store;
use tandem_core::chat::{
    Attachment, Builder, ChangeSet, ChatItem, ChatPrefs, ChatTask, Guidance, HelpLevel,
    PermissionMode, TakeoverScope, TaskSummary, WhileWorking,
};

/// How far Tandem got in reaching Claude.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Connection {
    Starting,
    /// Node or the helper is missing, the protocol does not match, or Claude is switched off.
    Unavailable {
        reason: String,
        hint: String,
        /// Whether Reconnect can help: false when only a restart or a reinstall can.
        can_retry: bool,
    },
    /// `hint` is the command that signs Claude Code in.
    SignedOut {
        hint: String,
    },
    /// Not a Claude subscription, or another provider.
    Refused {
        reason: String,
    },
    Ready {
        subscription: String,
        claude_code: String,
    },
    /// The helper or Claude Code stopped.
    Failed {
        message: String,
    },
    /// The helper is closed because nobody shows this conversation; `Command::Reconnect`
    /// resumes it.
    Suspended,
}

/// Which Node and helper the current connection uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallInfo {
    pub node_path: String,
    pub node_version: String,
    pub helper_dir: String,
    pub bundled: bool,
}

/// What the running turn was started for. Step numbers are indexes into the plan's steps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TurnKind {
    Chat,
    /// Claude does the work in a conversation where Claude builds.
    Agent,
    /// Claude prepares guidance for `step` at `level`.
    Guidance {
        step: usize,
        level: HelpLevel,
    },
    /// Claude checks the user's work on `step`.
    Check {
        step: usize,
    },
    /// Claude checks the whole task against its "done when" criteria.
    FinalCheck,
    /// Claude does the work itself; `change_set` records what it changes.
    Takeover {
        scope: TakeoverScope,
        change_set: String,
    },
}

/// What the user asks Claude to do: the active step only, or every remaining step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TakeoverRequest {
    Step,
    Rest,
}

/// What Claude is doing in the running turn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Progress {
    pub state: ProgressState,
    /// The tool being called, when `state` is `Tool` and it is not one of Tandem's own.
    pub tool: Option<String>,
}

/// How full the session's context window is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContextUsage {
    /// Prompt tokens the next request re-sends.
    pub used: u64,
    /// The context window.
    pub max: u64,
    /// `used` as a percentage of `max`.
    pub percent: f64,
}

/// What a context category is, as the context card draws it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContextCategoryKind {
    /// Content in the window, such as the system prompt or the messages.
    Used,
    /// The free rest of the window.
    Free,
    /// The room Claude Code keeps for compacting.
    Buffer,
}

/// One category of the context window, such as the system prompt or the messages.
#[derive(Clone, Debug, PartialEq)]
pub struct ContextCategory {
    /// Claude Code's stable id, such as `system_prompt`; `None` when it sent none.
    pub id: Option<String>,
    /// Claude Code's name for it, shown for an id Tandem does not know.
    pub name: String,
    pub tokens: u64,
    pub kind: ContextCategoryKind,
}

/// What fills the context window, from Claude Code's last context answer.
#[derive(Clone, Debug, PartialEq)]
pub struct ContextCategories {
    /// The window the categories were measured against.
    pub max: u64,
    /// In Claude Code's order.
    pub rows: Vec<ContextCategory>,
    /// The token count at which Claude Code compacts on its own; `None` while
    /// auto-compact is off.
    pub auto_compact_at: Option<u64>,
}

impl ContextCategories {
    /// Reads the categories of a `usage_context` event measured against a window of
    /// `max` tokens. Rows the card does not draw (deferred tool schemas, a kind a newer
    /// Claude Code adds) are left out; `None` when no row is left.
    pub fn from_wire(
        max: u64,
        rows: &[crate::protocol::WireContextCategory],
        auto_compact_at: Option<u64>,
    ) -> Option<ContextCategories> {
        use crate::protocol::WireCategoryKind;
        let rows: Vec<ContextCategory> = rows
            .iter()
            .filter_map(|row| {
                let kind = match row.kind {
                    WireCategoryKind::Used => ContextCategoryKind::Used,
                    WireCategoryKind::Free => ContextCategoryKind::Free,
                    WireCategoryKind::Buffer => ContextCategoryKind::Buffer,
                    WireCategoryKind::Deferred | WireCategoryKind::Unknown => return None,
                };
                Some(ContextCategory {
                    id: row.id.clone(),
                    name: row.name.clone(),
                    tokens: row.tokens,
                    kind,
                })
            })
            .collect();
        (!rows.is_empty()).then_some(ContextCategories {
            max,
            rows,
            auto_compact_at,
        })
    }
}

/// The prompt cache as of the last main-conversation response: requested at `at_ms`
/// (epoch ms), it keeps the cached prefix warm for `ttl_secs` from then. `ttl_secs` is
/// `None` when that response reported no cache tokens, so the cache is cold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CacheState {
    pub at_ms: i64,
    pub ttl_secs: Option<u32>,
}

impl CacheState {
    /// Reads the helper's `cache` event; an unknown TTL text counts as cold.
    pub fn from_wire(at_ms: i64, ttl: Option<&str>) -> CacheState {
        CacheState {
            at_ms,
            ttl_secs: ttl.and_then(ttl_secs),
        }
    }
}

/// Seconds in a TTL such as `5m`, `1h` or `30s`.
pub fn ttl_secs(ttl: &str) -> Option<u32> {
    let unit = ttl.chars().last()?;
    let count: u32 = ttl[..ttl.len() - unit.len_utf8()].parse().ok()?;
    let scale = match unit {
        's' => 1,
        'm' => 60,
        'h' => 3600,
        _ => return None,
    };
    count.checked_mul(scale).filter(|secs| *secs > 0)
}

/// One plan limit window: `pct` used (0–100, above 100 when exceeded), resetting at
/// `resets_at_s` (epoch seconds) when known.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LimitWindow {
    pub pct: f64,
    pub resets_at_s: Option<i64>,
}

impl From<&WireLimit> for LimitWindow {
    fn from(wire: &WireLimit) -> LimitWindow {
        LimitWindow {
            pct: wire.pct,
            resets_at_s: wire.resets_at,
        }
    }
}

/// Context, prompt cache and plan limits, for the usage rings. Not saved. The context and
/// cache belong to the active task's session; the plan limits are the account's.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UsageState {
    pub context: Option<ContextUsage>,
    /// What fills the context window, from Claude Code's last context answer in this
    /// session. A live figure from a running turn leaves it as it is.
    pub context_categories: Option<ContextCategories>,
    /// The model the session runs on, such as `claude-opus-5-5`.
    pub model: Option<String>,
    pub cache: Option<CacheState>,
    pub five_hour: Option<LimitWindow>,
    pub seven_day: Option<LimitWindow>,
    /// Weekly limits of single models, by name (such as "Fable"), in the order first seen.
    pub scoped: Vec<(String, LimitWindow)>,
}

impl UsageState {
    /// Applies a limits update: each window it names replaces the one known, and the
    /// windows it leaves out stay as they were. A model's weekly window is the same one
    /// under any case of its name, and keeps the name it was first seen with.
    pub fn merge_limits(
        &mut self,
        five_hour: Option<LimitWindow>,
        seven_day: Option<LimitWindow>,
        scoped: Vec<(String, LimitWindow)>,
    ) {
        if five_hour.is_some() {
            self.five_hour = five_hour;
        }
        if seven_day.is_some() {
            self.seven_day = seven_day;
        }
        for (name, window) in scoped {
            match self
                .scoped
                .iter_mut()
                .find(|(known, _)| known.to_lowercase() == name.to_lowercase())
            {
                Some((_, known)) => *known = window,
                None => self.scoped.push((name, window)),
            }
        }
    }

    /// Forgets what belongs to the session: its context, what fills it and its prompt cache.
    pub fn forget_session(&mut self) {
        self.context = None;
        self.context_categories = None;
        self.cache = None;
    }
}

/// The latest output read of one job (`Command::ReadJobOutput`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobOutput {
    pub job: String,
    pub text: String,
    pub truncated: bool,
    /// Why it could not be read.
    pub error: Option<String>,
}

/// One piece of what a subagent said, kept in memory while the app runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubagentEntry {
    pub kind: SubagentKind,
    pub text: String,
    /// How many items the chat had when it came, so it shows before the tool calls that
    /// came after it.
    pub at: usize,
}

/// An immutable snapshot of everything the chat panel shows.
#[derive(Clone, Debug, PartialEq)]
pub struct ChatState {
    pub connection: Connection,
    pub install: Option<InstallInfo>,
    pub models: Vec<ModelChoice>,
    /// The slash commands Claude Code offers, from the open session.
    pub commands: Vec<SlashCommand>,
    pub prefs: ChatPrefs,
    pub tasks: Vec<TaskSummary>,
    pub task: Option<ChatTask>,
    pub items: Vec<ChatItem>,
    /// Assistant text still arriving.
    pub streaming: Option<String>,
    /// `Some` while a turn runs.
    pub turn: Option<TurnKind>,
    pub stopping: bool,
    /// The id of the Permission item awaiting an answer.
    pub pending_permission: Option<i64>,
    /// Claude's questions waiting for an answer; the question dialog shows them.
    pub pending_question: Option<PendingQuestion>,
    /// The latest problem, shown above the composer.
    pub banner: Option<String>,
    /// Guidance for the active step at the current help level, if any.
    pub guidance: Option<Guidance>,
    /// The active task's takeover change sets, oldest first.
    pub change_sets: Vec<ChangeSet>,
    /// Tandem is getting a takeover ready: taking the snapshot of the project and starting
    /// the turn. The editor stays read-only, as it does while the takeover turn runs.
    pub preparing_takeover: bool,
    /// What Claude is doing in the running turn, once the helper said.
    pub progress: Option<Progress>,
    /// When the running turn started (epoch ms).
    pub turn_started_ms: Option<i64>,
    /// The work Claude Code runs beside the conversation now, oldest first. It goes on after
    /// a turn ends.
    pub jobs: Vec<Job>,
    /// The output of the shell the panel shows, as last read.
    pub job_output: Option<JobOutput>,
    /// What each subagent of the shown task said, by the tool use id of its Agent call. Not
    /// stored: after a restart only its tool calls show.
    pub subagents: BTreeMap<String, Vec<SubagentEntry>>,
    /// `Some` while Claude Code runs a turn of its own, one Tandem did not send (such as
    /// after a background task finished): when it started (epoch ms). `turn` stays `None`.
    pub unprompted_turn: Option<i64>,
    pub usage: UsageState,
    /// Messages sent while Claude worked, oldest first; not saved.
    pub queued: Vec<QueuedMessage>,
    /// Stop or a failed turn paused the queue: nothing goes until Send now or a new queued
    /// message.
    pub queue_paused: bool,
}

impl ChatState {
    /// The state before the project and its tasks are loaded.
    pub fn starting() -> ChatState {
        ChatState {
            connection: Connection::Starting,
            install: None,
            models: Vec::new(),
            commands: Vec::new(),
            prefs: ChatPrefs::default(),
            tasks: Vec::new(),
            task: None,
            items: Vec::new(),
            streaming: None,
            turn: None,
            stopping: false,
            pending_permission: None,
            pending_question: None,
            banner: None,
            guidance: None,
            change_sets: Vec::new(),
            preparing_takeover: false,
            progress: None,
            turn_started_ms: None,
            jobs: Vec::new(),
            job_output: None,
            subagents: BTreeMap::new(),
            unprompted_turn: None,
            usage: UsageState::default(),
            queued: Vec::new(),
            queue_paused: false,
        }
    }
}

/// Claude's questions from one AskUserQuestion call, waiting for the user's answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingQuestion {
    /// The helper's request id, which the answer carries.
    pub request: String,
    pub questions: Vec<UserQuestion>,
}

/// A message the user sends to Claude: its text and the files attached to it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UserMessage {
    pub text: String,
    pub attachments: Vec<Attachment>,
}

impl UserMessage {
    /// The attached files' paths, as the helper takes them.
    pub fn paths(&self) -> Vec<String> {
        self.attachments
            .iter()
            .map(|attachment| attachment.path.clone())
            .collect()
    }
}

impl From<&str> for UserMessage {
    fn from(text: &str) -> Self {
        Self::from(text.to_owned())
    }
}

impl From<String> for UserMessage {
    fn from(text: String) -> Self {
        Self {
            text,
            attachments: Vec::new(),
        }
    }
}

/// A message waiting for the running turn to end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueuedMessage {
    pub id: u64,
    pub message: UserMessage,
}

/// What the UI asks the controller to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    NewTask,
    SelectTask(String),
    Send(UserMessage),
    Stop,
    /// Stop one job Claude Code runs (`ChatState::jobs`), such as a background shell. A
    /// finished or unknown job changes nothing.
    StopJob(String),
    /// Read the latest output of job `job` (a shell) into `ChatState::job_output`. The panel
    /// asks once a second while it shows that shell.
    ReadJobOutput(String),
    Permission {
        allow: bool,
    },
    /// The user's answers to the pending question `request`: by question text, with the
    /// preview of each chosen option that has one.
    AnswerQuestion {
        request: String,
        answers: BTreeMap<String, String>,
        previews: BTreeMap<String, String>,
    },
    /// The user closed the question dialog of `request` without answering.
    DismissQuestion {
        request: String,
    },
    SetModel(String),
    SetEffort(Option<String>),
    SetUseMySetup(bool),
    /// The permission mode, from the next message. The work Claude Code runs outside a turn
    /// takes the mode at once, except Bypass in a session not launched for it.
    SetPermissionMode(PermissionMode),
    /// Who builds in the active task. It applies from the next message, and at once to the
    /// work Claude Code runs outside a turn.
    SetBuilder(Builder),
    /// "I'll write it" on the plan card: start the guided build.
    ChooseGuided,
    /// Ask Claude again for guidance on the active step.
    GuideStep,
    CheckMyWork,
    SetHelpLevel {
        language: String,
        level: HelpLevel,
    },
    /// Let Claude do the work. `saved` lists the files the UI saved just before.
    Takeover {
        request: TakeoverRequest,
        saved: Vec<String>,
    },
    /// Accept Claude's change to `path`, or to every undecided file when `None`.
    Keep {
        change_set: String,
        path: Option<String>,
    },
    /// Restore the file from before Claude's change, or every undecided file when `None`.
    Undo {
        change_set: String,
        path: Option<String>,
    },
    /// "Commit" or "Commit & push" on the Task complete card: Claude commits the finished
    /// task's changes with git, and pushes them when `push` is set.
    CommitWork {
        push: bool,
    },
    /// "Close conversation" on the Task complete card: mark the finished task closed.
    CloseTask,
    Reconnect,
    /// Closes the session and the helper when the conversation is idle.
    Suspend,
    /// Fetch the plan's usage limits now, as when the window becomes active. Ignored unless
    /// the chat is connected; new figures come as a `limits` event.
    RefreshUsage,
    /// Another conversation saved preferences: read them again. The work Claude Code runs
    /// outside a turn takes the mode at once, except Bypass in a session not launched for it.
    RefreshPrefs,
    /// What Send does while Claude works.
    SetWhileWorking(WhileWorking),
    /// Take a queued message out of the queue.
    UnqueueMessage(u64),
    /// "Send now": resume the queue and send its next message when Claude is idle.
    ResumeQueue,
    Shutdown,
}

/// What the controller needs to know from the editor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostQuestion {
    ReadBuffer { path: String },
    DirtyPaths,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostAnswer {
    Buffer(Option<BufferText>),
    DirtyPaths(Vec<String>),
}

/// An open editor buffer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BufferText {
    pub text: String,
    pub dirty: bool,
}

/// A question for the UI thread; answer it through `reply`.
#[derive(Clone, Debug)]
pub struct HostAsk {
    pub question: HostQuestion,
    pub reply: SyncSender<HostAnswer>,
}

/// What the controller tells the UI.
#[derive(Clone, Debug)]
pub enum Signal {
    /// `Companion::state` has a new snapshot.
    Changed,
    Host(HostAsk),
}

pub struct CompanionConfig {
    pub project: PathBuf,
    pub store: Arc<Mutex<Store>>,
    /// `None` discovers Node and the helper with `Launch::discover()` at every connect.
    pub launch: Option<Launch>,
    /// Never start the helper (`TANDEM_CLAUDE_OFFLINE=1`).
    pub offline: bool,
    /// Ask Claude Haiku for a short name for each new task after its first message. The
    /// scripted tests switch it off, because their helper script lists every frame Tandem
    /// sends.
    pub name_tasks: bool,
    /// The task to open. `None` opens the project's selected task as before (the newest, or
    /// a new one, when none is selected). A given task never changes the project's selection.
    pub task: Option<String>,
    /// Settle the takeovers that Tandem closed during (`takeover::recover`). Only the first
    /// companion of a project in a process may do this: a second one would settle the
    /// takeover that the first one runs.
    pub recover: bool,
    /// Shared by the project's companions.
    pub gate: TurnGate,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(pct: f64) -> LimitWindow {
        LimitWindow {
            pct,
            resets_at_s: Some(100),
        }
    }

    #[test]
    fn ttl_texts_turn_into_seconds() {
        assert_eq!(ttl_secs("5m"), Some(300));
        assert_eq!(ttl_secs("1h"), Some(3600));
        assert_eq!(ttl_secs("30s"), Some(30));
        for bad in ["", "h", "0m", "5d", "-5m", "fivem", "5 m", "é"] {
            assert_eq!(ttl_secs(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_cache_event_with_no_or_an_unknown_ttl_is_cold() {
        assert_eq!(
            CacheState::from_wire(7, Some("1h")),
            CacheState {
                at_ms: 7,
                ttl_secs: Some(3600)
            }
        );
        assert_eq!(CacheState::from_wire(7, None).ttl_secs, None);
        assert_eq!(CacheState::from_wire(7, Some("soon")).ttl_secs, None);
    }

    #[test]
    fn limits_merge_per_window_and_keep_what_an_update_leaves_out() {
        let mut usage = UsageState::default();
        usage.merge_limits(
            Some(window(10.0)),
            None,
            vec![("Fable".into(), window(5.0))],
        );
        usage.merge_limits(
            None,
            Some(window(20.0)),
            vec![("Opus".into(), window(1.0)), ("Fable".into(), window(6.0))],
        );
        assert_eq!(usage.five_hour, Some(window(10.0)));
        assert_eq!(usage.seven_day, Some(window(20.0)));
        assert_eq!(
            usage.scoped,
            vec![("Fable".into(), window(6.0)), ("Opus".into(), window(1.0))]
        );
    }

    #[test]
    fn a_model_limit_is_one_ring_whatever_the_case_of_its_name() {
        let mut usage = UsageState::default();
        usage.merge_limits(None, None, vec![("Opus".into(), window(10.0))]);
        usage.merge_limits(None, None, vec![("opus".into(), window(12.0))]);
        assert_eq!(usage.scoped, vec![("Opus".into(), window(12.0))]);
    }

    fn wire_row(
        id: &str,
        tokens: u64,
        kind: crate::protocol::WireCategoryKind,
    ) -> crate::protocol::WireContextCategory {
        crate::protocol::WireContextCategory {
            id: Some(id.into()),
            name: id.to_uppercase(),
            tokens,
            kind,
        }
    }

    fn row(id: &str, tokens: u64, kind: ContextCategoryKind) -> ContextCategory {
        ContextCategory {
            id: Some(id.into()),
            name: id.to_uppercase(),
            tokens,
            kind,
        }
    }

    #[test]
    fn context_categories_keep_the_rows_inside_the_window_in_order() {
        use crate::protocol::WireCategoryKind;
        let rows = [
            wire_row("system_prompt", 3100, WireCategoryKind::Used),
            wire_row("mcp_tools_deferred", 5000, WireCategoryKind::Deferred),
            wire_row("autocompact_buffer", 33_000, WireCategoryKind::Buffer),
            wire_row("reserved", 10, WireCategoryKind::Unknown),
            wire_row("free_space", 163_900, WireCategoryKind::Free),
        ];
        assert_eq!(
            ContextCategories::from_wire(200_000, &rows, Some(167_000)),
            Some(ContextCategories {
                max: 200_000,
                rows: vec![
                    row("system_prompt", 3100, ContextCategoryKind::Used),
                    row("autocompact_buffer", 33_000, ContextCategoryKind::Buffer),
                    row("free_space", 163_900, ContextCategoryKind::Free),
                ],
                auto_compact_at: Some(167_000),
            })
        );
    }

    #[test]
    fn context_categories_without_a_row_inside_the_window_are_none() {
        use crate::protocol::WireCategoryKind;
        assert_eq!(ContextCategories::from_wire(200_000, &[], Some(1)), None);
        let outside = [
            wire_row("mcp_tools_deferred", 5000, WireCategoryKind::Deferred),
            wire_row("reserved", 10, WireCategoryKind::Unknown),
        ];
        assert_eq!(ContextCategories::from_wire(200_000, &outside, None), None);
    }

    #[test]
    fn forgetting_the_session_keeps_the_plan_limits_and_model() {
        let mut usage = UsageState {
            context: Some(ContextUsage {
                used: 1,
                max: 2,
                percent: 50.0,
            }),
            context_categories: ContextCategories::from_wire(
                2,
                &[wire_row(
                    "messages",
                    1,
                    crate::protocol::WireCategoryKind::Used,
                )],
                None,
            ),
            model: Some("m".into()),
            cache: Some(CacheState::from_wire(1, Some("5m"))),
            five_hour: Some(window(1.0)),
            seven_day: Some(window(2.0)),
            scoped: vec![("Fable".into(), window(3.0))],
        };
        assert!(usage.context_categories.is_some());
        usage.forget_session();
        assert_eq!(usage.context, None);
        assert_eq!(usage.context_categories, None);
        assert_eq!(usage.cache, None);
        assert_eq!(usage.model.as_deref(), Some("m"));
        assert_eq!(usage.five_hour, Some(window(1.0)));
        assert_eq!(usage.scoped.len(), 1);
    }
}
