//! Editor and workbench commands in the style of VS Code: their actions, shortcuts, menu entries and handlers.
mod center;
pub(in crate::workspace) use center::{CenterEntry, CenterRow, center_rows};
mod editing;
mod files;
mod history;
mod language;
mod layout;
mod navigation;
mod selection;

use super::*;
use crate::routing::{NewWindow, OpenFolderInNewWindow};
use crate::shell::{ShowAgents, ShowCode, ToggleView};
use gpui_kit::component::command::CommandState;
use tandem_core::edit::comment::LineComment;
use tandem_core::edit::lines::Direction;
use tandem_core::windows::ViewKind;

actions!(
    tandem,
    [
        ShowCommandPalette,
        ShowKeyboardShortcuts,
        ToggleLineComment,
        ToggleBlockComment,
        AddLineComment,
        RemoveLineComment,
        DeleteLine,
        InsertLineBelow,
        InsertLineAbove,
        JoinLines,
        TrimTrailingWhitespace,
        SortLinesAscending,
        SortLinesDescending,
        TransformToUppercase,
        TransformToLowercase,
        CopyLineUp,
        CopyLineDown,
        MoveLineUp,
        MoveLineDown,
        ToggleExplorer,
        ShowExplorer,
        ToggleBottomPanel,
        ToggleWordWrap,
        ToggleFullScreen,
        Unfold,
        UnfoldAll,
        ExpandSelection,
        ShrinkSelection,
        SelectLine,
        AddCursorsToLineEnds,
        AddNextOccurrence,
        SelectAllOccurrences,
        GoToBracket,
        FindNext,
        FindPrevious,
        NextTab,
        PreviousTab,
        NextProblem,
        PreviousProblem,
        SelectTab1,
        SelectTab2,
        SelectTab3,
        SelectTab4,
        SelectTab5,
        SelectTab6,
        SelectTab7,
        SelectTab8,
        SelectTab9,
        GoBack,
        GoForward,
        GoToLine,
        CloseAllFiles,
        ReopenClosedFile,
        CopyFilePath,
        CopyRelativeFilePath,
        RevealInFinder,
        AboutTandem,
        HideTandem,
        HideOthers,
        ShowAll,
        Minimize,
        Zoom,
        BringAllToFront
    ]
);

/// The key context of a code editor that has focus.
const EDITOR_CONTEXT: &str = "Input && mode == editor";

/// Where a command's shortcut applies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyScope {
    /// Everywhere.
    Global,
    /// Everywhere except while the terminal has focus.
    NotTerminal,
    /// While a code editor has focus.
    Editor,
}

/// What a command needs to do anything. Its menu item is dimmed without it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Needs {
    /// Nothing: app and window commands, and the text commands every input takes.
    Nothing,
    /// A Tandem window, in either view.
    Window,
    /// The Code view. Those of its commands that need a project refuse without one.
    CodeView,
    /// The Code view with a file open.
    Tab,
    /// A permission request waits in the conversation the window shows.
    Permission,
}

/// A toggle whose menu item is checked while it is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    Chat,
    Terminal,
    Explorer,
    Panel,
    WordWrap,
    FullScreen,
}

/// What the menu bar depends on, read from the window in front.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MenuState {
    /// The view of the Tandem window in front. `None` with no Tandem window in front.
    pub view: Option<ViewKind>,
    pub has_tab: bool,
    /// Settings is in front: ⌘W closes it.
    pub settings_in_front: bool,
    /// The toggles that are on.
    pub on: Vec<Check>,
    /// A permission request waits in the conversation the window in front shows.
    pub permission_pending: bool,
}

impl MenuState {
    /// Whether a command that needs `needs` can do anything now.
    pub fn allows(&self, needs: Needs) -> bool {
        match needs {
            Needs::Nothing => true,
            Needs::Window => self.view.is_some(),
            Needs::CodeView => self.view == Some(ViewKind::Code),
            Needs::Tab => self.view == Some(ViewKind::Code) && self.has_tab,
            Needs::Permission => self.permission_pending,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuId {
    App,
    File,
    Edit,
    Selection,
    View,
    Go,
    Code,
    Chat,
    Window,
    Help,
}

impl MenuId {
    /// Every menu, in menu-bar order.
    pub const ALL: [MenuId; 10] = [
        MenuId::App,
        MenuId::File,
        MenuId::Edit,
        MenuId::Selection,
        MenuId::View,
        MenuId::Go,
        MenuId::Code,
        MenuId::Chat,
        MenuId::Window,
        MenuId::Help,
    ];

    pub fn title(self) -> &'static str {
        match self {
            MenuId::App => "Tandem",
            MenuId::File => "File",
            MenuId::Edit => "Edit",
            MenuId::Selection => "Selection",
            MenuId::View => "View",
            MenuId::Go => "Go",
            MenuId::Code => "Code",
            MenuId::Chat => "Chat",
            MenuId::Window => "Window",
            MenuId::Help => "Help",
        }
    }
}

pub struct CommandSpec {
    pub title: &'static str,
    pub menu: MenuId,
    /// The shortcut as shown to the user, e.g. "⇧⌘K" or "⌘K ⌘C"; empty when there is none.
    pub shortcut: &'static str,
    /// Keystrokes this module binds, the primary first. Empty when the command has no
    /// shortcut or is bound in main.rs or by the toolkit.
    pub keys: &'static [&'static str],
    pub scope: KeyScope,
    /// Whether `menus` puts a separator before it.
    pub separated: bool,
    /// The submenu `menus` puts it in; consecutive commands with the same name share one.
    pub submenu: Option<&'static str>,
    /// What it needs to do anything; `menus` dims its item without it.
    pub needs: Needs,
    /// The toggle `menus` checks its item for while it is on.
    pub check: Option<Check>,
    action: fn() -> Box<dyn Action>,
    bind: fn(&'static str, Option<&'static str>) -> KeyBinding,
}

pub struct CommandsUi {
    /// The palette's state, created the first time the palette opens.
    palette: Option<Entity<CommandState>>,
    /// The Recent Projects dialog's state, created the first time it opens (⌃R).
    recent: Option<Entity<CommandState>>,
    /// Whether the file explorer is shown (⌘B).
    pub(super) explorer_visible: bool,
    /// The bottom panel's tab when ⌘J last hid it, so ⌘J reopens that tab.
    last_bottom: BottomTab,
    /// The occurrences ⌘D has selected so far.
    occurrences: Option<selection::OccurrenceSession>,
    /// The selections Expand Selection has passed through.
    expansion: Option<selection::ExpansionSession>,
    /// Where Back and Forward go (⌃-, ⌃⇧-).
    history: history::NavHistory,
    /// The project `epoch` the history belongs to.
    history_epoch: u64,
    /// Set while Back or Forward moves, so that move is not recorded as a jump.
    history_paused: bool,
    /// The Go to Line dialog's input, created the first time the dialog opens.
    line_input: Option<Entity<InputState>>,
    /// Whether the Go to Line dialog was given an entry it cannot use since it opened.
    line_error: bool,
    /// Paths of closed tabs, most recent last (⇧⌘T).
    closed: Vec<String>,
}

impl Default for CommandsUi {
    fn default() -> Self {
        Self {
            palette: None,
            recent: None,
            explorer_visible: true,
            last_bottom: BottomTab::Terminal,
            occurrences: None,
            expansion: None,
            history: history::NavHistory::default(),
            history_epoch: 0,
            history_paused: false,
            line_input: None,
            line_error: false,
            closed: Vec::new(),
        }
    }
}

fn spec<A: Action + Default>(
    title: &'static str,
    menu: MenuId,
    shortcut: &'static str,
    keys: &'static [&'static str],
    scope: KeyScope,
) -> CommandSpec {
    CommandSpec {
        title,
        menu,
        shortcut,
        keys,
        scope,
        separated: false,
        submenu: None,
        // Editor commands act on the open file; the others on the Code view. The registry
        // overrides this for the commands that work elsewhere too.
        needs: match scope {
            KeyScope::Editor => Needs::Tab,
            KeyScope::Global | KeyScope::NotTerminal => Needs::CodeView,
        },
        check: None,
        action: || Box::new(A::default()),
        bind: |keys, context| KeyBinding::new(keys, A::default(), context),
    }
}

