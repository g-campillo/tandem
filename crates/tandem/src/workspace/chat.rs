//! The chat panel's state in the workspace and its link to the companion controller.
use super::chat_logic::{
    ChatTab, CodeHover, Reveal, SavePlan, TabFacts, TabMemory, reveal_plan, tab_memory_after,
    takeover_save_plan,
};
use super::chat_timeline::{COPY_CONFIRMATION, CopyConfirmation, CopyKey};
use super::chat_tools::ToolCache;
use super::usage_rings::UsageRings;
use super::*;
use crate::conversations::{
    ConversationActivity, ConversationEvent, ConversationLink, conversations,
};
use gpui_kit::component::input::TextareaState;
use std::cell::RefCell;
use tandem_claude::gate::{HANDOVER_RUNNING, HANDOVER_WAITS};
use tandem_claude::view::{self, ComposerMode, OpenTarget};
use tandem_claude::{BufferText, ChatState, HostAnswer, HostAsk, HostQuestion, TakeoverRequest};
use tandem_core::chat::{Mode, Phase};

/// How long an "Open file" waits for its file to open before it gives up on moving the
/// cursor there.
const STEP_REVEAL_WAIT: Duration = Duration::from_secs(10);

/// The message box starts one line tall and grows with its text, wrapped lines included,
/// up to this many lines; a longer message scrolls inside the box.
const COMPOSER_MAX_LINES: usize = 8;

/// What waits for the open buffers to be saved before Claude edits the files on disk.
pub(super) enum PendingAfterSave {
    Takeover {
        request: TakeoverRequest,
        saved: Vec<String>,
    },
    /// A message to Claude while it builds the remaining steps.
    Send { text: String, saved: Vec<String> },
}

pub(super) struct ChatUi {
    pub visible: bool,
    /// The conversation the pane shows.
    pub link: Option<ConversationLink>,
    /// Claude edits files in a conversation of the open project (a takeover runs or is
    /// being prepared), so the editor writes none of them.
    pub takeover_here: bool,
    /// A turn runs in a conversation of the open project.
    pub running_here: bool,
    /// What Claude did in each conversation of the open project at its last state change,
    /// so the task menu is drawn again when that changes in a conversation the pane does
    /// not show.
    pub listed_activity: HashMap<String, ConversationActivity>,
    pub composer: Entity<TextareaState>,
    pub scroll: ScrollHandle,
    /// The task shown at the last state change, so another task opens at its latest
    /// message.
    pub shown_task: Option<String>,
    /// The chat's tab and what it noted at the last state change to pick it.
    pub tab_memory: TabMemory,
    pub pending: Option<PendingAfterSave>,
    /// The explained part of the step card's code under the pointer.
    pub hover: Option<CodeHover>,
    /// Where the step card's guidance is scrolled, kept while the Step tab is hidden.
    pub step_scroll: ScrollHandle,
    /// The step `step_scroll` belongs to; another step's guidance starts at its top.
    pub step_scroll_for: Option<usize>,
    /// An "Open file" waiting for its file to become the active tab, and when it was asked.
    pub reveal: Option<(OpenTarget, Instant)>,
    /// The tool calls (by item id) whose folded lines, search hits or subagent calls the
    /// user opened.
    pub expanded: HashSet<i64>,
    /// The shown task's tool calls ready to draw, by item id.
    pub tools: RefCell<ToolCache>,
    /// Re-renders the chat once a second while a turn runs, so its time counts up.
    pub ticker: Option<Task<()>>,
    /// The usage rings under the composer's message box.
    pub rings: Entity<UsageRings>,
    /// Asks for the plan's usage again each time the window becomes active: Claude Code used
    /// elsewhere on the same plan, such as in the `claude` CLI, moves the limits meanwhile.
    _activation: Subscription,
    /// The Copy button that shows it just copied, and the timer that ends it.
    pub copied: CopyConfirmation,
    pub copied_timer: Option<Task<()>>,
    _composer_events: Subscription,
    /// The registry's news about the conversations of every project.
    _conversation_events: Subscription,
}

