//! The chat pane's state in the workspace: the conversation view the Shell gives it, and
//! what the editor does for the project's conversations.
use super::chat_logic::{Reveal, SavePlan, TabFacts, reveal_plan, takeover_save_plan};
use super::chat_timeline::{COPY_CONFIRMATION, CopyConfirmation, CopyKey};
use super::conversation::ConversationView;
use super::*;
use crate::conversations::{ConversationEvent, conversations};
use tandem_claude::gate::HANDOVER_WAITS;
use tandem_claude::view::OpenTarget;
use tandem_claude::{
    BufferText, ChatState, HostAnswer, HostAsk, HostQuestion, TakeoverRequest, UserMessage,
};

/// How long an "Open file" waits for its file to open before it gives up on moving the
/// cursor there.
const STEP_REVEAL_WAIT: Duration = Duration::from_secs(10);

/// What waits for the open buffers to be saved before Claude edits the files on disk.
pub(super) enum PendingAfterSave {
    Takeover {
        request: TakeoverRequest,
        saved: Vec<String>,
    },
    /// A message to Claude while it builds the remaining steps.
    Send {
        message: UserMessage,
        saved: Vec<String>,
    },
}

pub(super) struct ChatUi {
    pub visible: bool,
    /// The conversation the pane shows: the window's one conversation view, which the
    /// Shell sets (`set_conversation`).
    pub view: Option<Entity<ConversationView>>,
    /// Claude edits files in a conversation of the open project (a takeover runs or is
    /// being prepared), so the editor writes none of them.
    pub takeover_here: bool,
    /// A turn runs in a conversation of the open project.
    pub running_here: bool,
    pub pending: Option<PendingAfterSave>,
    /// An "Open file" waiting for its file to become the active tab, and when it was asked.
    pub reveal: Option<(OpenTarget, Instant)>,
    /// Settings' Copy button that shows it just copied, and the timer that ends it.
    pub copied: CopyConfirmation,
    pub copied_timer: Option<Task<()>>,
    /// The registry's news about the conversations of every project.
    _conversation_events: Subscription,
}

impl ChatUi {
    pub fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let conversation_events = cx.subscribe_in(
            &conversations(cx),
            window,
            |this, _, event: &ConversationEvent, window, cx| {
                this.on_conversation_event(event, window, cx)
            },
        );
        Self {
            visible: true,
            view: None,
            takeover_here: false,
            running_here: false,
            pending: None,
            reveal: None,
            copied: CopyConfirmation::default(),
            copied_timer: None,
            _conversation_events: conversation_events,
        }
    }
}

impl Workspace {
    /// Shows `view`, the window's conversation view, in the chat pane.
    pub(crate) fn set_conversation(
        &mut self,
        view: Entity<ConversationView>,
        cx: &mut Context<Self>,
    ) {
        self.chat.view = Some(view);
        self.share_branch(cx);
        cx.notify();
    }

    pub(super) fn chat_state(&self, cx: &App) -> Option<Arc<ChatState>> {
        self.chat
            .view
            .as_ref()
            .and_then(|view| view.read(cx).state())
    }

    /// Whether Claude is editing the project's files in any of its conversations, so the
    /// editor must not write them.
    pub(super) fn takeover_running(&self) -> bool {
        self.chat.takeover_here
    }

    /// Shows on Settings' Copy button `key` that it copied, for `COPY_CONFIRMATION`.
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

    pub(super) fn chat_command(&self, command: Command, cx: &App) {
        if let Some(view) = &self.chat.view {
            view.read(cx).send(command);
        }
    }

    /// Puts the unsent `message` back in the composer.
    fn restore_chat_draft(
        &self,
        message: UserMessage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(view) = &self.chat.view {
            view.update(cx, |view, cx| view.restore_draft(message, window, cx));
        }
    }

