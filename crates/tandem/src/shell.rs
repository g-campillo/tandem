//! The root view of a window. The Shell switches between the Agents view (the conversation
//! in the centre) and the Code view (the editor of the selected conversation's project, with
//! the same conversation in its chat pane). It owns the window's one conversation view and
//! creates a project's Workspace only when its Code view first shows.

use crate::appearance::ui_fonts;
use crate::conversations::conversations;
use crate::failures::{self, note_parts};
use crate::routing;
use crate::workspace::commands::{
    self, Check, CloseAction, MenuState, ToggleBottomPanel, close_action, shortcut,
};
use crate::workspace::fonts::{FaceStyle as _, Fonts};
use crate::workspace::settings_window::open_or_retarget;
use crate::workspace::{
    AllowPermission, CheckMyWork, ConversationLayout, ConversationRequest, ConversationView,
    DenyPermission, DisplayGlobal, FocusChat, NewTask, NoticeKind, OpenProject, Settings,
    SettingsPageKey, SharedLook, StopClaude, ToggleTerminal, Workspace, WorkspaceEvent,
    apply_look_to_window, refresh_display, terminal_font, tooltip,
};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonGroup};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::*;
use gpui_kit::*;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tandem_claude::Command;
use tandem_core::sidebar::SidebarProject;
use tandem_core::windows::{
    ChatWidth, OpenWindow, Selected, SidebarSide, TerminalPaneWidth, ViewKind, WindowKind,
};
use tandem_core::{Project, Store};
use tandem_terminal::TerminalView;

// The Agents view's render helpers and pure logic, in a file of their own beside this one.
// As a module of the Shell, they reach its fields.
#[path = "agents_terminal.rs"]
mod agents_terminal;
#[path = "agents_view.rs"]
mod agents_view;
#[path = "terminal_pane.rs"]
mod terminal_pane;

actions!(tandem, [ShowAgents, ShowCode, ToggleView]);

/// The side of the Agents view's sidebar in every window, as Settings → Appearance sets it.
pub(crate) struct SidebarSideGlobal(pub SidebarSide);

impl Global for SidebarSideGlobal {}

/// How wide the Agents view's conversation is in every window, as Settings → Appearance
/// sets it.
pub(crate) struct ChatWidthGlobal(pub ChatWidth);

impl Global for ChatWidthGlobal {}

/// How wide the Agents view's terminal pane is in every window, as the user last dragged
/// it.
pub(crate) struct TerminalWidthGlobal(pub TerminalPaneWidth);

impl Global for TerminalWidthGlobal {}

/// The title of the command that switches the view, as the registry lists it.
const SWITCH_VIEW: &str = "Switch Agents and Code";

/// What Allow Request and Deny Request say when no permission request waits.
const NO_REQUEST: &str = "No request is waiting for an answer.";

/// The notification id of info notices, so a new one replaces the last one instead of
/// stacking.
struct InfoNotice;

/// The notification id of error notices, with their text as the key: errors stack, but one
/// that repeats (a backup that fails at every try) replaces its own notice.
struct ErrorNotice;

/// An error notification that stays until the user closes it: `text` titles `detail` (the
/// error itself) when there is one, and is the whole notification otherwise.
pub(crate) fn error_notification(text: &str, detail: Option<&str>) -> Notification {
    let (title, body) = note_parts(text, detail);
    let note = Notification::error(body).autohide(false);
    match title {
        Some(title) => note.title(title),
        None => note,
    }
}

/// The commands that work in both views. Each has one app-wide listener, which finds the
/// window when it runs (see `routing`).
pub(crate) fn install_actions(cx: &mut App) {
    routing::on_shell::<ShowAgents>(cx, |s, w, c| s.set_view(ViewKind::Agents, w, c));
    routing::on_shell::<ShowCode>(cx, |s, w, c| s.set_view(ViewKind::Code, w, c));
    routing::on_shell::<ToggleView>(cx, |s, w, c| s.toggle_view(w, c));
    routing::on_shell::<OpenProject>(cx, |s, w, c| s.choose_folder(w, c));
    routing::on_shell::<NewTask>(cx, |s, w, c| s.new_task(w, c));
    routing::on_shell::<StopClaude>(cx, |s, _, c| s.send(Command::Stop, c));
    routing::on_shell::<CheckMyWork>(cx, |s, _, c| s.send(Command::CheckMyWork, c));
    routing::on_shell::<AllowPermission>(cx, |s, _, c| s.answer_permission(true, c));
    routing::on_shell::<DenyPermission>(cx, |s, _, c| s.answer_permission(false, c));
    routing::on_shell::<FocusChat>(cx, |s, w, c| s.focus_chat(w, c));
    routing::on_shell::<Settings>(cx, |s, w, c| s.open_settings(w, c));
    routing::on_shell::<ToggleTerminal>(cx, |s, w, c| s.toggle_terminal(w, c));
    routing::on_shell::<ToggleBottomPanel>(cx, |s, w, c| s.toggle_bottom_panel(w, c));
}

/// The root view of a window: its view, its selected conversation and the editors of the
/// projects whose Code view it has shown.
pub(crate) struct Shell {
    store: Arc<Mutex<Store>>,
    /// The window this Shell is the root of.
    window: AnyWindowHandle,
    /// The main window, or the window of one project.
    kind: WindowKind,
    view: ViewKind,
    /// The conversation shown, and its project.
    selected: Option<Selected>,
    /// The window's one conversation view: centred in the Agents view, in the chat pane of
    /// the Code view.
    conversation: Entity<ConversationView>,
    /// The editor of each project, by project key, made when the Code view first shows it.
    workspaces: HashMap<String, Entity<Workspace>>,
    /// The Code view with no project selected.
    welcome: Option<Entity<Workspace>>,
    /// The Agents view's sidebar: the projects and their conversations, newest first.
    sidebar: Vec<SidebarProject>,
    /// The projects, by key, whose sidebar list shows every conversation. Kept in memory
    /// only.
    expanded: HashSet<String>,
    /// The dot of each conversation at its last state change, so the sidebar is drawn
    /// again only when one changes.
    dots: HashMap<String, Option<agents_view::Dot>>,
    /// The projects opened last, for the Agents view with no conversation selected.
    recent: Vec<String>,
    /// Whether the Agents view shows the terminal pane. Not saved: a window opens without it.
    terminal_open: bool,
    /// The Agents view's shell of each project, by project key, started when the pane first
    /// shows the project. It ends with Stop, when its project goes to a window of its own,
    /// or with the window. The Code view's terminal is another shell.
    terminals: HashMap<String, Entity<TerminalView>>,
    /// The window background last set, so it is set only when it changes.
    look_background: Option<WindowBackgroundAppearance>,
    /// The question before the window closes is on screen, so a second close does nothing.
    closing_prompt: bool,
    _subscriptions: Vec<Subscription>,
}

