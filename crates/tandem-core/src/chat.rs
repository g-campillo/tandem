//! The Claude chat: one task per feature, taken from discussion to plan to build.
use crate::breakdown::part_spans;
use crate::{new_id, normalized_relative, now_ms};
use anyhow::{Result, bail, ensure};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

pub const DEFAULT_MODEL: &str = "default";
pub const NEW_TASK_TITLE: &str = "New conversation";
/// The title new conversations had before this build. A conversation still titled so
/// is untitled too.
const LEGACY_NEW_TASK_TITLE: &str = "New task";

/// Whether `title` is the title of a conversation that has not been named yet.
pub fn is_untitled(title: &str) -> bool {
    title == NEW_TASK_TITLE || title == LEGACY_NEW_TASK_TITLE
}

const MAX_GOAL_CHARS: usize = 500;
const MAX_DONE_WHEN: usize = 10;
const MAX_DONE_WHEN_CHARS: usize = 300;
const MAX_STEPS: usize = 40;
const MAX_SUMMARY_CHARS: usize = 200;
const MAX_TARGET_CHARS: usize = 500;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HelpLevel {
    #[default]
    Beginner,
    Intermediate,
    Expert,
}

impl HelpLevel {
    pub const ALL: [HelpLevel; 3] = [
        HelpLevel::Beginner,
        HelpLevel::Intermediate,
        HelpLevel::Expert,
    ];

    pub fn label(self) -> &'static str {
        match self {
            HelpLevel::Beginner => "Beginner",
            HelpLevel::Intermediate => "Intermediate",
            HelpLevel::Expert => "Expert",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            HelpLevel::Beginner => "beginner",
            HelpLevel::Intermediate => "intermediate",
            HelpLevel::Expert => "expert",
        }
    }
}

/// Languages that always get a help-level row, as (id, label).
pub const HELP_LANGUAGES: [(&str, &str); 12] = [
    ("rust", "Rust"),
    ("go", "Go"),
    ("typescript", "TypeScript"),
    ("python", "Python"),
    ("java", "Java"),
    ("javascript", "JavaScript"),
    ("shell", "Shell"),
    ("swift", "Swift"),
    ("vue", "Vue"),
    ("svelte", "Svelte"),
    ("html", "HTML"),
    ("css", "CSS"),
];

pub fn language_for_path(path: &str) -> Option<&'static str> {
    let extension = Path::new(path).extension()?.to_str()?;
    Some(match extension.to_ascii_lowercase().as_str() {
        "rs" => "rust",
        "go" => "go",
        "ts" | "tsx" | "mts" | "cts" => "typescript",
        "js" | "jsx" | "mjs" | "cjs" => "javascript",
        "py" | "pyi" => "python",
        "java" => "java",
        "sh" | "bash" | "zsh" => "shell",
        "swift" => "swift",
        "vue" => "vue",
        "svelte" => "svelte",
        "html" | "htm" => "html",
        "css" | "scss" | "less" => "css",
        _ => return None,
    })
}

pub fn normalize_language(raw: &str) -> String {
    let language = raw.trim().to_lowercase();
    match language.as_str() {
        "ts" | "tsx" | "typescriptreact" => "typescript".into(),
        "js" | "jsx" | "javascriptreact" => "javascript".into(),
        "py" => "python".into(),
        "htm" => "html".into(),
        "scss" | "less" => "css".into(),
        "golang" => "go".into(),
        "" | "bash" | "sh" | "zsh" | "terminal" => "shell".into(),
        _ => language,
    }
}

/// How often Claude asks before it acts. Saved for all projects.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionMode {
    /// Tandem asks before a command it does not allow by itself.
    #[default]
    Ask,
    /// Claude Code's auto mode decides and asks only about risky actions.
    Auto,
    /// Nothing asks, and Claude may edit project files outside a takeover.
    Bypass,
}

impl PermissionMode {
    pub const ALL: [PermissionMode; 3] = [
        PermissionMode::Ask,
        PermissionMode::Auto,
        PermissionMode::Bypass,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PermissionMode::Ask => "Ask",
            PermissionMode::Auto => "Auto",
            PermissionMode::Bypass => "Bypass",
        }
    }
}

/// What Send does while Claude works.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WhileWorking {
    /// Claude gets the message in the running turn, at its next step.
    #[default]
    Steer,
    /// The message goes as the next turn once the running one ends.
    Queue,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChatPrefs {
    pub model: String,
    pub effort: Option<String>,
    pub use_my_setup: bool,
    pub permission_mode: PermissionMode,
    pub help_levels: BTreeMap<String, HelpLevel>,
    /// The builder that a new conversation starts with: the last one chosen.
    pub last_builder: Builder,
    pub while_working: WhileWorking,
}

impl Default for ChatPrefs {
    fn default() -> Self {
        ChatPrefs {
            model: DEFAULT_MODEL.into(),
            effort: None,
            use_my_setup: true,
            permission_mode: PermissionMode::Ask,
            help_levels: BTreeMap::new(),
            last_builder: Builder::Me,
            while_working: WhileWorking::Steer,
        }
    }
}

impl ChatPrefs {
    /// The saved level for `language`, or Beginner when none was chosen.
    pub fn help_level(&self, language: &str) -> HelpLevel {
        self.help_levels.get(language).copied().unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Discuss,
    Plan,
    Build,
    Done,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Guided,
    Takeover,
}

/// Who writes the code in a conversation. Tasks saved before this field existed read as `Me`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Builder {
    /// Claude does the work and edits the project's files directly.
    Claude,
    /// The user writes the code with Claude's guidance: the guided flow.
    #[default]
    Me,
}

impl Builder {
    pub const ALL: [Builder; 2] = [Builder::Claude, Builder::Me];

