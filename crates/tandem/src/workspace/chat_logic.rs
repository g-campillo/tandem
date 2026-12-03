//! Pure decisions behind the workspace's chat and bottom panels, kept free of GPUI so they
//! are tested directly.

use crate::conversations::ConversationActivity;
use std::ops::Range;
use std::path::Path;
use tandem_claude::view::{BlockKind, ChatTabFacts, OpenJump};
use tandem_core::chat::{
    CheckResult, EditAction, Finding, HELP_LANGUAGES, Phase, Placement, locate,
};

/// The tabs of the panel below the editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BottomTab {
    Terminal,
    Problems,
}

/// The bottom panel after a click on `clicked`: clicking the visible tab hides the panel,
/// clicking any other tab (or any tab while the panel is hidden) shows that tab.
pub fn next_bottom(current: Option<BottomTab>, clicked: BottomTab) -> Option<BottomTab> {
    if current == Some(clicked) {
        None
    } else {
        Some(clicked)
    }
}

/// Where the keyboard focus goes when the bottom panel changes from `before` to `after`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelFocus {
    /// Into the terminal: the change showed it.
    Terminal,
    /// Back to the editor: the change hid the terminal while it had the focus.
    Editor,
    /// Where it is.
    Stay,
}

/// Where the focus goes when the bottom panel changes from `before` to `after` while
/// the terminal has the focus (`terminal_focused`) or not.
pub fn panel_focus(
    before: Option<BottomTab>,
    after: Option<BottomTab>,
    terminal_focused: bool,
) -> PanelFocus {
    let terminal = Some(BottomTab::Terminal);
    if after == terminal && before != terminal {
        PanelFocus::Terminal
    } else if before == terminal && after != terminal && terminal_focused {
        PanelFocus::Editor
    } else {
        PanelFocus::Stay
    }
}

/// The two views of the chat panel while the task has a build card.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChatTab {
    /// The transcript, with the card's one-line bar above the message box.
    #[default]
    Chat,
    /// The build card, filling the panel between the tabs and the composer.
    Step,
}

/// What the chat panel keeps between state changes to pick its tab. Window state: it is
/// never saved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TabMemory {
    /// The tab shown while the task has a build card.
    pub tab: ChatTab,
    /// The last step whose guidance the chat showed.
    pub shown: Option<usize>,
    /// The last step the chat saw Claude prepare guidance for.
    pub asked: Option<usize>,
    /// Whether Claude answered in the transcript at the last change.
    pub answering: bool,
    /// The permission Claude waited on at the last change.
    pub permission: Option<i64>,
}

/// The tab memory after a state change with `facts`; `task_changed` when the chat now
/// shows another task, or its first.
///
/// Opening or switching a task shows the Chat tab, and the guidance it already has
/// counts as shown. A new permission request, or Claude starting to answer in the
/// transcript (a message, Check my work, a takeover, a commit), shows the Chat tab, where
/// that happens. Guidance that Claude prepared for a step whose guidance the chat has not
/// shown yet shows the Step tab, so the verdict on the last step stays in view until the
/// next one is ready. Guidance for the same step again (a new help level, "Guide me through
/// this step") and guidance that appears without a Guidance turn (stored guidance
/// published after a task opens) keep the tab. Guidance for a new step that
/// arrives while a takeover's changed files wait for Keep or Undo also keeps the tab, so the
/// Keep and Undo card stays in view; the bar opens the step when the user is ready (user
/// decision). Anything else keeps the tab the user picked.
pub fn tab_memory_after(memory: TabMemory, task_changed: bool, facts: ChatTabFacts) -> TabMemory {
    if task_changed {
        return TabMemory {
            tab: ChatTab::Chat,
            shown: facts.guided,
            asked: facts.preparing,
            answering: facts.answering,
            permission: facts.permission,
        };
    }
    let asked = facts.preparing.or(memory.asked);
    let new_permission = facts.permission.is_some() && facts.permission != memory.permission;
    let started_answering = facts.answering && !memory.answering;
    let new_guidance = facts
        .guided
        .is_some_and(|step| memory.shown != Some(step) && asked == Some(step));
    let tab = if new_permission || started_answering {
        ChatTab::Chat
    } else if new_guidance && !facts.reviewing {
        ChatTab::Step
    } else {
        memory.tab
    };
    TabMemory {
        tab,
        shown: facts.guided.or(memory.shown),
        asked,
        answering: facts.answering,
        permission: facts.permission,
    }
}

/// Whether a scroll area shows the very end of its content. `offset` is how far it
/// is scrolled (GPUI's y offset: 0 at the top, more negative further down) and `max` the
/// furthest it can scroll, from its last layout (0 when everything fits). A wheel can
/// carry the offset past the end until the next layout clamps it, so past the end
/// counts too. The hundredth of a pixel only absorbs GPUI rounding `max` to two
/// decimals: any scroll up, however small, leaves the bottom.
pub fn scrolled_to_bottom(offset: f32, max: f32) -> bool {
    -offset >= max - 0.01
}

/// The rows of Settings' "Help level per language", as (language id, label): every
/// language in `HELP_LANGUAGES`, then each other language that has a saved level.
pub fn help_languages<'a>(saved: impl IntoIterator<Item = &'a str>) -> Vec<(String, String)> {
    let mut rows: Vec<(String, String)> = HELP_LANGUAGES
        .iter()
        .map(|(id, label)| ((*id).to_owned(), (*label).to_owned()))
        .collect();
    for language in saved {
        if !language.is_empty() && !rows.iter().any(|(id, _)| id == language) {
            let mut letters = language.chars();
            let label = letters
                .next()
                .map(|first| first.to_uppercase().chain(letters).collect())
                .unwrap_or_default();
            rows.push((language.to_owned(), label));
        }
    }
    rows
}