impl CommandSpec {
    fn separated(mut self) -> Self {
        self.separated = true;
        self
    }

    fn submenu(mut self, name: &'static str) -> Self {
        self.submenu = Some(name);
        self
    }

    fn needs(mut self, needs: Needs) -> Self {
        self.needs = needs;
        self
    }

    fn check(mut self, check: Check) -> Self {
        self.check = Some(check);
        self
    }

    pub fn action(&self) -> Box<dyn Action> {
        (self.action)()
    }
}

/// Every command Tandem lists in the palette, in menu order.
pub fn commands() -> Vec<CommandSpec> {
    [
        app(),
        file(),
        edit(),
        selection(),
        view(),
        language::view_specs(),
        go(),
        language::go_specs(),
        code(),
        language::code_specs(),
        chat(),
        window(),
        help(),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// The shortcut of the registry command titled `title`, as shown to the user. Empty when
/// the command has no shortcut or there is no such command.
pub fn shortcut(title: &str) -> &'static str {
    commands()
        .into_iter()
        .find(|spec| spec.title == title)
        .map_or("", |spec| spec.shortcut)
}

/// The title of the ⌘W item while it closes the window.
const CLOSE_WINDOW: &str = "Close Window";

/// What ⌘W closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseAction {
    File,
    Window,
}

/// Pure: ⌘W closes the active file while the Code view has one, and the window otherwise.
/// `view` is `None` when no Tandem window is in front, such as with Settings in front.
pub fn close_action(view: Option<ViewKind>, has_tab: bool) -> CloseAction {
    if view == Some(ViewKind::Code) && has_tab {
        CloseAction::File
    } else {
        CloseAction::Window
    }
}

fn app() -> Vec<CommandSpec> {
    use KeyScope::Global;
    use MenuId::App;
    vec![
        spec::<AboutTandem>("About Tandem", App, "", &[], Global).needs(Needs::Nothing),
        spec::<Settings>("Settings…", App, "⌘,", &[], Global)
            .separated()
            .needs(Needs::Nothing),
        spec::<HideTandem>("Hide Tandem", App, "⌘H", &["cmd-h"], Global)
            .separated()
            .needs(Needs::Nothing),
        spec::<HideOthers>("Hide Others", App, "⌥⌘H", &["cmd-alt-h"], Global).needs(Needs::Nothing),
        spec::<ShowAll>("Show All", App, "", &[], Global).needs(Needs::Nothing),
        spec::<Quit>("Quit Tandem", App, "⌘Q", &[], Global)
            .separated()
            .needs(Needs::Nothing),
    ]
}

fn file() -> Vec<CommandSpec> {
    use KeyScope::{Global, NotTerminal};
    use MenuId::File;
    vec![
        spec::<OpenProject>("Open Folder…", File, "⌘O", &[], Global).needs(Needs::Window),
        spec::<NewWindow>("Show Main Window", File, "⇧⌘N", &["cmd-shift-n"], Global)
            .needs(Needs::Nothing),
        spec::<OpenFolderInNewWindow>(
            "Open Folder in New Window…",
            File,
            "⌥⌘O",
            &["cmd-alt-o"],
            Global,
        )
        .needs(Needs::Nothing),
        spec::<ShowRecent>("Recent Projects…", File, "⌃R", &["ctrl-r"], NotTerminal),
        spec::<NewFile>("New File…", File, "⌘N", &[], Global),
        spec::<Save>("Save", File, "⌘S", &[], Global).needs(Needs::Tab),
        spec::<SaveAll>("Save All", File, "⌥⌘S", &[], Global),
        spec::<SaveCopy>("Save Copy…", File, "⇧⌘S", &[], Global).needs(Needs::Tab),
        spec::<CloseFile>("Close File", File, "⌘W", &[], Global).needs(Needs::Nothing),
        spec::<CloseAllFiles>("Close All Files", File, "⌘K ⌘W", &["cmd-k cmd-w"], Global)
            .separated()
            .needs(Needs::Tab),
        spec::<ReopenClosedFile>("Reopen Closed File", File, "⇧⌘T", &["cmd-shift-t"], Global),
        spec::<CopyFilePath>(
            "Copy Path of Active File",
            File,
            "⌘K P",
            &["cmd-k p"],
            Global,
        )
        .separated()
        .needs(Needs::Tab),
        spec::<CopyRelativeFilePath>(
            "Copy Relative Path of Active File",
            File,
            "⇧⌥⌘C",
            &["cmd-alt-shift-c"],
            Global,
        )
        .needs(Needs::Tab),
        spec::<RevealInFinder>(
            "Reveal Active File in Finder",
            File,
            "⌘K R",
            &["cmd-k r"],
            Global,
        )
        .needs(Needs::Tab),
    ]
}

fn edit() -> Vec<CommandSpec> {
    use KeyScope::{Editor, Global};
    use MenuId::Edit;
    use gpui_kit::component::input::{Cut, Indent, Outdent, Paste, Redo, Undo};
    vec![
        spec::<Undo>("Undo", Edit, "⌘Z", &[], Editor).needs(Needs::Nothing),
        spec::<Redo>("Redo", Edit, "⇧⌘Z", &[], Editor).needs(Needs::Nothing),
        spec::<Cut>("Cut", Edit, "⌘X", &[], Editor).needs(Needs::Nothing),
        spec::<gpui_kit::component::input::Copy>("Copy", Edit, "⌘C", &[], Editor)
            .needs(Needs::Nothing),
        spec::<Paste>("Paste", Edit, "⌘V", &[], Editor).needs(Needs::Nothing),
        spec::<FindInFile>("Find in File…", Edit, "⌘F", &[], Global).needs(Needs::Tab),
        spec::<ReplaceInFile>("Replace in File…", Edit, "⌥⌘F", &[], Global).needs(Needs::Tab),
        spec::<FindNext>("Find Next", Edit, "⌘G", &["cmd-g"], Global).needs(Needs::Tab),
        spec::<FindPrevious>("Find Previous", Edit, "⇧⌘G", &["cmd-shift-g"], Global)
            .needs(Needs::Tab),
        spec::<Indent>("Indent Line", Edit, "⌘]", &[], Editor).separated(),
        spec::<Outdent>("Outdent Line", Edit, "⌘[", &[], Editor),
        spec::<ToggleLineComment>("Toggle Line Comment", Edit, "⌘/", &["cmd-/"], Editor)
            .separated(),
        spec::<ToggleBlockComment>(
            "Toggle Block Comment",
            Edit,
            "⇧⌥A",
            &["shift-alt-a"],
            Editor,
        ),
        spec::<AddLineComment>("Add Line Comment", Edit, "⌘K ⌘C", &["cmd-k cmd-c"], Editor),
        spec::<RemoveLineComment>(
            "Remove Line Comment",
            Edit,
            "⌘K ⌘U",
            &["cmd-k cmd-u"],
            Editor,
        ),
        spec::<DeleteLine>("Delete Line", Edit, "⇧⌘K", &["cmd-shift-k"], Editor).separated(),
        spec::<InsertLineBelow>("Insert Line Below", Edit, "⌘↵", &["cmd-enter"], Editor),
        spec::<InsertLineAbove>(
            "Insert Line Above",
            Edit,
            "⇧⌘↵",
            &["cmd-shift-enter"],
            Editor,
        ),
        spec::<JoinLines>("Join Lines", Edit, "⌃J", &["ctrl-j"], Editor),
        spec::<TrimTrailingWhitespace>(
            "Trim Trailing Whitespace",
            Edit,
            "⌘K ⌘X",
            &["cmd-k cmd-x"],
            Editor,
        ),
        spec::<SortLinesAscending>("Sort Lines Ascending", Edit, "", &[], Editor).separated(),
        spec::<SortLinesDescending>("Sort Lines Descending", Edit, "", &[], Editor),
        spec::<TransformToUppercase>("Transform to Uppercase", Edit, "", &[], Editor),
        spec::<TransformToLowercase>("Transform to Lowercase", Edit, "", &[], Editor),
    ]
}