impl ChatUi {
    pub fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        super::code_view::register_fence_aliases();
        let composer = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, COMPOSER_MAX_LINES)
                .placeholder("Message Claude…")
                .submit_on_enter(true)
        });
        let events = cx.subscribe_in(
            &composer,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                // Shift+Enter inserts a newline; submit_on_enter handles that.
                InputEvent::PressEnter { shift: false, .. } => this.chat_send(window, cx),
                // The Send button depends on whether the draft is empty.
                InputEvent::Change => cx.notify(),
                _ => {}
            },
        );
        let activation = cx.observe_window_activation(window, |this, window, _| {
            if window.is_window_active() {
                this.chat_command(Command::RefreshUsage);
            }
        });
        let conversation_events = cx.subscribe_in(
            &conversations(cx),
            window,
            |this, _, event: &ConversationEvent, window, cx| {
                this.on_conversation_event(event, window, cx)
            },
        );
        Self {
            visible: true,
            link: None,
            takeover_here: false,
            running_here: false,
            listed_activity: HashMap::new(),
            composer,
            scroll: ScrollHandle::default(),
            shown_task: None,
            tab_memory: TabMemory::default(),
            pending: None,
            hover: None,
            step_scroll: ScrollHandle::default(),
            step_scroll_for: None,
            reveal: None,
            expanded: HashSet::new(),
            tools: RefCell::default(),
            ticker: None,
            rings: cx.new(|_| UsageRings::new()),
            _activation: activation,
            copied: CopyConfirmation::default(),
            copied_timer: None,
            _composer_events: events,
            _conversation_events: conversation_events,
        }
    }
}

impl Workspace {
    pub(super) fn chat_state(&self) -> Option<Arc<ChatState>> {
        self.chat.link.as_ref().map(ConversationLink::state)
    }

    /// Whether Claude is editing the project's files in any of its conversations, so the
    /// editor must not write them.
    pub(super) fn takeover_running(&self) -> bool {
        self.chat.takeover_here
    }