/// The title of a check card: Claude's verdict on one step or on the whole task.
pub fn check_title(result: &CheckResult) -> String {
    match (result.step, result.passed) {
        (Some(step), true) => format!("Step {} looks right", step + 1),
        (Some(step), false) => format!("Step {} needs changes", step + 1),
        (None, true) => "The task meets its \"done when\" criteria".into(),
        (None, false) => "Not done yet".into(),
    }
}

/// Where a task is, as the task menu shows it: its phase, or "Closed" once the user closed
/// the finished task.
pub fn task_status(phase: Phase, closed: bool) -> &'static str {
    if closed {
        return "Closed";
    }
    match phase {
        Phase::Discuss => "Discuss",
        Phase::Plan => "Plan",
        Phase::Build => "Build",
        Phase::Done => "Done",
    }
}

/// How many characters of a task's title a row of the task menu shows: a short name fits
/// whole, and a longer one cut with "…" still leaves room for the status.
pub const TASK_MENU_TITLE_CHARS: usize = 40;

/// `text` when it has at most `max` characters; otherwise its first `max` characters,
/// without the spaces they end in, and "…".
pub fn ellipsize(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}…", text[..end].trim_end()),
        None => text.to_owned(),
    }
}

/// One task in the task menu: its title, cut to 40 characters with "…", then where it
/// is, so a long title never pushes the status out of the menu, then "working" while a
/// turn runs or "waiting for you" while a permission card waits (which wins). The task
/// button's accessible name keeps the whole title (`task_menu_name`).
pub fn task_menu_label(
    title: &str,
    phase: Phase,
    closed: bool,
    activity: ConversationActivity,
) -> String {
    let doing = if activity.waiting {
        " · waiting for you"
    } else if activity.running {
        " · working"
    } else {
        ""
    };
    format!(
        "{} · {}{doing}",
        ellipsize(title, TASK_MENU_TITLE_CHARS),
        task_status(phase, closed)
    )
}

/// Why the window stays open while Claude works in `running` conversations.
pub fn still_working_on_close(running: usize) -> String {
    if running == 1 {
        "Claude is still working in 1 conversation. Stop it before closing.".to_owned()
    } else {
        format!("Claude is still working in {running} conversations. Stop them before closing.")
    }
}

/// The accessible name of the task button in the chat header, given the active task's
/// title, phase and whether it is closed: it says the button opens the task menu and,
/// because the header shows no phase, where the task is.
pub fn task_menu_name(task: Option<(&str, Phase, bool)>) -> String {
    match task {
        Some((title, phase, closed)) => {
            format!("Task menu: {title} ({})", task_status(phase, closed))
        }
        None => "Task menu".to_owned(),
    }
}

/// The first line of a finding on a check card: `<path>:<line>  <problem>`, leaving out
/// the parts the finding does not have.
pub fn finding_label(finding: &Finding) -> String {
    match (&finding.path, finding.line) {
        (Some(path), Some(line)) => format!("{path}:{line}  {}", finding.problem),
        (Some(path), None) => format!("{path}  {}", finding.problem),
        (None, _) => finding.problem.clone(),
    }
}

/// The explained part of the step card's code that is under the pointer.
#[derive(Clone, Debug, PartialEq)]
pub struct CodeHover {
    /// The step's index in the plan.
    pub step: usize,
    pub block: BlockKind,
    /// Index into the block's `parts`.
    pub part: usize,
    /// Where the pointer was, in window pixels, when it reached the part.
    pub x: f32,
    pub y: f32,
}

/// The hover after the pointer moved over `part` of the block (`step`, `block`), or off
/// every part of it (`None`). Returns `None` when nothing changes: the same part keeps
/// its first position, and leaving a block that is not the hovered one clears nothing.
pub fn hover_after(
    current: Option<&CodeHover>,
    step: usize,
    block: BlockKind,
    part: Option<usize>,
    x: f32,
    y: f32,
) -> Option<Option<CodeHover>> {
    let same_block = current.is_some_and(|hover| hover.step == step && hover.block == block);
    match part {
        Some(part) if same_block && current.is_some_and(|hover| hover.part == part) => None,
        Some(part) => Some(Some(CodeHover {
            step,
            block,
            part,
            x,
            y,
        })),
        None if same_block => Some(None),
        None => None,
    }
}

/// The 1-based number of the first line of `text` that contains `anchor` (trimmed), so
/// "Open file" can put the cursor where a step's code goes. `None` for an empty anchor or
/// when no line contains it.
pub fn anchor_line(text: &str, anchor: &str) -> Option<usize> {
    let anchor = anchor.trim();
    if anchor.is_empty() {
        return None;
    }
    text.lines()
        .position(|line| line.contains(anchor))
        .map(|index| index + 1)
}

/// The (start, end of the line's text) byte offsets of every line of `text`.
pub fn line_bounds(text: &str) -> Vec<(usize, usize)> {
    let mut bounds = Vec::new();
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        let content = line.strip_suffix('\n').unwrap_or(line);
        let content = content.strip_suffix('\r').unwrap_or(content);
        bounds.push((start, start + content.len()));
        start += line.len();
    }
    bounds
}

