//! Pure decisions the chat panel makes from a `ChatState`, kept here so they are tested
//! without a UI.

use std::collections::BTreeSet;
use std::ops::Range;
use std::path::Path;

use crate::companion::STOPPED_UNEXPECTEDLY;
use crate::prompts::kind_label;
use crate::protocol::{ModelChoice, ProgressState};
use crate::state::{CacheState, ChatState, Connection, Progress, TurnKind};
use chrono::{DateTime, TimeZone};
use tandem_core::breakdown::part_spans;
use tandem_core::chat::{
    ActivityKind, BreakdownItem, Builder, ChangeKind, ChangeSet, Decision, EditAction,
    EditLocation, Guidance, HelpLevel, ItemKind, PermissionMode, Phase, Placement, Plan, StepKind,
    normalize_language,
};

mod composer;
mod rings;
pub use composer::*;
pub use rings::*;
mod jobs;
pub use jobs::*;
mod questions;
pub use questions::*;
mod subagents;
pub use subagents::*;

/// One line of Claude's activity, such as "read src/cli.rs".
pub fn activity_text(kind: ActivityKind, label: &str) -> String {
    match kind {
        ActivityKind::Read => format!("read {label}"),
        ActivityKind::Search => format!("searched {label}"),
        ActivityKind::WebSearch => format!("searched the web: {label}"),
        ActivityKind::WebFetch => format!("fetched {label}"),
        ActivityKind::Command => format!("ran `{label}`"),
        ActivityKind::Edit => format!("edited {label}"),
        ActivityKind::Tool => format!("used {label}"),
    }
}

fn selected_model(state: &ChatState) -> Option<&ModelChoice> {
    state
        .models
        .iter()
        .find(|model| model.value == state.prefs.model)
}

/// The selected model's effort levels; empty hides the effort picker.
pub fn effort_choices(state: &ChatState) -> Vec<String> {
    selected_model(state)
        .map(|model| model.efforts.clone())
        .unwrap_or_default()
}

pub fn model_label(state: &ChatState) -> String {
    selected_model(state).map_or_else(|| "Default".to_owned(), |model| model.name.clone())
}

/// One entry of the Permissions menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PermissionChoice {
    pub mode: PermissionMode,
    pub label: &'static str,
    pub checked: bool,
    /// False while Claude works for a choice that would reopen the session.
    pub enabled: bool,
}

/// The Permissions button and its menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PermissionPicker {
    pub label: String,
    /// Shown in the warning colour: Bypass is on.
    pub warn: bool,
    pub tooltip: &'static str,
    pub choices: [PermissionChoice; 3],
}

/// The Permissions picker for the saved mode. Switching to or from Bypass reopens the
/// session, so while Claude works only the choices on the same side of Bypass are enabled.
pub fn permission_picker(state: &ChatState) -> PermissionPicker {
    let saved = state.prefs.permission_mode;
    let tooltip = match saved {
        PermissionMode::Ask => {
            "Claude asks before it runs a command that Tandem does not allow by itself."
        }
        PermissionMode::Auto => {
            "Claude Code’s safety check lets routine commands run and asks only about risky ones. A command that runs outside a takeover has no snapshot, so Undo cannot reverse what it changes."
        }
        PermissionMode::Bypass => {
            "Nothing asks: every command runs, and Claude may edit project files in any turn. Outside a takeover there is no snapshot, so there is no Keep or Undo for what Claude changes."
        }
    };
    let choices = PermissionMode::ALL.map(|mode| PermissionChoice {
        mode,
        label: match mode {
            PermissionMode::Ask => "Ask · you approve commands",
            PermissionMode::Auto => "Auto · asks only about risky actions",
            PermissionMode::Bypass => "Bypass · never asks, may edit files",
        },
        checked: mode == saved,
        enabled: state.turn.is_none()
            || (mode == PermissionMode::Bypass) == (saved == PermissionMode::Bypass),
    });
    PermissionPicker {
        label: format!("Permissions: {}", saved.label()),
        warn: saved == PermissionMode::Bypass,
        tooltip,
        choices,
    }
}

/// What the panel shows instead of the composer while Claude is not ready.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectionNotice {
    pub title: String,
    pub body: String,
    /// Technical detail, shown smaller under the body.
    pub detail: Option<String>,
    /// A command for the user to run in a terminal.
    pub command: Option<String>,
    /// Whether a Reconnect button is offered.
    pub can_retry: bool,
    pub tone: NoticeTone,
}

/// How the connection card looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticeTone {
    /// Claude is starting: a spinner beside the title.
    Progress,
    /// The user can fix it: the warning colours.
    Warning,
    /// Claude stopped or refused: the error colours.
    Error,
}

/// What the chat shows instead of the composer for `connection`: what happened and the one
/// thing to do about it. `None` once Claude is ready.
pub fn connection_notice(connection: &Connection) -> Option<ConnectionNotice> {
    let notice = |title: &str, body: String, tone: NoticeTone, can_retry: bool| ConnectionNotice {
        title: title.to_owned(),
        body,
        detail: None,
        command: None,
        can_retry,
        tone,
    };
    Some(match connection {
        Connection::Ready { .. } => return None,
        Connection::Starting | Connection::Suspended => {
            notice("Starting Claude…", String::new(), NoticeTone::Progress, false)
        }
        Connection::Unavailable {
            reason,
            hint,
            can_retry,
        } => {
            let body = if hint.is_empty() {
                reason.clone()
            } else {
                format!("{reason} {hint}")
            };
            notice("Claude is unavailable", body, NoticeTone::Warning, *can_retry)
        }
        Connection::SignedOut { hint } => ConnectionNotice {
            command: Some(hint.clone()),
            ..notice(
                "Sign in to Claude",
                "Tandem uses your Claude subscription through Claude Code. Run this command in a terminal, then press Reconnect.".to_owned(),
                NoticeTone::Warning,
                true,
            )
        },
        Connection::Refused { reason } => notice(
            "Claude subscription required",
            format!(
                "{reason} Tandem works only with a Claude subscription and never uses an API key. Sign in to Claude Code with a subscription account, then press Reconnect."
            ),
            NoticeTone::Error,
            true,
        ),
        Connection::Failed { message } => {
            let detail = message
                .strip_prefix(STOPPED_UNEXPECTEDLY)
                .map_or(message.as_str(), str::trim_start);
            ConnectionNotice {
                detail: (!detail.is_empty()).then(|| detail.to_owned()),
                ..notice(
                    "Claude stopped",
                    "Press Reconnect to start Claude again.".to_owned(),
                    NoticeTone::Error,
                    true,
                )
            }
        }
    })
}

/// Whether Claude builds in the active task. Its guided cards and the plan's choices are
/// hidden then; the transcript, its plans and Claude's changes still show.
fn claude_builds(state: &ChatState) -> bool {
    state
        .task
        .as_ref()
        .is_some_and(|task| task.builder == Builder::Claude)
}

/// Whether the plan item `item_id` offers "I'll write it" and "You do it": only the latest
/// plan, while the user builds the task, it is in Plan, and Claude is idle and connected.
pub fn plan_actions_visible(state: &ChatState, item_id: i64) -> bool {
    if claude_builds(state) {
        return false;
    }
    let latest_plan = state
        .items
        .iter()
        .rev()
        .find(|item| matches!(item.kind, ItemKind::Plan { .. }))
        .map(|item| item.id);
    latest_plan == Some(item_id)
        && state
            .task
            .as_ref()
            .is_some_and(|task| task.phase == Phase::Plan)
        && state.turn.is_none()
        && matches!(state.connection, Connection::Ready { .. })
}

/// The card of the step being built, on the chat's Step tab.
#[derive(Clone, Debug, PartialEq)]
pub struct StepCard {
    /// The step's index in the plan; the card shows `index + 1`.
    pub index: usize,
    pub total: usize,
    pub kind: StepKind,
    pub target: String,
    pub summary: String,
    pub language: String,
    pub level: HelpLevel,
    pub guidance: Option<Guidance>,
    /// A Guidance turn for this step is running.
    pub preparing: bool,
    /// Claude is connected and no turn runs.
    pub can_act: bool,
}

/// The active step's card: `Some` in Build while a step is still open and the user builds.
pub fn step_card(state: &ChatState) -> Option<StepCard> {
    if claude_builds(state) {
        return None;
    }
    let task = state
        .task
        .as_ref()
        .filter(|task| task.phase == Phase::Build)?;
    let steps = &task.plan.as_ref()?.steps;
    let index = task.current_step;
    let step = steps.get(index)?;
    Some(StepCard {
        index,
        total: steps.len(),
        kind: step.kind,
        target: step.target.clone(),
        summary: step.summary.clone(),
        language: step.language.clone(),
        level: level_for(state, &step.language),
        guidance: state
            .guidance
            .clone()
            .filter(|guidance| guidance.step == index),
        preparing: matches!(state.turn, Some(TurnKind::Guidance { step, .. }) if step == index),
        can_act: matches!(state.connection, Connection::Ready { .. }) && state.turn.is_none(),
    })
}

/// Whether the "All steps are finished" card shows: Build with every step finished.
pub fn final_card(state: &ChatState) -> bool {
    state.task.as_ref().is_some_and(|task| {
        task.phase == Phase::Build
            && task
                .plan
                .as_ref()
                .is_some_and(|plan| task.current_step >= plan.steps.len())
    })
}

/// The "Task complete" card on the chat's Step tab once the task passed its final check,
/// until the user closes the task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DoneCard {
    pub goal: String,
    /// What the task took, such as "4 steps · 6 files changed".
    pub summary: String,
    /// The project is in a git work tree, so Commit and Commit & push are offered.
    pub git: bool,
    /// Claude is connected and no turn runs: Commit and Commit & push work.
    pub can_act: bool,
    /// No turn runs: Close conversation works, also without Claude.
    pub can_close: bool,
}

/// The Task complete card: `Some` in Done while the task is not closed. `git` says whether
/// the project is in a git work tree.
pub fn done_card(state: &ChatState, git: bool) -> Option<DoneCard> {
    let task = state
        .task
        .as_ref()
        .filter(|task| task.phase == Phase::Done && !task.closed)?;
    let idle = state.turn.is_none();
    Some(DoneCard {
        goal: task
            .plan
            .as_ref()
            .map_or_else(|| task.title.clone(), |plan| plan.goal.clone()),
        summary: task
            .plan
            .as_ref()
            .map(|plan| done_summary(plan, &state.change_sets))
            .unwrap_or_default(),
        git,
        can_act: idle && matches!(state.connection, Connection::Ready { .. }),
        can_close: idle,
    })
}

/// "4 steps · 6 files changed": the plan's steps, and the files its file steps name or
/// Claude's takeovers changed and the user did not undo. Files changed only by a command
/// step are not known, so they are not counted.
fn done_summary(plan: &Plan, change_sets: &[ChangeSet]) -> String {
    let planned = plan
        .steps
        .iter()
        .filter(|step| step.kind != StepKind::RunCommand)
        .map(|step| step.target.as_str());
    let taken_over = change_sets
        .iter()
        .flat_map(|set| &set.files)
        .filter(|file| file.decision != Decision::Undone)
        .map(|file| file.path.as_str());
    let files: BTreeSet<&str> = planned.chain(taken_over).collect();
    let steps = counted(plan.steps.len(), "step", "steps");
    if files.is_empty() {
        steps
    } else {
        format!(
            "{steps} · {} changed",
            counted(files.len(), "file", "files")
        )
    }
}

