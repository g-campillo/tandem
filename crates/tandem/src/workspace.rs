mod breadcrumbs;
mod chat;
mod chat_jobs;
mod chat_layout;
mod chat_logic;
mod chat_timeline;
mod chat_tools;
mod chat_transcript;
mod chat_view;
mod chrome;
mod chrome_logic;
mod code_view;
pub mod commands;
mod composer_attach;
mod composer_complete;
mod composer_logic;
mod composer_queue;
mod conversation;
mod drafts;
pub(crate) mod fonts;
mod hover;
mod ide;
mod look;
mod pane_logic;
mod panels;
mod panes;
mod provider;
mod question_dialog;
mod settings;
mod settings_languages;
mod settings_look;
pub(crate) mod settings_window;
mod tool_icons;
mod tools;
mod usage_rings;
mod view;
use chat::ChatUi;
use chat_logic::{BottomTab, PanelFocus, next_bottom, panel_focus};
pub(crate) use chrome_logic::tooltip;
pub(crate) use conversation::{ConversationLayout, ConversationRequest, ConversationView};
pub(crate) use ide::EditorPrefsVersion;
use look::LookUi;
pub(crate) use look::{
    DisplayGlobal, SharedLook, apply_look_to_window, refresh_display, terminal_font,
};
use panes::PaneUi;
pub(crate) use panes::SharedPanes;
pub use panes::SwapPanes;
pub(crate) use settings::SettingsPageKey;
use settings::SettingsUi;
pub use settings::runtime_status;
use tools::Development;

use crate::confirm::{Confirm, open_confirm};
use crate::failures;
use crate::routing::{self, Target};
use anyhow::{Context as _, Result, anyhow};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::{
    EditorState, InputEditsEvent, InputEvent, InputState, Position, TabSize,
};
use gpui_kit::*;
use notify::Watcher as _;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tandem_claude::Command;
use tandem_core::*;
use tandem_terminal::{Terminal, TerminalView};

actions!(
    tandem,
    [
        Quit,
        OpenProject,
        ShowRecent,
        Save,
        SaveAll,
        SaveCopy,
        QuickOpen,
        ProjectSearch,
        FindInFile,
        ReplaceInFile,
        NewFile,
        CloseFile,
        ToggleTerminal,
        Changes,
        UseDiskVersion,
        ZoomIn,
        ZoomOut,
        FormatFile,
        References,
        Symbols,
        Settings,
        ToggleChat,
        FocusChat,
        NewTask,
        StopClaude,
        ShowProblems,
        CheckMyWork,
        AllowPermission,
        DenyPermission
    ]
);

/// Claude edits the files on disk during a takeover, so the editor writes none of them.
const TAKEOVER_SAVE_PAUSED: &str = "Claude is editing files; saving is paused.";

/// What a command that works on the open file says when no file is open.
const OPEN_FILE_FIRST: &str = "Open a file first.";

/// What ⌘W says on a tab with unsaved changes while a dialog is open.
const CLOSE_DIALOG_FIRST: &str = "Close the open dialog first.";

/// How a message from the editor shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoticeKind {
    /// Something failed: a notification that stays until the user closes it.
    Error,
    /// A refusal or a short outcome: a notification that hides by itself.
    Info,
}

/// What a Workspace asks of the Shell that shows it.
pub(crate) enum WorkspaceEvent {
    /// Open the project folder at this path: a recent project was picked.
    OpenFolder(PathBuf),
    /// Open the Settings window.
    OpenSettings,
    /// Show this message in a notification, with `detail` (the error) under it.
    Notice {
        text: String,
        kind: NoticeKind,
        detail: Option<String>,
    },
}

impl EventEmitter<WorkspaceEvent> for Workspace {}

/// Menu/shortcut commands must work even when the old editor focus handle is
/// temporarily absent from the view tree (for example while showing a diff). The Shell
/// installs the commands that also work in the Agents view (`shell::install_actions`).
pub fn install_actions(cx: &mut App) {
    routing::on_workspace::<ShowRecent>(cx, |v, w, c| v.open_recent(w, c));
    routing::on_workspace::<Save>(cx, |v, w, c| v.save_formatted(w, c));
    routing::on_workspace::<SaveAll>(cx, |v, _, c| v.save_all(c));
    routing::on_workspace::<SaveCopy>(cx, |v, w, c| v.save_copy(w, c));
    routing::on_workspace::<QuickOpen>(cx, |v, w, c| v.open_center("", w, c));
    routing::on_workspace::<ProjectSearch>(cx, |v, w, c| v.set_sidebar(Sidebar::Search, w, c));
    routing::on_workspace::<FindInFile>(cx, |v, w, c| v.find_in_file(false, w, c));
    routing::on_workspace::<ReplaceInFile>(cx, |v, w, c| v.find_in_file(true, w, c));
    routing::on_workspace::<NewFile>(cx, |v, w, c| v.set_sidebar(Sidebar::New, w, c));
    // ⌘W closes the Settings window when it is in front, the active file when the Code view
    // has one, and the window otherwise.
    cx.on_action(|_: &CloseFile, cx| match routing::action_target(cx) {
        Target::Settings(settings) => cx.defer(move |cx| {
            let _ = settings.update(cx, |_, window, _| window.remove_window());
        }),
        Target::Root(handle) => {
            routing::defer_on_shell(handle, |s, w, c| s.close_file_or_window(w, c), cx)
        }
        Target::Nothing => {}
    });
    routing::on_workspace::<Changes>(cx, |v, w, c| v.show_diff(w, c));
    routing::on_workspace::<UseDiskVersion>(cx, |v, w, c| v.use_disk(w, c));
    routing::on_workspace::<ZoomIn>(cx, |v, w, c| v.zoom(1.0, w, c));
    routing::on_workspace::<ZoomOut>(cx, |v, w, c| v.zoom(-1.0, w, c));
    routing::on_workspace::<ToggleChat>(cx, |v, _, c| {
        v.chat.visible = !v.chat.visible;
        c.notify();
    });
    routing::on_workspace::<SwapPanes>(cx, |v, _, c| v.swap_panes(c));
    routing::on_workspace::<FormatFile>(cx, |v, w, c| v.format_document(w, c));
    routing::on_workspace::<References>(cx, |v, w, c| {
        v.language_action("textDocument/references", w, c)
    });
    routing::on_workspace::<Symbols>(cx, |v, w, c| {
        v.language_action("textDocument/documentSymbol", w, c)
    });
    routing::on_workspace::<ShowProblems>(cx, |v, _, c| {
        v.bottom = Some(BottomTab::Problems);
        c.notify();
    });
}