/// What "Open file" does in the editor once the file is open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reveal {
    /// Focus the editor and leave the cursor where it is.
    Focus,
    /// Put the cursor at this byte offset.
    Cursor(usize),
    /// Select this byte range, with the cursor at its start.
    Select(Range<usize>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RevealPlan {
    pub reveal: Reveal,
    /// The status bar text and whether it is an error.
    pub message: Option<(String, bool)>,
}

/// Where "Open file" goes in `text`, the current text of the file at `path`.
pub fn reveal_plan(text: &str, path: &str, jump: &OpenJump) -> RevealPlan {
    let quiet = |reveal| RevealPlan {
        reveal,
        message: None,
    };
    let location = match jump {
        OpenJump::None => return quiet(Reveal::Focus),
        OpenJump::LegacyAnchor(anchor) => {
            return quiet(match anchor_line(text, anchor) {
                Some(line) => Reveal::Cursor(line_bounds(text)[line - 1].0),
                None => Reveal::Focus,
            });
        }
        OpenJump::Location(location) => location,
    };
    let Some(found) = locate(text, location) else {
        return RevealPlan {
            reveal: Reveal::Cursor(0),
            message: Some((
                format!(
                    "{path} changed since Claude prepared this step and the line it named is gone. Opened at the top."
                ),
                true,
            )),
        };
    };
    let bounds = line_bounds(text);
    let (first, last) = (found.first, found.last);
    let (start, end) = bounds[first - 1];
    let (_, last_end) = bounds[last - 1];
    let (reveal, message) = match (location.action, location.placement) {
        (EditAction::Insert, Placement::After) => (
            Reveal::Cursor(end),
            format!("Insert the new code after line {first}."),
        ),
        (EditAction::Insert, Placement::Before) => (
            Reveal::Cursor(start),
            format!("Insert the new code before line {first}."),
        ),
        (EditAction::Update, _) => (
            Reveal::Select(start..last_end),
            if first == last {
                format!("Replace the selected line ({first}).")
            } else {
                format!("Replace the selected lines ({first}–{last}).")
            },
        ),
        (EditAction::Remove, _) => {
            let next = bounds.get(last).map_or(text.len(), |(start, _)| *start);
            (
                Reveal::Select(start..next),
                if first == last {
                    format!("Delete the selected line ({first}).")
                } else {
                    format!("Delete the selected lines ({first}–{last}).")
                },
            )
        }
    };
    let message = if found.moved {
        format!(
            "{message} {path} changed since Claude prepared this step, so check that this is the right place."
        )
    } else {
        message
    };
    RevealPlan {
        reveal,
        message: Some((message, false)),
    }
}

/// What a takeover needs to know about one open editor tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabFacts {
    pub path: String,
    pub dirty: bool,
    /// The buffer was never written to disk (`document.base_hash` is `None`).
    pub never_saved: bool,
    pub empty: bool,
    /// The file changed on disk under the buffer.
    pub conflict: bool,
    pub read_only: bool,
    /// A save of this tab is still running.
    pub saving: bool,
}

/// How the open buffers get onto disk before Claude takes over, since Claude edits the
/// files there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SavePlan {
    /// Nothing is unsaved: Claude can start.
    Ready,
    /// Claude cannot start yet; the message says why.
    Blocked(String),
    /// Save the tabs in `save` and close the ones in `close`, then start Claude.
    Save {
        save: Vec<String>,
        close: Vec<String>,
    },
}

/// The save plan for the open tabs. A running save, or an unsaved buffer that cannot be
/// written (its file changed on disk, or is read-only), blocks the takeover. A new buffer
/// that is still empty is closed instead of saved, because saving it would create an empty
/// file; every other unsaved buffer is saved.
pub fn takeover_save_plan(tabs: &[TabFacts]) -> SavePlan {
    if tabs.iter().any(|tab| tab.saving) {
        return SavePlan::Blocked("Wait for the current save to finish.".into());
    }
    let dirty = || tabs.iter().filter(|tab| tab.dirty);
    if let Some(tab) = dirty().find(|tab| tab.conflict) {
        return SavePlan::Blocked(format!(
            "{} changed on disk. Resolve that before Claude takes over.",
            tab.path
        ));
    }
    if let Some(tab) = dirty().find(|tab| tab.read_only) {
        return SavePlan::Blocked(format!(
            "{} is read-only, so your changes cannot be saved before the takeover.",
            tab.path
        ));
    }
    if dirty().next().is_none() {
        return SavePlan::Ready;
    }
    let (close, save): (Vec<&TabFacts>, Vec<&TabFacts>) =
        dirty().partition(|tab| tab.never_saved && tab.empty);
    let paths = |tabs: Vec<&TabFacts>| tabs.into_iter().map(|tab| tab.path.clone()).collect();
    SavePlan::Save {
        save: paths(save),
        close: paths(close),
    }
}

/// Whether the git branch `read`, which the host read for the project at `host`, replaces
/// `shown`, the branch of a conversation view that shows a conversation of `project`. It
/// does only for that project, and only when it differs, so the build card's git actions
/// follow a repository that is created or removed while the conversation shows.
pub fn host_branch_replaces(
    project: Option<&Path>,
    shown: Option<&str>,
    host: &Path,
    read: Option<&str>,
) -> bool {
    project == Some(host) && shown != read
}

#[cfg(test)]
mod tests {
    use super::*;
    use tandem_core::chat::EditLocation;

    #[test]
    fn task_menu_name_names_the_menu_the_task_and_its_phase() {
        let cases = [
            (
                Some(("New task", Phase::Discuss, false)),
                "Task menu: New task (Discuss)",
            ),
            (
                Some(("Add a --json flag to the CLI", Phase::Plan, false)),
                "Task menu: Add a --json flag to the CLI (Plan)",
            ),
            (
                Some(("Fix the parser", Phase::Build, false)),
                "Task menu: Fix the parser (Build)",
            ),
            (
                Some(("Fix the parser", Phase::Done, false)),
                "Task menu: Fix the parser (Done)",
            ),
            (
                Some(("Fix the parser", Phase::Done, true)),
                "Task menu: Fix the parser (Closed)",
            ),
            (None, "Task menu"),
        ];
        for (task, expected) in cases {
            assert_eq!(task_menu_name(task), expected, "{task:?}");
        }
    }