impl Shell {
    /// The Shell of a new window of `kind`. A project window shows its project; a main
    /// window comes back as `restore` says, or opens the last project of an older release in
    /// the Agents view. The main window never shows a project with a window of its own.
    pub fn new(
        store: Arc<Mutex<Store>>,
        kind: WindowKind,
        restore: Option<OpenWindow>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let own_root = match &kind {
            WindowKind::Project { root } => Some(root.as_str()),
            WindowKind::Main => None,
        };
        window.set_window_title(&window_title(own_root));
        let conversation = cx.new(|cx| ConversationView::new(window, cx));
        let subscriptions = vec![
            crate::appearance::install(window, cx),
            cx.subscribe_in(&conversation, window, Self::on_conversation_request),
            cx.subscribe(&conversations(cx), Self::on_conversation_event),
            cx.observe_global_in::<SharedLook>(window, |this, window, cx| {
                this.apply_look(window, cx)
            }),
            // Reduce transparency and Increase contrast, as last read from macOS.
            cx.observe_global_in::<DisplayGlobal>(window, |this, window, cx| {
                this.apply_look(window, cx)
            }),
            // The Agents view moves its sidebar to the side chosen in Settings at once.
            cx.observe_global_in::<SidebarSideGlobal>(window, |_, _, cx| cx.notify()),
            // The Agents view's conversation takes the width chosen in Settings at once.
            cx.observe_global_in::<ChatWidthGlobal>(window, |_, _, cx| cx.notify()),
            // The terminal pane takes the width dragged in another window at once.
            cx.observe_global_in::<TerminalWidthGlobal>(window, |_, _, cx| cx.notify()),
            // With no window in front, shortcuts and menu commands go to the window that was
            // in front last, and an open Settings window shows its settings. A change to the
            // display settings in System Settings arrives when a window comes to the front.
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    routing::set_last_active(window.window_handle(), cx);
                    this.retarget_settings(window, cx);
                    // macOS posts no notification when Reduce motion changes, so read it
                    // again whenever a Tandem window comes to the front.
                    gpui_kit::base::apply_system_reduce_motion(cx);
                    refresh_display(cx);
                    // The window in front draws, and so shows its menus.
                    cx.notify();
                }
            }),
        ];
        let last_project = store
            .lock()
            .ok()
            .and_then(|store| store.last_project().ok().flatten());
        let own_windows = routing::own_window_projects(&routing::window_kinds(cx));
        let (view, project) = initial_window(&kind, restore.clone(), last_project);
        let project = project.filter(|project| shows_project(&kind, project, &own_windows));
        let mut shell = Self {
            store,
            window: window.window_handle(),
            kind,
            view: ViewKind::Agents,
            selected: None,
            conversation,
            workspaces: HashMap::new(),
            welcome: None,
            sidebar: Vec::new(),
            expanded: HashSet::new(),
            dots: HashMap::new(),
            recent: Vec::new(),
            terminal_open: false,
            terminals: HashMap::new(),
            look_background: None,
            closing_prompt: false,
            _subscriptions: subscriptions,
        };
        shell.load_sidebar(cx);
        shell.apply_look(window, cx);
        // The saved fonts, before a Workspace exists to set them.
        let fonts = Fonts::resolve(
            &cx.global::<SharedLook>().0.fonts,
            &cx.text_system().all_font_names(),
        );
        crate::appearance::set_fonts(cx, &fonts);
        shell.view = view;
        if let Some(project) = project {
            let task = restore
                .and_then(|window| window.selected)
                .filter(|selected| selected.project == project)
                .map(|selected| selected.task);
            shell.open_saved(project, task, window, cx);
        }
        shell.show_view(view, window, cx);
        shell
    }

    /// Whether this window shows the project `project` (its key): a project window shows only
    /// its project, and the main window every project without a window of its own.
    fn shows(&self, project: &str, cx: &App) -> bool {
        let own_windows = routing::own_window_projects(&routing::window_kinds(cx));
        shows_project(&self.kind, project, &own_windows)
    }

    /// Brings the window to the front and shows conversation `task` of `project`, or the
    /// project's initial conversation when `task` is none and the window shows another
    /// project. A conversation that shows already stays where it is.
    pub(crate) fn reveal(
        &mut self,
        project: String,
        task: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.activate_window();
        let shown = self
            .selected
            .as_ref()
            .is_some_and(|selected| selected.project == project);
        match task {
            Some(task) => self.show_from_sidebar(project, task, window, cx),
            None if !shown => self.select_project(project, window, cx),
            None => {}
        }
    }

    /// Lets the project at `root` (its key) go to a window of its own. Its editor saves and
    /// closes, and when this window shows the project it shows the next project in the
    /// sidebar, or none. Refuses while the editor cannot close; its notice says why.
    pub(crate) fn detach_project(
        &mut self,
        root: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(workspace) = self.workspaces.get(root).cloned() {
            if !workspace.update(cx, |workspace, cx| workspace.flush_for_close(cx)) {
                return false;
            }
            self.workspaces.remove(root);
        }
        self.terminals.remove(root);
        if self
            .selected
            .as_ref()
            .is_some_and(|selected| selected.project == root)
        {
            let mut elsewhere = routing::own_window_projects(&routing::window_kinds(cx));
            elsewhere.insert(root.to_owned());
            if let Some(next) = agents_view::next_project(&self.sidebar, root, &elsewhere) {
                self.select_project(next, window, cx);
            }
            // With no next project, or when it could not open.
            if self
                .selected
                .as_ref()
                .is_some_and(|selected| selected.project == root)
            {
                self.clear_selection(window, cx);
            }
        }
        true
    }

    /// Whether a terminal of the project at `root` (its key) runs a command: its shell in
    /// the Agents view or its terminal in the Code view.
    pub(crate) fn busy_terminal_for(&self, root: &str, cx: &App) -> bool {
        self.terminals
            .get(root)
            .is_some_and(|terminal| terminal.read(cx).is_busy())
            || self
                .workspaces
                .get(root)
                .is_some_and(|workspace| workspace.read(cx).terminal_busy(cx))
    }

    /// Shows no conversation: the Agents view offers to open a folder, and the Code view
    /// shows the welcome view.
    fn clear_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.conversation
            .update(cx, |conversation, cx| conversation.clear(window, cx));
        for workspace in self.all_workspaces() {
            workspace.update(cx, |workspace, _| workspace.forget_chat_requests());
        }
        window.set_window_title(&window_title(None));
        self.selected = None;
        self.terminal_open = false;
        if self.view == ViewKind::Code {
            self.current_workspace(window, cx);
        }
        routing::save_windows(cx);
        self.retarget_settings(window, cx);
        cx.notify();
    }

    /// Shows `view`, and remembers it for the next launch.
    pub fn set_view(&mut self, view: ViewKind, window: &mut Window, cx: &mut Context<Self>) {
        self.show_view(view, window, cx);
        routing::save_windows(cx);
        self.retarget_settings(window, cx);
        cx.notify();
    }

    /// Shows the other view (⌘E).
    pub fn toggle_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_view(toggled(self.view), window, cx);
    }

    /// Lays out the window for `view`: the conversation centred and the composer focused in
    /// the Agents view; the editor of the selected project, made when first shown, in the
    /// Code view.
    fn show_view(&mut self, view: ViewKind, window: &mut Window, cx: &mut Context<Self>) {
        self.view = view;
        let layout = match view {
            ViewKind::Agents => ConversationLayout::Centered,
            ViewKind::Code => ConversationLayout::Pane,
        };
        self.conversation
            .update(cx, |conversation, cx| conversation.set_layout(layout, cx));
        match view {
            ViewKind::Agents => self.conversation.update(cx, |conversation, cx| {
                conversation.focus_composer(window, cx)
            }),
            ViewKind::Code => {
                self.current_workspace(window, cx);
            }
        }
    }

    /// Shows conversation `task` of the project `project` (its key), and remembers it for
    /// the next launch. The Code view shows that project's editor. A project that this
    /// window does not show opens in the window that shows it.
    pub fn select(
        &mut self,
        project: String,
        task: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.shows(&project, cx) {
            routing::show_elsewhere(project, Some(task), cx);
            return;
        }
        let root = PathBuf::from(&project);
        self.conversation.update(cx, |conversation, cx| {
            conversation.show(&root, &task, window, cx)
        });
        // What waited for the conversation shown before must not go to this one.
        for workspace in self.all_workspaces() {
            workspace.update(cx, |workspace, _| workspace.forget_chat_requests());
        }
        window.set_window_title(&window_title(Some(&project)));
        self.selected = Some(Selected { project, task });
        self.follow_terminal_pane(cx);
        if self.view == ViewKind::Code {
            self.current_workspace(window, cx);
        }
        routing::save_windows(cx);
        self.retarget_settings(window, cx);
        cx.notify();
    }

    /// Starts a new conversation in `project` and shows it: the project's newest empty
    /// conversation that nothing else uses, else a new one.
    pub fn new_conversation(
        &mut self,
        project: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match conversations(cx).update(cx, |registry, cx| registry.create(Path::new(&project), cx))
        {
            Ok(task) => self.select(project, task, window, cx),
            Err(error) => self.fail(failures::START_CONVERSATION, error, cx),
        }
    }

    /// New Conversation: in the selected project, or in a folder the user picks when none
    /// is selected.
    fn new_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self
            .selected
            .as_ref()
            .map(|selected| selected.project.clone())
        {
            Some(project) => self.new_conversation(project, window, cx),
            None => self.choose_folder(window, cx),
        }
    }

    /// Opens the project folder at `path` on its selected conversation (else its newest,
    /// else a new one), in the view shown now. A project window opens another folder in the
    /// main window.
    pub fn open_folder(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let project = match Project::open(&path) {
            Ok(project) => project,
            Err(error) => {
                self.fail(failures::OPEN_PROJECT, error, cx);
                return;
            }
        };
        if !self.shows(project.key(), cx) {
            routing::show_elsewhere(project.key().to_owned(), None, cx);
            return;
        }
        match conversations(cx).read(cx).initial_task(&project.root) {
            Ok(task) => self.select(project.key().to_owned(), task, window, cx),
            Err(error) => self.fail(failures::OPEN_CONVERSATIONS, error, cx),
        }
    }

    /// Opens the saved project `project` (its key) on `task` when it is still one of the
    /// project's conversations, else as `open_folder` does. The folder may be gone; its
    /// conversations still show.
    fn open_saved(
        &mut self,
        project: String,
        task: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let task = match task.filter(|task| self.has_task(&project, task)) {
            Some(task) => Ok(task),
            None => conversations(cx).read(cx).initial_task(Path::new(&project)),
        };
        match task {
            Ok(task) => self.select(project, task, window, cx),
            Err(error) => self.fail(failures::OPEN_CONVERSATIONS, error, cx),
        }
    }

    /// Whether the store has conversation `task` in `project`.
    fn has_task(&self, project: &str, task: &str) -> bool {
        self.store
            .lock()
            .ok()
            .and_then(|store| store.chat_tasks(project).ok())
            .is_some_and(|tasks| tasks.iter().any(|summary| summary.id == task))
    }

    /// Asks for a project folder with the system's folder picker, then opens it.
    pub fn choose_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open project folder".into()),
        });
        let weak = cx.entity().downgrade();
        window
            .spawn(cx, async move |cx| {
                let result = selected.await;
                let _ = weak.update_in(cx, |shell, window, cx| match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            shell.open_folder(path, window, cx);
                        }
                    }
                    Ok(Ok(None)) => {}
                    _ => shell.notice(failures::FOLDER_PICKER, cx),
                });
            })
            .detach();
    }

    /// The Workspace the Code view shows: the editor of the selected project, made the first
    /// time it is asked for, or the welcome view with no project selected. A project whose
    /// folder is gone gets none: the Code view says so instead.
    pub fn current_workspace(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<Workspace>> {
        let Some(project) = self
            .selected
            .as_ref()
            .map(|selected| selected.project.clone())
        else {
            if let Some(welcome) = &self.welcome {
                return Some(welcome.clone());
            }
            let welcome = self.new_workspace(None, window, cx);
            self.welcome = Some(welcome.clone());
            return Some(welcome);
        };
        if let Some(workspace) = self.workspaces.get(&project) {
            return Some(workspace.clone());
        }
        if agents_view::folder_missing(&project) {
            return None;
        }
        let workspace = self.new_workspace(Some(PathBuf::from(&project)), window, cx);
        self.workspaces.insert(project, workspace.clone());
        Some(workspace)
    }

    /// The Workspace that the Code view shows, while the window shows the Code view. The
    /// editor's commands act on it (`routing::on_workspace`).
    pub(crate) fn code_workspace(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<Workspace>> {
        if self.view != ViewKind::Code {
            return None;
        }
        self.current_workspace(window, cx)
    }

    /// A Workspace for the project at `root`, or the welcome view, showing the window's
    /// conversation in its chat pane.
    fn new_workspace(
        &mut self,
        root: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<Workspace> {
        let store = self.store.clone();
        let workspace = cx.new(|cx| Workspace::new(store, root, window, cx));
        let conversation = self.conversation.clone();
        workspace.update(cx, |workspace, cx| {
            workspace.set_conversation(conversation, cx)
        });
        self._subscriptions.push(cx.subscribe_in(
            &workspace,
            window,
            |this, _, event: &WorkspaceEvent, window, cx| match event {
                WorkspaceEvent::OpenFolder(path) => this.open_folder(path.clone(), window, cx),
                WorkspaceEvent::OpenSettings => this.open_settings(window, cx),
                WorkspaceEvent::Notice { text, kind, detail } => {
                    this.show_notice(text.clone(), *kind, detail.clone(), cx)
                }
            },
        ));
        workspace
    }

    /// The Workspace the Code view shows now, without making one.
    fn shown_workspace(&self) -> Option<Entity<Workspace>> {
        match &self.selected {
            Some(selected) => self.workspaces.get(&selected.project).cloned(),
            None => self.welcome.clone(),
        }
    }

    /// Every Workspace of the window.
    fn all_workspaces(&self) -> Vec<Entity<Workspace>> {
        self.workspaces
            .values()
            .cloned()
            .chain(self.welcome.clone())
            .collect()
    }

    /// The Workspace whose settings the Settings window shows: the Code-view editor of the
    /// selected project when it exists, else the welcome view, which shows the window's
    /// conversation too. So Settings' Claude page always shows the selected conversation.
    pub fn settings_source(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<Workspace> {
        if let Some(workspace) = self
            .selected
            .as_ref()
            .and_then(|selected| self.workspaces.get(&selected.project))
        {
            return workspace.clone();
        }
        if let Some(welcome) = &self.welcome {
            return welcome.clone();
        }
        let welcome = self.new_workspace(None, window, cx);
        self.welcome = Some(welcome.clone());
        welcome
    }

    /// Opens the app's Settings window on this window's settings source, or brings it to
    /// the front and shows that source. Either way, Settings reads the saved Claude
    /// preferences and checks the setup again (`Workspace::refresh_settings`).
    pub fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let source = self.settings_source(window, cx);
        source.update(cx, |workspace, cx| workspace.refresh_settings(cx));
        if let Some(handle) = routing::settings_window(cx) {
            // Fails only while that window handles the click that got here, and then it is
            // in front already.
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, _| window.activate_window());
            });
        }
        open_or_retarget(source, cx);
    }

    /// Tandem → About Tandem: opens Settings on its About page. Settings starts a new page
    /// state (`SettingsPageKey`), so the page picked afterwards stays picked.
    pub fn open_about(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.default_global::<SettingsPageKey>().0 += 1;
        self.open_settings(window, cx);
    }

    /// Makes an open Settings window show this window's settings source again, after the
    /// selection or the view changed or the window came to the front. Settings shows only
    /// the window that was in front last (`routing::settings_shell_window`). The source
    /// also reads its setup and the saved Claude preferences again, so About and the
    /// Claude page show this window's.
    pub(crate) fn retarget_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if routing::settings_window(cx).is_some()
            && routing::settings_shell_window(cx) == Some(self.window)
        {
            let source = self.settings_source(window, cx);
            open_or_retarget(source.clone(), cx);
            source.update(cx, |workspace, cx| workspace.refresh_settings(cx));
        }
    }

    /// Sends `command` to the shown conversation.
    fn send(&self, command: Command, cx: &App) {
        self.conversation.read(cx).send(command);
    }

    /// Whether a permission request waits in the shown conversation.
    fn permission_pending(&self, cx: &App) -> bool {
        self.conversation
            .read(cx)
            .state()
            .is_some_and(|state| state.pending_permission.is_some())
    }

    /// ⌥⌘↩ and ⌥⌘⌫: allows or denies the request waiting in the shown conversation, or says
    /// that none waits.
    fn answer_permission(&mut self, allow: bool, cx: &mut Context<Self>) {
        match permission_answer(self.permission_pending(cx), allow) {
            Some(command) => self.send(command, cx),
            None => self.inform(NO_REQUEST, cx),
        }
    }

    /// ⌘L: shows the chat pane and focuses its composer in the Code view, and focuses the
    /// composer in the Agents view.
    fn focus_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.view {
            ViewKind::Code => {
                if let Some(workspace) = self.current_workspace(window, cx) {
                    workspace.update(cx, |workspace, cx| workspace.focus_chat(window, cx));
                }
            }
            ViewKind::Agents => self.conversation.update(cx, |conversation, cx| {
                conversation.focus_composer(window, cx)
            }),
        }
    }

    /// What the menu bar shows while this window is in front (`commands::sync_menus`).
    /// `workspace` is the Workspace the Code view draws.
    fn menu_state(
        &self,
        workspace: Option<&Entity<Workspace>>,
        window: &Window,
        cx: &App,
    ) -> MenuState {
        let mut state = MenuState {
            view: Some(self.view),
            permission_pending: self.permission_pending(cx),
            ..Default::default()
        };
        match self.view {
            ViewKind::Code => {
                if let Some(workspace) = workspace {
                    workspace.read(cx).fill_menu_state(&mut state);
                }
            }
            // The Agents view's terminal pane is its panel.
            ViewKind::Agents if self.terminal_open => {
                state.on.extend([Check::Terminal, Check::Panel]);
            }
            ViewKind::Agents => {}
        }
        if window.is_fullscreen() {
            state.on.push(Check::FullScreen);
        }
        state
    }

    /// ⌘W: closes the Code view's active file, or the window when no file is open, after
    /// the same checks as its close button (`should_close`).
    pub(crate) fn close_file_or_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let workspace = self.code_workspace(window, cx);
        let has_tab = workspace
            .as_ref()
            .is_some_and(|workspace| workspace.read(cx).has_tab());
        match close_action(Some(self.view), has_tab) {
            CloseAction::File => {
                if let Some(workspace) = workspace {
                    workspace.update(cx, |workspace, cx| workspace.close_file(false, window, cx));
                }
            }
            CloseAction::Window => {
                // When it asks first, its prompt closes the window after "Stop and Close".
                if self.should_close(window, cx) {
                    window.remove_window();
                }
            }
        }
    }

    /// Whether the window closes now. While Claude works in a conversation of the window's
    /// projects, or a terminal of the window runs a command, the window stays open and asks
    /// first, with Keep Running on Escape: "Stop and Close" stops those
    /// conversations, saves the window and closes it, which ends its terminals. Else the
    /// window saves and closes, as `flush_for_close` allows.
    pub(crate) fn should_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.closing_prompt {
            return false;
        }
        let question = close_question(self.running_here(cx), self.busy_terminals_here(cx), false);
        let Some((question, answers)) = question else {
            return self.flush_for_close(cx);
        };
        self.closing_prompt = true;
        let answer = window.prompt(PromptLevel::Warning, &question, None, &answers, cx);
        cx.spawn_in(window, async move |this, cx| {
            let stop = matches!(answer.await, Ok(1));
            let _ = this.update_in(cx, |this, window, cx| {
                this.closing_prompt = false;
                if stop {
                    this.stop_here(cx);
                    if this.flush_for_close(cx) {
                        window.remove_window();
                    }
                }
            });
        })
        .detach();
        false
    }

    /// The number of conversations of the window's projects that run a turn.
    fn running_here(&self, cx: &App) -> usize {
        let own_windows = routing::own_window_projects(&routing::window_kinds(cx));
        conversations(cx)
            .read(cx)
            .running_where(|project| shows_project(&self.kind, project, &own_windows))
    }

    /// The number of the window's terminals that run a command: the Agents view's shells
    /// and the Code view's terminals.
    pub(crate) fn busy_terminals_here(&self, cx: &App) -> usize {
        let shells = self
            .terminals
            .values()
            .filter(|terminal| terminal.read(cx).is_busy())
            .count();
        let code = self
            .all_workspaces()
            .iter()
            .filter(|workspace| workspace.read(cx).terminal_busy(cx))
            .count();
        shells + code
    }

    /// Stops every conversation of the window's projects that runs a turn.
    fn stop_here(&self, cx: &App) {
        let own_windows = routing::own_window_projects(&routing::window_kinds(cx));
        conversations(cx)
            .read(cx)
            .stop_where(|project| shows_project(&self.kind, project, &own_windows));
    }

    /// Saves the window's drafts and layout before it closes. Refuses, and says why, while
    /// a Workspace cannot close.
    pub fn flush_for_close(&mut self, cx: &mut Context<Self>) -> bool {
        // Every Workspace flushes, so each one says why it cannot close.
        let mut close = true;
        for workspace in self.all_workspaces() {
            close &= workspace.update(cx, |workspace, cx| workspace.flush_for_close(cx));
        }
        close
    }

    /// The window as the next launch restores it.
    pub fn snapshot(&self) -> OpenWindow {
        OpenWindow {
            kind: self.kind.clone(),
            view: self.view,
            selected: self.selected.clone(),
        }
    }

    /// Applies the shared look's opacity and blur to the window, as the display settings
    /// allow, and the terminal font to the Agents view's shells.
    fn apply_look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prefs = cx.global::<SharedLook>().0.clone();
        apply_look_to_window(&prefs, window, &mut self.look_background, cx);
        let font = terminal_font(ui_fonts(cx));
        for terminal in self.terminals.values() {
            terminal.update(cx, |terminal, cx| terminal.set_font(font.clone(), cx));
        }
        cx.notify();
    }

    /// Shows `text` in a notification: an error stays until the user closes it, any other
    /// notice hides by itself and replaces the last one. An error with a `detail` (the
    /// error itself) has `text` as its title and the detail below it (`error_notification`).
    /// It shows in the Settings window when that is in front and shows this window's
    /// settings (`routing::notice_window`).
    pub(crate) fn show_notice(
        &self,
        text: impl Into<String>,
        kind: NoticeKind,
        detail: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let text = text.into();
        let own = self.window;
        // The window may be busy with what got here.
        cx.defer(move |cx| {
            let handle = routing::notice_window(
                own,
                cx.active_window(),
                routing::settings_window(cx),
                routing::settings_shell_window(cx),
            );
            let note = match kind {
                NoticeKind::Error => {
                    let key = match &detail {
                        Some(detail) => format!("{text}\n{detail}"),
                        None => text.clone(),
                    };
                    error_notification(&text, detail.as_deref()).id1::<ErrorNotice>(key)
                }
                NoticeKind::Info => Notification::info(text).autohide(true).id::<InfoNotice>(),
            };
            let _ = handle.update(cx, |_, window, cx| window.push_notification(note, cx));
        });
    }

    /// Shows `text` as an error that stays until the user closes it.
    pub(crate) fn notice(&self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.show_notice(text, NoticeKind::Error, None, cx)
    }

    /// Reports a failure: `summary` (from `failures`) titles an error notification whose
    /// body is the error, with its causes.
    pub(crate) fn fail(
        &self,
        summary: &str,
        error: impl std::fmt::Display,
        cx: &mut Context<Self>,
    ) {
        self.show_notice(summary, NoticeKind::Error, Some(format!("{error:#}")), cx)
    }

    /// Shows `text` as a short note that hides by itself: a refusal or an outcome.
    pub(crate) fn inform(&self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.show_notice(text, NoticeKind::Info, None, cx)
    }

    /// Carries out what the conversation view asks: what needs the editor shows the Code
    /// view first.
    fn on_conversation_request(
        &mut self,
        _: &Entity<ConversationView>,
        request: &ConversationRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match request {
            ConversationRequest::OpenFile { path, line } => {
                let (path, line) = (path.clone(), *line);
                self.in_code_view(
                    move |workspace, window, cx| workspace.open_file(path, false, line, window, cx),
                    window,
                    cx,
                );
            }
            ConversationRequest::OpenStepFile(target) => {
                let target = target.clone();
                self.in_code_view(
                    move |workspace, window, cx| workspace.open_step_file(target, window, cx),
                    window,
                    cx,
                );
            }
            ConversationRequest::ShowTerminal => self.in_code_view(
                |workspace, window, cx| workspace.show_terminal(window, cx),
                window,
                cx,
            ),
            ConversationRequest::OpenSettings => self.open_settings(window, cx),
            ConversationRequest::BeginTakeover(request) => {
                let request = *request;
                match self.project_workspace() {
                    Some(workspace) => workspace.update(cx, |workspace, cx| {
                        workspace.when_loaded(
                            move |workspace, window, cx| {
                                workspace.begin_takeover(request, window, cx)
                            },
                            window,
                            cx,
                        )
                    }),
                    // No editor is open, so no buffer needs saving first.
                    None => self.send(
                        Command::Takeover {
                            request,
                            saved: Vec::new(),
                        },
                        cx,
                    ),
                }
            }
            ConversationRequest::SendWhileBuilding(message) => {
                let message = message.clone();
                match self.project_workspace() {
                    Some(workspace) => workspace.update(cx, |workspace, cx| {
                        workspace.when_loaded(
                            move |workspace, window, cx| {
                                workspace.send_while_building(message, window, cx)
                            },
                            window,
                            cx,
                        )
                    }),
                    // No editor is open, so no buffer needs saving first.
                    None => self.send(Command::Send(message), cx),
                }
            }
            ConversationRequest::NewConversation => {
                if let Some(project) = self.selected.as_ref().map(|s| s.project.clone()) {
                    self.new_conversation(project, window, cx);
                }
            }
            ConversationRequest::SelectConversation(task) => {
                if let Some(project) = self.selected.as_ref().map(|s| s.project.clone()) {
                    self.select(project, task.clone(), window, cx);
                }
            }
            ConversationRequest::Refused(reason) => self.inform(reason.clone(), cx),
        }
    }

    /// The editor of the selected project, when its Code view was shown.
    fn project_workspace(&self) -> Option<Entity<Workspace>> {
        self.selected
            .as_ref()
            .and_then(|selected| self.workspaces.get(&selected.project))
            .cloned()
    }

    /// Shows the Code view, then runs `then` on its Workspace once its project has opened.
    fn in_code_view(
        &mut self,
        then: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.view != ViewKind::Code {
            self.set_view(ViewKind::Code, window, cx);
        }
        // A project whose folder is gone has no editor; the Code view says so.
        if let Some(workspace) = self.current_workspace(window, cx) {
            workspace.update(cx, |workspace, cx| workspace.when_loaded(then, window, cx));
        }
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let workspace = match self.view {
            ViewKind::Code => self.shown_workspace(),
            ViewKind::Agents => None,
        };
        // The menus follow this window while it is in front, and while Settings is in front
        // showing this window's settings: commands go here then, and ⌘W closes Settings.
        let settings_in_front = routing::settings_in_front_of(
            self.window,
            cx.active_window(),
            routing::settings_window(cx),
            routing::settings_shell_window(cx),
        );
        if window.is_window_active() || settings_in_front {
            let mut state = self.menu_state(workspace.as_ref(), window, cx);
            state.settings_in_front = settings_in_front;
            commands::sync_menus(state, cx);
        }
        let content = match (workspace, self.view, &self.selected) {
            // The Workspace draws its own title bar, panes and status bar.
            (Some(workspace), _, _) => workspace.into_any_element(),
            // Only a project whose folder is gone has no editor in the Code view.
            (None, ViewKind::Code, Some(selected)) => {
                self.missing_folder_view(&selected.project, cx)
            }
            (None, _, _) => self.agents_view(window, cx),
        };
        div()
            .id("shell")
            .key_context("Shell")
            .v_flex()
            .size_full()
            .face(&ui_fonts(cx).interface)
            .child(content)
    }
}