fn selection() -> Vec<CommandSpec> {
    use KeyScope::Editor;
    use MenuId::Selection;
    use gpui_kit::base::input::{AddCursorAbove, AddCursorBelow};
    use gpui_kit::component::input::SelectAll;
    vec![
        spec::<SelectAll>("Select All", Selection, "⌘A", &[], Editor).needs(Needs::Nothing),
        spec::<ExpandSelection>(
            "Expand Selection",
            Selection,
            "⌃⇧→",
            &["ctrl-shift-right", "ctrl-shift-cmd-right"],
            Editor,
        ),
        spec::<ShrinkSelection>(
            "Shrink Selection",
            Selection,
            "⌃⇧←",
            &["ctrl-shift-left", "ctrl-shift-cmd-left"],
            Editor,
        ),
        spec::<SelectLine>("Select Line", Selection, "", &[], Editor),
        spec::<CopyLineUp>("Copy Line Up", Selection, "⇧⌥↑", &["shift-alt-up"], Editor).separated(),
        spec::<CopyLineDown>(
            "Copy Line Down",
            Selection,
            "⇧⌥↓",
            &["shift-alt-down"],
            Editor,
        ),
        spec::<MoveLineUp>("Move Line Up", Selection, "⌥↑", &["alt-up"], Editor),
        spec::<MoveLineDown>("Move Line Down", Selection, "⌥↓", &["alt-down"], Editor),
        spec::<AddCursorAbove>("Add Cursor Above", Selection, "⌥⌘↑", &[], Editor).separated(),
        spec::<AddCursorBelow>("Add Cursor Below", Selection, "⌥⌘↓", &[], Editor),
        spec::<AddCursorsToLineEnds>(
            "Add Cursors to Line Ends",
            Selection,
            "⇧⌥I",
            &["shift-alt-i"],
            Editor,
        ),
        spec::<AddNextOccurrence>("Add Next Occurrence", Selection, "⌘D", &["cmd-d"], Editor),
        spec::<SelectAllOccurrences>(
            "Select All Occurrences",
            Selection,
            "⇧⌘L",
            &["cmd-shift-l"],
            Editor,
        ),
    ]
}

fn view() -> Vec<CommandSpec> {
    use KeyScope::{Editor, Global};
    use MenuId::View;
    vec![
        spec::<ToggleChat>("Toggle Chat", View, "⌥⌘B", &[], Global).check(Check::Chat),
        spec::<SwapPanes>("Swap File Tree and Chat", View, "", &[], Global),
        spec::<QuickOpen>("Quick Open…", View, "⌘P", &[], Global),
        spec::<ProjectSearch>("Search Project…", View, "⇧⌘F", &[], Global),
        spec::<Changes>("Compare with Disk", View, "⇧⌘D", &[], Global).needs(Needs::Tab),
        spec::<UseDiskVersion>("Use Disk Version", View, "", &[], Global).needs(Needs::Tab),
        spec::<ToggleTerminal>("Toggle Terminal", View, "⌃`", &[], Global)
            .needs(Needs::Window)
            .check(Check::Terminal),
        spec::<ShowProblems>("Show Problems", View, "⇧⌘M", &[], Global),
        spec::<ZoomIn>("Increase Editor Text Size", View, "⌘=", &[], Global),
        spec::<ZoomOut>("Decrease Editor Text Size", View, "⌘-", &[], Global),
        spec::<ShowCommandPalette>(
            "Command Palette…",
            View,
            "⇧⌘P",
            &["cmd-shift-p", "f1"],
            Global,
        )
        .separated(),
        spec::<ToggleView>("Switch Agents and Code", View, "⌘E", &["cmd-e"], Global)
            .separated()
            .needs(Needs::Window),
        spec::<ShowAgents>("Agents View", View, "", &[], Global).needs(Needs::Window),
        spec::<ShowCode>("Code View", View, "", &[], Global).needs(Needs::Window),
        spec::<ToggleExplorer>("Toggle File Explorer", View, "⌘B", &["cmd-b"], Global)
            .separated()
            .check(Check::Explorer),
        spec::<ShowExplorer>("Show Explorer", View, "⇧⌘E", &["cmd-shift-e"], Global),
        spec::<ToggleBottomPanel>("Toggle Panel", View, "⌘J", &["cmd-j"], Global)
            .needs(Needs::Window)
            .check(Check::Panel),
        spec::<ToggleWordWrap>("Toggle Word Wrap", View, "⌥Z", &["alt-z"], Editor)
            .check(Check::WordWrap),
        spec::<ToggleFullScreen>("Toggle Full Screen", View, "⌃⌘F", &["ctrl-cmd-f"], Global)
            .check(Check::FullScreen),
        spec::<Unfold>("Unfold", View, "⌥⌘]", &["cmd-alt-]"], Editor).separated(),
        spec::<UnfoldAll>("Unfold All", View, "⌘K ⌘J", &["cmd-k cmd-j"], Editor),
    ]
}

fn go() -> Vec<CommandSpec> {
    use KeyScope::{Editor, Global, NotTerminal};
    use MenuId::Go;
    use gpui_kit::component::input::GoToDefinition;
    const SWITCH_TAB: &str = "Switch Tab";
    vec![
        spec::<GoBack>("Back", Go, "⌃-", &["ctrl--"], NotTerminal),
        spec::<GoForward>("Forward", Go, "⌃⇧-", &["ctrl-_"], NotTerminal),
        spec::<GoToLine>("Go to Line…", Go, "⌃G", &["ctrl-g"], NotTerminal)
            .separated()
            .needs(Needs::Tab),
        spec::<GoToDefinition>("Go to Definition", Go, "F12", &["f12"], Editor),
        spec::<GoToBracket>("Go to Bracket", Go, "⇧⌘\\", &["cmd-|"], Editor),
        spec::<NextProblem>("Next Problem", Go, "F8", &["f8"], Global).separated(),
        spec::<PreviousProblem>("Previous Problem", Go, "⇧F8", &["shift-f8"], Global),
        spec::<NextTab>(
            "Next Tab",
            Go,
            "⌃Tab",
            &["ctrl-tab", "cmd-alt-right", "cmd-}"],
            Global,
        )
        .separated()
        .needs(Needs::Tab),
        spec::<PreviousTab>(
            "Previous Tab",
            Go,
            "⌃⇧Tab",
            &["ctrl-shift-tab", "cmd-alt-left", "cmd-{"],
            Global,
        )
        .needs(Needs::Tab),
        spec::<SelectTab1>("Go to Tab 1", Go, "⌘1", &["cmd-1"], Global)
            .submenu(SWITCH_TAB)
            .needs(Needs::Tab),
        spec::<SelectTab2>("Go to Tab 2", Go, "⌘2", &["cmd-2"], Global)
            .submenu(SWITCH_TAB)
            .needs(Needs::Tab),
        spec::<SelectTab3>("Go to Tab 3", Go, "⌘3", &["cmd-3"], Global)
            .submenu(SWITCH_TAB)
            .needs(Needs::Tab),
        spec::<SelectTab4>("Go to Tab 4", Go, "⌘4", &["cmd-4"], Global)
            .submenu(SWITCH_TAB)
            .needs(Needs::Tab),
        spec::<SelectTab5>("Go to Tab 5", Go, "⌘5", &["cmd-5"], Global)
            .submenu(SWITCH_TAB)
            .needs(Needs::Tab),
        spec::<SelectTab6>("Go to Tab 6", Go, "⌘6", &["cmd-6"], Global)
            .submenu(SWITCH_TAB)
            .needs(Needs::Tab),
        spec::<SelectTab7>("Go to Tab 7", Go, "⌘7", &["cmd-7"], Global)
            .submenu(SWITCH_TAB)
            .needs(Needs::Tab),
        spec::<SelectTab8>("Go to Tab 8", Go, "⌘8", &["cmd-8"], Global)
            .submenu(SWITCH_TAB)
            .needs(Needs::Tab),
        spec::<SelectTab9>("Go to Tab 9", Go, "⌘9", &["cmd-9"], Global)
            .submenu(SWITCH_TAB)
            .needs(Needs::Tab),
    ]
}