/// "1 step", "3 steps".
fn counted(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// The card the build shows, from the open step to the finished task. The chat shows it
/// on a tab of its own, and on the Chat tab as a one-line bar.
#[derive(Clone, Debug, PartialEq)]
pub enum BuildCard {
    /// A step of the build is open. Boxed: a step card with its guidance is much larger
    /// than the other cards.
    Step(Box<StepCard>),
    /// Every step is finished and Claude checks the "done when" criteria. `can_act` when
    /// Claude is connected and no turn runs.
    Final { can_act: bool },
    /// The task passed its final check and is not closed yet.
    Done(DoneCard),
}

/// The task's build card, if it has one: the open step, else the final check once every
/// step is finished, else the Task complete card. None while Claude builds. `git` says
/// whether the project is in a git work tree.
pub fn build_card(state: &ChatState, git: bool) -> Option<BuildCard> {
    if claude_builds(state) {
        return None;
    }
    if let Some(card) = step_card(state) {
        return Some(BuildCard::Step(Box::new(card)));
    }
    if final_card(state) {
        return Some(BuildCard::Final {
            can_act: matches!(state.connection, Connection::Ready { .. }) && state.turn.is_none(),
        });
    }
    done_card(state, git).map(BuildCard::Done)
}

/// The step card's title, such as "Step 2 of 4 · Edit src/main.rs".
pub fn step_title(card: &StepCard) -> String {
    format!(
        "Step {} of {} · {} {}",
        card.index + 1,
        card.total,
        kind_label(card.kind),
        card.target
    )
}

/// The name of the tab that shows `card`: "Step 2 of 4", "Final check" or "Task complete".
pub fn card_tab_label(card: &BuildCard) -> String {
    match card {
        BuildCard::Step(step) => format!("Step {} of {}", step.index + 1, step.total),
        BuildCard::Final { .. } => "Final check".to_owned(),
        BuildCard::Done(_) => "Task complete".to_owned(),
    }
}

/// The build card summed up in one line on the Chat tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardBar {
    /// The card's title; the Task complete card adds what the task took.
    pub title: String,
    /// The name of the tab that shows the card.
    pub tab: String,
    /// The label of the card's main button, which asks Claude to check the work. The Task
    /// complete card has none.
    pub check: Option<&'static str>,
    /// Claude is connected and no turn runs, so the button works. False without a button.
    pub can_act: bool,
}

/// The one-line bar for `card`.
pub fn card_bar(card: &BuildCard) -> CardBar {
    let tab = card_tab_label(card);
    match card {
        BuildCard::Step(step) => CardBar {
            title: step_title(step),
            tab,
            check: Some("Check my work"),
            can_act: step.can_act,
        },
        BuildCard::Final { can_act } => CardBar {
            title: "All steps are finished".to_owned(),
            tab,
            check: Some("Check again"),
            can_act: *can_act,
        },
        BuildCard::Done(done) => CardBar {
            title: if done.summary.is_empty() {
                "Task complete".to_owned()
            } else {
                format!("Task complete · {}", done.summary)
            },
            tab,
            check: None,
            can_act: false,
        },
    }
}

/// What one state change says about the chat's tabs; the workspace's `tab_memory_after`
/// turns it into the tab to show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChatTabFacts {
    /// The step whose guidance the step card shows; `None` without a step card or guidance.
    pub guided: Option<usize>,
    /// The step Claude prepares guidance for in the running Guidance turn.
    pub preparing: Option<usize>,
    /// Claude answers in the transcript: a turn other than a Guidance turn runs, or a
    /// takeover is being prepared.
    pub answering: bool,
    /// The Permission item Claude waits on, by id.
    pub permission: Option<i64>,
    /// A takeover's changed files wait for Keep or Undo in the transcript.
    pub reviewing: bool,
}

/// The facts about the chat's tabs in `state`.
pub fn chat_tab_facts(state: &ChatState) -> ChatTabFacts {
    let card = step_card(state);
    ChatTabFacts {
        guided: card
            .as_ref()
            .filter(|card| card.guidance.is_some())
            .map(|card| card.index),
        preparing: card
            .as_ref()
            .filter(|card| card.preparing)
            .map(|card| card.index),
        answering: state.preparing_takeover
            || state
                .turn
                .as_ref()
                .is_some_and(|turn| !matches!(turn, TurnKind::Guidance { .. })),
        permission: state.pending_permission,
        reviewing: state.change_sets.iter().any(|set| {
            set.files
                .iter()
                .any(|file| file.decision == Decision::Undecided)
        }),
    }
}

/// Whether Claude is editing files: a takeover turn runs or its snapshot is being taken.
pub fn takeover_running(state: &ChatState) -> bool {
    state.preparing_takeover || matches!(state.turn, Some(TurnKind::Takeover { .. }))
}

/// One file of a takeover's changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangeRow {
    pub path: String,
    pub kind: ChangeKind,
    pub decision: Decision,
    /// Undo can restore the earlier version.
    pub undoable: bool,
}

/// The card for a `Changes` item: what one takeover changed, with Keep and Undo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangesCard {
    pub id: String,
    pub rows: Vec<ChangeRow>,
    /// The files still waiting for Keep or Undo.
    pub undecided: usize,
    /// No turn runs and no takeover is being prepared; the connection does not matter.
    pub can_act: bool,
}

/// The card for the active task's change set `change_set`, if it has one by that id.
pub fn changes_card(state: &ChatState, change_set: &str) -> Option<ChangesCard> {
    let set = state.change_sets.iter().find(|set| set.id == change_set)?;
    let rows: Vec<ChangeRow> = set
        .files
        .iter()
        .map(|file| ChangeRow {
            path: file.path.clone(),
            kind: file.kind,
            decision: file.decision,
            undoable: file.undoable,
        })
        .collect();
    Some(ChangesCard {
        id: set.id.clone(),
        undecided: rows
            .iter()
            .filter(|row| row.decision == Decision::Undecided)
            .count(),
        rows,
        can_act: state.turn.is_none() && !state.preparing_takeover,
    })
}

/// The saved help level for `language`, Beginner when none was chosen.
pub fn level_for(state: &ChatState, language: &str) -> HelpLevel {
    state.prefs.help_level(&normalize_language(language))
}

/// The syntax grammar for a language name or a fence tag such as "rs", "TypeScript" or
/// "rust,ignore"; `None` shows the code plain.
pub fn grammar_for_language(name: &str) -> Option<&'static str> {
    let tag = name
        .trim()
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | '{' | ':'))
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    Some(match tag.as_str() {
        "rust" | "rs" => "rust",
        "go" | "golang" => "go",
        "typescript" | "ts" | "mts" | "cts" => "typescript",
        "tsx" | "typescriptreact" => "tsx",
        "javascript" | "js" | "jsx" | "mjs" | "cjs" | "node" | "javascriptreact" => "javascript",
        "python" | "py" | "pyi" | "python3" => "python",
        "java" => "java",
        "swift" => "swift",
        // Vue single-file components use the HTML grammar, which colours <script> as
        // JavaScript and <style> as CSS.
        "html" | "htm" | "vue" => "html",
        "css" | "scss" | "less" => "css",
        "svelte" => "svelte",
        "shell" | "bash" | "sh" | "zsh" | "console" | "shellscript" | "terminal" => "bash",
        "json" | "jsonc" => "json",
        "toml" => "toml",
        "markdown" | "md" => "markdown",
        "diff" | "patch" => "diff",
        _ => return None,
    })
}

/// The grammar for a file, from its extension.
pub fn grammar_for_path(path: &str) -> Option<&'static str> {
    grammar_for_language(Path::new(path).extension()?.to_str()?)
}