/// The Agents | Code switch of the title bar, with `view` selected. A press on it does not
/// move the window.
pub(crate) fn view_switch(view: ViewKind) -> impl IntoElement {
    let hint = tooltip(SWITCH_VIEW, shortcut(SWITCH_VIEW));
    let button = |id: &'static str, label: &'static str, icon: Lucide, shows: ViewKind| {
        Button::new(id)
            .label(label)
            .icon(icon)
            .xsmall()
            .selected(view == shows)
            .toggled(view == shows)
            .tooltip(hint.clone())
            .on_click(move |_, window, cx| {
                let action: Box<dyn Action> = match shows {
                    ViewKind::Agents => Box::new(ShowAgents),
                    ViewKind::Code => Box::new(ShowCode),
                };
                window.dispatch_action(action, cx);
            })
    };
    div()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            ButtonGroup::new("view-switch")
                .child(button(
                    "view-agents",
                    "Agents",
                    Lucide::MessagesSquare,
                    ViewKind::Agents,
                ))
                .child(button("view-code", "Code", Lucide::CodeXml, ViewKind::Code)),
        )
}

/// What a window of `kind` shows when it opens: its view and the project it selects. A
/// project window shows its project, in its saved view; a saved main window comes back as
/// it was; else the main window opens a last project from an older release in the Agents
/// view, or nothing.
fn initial_window(
    kind: &WindowKind,
    restore: Option<OpenWindow>,
    last_project: Option<String>,
) -> (ViewKind, Option<String>) {
    let restore = restore.filter(|window| window.kind == *kind);
    match (kind, restore) {
        (WindowKind::Project { root }, restore) => (
            restore.map_or(ViewKind::Agents, |window| window.view),
            Some(root.clone()),
        ),
        (WindowKind::Main, Some(window)) => (
            window.view,
            window.selected.map(|selected| selected.project),
        ),
        (WindowKind::Main, None) => (ViewKind::Agents, last_project),
    }
}