fn code() -> Vec<CommandSpec> {
    use KeyScope::{Editor, Global};
    use MenuId::Code;
    use gpui_kit::component::input::ShowCompletions;
    vec![
        spec::<FormatFile>("Format Buffer", Code, "⇧⌥F", &[], Global).needs(Needs::Tab),
        spec::<References>("References at Cursor", Code, "⇧F12", &[], Global).needs(Needs::Tab),
        spec::<Symbols>("Document Symbols…", Code, "⇧⌘O", &[], Global).needs(Needs::Tab),
        spec::<ShowCompletions>("Trigger Suggest", Code, "⌃Space", &["ctrl-space"], Editor)
            .separated(),
    ]
}

fn chat() -> Vec<CommandSpec> {
    use KeyScope::Global;
    use MenuId::Chat;
    vec![
        spec::<FocusChat>("Focus Chat", Chat, "⌘L", &[], Global).needs(Needs::Window),
        spec::<NewTask>("New Conversation", Chat, "⌥⌘N", &["cmd-alt-n"], Global)
            .needs(Needs::Window),
        spec::<StopClaude>("Stop Claude", Chat, "⌘.", &[], Global).needs(Needs::Window),
        spec::<CheckMyWork>("Check My Work", Chat, "⌥⌘C", &[], Global).needs(Needs::Window),
        spec::<AllowPermission>("Allow Request", Chat, "⌥⌘↩", &["cmd-alt-enter"], Global)
            .separated()
            .needs(Needs::Permission),
        spec::<DenyPermission>("Deny Request", Chat, "⌥⌘⌫", &["cmd-alt-backspace"], Global)
            .needs(Needs::Permission),
    ]
}

fn window() -> Vec<CommandSpec> {
    use KeyScope::Global;
    use MenuId::Window;
    vec![
        spec::<Minimize>("Minimize", Window, "⌘M", &["cmd-m"], Global).needs(Needs::Nothing),
        spec::<Zoom>("Zoom", Window, "", &[], Global).needs(Needs::Nothing),
        spec::<BringAllToFront>("Bring All to Front", Window, "", &[], Global)
            .separated()
            .needs(Needs::Nothing),
    ]
}

fn help() -> Vec<CommandSpec> {
    use KeyScope::Global;
    use MenuId::Help;
    vec![spec::<ShowKeyboardShortcuts>(
        "Keyboard Shortcuts…",
        Help,
        "⌘K ⌘S",
        &["cmd-k cmd-s"],
        Global,
    )]
}

/// The key bindings of every registry command, in registry order.
pub fn key_bindings() -> Vec<KeyBinding> {
    let mut bindings = Vec::new();
    for spec in commands() {
        for &key in spec.keys {
            match spec.scope {
                KeyScope::Global => bindings.push((spec.bind)(key, None)),
                KeyScope::Editor => bindings.push((spec.bind)(key, Some(EDITOR_CONTEXT))),
                KeyScope::NotTerminal => {
                    bindings.push((spec.bind)(key, None));
                    // The terminal view's key context is `Terminal`: there the key goes to
                    // the shell.
                    bindings.push(KeyBinding::new(key, NoAction, Some("Terminal")));
                }
            }
        }
    }
    bindings
}

/// The title of the app menu's Services item; `native_window::stop_menu_autoenable` finds the
/// item by it.
const SERVICES: &str = "Services";

/// The menu bar for `state`: one menu per `MenuId`, in that order, each listing its registry
/// commands. A menu with no command is left out. An item is dimmed when its command can do
/// nothing in `state`, and checked while its toggle is on. GPUI makes the menu titled
/// "Window" the app's windows menu, so macOS lists the open windows there.
pub fn menus(state: &MenuState) -> Vec<Menu> {
    let specs = commands();
    MenuId::ALL
        .into_iter()
        .filter_map(|id| {
            let mut items = menu_items(&specs, id, state);
            if items.is_empty() {
                return None;
            }
            if id == MenuId::App {
                // macOS's Services submenu follows Settings… in every app menu.
                let settings = items
                    .iter()
                    .position(|item| {
                        matches!(item, MenuItem::Action { action, .. } if action.partial_eq(&Settings))
                    })
                    .map_or(items.len(), |index| index + 1);
                items.splice(
                    settings..settings,
                    [
                        MenuItem::separator(),
                        MenuItem::os_submenu(SERVICES, SystemMenuType::Services),
                    ],
                );
            }
            Some(Menu::new(id.title()).items(items))
        })
        .collect()
}

/// The items of the menu `id` for `state`: its commands from `specs`, in order, with a
/// separator before each command that asks for one, and consecutive commands of one submenu in
/// that submenu.
fn menu_items(specs: &[CommandSpec], id: MenuId, state: &MenuState) -> Vec<MenuItem> {
    // ⌘W closes the window when it closes no file. Its item is the only one whose title
    // changes.
    let closes = close_action(
        if state.settings_in_front {
            None
        } else {
            state.view
        },
        state.has_tab,
    );
    let mut items = Vec::new();
    // The submenu of the previous command, which the next command joins when it names
    // the same one.
    let mut open_submenu = None;
    for spec in specs.iter().filter(|spec| spec.menu == id) {
        let action = spec.action();
        let name = if closes == CloseAction::Window && action.partial_eq(&CloseFile) {
            CLOSE_WINDOW
        } else {
            spec.title
        };
        let item = MenuItem::Action {
            name: name.into(),
            action,
            os_action: None,
            checked: spec.check.is_some_and(|check| state.on.contains(&check)),
            disabled: !state.allows(spec.needs),
        };
        if spec.submenu.is_some()
            && spec.submenu == open_submenu
            && let Some(MenuItem::Submenu(submenu)) = items.last_mut()
        {
            if spec.separated {
                submenu.items.push(MenuItem::separator());
            }
            submenu.items.push(item);
            continue;
        }
        if spec.separated {
            items.push(MenuItem::separator());
        }
        items.push(match spec.submenu {
            Some(name) => MenuItem::submenu(Menu::new(name).items([item])),
            None => item,
        });
        open_submenu = spec.submenu;
    }
    items
}

/// The menu bar on screen, so it is rebuilt only when what it shows changed.
struct MenusShown(MenuState);

impl Global for MenusShown {}

/// Rebuilds the menu bar for `state` when it changed, once the current update is over.
pub(crate) fn sync_menus(state: MenuState, cx: &mut App) {
    if cx
        .try_global::<MenusShown>()
        .is_some_and(|shown| shown.0 == state)
    {
        return;
    }
    cx.set_global(MenusShown(state.clone()));
    cx.defer(move |cx| {
        cx.set_menus(menus(&state));
        // GPUI enables every item (it asks `is_action_available`, which is true for global
        // listeners), so the menus must show the items' own state. If this fails, the items
        // stay enabled and the commands refuse with an info toast. It also moves the Services
        // menu AppKit fills into the new menu bar.
        crate::native_window::stop_menu_autoenable(SERVICES);
    });
}

/// Settings came to the front: the menus stay those of the window it shows the settings of
/// (commands go there, `routing::routed_window`), but ⌘W closes Settings.
pub(crate) fn sync_settings_menus(cx: &mut App) {
    let mut state = cx
        .try_global::<MenusShown>()
        .map(|shown| shown.0.clone())
        .unwrap_or_default();
    state.settings_in_front = true;
    sync_menus(state, cx);
}