/// Fence tags Claude uses that the toolkit does not resolve by itself, as (tag, grammar).
pub const FENCE_ALIASES: [(&str, &str); 20] = [
    ("golang", "go"),
    ("mts", "typescript"),
    ("cts", "typescript"),
    ("jsx", "javascript"),
    ("mjs", "javascript"),
    ("cjs", "javascript"),
    ("node", "javascript"),
    ("pyi", "python"),
    ("python3", "python"),
    ("shell", "bash"),
    ("zsh", "bash"),
    ("console", "bash"),
    ("shellscript", "bash"),
    ("terminal", "bash"),
    ("patch", "diff"),
    ("htm", "html"),
    ("vue", "html"),
    ("less", "css"),
    ("typescriptreact", "tsx"),
    ("javascriptreact", "javascript"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BlockKind {
    Code,
    Pseudocode,
    Command,
}

/// A breakdown part that occurs in a block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockPart {
    pub part: String,
    pub explanation: String,
    /// Byte ranges of the block's `text`.
    pub spans: Vec<Range<usize>>,
}

/// One code block of the step card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepBlock {
    pub kind: BlockKind,
    /// What the card shows: Claude's text with `\r\n` as `\n` and each tab as four spaces.
    pub text: String,
    /// What Copy puts on the clipboard: Claude's text unchanged.
    pub copy: String,
    pub grammar: Option<&'static str>,
    /// Underline the explained parts: true above the beginner level, where few parts are.
    pub mark_parts: bool,
    /// The breakdown parts found in `text`, in breakdown order.
    pub parts: Vec<BlockPart>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StepBlocks {
    /// Code, pseudocode, command: the ones the guidance has, in that order.
    pub blocks: Vec<StepBlock>,
    /// Breakdown entries whose part is in no block.
    pub unmatched: Vec<BreakdownItem>,
}

/// The code blocks of `guidance` for a step in `language`, with each breakdown part
/// mapped to where it occurs.
pub fn step_blocks(guidance: &Guidance, language: &str) -> StepBlocks {
    let shown = |text: &str| text.replace("\r\n", "\n").replace('\t', "    ");
    let parts: Vec<String> = guidance
        .breakdown
        .iter()
        .map(|item| shown(&item.part))
        .collect();
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    let fields = [
        (BlockKind::Code, &guidance.code),
        (BlockKind::Pseudocode, &guidance.pseudocode),
        (BlockKind::Command, &guidance.command),
    ];
    let mut matched = vec![false; guidance.breakdown.len()];
    let mut blocks = Vec::new();
    for (kind, field) in fields {
        let Some(field) = field.as_ref().filter(|field| !field.trim().is_empty()) else {
            continue;
        };
        let text = shown(field);
        let spans = part_spans(&text, &parts);
        let mut block_parts = Vec::new();
        for ((item, spans), matched) in guidance.breakdown.iter().zip(spans).zip(&mut matched) {
            if spans.is_empty() {
                continue;
            }
            *matched = true;
            block_parts.push(BlockPart {
                part: item.part.trim().to_owned(),
                explanation: item.explanation.trim().to_owned(),
                spans,
            });
        }
        let grammar = match kind {
            BlockKind::Code => guidance
                .path
                .as_deref()
                .and_then(grammar_for_path)
                .or_else(|| grammar_for_language(language)),
            BlockKind::Pseudocode => None,
            BlockKind::Command => Some("bash"),
        };
        blocks.push(StepBlock {
            kind,
            text,
            copy: field.clone(),
            grammar,
            mark_parts: guidance.level != HelpLevel::Beginner,
            parts: block_parts,
        });
    }
    let unmatched = guidance
        .breakdown
        .iter()
        .zip(matched)
        .filter(|(_, matched)| !matched)
        .map(|(item, _)| item.clone())
        .collect();
    StepBlocks { blocks, unmatched }
}

/// `text` as a Markdown code span.
fn code_span(text: &str) -> String {
    if text.contains('`') {
        format!("`` {text} ``")
    } else {
        format!("`{text}`")
    }
}

/// The step card's "Where:" text: for a beginner edit, the line the change goes next
/// to; otherwise the words Claude gave. `None` shows no line.
pub fn where_line(guidance: &Guidance) -> Option<String> {
    if guidance.level == HelpLevel::Beginner
        && let Some(location) = &guidance.location
    {
        let anchor = code_span(location.anchor.trim());
        let count = location.last_line() - location.line + 1;
        return Some(match (location.action, location.placement, count) {
            (EditAction::Insert, Placement::After, _) => format!("Insert after {anchor}"),
            (EditAction::Insert, Placement::Before, _) => format!("Insert before {anchor}"),
            (EditAction::Update, _, 1) => format!("Replace the line {anchor}"),
            (EditAction::Update, _, count) => {
                format!("Replace the {count} lines starting at {anchor}")
            }
            (EditAction::Remove, _, 1) => format!("Remove the line {anchor}"),
            (EditAction::Remove, _, count) => {
                format!("Remove the {count} lines starting at {anchor}")
            }
        });
    }
    guidance
        .where_
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

/// Where "Open file" leaves the cursor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpenJump {
    /// Open the file and leave the cursor where it is.
    None,
    Location(EditLocation),
    /// Guidance stored before locations existed: the first line that contains this text.
    LegacyAnchor(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenTarget {
    /// Project-relative path of the step's file.
    pub path: String,
    pub jump: OpenJump,
}

/// What "Open file" opens for the card; `None` for a command step.
pub fn open_target(card: &StepCard) -> Option<OpenTarget> {
    if card.kind == StepKind::RunCommand {
        return None;
    }
    let guidance = card.guidance.as_ref();
    let path = guidance
        .and_then(|guidance| guidance.path.clone())
        .unwrap_or_else(|| card.target.clone());
    let jump = match guidance.filter(|guidance| guidance.level == HelpLevel::Beginner) {
        Some(Guidance {
            location: Some(location),
            ..
        }) => OpenJump::Location(location.clone()),
        Some(Guidance {
            anchor: Some(anchor),
            ..
        }) if !anchor.trim().is_empty() => OpenJump::LegacyAnchor(anchor.clone()),
        _ => OpenJump::None,
    };
    Some(OpenTarget { path, jump })
}

/// The index in `parts` of the part under byte `index`: the shortest span wins, then the
/// earlier part.
pub fn part_at(parts: &[BlockPart], index: usize) -> Option<usize> {
    let spans: Vec<Vec<Range<usize>>> = parts.iter().map(|part| part.spans.clone()).collect();
    tandem_core::breakdown::part_at(&spans, index)
}

/// `text` without its backtick pairs, and the byte ranges (of the returned text) that
/// were between a pair.
pub fn inline_code(text: &str) -> (String, Vec<Range<usize>>) {
    let mut shown = String::with_capacity(text.len());
    let mut code = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('`') {
        let Some(length) = rest[open + 1..].find('`') else {
            break;
        };
        shown.push_str(&rest[..open]);
        let start = shown.len();
        shown.push_str(&rest[open + 1..open + 1 + length]);
        if shown.len() > start {
            code.push(start..shown.len());
        }
        rest = &rest[open + length + 2..];
    }
    shown.push_str(rest);
    (shown, code)
}

/// A part as the title of its explanation: its first line that is not blank, cut to 60
/// characters, with "…" when something was left out.
pub fn part_label(part: &str) -> String {
    const MAX: usize = 60;
    let mut lines = part.lines().map(str::trim).filter(|line| !line.is_empty());
    let first = lines.next().unwrap_or_default();
    let more = lines.next().is_some();
    match first.char_indices().nth(MAX) {
        Some((end, _)) => format!("{}…", &first[..end]),
        None if more => format!("{first}…"),
        None => first.to_owned(),
    }
}

/// Model text ready for the Markdown renderer, with every image turned into text so that
/// nothing remote is ever loaded. `![alt](url)` becomes `alt (url)`, any other `![` becomes
/// `!\[`, and the `<` of an `<img` or `<image` tag becomes `&lt;`. This applies everywhere,
/// code included: no `![` and no HTML image tag is left for the renderer to find.
pub fn display_markdown(text: &str) -> String {
    let mut shown = String::with_capacity(text.len());
    rewrite_inline_images(text, &mut shown);
    // The rewrite can join a "!" to a "[" that follows it, so escaping comes after it.
    disarm_image_tags(&shown.replace("![", "!\\["))
}

fn rewrite_inline_images(text: &str, shown: &mut String) {
    let mut rest = text;
    while let Some(position) = rest.find("![") {
        shown.push_str(&rest[..position]);
        rest = &rest[position..];
        match inline_image(&rest[2..]) {
            Some((alt, url, used)) => {
                if alt.is_empty() {
                    shown.push_str(url);
                } else {
                    // The alt text may hold another image.
                    rewrite_inline_images(alt, shown);
                    shown.push_str(" (");
                    shown.push_str(url);
                    shown.push(')');
                }
                rest = &rest[2 + used..];
            }
            None => {
                shown.push('!');
                rest = &rest[1..];
            }
        }
    }
    shown.push_str(rest);
}

/// Turns the `<` of every `<img` and `<image` (any case) into `&lt;`, so the renderer shows
/// the tag as text. HTML parsers treat `<image` as `<img`.
fn disarm_image_tags(text: &str) -> String {
    let mut shown = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(position) = rest.find('<') {
        shown.push_str(&rest[..position]);
        rest = &rest[position + 1..];
        let names_an_image = ["img", "image"].into_iter().any(|name| {
            rest.get(..name.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(name))
        });
        shown.push_str(if names_an_image { "&lt;" } else { "<" });
    }
    shown.push_str(rest);
    shown
}

/// Parses `alt](url)` (the part after `![`), allowing balanced brackets in the alt text.
/// Returns the alt text, the destination and the number of bytes used.
fn inline_image(text: &str) -> Option<(&str, &str, usize)> {
    let mut depth = 0usize;
    let mut alt_end = None;
    for (index, character) in text.char_indices() {
        match character {
            '[' => depth += 1,
            ']' if depth == 0 => {
                alt_end = Some(index);
                break;
            }
            ']' => depth -= 1,
            _ => {}
        }
    }
    let alt_end = alt_end?;
    let after = text[alt_end + 1..].strip_prefix('(')?;
    let url_length = after.find(')')?;
    Some((
        &text[..alt_end],
        &after[..url_length],
        alt_end + 2 + url_length + 1,
    ))
}

/// The prompt cache as the usage ring shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CacheView {
    /// The cached prefix is still inside its TTL: it goes cold in `left_s` seconds, at
    /// `expires_at_ms`, with `pct_elapsed` of its `ttl_secs` gone.
    Warm {
        left_s: u64,
        expires_at_ms: i64,
        pct_elapsed: u8,
        ttl_secs: u32,
    },
    /// The TTL passed, or the last response reported no cache tokens.
    Cold,
    /// No response has reported cache tokens yet.
    Unknown,
}

/// Claude Code's prompt cache rule: the prefix is warm until the TTL the last response
/// wrote has passed since that response's request. The countdown and the share elapsed
/// are worked out as Claude Code's status line input and the user's status line do: the
/// expiry is rounded up to a whole second and the seconds left are rounded down.
pub fn cache_status(cache: Option<&CacheState>, now_ms: i64) -> CacheView {
    let Some(cache) = cache else {
        return CacheView::Unknown;
    };
    let Some(ttl_secs) = cache.ttl_secs else {
        return CacheView::Cold;
    };
    let ttl_ms = i64::from(ttl_secs) * 1000;
    let expires_at_ms = cache.at_ms.saturating_add(ttl_ms);
    if now_ms.saturating_sub(cache.at_ms) >= ttl_ms {
        return CacheView::Cold;
    }
    let left_s = (up_to_second(expires_at_ms) - now_ms)
        .div_euclid(1000)
        .max(0)
        .unsigned_abs();
    CacheView::Warm {
        left_s,
        expires_at_ms,
        pct_elapsed: pct_elapsed(left_s, ttl_secs),
        ttl_secs,
    }
}

/// Epoch milliseconds `ms` rounded up to a whole second.
fn up_to_second(ms: i64) -> i64 {
    (ms.div_euclid(1000) + i64::from(ms.rem_euclid(1000) > 0)) * 1000
}

/// The share of a `ttl_secs` TTL gone with `left_s` seconds of it left, in whole percent.
fn pct_elapsed(left_s: u64, ttl_secs: u32) -> u8 {
    // Seconds left of a TTL that fits in a u32 are well inside f64's exact range.
    let elapsed = 100.0 - left_s as f64 * 100.0 / f64::from(ttl_secs);
    elapsed.round().clamp(0.0, 100.0) as u8
}

/// How close a usage figure is to its limit, for the ring's colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimitLevel {
    Ok,
    /// 50 % or more.
    Warn,
    /// 80 % or more.
    Crit,
}

/// The status line's thresholds: yellow at 50 % used, red at 80 %, on the rounded value.
pub fn limit_color_level(pct: f64) -> LimitLevel {
    let rounded = if pct.is_nan() { 0.0 } else { pct.round() };
    if rounded >= 80.0 {
        LimitLevel::Crit
    } else if rounded >= 50.0 {
        LimitLevel::Warn
    } else {
        LimitLevel::Ok
    }
}

/// `whole` tenths of a unit as the status line prints them: "84.2", or "200" when there
/// are no tenths.
fn tenths(whole: u64, unit: &str) -> String {
    match whole % 10 {
        0 => format!("{}{unit}", whole / 10),
        tenth => format!("{}.{tenth}{unit}", whole / 10),
    }
}

/// A token count as the status line prints it: "999", "84.2k", "200k", "1M", "1.1M".
pub fn format_tokens(count: u64) -> String {
    if count >= 1_000_000 {
        tenths(count.saturating_add(50_000) / 100_000, "M")
    } else if count >= 1000 {
        tenths((count + 50) / 100, "k")
    } else {
        count.to_string()
    }
}

/// Time left as the status line prints it: "4h 05m 06s", or "3d 04h 05m 06s" with `days`.
/// Negative times count as zero.
pub fn format_countdown(secs: i64, days: bool) -> String {
    let secs = secs.max(0);
    let (minutes, seconds) = ((secs % 3600) / 60, secs % 60);
    if days {
        format!(
            "{}d {:02}h {minutes:02}m {seconds:02}s",
            secs / 86_400,
            (secs % 86_400) / 3600
        )
    } else {
        format!("{}h {minutes:02}m {seconds:02}s", secs / 3600)
    }
}

/// How much of a clock time to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClockStyle {
    /// "2:41:07 PM"
    Seconds,
    /// "3:40 PM"
    Minutes,
    /// "Mon 9:00 AM"
    Weekday,
}

/// An epoch time in milliseconds as a local clock time.
pub fn format_clock(ms: i64, style: ClockStyle) -> String {
    format_clock_in(ms, style, &chrono::Local)
}

/// `format_clock` in time zone `zone`; empty for a time out of range.
pub fn format_clock_in<Z: TimeZone>(ms: i64, style: ClockStyle, zone: &Z) -> String
where
    Z::Offset: std::fmt::Display,
{
    let Some(time) = DateTime::from_timestamp_millis(ms) else {
        return String::new();
    };
    let pattern = match style {
        ClockStyle::Seconds => "%-I:%M:%S %p",
        ClockStyle::Minutes => "%-I:%M %p",
        ClockStyle::Weekday => "%a %-I:%M %p",
    };
    time.with_timezone(zone).format(pattern).to_string()
}

/// A tool's name as the chat shows it: an MCP tool (`mcp__<server>__<tool>`) as
/// "<tool> (<server>)", any other name as it is.
pub fn tool_display_name(tool: &str) -> String {
    match tool
        .strip_prefix("mcp__")
        .and_then(|rest| rest.split_once("__"))
    {
        Some((server, name)) if !server.is_empty() && !name.is_empty() => {
            format!("{name} ({server})")
        }
        _ => tool.to_owned(),
    }
}

