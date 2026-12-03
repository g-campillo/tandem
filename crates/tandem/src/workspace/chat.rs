//! The chat panel's state in the workspace and its link to the companion controller.
use super::chat_logic::{
    ChatTab, CodeHover, Reveal, SavePlan, TabFacts, TabMemory, reveal_plan, tab_memory_after,
    takeover_save_plan,
};
use super::chat_timeline::{COPY_CONFIRMATION, CopyConfirmation, CopyKey};
use super::chat_tools::ToolCache;
use super::usage_rings::UsageRings;
use super::*;
use gpui_kit::component::input::TextareaState;
use std::cell::RefCell;
use tandem_claude::view::{self, ComposerMode, OpenTarget};
use tandem_claude::{
    BufferText, ChatState, Companion, CompanionConfig, HostAnswer, HostAsk, HostQuestion, Signal,
    TakeoverRequest, TurnGate,
};
use tandem_core::chat::{ChangeSet, Decision, Mode, Phase};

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
    pub companion: Option<Companion>,
    pub composer: Entity<TextareaState>,
    pub scroll: ScrollHandle,
    /// The task shown at the last state change, so another task opens at its latest
    /// message.
    pub shown_task: Option<String>,
    /// Whether a turn ran at the last state change, so its end can be noticed.
    pub was_running: bool,
    /// The chat's tab and what it noted at the last state change to pick it.
    pub tab_memory: TabMemory,
    /// The decided files of each change set at the last state change, so a Keep or Undo
    /// (which can restore or remove files) reloads the editor and the file tree.
    pub decided: Vec<(String, usize)>,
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
        Self {
            visible: true,
            companion: None,
            composer,
            scroll: ScrollHandle::default(),
            shown_task: None,
            was_running: false,
            tab_memory: TabMemory::default(),
            decided: Vec::new(),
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
        }
    }
}

/// The number of decided (kept or undone) files of each change set.
fn decided_files(sets: &[ChangeSet]) -> Vec<(String, usize)> {
    sets.iter()
        .map(|set| {
            let decided = set
                .files
                .iter()
                .filter(|file| file.decision != Decision::Undecided)
                .count();
            (set.id.clone(), decided)
        })
        .collect()
}

impl Workspace {
    pub(super) fn chat_state(&self) -> Option<Arc<ChatState>> {
        self.chat.companion.as_ref().map(Companion::state)
    }

    pub(super) fn chat_turn_running(&self) -> bool {
        self.chat_state().is_some_and(|state| state.turn.is_some())
    }

    /// Whether Claude is editing the project's files, so the editor must not write them.
    pub(super) fn takeover_running(&self) -> bool {
        self.chat_state()
            .is_some_and(|state| view::takeover_running(&state))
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
        if let Some(companion) = &self.chat.companion {
            companion.send(command);
        }
    }

    /// Starts the companion for the open project, replacing any earlier one.
    pub(super) fn start_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Dropping a companion asks its controller to shut down; its signal loop ends
        // when the controller does.
        self.chat.companion = None;
        self.chat.shown_task = None;
        self.chat.was_running = false;
        self.chat.tab_memory = TabMemory::default();
        self.chat.decided.clear();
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
        let Some(project) = &self.project else {
            return;
        };
        let (companion, signals) = Companion::start(CompanionConfig {
            project: project.root.clone(),
            store: self.store.clone(),
            launch: None,
            offline: std::env::var_os("TANDEM_CLAUDE_OFFLINE").is_some_and(|value| value == "1"),
            name_tasks: true,
            task: None,
            recover: true,
            gate: TurnGate::default(),
        });
        self.chat.companion = Some(companion);
        let weak = cx.entity().downgrade();
        window
            .spawn(cx, async move |cx| {
                while let Ok(signal) = signals.recv().await {
                    if weak
                        .update_in(cx, |view, window, cx| {
                            view.on_chat_signal(signal, window, cx)
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        cx.notify();
    }

    pub(super) fn on_chat_signal(
        &mut self,
        signal: Signal,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match signal {
            Signal::Changed => {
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
                let decided = decided_files(&state.change_sets);
                if (self.chat.was_running && !running) || decided != self.chat.decided {
                    // Claude, or a Keep or Undo, may have changed files: reload open buffers
                    // and rescan the tree.
                    self.disk_events.store(true, Ordering::Relaxed);
                }
                self.chat.was_running = running;
                self.chat.decided = decided;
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
            Signal::Host(ask) => self.answer_host(ask, cx),
        }
    }

    fn answer_host(&mut self, ask: HostAsk, cx: &mut Context<Self>) {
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