/// The safe answer of a native question, which keeps things as they are. It is the
/// question's Cancel button: AppKit and gpui-pre give it Escape, and no button answers
/// Return.
const KEEP_RUNNING: &str = "Keep Running";

/// The question before a window closes (or, when `quitting`, before Quit), and its answers
/// with Keep Running first, which Escape chooses. `conversations` counts the conversations
/// that run a turn, `terminals` the terminals that run a command. With neither there is
/// no question. The second answer stops them.
pub(crate) fn close_question(
    conversations: usize,
    terminals: usize,
    quitting: bool,
) -> Option<(String, [PromptButton; 2])> {
    let working = match conversations {
        0 => None,
        1 => Some("Claude is working in 1 conversation".to_owned()),
        _ => Some(format!(
            "Claude is working in {conversations} conversations"
        )),
    };
    let running = match terminals {
        0 => None,
        1 => Some("a command is running in 1 terminal".to_owned()),
        _ => Some(format!("commands are running in {terminals} terminals")),
    };
    let what = match (working, running) {
        (None, None) => return None,
        (Some(working), None) => working,
        (None, Some(running)) => sentence_start(&running),
        (Some(working), Some(running)) => format!("{working} and {running}"),
    };
    let them = if conversations + terminals == 1 {
        "it"
    } else {
        "them"
    };
    let (action, stop) = if quitting {
        ("quit", "Stop and Quit")
    } else {
        ("close this window", "Stop and Close")
    };
    Some((
        format!("{what}. Stop {them} and {action}?"),
        [PromptButton::cancel(KEEP_RUNNING), PromptButton::new(stop)],
    ))
}