struct Tab {
    instance: String,
    language_bound: bool,
    document: Document,
    editor: Entity<EditorState>,
    saving: bool,
    _changes: Subscription,
}
#[derive(Clone, Copy, PartialEq)]
enum Sidebar {
    Files,
    Search,
    New,
}
struct LoadedProject {
    project: Project,
    index: FileIndex,
    state: WorkspaceState,
    documents: Vec<Document>,
    warnings: Vec<String>,
    tools: ProjectTools,
}

pub struct Workspace {
    store: Arc<Mutex<Store>>,
    project: Option<Project>,
    /// The git branch the project is on, as `reconcile` last read it.
    branch: Option<String>,
    index: FileIndex,
    tabs: Vec<Tab>,
    active: Option<usize>,
    query: Entity<InputState>,
    sidebar: Sidebar,
    expanded: HashSet<String>,
    search_hits: Vec<SearchHit>,
    search_cancel: Arc<AtomicBool>,
    search_id: u64,
    status: String,
    error: bool,
    recent: Vec<String>,
    panes: PaneUi,
    look: LookUi,
    look_controls: settings_look::LookControls,
    generation: u64,
    checkpointed: u64,
    checkpoint_inflight: bool,
    reconcile_inflight: bool,
    last_reconcile: Instant,
    last_index: Instant,
    epoch: u64,
    loading: bool,
    /// What waits for the project to finish opening (`when_loaded`).
    after_load: Vec<AfterLoad>,
    copy_inflight: bool,
    disk_events: Arc<AtomicBool>,
    source_generation: Arc<AtomicU64>,
    _watcher: Option<notify::RecommendedWatcher>,
    _subscriptions: Vec<Subscription>,
    terminal: Option<Entity<TerminalView>>,
    /// The visible tab of the panel below the editor; `None` hides the panel.
    bottom: Option<BottomTab>,
    diff: Option<Entity<EditorState>>,
    hover: Entity<hover::HoverTip>,
    ide: ide::IdeUi,
    dev: Development,
    chat: ChatUi,
    settings: SettingsUi,
    commands: commands::CommandsUi,
}

/// Something the Shell asked of a Workspace whose project is still opening.
type AfterLoad = Box<dyn FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>)>;