    /// Its name in the Who builds picker, the picker's menu and the Who builds card.
    pub const fn label(self) -> &'static str {
        match self {
            Builder::Claude => "Claude builds",
            Builder::Me => "I build",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepKind {
    CreateFile,
    EditFile,
    RunCommand,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlanStep {
    pub kind: StepKind,
    pub target: String,
    pub summary: String,
    pub language: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    pub goal: String,
    pub done_when: Vec<String>,
    pub steps: Vec<PlanStep>,
}

impl Plan {
    /// Trims and validates a proposed plan; errors are worded for Claude to correct.
    pub fn normalized(self) -> Result<Plan> {
        let goal = self.goal.trim().to_string();
        ensure!(
            within(&goal, MAX_GOAL_CHARS),
            "The plan needs a goal of 1 to {MAX_GOAL_CHARS} characters."
        );
        ensure!(
            (1..=MAX_DONE_WHEN).contains(&self.done_when.len()),
            "The plan needs 1 to {MAX_DONE_WHEN} \"done when\" criteria, not {}.",
            self.done_when.len()
        );
        let mut done_when = Vec::with_capacity(self.done_when.len());
        for (index, criterion) in self.done_when.iter().enumerate() {
            let criterion = criterion.trim();
            ensure!(
                within(criterion, MAX_DONE_WHEN_CHARS),
                "The \"done when\" criterion {} must be 1 to {MAX_DONE_WHEN_CHARS} characters.",
                index + 1
            );
            done_when.push(criterion.to_string());
        }
        ensure!(
            (1..=MAX_STEPS).contains(&self.steps.len()),
            "The plan needs 1 to {MAX_STEPS} steps, not {}.",
            self.steps.len()
        );
        let steps = self
            .steps
            .into_iter()
            .enumerate()
            .map(|(index, step)| step.normalized(index + 1))
            .collect::<Result<Vec<_>>>()?;
        Ok(Plan {
            goal,
            done_when,
            steps,
        })
    }
}

impl PlanStep {
    /// `number` is the 1-based step number used in error messages.
    fn normalized(self, number: usize) -> Result<PlanStep> {
        let summary = self.summary.trim().to_string();
        ensure!(
            within(&summary, MAX_SUMMARY_CHARS),
            "Step {number}: the summary must be 1 to {MAX_SUMMARY_CHARS} characters."
        );
        let target = self.target.trim().to_string();
        ensure!(
            within(&target, MAX_TARGET_CHARS),
            "Step {number}: the target must be 1 to {MAX_TARGET_CHARS} characters."
        );
        let language = match self.kind {
            StepKind::CreateFile | StepKind::EditFile => {
                if normalized_relative(Path::new(&target)).is_err() {
                    bail!(
                        "Step {number}: the target must be a path inside the project, not \"{target}\"."
                    );
                }
                language_for_path(&target)
                    .map(String::from)
                    .unwrap_or_else(|| normalize_language(&self.language))
            }
            StepKind::RunCommand => {
                ensure!(
                    single_line(&target),
                    "Step {number}: the command must be a single line."
                );
                normalize_language(&self.language)
            }
        };
        Ok(PlanStep {
            kind: self.kind,
            target,
            summary,
            language,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BreakdownItem {
    pub part: String,
    pub explanation: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditAction {
    Insert,
    Update,
    Remove,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Placement {
    Before,
    #[default]
    After,
}

/// Where a beginner step's change goes in the step's file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditLocation {
    pub action: EditAction,
    /// 1-based number of the anchor line: the line the new code goes next to (insert),
    /// or the first line to replace or remove.
    pub line: usize,
    /// 1-based number of the last line to replace or remove; `None` means `line` only.
    #[serde(default)]
    pub end_line: Option<usize>,
    /// The text of line `line`; lines are compared after trimming both.
    pub anchor: String,
    /// Insert only: whether the new code goes before or after the anchor line.
    #[serde(default)]
    pub placement: Placement,
}

impl EditLocation {
    /// The 1-based last line of the change.
    pub fn last_line(&self) -> usize {
        match self.action {
            EditAction::Insert => self.line,
            EditAction::Update | EditAction::Remove => {
                self.end_line.unwrap_or(self.line).max(self.line)
            }
        }
    }
}

/// Where a location's lines are in a text now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocatedLines {
    /// 1-based first and last line.
    pub first: usize,
    pub last: usize,
    /// The anchor is not on the recorded line; it was found by its text.
    pub moved: bool,
    /// How many lines of the text equal the anchor.
    pub matches: usize,
}

/// Finds `location` in `text`: on its recorded line when that line is the anchor,
/// otherwise on the matching line nearest to the recorded one (the earlier on a tie).
/// `None` when no line equals the anchor.
pub fn locate(text: &str, location: &EditLocation) -> Option<LocatedLines> {
    let anchor = location.anchor.trim();
    let lines: Vec<&str> = text.lines().collect();
    let matching: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.trim() == anchor)
        .map(|(index, _)| index + 1)
        .collect();
    let first = if matching.contains(&location.line) {
        location.line
    } else {
        *matching
            .iter()
            .min_by_key(|line| (line.abs_diff(location.line), **line))?
    };
    let span = location.last_line() - location.line;
    Some(LocatedLines {
        first,
        last: first.saturating_add(span).min(lines.len()),
        moved: first != location.line,
        matches: matching.len(),
    })
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Guidance {
    pub step: usize,
    pub level: HelpLevel,
    pub summary: String,
    pub why: String,
    pub code: Option<String>,
    pub pseudocode: Option<String>,
    pub command: Option<String>,
    pub breakdown: Vec<BreakdownItem>,
    pub path: Option<String>,
    /// Guidance stored before `location` existed: a line next to where the code goes.
    pub anchor: Option<String>,
    /// Where the change goes, in words. Shown on the card as "Where:".
    #[serde(default, rename = "where")]
    pub where_: Option<String>,
    /// Where a beginner edit goes exactly; "Open file" goes there.
    #[serde(default)]
    pub location: Option<EditLocation>,
}

impl Guidance {
    /// The location to store with this guidance, checked against the step file's current
    /// text. `file` is `None` when the file cannot be read. Only a beginner edit keeps a
    /// location; its line numbers are corrected when the anchor is on one other line.
    /// Errors are worded for Claude to correct.
    pub fn located(&self, step: &PlanStep, file: Option<&str>) -> Result<Option<EditLocation>> {
        if self.level != HelpLevel::Beginner || step.kind != StepKind::EditFile {
            return Ok(None);
        }
        // An empty file has no line to anchor to: the code goes at the top.
        if file.is_some_and(|text| text.trim().is_empty()) {
            return Ok(None);
        }
        let Some(location) = &self.location else {
            ensure!(
                file.is_none(),
                "At the beginner level, say exactly where the change goes: set location to the action (insert, update or remove), line (the number of the line in the file as it is now) and anchor (the exact text of that line)."
            );
            return Ok(None);
        };
        let path = self.path.as_deref().unwrap_or(&step.target);
        let anchor = location.anchor.trim();
        ensure!(
            location.line >= 1,
            "location.line is a line number starting at 1."
        );
        ensure!(
            !anchor.is_empty() && single_line(anchor),
            "location.anchor must be the exact text of line location.line: one line, not empty."
        );
        let insert = location.action == EditAction::Insert;
        let last = if insert {
            location.line
        } else {
            location.end_line.unwrap_or(location.line)
        };
        ensure!(
            last >= location.line,
            "location.end_line must not be before location.line."
        );
        let span = last - location.line;
        let mut located = EditLocation {
            action: location.action,
            line: location.line,
            end_line: (span > 0).then_some(last),
            anchor: anchor.to_owned(),
            placement: if insert {
                location.placement
            } else {
                Placement::After
            },
        };
        let Some(text) = file else {
            return Ok(Some(located));
        };
        let count = text.lines().count();
        let Some(found) = locate(text, &located) else {
            let actual = match text.lines().nth(location.line - 1) {
                Some(line) => format!("Line {} is `{}`.", location.line, line.trim()),
                None => format!("The file has {count} lines."),
            };
            bail!(
                "location.anchor is not a line of {path} as it is now. {actual} Read the file again (read_editor_buffer shows unsaved changes) and give the line number and the exact text of that line."
            );
        };
        ensure!(
            !(found.moved && found.matches > 1),
            "Line {} of {path} is not the anchor, and {} lines match the anchor. Set location.line to the line you mean.",
            location.line,
            found.matches
        );
        ensure!(
            span <= count - found.first,
            "location.end_line is past the end of {path}, which has {count} lines."
        );
        located.line = found.first;
        located.end_line = (span > 0).then_some(found.first + span);
        Ok(Some(located))
    }

    /// Checks that the guidance has the shape its help level promises for this step.
    pub fn check(&self, step: &PlanStep) -> Result<()> {
        ensure!(
            !self.summary.trim().is_empty(),
            "Give a short summary of what to do in this step."
        );
        ensure!(
            !self.why.trim().is_empty(),
            "Explain why in `why`: every level says why the step is done this way."
        );
        if let Some(path) = &self.path {
            ensure!(
                normalized_relative(Path::new(path)).is_ok(),
                "The path must be inside the project, not \"{path}\"."
            );
        }
        let has_code = present(&self.code);
        let has_pseudocode = present(&self.pseudocode);
        let has_breakdown = !self.breakdown.is_empty();
        match step.kind {
            StepKind::RunCommand => {
                let command = self.command.as_deref().unwrap_or_default();
                ensure!(
                    !command.trim().is_empty(),
                    "This step runs a command: put the exact command in `command`."
                );
                ensure!(single_line(command), "The command must be a single line.");
                if self.level == HelpLevel::Beginner {
                    ensure!(
                        has_breakdown,
                        "At the beginner level, explain every token of the command in breakdown."
                    );
                }
            }
            StepKind::CreateFile | StepKind::EditFile => {
                match self.level {
                    HelpLevel::Beginner => ensure!(
                        has_code && has_breakdown,
                        "At the beginner level, give the complete code for this step and a breakdown entry for every keyword, construct and function call."
                    ),
                    HelpLevel::Intermediate => ensure!(
                        has_pseudocode && !has_code,
                        "At the intermediate level, give pseudocode, not the finished code, because the user wants to write it."
                    ),
                    HelpLevel::Expert => ensure!(
                        !has_code && !has_pseudocode && !has_breakdown,
                        "At the expert level, give only a short description and the reason."
                    ),
                }
                ensure!(
                    step.kind != StepKind::EditFile
                        || self.level == HelpLevel::Beginner
                        || present(&self.where_),
                    "Say where the change goes in `where`, in words (for example: in src/cli.rs, inside struct Args, after the verbose field), because at this level the user finds the place themselves."
                );
            }
        }
        ensure!(
            self.breakdown
                .iter()
                .all(|item| !item.part.trim().is_empty() && !item.explanation.trim().is_empty()),
            "Every breakdown entry needs a part and an explanation."
        );
        let block = match step.kind {
            StepKind::RunCommand => self.command.as_deref().map(|text| (text, "command")),
            _ if self.level == HelpLevel::Beginner => {
                self.code.as_deref().map(|text| (text, "code"))
            }
            _ => None,
        };
        if let Some((text, name)) = block {
            let parts: Vec<&str> = self
                .breakdown
                .iter()
                .map(|item| item.part.as_str())
                .collect();
            let missing: Vec<String> = part_spans(text, &parts)
                .iter()
                .zip(&parts)
                .filter(|(spans, _)| spans.is_empty())
                .take(5)
                .map(|(_, part)| format!("`{}`", part.trim()))
                .collect();
            ensure!(
                missing.is_empty(),
                "These breakdown parts are not in the {name}: {}. Copy each part exactly from the {name}, because Tandem shows a part's explanation when the user points at it in the {name}.",
                missing.join(", ")
            );
        }
        Ok(())
    }
}

/// True when the trimmed text has 1 to `max` characters.
fn within(text: &str, max: usize) -> bool {
    (1..=max).contains(&text.chars().count())
}

fn single_line(text: &str) -> bool {
    !text.contains(['\n', '\r'])
}

fn present(text: &Option<String>) -> bool {
    text.as_deref().is_some_and(|text| !text.trim().is_empty())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    pub path: Option<String>,
    pub line: Option<u32>,
    pub problem: String,
    pub why: String,
    pub hint: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CheckResult {
    /// `None` means the whole task against its "done when" criteria.
    pub step: Option<usize>,
    pub passed: bool,
    pub explanation: String,
    pub findings: Vec<Finding>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivityKind {
    Read,
    Search,
    WebSearch,
    WebFetch,
    Command,
    Edit,
    Tool,
}

impl ActivityKind {
    /// Maps the helper's `activity` event kind; unknown kinds show as a tool call.
    pub fn from_wire(kind: &str) -> ActivityKind {
        match kind {
            "read" => ActivityKind::Read,
            "search" => ActivityKind::Search,
            "web_search" => ActivityKind::WebSearch,
            "web_fetch" => ActivityKind::WebFetch,
            "command" => ActivityKind::Command,
            "edit" => ActivityKind::Edit,
            _ => ActivityKind::Tool,
        }
    }
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// One edit of a multi-edit tool call.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditChange {
    pub old: String,
    pub new: String,
}

/// One entry of Claude's todo list.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TodoItem {
    pub content: String,
    /// `pending`, `in_progress` or `completed`.
    pub status: String,
}

/// What a tool call was asked to do, in a shape per tool, as the helper sends it. Paths
/// inside the project are relative to it. `truncated` is set when the helper cut a string
/// (at 20 000 characters) or a list (at 100 entries).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToolDetail {
    Bash {
        #[serde(default)]
        command: String,
        #[serde(default)]
        description: Option<String>,
        #[serde(default, skip_serializing_if = "is_false")]
        truncated: bool,
    },
    Edit {
        #[serde(default)]
        path: String,
        #[serde(default)]
        old: String,
        #[serde(default)]
        new: String,
        #[serde(default)]
        replace_all: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        truncated: bool,
    },
    MultiEdit {
        #[serde(default)]
        path: String,
        #[serde(default)]
        edits: Vec<EditChange>,
        #[serde(default, skip_serializing_if = "is_false")]
        truncated: bool,
    },
    Write {
        #[serde(default)]
        path: String,
        #[serde(default)]
        content: String,
        #[serde(default, skip_serializing_if = "is_false")]
        truncated: bool,
    },
    Read {
        #[serde(default)]
        path: String,
        /// The first line read, when not the start of the file.
        #[serde(default)]
        offset: Option<u64>,
        /// How many lines were read, when not the whole file.
        #[serde(default)]
        limit: Option<u64>,
        #[serde(default, skip_serializing_if = "is_false")]
        truncated: bool,
    },
    Grep {
        #[serde(default)]
        pattern: String,
        #[serde(default)]
        path: Option<String>,
        #[serde(default)]
        glob: Option<String>,
        #[serde(default, skip_serializing_if = "is_false")]
        truncated: bool,
    },
    Glob {
        #[serde(default)]
        pattern: String,
        #[serde(default)]
        path: Option<String>,
        #[serde(default, skip_serializing_if = "is_false")]
        truncated: bool,
    },
    WebSearch {
        #[serde(default)]
        query: String,
        #[serde(default, skip_serializing_if = "is_false")]
        truncated: bool,
    },
    WebFetch {
        #[serde(default)]
        url: String,
        #[serde(default)]
        prompt: Option<String>,
        #[serde(default, skip_serializing_if = "is_false")]
        truncated: bool,
    },
    TodoWrite {
        #[serde(default)]
        todos: Vec<TodoItem>,
        #[serde(default, skip_serializing_if = "is_false")]
        truncated: bool,
    },
    /// A subagent (the Task or Agent tool).
    Agent {
        #[serde(default)]
        description: String,
        #[serde(default)]
        subagent_type: Option<String>,
        #[serde(default, skip_serializing_if = "is_false")]
        truncated: bool,
    },
    /// Any other tool, MCP tools included: its input as JSON text.
    Other {
        #[serde(default)]
        json: String,
        #[serde(default, skip_serializing_if = "is_false")]
        truncated: bool,
    },
}

impl ToolDetail {
    /// Reads a detail without failing: a known shape becomes its variant, any other JSON
    /// object (a tool from a newer helper, or damaged fields) becomes `Other` holding that
    /// object's JSON, and anything else is `None`.
    pub fn from_value(value: Value) -> Option<ToolDetail> {
        if !value.is_object() {
            return None;
        }
        let json = value.to_string();
        Some(serde_json::from_value(value).unwrap_or(ToolDetail::Other {
            json,
            truncated: false,
        }))
    }

    /// Whether the helper cut a string or a list of this detail.
    pub fn truncated(&self) -> bool {
        match self {
            ToolDetail::Bash { truncated, .. }
            | ToolDetail::Edit { truncated, .. }
            | ToolDetail::MultiEdit { truncated, .. }
            | ToolDetail::Write { truncated, .. }
            | ToolDetail::Read { truncated, .. }
            | ToolDetail::Grep { truncated, .. }
            | ToolDetail::Glob { truncated, .. }
            | ToolDetail::WebSearch { truncated, .. }
            | ToolDetail::WebFetch { truncated, .. }
            | ToolDetail::TodoWrite { truncated, .. }
            | ToolDetail::Agent { truncated, .. }
            | ToolDetail::Other { truncated, .. } => *truncated,
        }
    }
}

/// What a tool call returned. Long output keeps its start and end around a line count,
/// and `truncated` says so.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolResult {
    pub output: String,
    pub is_error: bool,
    pub truncated: bool,
}

/// Deserializes an optional field leniently: a value of the wrong shape becomes `None`
/// instead of an error, so one damaged field never makes a whole item or frame unreadable.
pub fn lenient<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    Ok(serde_json::from_value(Value::deserialize(deserializer)?).ok())
}

/// Deserializes an optional tool detail with `ToolDetail::from_value`.
pub fn lenient_detail<'de, D>(deserializer: D) -> Result<Option<ToolDetail>, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(ToolDetail::from_value(Value::deserialize(deserializer)?))
}

/// A file the user attached to a message. Claude gets its content with the message; the
/// transcript keeps only the path and the kind.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    /// The absolute path.
    pub path: String,
    pub kind: AttachmentKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentKind {
    Text,
    Image,
    Pdf,
}

/// A list field read leniently: anything but a list of the right shape is empty.
fn lenient_list<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    Ok(lenient(deserializer)?.unwrap_or_default())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ItemKind {
    User {
        text: String,
        /// The files attached to the message. Items saved before attachments have none, and a
        /// message without any is saved as before.
        #[serde(
            default,
            skip_serializing_if = "Vec::is_empty",
            deserialize_with = "lenient_list"
        )]
        attachments: Vec<Attachment>,
    },
    Assistant {
        text: String,
    },
    /// A tool call. Items saved before tool calls carried details have only `kind` and
    /// `label`; the other fields are `None` there and are left out when saving.
    Activity {
        kind: ActivityKind,
        label: String,
        /// The tool use id.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        /// The tool's name, such as `Bash` or `mcp__brain__brain_search`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tool: Option<String>,
        /// The tool use id of the subagent call that made this call, if any.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent: Option<String>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "lenient_detail"
        )]
        detail: Option<ToolDetail>,
        /// `None` until the call returns; it stays `None` for a call cut off by the end of
        /// its turn.
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "lenient"
        )]
        result: Option<ToolResult>,
    },
    Plan {
        plan: Plan,
    },
    Check {
        result: CheckResult,
    },
    Changes {
        change_set: String,
    },
    Notice {
        text: String,
    },
    Permission {
        title: String,
        detail: String,
        command: Option<String>,
        allowed: Option<bool>,
    },
}