/// Runs `act` on the window in front, the Settings window included. Dispatch has that
/// window borrowed, so it runs once the borrow is released, as `routing::defer_on_shell`
/// does.
fn on_active_window(cx: &mut App, act: fn(&Window)) {
    if let Some(handle) = cx.active_window() {
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, _| act(window));
        });
    }
}

/// Routes the registry's own actions to the app, the window in front, the Shell or the
/// workspace, so they work from keys, menus and the palette.
pub fn install(cx: &mut App) {
    cx.on_action(|_: &HideTandem, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &Minimize, cx| on_active_window(cx, Window::minimize_window));
    cx.on_action(|_: &Zoom, cx| on_active_window(cx, Window::zoom_window));
    cx.on_action(|_: &BringAllToFront, _| crate::native_window::bring_all_to_front());
    routing::on_shell::<AboutTandem>(cx, |s, w, c| s.open_about(w, c));
    routing::on_workspace::<ShowCommandPalette>(cx, |v, w, c| v.open_center(">", w, c));
    routing::on_workspace::<ShowKeyboardShortcuts>(cx, |v, w, c| v.open_center(">", w, c));
    routing::on_workspace::<ToggleLineComment>(cx, |v, w, c| {
        v.comment_lines(LineComment::Toggle, w, c)
    });
    routing::on_workspace::<AddLineComment>(cx, |v, w, c| v.comment_lines(LineComment::Add, w, c));
    routing::on_workspace::<RemoveLineComment>(cx, |v, w, c| {
        v.comment_lines(LineComment::Remove, w, c)
    });
    routing::on_workspace::<ToggleBlockComment>(cx, |v, w, c| v.toggle_block_comment(w, c));
    routing::on_workspace::<CopyLineUp>(cx, |v, w, c| v.duplicate_lines(Direction::Up, w, c));
    routing::on_workspace::<CopyLineDown>(cx, |v, w, c| v.duplicate_lines(Direction::Down, w, c));
    routing::on_workspace::<MoveLineUp>(cx, |v, w, c| v.move_lines(Direction::Up, w, c));
    routing::on_workspace::<MoveLineDown>(cx, |v, w, c| v.move_lines(Direction::Down, w, c));
    routing::on_workspace::<DeleteLine>(cx, |v, w, c| v.delete_line(w, c));
    routing::on_workspace::<InsertLineBelow>(cx, |v, w, c| v.insert_line(false, w, c));
    routing::on_workspace::<InsertLineAbove>(cx, |v, w, c| v.insert_line(true, w, c));
    routing::on_workspace::<JoinLines>(cx, |v, w, c| v.join_lines(w, c));
    routing::on_workspace::<TrimTrailingWhitespace>(cx, |v, w, c| v.trim_trailing_whitespace(w, c));
    routing::on_workspace::<SortLinesAscending>(cx, |v, w, c| v.sort_lines(false, w, c));
    routing::on_workspace::<SortLinesDescending>(cx, |v, w, c| v.sort_lines(true, w, c));
    routing::on_workspace::<TransformToUppercase>(cx, |v, w, c| v.transform_case(true, w, c));
    routing::on_workspace::<TransformToLowercase>(cx, |v, w, c| v.transform_case(false, w, c));
    routing::on_workspace::<ToggleExplorer>(cx, |v, w, c| v.toggle_explorer(w, c));
    routing::on_workspace::<ShowExplorer>(cx, |v, w, c| v.show_explorer(w, c));
    routing::on_workspace::<ToggleWordWrap>(cx, |v, w, c| v.toggle_word_wrap(w, c));
    routing::on_workspace::<ToggleFullScreen>(cx, |_, w, _| w.toggle_fullscreen());
    routing::on_workspace::<Unfold>(cx, |v, w, c| v.unfold(w, c));
    routing::on_workspace::<UnfoldAll>(cx, |v, w, c| v.unfold_all(w, c));
    routing::on_workspace::<ExpandSelection>(cx, |v, w, c| v.expand_selection(w, c));
    routing::on_workspace::<ShrinkSelection>(cx, |v, w, c| v.shrink_selection(w, c));
    routing::on_workspace::<SelectLine>(cx, |v, w, c| v.select_line(w, c));
    routing::on_workspace::<AddCursorsToLineEnds>(cx, |v, w, c| v.add_cursors_to_line_ends(w, c));
    routing::on_workspace::<AddNextOccurrence>(cx, |v, w, c| v.add_next_occurrence(w, c));
    routing::on_workspace::<SelectAllOccurrences>(cx, |v, w, c| v.select_all_occurrences(w, c));
    routing::on_workspace::<GoToBracket>(cx, |v, w, c| v.go_to_bracket(w, c));
    routing::on_workspace::<FindNext>(cx, |v, _, c| v.find_match(true, c));
    routing::on_workspace::<FindPrevious>(cx, |v, _, c| v.find_match(false, c));
    routing::on_workspace::<NextTab>(cx, |v, w, c| v.cycle_tab(true, w, c));
    routing::on_workspace::<PreviousTab>(cx, |v, w, c| v.cycle_tab(false, w, c));
    routing::on_workspace::<SelectTab1>(cx, |v, w, c| v.select_tab_number(1, w, c));
    routing::on_workspace::<SelectTab2>(cx, |v, w, c| v.select_tab_number(2, w, c));
    routing::on_workspace::<SelectTab3>(cx, |v, w, c| v.select_tab_number(3, w, c));
    routing::on_workspace::<SelectTab4>(cx, |v, w, c| v.select_tab_number(4, w, c));
    routing::on_workspace::<SelectTab5>(cx, |v, w, c| v.select_tab_number(5, w, c));
    routing::on_workspace::<SelectTab6>(cx, |v, w, c| v.select_tab_number(6, w, c));
    routing::on_workspace::<SelectTab7>(cx, |v, w, c| v.select_tab_number(7, w, c));
    routing::on_workspace::<SelectTab8>(cx, |v, w, c| v.select_tab_number(8, w, c));
    routing::on_workspace::<SelectTab9>(cx, |v, w, c| v.select_tab_number(9, w, c));
    routing::on_workspace::<NextProblem>(cx, |v, w, c| v.go_to_problem(true, w, c));
    routing::on_workspace::<PreviousProblem>(cx, |v, w, c| v.go_to_problem(false, w, c));
    routing::on_workspace::<GoBack>(cx, |v, w, c| v.go_history(false, w, c));
    routing::on_workspace::<GoForward>(cx, |v, w, c| v.go_history(true, w, c));
    routing::on_workspace::<GoToLine>(cx, |v, w, c| v.open_go_to_line(w, c));
    routing::on_workspace::<CloseAllFiles>(cx, |v, w, c| v.close_all_files(w, c));
    routing::on_workspace::<ReopenClosedFile>(cx, |v, w, c| v.reopen_closed_file(w, c));
    routing::on_workspace::<CopyFilePath>(cx, |v, _, c| v.copy_file_path(false, c));
    routing::on_workspace::<CopyRelativeFilePath>(cx, |v, _, c| v.copy_file_path(true, c));
    routing::on_workspace::<RevealInFinder>(cx, |v, _, c| v.reveal_in_finder(c));
    language::install(cx);
}

#[cfg(test)]
mod tests {
    // Explicit imports: `super::*` would bring in GPUI's `test` macro through `gpui_kit::*`
    // and shadow Rust's `#[test]`.
    use super::{
        Check, CloseAction, KeyScope, MenuId, MenuState, close_action, commands, key_bindings,
        menus, shortcut,
    };
    use gpui_kit::{Keystroke, Menu, MenuItem, SystemMenuType};
    use std::collections::HashSet;
    use tandem_core::windows::ViewKind;