impl Workspace {
    /// The editor of the project at `initial`, or the welcome view without one. The Shell
    /// that owns the window sets its theme, title and look, and gives the Workspace its
    /// conversation view (`set_conversation`).
    pub fn new(
        store: Arc<Mutex<Store>>,
        initial: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        ide::register_language_rules(cx);
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Filter files · ⇧⌘E"));
        let subscription = cx.subscribe_in(
            &query,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    if this.sidebar == Sidebar::Search {
                        this.search_id += 1;
                        this.search_cancel.store(true, Ordering::Relaxed);
                        this.search_hits.clear();
                    }
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.submit_query(window, cx),
                _ => {}
            },
        );
        let (recent, sequence) = {
            let store = store.lock().unwrap();
            (
                store.recent().unwrap_or_default(),
                store.sequence().unwrap_or(0),
            )
        };
        let panes = PaneUi::load(&store.lock().unwrap());
        let installed = cx.text_system().all_font_names();
        let look = LookUi::load(&store.lock().unwrap(), installed);
        let look_controls =
            settings_look::LookControls::new(&look.prefs, &look.installed, window, cx);
        // A change to the look, the pane layout or the editor settings made in one Workspace
        // holds in every Workspace.
        let shared = [
            cx.observe_global_in::<SharedLook>(window, |this, window, cx| {
                this.adopt_look(window, cx)
            }),
            cx.observe_global::<SharedPanes>(|this, cx| this.adopt_panes(cx)),
            cx.observe_global::<EditorPrefsVersion>(|this, _| this.forget_editor_prefs()),
        ];
        let mut view = Self {
            chat: ChatUi::new(window, cx),
            settings: SettingsUi::default(),
            commands: commands::CommandsUi::default(),
            dev: Development::new(window, cx),
            store,
            project: None,
            branch: None,
            index: FileIndex::default(),
            tabs: Vec::new(),
            active: None,
            query,
            sidebar: Sidebar::Files,
            expanded: HashSet::new(),
            search_hits: Vec::new(),
            search_cancel: Arc::new(AtomicBool::new(false)),
            search_id: 0,
            status: "Open a folder to start. Editing works without AI.".into(),
            error: false,
            recent,
            panes,
            look,
            look_controls,
            generation: sequence,
            checkpointed: sequence,
            checkpoint_inflight: false,
            reconcile_inflight: false,
            last_reconcile: Instant::now(),
            last_index: Instant::now(),
            epoch: 0,
            loading: false,
            after_load: Vec::new(),
            copy_inflight: false,
            disk_events: Arc::new(AtomicBool::new(false)),
            source_generation: Arc::new(AtomicU64::new(0)),
            _watcher: None,
            _subscriptions: [subscription].into_iter().chain(shared).collect(),
            terminal: None,
            bottom: None,
            diff: None,
            hover: cx.new(hover::HoverTip::new),
            ide: ide::IdeUi::default(),
        };
        view.apply_window_look(window, cx);
        view.apply_fonts(cx);
        let weak = cx.entity().downgrade();
        window
            .spawn(cx, async move |cx| {
                loop {
                    smol::Timer::after(Duration::from_millis(500)).await;
                    if weak
                        .update_in(cx, |view, window, cx| {
                            view.checkpoint_async(cx);
                            view.development_tick(window, cx);
                            view.ide_tick(window, cx);
                            view.chat_tick(window, cx);
                            view.pane_tick(cx);
                            view.persist_look(cx);
                            let rescan = view.disk_events.swap(false, Ordering::Relaxed)
                                || view.last_index.elapsed() > Duration::from_secs(30);
                            if !view.loading
                                && (rescan
                                    || view.last_reconcile.elapsed() > Duration::from_secs(2))
                            {
                                view.reconcile(rescan, window, cx);
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        if let Some(path) = initial {
            view.open_project(path, window, cx);
        }
        view
    }

    /// Runs `then` once the project has opened, or now when it is not opening. What the
    /// Shell asks of a Workspace it has just created waits for the project's files and tabs.
    pub(crate) fn when_loaded(
        &mut self,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.loading {
            self.after_load.push(Box::new(then));
        } else {
            then(self, window, cx);
        }
    }

    /// Runs what waited for the project to open (`when_loaded`).
    fn run_after_load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        for then in std::mem::take(&mut self.after_load) {
            then(self, window, cx);
        }
    }

    /// Shows `text` in a notification: an error stays until the user closes it, any other
    /// message hides by itself.
    pub(crate) fn message(&mut self, text: impl Into<String>, error: bool, cx: &mut Context<Self>) {
        self.status = text.into();
        self.error = error;
        if !self.status.is_empty() {
            let kind = if error {
                NoticeKind::Error
            } else {
                NoticeKind::Info
            };
            cx.emit(WorkspaceEvent::Notice {
                text: self.status.clone(),
                kind,
                detail: None,
            });
        }
        cx.notify();
    }

    /// Reports a failure: `summary` (from `failures`) titles an error notification whose
    /// body is the error, with its causes.
    pub(crate) fn fail(
        &mut self,
        summary: &str,
        error: impl std::fmt::Display,
        cx: &mut Context<Self>,
    ) {
        self.status = summary.to_owned();
        self.error = true;
        cx.emit(WorkspaceEvent::Notice {
            text: summary.to_owned(),
            kind: NoticeKind::Error,
            detail: Some(format!("{error:#}")),
        });
        cx.notify();
    }

    /// Records what runs now, which no notification shows: the work shows on screen by itself.
    pub(crate) fn progress(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.status = text.into();
        self.error = false;
        cx.notify();
    }
    fn changed(&mut self, cx: &mut Context<Self>) {
        self.generation = self.generation.saturating_add(1);
        self.hover.update(cx, |tip, cx| tip.hide(cx));
        cx.notify();
    }
    fn snapshot_live(&mut self, cx: &App) {
        let mut changed = false;
        for tab in &mut self.tabs {
            let editor = tab.editor.read(cx);
            if *editor.text() != tab.document.text {
                tab.document.snapshot(editor.text().to_string());
                changed = true;
            }
        }
        // A synchronous flush may see an edit before its queued event. Give
        // that snapshot a fresh sequence so an older background write loses.
        if changed {
            self.generation = self.generation.saturating_add(1);
            for (_, manager) in self.dev.managers() {
                manager.invalidate();
            }
        }
    }
    fn state(&self) -> Option<WorkspaceState> {
        Some(WorkspaceState {
            root: self.project.as_ref()?.key().into(),
            tabs: self.tabs.iter().map(|t| t.document.path.clone()).collect(),
            active: self
                .active
                .and_then(|i| self.tabs.get(i))
                .map(|t| t.document.path.clone()),
            font_size: self.look.fonts.editor.size,
            sequence: self.generation,
        })
    }
    fn flush(&mut self, cx: &App) -> Result<()> {
        self.snapshot_live(cx);
        if let Some(state) = self.state() {
            self.store
                .lock()
                .map_err(|_| anyhow!("Recovery store unavailable"))?
                .checkpoint(
                    &state,
                    &self
                        .tabs
                        .iter()
                        .map(|t| t.document.clone())
                        .collect::<Vec<_>>(),
                )?;
            self.checkpointed = self.generation;
        }
        Ok(())
    }
    /// Saves the drafts and the layout before the window closes. Refuses, with the reason in
    /// the status bar, while a file operation runs.
    pub fn flush_for_close(&mut self, cx: &mut Context<Self>) -> bool {
        if self.tabs.iter().any(|t| t.saving) || self.loading || self.copy_inflight {
            self.message(
                "Wait for the current file operation before closing.",
                true,
                cx,
            );
            return false;
        }
        self.persist_layout(cx);
        self.persist_look(cx);
        match self.flush(cx) {
            Ok(()) => true,
            Err(error) => {
                self.fail(failures::KEEP_DRAFTS_CLOSE_WINDOW, error, cx);
                false
            }
        }
    }
    fn checkpoint_async(&mut self, cx: &mut Context<Self>) {
        if self.checkpoint_inflight || self.checkpointed == self.generation {
            return;
        }
        self.snapshot_live(cx);
        let Some(state) = self.state() else {
            return;
        };
        let documents: Vec<_> = self.tabs.iter().map(|t| t.document.clone()).collect();
        let store = self.store.clone();
        let generation = self.generation;
        self.checkpoint_inflight = true;
        let operation = cx.background_spawn(async move {
            store
                .lock()
                .map_err(|_| anyhow!("Recovery store unavailable"))?
                .checkpoint(&state, &documents)
        });
        cx.spawn(async move |view, cx| {
            let result = operation.await;
            let _ = view.update(cx, |view, cx| {
                view.checkpoint_inflight = false;
                match result {
                    Ok(()) => view.checkpointed = view.checkpointed.max(generation),
                    Err(error) => view.fail(failures::BACK_UP_DRAFTS, error, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Whether the Code view's terminal runs a command.
    pub(crate) fn terminal_busy(&self, cx: &App) -> bool {
        self.terminal
            .as_ref()
            .is_some_and(|terminal| terminal.read(cx).is_busy())
    }

    /// Whether a file is open in a tab: ⌘W then closes it rather than the window.
    pub(crate) fn has_tab(&self) -> bool {
        self.active.is_some()
    }

    /// Fills in what the menu bar needs from this Workspace (`commands::MenuState`).
    pub(crate) fn fill_menu_state(&self, state: &mut commands::MenuState) {
        use commands::Check;
        state.has_tab = self.has_tab();
        let on = [
            (self.chat.visible, Check::Chat),
            (self.commands.explorer_visible, Check::Explorer),
            (self.bottom.is_some(), Check::Panel),
            (self.bottom == Some(BottomTab::Terminal), Check::Terminal),
            (self.editor_prefs().word_wrap, Check::WordWrap),
        ];
        state
            .on
            .extend(on.into_iter().filter(|(on, _)| *on).map(|(_, check)| check));
    }

    /// Opens the project at `path`, once, when the Workspace is created: the Shell shows
    /// another project in a Workspace of its own.
    fn open_project(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.chat.running_here {
            self.message(
                "Claude is still working in this project. Stop it (⌘.) before switching projects.",
                true,
                cx,
            );
            return;
        }
        if self.terminal_busy(cx) {
            self.message(
                "A terminal command is running. Interrupt it before switching projects.",
                true,
                cx,
            );
            return;
        }
        if self.tabs.iter().any(|t| t.saving) || self.copy_inflight {
            self.message(
                "Wait for saving to finish before switching projects.",
                true,
                cx,
            );
            return;
        }
        if let Err(error) = self.flush(cx) {
            self.fail(failures::KEEP_DRAFTS_SWITCH, error, cx);
            return;
        }
        self.epoch += 1;
        let epoch = self.epoch;
        self.loading = true;
        // Move input away from the old editor immediately. A late keyboard
        // event must not become a source edit in a workspace being replaced.
        self.query.update(cx, |query, cx| query.focus(window, cx));
        self.search_cancel.store(true, Ordering::Relaxed);
        self.progress("Opening project and recovering workspace…", cx);
        let store = self.store.clone();
        let operation = cx.background_spawn(async move { load_project(path, store) });
        let weak = cx.entity().downgrade();
        window
            .spawn(cx, async move |cx| {
                let result = operation.await;
                let _ = weak.update_in(cx, |view, window, cx| {
                    if view.epoch != epoch {
                        return;
                    }
                    view.loading = false;
                    match result {
                        Err(error) => view.fail(failures::OPEN_PROJECT, error, cx),
                        Ok(loaded) => {
                            if view
                                .project
                                .as_ref()
                                .is_some_and(|current| current.root == loaded.project.root)
                            {
                                view.index = loaded.index;
                                view.go_to_line(None, window, cx);
                                view.message(
                                    "Project already open; existing tabs and undo history kept.",
                                    false,
                                    cx,
                                );
                                return;
                            }
                            // Capture any edit that arrived between the initial
                            // checkpoint and the loading-state render.
                            if let Err(error) = view.flush(cx) {
                                view.fail(failures::KEEP_DRAFTS_SWITCH, error, cx);
                                return;
                            }
                            view.stop_language(cx);
                            view.clear_chat_host(cx);
                            view.tabs.clear();
                            view.active = None;
                            view.diff = None;
                            view.branch = None;
                            view.terminal = None;
                            view.bottom = None;
                            view._watcher = None;
                            view.project = Some(loaded.project.clone());
                            view.index = loaded.index;
                            view.dev.reset(loaded.tools, window, cx);
                            view.host_conversations(cx);
                            view.expanded.clear();
                            view.search_hits.clear();
                            view.set_sidebar(Sidebar::Files, window, cx);
                            for document in loaded.documents {
                                view.add_tab(document, window, cx);
                            }
                            view.active = loaded
                                .state
                                .active
                                .and_then(|path| {
                                    view.tabs.iter().position(|t| t.document.path == path)
                                })
                                .or_else(|| (!view.tabs.is_empty()).then_some(0));
                            let signal = view.disk_events.clone();
                            let source_generation = view.source_generation.clone();
                            let watched_root = loaded.project.root.clone();
                            if let Ok(mut watcher) = notify::recommended_watcher(
                                move |event: notify::Result<notify::Event>| {
                                    if let Ok(event) = event
                                        && event.paths.iter().any(|path| {
                                            !path
                                                .strip_prefix(&watched_root)
                                                .unwrap_or(path)
                                                .components()
                                                .any(|part| {
                                                    matches!(
                                                        part.as_os_str().to_str(),
                                                        Some(
                                                            "target"
                                                                | ".git"
                                                                | "node_modules"
                                                                | ".tandem-local"
                                                        )
                                                    )
                                                })
                                        })
                                    {
                                        source_generation.fetch_add(1, Ordering::Relaxed);
                                        signal.store(true, Ordering::Relaxed);
                                    }
                                },
                            ) && watcher
                                .watch(&loaded.project.root, notify::RecursiveMode::Recursive)
                                .is_ok()
                            {
                                view._watcher = Some(watcher);
                            }
                            view.recent.retain(|root| root != loaded.project.key());
                            view.recent.insert(0, loaded.project.key().into());
                            view.recent.truncate(12);
                            let recovered =
                                view.tabs.iter().filter(|t| t.document.recovered).count();
                            view.last_index = Instant::now();
                            view.go_to_line(None, window, cx);
                            view.changed(cx);
                            if !loaded.warnings.is_empty() {
                                view.message(loaded.warnings.join(" · "), true, cx);
                            } else if recovered > 0 {
                                view.message(
                                    format!(
                                        "Recovered {}. Project files were not changed.",
                                        chrome_logic::count(
                                            recovered,
                                            "unsaved draft",
                                            "unsaved drafts"
                                        )
                                    ),
                                    false,
                                    cx,
                                );
                            } else {
                                view.progress(
                                    format!(
                                        "{} file{} · local editing ready",
                                        view.index.files.len(),
                                        if view.index.files.len() == 1 { "" } else { "s" }
                                    ),
                                    cx,
                                );
                            }
                            view.discover_tools(cx);
                        }
                    }
                });
                let _ = weak.update_in(cx, |view, window, cx| view.run_after_load(window, cx));
            })
            .detach();
    }

    fn add_tab(&mut self, document: Document, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self
            .tabs
            .iter()
            .position(|tab| tab.document.path == document.path)
        {
            self.select_tab(index, window, cx);
            return;
        }
        let word_wrap = self.editor_prefs().word_wrap;
        let language = document.language();
        let unit = tandem_core::edit::indent::for_document(language, &document.text);
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(language)
                .tab_size(TabSize {
                    tab_size: unit.width,
                    hard_tabs: unit.hard_tabs,
                })
                .default_value(document.text.clone())
                .soft_wrap(word_wrap)
        });
        let changes = cx.subscribe(&editor, |view, entity, event: &InputEditsEvent, cx| {
            if let Some((_, text)) = event.edits().last()
                && let Some(tab) = view
                    .tabs
                    .iter_mut()
                    .find(|tab| tab.editor.entity_id() == entity.entity_id())
            {
                let text = text.to_string();
                if tab.document.text != text {
                    tab.document.snapshot(text);
                    view.diff = None;
                    view.changed(cx);
                    view.invalidate_language(cx);
                }
            }
        });
        self.tabs.push(Tab {
            instance: new_id(),
            language_bound: false,
            document,
            editor: editor.clone(),
            saving: false,
            _changes: changes,
        });
        self.attach_ide(&editor, language, unit, window, cx);
        self.active = Some(self.tabs.len() - 1);
        self.diff = None;
        self.changed(cx);
        self.sync_language(cx);
    }
    pub(crate) fn open_file(
        &mut self,
        path: String,
        new: bool,
        line: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.record_jump(cx);
        if self.loading {
            self.message(
                "Wait for the selected project to finish opening.",
                false,
                cx,
            );
            return;
        }
        let Some(project) = self.project.clone() else {
            self.message("Open a project folder first.", true, cx);
            return;
        };
        if let Some(index) = self.tabs.iter().position(|tab| tab.document.path == path) {
            self.select_tab(index, window, cx);
            self.go_to_line(line, window, cx);
            return;
        }
        if self.tabs.len() >= 32 {
            self.message("Close a tab before opening more than 32 files.", true, cx);
            return;
        }
        let epoch = self.epoch;
        let store = self.store.clone();
        let operation =
            cx.background_spawn(async move { load_document(&store, &project, &path, new) });
        let weak = cx.entity().downgrade();
        window.spawn(cx, async move |cx| {
            let result = operation.await;
            let _ = weak.update_in(cx, |view, window, cx| {
                if view.epoch != epoch { return; }
                match result {
                    Ok(document) => { let recovered = document.recovered; view.add_tab(document, window, cx); view.go_to_line(line, window, cx); view.apply_step_reveal(window, cx); if recovered { view.message("Recovered an unsaved draft; inspect disk differences before saving.", false, cx); } }
                    Err(error) => view.fail(failures::OPEN_FILE, error, cx),
                }
            });
        }).detach();
    }
    fn go_to_line(&self, line: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.active.and_then(|i| self.tabs.get(i)) {
            tab.editor.update(cx, |editor, cx| {
                if let Some(line) = line {
                    editor.set_cursor_position(
                        Position::new(line.saturating_sub(1) as u32, 0),
                        window,
                        cx,
                    );
                } else {
                    editor.focus(window, cx);
                }
            });
        }
    }
    fn select_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.record_jump(cx);
        self.active = Some(index);
        self.invalidate_language(cx);
        self.diff = None;
        self.go_to_line(None, window, cx);
        self.changed(cx);
    }

    fn save_index(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.takeover_running() {
            self.message(TAKEOVER_SAVE_PAUSED, true, cx);
            return;
        }
        if self.loading || self.copy_inflight {
            self.message("Wait for the current file operation to finish.", false, cx);
            return;
        }
        let Some(project) = self.project.clone() else {
            return;
        };
        self.snapshot_live(cx);
        let Some(tab) = self.tabs.get_mut(index) else {
            return;
        };
        if tab.saving {
            return;
        }
        tab.saving = true;
        let snapshot = tab.document.clone();
        let id = tab.editor.entity_id();
        let epoch = self.epoch;
        let operation = cx.background_spawn(async move {
            let saved = project.save(&snapshot);
            let conflict = saved.is_err()
                && matches!(
                    project.disk_change(&snapshot),
                    DiskChange::Changed(_) | DiskChange::Missing | DiskChange::Unavailable(_)
                );
            (saved, conflict)
        });
        self.progress("Saving…", cx);
        cx.spawn(async move |view, cx| {
            let (result, conflict) = operation.await;
            let _ = view.update(cx, |view, cx| {
                if view.epoch != epoch {
                    return;
                }
                let Some(tab) = view.tabs.iter_mut().find(|t| t.editor.entity_id() == id) else {
                    return;
                };
                tab.saving = false;
                match result {
                    Ok(saved) => {
                        tab.document.base_text = saved.base_text;
                        tab.document.base_hash = saved.base_hash;
                        tab.document.conflict = false;
                        tab.document.recovered = false;
                        tab.document.read_only = saved.read_only;
                        let name = tab.document.path.clone();
                        let message = if tab.document.dirty() {
                            format!("Saved {name}; newer edits remain unsaved.")
                        } else {
                            format!("Saved {name}")
                        };
                        view.changed(cx);
                        view.progress(message, cx);
                    }
                    Err(error) => {
                        tab.document.conflict |= conflict;
                        let name = tab.document.path.clone();
                        view.fail(&failures::save_failed(&name), error, cx);
                    }
                }
            });
        })
        .detach();
    }
    fn save_active(&mut self, cx: &mut Context<Self>) {
        if let Some(index) = self.active {
            self.save_index(index, cx);
        }
    }
    fn save_all(&mut self, cx: &mut Context<Self>) {
        if self.takeover_running() {
            self.message(TAKEOVER_SAVE_PAUSED, true, cx);
            return;
        }
        for index in 0..self.tabs.len() {
            if self.tabs[index].document.dirty() {
                self.save_index(index, cx);
            }
        }
    }
    fn save_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading || self.copy_inflight || self.tabs.iter().any(|tab| tab.saving) {
            self.message("Wait for the current file operation to finish.", false, cx);
            return;
        }
        self.snapshot_live(cx);
        let Some(snapshot) = self
            .active
            .and_then(|i| self.tabs.get(i))
            .map(|t| t.document.clone())
        else {
            return;
        };
        let Some(project) = &self.project else {
            return;
        };
        let name = PathBuf::from(&snapshot.path)
            .file_name()
            .map(|n| n.to_string_lossy().to_string());
        let selected = cx.prompt_for_new_path(&project.root, name.as_deref());
        self.copy_inflight = true;
        let weak = cx.entity().downgrade();
        window
            .spawn(cx, async move |cx| {
                let Ok(Ok(Some(path))) = selected.await else {
                    let _ = weak.update(cx, |view, cx| {
                        view.copy_inflight = false;
                        view.message("Copy canceled. Your draft is kept.", false, cx);
                    });
                    return;
                };
                let result = smol::unblock(move || -> Result<PathBuf> {
                    let copy_project = Project::open(path.parent().context("Copy has no parent")?)?;
                    let name = path
                        .file_name()
                        .and_then(|p| p.to_str())
                        .context("Invalid copy file name")?;
                    let mut copy = copy_project.open_document(name, true)?;
                    copy.format = snapshot.format;
                    copy.snapshot(snapshot.text);
                    copy_project.save(&copy)?;
                    Ok(path)
                })
                .await;
                let _ = weak.update(cx, |view, cx| {
                    view.copy_inflight = false;
                    match result {
                        Ok(path) => view.message(
                            format!(
                                "Saved a copy to {}. Your draft was preserved.",
                                path.display()
                            ),
                            false,
                            cx,
                        ),
                        Err(error) => view.fail(failures::SAVE_COPY, error, cx),
                    }
                });
            })
            .detach();
    }
    pub(crate) fn close_file(
        &mut self,
        keep_draft: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.loading || self.copy_inflight {
            return;
        }
        let Some(index) = self.active else {
            return;
        };
        if self.tabs[index].saving {
            self.message("Wait for this save to finish.", true, cx);
            return;
        }
        self.snapshot_live(cx);
        if self.tabs[index].document.dirty() && !keep_draft {
            self.ask_to_close(index, window, cx);
            return;
        }
        if let Err(error) = self.flush(cx) {
            self.fail(failures::KEEP_DRAFTS_CLOSE_FILE, error, cx);
            return;
        }
        self.note_closed(self.tabs[index].document.path.clone());
        self.tabs.remove(index);
        self.invalidate_language(cx);
        self.active =
            (!self.tabs.is_empty()).then_some(index.min(self.tabs.len().saturating_sub(1)));
        self.diff = None;
        if self.active.is_some() {
            self.go_to_line(None, window, cx);
        } else {
            self.query.update(cx, |query, cx| query.focus(window, cx));
        }
        self.changed(cx);
    }

    /// Asks before the tab at `index`, which has unsaved changes, closes. Enter and Escape
    /// keep editing; **Close and keep draft** closes it and keeps its draft.
    fn ask_to_close(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        // A second ⌘W while a dialog shows does not ask again on top of it; it says why.
        if window.has_active_dialog(cx) {
            self.message(CLOSE_DIALOG_FIRST, false, cx);
            return;
        }
        let paths: Vec<&str> = self
            .tabs
            .iter()
            .map(|tab| tab.document.path.as_str())
            .collect();
        let Some(name) = chrome_logic::tab_labels(&paths).into_iter().nth(index) else {
            return;
        };
        let instance = self.tabs[index].instance.clone();
        let workspace = cx.entity().downgrade();
        open_confirm(
            Confirm {
                title: format!("Close “{name}”?").into(),
                detail: "It has unsaved changes. They stay as a draft, which comes back when you open the file again.".into(),
                keep: "Keep editing".into(),
                act: "Close and keep draft".into(),
            },
            move |window, cx| {
                let _ = workspace.update(cx, |workspace, cx| {
                    // Only the file the question named closes.
                    let asked = workspace.active.and_then(|i| workspace.tabs.get(i));
                    if asked.is_some_and(|tab| tab.instance == instance) {
                        workspace.close_file(true, window, cx);
                    }
                });
            },
            window,
            cx,
        );
    }

    fn show_diff(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.diff.is_some() {
            self.diff = None;
            self.go_to_line(None, window, cx);
            cx.notify();
            return;
        }
        self.snapshot_live(cx);
        let Some(project) = self.project.clone() else {
            return;
        };
        let Some(tab) = self.active.and_then(|i| self.tabs.get(i)) else {
            return;
        };
        let snapshot = tab.document.clone();
        let id = tab.editor.entity_id();
        let revision = snapshot.revision;
        let operation = cx.background_spawn(async move { project.diff(&snapshot) });
        let weak = cx.entity().downgrade();
        window
            .spawn(cx, async move |cx| {
                let result = operation.await;
                let _ = weak.update_in(cx, |view, window, cx| {
                    if view.active.and_then(|i| view.tabs.get(i)).is_none_or(|t| {
                        t.editor.entity_id() != id || t.document.revision != revision
                    }) {
                        return;
                    }
                    match result {
                        Ok(diff) => {
                            let editor = cx.new(|cx| {
                                EditorState::new(window, cx).language("diff").default_value(
                                    if diff.is_empty() {
                                        "No differences from disk.\n".into()
                                    } else {
                                        diff
                                    },
                                )
                            });
                            editor.update(cx, |editor, cx| editor.focus(window, cx));
                            view.diff = Some(editor);
                        }
                        Err(error) => view.fail(failures::COMPARE, error, cx),
                    }
                    cx.notify();
                });
            })
            .detach();
    }

    fn use_disk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active.and_then(|i| self.tabs.get(i)).is_none() {
            self.message(OPEN_FILE_FIRST, false, cx);
            return;
        }
        if let Err(error) = self.flush(cx) {
            self.fail(failures::KEEP_DRAFTS_RELOAD, error, cx);
            return;
        }
        let Some(project) = self.project.clone() else {
            return;
        };
        let Some(tab) = self.active.and_then(|i| self.tabs.get(i)) else {
            return;
        };
        if tab.saving {
            return;
        }
        let path = tab.document.path.clone();
        let revision = tab.document.revision;
        let id = tab.editor.entity_id();
        let operation = cx.background_spawn(async move { project.open_document(&path, false) });
        let weak = cx.entity().downgrade();
        window.spawn(cx, async move |cx| {
            let result = operation.await;
            let _ = weak.update_in(cx, |view, window, cx| {
                let Some(tab) = view.tabs.iter_mut().find(|t| t.editor.entity_id() == id) else { return; };
                if tab.document.revision != revision { view.message("The buffer changed while reading disk; reload was stopped.", true, cx); return; }
                match result {
                    Ok(mut document) => { document.revision = revision.saturating_add(1); let text = document.text.clone(); tab.document = document;
                        tab.editor.update(cx, |editor, cx| editor.replace_all(text, window, cx)); view.diff = None; view.changed(cx);
                        view.message("Loaded disk contents. Undo restores the prior draft in this session.", false, cx); }
                    Err(error) => view.fail(failures::RELOAD, error, cx),
                }
            });
        }).detach();
    }

    fn reconcile(&mut self, rescan: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.reconcile_inflight {
            return;
        }
        let Some(project) = self.project.clone() else {
            return;
        };
        self.last_reconcile = Instant::now();
        self.reconcile_inflight = true;
        let epoch = self.epoch;
        let snapshots: Vec<_> = self
            .tabs
            .iter()
            .filter(|t| !t.saving)
            .map(|t| (t.editor.entity_id(), t.document.clone()))
            .collect();
        let operation = cx.background_spawn(async move {
            let changes: Vec<_> = snapshots
                .into_iter()
                .map(|(id, document)| {
                    let change = project.disk_change(&document);
                    (id, document, change)
                })
                .collect();
            let branch = tandem_core::git::head_branch(&project.root);
            (rescan.then(|| project.index()), changes, branch)
        });
        let weak = cx.entity().downgrade();
        window
            .spawn(cx, async move |cx| {
                let (index, changes, branch) = operation.await;
                let _ = weak.update_in(cx, |view, window, cx| {
                    view.reconcile_inflight = false;
                    if view.epoch != epoch {
                        return;
                    }
                    let mut changed = false;
                    if view.branch != branch {
                        view.branch = branch;
                        changed = true;
                    }
                    view.share_branch(cx);
                    if let Some(index) = index {
                        let files_changed = view.index.files != index.files;
                        changed |= files_changed || view.index.truncated != index.truncated;
                        let before = std::mem::replace(&mut view.index, index);
                        if files_changed {
                            for kind in view.prepare_kinds(&before.files) {
                                view.restart_kind(kind, cx);
                            }
                        }
                        view.last_index = Instant::now();
                        if view.status == "Refreshing project files…" {
                            view.status =
                                format!("Refreshed {} indexed files.", view.index.files.len());
                            view.error = false;
                            changed = true;
                        }
                    }
                    for (id, inspected, change) in changes {
                        let Some(tab) = view
                            .tabs
                            .iter_mut()
                            .find(|tab| tab.editor.entity_id() == id)
                        else {
                            continue;
                        };
                        if tab.saving || tab.document.base_hash != inspected.base_hash {
                            continue;
                        }
                        match change {
                            DiskChange::Unchanged => {
                                changed |= tab.document.conflict;
                                tab.document.conflict = false;
                            }
                            DiskChange::MetadataChanged { read_only } => {
                                changed = true;
                                tab.document.read_only = read_only;
                                tab.document.conflict = false;
                            }
                            DiskChange::Changed(current) if current.text == tab.document.text => {
                                changed = true;
                                tab.document.base_text = current.base_text;
                                tab.document.base_hash = current.base_hash;
                                tab.document.format = current.format;
                                tab.document.conflict = false;
                                tab.document.recovered = false;
                                view.generation = view.generation.saturating_add(1);
                            }
                            DiskChange::Changed(mut current)
                                if !tab.document.dirty()
                                    && tab.document.revision == inspected.revision =>
                            {
                                changed = true;
                                current.revision = tab.document.revision.saturating_add(1);
                                tab.document = current;
                                let text = tab.document.text.clone();
                                tab.editor
                                    .update(cx, |editor, cx| editor.replace_all(text, window, cx));
                                view.generation = view.generation.saturating_add(1);
                            }
                            DiskChange::Changed(_)
                            | DiskChange::Missing
                            | DiskChange::Unavailable(_) => {
                                changed |= !tab.document.conflict;
                                tab.document.conflict = true;
                            }
                        }
                    }
                    if changed {
                        cx.notify();
                    }
                });
            })
            .detach();
    }
    fn find_in_file(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        if replace {
            self.diff = None;
        }
        let editor = self.diff.clone().or_else(|| {
            self.active
                .and_then(|i| self.tabs.get(i))
                .map(|t| t.editor.clone())
        });
        if let Some(editor) = editor {
            editor.update(cx, |editor, cx| {
                editor.focus(window, cx);
                editor.open_search(replace, cx);
            });
        }
        cx.notify();
    }

    fn set_sidebar(&mut self, sidebar: Sidebar, window: &mut Window, cx: &mut Context<Self>) {
        self.commands.explorer_visible = true;
        self.sidebar = sidebar;
        self.query.update(cx, |query, cx| {
            query.set_value("", window, cx);
            query.set_placeholder(
                match sidebar {
                    Sidebar::Files => "Filter files · ⇧⌘E",
                    Sidebar::Search => "Search text · Enter to run",
                    Sidebar::New => "New file: relative/path.rs",
                },
                window,
                cx,
            );
            query.focus(window, cx);
        });
        cx.notify();
    }
    fn submit_query(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading {
            self.message(
                "Wait for the selected project to finish opening.",
                false,
                cx,
            );
            return;
        }
        let query = self.query.read(cx).text().to_string();
        match self.sidebar {
            Sidebar::New => self.open_file(query.trim().to_string(), true, None, window, cx),
            Sidebar::Files => {
                if let Some(path) = self
                    .index
                    .files
                    .iter()
                    .find(|path| path.to_lowercase().contains(&query.to_lowercase()))
                    .cloned()
                {
                    self.open_file(path, false, None, window, cx);
                } else if !query.trim().is_empty() {
                    // Exact paths can open deliberately selected ignored files;
                    // automatic navigation/search still honors ignore rules.
                    self.open_file(query.trim().into(), false, None, window, cx);
                }
            }
            Sidebar::Search => {
                let Some(project) = self.project.clone() else {
                    return;
                };
                self.search_cancel.store(true, Ordering::Relaxed);
                self.search_cancel = Arc::new(AtomicBool::new(false));
                self.search_id += 1;
                self.snapshot_live(cx);
                let overlays: Vec<_> = self.tabs.iter().map(|tab| tab.document.clone()).collect();
                let cancelled = self.search_cancel.clone();
                let files = self.index.files.clone();
                let epoch = self.epoch;
                let search_id = self.search_id;
                let operation = cx.background_spawn(async move {
                    project.search_with_overlays(&files, &query, &overlays, &cancelled)
                });
                self.progress("Searching project text…", cx);
                cx.spawn(async move |view, cx| { let hits = operation.await; let _ = view.update(cx, |view, cx| {
                    if view.epoch != epoch || view.search_id != search_id { return; } view.search_hits = hits;
                    view.progress(format!("{} matching lines (up to {MAX_SEARCH_RESULTS}); includes captured unsaved buffers.", view.search_hits.len()), cx);
                }); }).detach();
            }
        }
    }
    /// Shows the terminal, starting it when none runs, and puts the keyboard focus in it; hides
    /// it when it is shown (⌃`, the activity bar, the panel's Terminal tab, and ⌘J through
    /// `toggle_bottom_panel`).
    pub(crate) fn toggle_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading {
            self.message(
                "Wait for the selected project to finish opening.",
                false,
                cx,
            );
            return;
        }
        if self.terminal.is_none() {
            let Some(project) = &self.project else {
                self.message("Open a project before starting a terminal.", true, cx);
                return;
            };
            match Terminal::new(&project.root) {
                Ok(terminal) => {
                    let font = self.terminal_font();
                    self.terminal = Some(cx.new(|cx| {
                        let mut view = TerminalView::new(terminal, cx);
                        view.set_font(font, cx);
                        view
                    }));
                }
                Err(error) => {
                    self.fail(failures::START_TERMINAL, error, cx);
                    return;
                }
            }
        }
        let before = self.bottom;
        self.bottom = next_bottom(self.bottom, BottomTab::Terminal);
        self.follow_bottom_focus(before, window, cx);
        cx.notify();
    }

    /// Puts the keyboard focus in the terminal, when one runs.
    fn focus_terminal(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(terminal) = &self.terminal {
            let handle = terminal.focus_handle(cx);
            window.focus(&handle, cx);
        }
    }

    /// Moves the keyboard focus after the bottom panel changed from `before` to what it
    /// shows now: into the terminal when the change showed it, and back to the editor when
    /// it hid the terminal while the terminal had the focus (as hiding the explorer does).
    fn follow_bottom_focus(
        &self,
        before: Option<BottomTab>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let terminal_focused = self
            .terminal
            .as_ref()
            .is_some_and(|terminal| terminal.focus_handle(cx).is_focused(window));
        match panel_focus(before, self.bottom, terminal_focused) {
            PanelFocus::Terminal => self.focus_terminal(window, cx),
            PanelFocus::Editor => self.go_to_line(None, window, cx),
            PanelFocus::Stay => {}
        }
    }
    /// ⌘= and ⌘−: the editor's font size, for every project.
    fn zoom(&mut self, delta: f32, window: &mut Window, cx: &mut Context<Self>) {
        let change = look::zoom_change(&self.look.prefs.fonts, delta);
        self.change_font(change, window, cx);
    }
    /// The file tree's rows for the quick-open query, at most 250 of them.
    fn navigation(&self, cx: &App) -> chrome_logic::TreeRows {
        let query = self.query.read(cx).text().to_string();
        chrome_logic::tree_rows(&self.index.files, &self.expanded, &query, 250)
    }
}

/// The document at the project-relative `path` for a new tab: its unsaved draft from the
/// recovery store when there is one, else the file read from disk (`new` allows a file
/// that does not exist yet). Blocks on the disk and the store, so it runs in the background.
fn load_document(
    store: &Arc<Mutex<Store>>,
    project: &Project,
    path: &str,
    new: bool,
) -> Result<Document> {
    validate_new_name(path)?;
    if let Some(mut draft) = store
        .lock()
        .map_err(|_| anyhow!("Recovery store unavailable"))?
        .drafts(project.key())?
        .into_iter()
        .find(|d| d.path == path)
    {
        validate_import_path(project, &draft.path)?;
        draft.recovered = true;
        draft.conflict = !(draft.base_hash.is_none() && !project.root.join(&draft.path).exists())
            && !matches!(project.disk_change(&draft), DiskChange::Unchanged);
        return Ok(draft);
    }
    project.open_document(path, new)
}

fn load_project(path: PathBuf, store: Arc<Mutex<Store>>) -> Result<LoadedProject> {
    let project = Project::open(&path)?;
    let (state, drafts, tools) = {
        let store = store
            .lock()
            .map_err(|_| anyhow!("Recovery store unavailable"))?;
        (
            store
                .workspace(project.key())?
                .unwrap_or_else(|| WorkspaceState::new(&project)),
            store.drafts(project.key())?,
            store.project_tools(project.key())?,
        )
    };
    let mut drafts: HashMap<_, _> = drafts
        .into_iter()
        .map(|document| (document.path.clone(), document))
        .collect();
    let mut paths = state.tabs.clone();
    for path in drafts.keys() {
        if !paths.contains(path) {
            paths.push(path.clone());
        }
    }
    let mut documents = Vec::new();
    let mut warnings = Vec::new();
    for path in paths.into_iter().take(32) {
        if let Some(mut draft) = drafts.remove(&path) {
            validate_import_path(&project, &draft.path)?;
            draft.recovered = true;
            draft.conflict = !(draft.base_hash.is_none()
                && !project.root.join(&draft.path).exists())
                && !matches!(project.disk_change(&draft), DiskChange::Unchanged);
            documents.push(draft);
        } else {
            match project.open_document(&path, false) {
                Ok(document) => documents.push(document),
                Err(_) => warnings.push(failures::restore_failed(&path)),
            }
        }
    }
    let index = project.index();
    if index.truncated {
        warnings.push("File listing reached its size limit".into());
    }
    Ok(LoadedProject {
        project,
        index,
        state,
        documents,
        warnings,
        tools,
    })
}