impl ItemKind {
    /// A message from the user with no attachments.
    pub fn user(text: impl Into<String>) -> ItemKind {
        ItemKind::User {
            text: text.into(),
            attachments: Vec::new(),
        }
    }

    /// A tool call known only by its kind and label, as items were saved before tool calls
    /// carried details.
    pub fn activity(kind: ActivityKind, label: impl Into<String>) -> ItemKind {
        ItemKind::Activity {
            kind,
            label: label.into(),
            id: None,
            tool: None,
            parent: None,
            detail: None,
            result: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChatItem {
    pub id: i64,
    pub created_at_ms: i64,
    pub kind: ItemKind,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChatTask {
    pub id: String,
    pub project: String,
    pub title: String,
    pub phase: Phase,
    pub mode: Mode,
    pub plan: Option<Plan>,
    pub current_step: usize,
    pub session_id: String,
    pub session_started: bool,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    /// The user closed the finished task with "Close conversation": its Task complete card
    /// is gone and the task menu lists it as Closed. Its chat stays usable. Tasks saved before
    /// tasks could be closed read as open.
    #[serde(default)]
    pub closed: bool,
    /// Who builds in this conversation. See `Builder`.
    #[serde(default)]
    pub builder: Builder,
}

impl ChatTask {
    pub fn new(project: &str) -> ChatTask {
        let now = now_ms();
        ChatTask {
            id: new_id(),
            project: project.into(),
            title: NEW_TASK_TITLE.into(),
            phase: Phase::Discuss,
            mode: Mode::Guided,
            plan: None,
            current_step: 0,
            // The Agent SDK requires session ids to be UUIDs.
            session_id: new_id(),
            session_started: false,
            created_at_ms: now,
            updated_at_ms: now,
            closed: false,
            builder: Builder::Me,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TaskSummary {
    pub id: String,
    pub title: String,
    pub phase: Phase,
    pub updated_at_ms: i64,
    /// See `ChatTask::closed`.
    #[serde(default)]
    pub closed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TakeoverScope {
    Step(usize),
    /// All steps from this index on.
    Rest(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    Created,
    Modified,
    Deleted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Undecided,
    Kept,
    Undone,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FileChange {
    pub path: String,
    pub kind: ChangeKind,
    pub decision: Decision,
    pub after_hash: Option<String>,
    pub undoable: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeSetStatus {
    Open,
    Review,
    Resolved,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChangeSet {
    pub id: String,
    pub task_id: String,
    pub scope: TakeoverScope,
    pub status: ChangeSetStatus,
    pub files: Vec<FileChange>,
    pub created_at_ms: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_for_path_maps_known_extensions() {
        let cases = [
            ("src/main.rs", Some("rust")),
            ("cmd/server.go", Some("go")),
            ("web/app.ts", Some("typescript")),
            ("web/App.tsx", Some("typescript")),
            ("web/x.mts", Some("typescript")),
            ("web/x.cts", Some("typescript")),
            ("web/app.js", Some("javascript")),
            ("web/App.jsx", Some("javascript")),
            ("web/x.mjs", Some("javascript")),
            ("web/x.cjs", Some("javascript")),
            ("tool.py", Some("python")),
            ("stubs.pyi", Some("python")),
            ("src/Main.java", Some("java")),
            ("run.sh", Some("shell")),
            ("run.bash", Some("shell")),
            ("run.zsh", Some("shell")),
            ("App.swift", Some("swift")),
            ("App.vue", Some("vue")),
            ("App.svelte", Some("svelte")),
            ("index.html", Some("html")),
            ("old.htm", Some("html")),
            ("a.css", Some("css")),
            ("a.scss", Some("css")),
            ("a.less", Some("css")),
            ("README.md", None),
            ("Makefile", None),
            ("", None),
        ];
        for (path, expected) in cases {
            assert_eq!(language_for_path(path), expected, "{path}");
        }
    }

    #[test]
    fn language_for_path_agrees_with_the_language_table() {
        for row in crate::languages::LANGUAGES {
            for extension in row.extensions {
                assert_eq!(
                    language_for_path(&format!("x.{extension}")),
                    row.help,
                    "{}: .{extension}",
                    row.id
                );
            }
        }
    }

    #[test]
    fn normalize_language_trims_lowercases_and_maps_aliases() {
        let cases = [
            ("Rust", "rust"),
            ("  Go ", "go"),
            ("golang", "go"),
            ("ts", "typescript"),
            ("TypeScript", "typescript"),
            ("js", "javascript"),
            ("py", "python"),
            ("Python", "python"),
            ("bash", "shell"),
            ("sh", "shell"),
            ("zsh", "shell"),
            ("Terminal", "shell"),
            ("", "shell"),
            ("   ", "shell"),
            ("tsx", "typescript"),
            ("typescriptreact", "typescript"),
            ("jsx", "javascript"),
            ("javascriptreact", "javascript"),
            ("htm", "html"),
            ("scss", "css"),
            ("less", "css"),
            ("Kotlin", "kotlin"),
        ];
        for (raw, expected) in cases {
            assert_eq!(normalize_language(raw), expected, "{raw:?}");
        }
    }

    #[test]
    fn help_level_defaults_to_beginner_and_returns_the_saved_level() {
        let mut prefs = ChatPrefs::default();
        assert_eq!(prefs.model, DEFAULT_MODEL);
        assert_eq!(prefs.effort, None);
        assert!(prefs.use_my_setup);
        assert_eq!(prefs.help_level("rust"), HelpLevel::Beginner);
        prefs.help_levels.insert("rust".into(), HelpLevel::Expert);
        assert_eq!(prefs.help_level("rust"), HelpLevel::Expert);
        assert_eq!(prefs.help_level("go"), HelpLevel::Beginner);
    }

    #[test]
    fn help_level_labels_and_ids() {
        assert_eq!(
            HelpLevel::ALL.map(HelpLevel::label),
            ["Beginner", "Intermediate", "Expert"]
        );
        assert_eq!(
            HelpLevel::ALL.map(HelpLevel::id),
            ["beginner", "intermediate", "expert"]
        );
    }

    #[test]
    fn permission_mode_defaults_to_ask_and_has_labels() {
        assert_eq!(ChatPrefs::default().permission_mode, PermissionMode::Ask);
        assert_eq!(
            PermissionMode::ALL.map(PermissionMode::label),
            ["Ask", "Auto", "Bypass"]
        );
    }

    #[test]
    fn permission_mode_is_saved_by_its_wire_name() {
        for (mode, wire) in PermissionMode::ALL
            .into_iter()
            .zip(["ask", "auto", "bypass"])
        {
            let json = serde_json::to_string(&mode).unwrap();
            assert_eq!(json, format!("\"{wire}\""));
            assert_eq!(serde_json::from_str::<PermissionMode>(&json).unwrap(), mode);
        }
        let saved_before = serde_json::from_str::<ChatPrefs>(
            r#"{"model":"opus","effort":null,"use_my_setup":false,"help_levels":{}}"#,
        )
        .unwrap();
        assert_eq!(
            saved_before,
            ChatPrefs {
                model: "opus".into(),
                effort: None,
                use_my_setup: false,
                permission_mode: PermissionMode::Ask,
                help_levels: BTreeMap::new(),
                last_builder: Builder::Me,
                while_working: WhileWorking::Steer,
            }
        );
    }

    #[test]
    fn prefs_saved_without_while_working_steer_and_queue_round_trips() {
        let saved_before = serde_json::from_str::<ChatPrefs>(
            r#"{"model":"opus","effort":null,"use_my_setup":false,"help_levels":{}}"#,
        )
        .unwrap();
        assert_eq!(saved_before.while_working, WhileWorking::Steer);
        assert_eq!(ChatPrefs::default().while_working, WhileWorking::Steer);

        let prefs = ChatPrefs {
            while_working: WhileWorking::Queue,
            ..ChatPrefs::default()
        };
        let json = serde_json::to_value(&prefs).unwrap();
        assert_eq!(json["while_working"], "queue");
        assert_eq!(serde_json::from_value::<ChatPrefs>(json).unwrap(), prefs);
    }

    #[test]
    fn activity_kind_from_wire_maps_every_kind_and_unknown_to_tool() {
        let cases = [
            ("read", ActivityKind::Read),
            ("search", ActivityKind::Search),
            ("web_search", ActivityKind::WebSearch),
            ("web_fetch", ActivityKind::WebFetch),
            ("command", ActivityKind::Command),
            ("edit", ActivityKind::Edit),
            ("tool", ActivityKind::Tool),
            ("something_new", ActivityKind::Tool),
        ];
        for (wire, expected) in cases {
            assert_eq!(ActivityKind::from_wire(wire), expected, "{wire}");
        }
    }

    #[test]
    fn untitled_covers_the_old_title() {
        assert!(is_untitled("New conversation"));
        assert!(is_untitled("New task"));
        assert!(!is_untitled("Fix the parser"));
    }

    #[test]
    fn builder_labels_say_who_builds() {
        assert_eq!(Builder::Claude.label(), "Claude builds");
        assert_eq!(Builder::Me.label(), "I build");
    }

    #[test]
    fn new_task_starts_in_discuss_with_uuid_ids() {
        let task = ChatTask::new("/p");
        assert_eq!(task.project, "/p");
        assert_eq!(task.title, NEW_TASK_TITLE);
        assert_eq!(task.phase, Phase::Discuss);
        assert_eq!(task.mode, Mode::Guided);
        assert_eq!(task.plan, None);
        assert_eq!(task.current_step, 0);
        assert!(!task.session_started);
        assert!(uuid::Uuid::parse_str(&task.id).is_ok());
        assert!(uuid::Uuid::parse_str(&task.session_id).is_ok());
        assert_ne!(task.id, task.session_id);
        assert!(!task.closed);
    }

    #[test]
    fn a_task_saved_before_tasks_could_be_closed_still_decodes_open() {
        let saved_before = r#"{"id":"t","project":"/p","title":"Add a --json flag","phase":"done","mode":"guided","plan":null,"current_step":3,"session_id":"s","session_started":true,"created_at_ms":1,"updated_at_ms":2}"#;
        let task: ChatTask = serde_json::from_str(saved_before).unwrap();
        assert_eq!(task.phase, Phase::Done);
        assert!(!task.closed);

        let mut closed = task.clone();
        closed.closed = true;
        let json = serde_json::to_string(&closed).unwrap();
        assert_eq!(serde_json::from_str::<ChatTask>(&json).unwrap(), closed);
    }

    fn step(kind: StepKind, target: &str, language: &str) -> PlanStep {
        PlanStep {
            kind,
            target: target.into(),
            summary: "Do the thing".into(),
            language: language.into(),
        }
    }

    fn plan(steps: Vec<PlanStep>) -> Plan {
        Plan {
            goal: "Print results as JSON when --json is set".into(),
            done_when: vec!["Output parses as JSON".into()],
            steps,
        }
    }

    fn three_steps() -> Vec<PlanStep> {
        vec![
            step(StepKind::EditFile, " src/cli.rs ", "python"),
            step(StepKind::RunCommand, "cargo add serde", "Rust"),
            step(StepKind::CreateFile, "tests/cli.rs", ""),
        ]
    }

    fn message(result: Result<impl std::fmt::Debug>) -> String {
        result.unwrap_err().to_string()
    }

    #[test]
    fn normalized_plan_trims_and_sets_languages() {
        let mut input = plan(three_steps());
        input.goal = "  Print JSON  ".into();
        input.done_when = vec![" parses ".into(), "old output unchanged".into()];
        let plan = input.normalized().unwrap();
        assert_eq!(plan.goal, "Print JSON");
        assert_eq!(plan.done_when, ["parses", "old output unchanged"]);
        assert_eq!(plan.steps.len(), 3);
        assert_eq!(plan.steps[0].target, "src/cli.rs");
        assert_eq!(plan.steps[0].language, "rust");
        assert_eq!(plan.steps[1].target, "cargo add serde");
        assert_eq!(plan.steps[1].language, "rust");
        assert_eq!(plan.steps[2].language, "rust");
    }

    #[test]
    fn normalized_plan_uses_the_given_language_for_unknown_extensions() {
        let plan = plan(vec![step(StepKind::EditFile, "README.md", " Markdown ")])
            .normalized()
            .unwrap();
        assert_eq!(plan.steps[0].language, "markdown");
    }

    #[test]
    fn normalized_plan_rejects_a_missing_goal_or_criteria() {
        let mut input = plan(three_steps());
        input.goal = "   ".into();
        assert!(message(input.normalized()).contains("goal"));

        let mut input = plan(three_steps());
        input.goal = "x".repeat(501);
        assert!(message(input.normalized()).contains("goal"));

        let mut input = plan(three_steps());
        input.done_when = vec![];
        assert!(message(input.normalized()).contains("done when"));

        let mut input = plan(three_steps());
        input.done_when = vec!["ok".into(), " ".into()];
        assert!(message(input.normalized()).contains("done when"));

        let mut input = plan(three_steps());
        input.done_when = vec!["ok".into(); 11];
        assert!(message(input.normalized()).contains("done when"));
    }

    #[test]
    fn normalized_plan_rejects_no_steps_and_too_many_steps() {
        assert!(message(plan(vec![]).normalized()).contains("1 to 40 steps"));
        let many = vec![step(StepKind::EditFile, "src/a.rs", "rust"); 41];
        assert!(message(plan(many).normalized()).contains("1 to 40 steps"));
        let most = vec![step(StepKind::EditFile, "src/a.rs", "rust"); 40];
        assert!(plan(most).normalized().is_ok());
    }

    #[test]
    fn normalized_plan_rejects_targets_outside_the_project() {
        let error = message(
            plan(vec![
                step(StepKind::EditFile, "src/a.rs", "rust"),
                step(StepKind::EditFile, "/etc/hosts", "shell"),
            ])
            .normalized(),
        );
        assert_eq!(
            error,
            "Step 2: the target must be a path inside the project, not \"/etc/hosts\"."
        );
        let error = message(plan(vec![step(StepKind::CreateFile, "../x.rs", "rust")]).normalized());
        assert!(error.starts_with("Step 1: the target must be a path inside the project"));
    }

    #[test]
    fn normalized_plan_rejects_a_multi_line_command_and_bad_summaries() {
        let error = message(
            plan(vec![step(StepKind::RunCommand, "cargo test\nrm -rf /", "")]).normalized(),
        );
        assert!(error.starts_with("Step 1:"), "{error}");
        assert!(error.contains("single line"), "{error}");

        let mut empty_summary = step(StepKind::EditFile, "src/a.rs", "rust");
        empty_summary.summary = " ".into();
        assert!(message(plan(vec![empty_summary]).normalized()).contains("summary"));

        let mut long_summary = step(StepKind::EditFile, "src/a.rs", "rust");
        long_summary.summary = "x".repeat(201);
        assert!(message(plan(vec![long_summary]).normalized()).contains("summary"));

        let empty_target = step(StepKind::RunCommand, "  ", "shell");
        assert!(message(plan(vec![empty_target]).normalized()).contains("target"));
    }

    fn guidance(level: HelpLevel) -> Guidance {
        Guidance {
            step: 0,
            level,
            summary: "Add a json flag field to Args.".into(),
            why: "clap turns each field into a flag.".into(),
            code: None,
            pseudocode: None,
            command: None,
            breakdown: Vec::new(),
            path: Some("src/cli.rs".into()),
            anchor: None,
            where_: Some("in src/cli.rs, inside struct Args, after the last field".into()),
            location: None,
        }
    }

    fn entry(part: &str, explanation: &str) -> BreakdownItem {
        BreakdownItem {
            part: part.into(),
            explanation: explanation.into(),
        }
    }

    fn breakdown() -> Vec<BreakdownItem> {
        vec![entry("#[arg(long)]", "makes the field a --flag")]
    }

    fn file_step() -> PlanStep {
        step(StepKind::EditFile, "src/cli.rs", "rust")
    }

    fn command_step() -> PlanStep {
        step(StepKind::RunCommand, "cargo add serde", "rust")
    }

    #[test]
    fn every_level_must_say_why_and_summarize() {
        for level in HelpLevel::ALL {
            for step in [file_step(), command_step()] {
                let mut g = guidance(level);
                g.why = "  ".into();
                assert!(g.check(&step).is_err(), "{level:?} {step:?}");
                let mut g = guidance(level);
                g.summary = String::new();
                assert!(g.check(&step).is_err(), "{level:?} {step:?}");
            }
        }
    }

    #[test]
    fn beginner_file_guidance_needs_code_and_a_breakdown() {
        let mut g = guidance(HelpLevel::Beginner);
        g.code = Some("#[arg(long)]\njson: bool,".into());
        g.breakdown = breakdown();
        g.check(&file_step()).unwrap();

        let mut missing_code = g.clone();
        missing_code.code = None;
        assert_eq!(
            message(missing_code.check(&file_step())),
            "At the beginner level, give the complete code for this step and a breakdown entry for every keyword, construct and function call."
        );
        let mut missing_breakdown = g.clone();
        missing_breakdown.breakdown.clear();
        assert!(missing_breakdown.check(&file_step()).is_err());
    }

    #[test]
    fn intermediate_file_guidance_needs_pseudocode_and_no_code() {
        let mut g = guidance(HelpLevel::Intermediate);
        g.pseudocode = Some("add a bool field named json marked as a long flag".into());
        g.check(&file_step()).unwrap();
        let mut with_breakdown = g.clone();
        with_breakdown.breakdown = breakdown();
        with_breakdown.check(&file_step()).unwrap();

        let mut missing = g.clone();
        missing.pseudocode = None;
        assert_eq!(
            message(missing.check(&file_step())),
            "At the intermediate level, give pseudocode, not the finished code, because the user wants to write it."
        );
        let mut with_code = g.clone();
        with_code.code = Some("json: bool,".into());
        assert!(with_code.check(&file_step()).is_err());
    }

    #[test]
    fn expert_file_guidance_has_only_a_description_and_reason() {
        let g = guidance(HelpLevel::Expert);
        g.check(&file_step()).unwrap();
        let expected = "At the expert level, give only a short description and the reason.";

        let mut with_code = g.clone();
        with_code.code = Some("json: bool,".into());
        assert_eq!(message(with_code.check(&file_step())), expected);
        let mut with_pseudocode = g.clone();
        with_pseudocode.pseudocode = Some("add a field".into());
        assert_eq!(message(with_pseudocode.check(&file_step())), expected);
        let mut with_breakdown = g.clone();
        with_breakdown.breakdown = breakdown();
        assert_eq!(message(with_breakdown.check(&file_step())), expected);
    }

    #[test]
    fn command_guidance_needs_a_single_line_command_at_every_level() {
        for level in HelpLevel::ALL {
            let mut g = guidance(level);
            g.path = None;
            g.command = Some("cargo add serde".into());
            if level == HelpLevel::Beginner {
                g.breakdown = vec![entry("cargo", "Rust's build tool.")];
            }
            g.check(&command_step()).unwrap();

            let mut missing = g.clone();
            missing.command = None;
            assert!(missing.check(&command_step()).is_err(), "{level:?}");
            let mut blank = g.clone();
            blank.command = Some("  ".into());
            assert!(blank.check(&command_step()).is_err(), "{level:?}");
            let mut multi = g.clone();
            multi.command = Some("cargo add serde\ncargo build".into());
            assert!(multi.check(&command_step()).is_err(), "{level:?}");
        }
    }

    #[test]
    fn beginner_command_guidance_explains_every_token() {
        let mut g = guidance(HelpLevel::Beginner);
        g.command = Some("cargo add serde".into());
        assert_eq!(
            message(g.check(&command_step())),
            "At the beginner level, explain every token of the command in breakdown."
        );
    }

    #[test]
    fn beginner_parts_must_be_in_the_code() {
        let mut g = guidance(HelpLevel::Beginner);
        g.code = Some("#[arg(long)]\njson: bool,".into());
        g.breakdown = vec![
            entry("#[arg(long)]", "makes the field a --flag"),
            entry("Vec<T>", "a growable list"),
        ];
        assert_eq!(
            message(g.check(&file_step())),
            "These breakdown parts are not in the code: `Vec<T>`. Copy each part exactly from the code, because Tandem shows a part's explanation when the user points at it in the code."
        );
        g.breakdown = breakdown();
        g.check(&file_step()).unwrap();
        g.breakdown = vec![entry(
            "#[arg(long)]\n  json: bool,",
            "a long flag named json",
        )];
        g.check(&file_step()).unwrap();
    }

    #[test]
    fn command_parts_must_be_in_the_command_at_every_level() {
        for level in HelpLevel::ALL {
            let mut g = guidance(level);
            g.path = None;
            g.command = Some("cargo add serde".into());
            g.breakdown = vec![entry("cargo", "Rust's build tool.")];
            g.check(&command_step()).unwrap();
            g.breakdown = vec![entry("npm", "Node's package manager.")];
            let error = message(g.check(&command_step()));
            assert!(
                error.contains("not in the command: `npm`"),
                "{level:?}: {error}"
            );
        }
    }

    #[test]
    fn intermediate_parts_need_not_be_in_the_pseudocode() {
        let mut g = guidance(HelpLevel::Intermediate);
        g.pseudocode = Some("add a bool field".into());
        g.breakdown = breakdown();
        g.check(&file_step()).unwrap();
    }

    #[test]
    fn a_breakdown_entry_needs_a_part_and_an_explanation() {
        let expected = "Every breakdown entry needs a part and an explanation.";
        let mut beginner = guidance(HelpLevel::Beginner);
        beginner.code = Some("#[arg(long)]\njson: bool,".into());
        beginner.breakdown = vec![entry("  ", "makes the field a --flag")];
        assert_eq!(message(beginner.check(&file_step())), expected);
        beginner.breakdown = vec![entry("#[arg(long)]", " ")];
        assert_eq!(message(beginner.check(&file_step())), expected);

        let mut intermediate = guidance(HelpLevel::Intermediate);
        intermediate.pseudocode = Some("add a bool field".into());
        intermediate.breakdown = vec![entry("#[arg(long)]", "")];
        assert_eq!(message(intermediate.check(&file_step())), expected);
    }

    #[test]
    fn an_edit_above_the_beginner_level_must_say_where() {
        let expected = "Say where the change goes in `where`, in words (for example: in src/cli.rs, inside struct Args, after the verbose field), because at this level the user finds the place themselves.";
        let mut intermediate = guidance(HelpLevel::Intermediate);
        intermediate.pseudocode = Some("add a bool field".into());
        let expert = guidance(HelpLevel::Expert);
        for g in [intermediate.clone(), expert] {
            g.check(&file_step()).unwrap();
            for missing in [None, Some("  ".to_owned())] {
                let mut without = g.clone();
                without.where_ = missing;
                assert_eq!(message(without.check(&file_step())), expected, "{g:?}");
            }
        }

        let mut beginner = guidance(HelpLevel::Beginner);
        beginner.code = Some("#[arg(long)]\njson: bool,".into());
        beginner.breakdown = breakdown();
        beginner.where_ = None;
        beginner.check(&file_step()).unwrap();

        let mut new_file = intermediate;
        new_file.where_ = None;
        new_file
            .check(&step(StepKind::CreateFile, "tests/cli.rs", "rust"))
            .unwrap();

        for level in HelpLevel::ALL {
            let mut g = guidance(level);
            g.path = None;
            g.where_ = None;
            g.command = Some("cargo add serde".into());
            g.breakdown = vec![entry("cargo", "Rust's build tool.")];
            g.check(&command_step()).unwrap();
        }
    }

    #[test]
    fn guidance_path_must_stay_inside_the_project() {
        let mut g = guidance(HelpLevel::Expert);
        g.path = Some("../outside.rs".into());
        assert!(g.check(&file_step()).is_err());
        g.path = Some("/etc/hosts".into());
        assert!(g.check(&file_step()).is_err());
        g.path = None;
        g.check(&file_step()).unwrap();
    }

    /// `src/cli.rs` of the examples, 7 lines.
    const CLI: &str = "use clap::Parser;\n\n#[derive(Parser)]\npub struct Args {\n    /// The name to greet.\n    pub name: String,\n}\n";

    fn location(
        action: EditAction,
        line: usize,
        end_line: Option<usize>,
        anchor: &str,
    ) -> EditLocation {
        EditLocation {
            action,
            line,
            end_line,
            anchor: anchor.into(),
            placement: Placement::After,
        }
    }

    fn lines(first: usize, last: usize, moved: bool, matches: usize) -> Option<LocatedLines> {
        Some(LocatedLines {
            first,
            last,
            moved,
            matches,
        })
    }

    #[test]
    fn locate_finds_the_recorded_line() {
        let insert = location(EditAction::Insert, 6, None, "pub name: String,");
        assert_eq!(locate(CLI, &insert), lines(6, 6, false, 1));
        let update = location(EditAction::Update, 5, Some(6), "/// The name to greet.");
        assert_eq!(locate(CLI, &update), lines(5, 6, false, 1));
    }

    #[test]
    fn locate_searches_for_a_moved_anchor() {
        let insert = location(EditAction::Insert, 2, None, "pub struct Args {");
        assert_eq!(locate(CLI, &insert), lines(4, 4, true, 1));
        let remove = location(EditAction::Remove, 3, Some(5), "/// The name to greet.");
        assert_eq!(locate(CLI, &remove), lines(5, 7, true, 1));
        let clamped = location(EditAction::Remove, 6, Some(9), "pub name: String,");
        assert_eq!(locate(CLI, &clamped), lines(6, 7, false, 1));
        let huge = location(EditAction::Update, 2, Some(usize::MAX), "pub struct Args {");
        assert_eq!(locate(CLI, &huge), lines(4, 7, true, 1));
    }

    #[test]
    fn locate_takes_the_nearest_of_several_matches() {
        let text = "a\n}\nb\n}\nc\n}\n";
        let at = |line| locate(text, &location(EditAction::Insert, line, None, "}"));
        assert_eq!(at(4), lines(4, 4, false, 3));
        assert_eq!(at(3), lines(2, 2, true, 3));
        assert_eq!(at(5), lines(4, 4, true, 3));
        assert_eq!(at(40), lines(6, 6, true, 3));
    }

    #[test]
    fn locate_is_none_without_a_matching_line() {
        let missing = location(EditAction::Insert, 6, None, "pub age: u8,");
        assert_eq!(locate(CLI, &missing), None);
        let insert = location(EditAction::Insert, 1, None, "pub name: String,");
        assert_eq!(locate("", &insert), None);
    }

    fn located_guidance(level: HelpLevel, location: EditLocation) -> Guidance {
        Guidance {
            location: Some(location),
            ..guidance(level)
        }
    }

    fn insert_at_name() -> EditLocation {
        location(EditAction::Insert, 6, None, "    pub name: String,")
    }

    #[test]
    fn located_keeps_a_location_only_for_a_beginner_edit() {
        for level in [HelpLevel::Intermediate, HelpLevel::Expert] {
            let g = located_guidance(level, insert_at_name());
            assert_eq!(
                g.located(&file_step(), Some(CLI)).unwrap(),
                None,
                "{level:?}"
            );
        }
        let g = located_guidance(HelpLevel::Beginner, insert_at_name());
        let create = step(StepKind::CreateFile, "src/cli.rs", "rust");
        assert_eq!(g.located(&create, Some(CLI)).unwrap(), None);
        assert_eq!(g.located(&command_step(), Some(CLI)).unwrap(), None);
    }

    #[test]
    fn located_verifies_the_anchor_against_the_file() {
        let located = |location: EditLocation| {
            located_guidance(HelpLevel::Beginner, location)
                .located(&file_step(), Some(CLI))
                .unwrap()
                .unwrap()
        };
        assert_eq!(
            located(insert_at_name()),
            location(EditAction::Insert, 6, None, "pub name: String,")
        );
        let moved = located(location(EditAction::Insert, 2, None, "pub struct Args {"));
        assert_eq!(moved.line, 4);
        assert_eq!(moved.end_line, None);

        let update = located(location(
            EditAction::Update,
            5,
            Some(6),
            "/// The name to greet.",
        ));
        assert_eq!((update.line, update.end_line), (5, Some(6)));
        let one_line = located(location(
            EditAction::Update,
            5,
            Some(5),
            "/// The name to greet.",
        ));
        assert_eq!((one_line.line, one_line.end_line), (5, None));
        let insert = located(location(
            EditAction::Insert,
            6,
            Some(9),
            "pub name: String,",
        ));
        assert_eq!((insert.line, insert.end_line), (6, None));

        let mut before = location(EditAction::Update, 6, None, "pub name: String,");
        before.placement = Placement::Before;
        assert_eq!(located(before).placement, Placement::After);
        let mut insert_before = location(EditAction::Insert, 6, None, "pub name: String,");
        insert_before.placement = Placement::Before;
        assert_eq!(located(insert_before).placement, Placement::Before);
    }

    #[test]
    fn located_refuses_what_does_not_match_the_file() {
        let refused = |location: EditLocation, text: &str| {
            message(
                located_guidance(HelpLevel::Beginner, location).located(&file_step(), Some(text)),
            )
        };
        let error = refused(location(EditAction::Insert, 6, None, "pub age: u8,"), CLI);
        assert!(
            error.contains("location.anchor is not a line of src/cli.rs as it is now."),
            "{error}"
        );
        assert!(error.contains("Line 6 is `pub name: String,`."), "{error}");
        let error = refused(location(EditAction::Insert, 40, None, "pub age: u8,"), CLI);
        assert!(error.contains("The file has 7 lines."), "{error}");

        let error = refused(location(EditAction::Insert, 1, None, "}"), "a\n}\nb\n}\n");
        assert!(error.contains("2 lines match the anchor"), "{error}");

        let error = refused(
            location(EditAction::Update, 6, Some(9), "pub name: String,"),
            CLI,
        );
        assert!(
            error.contains("past the end of src/cli.rs, which has 7 lines"),
            "{error}"
        );
        let error = refused(
            location(EditAction::Update, 2, Some(usize::MAX), "pub struct Args {"),
            CLI,
        );
        assert!(
            error.contains("past the end of src/cli.rs, which has 7 lines"),
            "{error}"
        );
        assert_eq!(
            refused(
                location(EditAction::Update, 6, Some(4), "pub name: String,"),
                CLI
            ),
            "location.end_line must not be before location.line."
        );
        assert_eq!(
            refused(
                location(EditAction::Insert, 0, None, "use clap::Parser;"),
                CLI
            ),
            "location.line is a line number starting at 1."
        );
        for anchor in ["  ", "pub name: String,\n}"] {
            let error = refused(location(EditAction::Insert, 6, None, anchor), CLI);
            assert!(
                error.starts_with("location.anchor must be the exact text"),
                "{anchor:?}: {error}"
            );
        }

        let error = message(guidance(HelpLevel::Beginner).located(&file_step(), Some(CLI)));
        assert!(
            error.starts_with("At the beginner level, say exactly where the change goes"),
            "{error}"
        );
    }

    #[test]
    fn located_cannot_verify_an_unreadable_or_empty_file() {
        let unverified = location(EditAction::Insert, 40, Some(41), "  pub age: u8,  ");
        let g = located_guidance(HelpLevel::Beginner, unverified);
        assert_eq!(
            g.located(&file_step(), None).unwrap(),
            Some(location(EditAction::Insert, 40, None, "pub age: u8,"))
        );
        let without = guidance(HelpLevel::Beginner);
        assert_eq!(without.located(&file_step(), None).unwrap(), None);
        for text in ["", "  \n"] {
            assert_eq!(
                g.located(&file_step(), Some(text)).unwrap(),
                None,
                "{text:?}"
            );
            assert_eq!(
                without.located(&file_step(), Some(text)).unwrap(),
                None,
                "{text:?}"
            );
        }
    }

    #[test]
    fn edit_locations_serialize_in_snake_case() {
        let update = location(EditAction::Update, 5, Some(6), "x");
        assert_eq!(
            serde_json::to_value(&update).unwrap(),
            serde_json::json!({"action":"update","line":5,"end_line":6,"anchor":"x","placement":"after"})
        );
        let insert: EditLocation =
            serde_json::from_value(serde_json::json!({"action":"insert","line":1,"anchor":"x"}))
                .unwrap();
        assert_eq!(insert, location(EditAction::Insert, 1, None, "x"));
    }

    #[test]
    fn item_kinds_serialize_with_a_snake_case_type_tag() {
        let item = ItemKind::activity(ActivityKind::WebSearch, "clap");
        let json = serde_json::to_value(&item).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"type":"activity","kind":"web_search","label":"clap"})
        );
        assert_eq!(serde_json::from_value::<ItemKind>(json).unwrap(), item);
    }

    #[test]
    fn an_activity_saved_before_tool_calls_had_details_still_decodes() {
        let old: ItemKind =
            serde_json::from_str(r#"{"type":"activity","kind":"read","label":"x"}"#).unwrap();
        assert_eq!(old, ItemKind::activity(ActivityKind::Read, "x"));
        let ItemKind::Activity {
            id,
            tool,
            parent,
            detail,
            result,
            ..
        } = old
        else {
            panic!("not an activity");
        };
        assert_eq!(
            (id, tool, parent, detail, result),
            (None, None, None, None, None)
        );
    }

    #[test]
    fn a_user_message_without_attachments_saves_as_before() {
        let json = serde_json::to_value(ItemKind::user("hi")).unwrap();
        assert_eq!(json, serde_json::json!({"type":"user","text":"hi"}));
        assert_eq!(
            serde_json::from_value::<ItemKind>(json).unwrap(),
            ItemKind::user("hi")
        );
    }

    #[test]
    fn a_user_message_round_trips_its_attachments() {
        let item = ItemKind::User {
            text: "hi".into(),
            attachments: vec![Attachment {
                path: "/a.txt".into(),
                kind: AttachmentKind::Text,
            }],
        };
        let json = serde_json::to_value(&item).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "type": "user", "text": "hi",
                "attachments": [{"path": "/a.txt", "kind": "text"}]
            })
        );
        assert_eq!(serde_json::from_value::<ItemKind>(json).unwrap(), item);
    }

    #[test]
    fn attachments_of_the_wrong_shape_read_as_none() {
        let item: ItemKind =
            serde_json::from_value(serde_json::json!({"type":"user","text":"hi","attachments":5}))
                .unwrap();
        assert_eq!(item, ItemKind::user("hi"));
    }

    #[test]
    fn an_activity_without_tool_call_fields_saves_as_before() {
        assert_eq!(
            serde_json::to_value(ItemKind::activity(ActivityKind::Command, "ls")).unwrap(),
            serde_json::json!({"type":"activity","kind":"command","label":"ls"})
        );
    }

    fn bash_call() -> ItemKind {
        ItemKind::Activity {
            kind: ActivityKind::Command,
            label: "cargo test".into(),
            id: Some("toolu_1".into()),
            tool: Some("Bash".into()),
            parent: Some("toolu_0".into()),
            detail: Some(ToolDetail::Bash {
                command: "cargo test".into(),
                description: Some("Run tests".into()),
                truncated: false,
            }),
            result: Some(ToolResult {
                output: "ok".into(),
                is_error: true,
                truncated: true,
            }),
        }
    }

    #[test]
    fn an_activity_round_trips_its_tool_call_and_result() {
        let item = bash_call();
        let json = serde_json::to_value(&item).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "type": "activity", "kind": "command", "label": "cargo test",
                "id": "toolu_1", "tool": "Bash", "parent": "toolu_0",
                "detail": {"type": "bash", "command": "cargo test", "description": "Run tests"},
                "result": {"output": "ok", "is_error": true, "truncated": true}
            })
        );
        assert_eq!(serde_json::from_value::<ItemKind>(json).unwrap(), item);
    }

    #[test]
    fn every_tool_detail_shape_round_trips() {
        let details = [
            serde_json::json!({"type": "bash", "command": "ls", "description": null}),
            serde_json::json!({"type": "edit", "path": "a.rs", "old": "x", "new": "y", "replace_all": true}),
            serde_json::json!({"type": "multi_edit", "path": "a.rs", "edits": [{"old": "x", "new": "y"}]}),
            serde_json::json!({"type": "write", "path": "a.rs", "content": "fn main() {}"}),
            serde_json::json!({"type": "read", "path": "a.rs", "offset": 10, "limit": 40}),
            serde_json::json!({"type": "grep", "pattern": "fn", "path": "src", "glob": "*.rs"}),
            serde_json::json!({"type": "glob", "pattern": "**/*.rs", "path": null}),
            serde_json::json!({"type": "web_search", "query": "clap"}),
            serde_json::json!({"type": "web_fetch", "url": "https://docs.rs", "prompt": "sum"}),
            serde_json::json!({"type": "todo_write", "todos": [{"content": "Add it", "status": "in_progress"}]}),
            serde_json::json!({"type": "agent", "description": "Find callers", "subagent_type": "explorer"}),
            serde_json::json!({"type": "other", "json": "{\"q\":1}", "truncated": true}),
        ];
        for json in details {
            let detail = ToolDetail::from_value(json.clone()).expect("a detail");
            assert!(
                !matches!(&detail, ToolDetail::Other { json: other, .. } if other.contains("\"type\"")),
                "{json} fell back to Other"
            );
            let back = serde_json::to_value(&detail).unwrap();
            assert_eq!(
                ToolDetail::from_value(back).as_ref(),
                Some(&detail),
                "{json}"
            );
        }
        assert_eq!(
            ToolDetail::from_value(
                serde_json::json!({"type": "write", "path": "a", "content": "b", "truncated": true})
            )
            .map(|detail| detail.truncated()),
            Some(true)
        );
    }

    #[test]
    fn a_detail_of_an_unknown_or_damaged_shape_keeps_its_json() {
        for json in [
            serde_json::json!({"type": "notebook_edit", "path": "a.ipynb"}),
            serde_json::json!({"type": "bash", "command": 5}),
            serde_json::json!({"command": "ls"}),
        ] {
            assert_eq!(
                ToolDetail::from_value(json.clone()),
                Some(ToolDetail::Other {
                    json: json.to_string(),
                    truncated: false
                }),
                "{json}"
            );
        }
        assert_eq!(ToolDetail::from_value(serde_json::json!("text")), None);
        assert_eq!(ToolDetail::from_value(serde_json::Value::Null), None);
    }

    #[test]
    fn missing_detail_fields_take_their_defaults() {
        assert_eq!(
            ToolDetail::from_value(serde_json::json!({"type": "edit"})),
            Some(ToolDetail::Edit {
                path: String::new(),
                old: String::new(),
                new: String::new(),
                replace_all: false,
                truncated: false,
            })
        );
    }

    #[test]
    fn a_damaged_result_or_detail_never_makes_history_unreadable() {
        let item: ItemKind = serde_json::from_value(serde_json::json!({
            "type": "activity", "kind": "tool", "label": "x", "id": "toolu_1",
            "detail": "not an object", "result": {"output": 5}
        }))
        .unwrap();
        let ItemKind::Activity {
            id, detail, result, ..
        } = item
        else {
            panic!("not an activity");
        };
        assert_eq!(id.as_deref(), Some("toolu_1"));
        assert_eq!(detail, None);
        assert_eq!(result, None);
    }
}