/// What the working row says Claude is doing.
pub fn progress_label(progress: Option<&Progress>) -> String {
    let Some(progress) = progress else {
        return "Working…".into();
    };
    match (progress.state, progress.tool.as_deref()) {
        (ProgressState::Thinking, _) => "Thinking…".into(),
        (ProgressState::Responding, _) => "Writing…".into(),
        (ProgressState::Compacting, _) => "Compacting…".into(),
        (ProgressState::Tool, Some(tool)) if !tool.is_empty() => {
            format!("Running {}…", tool_display_name(tool))
        }
        (ProgressState::Tool | ProgressState::Working, _) => "Working…".into(),
    }
}

/// How long a turn has run: "12s", "1m 05s", "1h 02m 03s". Negative times count as zero.
pub fn format_elapsed(ms: i64) -> String {
    let secs = ms.max(0) / 1000;
    let (hours, minutes, seconds) = (secs / 3600, (secs % 3600) / 60, secs % 60);
    if hours > 0 {
        format!("{hours}h {minutes:02}m {seconds:02}s")
    } else if minutes > 0 {
        format!("{minutes}m {seconds:02}s")
    } else {
        format!("{seconds}s")
    }
}

/// The row at the bottom of the chat while Claude works.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkingRow {
    pub label: String,
    /// How long the turn has run, when it runs and its start is known.
    pub elapsed: Option<String>,
    /// The tool the label names while Claude calls one, by its full name (such as `Bash`
    /// or `mcp__brain__brain_search`).
    pub tool: Option<String>,
}

/// The tool Claude is calling, when `progress` names one: the tool `progress_label`
/// shows as `Running <tool>…`.
fn running_tool(progress: Option<&Progress>) -> Option<String> {
    progress
        .filter(|progress| progress.state == ProgressState::Tool)
        .and_then(|progress| progress.tool.clone())
        .filter(|tool| !tool.is_empty())
}

/// The working row at `now_ms`: what Claude is doing and for how long while a turn runs,
/// "Preparing takeover…" while a takeover gets ready, and nothing otherwise.
pub fn working_row(state: &ChatState, now_ms: i64) -> Option<WorkingRow> {
    if turn_runs(state) {
        Some(WorkingRow {
            label: progress_label(state.progress.as_ref()),
            elapsed: turn_started_ms(state).map(|started| format_elapsed(now_ms - started)),
            tool: running_tool(state.progress.as_ref()),
        })
    } else if state.preparing_takeover {
        Some(WorkingRow {
            label: "Preparing takeover…".into(),
            elapsed: None,
            tool: None,
        })
    } else {
        None
    }
}