    /// Makes this editor answer the questions of the newly opened project's conversations
    /// about its open buffers. The Shell chooses the conversation the chat pane shows.
    pub(super) fn host_conversations(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self
            .project
            .as_ref()
            .map(|project| project.key().to_owned())
        else {
            return;
        };
        let host = cx.entity().downgrade();
        conversations(cx).update(cx, |registry, _| registry.set_host(&key, host));
        self.refresh_project_activity(cx);
    }

    /// Gives the conversation view the git branch that the last reconcile read, so the build
    /// card's git actions follow a repository that is created or removed while a
    /// conversation shows.
    pub(super) fn share_branch(&self, cx: &mut Context<Self>) {
        let Some(root) = self.project.as_ref().map(|project| project.root.clone()) else {
            return;
        };
        let branch = self.branch.clone();
        if let Some(view) = &self.chat.view {
            view.update(cx, |view, cx| view.set_branch(&root, branch, cx));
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

    /// Forgets the saves and the "Open file" that wait for the shown conversation, when
    /// the window shows another one.
    pub(crate) fn forget_chat_requests(&mut self) {
        self.chat.pending = None;
        self.chat.reveal = None;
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
            ConversationEvent::Changed { project, .. } if *project == key => {
                self.refresh_project_activity(cx)
            }
            ConversationEvent::FilesChanged { project } if *project == key => {
                // Reload open buffers and rescan the tree.
                self.disk_events.store(true, Ordering::Relaxed);
            }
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

    /// A message to Claude while it builds the rest: Claude goes on editing files on disk,
    /// and the controller refuses while buffers are unsaved, so they are saved first (the
    /// message then goes at the next tick). A message that cannot go goes back to the
    /// composer.
    pub(crate) fn send_while_building(
        &mut self,
        message: UserMessage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.chat.pending.is_some() {
            self.restore_chat_draft(message, window, cx);
            return;
        }
        let Some(saved) = self.save_for_takeover(window, cx) else {
            // Blocked: the message goes back to the composer.
            self.restore_chat_draft(message, window, cx);
            return;
        };
        if saved.is_empty() {
            self.chat_command(Command::Send(message), cx);
        } else {
            self.chat.pending = Some(PendingAfterSave::Send { message, saved });
        }
        cx.notify();
    }

    /// "Do it for me", "Build the rest for me", "Fix it for me" and the plan card's "You
    /// do it": saves the open buffers, because Claude edits the files on disk, then asks
    /// the controller to take over (at the next tick when a save had to run first).
    pub(crate) fn begin_takeover(
        &mut self,
        request: TakeoverRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.chat.pending.is_some() {
            return;
        }
        let others_run = self.chat.view.as_ref().is_some_and(|view| {
            let view = view.read(cx);
            view.project()
                .zip(view.task())
                .is_some_and(|(project, task)| {
                    conversations(cx)
                        .read(cx)
                        .takeover_waits_for(&project.to_string_lossy(), Some(task))
                        > 0
                })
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
            self.chat_command(Command::Takeover { request, saved }, cx);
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
            if let PendingAfterSave::Send { message, .. } = pending {
                // Give the unsent message back.
                self.restore_chat_draft(message, window, cx);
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
                self.chat_command(Command::Takeover { request, saved }, cx)
            }
            PendingAfterSave::Send { message, .. } => self.chat_command(Command::Send(message), cx),
        }
        cx.notify();
    }

    /// "Open file" on the step card: opens the step's file `target` (a new buffer when it
    /// does not exist yet). At the beginner level the cursor then goes to the change, once
    /// the file is the active tab (see `apply_step_reveal`).
    pub(crate) fn open_step_file(
        &mut self,
        target: OpenTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
    pub(crate) fn show_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.bottom == Some(BottomTab::Terminal) {
            if self.terminal.is_some() {
                self.focus_terminal(window, cx);
                return;
            }
            self.bottom = None;
        }
        self.toggle_terminal(window, cx);
    }

    /// Shows the chat pane and puts the keyboard focus in its composer (⌘L).
    pub(crate) fn focus_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.chat.visible = true;
        if let Some(view) = &self.chat.view {
            view.update(cx, |view, cx| view.focus_composer(window, cx));
        }
        cx.notify();
    }
}