    /// The keys main.rs binds itself.
    const MAIN_KEYS: &[&str] = &[
        "cmd-,",
        "cmd-o",
        "cmd-s",
        "cmd-alt-s",
        "cmd-shift-s",
        "cmd-p",
        "cmd-shift-f",
        "cmd-f",
        "cmd-alt-f",
        "cmd-n",
        "cmd-w",
        "cmd-shift-d",
        "cmd-=",
        "cmd--",
        "ctrl-`",
        "cmd-q",
        "cmd-alt-b",
        "cmd-l",
        "cmd-shift-m",
        "alt-shift-f",
        "shift-f12",
        "cmd-shift-o",
        "cmd-.",
        "cmd-alt-c",
    ];

    fn parse(sequence: &'static str) -> Vec<Keystroke> {
        sequence
            .split_whitespace()
            .map(|part| Keystroke::parse(part).unwrap())
            .collect()
    }

    /// The name of every action item, descending into submenus.
    fn action_names(items: &[MenuItem]) -> Vec<String> {
        let mut names = Vec::new();
        for item in items {
            match item {
                MenuItem::Action { name, .. } => names.push(name.to_string()),
                MenuItem::Submenu(menu) => names.extend(action_names(&menu.items)),
                _ => {}
            }
        }
        names
    }

    fn menu_names(menus: &[Menu]) -> Vec<String> {
        menus.iter().map(|menu| menu.name.to_string()).collect()
    }

    /// The Code view with a file open: every command is enabled, and ⌘W reads "Close File".
    fn file_open() -> MenuState {
        MenuState {
            view: Some(ViewKind::Code),
            has_tab: true,
            ..Default::default()
        }
    }