    #[test]
    fn a_closed_task_shows_closed_instead_of_its_phase() {
        assert_eq!(task_status(Phase::Done, false), "Done");
        assert_eq!(task_status(Phase::Done, true), "Closed");
        assert_eq!(task_status(Phase::Build, false), "Build");
    }

    #[test]
    fn task_menu_name_keeps_a_long_title_whole() {
        let title = "é".repeat(60);
        assert_eq!(
            task_menu_name(Some((&title, Phase::Plan, false))),
            format!("Task menu: {title} (Plan)")
        );
    }

    #[test]
    fn ellipsize_cuts_text_longer_than_max_characters_and_adds_an_ellipsis() {
        assert_eq!(ellipsize("Fix the parser", 40), "Fix the parser");
        assert_eq!(ellipsize("abcd", 4), "abcd");
        assert_eq!(ellipsize("abcde", 4), "abcd…");
        assert_eq!(ellipsize("", 4), "");
    }

    #[test]
    fn ellipsize_drops_the_spaces_a_cut_ends_in() {
        assert_eq!(ellipsize("abc def", 4), "abc…");
    }

    #[test]
    fn ellipsize_counts_characters_not_bytes() {
        assert_eq!(
            ellipsize(&"é".repeat(41), 40),
            format!("{}…", "é".repeat(40))
        );
        assert_eq!(ellipsize(&"é".repeat(40), 40), "é".repeat(40));
    }

    #[test]
    fn task_menu_label_shows_a_short_title_whole_and_its_status() {
        let idle = ConversationActivity::default();
        assert_eq!(
            task_menu_label("Fix the parser", Phase::Build, false, idle),
            "Fix the parser · Build"
        );
        let forty = "a".repeat(40);
        assert_eq!(
            task_menu_label(&forty, Phase::Discuss, false, idle),
            format!("{forty} · Discuss")
        );
    }

    #[test]
    fn task_menu_label_cuts_a_long_title_to_40_characters_before_the_status() {
        let title = "Add a --json flag to the CLI (Claude did step 1)";
        assert_eq!(title.chars().count(), 48);
        let idle = ConversationActivity::default();
        assert_eq!(
            task_menu_label(title, Phase::Build, false, idle),
            "Add a --json flag to the CLI (Claude did… · Build"
        );
        let sixty = "b".repeat(60);
        assert_eq!(
            task_menu_label(&sixty, Phase::Done, true, idle),
            format!("{}… · Closed", "b".repeat(40))
        );
    }

    const WORKING: ConversationActivity = ConversationActivity {
        running: true,
        waiting: false,
    };
    const WAITING: ConversationActivity = ConversationActivity {
        running: false,
        waiting: true,
    };

    #[test]
    fn task_menu_label_says_whether_claude_works_or_waits_for_you() {
        let cases = [
            (ConversationActivity::default(), "Fix the parser · Build"),
            (WORKING, "Fix the parser · Build · working"),
            (WAITING, "Fix the parser · Build · waiting for you"),
        ];
        for (activity, expected) in cases {
            assert_eq!(
                task_menu_label("Fix the parser", Phase::Build, false, activity),
                expected,
                "{activity:?}"
            );
        }
    }

    #[test]
    fn task_menu_label_says_waiting_for_you_when_claude_also_works() {
        let both = ConversationActivity {
            running: true,
            waiting: true,
        };
        assert_eq!(
            task_menu_label("Fix the parser", Phase::Build, false, both),
            "Fix the parser · Build · waiting for you"
        );
    }

    #[test]
    fn task_menu_label_cuts_a_long_title_to_40_characters_before_the_activity() {
        let sixty = "b".repeat(60);
        assert_eq!(
            task_menu_label(&sixty, Phase::Discuss, false, WORKING),
            format!("{}… · Discuss · working", "b".repeat(40))
        );
        assert_eq!(
            task_menu_label(&sixty, Phase::Plan, false, WAITING),
            format!("{}… · Plan · waiting for you", "b".repeat(40))
        );
    }

    #[test]
    fn closing_names_how_many_conversations_claude_still_works_in() {
        assert_eq!(
            still_working_on_close(1),
            "Claude is still working in 1 conversation. Stop it before closing."
        );
        assert_eq!(
            still_working_on_close(3),
            "Claude is still working in 3 conversations. Stop them before closing."
        );
    }

    #[test]
    fn scrolled_to_bottom_is_true_at_the_end_and_past_it() {
        // Everything fits.
        assert!(scrolled_to_bottom(0., 0.));
        // Exactly at the end.
        assert!(scrolled_to_bottom(-500., 500.));
        // A wheel past the end, before the next layout clamps it.
        assert!(scrolled_to_bottom(-530., 500.));
        // GPUI's rounding.
        assert!(scrolled_to_bottom(-499.995, 500.));
        assert!(scrolled_to_bottom(-0.004, 0.));
    }

    #[test]
    fn scrolled_to_bottom_is_false_once_scrolled_up_even_slightly() {
        // Half a pixel up, so a slow trackpad scroll stops following.
        assert!(!scrolled_to_bottom(-499.5, 500.));
        assert!(!scrolled_to_bottom(-400., 500.));
        // At the top of a long transcript.
        assert!(!scrolled_to_bottom(0., 500.));
    }