/// The question before a project with a running command moves to its own window, and
/// its answers, Keep Running first, which Escape chooses.
pub(crate) fn detach_question(name: &str) -> (String, [PromptButton; 2]) {
    (
        format!(
            "A command is running in {name}’s terminal. Stop it and open {name} in a new window?"
        ),
        [
            PromptButton::cancel(KEEP_RUNNING),
            PromptButton::new("Stop and Open"),
        ],
    )
}

/// `text` with its first letter in upper case, to start a sentence.
fn sentence_start(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

/// Whether a window of `kind` shows the project `project`: a project window shows only its
/// project, and the main window every project that is not in `own_windows`.
fn shows_project(kind: &WindowKind, project: &str, own_windows: &HashSet<String>) -> bool {
    match kind {
        WindowKind::Project { root } => root == project,
        WindowKind::Main => !own_windows.contains(project),
    }
}

/// The other view.
fn toggled(view: ViewKind) -> ViewKind {
    match view {
        ViewKind::Agents => ViewKind::Code,
        ViewKind::Code => ViewKind::Agents,
    }
}

/// The name of the project at `root`: its folder's name, or the root itself.
pub(crate) fn project_name(root: &str) -> String {
    Path::new(root).file_name().map_or_else(
        || root.to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// Pure: the command that answers a permission request, or `None` when none waits.
fn permission_answer(pending: bool, allow: bool) -> Option<Command> {
    pending.then_some(Command::Permission { allow })
}

/// The window's title: "<project name> — Tandem", or "Tandem" with no project.
fn window_title(project: Option<&str>) -> String {
    match project {
        Some(root) => format!("{} — Tandem", project_name(root)),
        None => "Tandem".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        close_question, detach_question, initial_window, permission_answer, shows_project, toggled,
        window_title,
    };
    use gpui_kit::PromptButton;
    use std::collections::HashSet;
    use tandem_claude::Command;
    use tandem_core::windows::{OpenWindow, Selected, ViewKind, WindowKind};

    fn saved(view: ViewKind, project: Option<&str>) -> OpenWindow {
        OpenWindow {
            kind: WindowKind::Main,
            view,
            selected: project.map(|project| Selected {
                project: project.to_owned(),
                task: "task".to_owned(),
            }),
        }
    }

    fn project(root: &str) -> WindowKind {
        WindowKind::Project {
            root: root.to_owned(),
        }
    }

    #[test]
    fn a_saved_main_window_comes_back_in_its_view_with_its_project() {
        assert_eq!(
            initial_window(
                &WindowKind::Main,
                Some(saved(ViewKind::Code, Some("/saved"))),
                Some("/last".to_owned()),
            ),
            (ViewKind::Code, Some("/saved".to_owned()))
        );
        assert_eq!(
            initial_window(&WindowKind::Main, Some(saved(ViewKind::Agents, None)), None),
            (ViewKind::Agents, None)
        );
    }

    #[test]
    fn a_last_project_alone_opens_in_the_agents_view() {
        assert_eq!(
            initial_window(&WindowKind::Main, None, Some("/last".to_owned())),
            (ViewKind::Agents, Some("/last".to_owned()))
        );
    }

    #[test]
    fn nothing_or_a_main_window_saved_empty_opens_the_agents_view_with_no_project() {
        assert_eq!(
            initial_window(&WindowKind::Main, None, None),
            (ViewKind::Agents, None)
        );
        // --no-restore starts the main window this way.
        assert_eq!(
            initial_window(
                &WindowKind::Main,
                Some(saved(ViewKind::Agents, None)),
                Some("/last".to_owned()),
            ),
            (ViewKind::Agents, None)
        );
    }

    #[test]
    fn a_saved_project_window_is_not_the_main_window() {
        let window = OpenWindow {
            kind: project("/saved"),
            ..saved(ViewKind::Code, Some("/saved"))
        };
        assert_eq!(
            initial_window(&WindowKind::Main, Some(window), Some("/last".to_owned())),
            (ViewKind::Agents, Some("/last".to_owned()))
        );
    }

    #[test]
    fn a_project_window_shows_its_project_in_its_saved_view() {
        let window = OpenWindow {
            kind: project("/b"),
            ..saved(ViewKind::Code, Some("/b"))
        };
        assert_eq!(
            initial_window(&project("/b"), Some(window), Some("/last".to_owned())),
            (ViewKind::Code, Some("/b".to_owned()))
        );
        assert_eq!(
            initial_window(&project("/b"), None, Some("/last".to_owned())),
            (ViewKind::Agents, Some("/b".to_owned()))
        );
        // The main window's saved state is not the project window's.
        assert_eq!(
            initial_window(
                &project("/b"),
                Some(saved(ViewKind::Code, Some("/a"))),
                None
            ),
            (ViewKind::Agents, Some("/b".to_owned()))
        );
    }

    #[test]
    fn a_project_window_shows_only_its_project() {
        let none = HashSet::new();
        assert!(shows_project(&project("/b"), "/b", &none));
        assert!(!shows_project(&project("/b"), "/a", &none));
    }

    #[test]
    fn the_main_window_shows_every_project_without_a_window_of_its_own() {
        let own = HashSet::from(["/b".to_owned()]);
        assert!(shows_project(&WindowKind::Main, "/a", &own));
        assert!(!shows_project(&WindowKind::Main, "/b", &own));
    }

    #[test]
    fn the_view_switch_goes_to_the_other_view() {
        assert_eq!(toggled(ViewKind::Agents), ViewKind::Code);
        assert_eq!(toggled(ViewKind::Code), ViewKind::Agents);
    }

    #[test]
    fn close_question_counts_conversations_and_terminals() {
        assert_eq!(close_question(0, 0, false), None);
        assert_eq!(close_question(0, 0, true), None);
        let closing = |question: &str| {
            Some((
                question.to_owned(),
                [
                    PromptButton::cancel("Keep Running"),
                    PromptButton::new("Stop and Close"),
                ],
            ))
        };
        assert_eq!(
            close_question(1, 0, false),
            closing("Claude is working in 1 conversation. Stop it and close this window?")
        );
        assert_eq!(
            close_question(3, 0, false),
            closing("Claude is working in 3 conversations. Stop them and close this window?")
        );
        assert_eq!(
            close_question(0, 1, false),
            closing("A command is running in 1 terminal. Stop it and close this window?")
        );
        assert_eq!(
            close_question(0, 2, false),
            closing("Commands are running in 2 terminals. Stop them and close this window?")
        );
        assert_eq!(
            close_question(1, 1, false),
            closing(
                "Claude is working in 1 conversation and a command is running in 1 terminal. \
                 Stop them and close this window?"
            )
        );
    }

    #[test]
    fn close_question_before_quit() {
        let quitting = |question: &str| {
            Some((
                question.to_owned(),
                [
                    PromptButton::cancel("Keep Running"),
                    PromptButton::new("Stop and Quit"),
                ],
            ))
        };
        assert_eq!(
            close_question(1, 0, true),
            quitting("Claude is working in 1 conversation. Stop it and quit?")
        );
        assert_eq!(
            close_question(0, 2, true),
            quitting("Commands are running in 2 terminals. Stop them and quit?")
        );
    }

    #[test]
    fn detach_question_names_the_project() {
        assert_eq!(
            detach_question("tandem"),
            (
                "A command is running in tandem’s terminal. Stop it and open tandem in a new window?"
                    .to_owned(),
                [
                    PromptButton::cancel("Keep Running"),
                    PromptButton::new("Stop and Open"),
                ]
            )
        );
    }

    #[test]
    fn keep_running_answers_escape_and_the_stop_answer_does_not() {
        let questions = [
            close_question(1, 0, false),
            close_question(0, 2, true),
            Some(detach_question("tandem")),
        ];
        for (_, [safe, stop]) in questions.into_iter().flatten() {
            assert_eq!(safe, PromptButton::cancel("Keep Running"));
            assert!(safe.is_cancel());
            assert!(!stop.is_cancel(), "{stop:?} would answer Escape");
        }
    }

    #[test]
    fn the_title_names_the_project_folder() {
        assert_eq!(
            window_title(Some("/Users/me/code/tandem")),
            "tandem — Tandem"
        );
        assert_eq!(window_title(Some("/")), "/ — Tandem");
        assert_eq!(window_title(None), "Tandem");
    }

    #[test]
    fn permission_answer_needs_a_waiting_request() {
        assert_eq!(
            permission_answer(true, true),
            Some(Command::Permission { allow: true })
        );
        assert_eq!(
            permission_answer(true, false),
            Some(Command::Permission { allow: false })
        );
        assert_eq!(permission_answer(false, true), None);
    }
}