    /// The action item named `name`, in any menu or submenu.
    fn item<'a>(menus: &'a [Menu], name: &str) -> &'a MenuItem {
        fn find<'a>(items: &'a [MenuItem], name: &str) -> Option<&'a MenuItem> {
            items.iter().find_map(|item| match item {
                MenuItem::Action { name: title, .. } if title.as_ref() == name => Some(item),
                MenuItem::Submenu(menu) => find(&menu.items, name),
                _ => None,
            })
        }
        menus
            .iter()
            .find_map(|menu| find(&menu.items, name))
            .unwrap_or_else(|| panic!("there is no {name} item"))
    }

    /// Whether the item named `name` is enabled.
    fn enabled(menus: &[Menu], name: &str) -> bool {
        matches!(
            item(menus, name),
            MenuItem::Action {
                disabled: false,
                ..
            }
        )
    }

    /// Whether the item named `name` shows a check mark.
    fn checked(menus: &[Menu], name: &str) -> bool {
        matches!(item(menus, name), MenuItem::Action { checked: true, .. })
    }

    /// Whether any menu or submenu has an item named `name`.
    fn has_item(menus: &[Menu], name: &str) -> bool {
        menus
            .iter()
            .any(|menu| action_names(&menu.items).iter().any(|title| title == name))
    }

    #[test]
    fn key_bindings_has_one_binding_per_key_and_a_terminal_override_per_not_terminal_key() {
        let expected: usize = commands()
            .iter()
            .map(|spec| match spec.scope {
                KeyScope::NotTerminal => spec.keys.len() * 2,
                KeyScope::Global | KeyScope::Editor => spec.keys.len(),
            })
            .sum();
        let bindings = key_bindings();
        assert!(expected > 0);
        assert_eq!(bindings.len(), expected);
        let disabled = bindings
            .iter()
            .filter(|binding| gpui_kit::is_no_action(binding.action()))
            .count();
        let not_terminal: usize = commands()
            .iter()
            .filter(|spec| spec.scope == KeyScope::NotTerminal)
            .map(|spec| spec.keys.len())
            .sum();
        assert_eq!(disabled, not_terminal);
    }

    #[test]
    fn titles_are_unique_and_every_bound_command_shows_its_shortcut() {
        let specs = commands();
        let mut titles = HashSet::new();
        for spec in &specs {
            assert!(!spec.title.is_empty());
            assert!(titles.insert(spec.title), "{} is listed twice", spec.title);
            if !spec.keys.is_empty() {
                assert!(
                    !spec.shortcut.is_empty(),
                    "{} has no shortcut label",
                    spec.title
                );
            }
        }
    }

    #[test]
    fn registry_keys_clash_neither_with_each_other_nor_with_main_rs() {
        let registry: Vec<(&str, Vec<Keystroke>)> = commands()
            .iter()
            .flat_map(|spec| spec.keys.iter().map(|&key| (key, parse(key))))
            .collect();
        let main: Vec<(&str, Vec<Keystroke>)> =
            MAIN_KEYS.iter().map(|&key| (key, parse(key))).collect();
        for (index, (key, sequence)) in registry.iter().enumerate() {
            for (other_index, (other, other_sequence)) in registry.iter().enumerate() {
                if index == other_index {
                    continue;
                }
                assert_ne!(sequence, other_sequence, "{key} is bound twice");
                assert!(
                    !other_sequence.starts_with(sequence),
                    "{key} is a prefix of {other}"
                );
            }
            for (main_key, main_sequence) in &main {
                assert_ne!(sequence, main_sequence, "{key} is already bound in main.rs");
                assert!(
                    !sequence.starts_with(main_sequence),
                    "{key} starts with {main_key}, which main.rs binds"
                );
            }
        }
        for key in ["cmd-h", "cmd-alt-h", "cmd-m", "cmd-alt-n"] {
            assert!(
                registry.iter().any(|(bound, _)| *bound == key),
                "{key} is not a registry key"
            );
        }
    }

    /// The menu titled `title`.
    fn menu<'a>(menus: &'a [Menu], title: &str) -> &'a Menu {
        menus
            .iter()
            .find(|menu| menu.name.as_ref() == title)
            .unwrap_or_else(|| panic!("there is no {title} menu"))
    }

    /// A menu's items as text: an action's name, "---" for a separator, and the name of a
    /// submenu or system menu in brackets.
    fn item_labels(items: &[MenuItem]) -> Vec<String> {
        items
            .iter()
            .map(|item| match item {
                MenuItem::Action { name, .. } => name.to_string(),
                MenuItem::Separator => "---".into(),
                MenuItem::Submenu(menu) => format!("[{}]", menu.name),
                MenuItem::SystemMenu(menu) => format!("[{}]", menu.name),
            })
            .collect()
    }

    #[test]
    fn menus_list_every_command_once_in_its_own_menu() {
        let menus = menus(&file_open());
        assert_eq!(
            menu_names(&menus),
            [
                "Tandem",
                "File",
                "Edit",
                "Selection",
                "View",
                "Go",
                "Code",
                "Chat",
                "Window",
                "Help"
            ]
        );
        for spec in commands() {
            let found: Vec<&Menu> = menus
                .iter()
                .filter(|menu| action_names(&menu.items).contains(&spec.title.to_string()))
                .collect();
            assert_eq!(found.len(), 1, "{} is not in exactly one menu", spec.title);
            assert_eq!(found[0].name.as_ref(), spec.menu.title(), "{}", spec.title);
            let count = action_names(&found[0].items)
                .iter()
                .filter(|name| *name == spec.title)
                .count();
            assert_eq!(count, 1, "{} is listed {count} times", spec.title);
        }
        for menu in &menus {
            assert!(
                !action_names(&menu.items).is_empty(),
                "{} has no action",
                menu.name
            );
        }
        let view = menu(&menus, "View");
        let palette = view
            .items
            .iter()
            .position(
                |item| matches!(item, MenuItem::Action { name, .. } if name.as_ref() == "Command Palette…"),
            )
            .unwrap();
        assert!(palette > 0);
        assert!(matches!(view.items[palette - 1], MenuItem::Separator));
    }

    #[test]
    fn app_menu_follows_the_mac_layout() {
        let menus = menus(&file_open());
        let app = menu(&menus, "Tandem");
        assert_eq!(
            item_labels(&app.items),
            [
                "About Tandem",
                "---",
                "Settings…",
                "---",
                "[Services]",
                "---",
                "Hide Tandem",
                "Hide Others",
                "Show All",
                "---",
                "Quit Tandem"
            ]
        );
        assert!(matches!(
            &app.items[4],
            MenuItem::SystemMenu(services) if services.menu_type == SystemMenuType::Services
        ));
    }

    #[test]
    fn window_and_help_menus() {
        let menus = menus(&file_open());
        assert_eq!(
            item_labels(&menu(&menus, "Window").items),
            ["Minimize", "Zoom", "---", "Bring All to Front"]
        );
        assert_eq!(
            item_labels(&menu(&menus, "Help").items),
            ["Keyboard Shortcuts…"]
        );
    }

    #[test]
    fn renamed_commands_keep_their_shortcuts() {
        assert_eq!(shortcut("Show Main Window"), "⇧⌘N");
        assert_eq!(shortcut("New Conversation"), "⌥⌘N");
        assert_eq!(shortcut("Increase Editor Text Size"), "⌘=");
        assert_eq!(shortcut("Quick Open…"), "⌘P");
        assert_eq!(shortcut("Hide Tandem"), "⌘H");
        assert_eq!(shortcut("Minimize"), "⌘M");
        assert_eq!(shortcut("New Window"), "");
        assert_eq!(shortcut("Quick Open"), "");
        assert_eq!(shortcut("Increase Text Size"), "");
    }

    #[test]
    fn the_view_menu_keeps_its_order() {
        let menus = menus(&file_open());
        let names = action_names(&menu(&menus, "View").items);
        assert_eq!(
            names[..17],
            [
                "Toggle Chat",
                "Swap File Tree and Chat",
                "Quick Open…",
                "Search Project…",
                "Compare with Disk",
                "Use Disk Version",
                "Toggle Terminal",
                "Show Problems",
                "Increase Editor Text Size",
                "Decrease Editor Text Size",
                "Command Palette…",
                "Switch Agents and Code",
                "Agents View",
                "Code View",
                "Toggle File Explorer",
                "Show Explorer",
                "Toggle Panel",
            ]
        );
    }

    #[test]
    fn comment_commands_are_a_separate_group_in_edit() {
        let menus = menus(&file_open());
        let edit = menu(&menus, "Edit");
        let position = |title: &str| {
            edit.items
                .iter()
                .position(
                    |item| matches!(item, MenuItem::Action { name, .. } if name.as_ref() == title),
                )
                .unwrap_or_else(|| panic!("{title} is not in Edit"))
        };
        let toggle = position("Toggle Line Comment");
        assert!(toggle > 0);
        assert!(matches!(edit.items[toggle - 1], MenuItem::Separator));
        assert_eq!(position("Toggle Block Comment"), toggle + 1);
        assert_eq!(position("Add Line Comment"), toggle + 2);
        assert_eq!(position("Remove Line Comment"), toggle + 3);
    }

    #[test]
    fn line_commands_are_in_edit_and_selection() {
        let menus = menus(&file_open());
        let items = |title: &str| action_names(&menu(&menus, title).items);
        assert_eq!(
            items("Selection"),
            [
                "Select All",
                "Expand Selection",
                "Shrink Selection",
                "Select Line",
                "Copy Line Up",
                "Copy Line Down",
                "Move Line Up",
                "Move Line Down",
                "Add Cursor Above",
                "Add Cursor Below",
                "Add Cursors to Line Ends",
                "Add Next Occurrence",
                "Select All Occurrences"
            ]
        );
        let edit = items("Edit");
        for title in [
            "Delete Line",
            "Insert Line Below",
            "Insert Line Above",
            "Join Lines",
            "Trim Trailing Whitespace",
            "Sort Lines Ascending",
            "Sort Lines Descending",
            "Transform to Uppercase",
            "Transform to Lowercase",
        ] {
            assert!(
                edit.iter().any(|name| name == title),
                "{title} is not in Edit"
            );
        }
    }

    #[test]
    fn layout_commands_are_in_view() {
        let menus = menus(&file_open());
        let view = menu(&menus, "View");
        let names = action_names(&view.items);
        for title in ["Toggle File Explorer", "Toggle Panel", "Unfold All"] {
            assert!(
                names.iter().any(|name| name == title),
                "{title} is not in View"
            );
        }
    }

    #[test]
    fn selection_commands_are_in_selection_and_go() {
        let menus = menus(&file_open());
        let items = |title: &str| action_names(&menu(&menus, title).items);
        assert!(
            items("Go").iter().any(|name| name == "Go to Bracket"),
            "Go to Bracket is not in Go"
        );
        assert!(
            items("Selection")
                .iter()
                .any(|name| name == "Select All Occurrences"),
            "Select All Occurrences is not in Selection"
        );
    }

    #[test]
    fn go_menu_has_tab_commands_and_a_switch_tab_submenu() {
        let menus = menus(&file_open());
        let go = menu(&menus, "Go");
        let submenus: Vec<&Menu> = go
            .items
            .iter()
            .filter_map(|item| match item {
                MenuItem::Submenu(menu) => Some(menu),
                _ => None,
            })
            .collect();
        assert_eq!(submenus.len(), 1);
        assert_eq!(submenus[0].name.as_ref(), "Switch Tab");
        let expected: Vec<String> = (1..=9).map(|n| format!("Go to Tab {n}")).collect();
        assert_eq!(action_names(&submenus[0].items), expected);
        let next_tab = go
            .items
            .iter()
            .position(
                |item| matches!(item, MenuItem::Action { name, .. } if name.as_ref() == "Next Tab"),
            )
            .expect("Next Tab is not in Go");
        let switch_tab = go
            .items
            .iter()
            .position(|item| matches!(item, MenuItem::Submenu(_)))
            .unwrap();
        assert!(next_tab < switch_tab);
        let names = action_names(&go.items);
        for title in ["Next Problem", "Previous Problem", "Previous Tab"] {
            assert!(
                names.iter().any(|name| name == title),
                "{title} is not in Go"
            );
        }
    }

    #[test]
    fn go_menu_starts_with_back_forward_and_go_to_line() {
        let menus = menus(&file_open());
        let go = menu(&menus, "Go");
        assert_eq!(
            action_names(&go.items)[..3],
            ["Back", "Forward", "Go to Line…"]
        );
        assert!(matches!(go.items[2], MenuItem::Separator));
    }

    #[test]
    fn keys_the_shell_needs_are_disabled_in_the_terminal() {
        let bindings = key_bindings();
        for key in ["ctrl-g", "ctrl--", "ctrl-_", "ctrl-r"] {
            let keystroke = Keystroke::parse(key).unwrap();
            assert!(
                bindings.iter().any(|binding| {
                    gpui_kit::is_no_action(binding.action())
                        && binding.match_keystrokes(std::slice::from_ref(&keystroke)) == Some(false)
                        && binding.predicate().map(|predicate| predicate.to_string())
                            == Some("Terminal".into())
                }),
                "{key} is not disabled in the terminal"
            );
        }
    }

    #[test]
    fn find_next_and_previous_follow_replace_in_edit() {
        let menus = menus(&file_open());
        let labels = item_labels(&menu(&menus, "Edit").items);
        let replace = labels
            .iter()
            .position(|label| label == "Replace in File…")
            .expect("Replace in File… is not in Edit");
        assert_eq!(
            labels[replace..replace + 3],
            ["Replace in File…", "Find Next", "Find Previous"]
        );
    }

    #[test]
    fn file_commands_follow_close_file_in_two_groups() {
        let menus = menus(&file_open());
        let labels = item_labels(&menu(&menus, "File").items);
        let close = labels
            .iter()
            .position(|label| label == "Close File")
            .expect("Close File is not in File");
        assert_eq!(
            labels[close..],
            [
                "Close File",
                "---",
                "Close All Files",
                "Reopen Closed File",
                "---",
                "Copy Path of Active File",
                "Copy Relative Path of Active File",
                "Reveal Active File in Finder"
            ]
        );
    }

    #[test]
    fn insert_snippet_is_in_the_code_menu_without_a_key() {
        let spec = commands()
            .into_iter()
            .find(|spec| spec.title == "Insert Snippet…")
            .expect("Insert Snippet… is a registry command");
        assert_eq!(spec.menu, MenuId::Code);
        assert_eq!(spec.shortcut, "");
        assert!(spec.keys.is_empty());
        let menus = menus(&file_open());
        let code = menu(&menus, "Code");
        assert!(
            action_names(&code.items)
                .iter()
                .any(|name| name == "Insert Snippet…"),
            "Insert Snippet… is not in Code"
        );
    }

    #[test]
    fn trigger_parameter_hints_is_shift_cmd_space_in_the_editor() {
        let spec = commands()
            .into_iter()
            .find(|spec| spec.title == "Trigger Parameter Hints")
            .expect("Trigger Parameter Hints is a registry command");
        assert_eq!(spec.menu, MenuId::Code);
        assert_eq!(spec.shortcut, "⇧⌘Space");
        assert_eq!(spec.keys, ["cmd-shift-space"]);
        assert_eq!(spec.scope, KeyScope::Editor);
    }

    #[test]
    fn rename_symbol_is_f2_in_the_editor() {
        let spec = commands()
            .into_iter()
            .find(|spec| spec.title == "Rename Symbol…")
            .expect("Rename Symbol… is a registry command");
        assert_eq!(spec.menu, MenuId::Code);
        assert_eq!(spec.shortcut, "F2");
        assert_eq!(spec.keys, ["f2"]);
        assert_eq!(spec.scope, KeyScope::Editor);
    }

    #[test]
    fn the_view_switch_is_cmd_e_everywhere_and_each_view_has_a_command() {
        let spec = commands()
            .into_iter()
            .find(|spec| spec.title == "Switch Agents and Code")
            .expect("Switch Agents and Code is a registry command");
        assert_eq!(spec.menu, MenuId::View);
        assert_eq!(spec.shortcut, "⌘E");
        assert_eq!(spec.keys, ["cmd-e"]);
        assert_eq!(spec.scope, KeyScope::Global);
        for title in ["Agents View", "Code View"] {
            let spec = commands()
                .into_iter()
                .find(|spec| spec.title == title)
                .unwrap_or_else(|| panic!("{title} is not a registry command"));
            assert_eq!(spec.menu, MenuId::View);
            assert!(spec.keys.is_empty());
        }
    }

    #[test]
    fn shortcut_finds_a_command_by_its_title() {
        assert_eq!(shortcut("Quick Open…"), "⌘P");
        assert_eq!(shortcut("Toggle Panel"), "⌘J");
        assert_eq!(shortcut("New Conversation"), "⌥⌘N");
        assert_eq!(shortcut("No Such Command"), "");
    }

    #[test]
    fn every_command_the_chrome_names_is_in_the_registry() {
        use crate::workspace::chrome_logic::Activity;
        let titles: HashSet<&str> = commands().iter().map(|spec| spec.title).collect();
        let named = [
            "Quick Open…",
            "Command Palette…",
            "Toggle File Explorer",
            "Toggle Panel",
            "Toggle Chat",
            "New File…",
            "Save",
            "Compare with Disk",
            "Close File",
            "Go to Line…",
            "Stop Claude",
        ]
        .into_iter()
        .chain(
            Activity::TOP
                .into_iter()
                .chain([Activity::Settings])
                .map(Activity::command),
        );
        for title in named {
            assert!(titles.contains(title), "{title} is not a registry command");
        }
    }

    #[test]
    fn menus_dim_what_the_view_cannot_do() {
        let agents = MenuState {
            view: Some(ViewKind::Agents),
            ..Default::default()
        };
        let code = MenuState {
            view: Some(ViewKind::Code),
            ..Default::default()
        };
        let file = MenuState {
            has_tab: true,
            ..code.clone()
        };

        let shown = menus(&agents);
        for title in ["Save", "Quick Open…", "Toggle Line Comment"] {
            assert!(!enabled(&shown, title), "{title} is enabled in Agents");
        }
        for title in [
            "Undo",
            "Paste",
            "Toggle Terminal",
            "New Conversation",
            "Quit Tandem",
        ] {
            assert!(enabled(&shown, title), "{title} is disabled in Agents");
        }

        let shown = menus(&code);
        for title in ["Quick Open…", "Recent Projects…"] {
            assert!(enabled(&shown, title), "{title} is disabled in Code");
        }
        for title in ["Save", "Format Buffer"] {
            assert!(
                !enabled(&shown, title),
                "{title} is enabled in Code without a file"
            );
        }

        let shown = menus(&file);
        for title in ["Save", "Format Buffer", "Toggle Line Comment"] {
            assert!(
                enabled(&shown, title),
                "{title} is disabled with a file open"
            );
        }

        let shown = menus(&MenuState::default());
        for title in ["About Tandem", "Show Main Window", "Quit Tandem"] {
            assert!(
                enabled(&shown, title),
                "{title} is disabled with no window in front"
            );
        }
        assert!(!enabled(&shown, "New Conversation"));
    }

    #[test]
    fn menus_check_the_toggles_that_are_on() {
        let state = MenuState {
            on: vec![Check::Chat, Check::WordWrap],
            ..file_open()
        };
        let menus = menus(&state);
        assert!(checked(&menus, "Toggle Chat"));
        assert!(checked(&menus, "Toggle Word Wrap"));
        assert!(!checked(&menus, "Toggle Terminal"));
    }

    #[test]
    fn allow_and_deny_answer_a_waiting_request() {
        let specs = commands();
        let find = |title: &str| {
            specs
                .iter()
                .find(|spec| spec.title == title)
                .unwrap_or_else(|| panic!("there is no {title} command"))
        };
        let allow = find("Allow Request");
        assert_eq!(allow.keys, ["cmd-alt-enter"]);
        assert_eq!(allow.shortcut, "⌥⌘↩");
        assert_eq!(allow.menu, MenuId::Chat);
        let deny = find("Deny Request");
        assert_eq!(deny.keys, ["cmd-alt-backspace"]);
        assert_eq!(deny.shortcut, "⌥⌘⌫");
        assert_eq!(deny.menu, MenuId::Chat);

        let agents = MenuState {
            view: Some(ViewKind::Agents),
            ..Default::default()
        };
        let shown = menus(&agents);
        for title in ["Allow Request", "Deny Request"] {
            assert!(
                !enabled(&shown, title),
                "{title} is enabled with no request waiting"
            );
        }
        let shown = menus(&MenuState {
            permission_pending: true,
            ..agents
        });
        for title in ["Allow Request", "Deny Request"] {
            assert!(
                enabled(&shown, title),
                "{title} is disabled while a request waits"
            );
        }
    }

    #[test]
    fn close_reads_close_file_only_with_a_file_open() {
        let file = file_open();
        let agents = MenuState {
            view: Some(ViewKind::Agents),
            ..Default::default()
        };
        let menus_with_file = menus(&file);
        assert!(has_item(&menus_with_file, "Close File"));
        assert!(!has_item(&menus_with_file, "Close Window"));
        for state in [
            agents,
            MenuState {
                settings_in_front: true,
                ..file.clone()
            },
        ] {
            let menus = menus(&state);
            assert!(has_item(&menus, "Close Window"), "{state:?}");
            assert!(!has_item(&menus, "Close File"), "{state:?}");
        }
    }

    #[test]
    fn close_closes_the_file_then_the_window() {
        assert_eq!(close_action(Some(ViewKind::Code), true), CloseAction::File);
        assert_eq!(
            close_action(Some(ViewKind::Code), false),
            CloseAction::Window
        );
        assert_eq!(
            close_action(Some(ViewKind::Agents), true),
            CloseAction::Window
        );
        assert_eq!(close_action(None, true), CloseAction::Window);
    }
}