    #[test]
    fn next_bottom_hides_the_visible_tab_and_shows_any_other() {
        use BottomTab::{Problems, Terminal};
        let cases = [
            (None, Terminal, Some(Terminal)),
            (None, Problems, Some(Problems)),
            (Some(Terminal), Terminal, None),
            (Some(Problems), Problems, None),
            (Some(Terminal), Problems, Some(Problems)),
            (Some(Problems), Terminal, Some(Terminal)),
        ];
        for (current, clicked, expected) in cases {
            assert_eq!(
                next_bottom(current, clicked),
                expected,
                "{current:?} clicked {clicked:?}"
            );
        }
    }

    #[test]
    fn panel_focus_moves_into_a_shown_terminal_and_out_of_a_hidden_focused_one() {
        use BottomTab::{Problems, Terminal};
        let cases = [
            (None, Some(Terminal), false, PanelFocus::Terminal),
            (Some(Problems), Some(Terminal), false, PanelFocus::Terminal),
            (Some(Problems), Some(Terminal), true, PanelFocus::Terminal),
            (Some(Terminal), None, true, PanelFocus::Editor),
            (Some(Terminal), Some(Problems), true, PanelFocus::Editor),
            (Some(Terminal), None, false, PanelFocus::Stay),
            (Some(Terminal), Some(Problems), false, PanelFocus::Stay),
            (None, Some(Problems), false, PanelFocus::Stay),
            (Some(Problems), None, true, PanelFocus::Stay),
            (Some(Terminal), Some(Terminal), true, PanelFocus::Stay),
        ];
        for (before, after, terminal_focused, expected) in cases {
            assert_eq!(
                panel_focus(before, after, terminal_focused),
                expected,
                "{before:?} to {after:?}, terminal focused: {terminal_focused}"
            );
        }
    }

    /// Facts with only the step the card guides and the step Claude prepares guidance for.
    fn guidance_facts(guided: Option<usize>, preparing: Option<usize>) -> ChatTabFacts {
        ChatTabFacts {
            guided,
            preparing,
            ..Default::default()
        }
    }

    #[test]
    fn opening_or_switching_a_task_shows_the_chat_tab_and_counts_its_guidance_as_shown() {
        let before = TabMemory {
            tab: ChatTab::Step,
            shown: Some(0),
            asked: Some(0),
            ..Default::default()
        };
        let opened = tab_memory_after(before, true, guidance_facts(Some(2), None));
        assert_eq!(
            opened,
            TabMemory {
                tab: ChatTab::Chat,
                shown: Some(2),
                asked: None,
                answering: false,
                permission: None,
            }
        );
        assert_eq!(
            tab_memory_after(opened, false, guidance_facts(Some(2), None)).tab,
            ChatTab::Chat,
            "the guidance the task opened with counts as shown"
        );
    }

    #[test]
    fn stored_guidance_that_appears_after_a_task_opens_keeps_the_chat_tab() {
        let opened = tab_memory_after(TabMemory::default(), true, ChatTabFacts::default());
        let after = tab_memory_after(opened, false, guidance_facts(Some(0), None));
        assert_eq!(after.tab, ChatTab::Chat);
        assert_eq!(after.shown, Some(0));
    }

    #[test]
    fn guidance_claude_prepared_for_a_new_step_shows_the_step_tab() {
        let memory = TabMemory {
            shown: Some(0),
            asked: Some(0),
            ..Default::default()
        };
        let preparing = tab_memory_after(memory, false, guidance_facts(None, Some(1)));
        assert_eq!(preparing.tab, ChatTab::Chat, "while Claude prepares it");
        assert_eq!(preparing.asked, Some(1));
        assert_eq!(
            tab_memory_after(preparing, false, guidance_facts(Some(1), Some(1))).tab,
            ChatTab::Step,
            "once it arrives"
        );

        let cases = [
            (
                "the Guidance turn ended before the chat saw the guidance",
                TabMemory {
                    asked: Some(1),
                    ..memory
                },
                guidance_facts(Some(1), None),
            ),
            (
                "the turn and its guidance first show in the same change",
                memory,
                guidance_facts(Some(1), Some(1)),
            ),
        ];
        for (case, memory, facts) in cases {
            assert_eq!(
                tab_memory_after(memory, false, facts).tab,
                ChatTab::Step,
                "{case}"
            );
        }
    }

    #[test]
    fn guidance_for_the_same_step_again_keeps_the_tab() {
        let memory = TabMemory {
            shown: Some(1),
            asked: Some(1),
            ..Default::default()
        };
        let preparing = tab_memory_after(memory, false, guidance_facts(None, Some(1)));
        assert_eq!(
            preparing.tab,
            ChatTab::Chat,
            "while the guidance is cleared"
        );
        assert_eq!(
            tab_memory_after(preparing, false, guidance_facts(Some(1), None)).tab,
            ChatTab::Chat,
            "once it is back"
        );
    }

    #[test]
    fn guidance_from_a_chat_turn_keeps_the_tab() {
        for tab in [ChatTab::Chat, ChatTab::Step] {
            let memory = TabMemory {
                tab,
                shown: Some(0),
                asked: Some(0),
                answering: true,
                ..Default::default()
            };
            let facts = ChatTabFacts {
                guided: Some(1),
                answering: true,
                ..Default::default()
            };
            assert_eq!(tab_memory_after(memory, false, facts).tab, tab, "{tab:?}");
        }
    }

    #[test]
    fn claude_starting_to_answer_in_the_transcript_shows_the_chat_tab() {
        let answering = ChatTabFacts {
            answering: true,
            ..Default::default()
        };
        let cases = [
            ("Claude starts to answer", false, ChatTab::Chat),
            (
                "the user went back to Step during the turn",
                true,
                ChatTab::Step,
            ),
        ];
        for (case, was_answering, expected) in cases {
            let memory = TabMemory {
                tab: ChatTab::Step,
                answering: was_answering,
                ..Default::default()
            };
            assert_eq!(
                tab_memory_after(memory, false, answering).tab,
                expected,
                "{case}"
            );
        }
    }