    /// Shows on the Copy button `key` that it copied, for `COPY_CONFIRMATION`, in place of
    /// any other button's confirmation.
    pub(super) fn show_copied(&mut self, key: CopyKey, cx: &mut Context<Self>) {
        let ticket = self.chat.copied.copied(key);
        self.chat.copied_timer = Some(cx.spawn(async move |view, cx| {
            smol::Timer::after(COPY_CONFIRMATION).await;
            let _ = view.update(cx, |view, cx| {
                if view.chat.copied.expire(ticket) {
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    /// Shows `tab` of the chat panel. The explanation of a part of the step's code goes, so
    /// it does not come back with the Step tab while the pointer is elsewhere.
    pub(super) fn show_chat_tab(&mut self, tab: ChatTab, cx: &mut Context<Self>) {
        if self.chat.tab_memory.tab != tab {
            self.chat.tab_memory.tab = tab;
            self.chat.hover = None;
            cx.notify();
        }
    }

    pub(super) fn chat_command(&self, command: Command) {
        if let Some(link) = &self.chat.link {
            link.send(command);
        }
    }

    /// Opens a conversation of the newly opened project in the chat pane: the selected one,
    /// else the newest, else a new one. This window answers the questions of the project's
    /// conversations about its open buffers.
    pub(super) fn start_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((root, key)) = self
            .project
            .as_ref()
            .map(|project| (project.root.clone(), project.key().to_owned()))
        else {
            self.reset_chat(cx);
            return;
        };
        let registry = conversations(cx);
        match registry.read(cx).initial_task(&root) {
            Ok(task) => {
                let host = cx.entity().downgrade();
                registry.update(cx, |registry, _| registry.set_host(&key, host));
                self.show_conversation(task, window, cx);
            }
            Err(error) => {
                self.reset_chat(cx);
                self.refresh_project_activity(cx);
                self.message(
                    format!("Could not open the project's conversation: {error:#}"),
                    true,
                    cx,
                );
            }
        }
    }

    /// Stops answering the questions of the open project's conversations, before another
    /// project opens in this window.
    pub(super) fn clear_chat_host(&self, cx: &mut Context<Self>) {
        let Some(key) = self
            .project
            .as_ref()
            .map(|project| project.key().to_owned())
        else {
            return;
        };
        let host = cx.entity().downgrade();
        conversations(cx).update(cx, |registry, _| registry.clear_host(&key, &host));
    }

    /// Shows conversation `task` of the open project in the chat pane, in place of the one
    /// shown.
    pub(super) fn show_conversation(
        &mut self,
        task: String,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reset_chat(cx);
        let Some(root) = self.project.as_ref().map(|project| project.root.clone()) else {
            return;
        };
        let link = conversations(cx).update(cx, |registry, cx| registry.show(&root, &task, cx));
        self.chat.link = Some(link);
        self.refresh_project_activity(cx);
        self.shown_conversation_changed(cx);
    }

    /// "New conversation": shows the open project's newest empty conversation that nothing
    /// else uses, else a new one.
    pub(super) fn new_conversation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.project.as_ref().map(|project| project.root.clone()) else {
            return;
        };
        match conversations(cx).update(cx, |registry, cx| registry.create(&root, cx)) {
            Ok(task) => self.show_conversation(task, window, cx),
            Err(error) => self.message(
                format!("Could not start a conversation: {error:#}"),
                true,
                cx,
            ),
        }
    }

    /// Lets go of the shown conversation and forgets what the pane noted about it.
    fn reset_chat(&mut self, cx: &mut Context<Self>) {
        // Dropping the link lets the registry close the conversation once it is idle.
        self.chat.link = None;
        self.chat.shown_task = None;
        self.chat.tab_memory = TabMemory::default();
        self.chat.pending = None;
        self.chat.hover = None;
        self.chat.step_scroll = ScrollHandle::default();
        self.chat.step_scroll_for = None;
        self.chat.reveal = None;
        self.chat.expanded.clear();
        self.chat.tools.borrow_mut().clear();
        self.chat.ticker = None;
        self.chat.copied.clear();
        self.chat.copied_timer = None;
        self.chat.rings.update(cx, |rings, cx| rings.clear(cx));
        cx.notify();
    }

    fn on_conversation_event(
        &mut self,
        event: &ConversationEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(key) = self
            .project
            .as_ref()
            .map(|project| project.key().to_owned())
        else {
            return;
        };
        match event {
            ConversationEvent::Changed { task, project } if *project == key => {
                self.refresh_project_activity(cx);
                let shown = self
                    .chat
                    .link
                    .as_ref()
                    .is_some_and(|link| link.task == *task && link.project == *project);
                let activity = conversations(cx).read(cx).activity(task);
                let listed = self.chat.listed_activity.insert(task.clone(), activity);
                if shown {
                    self.shown_conversation_changed(cx);
                } else if listed.unwrap_or_default() != activity {
                    cx.notify();
                }
            }
            ConversationEvent::FilesChanged { project } if *project == key => {
                // Reload open buffers and rescan the tree.
                self.disk_events.store(true, Ordering::Relaxed);
            }
            // The task menu lists them.
            ConversationEvent::TasksChanged { project } if *project == key => cx.notify(),
            _ => {}
        }
    }

    /// Reads from the registry whether a conversation of the open project runs a turn or a
    /// takeover.
    fn refresh_project_activity(&mut self, cx: &mut Context<Self>) {
        let registry = conversations(cx);
        let (takeover, running) = match &self.project {
            Some(project) => {
                let registry = registry.read(cx);
                (
                    registry.takeover_running(project.key()),
                    registry.running_in(project.key(), None) > 0,
                )
            }
            None => (false, false),
        };
        if (takeover, running) != (self.chat.takeover_here, self.chat.running_here) {
            self.chat.takeover_here = takeover;
            self.chat.running_here = running;
            cx.notify();
        }
    }

    /// Follows a new state of the shown conversation: its tab, scroll positions, usage rings
    /// and the timer of a running turn.
    fn shown_conversation_changed(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.chat_state() else {
            return;
        };
        // Opening or switching a task starts at its latest message. Otherwise the
        // transcript follows new content only while it is at its bottom (`chat_body`).
        let task = state.task.as_ref().map(|task| task.id.clone());
        let task_changed = task != self.chat.shown_task;
        if task_changed {
            self.chat.scroll.scroll_to_bottom();
            self.chat.shown_task = task;
        }
        let before = self.chat.tab_memory.tab;
        self.chat.tab_memory = tab_memory_after(
            self.chat.tab_memory,
            task_changed,
            view::chat_tab_facts(&state),
        );
        if self.chat.tab_memory.tab != before {
            // The explanation of a part of the step's code belongs to the Step tab.
            self.chat.hover = None;
            if self.chat.tab_memory.tab == ChatTab::Chat {
                // Claude's answer, or its question, arrives at the end of the transcript.
                self.chat.scroll.scroll_to_bottom();
            }
        }
        let step = view::step_card(&state).map(|card| card.index);
        if task_changed || step != self.chat.step_scroll_for {
            self.chat.step_scroll = ScrollHandle::default();
            self.chat.step_scroll_for = step;
        }
        let running = state.turn.is_some();
        self.chat
            .rings
            .update(cx, |rings, cx| rings.set_state(&state, cx));
        if !running {
            self.chat.ticker = None;
        } else if self.chat.ticker.is_none() {
            self.chat.ticker = Some(cx.spawn(async move |view, cx| {
                loop {
                    smol::Timer::after(Duration::from_secs(1)).await;
                    if view.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            }));
        }
        cx.notify();
    }

    /// Answers a conversation's question about the open buffers. The registry asks the
    /// editor of the conversation's project.
    pub(crate) fn answer_host(&mut self, ask: HostAsk, cx: &mut Context<Self>) {
        self.snapshot_live(cx);
        let answer = match ask.question {
            HostQuestion::DirtyPaths => HostAnswer::DirtyPaths(
                self.tabs
                    .iter()
                    .filter(|tab| tab.document.dirty())
                    .map(|tab| tab.document.path.clone())
                    .collect(),
            ),
            HostQuestion::ReadBuffer { path } => {
                HostAnswer::Buffer(self.tabs.iter().find(|tab| tab.document.path == path).map(
                    |tab| BufferText {
                        text: tab.editor.read(cx).text().to_string(),
                        dirty: tab.document.dirty(),
                    },
                ))
            }
        };
        // The controller waits for at most one answer; never block the UI on it.
        let _ = ask.reply.try_send(answer);
    }

    pub(super) fn chat_send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.chat_state() else {
            return;
        };
        let text = self.chat.composer.read(cx).value().to_string();
        if view::composer_mode(&state, text.trim().is_empty()) != ComposerMode::Send {
            return;
        }
        if self.chat.takeover_here && !view::takeover_running(&state) {
            // Another conversation of the project takes over. The controller refuses too;
            // here the message stays in the composer.
            self.message(HANDOVER_RUNNING, true, cx);
            return;
        }
        let building_the_rest = state
            .task
            .as_ref()
            .is_some_and(|task| task.phase == Phase::Build && task.mode == Mode::Takeover);
        if building_the_rest {
            // The answer lets Claude go on editing files on disk, and the controller refuses
            // while buffers are unsaved: save them first.
            if self.chat.pending.is_some() {
                return;
            }
            let Some(saved) = self.save_for_takeover(window, cx) else {
                // Blocked: the message stays in the composer.
                return;
            };
            if saved.is_empty() {
                self.chat_command(Command::Send(text));
            } else {
                self.chat.pending = Some(PendingAfterSave::Send { text, saved });
            }
        } else {
            self.chat_command(Command::Send(text));
        }
        self.chat
            .composer
            .update(cx, |composer, cx| composer.set_value("", window, cx));
        // Sending goes to the latest message, so the reply shows as it arrives.
        self.chat.scroll.scroll_to_bottom();
        cx.notify();
    }

    /// "Do it for me", "Build the rest for me", "Fix it for me" and the plan card's "You
    /// do it": saves the open buffers, because Claude edits the files on disk, then asks
    /// the controller to take over (at the next tick when a save had to run first).
    pub(super) fn begin_takeover(
        &mut self,
        request: TakeoverRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.chat.pending.is_some() {
            return;
        }
        let others_run = self.chat.link.as_ref().is_some_and(|link| {
            conversations(cx)
                .read(cx)
                .running_in(&link.project, Some(&link.task))
                > 0
        });
        if others_run {
            // The controller refuses too; here no file is saved for nothing.
            self.message(HANDOVER_WAITS, true, cx);
            return;
        }
        let Some(saved) = self.save_for_takeover(window, cx) else {
            return;
        };
        if saved.is_empty() {
            self.chat_command(Command::Takeover { request, saved });
        } else {
            self.chat.pending = Some(PendingAfterSave::Takeover { request, saved });
        }
        cx.notify();
    }

    /// Carries out the takeover save plan for the open tabs: closes the new empty ones and
    /// starts saving the other unsaved ones. Returns the paths being saved, or `None` (with
    /// the reason in the status bar) when Claude cannot start.
    fn save_for_takeover(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Vec<String>> {
        self.snapshot_live(cx);
        let tabs: Vec<TabFacts> = self
            .tabs
            .iter()
            .map(|tab| TabFacts {
                path: tab.document.path.clone(),
                dirty: tab.document.dirty(),
                never_saved: tab.document.base_hash.is_none(),
                empty: tab.document.text.is_empty(),
                conflict: tab.document.conflict,
                read_only: tab.document.read_only,
                saving: tab.saving,
            })
            .collect();
        match takeover_save_plan(&tabs) {
            SavePlan::Ready => Some(Vec::new()),
            SavePlan::Blocked(message) => {
                self.message(message, true, cx);
                None
            }
            SavePlan::Save { save, close } => {
                if let Err(error) = self.close_empty_new_tabs(&close, window, cx) {
                    self.message(
                        format!(
                            "Could not forget the drafts of the empty new files, so Claude did not start: {error:#}"
                        ),
                        true,
                        cx,
                    );
                    return None;
                }
                for path in &save {
                    if let Some(index) = self.tabs.iter().position(|tab| tab.document.path == *path)
                    {
                        self.save_index(index, cx);
                    }
                }
                if !save.is_empty() {
                    self.message(
                        format!(
                            "Saving {} file(s) before Claude takes over: {}",
                            save.len(),
                            save.join(", ")
                        ),
                        false,
                        cx,
                    );
                }
                Some(save)
            }
        }
    }

    /// Closes the never-saved, empty tabs in `paths` and forgets their drafts. Saving them
    /// would create empty files, and a kept draft would reopen empty over the file Claude
    /// may create at that path.
    fn close_empty_new_tabs(
        &mut self,
        paths: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if paths.is_empty() {
            return Ok(());
        }
        let active = self
            .active
            .and_then(|index| self.tabs.get(index))
            .map(|tab| tab.document.path.clone());
        let old_active = self.active.unwrap_or(0);
        let mut closed = Vec::new();
        self.tabs.retain(|tab| {
            let close = paths.contains(&tab.document.path);
            if close {
                closed.push(tab.document.clone());
            }
            !close
        });
        self.active = active
            .and_then(|path| self.tabs.iter().position(|tab| tab.document.path == path))
            .or_else(|| {
                (!self.tabs.is_empty()).then(|| old_active.min(self.tabs.len().saturating_sub(1)))
            });
        self.invalidate_language(cx);
        self.close_pending = false;
        self.diff = None;
        if self.active.is_some() {
            self.go_to_line(None, window, cx);
        } else {
            self.query.update(cx, |query, cx| query.focus(window, cx));
        }
        self.changed(cx);
        // A checkpoint removes the draft of every document it is given that is not dirty,
        // so the closed buffers are passed as clean copies.
        let forgotten = closed.into_iter().map(|mut document| {
            document.base_hash = Some(content_hash(document.text.as_bytes()));
            document.base_text = document.text.clone();
            document
        });
        let documents: Vec<Document> = self
            .tabs
            .iter()
            .map(|tab| tab.document.clone())
            .chain(forgotten)
            .collect();
        if let Some(state) = self.state() {
            self.store
                .lock()
                .map_err(|_| anyhow!("Recovery store unavailable"))?
                .checkpoint(&state, &documents)?;
            self.checkpointed = self.generation;
        }
        Ok(())
    }

    /// Runs from the workspace's 500 ms loop: once the saves started for a takeover have
    /// finished, starts the takeover or sends the parked message, or reports that a file
    /// could not be saved.
    pub(super) fn chat_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chat.pending.is_none() || self.tabs.iter().any(|tab| tab.saving) {
            return;
        }
        let Some(pending) = self.chat.pending.take() else {
            return;
        };
        self.snapshot_live(cx);
        let saved = match &pending {
            PendingAfterSave::Takeover { saved, .. } | PendingAfterSave::Send { saved, .. } => {
                saved
            }
        };
        let unsaved = self
            .tabs
            .iter()
            .any(|tab| tab.document.dirty() && saved.contains(&tab.document.path));
        if unsaved {
            if let PendingAfterSave::Send { text, .. } = pending
                && self.chat.composer.read(cx).value().is_empty()
            {
                // Give the unsent message back.
                self.chat
                    .composer
                    .update(cx, |composer, cx| composer.set_value(text, window, cx));
            }
            self.message(
                "Could not save every file, so Claude did not start. Your drafts are kept.",
                true,
                cx,
            );
            return;
        }
        match pending {
            PendingAfterSave::Takeover { request, saved } => {
                self.chat_command(Command::Takeover { request, saved })
            }
            PendingAfterSave::Send { text, .. } => self.chat_command(Command::Send(text)),
        }
        cx.notify();
    }

    /// "Open file" on the step card: opens the step's file (a new buffer when it does not
    /// exist yet). At the beginner level the cursor then goes to the change, once the file
    /// is the active tab (see `apply_step_reveal`).
    pub(super) fn open_step_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self
            .chat_state()
            .as_deref()
            .and_then(view::step_card)
            .as_ref()
            .and_then(view::open_target)
        else {
            return;
        };
        let Some(project) = &self.project else {
            return;
        };
        let new = !project.root.join(&target.path).exists();
        let open = self.tabs.iter().any(|tab| tab.document.path == target.path);
        self.chat.reveal = Some((target.clone(), Instant::now()));
        self.open_file(target.path, new, None, window, cx);
        if open && !self.loading {
            self.apply_step_reveal(window, cx);
        }
    }

    /// Finishes "Open file" once the step's file is the active tab: moves the cursor or
    /// selects the lines of the change, and says in the status bar what to do there.
    pub(super) fn apply_step_reveal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((target, asked)) = &self.chat.reveal else {
            return;
        };
        if asked.elapsed() > STEP_REVEAL_WAIT {
            // The open failed; a later open of that file must not jump.
            self.chat.reveal = None;
            return;
        }
        let Some(editor) = self
            .active
            .and_then(|index| self.tabs.get(index))
            .filter(|tab| tab.document.path == target.path)
            .map(|tab| tab.editor.clone())
        else {
            return;
        };
        let Some((target, _)) = self.chat.reveal.take() else {
            return;
        };
        let plan = reveal_plan(
            &editor.read(cx).text().to_string(),
            &target.path,
            &target.jump,
        );
        editor.update(cx, |editor, cx| match plan.reveal {
            Reveal::Focus => editor.focus(window, cx),
            Reveal::Cursor(offset) => {
                editor.set_selected_range(offset..offset, cx);
                editor.focus(window, cx);
            }
            Reveal::Select(range) => {
                editor.set_selected_range_with_direction(range, true, cx);
                editor.focus(window, cx);
            }
        });
        if let Some((text, error)) = plan.message {
            self.message(text, error, cx);
        }
    }

    /// "Open Terminal" on the step card: shows the bottom panel on the Terminal tab,
    /// starting the terminal when none runs, and puts the keyboard focus in it.
    pub(super) fn show_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.bottom == Some(BottomTab::Terminal) {
            if self.terminal.is_some() {
                self.focus_terminal(window, cx);
                return;
            }
            self.bottom = None;
        }
        self.toggle_terminal(window, cx);
    }

    pub(super) fn focus_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.chat.visible = true;
        self.chat
            .composer
            .update(cx, |composer, cx| composer.focus(window, cx));
        cx.notify();
    }
}