#[cfg(test)]
// A part found once has a list of one span, so `vec![4..16]` is the intended value.
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use super::*;
    use crate::state::{CacheState, TurnKind};
    use tandem_core::chat::{
        Builder, ChangeSet, ChangeSetStatus, ChatItem, ChatTask, FileChange, ItemKind, Plan,
        PlanStep, TakeoverScope,
    };

    fn ready() -> Connection {
        Connection::Ready {
            subscription: "Claude Ultra".into(),
            claude_code: "2.1.325".into(),
        }
    }

    fn model(value: &str, name: &str, efforts: &[&str]) -> ModelChoice {
        ModelChoice {
            value: value.into(),
            name: name.into(),
            description: String::new(),
            efforts: efforts.iter().map(|effort| effort.to_string()).collect(),
        }
    }

    fn state() -> ChatState {
        let mut state = ChatState::starting();
        state.connection = ready();
        state.models = vec![
            model("default", "Default (recommended)", &["low", "high"]),
            model("opus", "Opus", &["low", "high", "max"]),
            model("haiku", "Haiku", &[]),
        ];
        state
    }

    fn plan() -> Plan {
        Plan {
            goal: "g".into(),
            done_when: vec!["d".into()],
            steps: vec![PlanStep {
                kind: StepKind::EditFile,
                target: "src/a.rs".into(),
                summary: "s".into(),
                language: "rust".into(),
            }],
        }
    }

    fn item(id: i64, kind: ItemKind) -> ChatItem {
        ChatItem {
            id,
            created_at_ms: id,
            kind,
        }
    }

    #[test]
    fn activity_text_describes_each_kind() {
        let cases = [
            (ActivityKind::Read, "read src/cli.rs"),
            (ActivityKind::Search, "searched src/cli.rs"),
            (ActivityKind::WebSearch, "searched the web: src/cli.rs"),
            (ActivityKind::WebFetch, "fetched src/cli.rs"),
            (ActivityKind::Command, "ran `src/cli.rs`"),
            (ActivityKind::Edit, "edited src/cli.rs"),
            (ActivityKind::Tool, "used src/cli.rs"),
        ];
        for (kind, text) in cases {
            assert_eq!(activity_text(kind, "src/cli.rs"), text);
        }
    }

    #[test]
    fn effort_choices_are_the_selected_models_efforts() {
        let mut state = state();
        assert_eq!(effort_choices(&state), ["low", "high"]);
        state.prefs.model = "opus".into();
        assert_eq!(effort_choices(&state), ["low", "high", "max"]);
        state.prefs.model = "haiku".into();
        assert!(effort_choices(&state).is_empty());
        state.prefs.model = "gone".into();
        assert!(effort_choices(&state).is_empty());
    }

    #[test]
    fn model_label_names_the_selected_model_or_default() {
        let mut state = state();
        assert_eq!(model_label(&state), "Default (recommended)");
        state.prefs.model = "opus".into();
        assert_eq!(model_label(&state), "Opus");
        state.models.clear();
        assert_eq!(model_label(&state), "Default");
    }

    fn picker_for(mode: PermissionMode) -> PermissionPicker {
        let mut state = state();
        state.prefs.permission_mode = mode;
        permission_picker(&state)
    }

    #[test]
    fn the_permission_picker_names_the_saved_mode() {
        let labels = [
            (PermissionMode::Ask, "Permissions: Ask"),
            (PermissionMode::Auto, "Permissions: Auto"),
            (PermissionMode::Bypass, "Permissions: Bypass"),
        ];
        for (mode, label) in labels {
            let picker = picker_for(mode);
            assert_eq!(picker.label, label);
            let checked: Vec<PermissionMode> = picker
                .choices
                .iter()
                .filter(|choice| choice.checked)
                .map(|choice| choice.mode)
                .collect();
            assert_eq!(checked, [mode]);
            assert_eq!(
                picker.choices.map(|choice| (choice.mode, choice.label)),
                [
                    (PermissionMode::Ask, "Ask · you approve commands"),
                    (PermissionMode::Auto, "Auto · asks only about risky actions"),
                    (
                        PermissionMode::Bypass,
                        "Bypass · never asks, may edit files"
                    ),
                ]
            );
        }
    }

    #[test]
    fn only_bypass_is_shown_as_a_warning() {
        assert!(!picker_for(PermissionMode::Ask).warn);
        assert!(!picker_for(PermissionMode::Auto).warn);
        assert!(picker_for(PermissionMode::Bypass).warn);
    }

    #[test]
    fn the_auto_and_bypass_tooltips_say_what_undo_cannot_reverse() {
        assert_eq!(
            picker_for(PermissionMode::Ask).tooltip,
            "Claude asks before it runs a command that Tandem does not allow by itself."
        );
        let auto = picker_for(PermissionMode::Auto).tooltip;
        assert!(auto.contains("has no snapshot, so Undo cannot reverse"));
        let bypass = picker_for(PermissionMode::Bypass).tooltip;
        assert!(bypass.contains("may edit project files in any turn"));
        assert!(bypass.contains("no Keep or Undo"));
    }

    #[test]
    fn bypass_cannot_be_switched_while_claude_works() {
        let enabled = |state: &ChatState| {
            permission_picker(state)
                .choices
                .map(|choice| choice.enabled)
        };
        let mut state = state();
        for mode in PermissionMode::ALL {
            state.prefs.permission_mode = mode;
            assert_eq!(enabled(&state), [true, true, true], "{mode:?} while idle");
        }

        state.turn = Some(TurnKind::Chat);
        state.prefs.permission_mode = PermissionMode::Ask;
        assert_eq!(enabled(&state), [true, true, false]);
        state.prefs.permission_mode = PermissionMode::Auto;
        assert_eq!(enabled(&state), [true, true, false]);
        state.prefs.permission_mode = PermissionMode::Bypass;
        assert_eq!(enabled(&state), [false, false, true]);
    }

    #[test]
    fn connection_notice_explains_every_state_but_ready() {
        assert_eq!(connection_notice(&ready()), None);

        let starting = connection_notice(&Connection::Starting).unwrap();
        assert_eq!(starting.title, "Starting Claude…");
        assert_eq!(starting.body, "");
        assert_eq!(starting.detail, None);
        assert!(!starting.can_retry);
        assert_eq!(starting.tone, NoticeTone::Progress);
        assert_eq!(connection_notice(&Connection::Suspended), Some(starting));

        let offline = connection_notice(&Connection::Unavailable {
            reason: "Claude is switched off for this run.".into(),
            hint: "Unset TANDEM_CLAUDE_OFFLINE and restart Tandem.".into(),
            can_retry: false,
        })
        .unwrap();
        assert_eq!(offline.title, "Claude is unavailable");
        assert_eq!(
            offline.body,
            "Claude is switched off for this run. Unset TANDEM_CLAUDE_OFFLINE and restart Tandem."
        );
        assert_eq!(offline.detail, None);
        assert_eq!(offline.command, None);
        assert!(!offline.can_retry);
        assert_eq!(offline.tone, NoticeTone::Warning);
        let no_hint = connection_notice(&Connection::Unavailable {
            reason: "Tandem needs Node.js 20 or newer and didn’t find it.".into(),
            hint: String::new(),
            can_retry: true,
        })
        .unwrap();
        assert_eq!(
            no_hint.body,
            "Tandem needs Node.js 20 or newer and didn’t find it."
        );
        assert!(no_hint.can_retry);
        assert_eq!(no_hint.tone, NoticeTone::Warning);

        let signed_out = connection_notice(&Connection::SignedOut {
            hint: "claude auth login".into(),
        })
        .unwrap();
        assert_eq!(signed_out.title, "Sign in to Claude");
        assert_eq!(
            signed_out.body,
            "Tandem uses your Claude subscription through Claude Code. Run this command in a terminal, then press Reconnect."
        );
        assert_eq!(signed_out.command.as_deref(), Some("claude auth login"));
        assert_eq!(signed_out.detail, None);
        assert!(signed_out.can_retry);
        assert_eq!(signed_out.tone, NoticeTone::Warning);

        let refused = connection_notice(&Connection::Refused {
            reason: "Claude Code would bill an API key (ANTHROPIC_API_KEY) instead of your subscription.".into(),
        })
        .unwrap();
        assert_eq!(refused.title, "Claude subscription required");
        assert_eq!(
            refused.body,
            "Claude Code would bill an API key (ANTHROPIC_API_KEY) instead of your subscription. Tandem works only with a Claude subscription and never uses an API key. Sign in to Claude Code with a subscription account, then press Reconnect."
        );
        assert_eq!(refused.detail, None);
        assert!(refused.can_retry);
        assert_eq!(refused.tone, NoticeTone::Error);

        let failed = connection_notice(&Connection::Failed {
            message: "Claude stopped unexpectedly. The Claude helper stopped.".into(),
        })
        .unwrap();
        assert_eq!(failed.title, "Claude stopped");
        assert_eq!(failed.body, "Press Reconnect to start Claude again.");
        assert_eq!(failed.detail.as_deref(), Some("The Claude helper stopped."));
        assert!(failed.can_retry);
        assert_eq!(failed.tone, NoticeTone::Error);
        let no_detail = connection_notice(&Connection::Failed {
            message: "Claude stopped unexpectedly.".into(),
        })
        .unwrap();
        assert_eq!(no_detail.body, "Press Reconnect to start Claude again.");
        assert_eq!(no_detail.detail, None);
        let spawn_failed = connection_notice(&Connection::Failed {
            message: "No such file or directory (os error 2)".into(),
        })
        .unwrap();
        assert_eq!(
            spawn_failed.detail.as_deref(),
            Some("No such file or directory (os error 2)")
        );
    }

    #[test]
    fn plan_actions_show_only_on_the_last_plan_while_idle_and_ready() {
        let mut state = state();
        let mut task = ChatTask::new("/project");
        task.phase = Phase::Plan;
        state.task = Some(task);
        state.items = vec![
            item(1, ItemKind::Plan { plan: plan() }),
            item(2, ItemKind::Assistant { text: "a".into() }),
            item(3, ItemKind::Plan { plan: plan() }),
            item(4, ItemKind::Assistant { text: "b".into() }),
        ];
        assert!(plan_actions_visible(&state, 3));
        assert!(!plan_actions_visible(&state, 1));
        assert!(!plan_actions_visible(&state, 4));

        state.turn = Some(TurnKind::Chat);
        assert!(!plan_actions_visible(&state, 3));
        state.turn = None;
        state.connection = Connection::Starting;
        assert!(!plan_actions_visible(&state, 3));
        state.connection = ready();
        state.task.as_mut().unwrap().phase = Phase::Build;
        assert!(!plan_actions_visible(&state, 3));
        state.task = None;
        assert!(!plan_actions_visible(&state, 3));
    }

    fn guided_state(current_step: usize) -> ChatState {
        let mut state = state();
        let mut task = ChatTask::new("/project");
        task.phase = Phase::Build;
        task.current_step = current_step;
        task.plan = Some(Plan {
            goal: "g".into(),
            done_when: vec!["d".into()],
            steps: vec![
                PlanStep {
                    kind: StepKind::EditFile,
                    target: "src/a.rs".into(),
                    summary: "Edit a".into(),
                    language: "rust".into(),
                },
                PlanStep {
                    kind: StepKind::RunCommand,
                    target: "go test ./...".into(),
                    summary: "Run the tests".into(),
                    language: "go".into(),
                },
            ],
        });
        state.task = Some(task);
        state
    }

    fn guidance(step: usize) -> Guidance {
        Guidance {
            step,
            level: HelpLevel::Expert,
            summary: "Add a field.".into(),
            why: "Because.".into(),
            code: None,
            pseudocode: None,
            command: None,
            breakdown: Vec::new(),
            path: Some("src/a.rs".into()),
            anchor: None,
            where_: None,
            location: None,
        }
    }

    #[test]
    fn step_card_shows_the_open_step_with_its_level_and_guidance() {
        let mut state = guided_state(0);
        state
            .prefs
            .help_levels
            .insert("rust".into(), HelpLevel::Expert);
        state.guidance = Some(guidance(0));
        assert_eq!(
            step_card(&state),
            Some(StepCard {
                index: 0,
                total: 2,
                kind: StepKind::EditFile,
                target: "src/a.rs".into(),
                summary: "Edit a".into(),
                language: "rust".into(),
                level: HelpLevel::Expert,
                guidance: Some(guidance(0)),
                preparing: false,
                can_act: true,
            })
        );

        let mut state = guided_state(1);
        state.guidance = Some(guidance(0));
        state.turn = Some(TurnKind::Guidance {
            step: 1,
            level: HelpLevel::Beginner,
        });
        let card = step_card(&state).expect("a card");
        assert_eq!((card.index, card.kind), (1, StepKind::RunCommand));
        assert_eq!(card.level, HelpLevel::Beginner);
        assert_eq!(
            card.guidance, None,
            "guidance for another step is not shown"
        );
        assert!(card.preparing);
        assert!(!card.can_act);

        state.turn = Some(TurnKind::Check { step: 1 });
        let card = step_card(&state).unwrap();
        assert!(!card.preparing);
        assert!(!card.can_act);
        state.turn = None;
        state.connection = Connection::Starting;
        assert!(!step_card(&state).unwrap().can_act);
    }

    #[test]
    fn step_card_and_final_card_follow_the_phase_and_the_step() {
        let mut state = guided_state(2);
        assert_eq!(step_card(&state), None);
        assert!(final_card(&state));

        state.task.as_mut().unwrap().current_step = 1;
        assert!(step_card(&state).is_some());
        assert!(!final_card(&state));

        for phase in [Phase::Discuss, Phase::Plan, Phase::Done] {
            state.task.as_mut().unwrap().phase = phase;
            assert_eq!(step_card(&state), None, "{phase:?}");
            state.task.as_mut().unwrap().current_step = 2;
            assert!(!final_card(&state), "{phase:?}");
            state.task.as_mut().unwrap().current_step = 1;
        }
        state.task = None;
        assert_eq!(step_card(&state), None);
        assert!(!final_card(&state));
    }

    /// `guided_state` with every step finished and the final check passed.
    fn done_state() -> ChatState {
        let mut state = guided_state(2);
        state.task.as_mut().unwrap().phase = Phase::Done;
        state
    }

    #[test]
    fn the_done_card_shows_once_the_task_is_done_until_it_is_closed() {
        let mut state = done_state();
        assert!(done_card(&state, true).is_some());
        assert!(done_card(&state, false).is_some());
        for phase in [Phase::Discuss, Phase::Plan, Phase::Build] {
            state.task.as_mut().unwrap().phase = phase;
            assert_eq!(done_card(&state, true), None, "{phase:?}");
        }
        state.task.as_mut().unwrap().phase = Phase::Done;
        state.task.as_mut().unwrap().closed = true;
        assert_eq!(done_card(&state, true), None);
        state.task = None;
        assert_eq!(done_card(&state, true), None);
    }

    #[test]
    fn the_done_card_names_the_goal_and_what_the_task_took() {
        let state = done_state();
        assert_eq!(
            done_card(&state, true),
            Some(DoneCard {
                goal: "g".into(),
                summary: "2 steps · 1 file changed".into(),
                git: true,
                can_act: true,
                can_close: true,
            })
        );
        assert!(!done_card(&state, false).unwrap().git);
    }

    #[test]
    fn the_done_summary_counts_each_changed_file_once() {
        let mut state = done_state();
        state.change_sets = vec![ChangeSet {
            id: "set-1".into(),
            task_id: "t".into(),
            scope: TakeoverScope::Rest(0),
            status: ChangeSetStatus::Resolved,
            files: vec![
                change("src/a.rs", ChangeKind::Modified, Decision::Kept, true),
                change("src/b.rs", ChangeKind::Created, Decision::Undecided, true),
                change("src/c.rs", ChangeKind::Modified, Decision::Undone, true),
            ],
            created_at_ms: 1,
        }];
        assert_eq!(
            done_card(&state, true).unwrap().summary,
            "2 steps · 2 files changed"
        );

        let task = state.task.as_mut().unwrap();
        let plan = task.plan.as_mut().unwrap();
        plan.steps.truncate(1);
        plan.steps[0].kind = StepKind::RunCommand;
        state.change_sets.clear();
        assert_eq!(done_card(&state, true).unwrap().summary, "1 step");
    }

    #[test]
    fn commit_needs_claude_and_close_only_needs_no_turn() {
        let mut state = done_state();
        state.turn = Some(TurnKind::Chat);
        let card = done_card(&state, true).unwrap();
        assert!(!card.can_act);
        assert!(!card.can_close);

        state.turn = None;
        state.connection = Connection::Starting;
        let card = done_card(&state, true).unwrap();
        assert!(!card.can_act);
        assert!(card.can_close);
    }

    fn takeover_turn() -> TurnKind {
        TurnKind::Takeover {
            scope: TakeoverScope::Step(0),
            change_set: "set-1".into(),
        }
    }

    #[test]
    fn takeover_running_covers_the_turn_and_the_snapshot() {
        let mut state = guided_state(0);
        assert!(!takeover_running(&state));
        state.turn = Some(TurnKind::Chat);
        assert!(!takeover_running(&state));
        state.turn = Some(takeover_turn());
        assert!(takeover_running(&state));
        state.turn = None;
        state.preparing_takeover = true;
        assert!(takeover_running(&state));
    }

    fn change(path: &str, kind: ChangeKind, decision: Decision, undoable: bool) -> FileChange {
        FileChange {
            path: path.into(),
            kind,
            decision,
            after_hash: None,
            undoable,
        }
    }

    #[test]
    fn changes_card_lists_the_files_and_counts_the_undecided_ones() {
        let mut state = guided_state(1);
        state.change_sets = vec![
            ChangeSet {
                id: "set-0".into(),
                task_id: "t".into(),
                scope: TakeoverScope::Step(0),
                status: ChangeSetStatus::Resolved,
                files: vec![change("a.rs", ChangeKind::Created, Decision::Kept, true)],
                created_at_ms: 1,
            },
            ChangeSet {
                id: "set-1".into(),
                task_id: "t".into(),
                scope: TakeoverScope::Step(0),
                status: ChangeSetStatus::Review,
                files: vec![
                    change("src/a.rs", ChangeKind::Modified, Decision::Undecided, true),
                    change(
                        "src/big.bin",
                        ChangeKind::Modified,
                        Decision::Undecided,
                        false,
                    ),
                    change("src/main.rs", ChangeKind::Deleted, Decision::Undone, true),
                ],
                created_at_ms: 2,
            },
        ];
        let card = changes_card(&state, "set-1").expect("a card");
        assert_eq!(
            card,
            ChangesCard {
                id: "set-1".into(),
                rows: vec![
                    ChangeRow {
                        path: "src/a.rs".into(),
                        kind: ChangeKind::Modified,
                        decision: Decision::Undecided,
                        undoable: true,
                    },
                    ChangeRow {
                        path: "src/big.bin".into(),
                        kind: ChangeKind::Modified,
                        decision: Decision::Undecided,
                        undoable: false,
                    },
                    ChangeRow {
                        path: "src/main.rs".into(),
                        kind: ChangeKind::Deleted,
                        decision: Decision::Undone,
                        undoable: true,
                    },
                ],
                undecided: 2,
                can_act: true,
            }
        );
        assert_eq!(changes_card(&state, "set-0").unwrap().undecided, 0);
        assert_eq!(changes_card(&state, "missing"), None);

        // The buttons wait while any turn runs, also without a connection.
        state.turn = Some(TurnKind::Chat);
        assert!(!changes_card(&state, "set-1").unwrap().can_act);
        state.turn = None;
        state.connection = Connection::Starting;
        assert!(changes_card(&state, "set-1").unwrap().can_act);
        state.preparing_takeover = true;
        assert!(!changes_card(&state, "set-1").unwrap().can_act);
    }

    #[test]
    fn build_card_is_the_open_step_then_the_final_check_then_task_complete() {
        let state = guided_state(1);
        let step = step_card(&state).map(|card| BuildCard::Step(Box::new(card)));
        assert!(step.is_some(), "the open step has a card");
        assert_eq!(build_card(&state, true), step, "an open step");

        let mut state = guided_state(2);
        assert_eq!(
            build_card(&state, true),
            Some(BuildCard::Final { can_act: true }),
            "every step finished"
        );
        state.turn = Some(TurnKind::FinalCheck);
        assert_eq!(
            build_card(&state, true),
            Some(BuildCard::Final { can_act: false }),
            "while the final check runs"
        );
        state.turn = None;
        state.connection = Connection::Starting;
        assert_eq!(
            build_card(&state, true),
            Some(BuildCard::Final { can_act: false }),
            "without Claude"
        );

        let mut state = done_state();
        let done = done_card(&state, false).map(BuildCard::Done);
        assert!(done.is_some(), "the done task has a card");
        assert_eq!(build_card(&state, false), done, "a done task");
        state.task.as_mut().unwrap().closed = true;
        assert_eq!(build_card(&state, true), None, "a closed task");

        let mut state = guided_state(0);
        state.task.as_mut().unwrap().phase = Phase::Plan;
        assert_eq!(build_card(&state, true), None, "a task in Plan");
        state.task = None;
        assert_eq!(build_card(&state, true), None, "no task");
    }

    fn built_by(mut state: ChatState, builder: Builder) -> ChatState {
        state.task.as_mut().unwrap().builder = builder;
        state
    }

    /// Build at step 0 with a plan and guidance for that step.
    fn guided_step_with_guidance() -> ChatState {
        let mut state = guided_state(0);
        state.guidance = Some(guidance(0));
        state
    }

    /// Plan with a plan item, idle and ready.
    fn planned() -> ChatState {
        let mut state = state();
        let mut task = ChatTask::new("/project");
        task.phase = Phase::Plan;
        task.plan = Some(plan());
        state.task = Some(task);
        state.items = vec![item(1, ItemKind::Plan { plan: plan() })];
        state
    }

    #[test]
    fn while_claude_builds_there_is_no_step_card_build_card_or_plan_choice() {
        let state = built_by(guided_step_with_guidance(), Builder::Claude);
        assert_eq!(step_card(&state), None);
        assert_eq!(build_card(&state, true), None);
        assert_eq!(chat_tab_facts(&state).guided, None);

        for state in [guided_state(2), done_state()] {
            let state = built_by(state, Builder::Claude);
            assert_eq!(build_card(&state, true), None, "{:?}", state.task);
        }

        let state = built_by(planned(), Builder::Claude);
        assert!(!plan_actions_visible(&state, 1));
    }

    #[test]
    fn while_the_user_builds_the_step_card_build_card_and_plan_choice_stay() {
        let state = built_by(guided_step_with_guidance(), Builder::Me);
        let card = step_card(&state).expect("a step card");
        assert_eq!((card.index, card.guidance), (0, Some(guidance(0))));
        assert_eq!(
            build_card(&state, true),
            Some(BuildCard::Step(Box::new(step_card(&state).unwrap())))
        );
        assert_eq!(chat_tab_facts(&state).guided, Some(0));

        let state = built_by(guided_state(2), Builder::Me);
        assert_eq!(
            build_card(&state, true),
            Some(BuildCard::Final { can_act: true })
        );
        let state = built_by(done_state(), Builder::Me);
        assert!(matches!(build_card(&state, true), Some(BuildCard::Done(_))));

        let state = built_by(planned(), Builder::Me);
        assert!(plan_actions_visible(&state, 1));
    }

    #[test]
    fn step_title_names_the_step_its_kind_and_its_target() {
        let cases = [
            (0, "Step 1 of 2 · Edit src/a.rs"),
            (1, "Step 2 of 2 · Run go test ./..."),
        ];
        for (step, title) in cases {
            let card = step_card(&guided_state(step)).expect("a step card");
            assert_eq!(step_title(&card), title, "step index {step}");
        }
    }

    #[test]
    fn card_tab_label_names_the_step_the_final_check_or_task_complete() {
        let cases = [
            (
                build_card(&guided_state(1), true).expect("a step card"),
                "Step 2 of 2",
            ),
            (BuildCard::Final { can_act: true }, "Final check"),
            (
                build_card(&done_state(), true).expect("a done card"),
                "Task complete",
            ),
        ];
        for (card, label) in cases {
            assert_eq!(card_tab_label(&card), label, "the tab for {label}");
        }
    }

    #[test]
    fn card_bar_sums_up_each_card_with_its_main_button() {
        let mut state = guided_state(0);
        let step_bar = CardBar {
            title: "Step 1 of 2 · Edit src/a.rs".into(),
            tab: "Step 1 of 2".into(),
            check: Some("Check my work"),
            can_act: true,
        };
        assert_eq!(
            card_bar(&build_card(&state, true).expect("a step card")),
            step_bar,
            "an open step"
        );
        state.turn = Some(TurnKind::Chat);
        assert_eq!(
            card_bar(&build_card(&state, true).expect("a step card")),
            CardBar {
                can_act: false,
                ..step_bar
            },
            "an open step while a turn runs"
        );

        assert_eq!(
            card_bar(&BuildCard::Final { can_act: true }),
            CardBar {
                title: "All steps are finished".into(),
                tab: "Final check".into(),
                check: Some("Check again"),
                can_act: true,
            },
            "every step finished"
        );

        let mut state = done_state();
        assert_eq!(
            card_bar(&build_card(&state, true).expect("a done card")),
            CardBar {
                title: "Task complete · 2 steps · 1 file changed".into(),
                tab: "Task complete".into(),
                check: None,
                can_act: false,
            },
            "a done task"
        );
        state.task.as_mut().unwrap().plan = None;
        assert_eq!(
            card_bar(&build_card(&state, true).expect("a done card")).title,
            "Task complete",
            "a done task with an empty summary"
        );
    }

    #[test]
    fn chat_tab_facts_read_the_guided_step_the_guidance_turn_the_answering_turn_and_the_permission()
    {
        let mut state = guided_state(0);
        state.guidance = Some(guidance(0));
        assert_eq!(
            chat_tab_facts(&state),
            ChatTabFacts {
                guided: Some(0),
                ..Default::default()
            },
            "guidance for the open step"
        );

        let mut state = guided_state(1);
        state.guidance = Some(guidance(0));
        state.turn = Some(TurnKind::Guidance {
            step: 1,
            level: HelpLevel::Beginner,
        });
        assert_eq!(
            chat_tab_facts(&state),
            ChatTabFacts {
                preparing: Some(1),
                ..Default::default()
            },
            "guidance for another step while Claude prepares the open one"
        );

        let cases = [
            TurnKind::Chat,
            TurnKind::Check { step: 1 },
            TurnKind::FinalCheck,
            takeover_turn(),
        ];
        for turn in cases {
            state.turn = Some(turn.clone());
            let facts = chat_tab_facts(&state);
            assert!(facts.answering, "{turn:?}");
            assert_eq!(facts.preparing, None, "{turn:?}");
        }

        state.turn = None;
        state.preparing_takeover = true;
        assert!(
            chat_tab_facts(&state).answering,
            "a takeover being prepared"
        );
        state.preparing_takeover = false;

        state.pending_permission = Some(7);
        assert_eq!(
            chat_tab_facts(&state),
            ChatTabFacts {
                permission: Some(7),
                ..Default::default()
            },
            "a permission request"
        );

        let mut state = done_state();
        state.guidance = Some(guidance(0));
        assert_eq!(
            chat_tab_facts(&state),
            ChatTabFacts::default(),
            "a done task has no step card"
        );

        let mut state = guided_state(1);
        state.change_sets = vec![ChangeSet {
            id: "set-1".into(),
            task_id: "t".into(),
            scope: TakeoverScope::Step(0),
            status: ChangeSetStatus::Review,
            files: vec![
                change("src/a.rs", ChangeKind::Modified, Decision::Kept, true),
                change("src/b.rs", ChangeKind::Created, Decision::Undecided, true),
            ],
            created_at_ms: 1,
        }];
        assert_eq!(
            chat_tab_facts(&state),
            ChatTabFacts {
                reviewing: true,
                ..Default::default()
            },
            "a file waits for Keep or Undo"
        );
        state.change_sets[0].files[1].decision = Decision::Undone;
        state.change_sets[0].status = ChangeSetStatus::Resolved;
        assert!(
            !chat_tab_facts(&state).reviewing,
            "every file is kept or undone"
        );
    }

    #[test]
    fn level_for_reads_the_saved_level_by_normalized_language() {
        let mut state = state();
        assert_eq!(level_for(&state, "rust"), HelpLevel::Beginner);
        state
            .prefs
            .help_levels
            .insert("typescript".into(), HelpLevel::Intermediate);
        assert_eq!(level_for(&state, "typescript"), HelpLevel::Intermediate);
        assert_eq!(level_for(&state, " TS "), HelpLevel::Intermediate);
    }

    #[test]
    fn grammar_for_language_reads_names_and_fence_tags() {
        let cases = [
            ("rust", Some("rust")),
            ("RS", Some("rust")),
            (" go ", Some("go")),
            ("rust,ignore", Some("rust")),
            ("python title=x", Some("python")),
            ("ts", Some("typescript")),
            ("tsx", Some("tsx")),
            ("vue", Some("html")),
            ("scss", Some("css")),
            ("swift", Some("swift")),
            ("jsx", Some("javascript")),
            ("js{1,3}", Some("javascript")),
            ("shell", Some("bash")),
            ("zsh", Some("bash")),
            ("console", Some("bash")),
            ("java", Some("java")),
            ("md", Some("markdown")),
            ("", None),
            ("kotlin", None),
        ];
        for (name, grammar) in cases {
            assert_eq!(grammar_for_language(name), grammar, "{name:?}");
        }
    }

    #[test]
    fn fence_aliases_agree_with_grammar_for_language() {
        for (tag, grammar) in FENCE_ALIASES {
            assert_eq!(grammar_for_language(tag), Some(grammar), "{tag:?}");
        }
    }

    #[test]
    fn grammar_for_path_reads_the_extension() {
        let cases = [
            ("src/main.rs", Some("rust")),
            ("web/App.tsx", Some("tsx")),
            ("web/app.mjs", Some("javascript")),
            ("run.sh", Some("bash")),
            ("Cargo.toml", Some("toml")),
            ("Makefile", None),
            ("notes.txt", None),
        ];
        for (path, grammar) in cases {
            assert_eq!(grammar_for_path(path), grammar, "{path:?}");
        }
    }

    fn explained(part: &str, explanation: &str) -> BreakdownItem {
        BreakdownItem {
            part: part.into(),
            explanation: explanation.into(),
        }
    }

    fn block_part(part: &str, explanation: &str, spans: Vec<Range<usize>>) -> BlockPart {
        BlockPart {
            part: part.into(),
            explanation: explanation.into(),
            spans,
        }
    }

    #[test]
    fn step_blocks_maps_beginner_parts_to_the_code() {
        let code = "    #[arg(long)]\n    json: bool,";
        let mut guidance = guidance(0);
        guidance.level = HelpLevel::Beginner;
        guidance.code = Some(code.into());
        guidance.path = Some("src/cli.rs".into());
        guidance.breakdown = vec![
            explained("#[arg(long)]", "Makes it a --json flag."),
            explained(" bool ", " True or false. "),
        ];
        assert_eq!(
            step_blocks(&guidance, "rust"),
            StepBlocks {
                blocks: vec![StepBlock {
                    kind: BlockKind::Code,
                    text: code.into(),
                    copy: code.into(),
                    grammar: Some("rust"),
                    mark_parts: false,
                    parts: vec![
                        block_part("#[arg(long)]", "Makes it a --json flag.", vec![4..16]),
                        block_part("bool", "True or false.", vec![27..31]),
                    ],
                }],
                unmatched: Vec::new(),
            }
        );
    }

    #[test]
    fn step_blocks_shows_tabs_as_spaces_and_copies_the_original() {
        let mut guidance = guidance(0);
        guidance.code = Some("\tjson: bool,\r\n".into());
        guidance.breakdown = vec![explained("json", "The flag's name.")];
        let blocks = step_blocks(&guidance, "rust");
        let block = &blocks.blocks[0];
        assert_eq!(block.text, "    json: bool,\n");
        assert_eq!(block.copy, "\tjson: bool,\r\n");
        assert_eq!(
            block.parts,
            [block_part("json", "The flag's name.", vec![4..8])]
        );
    }

    #[test]
    fn step_blocks_lists_parts_that_are_in_no_block() {
        let mut guidance = guidance(0);
        guidance.level = HelpLevel::Intermediate;
        guidance.pseudocode =
            Some("add a field named json of type bool\nmark it with the arg attribute".into());
        let attribute = explained("#[arg(long)]", "Makes it a flag.");
        guidance.breakdown = vec![explained("arg", "The attribute."), attribute.clone()];
        let blocks = step_blocks(&guidance, "rust");
        assert_eq!(blocks.blocks.len(), 1);
        let block = &blocks.blocks[0];
        assert_eq!(block.kind, BlockKind::Pseudocode);
        assert_eq!(block.grammar, None);
        assert!(block.mark_parts);
        assert_eq!(block.parts.len(), 1);
        assert_eq!(block.parts[0].part, "arg");
        assert_eq!(block.parts[0].spans.len(), 1);
        assert_eq!(blocks.unmatched, [attribute]);
    }

    #[test]
    fn step_blocks_uses_bash_for_a_command() {
        let mut guidance = guidance(1);
        guidance.command = Some("cargo add serde".into());
        guidance.path = None;
        let blocks = step_blocks(&guidance, "rust");
        assert_eq!(blocks.blocks.len(), 1);
        assert_eq!(blocks.blocks[0].kind, BlockKind::Command);
        assert_eq!(blocks.blocks[0].grammar, Some("bash"));
    }

    #[test]
    fn step_blocks_picks_the_grammar_from_the_path_then_the_language() {
        let cases = [
            (Some("web/app.mjs"), "typescript", Some("javascript")),
            (Some("web/App.tsx"), "typescript", Some("tsx")),
            (Some("notes.txt"), "go", Some("go")),
            (None, "kotlin", None),
        ];
        for (path, language, grammar) in cases {
            let mut guidance = guidance(0);
            guidance.code = Some("x".into());
            guidance.path = path.map(Into::into);
            assert_eq!(
                step_blocks(&guidance, language).blocks[0].grammar,
                grammar,
                "{path:?} {language:?}"
            );
        }
    }

    #[test]
    fn step_blocks_skips_blank_fields_and_keeps_the_order() {
        let mut guidance = guidance(0);
        guidance.code = Some("  ".into());
        assert!(step_blocks(&guidance, "rust").blocks.is_empty());

        guidance.code = Some("let cargo = 1;".into());
        guidance.command = Some("cargo add serde".into());
        guidance.breakdown = vec![explained("cargo", "Rust's build tool.")];
        let blocks = step_blocks(&guidance, "rust");
        let kinds: Vec<BlockKind> = blocks.blocks.iter().map(|block| block.kind).collect();
        assert_eq!(kinds, [BlockKind::Code, BlockKind::Command]);
        assert_eq!(blocks.blocks[0].parts[0].spans, [4..9]);
        assert_eq!(blocks.blocks[1].parts[0].spans, [0..5]);
        assert!(blocks.unmatched.is_empty());
    }

    fn location(
        action: EditAction,
        line: usize,
        end_line: Option<usize>,
        anchor: &str,
        placement: Placement,
    ) -> EditLocation {
        EditLocation {
            action,
            line,
            end_line,
            anchor: anchor.into(),
            placement,
        }
    }

    fn beginner_edit(location: EditLocation) -> Guidance {
        let mut guidance = guidance(0);
        guidance.level = HelpLevel::Beginner;
        guidance.location = Some(location);
        guidance
    }

    #[test]
    fn where_line_names_the_line_for_a_beginner_edit() {
        use EditAction::{Insert, Remove, Update};
        use Placement::{After, Before};
        let doc = "/// The name to greet.";
        let cases = [
            (
                location(Insert, 6, None, "    pub name: String,", After),
                "Insert after `pub name: String,`",
            ),
            (
                location(Insert, 1, None, "use clap::Parser;", Before),
                "Insert before `use clap::Parser;`",
            ),
            (
                location(Update, 5, None, doc, After),
                "Replace the line `/// The name to greet.`",
            ),
            (
                location(Update, 5, Some(6), doc, After),
                "Replace the 2 lines starting at `/// The name to greet.`",
            ),
            (
                location(Remove, 5, None, doc, After),
                "Remove the line `/// The name to greet.`",
            ),
            (
                location(Remove, 5, Some(7), doc, After),
                "Remove the 3 lines starting at `/// The name to greet.`",
            ),
            (
                location(Insert, 3, None, "let s = `x`;", After),
                "Insert after `` let s = `x`; ``",
            ),
        ];
        for (location, text) in cases {
            assert_eq!(
                where_line(&beginner_edit(location.clone())).as_deref(),
                Some(text),
                "{location:?}"
            );
        }
    }

    #[test]
    fn where_line_uses_claudes_words_above_the_beginner_level() {
        let place = " in src/cli.rs, inside struct Args ";
        let mut guidance = guidance(0);
        guidance.level = HelpLevel::Intermediate;
        guidance.where_ = Some(place.into());
        assert_eq!(
            where_line(&guidance).as_deref(),
            Some("in src/cli.rs, inside struct Args")
        );
        // Above the beginner level a location is not shown.
        guidance.location = Some(location(
            EditAction::Insert,
            6,
            None,
            "pub name: String,",
            Placement::After,
        ));
        assert_eq!(
            where_line(&guidance).as_deref(),
            Some("in src/cli.rs, inside struct Args")
        );

        let mut guidance = guidance.clone();
        guidance.level = HelpLevel::Beginner;
        guidance.location = None;
        assert_eq!(
            where_line(&guidance).as_deref(),
            Some("in src/cli.rs, inside struct Args")
        );

        for level in HelpLevel::ALL {
            for blank in [None, Some(String::new()), Some("  \n ".to_owned())] {
                let mut guidance = guidance.clone();
                guidance.level = level;
                guidance.where_ = blank.clone();
                assert_eq!(where_line(&guidance), None, "{level:?} {blank:?}");
            }
        }

        let mut beginner = beginner_edit(location(
            EditAction::Update,
            5,
            None,
            "/// The name to greet.",
            Placement::After,
        ));
        beginner.where_ = Some(place.into());
        assert_eq!(
            where_line(&beginner).as_deref(),
            Some("Replace the line `/// The name to greet.`")
        );
    }

    #[test]
    fn open_target_jumps_only_at_the_beginner_level() {
        let target = |guidance: Option<Guidance>, current_step: usize| {
            let mut state = guided_state(current_step);
            state.guidance = guidance;
            open_target(&step_card(&state).expect("a card"))
        };
        let open = |path: &str, jump: OpenJump| {
            Some(OpenTarget {
                path: path.into(),
                jump,
            })
        };
        assert_eq!(target(None, 0), open("src/a.rs", OpenJump::None));

        let insert = location(
            EditAction::Insert,
            6,
            None,
            "pub name: String,",
            Placement::After,
        );
        let mut located = beginner_edit(insert.clone());
        located.path = Some("src/b.rs".into());
        assert_eq!(
            target(Some(located.clone()), 0),
            open("src/b.rs", OpenJump::Location(insert.clone()))
        );
        located.path = None;
        assert_eq!(
            target(Some(located), 0),
            open("src/a.rs", OpenJump::Location(insert.clone()))
        );

        let mut legacy = guidance(0);
        legacy.level = HelpLevel::Beginner;
        legacy.anchor = Some("struct A".into());
        assert_eq!(
            target(Some(legacy.clone()), 0),
            open("src/a.rs", OpenJump::LegacyAnchor("struct A".into()))
        );
        legacy.anchor = Some("  ".into());
        assert_eq!(target(Some(legacy), 0), open("src/a.rs", OpenJump::None));

        for level in [HelpLevel::Intermediate, HelpLevel::Expert] {
            let mut guidance = guidance(0);
            guidance.level = level;
            guidance.anchor = Some("struct A".into());
            guidance.location = Some(insert.clone());
            assert_eq!(
                target(Some(guidance), 0),
                open("src/a.rs", OpenJump::None),
                "{level:?}"
            );
        }

        assert_eq!(target(None, 1), None);
        let mut command = guidance(1);
        command.level = HelpLevel::Beginner;
        command.command = Some("go test ./...".into());
        command.path = None;
        assert_eq!(target(Some(command), 1), None);
    }

    #[test]
    fn part_at_prefers_the_shortest_span() {
        let parts = [
            block_part("#[arg(long)]", "a", vec![4..16]),
            block_part("long", "b", vec![10..14]),
        ];
        assert_eq!(part_at(&parts, 11), Some(1));
        assert_eq!(part_at(&parts, 5), Some(0));
        assert_eq!(part_at(&parts, 0), None);
    }

    #[test]
    fn inline_code_removes_backtick_pairs() {
        let cases: [(&str, &str, Vec<Range<usize>>); 7] = [
            ("`bool` is a type", "bool is a type", vec![0..4]),
            ("a `b` and `c`", "a b and c", vec![2..3, 8..9]),
            ("no code", "no code", vec![]),
            ("odd ` one", "odd ` one", vec![]),
            ("`a` and ` b", "a and ` b", vec![0..1]),
            ("``", "", vec![]),
            ("é `ü` x", "é ü x", vec![3..5]),
        ];
        for (text, shown, code) in cases {
            assert_eq!(inline_code(text), (shown.to_owned(), code), "{text:?}");
        }
    }

    #[test]
    fn part_label_is_the_first_line_cut_to_sixty_characters() {
        assert_eq!(part_label("#[arg(long)]"), "#[arg(long)]");
        assert_eq!(part_label("  fn main() {\n    run();\n}"), "fn main() {…");
        assert_eq!(part_label(&"x".repeat(61)), format!("{}…", "x".repeat(60)));
        assert_eq!(part_label(&"x".repeat(60)), "x".repeat(60));
        assert_eq!(part_label(""), "");
    }

    #[test]
    fn display_markdown_never_shows_remote_images() {
        assert_eq!(
            display_markdown("![x](http://a/b.png)"),
            "x (http://a/b.png)"
        );
        assert_eq!(
            display_markdown("See ![a [b] c](http://a/b.png \"t\") and ![](http://c/d.png)."),
            "See a [b] c (http://a/b.png \"t\") and http://c/d.png."
        );
        assert_eq!(
            display_markdown("[![![a](b)](c)](http://d)"),
            "[a (b) (c)](http://d)"
        );
        // A reference image loses its image meaning: "!" and an escaped "[".
        assert_eq!(
            display_markdown("![logo][1]\n\n[1]: http://a/b.png"),
            "!\\[logo][1]\n\n[1]: http://a/b.png"
        );
        // Images inside code are rewritten too.
        assert_eq!(
            display_markdown("Use `![x](y)` here.\n```md\n![x](http://a/b.png)\n```\n"),
            "Use `x (y)` here.\n```md\nx (http://a/b.png)\n```\n"
        );
        // An HTML image tag is shown as text.
        assert_eq!(
            display_markdown("<img src=\"http://a/b.png\"> and <IMAGE src=x>"),
            "&lt;img src=\"http://a/b.png\"> and &lt;IMAGE src=x>"
        );
        // Links, other HTML and ordinary text are untouched.
        let plain = "Wow! [docs](http://a) and `a!` [x] <b>Vec<String></b> <http://a>";
        assert_eq!(display_markdown(plain), plain);
    }

    #[test]
    fn display_markdown_leaves_no_image_syntax_anywhere() {
        let hostile = [
            // An escaped backtick opens no code span.
            "\\`![x](http://evil.test/p.png)\\`",
            // A line with an info string does not close a fence.
            "```js\ncode\n```js\n```\n![x](http://evil.test/p.png)\n",
            // A backtick fence info string cannot hold a backtick, so this is no fence.
            "```a`b\n![x](http://evil.test/p.png)\n",
            "```a`b\n![x][1]\n\n[1]: http://evil.test/p.png\n",
            // A backslash before the rewrite must not escape the rewrite's own escape.
            "\\![x][1]\n\n[1]: http://evil.test/p.png",
            // Rewriting must not join a "!" or "<" to what follows into a new image.
            "!![]([x](http://evil.test/p.png))",
            "!![[x]](y)\n\n[x]: http://evil.test/p.png",
            "<![](img) src=\"http://evil.test/p.png\">",
            "<div>\n<img src=\"http://evil.test/p.png\">\n</div>\n",
        ];
        for text in hostile {
            let shown = display_markdown(text);
            let lowercase = shown.to_ascii_lowercase();
            assert!(
                !shown.contains("![")
                    && !lowercase.contains("<img")
                    && !lowercase.contains("<image"),
                "{text:?} became {shown:?}"
            );
        }
    }

    // ----- Usage rings -----

    fn cache(at_ms: i64, ttl_secs: Option<u32>) -> CacheState {
        CacheState { at_ms, ttl_secs }
    }

    #[test]
    fn the_cache_is_unknown_before_a_response_and_cold_without_cache_tokens() {
        assert_eq!(cache_status(None, 1_000), CacheView::Unknown);
        assert_eq!(cache_status(Some(&cache(0, None)), 1_000), CacheView::Cold);
    }

    #[test]
    fn a_warm_cache_counts_down_like_the_status_line() {
        let five_minutes = cache(1_000_000, Some(300));
        assert_eq!(
            cache_status(Some(&five_minutes), 1_000_000),
            CacheView::Warm {
                left_s: 300,
                expires_at_ms: 1_300_000,
                pct_elapsed: 0,
                ttl_secs: 300,
            }
        );
        assert_eq!(
            cache_status(Some(&five_minutes), 1_000_500),
            CacheView::Warm {
                left_s: 299,
                expires_at_ms: 1_300_000,
                pct_elapsed: 0,
                ttl_secs: 300,
            },
            "half a second in, 4:59 is left"
        );
        assert_eq!(
            cache_status(Some(&five_minutes), 1_150_000),
            CacheView::Warm {
                left_s: 150,
                expires_at_ms: 1_300_000,
                pct_elapsed: 50,
                ttl_secs: 300,
            }
        );
        assert!(matches!(
            cache_status(Some(&five_minutes), 1_299_999),
            CacheView::Warm {
                left_s: 0,
                pct_elapsed: 100,
                ..
            }
        ));
    }

    #[test]
    fn a_cache_goes_cold_once_its_ttl_has_passed() {
        let hour = cache(0, Some(3600));
        assert!(matches!(
            cache_status(Some(&hour), 3_599_999),
            CacheView::Warm { .. }
        ));
        assert_eq!(cache_status(Some(&hour), 3_600_000), CacheView::Cold);
        assert_eq!(cache_status(Some(&hour), 9_000_000), CacheView::Cold);
    }

    #[test]
    fn a_cache_stamped_in_the_future_counts_as_just_written() {
        assert!(matches!(
            cache_status(Some(&cache(5_000, Some(300))), 4_000),
            CacheView::Warm {
                left_s: 301,
                pct_elapsed: 0,
                ..
            }
        ));
    }

    #[test]
    fn limit_levels_turn_yellow_at_50_and_red_at_80() {
        for (pct, level) in [
            (0.0, LimitLevel::Ok),
            (49.4, LimitLevel::Ok),
            (49.5, LimitLevel::Warn),
            (50.0, LimitLevel::Warn),
            (79.0, LimitLevel::Warn),
            (79.5, LimitLevel::Crit),
            (80.0, LimitLevel::Crit),
            (140.0, LimitLevel::Crit),
            (-3.0, LimitLevel::Ok),
            (f64::NAN, LimitLevel::Ok),
        ] {
            assert_eq!(limit_color_level(pct), level, "{pct}");
        }
    }

    #[test]
    fn token_counts_use_the_status_line_units() {
        for (count, text) in [
            (0, "0"),
            (999, "999"),
            (1000, "1k"),
            (1049, "1k"),
            (1050, "1.1k"),
            (84_210, "84.2k"),
            (200_000, "200k"),
            (999_999, "1000k"),
            (1_000_000, "1M"),
            (1_050_000, "1.1M"),
            (12_345_678, "12.3M"),
        ] {
            assert_eq!(format_tokens(count), text, "{count}");
        }
    }

    #[test]
    fn countdowns_pad_minutes_and_seconds_and_optionally_show_days() {
        assert_eq!(format_countdown(4 * 3600 + 5 * 60 + 6, false), "4h 05m 06s");
        assert_eq!(format_countdown(27 * 3600, false), "27h 00m 00s");
        assert_eq!(
            format_countdown(3 * 86_400 + 4 * 3600 + 5 * 60 + 6, true),
            "3d 04h 05m 06s"
        );
        assert_eq!(format_countdown(59, true), "0d 00h 00m 59s");
        assert_eq!(format_countdown(-5, false), "0h 00m 00s");
    }

    #[test]
    fn clock_times_read_like_the_status_line() {
        // 2026-11-16 was a Monday.
        let at = |hour: i64, minute: i64, second: i64| {
            1_794_787_200_000 + ((hour * 60 + minute) * 60 + second) * 1000
        };
        let utc = chrono::Utc;
        assert_eq!(
            format_clock_in(at(14, 41, 7), ClockStyle::Seconds, &utc),
            "2:41:07 PM"
        );
        assert_eq!(
            format_clock_in(at(15, 40, 59), ClockStyle::Minutes, &utc),
            "3:40 PM"
        );
        assert_eq!(
            format_clock_in(at(9, 0, 0), ClockStyle::Weekday, &utc),
            "Mon 9:00 AM"
        );
        assert_eq!(
            format_clock_in(at(0, 5, 0), ClockStyle::Minutes, &utc),
            "12:05 AM"
        );
        let madrid = chrono::FixedOffset::east_opt(3600).unwrap();
        assert_eq!(
            format_clock_in(at(23, 30, 0), ClockStyle::Weekday, &madrid),
            "Tue 12:30 AM"
        );
        assert_eq!(format_clock_in(i64::MAX, ClockStyle::Minutes, &utc), "");
    }

    #[test]
    fn tool_display_name_reads_mcp_names_as_tool_then_server() {
        assert_eq!(tool_display_name("Bash"), "Bash");
        assert_eq!(
            tool_display_name("mcp__brain__brain_search"),
            "brain_search (brain)"
        );
        assert_eq!(
            tool_display_name("mcp__claude_ai_Gmail__search"),
            "search (claude_ai_Gmail)"
        );
        // A name that is not a full MCP name stays as it is.
        assert_eq!(tool_display_name("mcp__lonely"), "mcp__lonely");
        assert_eq!(tool_display_name(""), "");
    }

    #[test]
    fn progress_label_says_what_claude_is_doing() {
        use crate::protocol::ProgressState;
        use crate::state::Progress;
        let progress = |state, tool: Option<&str>| Progress {
            state,
            tool: tool.map(str::to_owned),
        };
        assert_eq!(progress_label(None), "Working…");
        assert_eq!(
            progress_label(Some(&progress(ProgressState::Thinking, None))),
            "Thinking…"
        );
        assert_eq!(
            progress_label(Some(&progress(ProgressState::Responding, None))),
            "Writing…"
        );
        assert_eq!(
            progress_label(Some(&progress(ProgressState::Tool, Some("Bash")))),
            "Running Bash…"
        );
        assert_eq!(
            progress_label(Some(&progress(
                ProgressState::Tool,
                Some("mcp__brain__brain_search")
            ))),
            "Running brain_search (brain)…"
        );
        assert_eq!(
            progress_label(Some(&progress(ProgressState::Tool, None))),
            "Working…"
        );
        assert_eq!(
            progress_label(Some(&progress(ProgressState::Compacting, None))),
            "Compacting…"
        );
        assert_eq!(
            progress_label(Some(&progress(ProgressState::Working, None))),
            "Working…"
        );
    }

    #[test]
    fn format_elapsed_counts_seconds_then_minutes_then_hours() {
        assert_eq!(format_elapsed(0), "0s");
        assert_eq!(format_elapsed(999), "0s");
        assert_eq!(format_elapsed(12_400), "12s");
        assert_eq!(format_elapsed(59_999), "59s");
        assert_eq!(format_elapsed(60_000), "1m 00s");
        assert_eq!(format_elapsed(65_000), "1m 05s");
        assert_eq!(format_elapsed(3_599_000), "59m 59s");
        assert_eq!(format_elapsed(3_600_000), "1h 00m 00s");
        assert_eq!(format_elapsed(3_723_000), "1h 02m 03s");
        // A clock that went backwards counts as no time.
        assert_eq!(format_elapsed(-5_000), "0s");
    }

    #[test]
    fn working_row_shows_while_a_turn_runs_or_a_takeover_is_prepared() {
        use crate::protocol::ProgressState;
        use crate::state::Progress;
        let mut state = state();
        assert_eq!(working_row(&state, 10_000), None);

        state.preparing_takeover = true;
        assert_eq!(
            working_row(&state, 10_000),
            Some(WorkingRow {
                label: "Preparing takeover…".into(),
                elapsed: None,
                tool: None,
            })
        );

        state.preparing_takeover = false;
        state.turn = Some(TurnKind::Chat);
        state.turn_started_ms = Some(1_000);
        assert_eq!(
            working_row(&state, 13_500),
            Some(WorkingRow {
                label: "Working…".into(),
                elapsed: Some("12s".into()),
                tool: None,
            })
        );

        state.progress = Some(Progress {
            state: ProgressState::Tool,
            tool: Some("Bash".into()),
        });
        assert_eq!(
            working_row(&state, 66_000),
            Some(WorkingRow {
                label: "Running Bash…".into(),
                elapsed: Some("1m 05s".into()),
                tool: Some("Bash".into()),
            })
        );

        // A turn whose start is unknown shows no time.
        state.turn_started_ms = None;
        assert_eq!(
            working_row(&state, 66_000).and_then(|row| row.elapsed),
            None
        );
    }

    #[test]
    fn working_row_names_the_tool_claude_calls() {
        use crate::protocol::ProgressState;
        use crate::state::Progress;
        let mut state = state();
        state.turn = Some(TurnKind::Chat);
        let mut row_with = |progress_state, tool: Option<&str>| {
            state.progress = Some(Progress {
                state: progress_state,
                tool: tool.map(str::to_owned),
            });
            working_row(&state, 10_000).expect("a running turn shows the working row")
        };

        let row = row_with(ProgressState::Tool, Some("mcp__brain__brain_search"));
        assert_eq!(row.label, "Running brain_search (brain)…");
        assert_eq!(row.tool.as_deref(), Some("mcp__brain__brain_search"));

        // A tool call without a known name, and any other state, names no tool.
        assert_eq!(row_with(ProgressState::Tool, None).tool, None);
        assert_eq!(row_with(ProgressState::Tool, Some("")).tool, None);
        assert_eq!(row_with(ProgressState::Thinking, Some("Bash")).tool, None);

        state.progress = None;
        assert_eq!(working_row(&state, 10_000).and_then(|row| row.tool), None);

        // A takeover in preparation names no tool, whatever the last progress said.
        state.turn = None;
        state.preparing_takeover = true;
        state.progress = Some(Progress {
            state: ProgressState::Tool,
            tool: Some("Bash".into()),
        });
        assert_eq!(
            working_row(&state, 10_000),
            Some(WorkingRow {
                label: "Preparing takeover…".into(),
                elapsed: None,
                tool: None,
            })
        );
    }
}