    #[test]
    fn a_guidance_turn_keeps_the_tab() {
        for tab in [ChatTab::Chat, ChatTab::Step] {
            let memory = TabMemory {
                tab,
                shown: Some(1),
                asked: Some(1),
                ..Default::default()
            };
            assert_eq!(
                tab_memory_after(memory, false, guidance_facts(None, Some(1))).tab,
                tab,
                "{tab:?}"
            );
        }
    }

    #[test]
    fn a_new_permission_request_shows_the_chat_tab() {
        let cases = [
            ("a new request", None, Some(7), ChatTab::Chat),
            ("the same request", Some(7), Some(7), ChatTab::Step),
            ("the request answered", Some(7), None, ChatTab::Step),
        ];
        for (case, before, permission, expected) in cases {
            let memory = TabMemory {
                tab: ChatTab::Step,
                answering: true,
                permission: before,
                ..Default::default()
            };
            let facts = ChatTabFacts {
                answering: true,
                permission,
                ..Default::default()
            };
            assert_eq!(
                tab_memory_after(memory, false, facts).tab,
                expected,
                "{case}"
            );
        }
    }

    #[test]
    fn new_guidance_keeps_the_chat_tab_while_changes_wait_for_keep_or_undo() {
        let memory = TabMemory {
            shown: Some(0),
            asked: Some(1),
            ..Default::default()
        };
        let reviewing = ChatTabFacts {
            reviewing: true,
            ..guidance_facts(Some(1), None)
        };
        let waiting = tab_memory_after(memory, false, reviewing);
        assert_eq!(waiting.tab, ChatTab::Chat, "while the changes wait");
        assert_eq!(waiting.shown, Some(1));
        assert_eq!(
            tab_memory_after(waiting, false, guidance_facts(Some(1), None)).tab,
            ChatTab::Chat,
            "after the user decided, the guidance counts as shown"
        );
    }

    #[test]
    fn claude_answering_wins_over_new_guidance() {
        let memory = TabMemory {
            tab: ChatTab::Step,
            shown: Some(0),
            asked: Some(1),
            answering: false,
            ..Default::default()
        };
        let facts = ChatTabFacts {
            guided: Some(1),
            answering: true,
            ..Default::default()
        };
        assert_eq!(tab_memory_after(memory, false, facts).tab, ChatTab::Chat);
    }

    #[test]
    fn nothing_new_keeps_the_tab_the_user_picked() {
        for tab in [ChatTab::Chat, ChatTab::Step] {
            let memory = TabMemory {
                tab,
                shown: Some(1),
                asked: Some(1),
                ..Default::default()
            };
            assert_eq!(
                tab_memory_after(memory, false, guidance_facts(Some(1), None)).tab,
                tab,
                "{tab:?}"
            );
        }
    }

    #[test]
    fn help_languages_lists_the_built_in_languages_then_other_saved_ones() {
        let rows = help_languages(["rust", "kotlin", "python", "elixir"]);
        let ids: Vec<&str> = rows.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "rust",
                "go",
                "typescript",
                "python",
                "java",
                "javascript",
                "shell",
                "swift",
                "vue",
                "svelte",
                "html",
                "css",
                "kotlin",
                "elixir"
            ]
        );
        assert_eq!(rows[0].1, "Rust");
        assert_eq!(rows[2].1, "TypeScript");
        assert_eq!(rows[12].1, "Kotlin");
        assert_eq!(help_languages([]).len(), 12);
    }

    #[test]
    fn hover_after_tracks_the_part_under_the_pointer() {
        use BlockKind::{Code, Command};
        let first = CodeHover {
            step: 0,
            block: Code,
            part: 2,
            x: 10.,
            y: 20.,
        };
        assert_eq!(
            hover_after(None, 0, Code, Some(2), 10., 20.),
            Some(Some(first.clone()))
        );
        // The same part keeps the position where the pointer reached it.
        assert_eq!(hover_after(Some(&first), 0, Code, Some(2), 50., 60.), None);
        assert_eq!(
            hover_after(Some(&first), 0, Code, Some(3), 50., 60.),
            Some(Some(CodeHover {
                step: 0,
                block: Code,
                part: 3,
                x: 50.,
                y: 60.,
            }))
        );
        assert_eq!(
            hover_after(Some(&first), 0, Code, None, 50., 60.),
            Some(None)
        );
        // Leaving another block, or another step's block, clears nothing.
        assert_eq!(hover_after(Some(&first), 0, Command, None, 50., 60.), None);
        assert_eq!(hover_after(Some(&first), 1, Code, None, 50., 60.), None);
        assert_eq!(hover_after(None, 0, Code, None, 50., 60.), None);
        assert_eq!(
            hover_after(Some(&first), 0, Command, Some(0), 1., 2.),
            Some(Some(CodeHover {
                step: 0,
                block: Command,
                part: 0,
                x: 1.,
                y: 2.,
            }))
        );
    }

    #[test]
    fn check_title_names_the_step_or_the_task_and_the_verdict() {
        let result = |step, passed| CheckResult {
            step,
            passed,
            explanation: String::new(),
            findings: Vec::new(),
        };
        assert_eq!(check_title(&result(Some(0), true)), "Step 1 looks right");
        assert_eq!(check_title(&result(Some(2), false)), "Step 3 needs changes");
        assert_eq!(
            check_title(&result(None, true)),
            "The task meets its \"done when\" criteria"
        );
        assert_eq!(check_title(&result(None, false)), "Not done yet");
    }

    fn finding(path: Option<&str>, line: Option<u32>) -> Finding {
        Finding {
            path: path.map(str::to_owned),
            line,
            problem: "json is never read".into(),
            why: "unused".into(),
            hint: None,
        }
    }

    #[test]
    fn finding_label_names_the_place_then_the_problem() {
        assert_eq!(
            finding_label(&finding(Some("src/cli.rs"), Some(7))),
            "src/cli.rs:7  json is never read"
        );
        assert_eq!(
            finding_label(&finding(Some("src/cli.rs"), None)),
            "src/cli.rs  json is never read"
        );
        assert_eq!(finding_label(&finding(None, Some(7))), "json is never read");
    }

    const CLI: &str =
        "use clap::Parser;\n\n#[derive(Parser)]\npub struct Args {\n    pub name: String,\n}\n";

    #[test]
    fn anchor_line_finds_a_line_in_the_middle_of_a_file() {
        assert_eq!(anchor_line(CLI, "pub struct Args {"), Some(4));
    }

    #[test]
    fn anchor_line_takes_the_first_of_several_matches() {
        let text = "fn a() {}\nlet x = 1;\nlet x = 2;\n";
        assert_eq!(anchor_line(text, "let x"), Some(2));
    }

    #[test]
    fn anchor_line_ignores_whitespace_around_the_anchor() {
        assert_eq!(anchor_line(CLI, "   pub name: String,\t\n"), Some(5));
    }

    #[test]
    fn anchor_line_is_none_for_an_empty_anchor() {
        assert_eq!(anchor_line(CLI, ""), None);
        assert_eq!(anchor_line(CLI, "  \n "), None);
    }

    #[test]
    fn anchor_line_is_none_without_a_match() {
        assert_eq!(anchor_line(CLI, "pub struct Options {"), None);
    }

    /// 7 lines, 106 bytes.
    const CLI7: &str = "use clap::Parser;\n\n#[derive(Parser)]\npub struct Args {\n    /// The name to greet.\n    pub name: String,\n}\n";

    #[test]
    fn line_bounds_gives_each_lines_text_range() {
        assert_eq!(
            line_bounds(CLI7),
            [
                (0, 17),
                (18, 18),
                (19, 36),
                (37, 54),
                (55, 81),
                (82, 103),
                (104, 105)
            ]
        );
        assert_eq!(line_bounds("a\r\nb"), [(0, 1), (3, 4)]);
        assert!(line_bounds("").is_empty());
        assert_eq!(line_bounds("a\n\n"), [(0, 1), (2, 2)]);
    }

    fn jump(
        action: EditAction,
        line: usize,
        end_line: Option<usize>,
        anchor: &str,
        placement: Placement,
    ) -> OpenJump {
        OpenJump::Location(EditLocation {
            action,
            line,
            end_line,
            anchor: anchor.into(),
            placement,
        })
    }

    fn plan(reveal: Reveal, message: Option<&str>, error: bool) -> RevealPlan {
        RevealPlan {
            reveal,
            message: message.map(|text| (text.to_owned(), error)),
        }
    }

    #[test]
    fn reveal_plan_puts_the_cursor_where_new_code_goes() {
        use EditAction::Insert;
        use Placement::{After, Before};
        assert_eq!(
            reveal_plan(
                CLI7,
                "src/cli.rs",
                &jump(Insert, 6, None, "pub name: String,", After)
            ),
            plan(
                Reveal::Cursor(103),
                Some("Insert the new code after line 6."),
                false
            )
        );
        assert_eq!(
            reveal_plan(
                CLI7,
                "src/cli.rs",
                &jump(Insert, 1, None, "use clap::Parser;", Before)
            ),
            plan(
                Reveal::Cursor(0),
                Some("Insert the new code before line 1."),
                false
            )
        );
    }

    #[test]
    fn reveal_plan_selects_the_lines_to_replace_or_remove() {
        use EditAction::{Remove, Update};
        let doc = "/// The name to greet.";
        let cases = [
            (
                jump(Update, 5, None, doc, Placement::After),
                Reveal::Select(55..81),
                "Replace the selected line (5).",
            ),
            (
                jump(Update, 5, Some(6), doc, Placement::After),
                Reveal::Select(55..103),
                "Replace the selected lines (5–6).",
            ),
            (
                jump(Remove, 5, None, doc, Placement::After),
                Reveal::Select(55..82),
                "Delete the selected line (5).",
            ),
            (
                jump(Remove, 6, Some(7), "pub name: String,", Placement::After),
                Reveal::Select(82..106),
                "Delete the selected lines (6–7).",
            ),
        ];
        for (jump, reveal, message) in cases {
            assert_eq!(
                reveal_plan(CLI7, "src/cli.rs", &jump),
                plan(reveal, Some(message), false),
                "{jump:?}"
            );
        }
    }

    #[test]
    fn reveal_plan_follows_an_anchor_that_moved() {
        assert_eq!(
            reveal_plan(
                CLI7,
                "src/cli.rs",
                &jump(
                    EditAction::Insert,
                    2,
                    None,
                    "pub struct Args {",
                    Placement::After
                )
            ),
            plan(
                Reveal::Cursor(54),
                Some(
                    "Insert the new code after line 4. src/cli.rs changed since Claude prepared this step, so check that this is the right place."
                ),
                false
            )
        );
    }

    #[test]
    fn reveal_plan_opens_at_the_top_when_the_anchor_is_gone() {
        assert_eq!(
            reveal_plan(
                CLI7,
                "src/cli.rs",
                &jump(
                    EditAction::Insert,
                    6,
                    None,
                    "pub age: u8,",
                    Placement::After
                )
            ),
            plan(
                Reveal::Cursor(0),
                Some(
                    "src/cli.rs changed since Claude prepared this step and the line it named is gone. Opened at the top."
                ),
                true
            )
        );
    }

    #[test]
    fn reveal_plan_keeps_old_anchors_and_plain_opens() {
        assert_eq!(
            reveal_plan(
                CLI7,
                "src/cli.rs",
                &OpenJump::LegacyAnchor("pub struct Args {".into())
            ),
            plan(Reveal::Cursor(37), None, false)
        );
        assert_eq!(
            reveal_plan(
                CLI7,
                "src/cli.rs",
                &OpenJump::LegacyAnchor("nothing here".into())
            ),
            plan(Reveal::Focus, None, false)
        );
        assert_eq!(
            reveal_plan(CLI7, "src/cli.rs", &OpenJump::None),
            plan(Reveal::Focus, None, false)
        );
    }

    /// A clean tab of a file that exists on disk.
    fn tab(path: &str) -> TabFacts {
        TabFacts {
            path: path.into(),
            dirty: false,
            never_saved: false,
            empty: false,
            conflict: false,
            read_only: false,
            saving: false,
        }
    }

    fn dirty(path: &str) -> TabFacts {
        TabFacts {
            dirty: true,
            ..tab(path)
        }
    }

    #[test]
    fn takeover_save_plan_is_ready_without_dirty_tabs() {
        assert_eq!(takeover_save_plan(&[]), SavePlan::Ready);
        assert_eq!(
            takeover_save_plan(&[tab("src/cli.rs"), tab("src/main.rs")]),
            SavePlan::Ready
        );
    }

    #[test]
    fn takeover_save_plan_saves_a_dirty_saved_file() {
        assert_eq!(
            takeover_save_plan(&[tab("src/main.rs"), dirty("src/cli.rs")]),
            SavePlan::Save {
                save: vec!["src/cli.rs".into()],
                close: vec![],
            }
        );
    }

    #[test]
    fn takeover_save_plan_closes_a_never_saved_empty_tab() {
        let new_empty = TabFacts {
            never_saved: true,
            empty: true,
            ..dirty("tests/cli.rs")
        };
        assert_eq!(
            takeover_save_plan(&[dirty("src/cli.rs"), new_empty]),
            SavePlan::Save {
                save: vec!["src/cli.rs".into()],
                close: vec!["tests/cli.rs".into()],
            }
        );
    }

    #[test]
    fn takeover_save_plan_saves_a_never_saved_tab_with_text() {
        let new_with_text = TabFacts {
            never_saved: true,
            ..dirty("tests/cli.rs")
        };
        assert_eq!(
            takeover_save_plan(&[new_with_text]),
            SavePlan::Save {
                save: vec!["tests/cli.rs".into()],
                close: vec![],
            }
        );
    }

    #[test]
    fn takeover_save_plan_blocks_on_a_dirty_tab_with_a_conflict() {
        let conflict = TabFacts {
            conflict: true,
            ..dirty("src/cli.rs")
        };
        assert_eq!(
            takeover_save_plan(&[dirty("src/main.rs"), conflict]),
            SavePlan::Blocked(
                "src/cli.rs changed on disk. Resolve that before Claude takes over.".into()
            )
        );
    }

    #[test]
    fn takeover_save_plan_blocks_on_a_dirty_read_only_tab() {
        let read_only = TabFacts {
            read_only: true,
            ..dirty("src/cli.rs")
        };
        assert_eq!(
            takeover_save_plan(&[read_only]),
            SavePlan::Blocked(
                "src/cli.rs is read-only, so your changes cannot be saved before the takeover."
                    .into()
            )
        );
    }

    #[test]
    fn takeover_save_plan_blocks_while_a_tab_is_saving() {
        let saving = TabFacts {
            saving: true,
            ..tab("src/cli.rs")
        };
        assert_eq!(
            takeover_save_plan(&[dirty("src/main.rs"), saving]),
            SavePlan::Blocked("Wait for the current save to finish.".into())
        );
    }

    #[test]
    fn a_branch_the_host_reads_replaces_the_views_when_the_project_starts_or_stops_using_git() {
        let shop = Path::new("/work/shop");
        assert!(host_branch_replaces(Some(shop), None, shop, Some("main")));
        assert!(host_branch_replaces(Some(shop), Some("main"), shop, None));
        assert!(host_branch_replaces(
            Some(shop),
            Some("main"),
            shop,
            Some("fix/cart")
        ));
    }

    #[test]
    fn a_branch_the_host_reads_changes_nothing_when_it_is_the_same_or_of_another_project() {
        let shop = Path::new("/work/shop");
        assert!(!host_branch_replaces(
            Some(shop),
            Some("main"),
            shop,
            Some("main")
        ));
        assert!(!host_branch_replaces(Some(shop), None, shop, None));
        assert!(!host_branch_replaces(
            Some(Path::new("/work/blog")),
            None,
            shop,
            Some("main")
        ));
        assert!(!host_branch_replaces(None, None, shop, Some("main")));
    }

    #[test]
    fn takeover_save_plan_ignores_conflicts_and_read_only_on_clean_tabs() {
        let conflict = TabFacts {
            conflict: true,
            ..tab("src/cli.rs")
        };
        let read_only = TabFacts {
            read_only: true,
            ..tab("src/main.rs")
        };
        assert_eq!(
            takeover_save_plan(&[conflict.clone(), read_only.clone()]),
            SavePlan::Ready
        );
        assert_eq!(
            takeover_save_plan(&[conflict, read_only, dirty("Cargo.toml")]),
            SavePlan::Save {
                save: vec!["Cargo.toml".into()],
                close: vec![],
            }
        );
    }
}
