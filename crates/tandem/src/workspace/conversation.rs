//! The conversation view: one conversation's transcript, cards and composer, in an entity
//! of its own, apart from the editor.
use super::chat_jobs::JobsUi;
use super::chat_logic::{ChatTab, CodeHover, TabMemory, host_branch_replaces, tab_memory_after};
use super::chat_timeline::{COPY_CONFIRMATION, CopyConfirmation, CopyKey, Row};
use super::chat_tools::ToolCache;
use super::chat_transcript::Transcript;
use super::composer_complete::ComposerComplete;
use super::drafts::{Draft, DraftKey, Drafts};
use super::fonts::FaceStyle as _;
use super::question_dialog::{OnScreen, QuestionDialog};
use super::usage_rings::UsageRings;
use super::*;
use crate::appearance::{
    TextRole, interface_text, navigation_button, palette, solid_section, ui_fonts,
};
use crate::conversations::{
    ConversationActivity, ConversationEvent, ConversationLink, conversations,
};
use crate::shell::ChatWidthGlobal;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::StyledExt as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::dialog::DialogEntrance;
use gpui_kit::component::input::TextareaState;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _};
use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::{Rc, Weak};
use tandem_claude::gate::HANDOVER_RUNNING;
use tandem_claude::queue::SendAction;
use tandem_claude::view::{self, BlockKind, DialogStep, OpenTarget};
use tandem_claude::{ChatState, TakeoverRequest, UserMessage};
use tandem_core::chat::{Attachment, Builder, Mode, Phase};

/// The message box starts one line tall and grows with its text, wrapped lines included,
/// up to this many lines; a longer message scrolls inside the box.
const COMPOSER_MAX_LINES: usize = 8;

/// The choices of the Who builds card: the builder, its icon, its name (the Who builds
/// picker's, so the two can't drift) and what it means.
const BUILDER_CHOICES: [(Builder, Lucide, &str, &str); 2] = [
    (
        Builder::Claude,
        Lucide::Bot,
        Builder::Claude.label(),
        "Claude does the work and edits the files directly.",
    ),
    (
        Builder::Me,
        Lucide::Hammer,
        Builder::Me.label(),
        "Claude guides you step by step; you write the code.",
    ),
];

/// One conversation's transcript, cards and composer. The Agents view shows it centred;
/// the Code view shows it in its chat pane. Anything that needs the editor is asked of the
/// host with a `ConversationRequest`.
pub(crate) struct ConversationView {
    /// The conversation shown.
    link: Option<ConversationLink>,
    /// How the view is laid out in the view that shows it.
    layout: ConversationLayout,
    /// The root of the shown conversation's project.
    pub(super) project: Option<PathBuf>,
    /// The project's git branch: read when the conversation is shown, then kept current by
    /// the host (`set_branch`).
    pub(super) branch: Option<String>,
    /// What Claude did in each conversation of the project at its last state change, so
    /// the task menu is drawn again when that changes in a conversation the view does not
    /// show.
    listed_activity: HashMap<String, ConversationActivity>,
    pub(super) composer: Entity<TextareaState>,
    /// The files attached to the message in the composer, which belong to the shown
    /// conversation's draft (`switch_draft`).
    pub(super) draft_attachments: Vec<Attachment>,
    /// The / and @ lists over the message box.
    pub(super) complete: ComposerComplete,
    /// The transcript's rows and the list that lays out those on screen. The rows are
    /// worked out again after each change of the conversation (`chat_body`).
    pub(super) transcript: RefCell<Transcript<Row>>,
    /// The task shown at the last state change, so another task opens at its latest
    /// message.
    shown_task: Option<String>,
    /// The chat's tab and what it noted at the last state change to pick it.
    pub(super) tab_memory: TabMemory,
    /// The explained part of the step card's code under the pointer.
    pub(super) hover: Option<CodeHover>,
    /// The step card's blocks, by step index and kind, whose parts are listed under them
    /// (Explain the parts).
    pub(super) explained: HashSet<(usize, BlockKind)>,
    /// Where the Step tab's card is scrolled (the step card's guidance, the final check card
    /// or the Task complete card), kept while the Step tab is hidden.
    pub(super) step_scroll: ScrollHandle,
    /// The step `step_scroll` belongs to; another step's guidance starts at its top.
    step_scroll_for: Option<usize>,
    /// The tool calls (by item id) whose folded lines, search hits or subagent calls the
    /// user opened.
    pub(super) expanded: HashSet<i64>,
    /// The shown task's tool calls ready to draw, by item id.
    pub(super) tools: RefCell<ToolCache>,
    /// Re-renders the chat once a second while Claude works, so its times count up.
    ticker: Option<Task<()>>,
    /// The work panel's shells list and the shell whose output it reads.
    pub(super) jobs: JobsUi,
    /// The usage rings under the composer's message box.
    pub(super) rings: Entity<UsageRings>,
    /// The width of the row under the message box at its last layout, which decides how much
    /// the row shortens (`FooterFit`); `None` until it is first laid out.
    pub(super) footer_room: Rc<Cell<Option<f32>>>,
    /// Asks for the plan's usage again each time the window becomes active: Claude Code used
    /// elsewhere on the same plan, such as in the `claude` CLI, moves the limits meanwhile.
    _activation: Subscription,
    /// The Copy button that shows it just copied, and the timer that ends it.
    pub(super) copied: CopyConfirmation,
    copied_timer: Option<Task<()>>,
    /// The question dialog's view while the shown conversation has Claude's questions
    /// pending. It keeps what the user chose while another dialog hides it.
    question: Option<Entity<QuestionDialog>>,
    /// Alive while the question dialog is on screen.
    question_open: Weak<OnScreen>,
    /// The question the user last answered or dismissed. It stays pending until the
    /// controller hears back, and the dialog must not open for it again meanwhile.
    answered_question: Option<String>,
    _composer_events: Subscription,
    /// The registry's news about the conversations of every project.
    _conversation_events: Subscription,
}

/// The drafts of the conversations that no window shows, app-wide.
#[derive(Default)]
struct DraftsGlobal(Drafts);

impl Global for DraftsGlobal {}

/// How a conversation view is laid out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ConversationLayout {
    /// In the Code view's chat pane: the conversation fills the pane.
    #[default]
    Pane,
    /// In the Agents view: the conversation is a column in the middle of the window, as wide
    /// as the Chat width setting allows.
    Centered,
}

/// What the conversation asks of its host, which has the editor.
pub(crate) enum ConversationRequest {
    /// Open the project file at `path`, at `line` when given.
    OpenFile {
        path: String,
        line: Option<usize>,
    },
    /// "Open file" on the step card.
    OpenStepFile(OpenTarget),
    /// "Open terminal" on the step card.
    ShowTerminal,
    OpenSettings,
    BeginTakeover(TakeoverRequest),
    /// A message while Claude builds the rest: the open buffers are saved first.
    SendWhileBuilding(UserMessage),
    NewConversation,
    SelectConversation(String),
    /// The conversation did not do what the user asked; the host shows why as an error.
    Refused(String),
}

impl EventEmitter<ConversationRequest> for ConversationView {}

impl ConversationView {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        super::code_view::register_fence_aliases();
        let composer = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, COMPOSER_MAX_LINES)
                .placeholder("Message Claude, / for commands, @ for files")
                .submit_on_enter(true)
        });
        let events = cx.subscribe_in(
            &composer,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                // Shift+Enter inserts a newline; submit_on_enter handles that.
                InputEvent::PressEnter { shift: false, .. } => this.chat_send(window, cx),
                // The lists follow the text, and the Send button depends on whether the
                // draft is empty.
                InputEvent::Change => {
                    this.composer_changed(cx);
                    cx.notify()
                }
                _ => {}
            },
        );
        let activation = cx.observe_window_activation(window, |this, window, _| {
            if window.is_window_active() {
                this.send(Command::RefreshUsage);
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
            link: None,
            layout: ConversationLayout::default(),
            project: None,
            branch: None,
            listed_activity: HashMap::new(),
            composer,
            draft_attachments: Vec::new(),
            complete: ComposerComplete::default(),
            transcript: RefCell::default(),
            shown_task: None,
            tab_memory: TabMemory::default(),
            hover: None,
            explained: HashSet::new(),
            step_scroll: ScrollHandle::default(),
            step_scroll_for: None,
            expanded: HashSet::new(),
            tools: RefCell::default(),
            ticker: None,
            jobs: JobsUi::default(),
            rings: cx.new(|_| UsageRings::new()),
            footer_room: Rc::default(),
            _activation: activation,
            copied: CopyConfirmation::default(),
            copied_timer: None,
            question: None,
            question_open: Weak::new(),
            answered_question: None,
            _composer_events: events,
            _conversation_events: conversation_events,
        }
    }

    /// Shows conversation `task` of the project at `project` (its root), in place of the
    /// one shown.
    pub(crate) fn show(
        &mut self,
        project: &Path,
        task: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let incoming = (project.to_string_lossy().into_owned(), task.to_owned());
        // The question dialog belongs to the conversation shown.
        if self.draft_key().as_ref() != Some(&incoming) {
            self.close_question(window, cx);
        }
        self.switch_draft(Some(incoming), window, cx);
        self.reset(cx);
        let link = conversations(cx).update(cx, |registry, cx| registry.show(project, task, cx));
        self.link = Some(link);
        self.project = Some(project.to_path_buf());
        self.branch = tandem_core::git::head_branch(project);
        self.shown_conversation_changed(window, cx);
    }

    /// Shows no conversation: keeps the draft of the one shown and empties the message box.
    pub(crate) fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_question(window, cx);
        self.switch_draft(None, window, cx);
        self.reset(cx);
    }

    /// Lets go of the shown conversation and forgets what the view noted about it.
    fn reset(&mut self, cx: &mut Context<Self>) {
        // Dropping the link lets the registry close the conversation once it is idle.
        self.link = None;
        self.shown_task = None;
        self.tab_memory = TabMemory::default();
        self.hover = None;
        self.explained.clear();
        self.step_scroll = ScrollHandle::default();
        self.step_scroll_for = None;
        self.expanded.clear();
        self.tools.borrow_mut().clear();
        self.transcript.get_mut().restart();
        self.ticker = None;
        self.jobs = JobsUi::default();
        self.copied.clear();
        self.copied_timer = None;
        self.rings.update(cx, |rings, cx| rings.clear(cx));
        cx.notify();
    }

    /// The shown conversation as a draft key.
    fn draft_key(&self) -> Option<DraftKey> {
        self.link
            .as_ref()
            .map(|link| (link.project.clone(), link.task.clone()))
    }

    /// Keeps the message box's text and attachments for the conversation shown and puts the
    /// draft of `incoming` in the box, unless `incoming` is the conversation shown.
    fn switch_draft(
        &mut self,
        incoming: Option<DraftKey>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let draft = Draft {
            text: self.composer.read(cx).value().to_string(),
            attachments: self.draft_attachments.clone(),
        };
        let outgoing = self.draft_key();
        let Some(next) = cx
            .default_global::<DraftsGlobal>()
            .0
            .switch(outgoing, draft, incoming)
        else {
            return;
        };
        // `set_value` emits no Change event and clears the undo history, so one
        // conversation's undo cannot bring back another's text.
        self.composer
            .update(cx, |composer, cx| composer.set_value(next.text, window, cx));
        self.draft_attachments = next.attachments;
        self.complete.close();
        cx.notify();
    }

    /// The shown conversation's latest state.
    pub(crate) fn state(&self) -> Option<Arc<ChatState>> {
        self.link.as_ref().map(ConversationLink::state)
    }

    /// Sends `command` to the shown conversation's companion.
    pub(crate) fn send(&self, command: Command) {
        if let Some(link) = &self.link {
            link.send(command);
        }
    }

    /// The task of the shown conversation.
    pub(crate) fn task(&self) -> Option<&str> {
        self.link.as_ref().map(|link| link.task.as_str())
    }

    /// The root of the shown conversation's project.
    pub(crate) fn project(&self) -> Option<&Path> {
        self.project.as_deref()
    }

    /// Takes the git branch `branch` that the host read for the project at `project`.
    /// A branch of another project changes nothing.
    pub(crate) fn set_branch(
        &mut self,
        project: &Path,
        branch: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if host_branch_replaces(
            self.project.as_deref(),
            self.branch.as_deref(),
            project,
            branch.as_deref(),
        ) {
            self.branch = branch;
            cx.notify();
        }
    }

    /// Lays the view out for the view that shows it.
    pub(crate) fn set_layout(&mut self, layout: ConversationLayout, cx: &mut Context<Self>) {
        if self.layout != layout {
            self.layout = layout;
            cx.notify();
        }
    }

    /// Whether the view shows its header, with the task menu and Settings: only in the Code
    /// view's chat pane. In the Agents view the sidebar lists the conversations.
    pub(super) fn shows_header(&self) -> bool {
        self.layout == ConversationLayout::Pane
    }

    /// Whether a line divides the transcript from the composer: only in the Code view's chat
    /// pane.
    pub(super) fn shows_composer_divider(&self) -> bool {
        self.layout == ConversationLayout::Pane
    }

    /// How wide the conversation's column is at most: in the Agents view the Chat width
    /// setting's width, or none at Full; in the Code view's chat pane none, as the
    /// conversation fills the pane.
    pub(super) fn column_width(&self, cx: &App) -> Option<Pixels> {
        match self.layout {
            ConversationLayout::Pane => None,
            ConversationLayout::Centered => cx.global::<ChatWidthGlobal>().0.max_width().map(px),
        }
    }

    /// `part` of the chat panel in the conversation's column: centred and at most
    /// `column_width` wide in the Agents view, the whole width otherwise. The part keeps
    /// its own height.
    pub(super) fn column(&self, part: impl IntoElement, cx: &App) -> AnyElement {
        match self.column_width(cx) {
            None => part.into_any_element(),
            Some(width) => div()
                .h_flex()
                .flex_shrink_0()
                .justify_center()
                .w_full()
                .min_w_0()
                .child(div().v_flex().w_full().max_w(width).min_w_0().child(part))
                .into_any_element(),
        }
    }

    /// The card above the composer of a new conversation: who builds, Claude or the user.
    /// The conversation's builder is selected; a click chooses one.
    pub(super) fn builder_choice(
        &self,
        state: &ChatState,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !shows_builder_choice(state) {
            return None;
        }
        let builder = state
            .task
            .as_ref()
            .map_or(state.prefs.last_builder, |task| task.builder);
        let p = palette(cx.theme().mode);
        let choices = BUILDER_CHOICES.map(|(choice, icon, title, description)| {
            let selected = choice == builder;
            let id = match choice {
                Builder::Claude => "builder-claude",
                Builder::Me => "builder-me",
            };
            navigation_button(Button::new(id), selected, cx)
                .h_auto()
                .flex_1()
                .min_w(px(180.))
                .p_3()
                .border_1()
                .border_color(if selected { p.accent } else { p.border })
                .accessibility_label(title)
                .child(
                    div()
                        .v_flex()
                        .gap_1()
                        .min_w_0()
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .gap_2()
                                .font_semibold()
                                .child(Icon::new(icon).small())
                                .child(title),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .whitespace_normal()
                                .font_weight(FontWeight::NORMAL)
                                .text_color(p.secondary_foreground)
                                .child(description),
                        ),
                )
                // The toolkit centres a button's content, so the rest of it goes after.
                .child(div().flex_1())
                .on_click(cx.listener(move |this, _, _, _| this.send(Command::SetBuilder(choice))))
        });
        let card = solid_section(div(), cx)
            // Controls, so in the interface font rather than the chat's.
            .face(&ui_fonts(cx).interface)
            .v_flex()
            .gap_2()
            .min_w_0()
            .p_3()
            .border_1()
            .child(
                interface_text(TextRole::Emphasis, cx)
                    .font_semibold()
                    .child("Who builds?"),
            )
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .gap_2()
                    .min_w_0()
                    .children(choices),
            );
        Some(
            div()
                .flex_shrink_0()
                .min_w_0()
                .px_2()
                .pb_2()
                .child(card)
                .into_any_element(),
        )
    }

    /// Puts the keyboard focus in the composer.
    pub(crate) fn focus_composer(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.composer
            .update(cx, |composer, cx| composer.focus(window, cx));
    }

    /// Puts the text and the attachments of the unsent `message` back in the composer,
    /// unless the composer has another message.
    pub(crate) fn restore_draft(
        &mut self,
        message: UserMessage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.composer.read(cx).value().is_empty() && self.draft_attachments.is_empty() {
            self.composer.update(cx, |composer, cx| {
                composer.set_value(message.text, window, cx)
            });
            self.draft_attachments = message.attachments;
            cx.notify();
        }
    }

    /// Shows on the Copy button `key` that it copied, for `COPY_CONFIRMATION`, in place of
    /// any other button's confirmation.
    pub(super) fn show_copied(&mut self, key: CopyKey, cx: &mut Context<Self>) {
        let ticket = self.copied.copied(key);
        self.copied_timer = Some(cx.spawn(async move |view, cx| {
            smol::Timer::after(COPY_CONFIRMATION).await;
            let _ = view.update(cx, |view, cx| {
                if view.copied.expire(ticket) {
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    /// Shows `tab` of the chat panel. The explanation of a part of the step's code goes, so
    /// it does not come back with the Step tab while the pointer is elsewhere.
    pub(super) fn show_chat_tab(&mut self, tab: ChatTab, cx: &mut Context<Self>) {
        if self.tab_memory.tab != tab {
            self.tab_memory.tab = tab;
            self.hover = None;
            cx.notify();
        }
    }

    fn on_conversation_event(
        &mut self,
        event: &ConversationEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(key) = self
            .project
            .as_ref()
            .map(|project| project.to_string_lossy().into_owned())
        else {
            return;
        };
        match event {
            ConversationEvent::Changed { task, project } if *project == key => {
                let shown = self
                    .link
                    .as_ref()
                    .is_some_and(|link| link.task == *task && link.project == *project);
                let activity = conversations(cx).read(cx).activity(task);
                let listed = self.listed_activity.insert(task.clone(), activity);
                if shown {
                    self.shown_conversation_changed(window, cx);
                } else if listed.unwrap_or_default() != activity {
                    cx.notify();
                }
            }
            // The task menu lists them.
            ConversationEvent::TasksChanged { project } if *project == key => cx.notify(),
            _ => {}
        }
    }

    /// Follows a new state of the shown conversation: its question dialog, tab, scroll
    /// positions, usage rings and the timer of a running turn.
    fn shown_conversation_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_question(window, cx);
        self.transcript.get_mut().invalidate();
        let Some(state) = self.state() else {
            return;
        };
        // Opening or switching a task starts at its latest message. Otherwise the
        // transcript follows new content only while it is at its end (`Transcript`).
        let task = state.task.as_ref().map(|task| task.id.clone());
        let task_changed = task != self.shown_task;
        if task_changed {
            self.transcript.get_mut().restart();
            self.shown_task = task;
        }
        let before = self.tab_memory.tab;
        self.tab_memory =
            tab_memory_after(self.tab_memory, task_changed, view::chat_tab_facts(&state));
        if self.tab_memory.tab != before {
            // The explanation of a part of the step's code belongs to the Step tab.
            self.hover = None;
            if self.tab_memory.tab == ChatTab::Chat {
                // Claude's answer, or its question, arrives at the end of the transcript.
                self.transcript.get_mut().follow();
            }
        }
        let step = view::step_card(&state).map(|card| card.index);
        if task_changed || step != self.step_scroll_for {
            self.step_scroll = ScrollHandle::default();
            self.step_scroll_for = step;
        }
        self.refresh_command_list(cx);
        let running = view::claude_works(&state);
        self.rings
            .update(cx, |rings, cx| rings.set_state(&state, cx));
        if !running {
            self.ticker = None;
        } else if self.ticker.is_none() {
            self.ticker = Some(cx.spawn(async move |view, cx| {
                loop {
                    smol::Timer::after(Duration::from_secs(1)).await;
                    if view.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            }));
        }
        self.follow_jobs(&state, task_changed);
        cx.notify();
    }

    pub(super) fn chat_send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.state() else {
            return;
        };
        let text = self.composer.read(cx).value().to_string();
        let Ok(action) =
            view::composer_buttons(&state, &text, !self.draft_attachments.is_empty()).send
        else {
            return;
        };
        // Only a message that starts a turn waits for a takeover elsewhere or for saved
        // buffers. One sent while Claude works steers or queues, as the controller decides.
        let starts_a_turn = action == SendAction::Send;
        let takeover_here = starts_a_turn
            && self
                .link
                .as_ref()
                .is_some_and(|link| conversations(cx).read(cx).takeover_running(&link.project));
        if takeover_here && !view::takeover_running(&state) {
            // Another conversation of the project takes over. The controller refuses too;
            // here the message stays in the composer.
            cx.emit(ConversationRequest::Refused(HANDOVER_RUNNING.to_owned()));
            return;
        }
        let building_the_rest = starts_a_turn
            && state
                .task
                .as_ref()
                .is_some_and(|task| task.phase == Phase::Build && task.mode == Mode::Takeover);
        // A file may have changed or gone since it was attached.
        let attachments = match self
            .draft_attachments
            .iter()
            .map(|attachment| tandem_core::attachment::check(Path::new(&attachment.path)))
            .collect::<Result<Vec<_>, _>>()
        {
            Ok(attachments) => attachments,
            Err(error) => {
                cx.emit(ConversationRequest::Refused(error));
                return;
            }
        };
        let message = UserMessage { text, attachments };
        if building_the_rest {
            // The answer lets Claude go on editing files on disk, and the controller refuses
            // while buffers are unsaved: the host saves them first.
            cx.emit(ConversationRequest::SendWhileBuilding(message));
        } else {
            self.send(Command::Send(message));
        }
        self.composer
            .update(cx, |composer, cx| composer.set_value("", window, cx));
        self.complete.close();
        self.draft_attachments.clear();
        // Sending goes to the latest message, so the reply shows as it arrives.
        self.transcript.get_mut().follow();
        cx.notify();
    }

    /// "Open file" on the step card: asks the host to open the step's file.
    pub(super) fn open_step_file(&mut self, cx: &mut Context<Self>) {
        let Some(target) = self
            .state()
            .as_deref()
            .and_then(view::step_card)
            .as_ref()
            .and_then(view::open_target)
        else {
            return;
        };
        cx.emit(ConversationRequest::OpenStepFile(target));
    }

    /// What the question dialog does for the shown conversation now.
    fn question_step(&self, cx: &App) -> DialogStep {
        let state = self.state();
        let pending = state
            .as_ref()
            .and_then(|state| state.pending_question.as_ref())
            .map(|pending| pending.request.as_str());
        let form = self
            .question
            .as_ref()
            .map(|dialog| dialog.read(cx).request());
        view::dialog_step(
            pending,
            form,
            self.question_open.strong_count() > 0,
            self.answered_question.as_deref(),
        )
    }

    /// Opens, keeps or closes the question dialog for the shown conversation's pending
    /// questions.
    fn sync_question(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pending = self
            .state()
            .and_then(|state| state.pending_question.clone());
        // Request ids start again with each helper, so an answered id that no longer waits
        // is forgotten.
        if pending.as_ref().map(|pending| &pending.request) != self.answered_question.as_ref() {
            self.answered_question = None;
        }
        match self.question_step(cx) {
            DialogStep::Keep => {}
            DialogStep::Close => self.close_question(window, cx),
            DialogStep::Open { fresh } => {
                let Some(pending) = pending else {
                    return;
                };
                self.hide_question(window, cx);
                if fresh {
                    let conversation = cx.entity().downgrade();
                    self.question =
                        Some(cx.new(|cx| QuestionDialog::new(&pending, conversation, window, cx)));
                }
                self.open_question_dialog(window, cx);
            }
        }
    }

    /// Puts the question dialog on screen.
    fn open_question_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.question.clone() else {
            return;
        };
        let on_screen = Rc::new(dialog.read(cx).on_screen());
        self.question_open = Rc::downgrade(&on_screen);
        let width = dialog.read(cx).width();
        let first = Cell::new(true);
        window.open_dialog(cx, move |modal, window, cx| {
            // The dialog layer keeps this builder, and so `on_screen`, while the dialog is
            // open: `question_open` sees it go however the dialog closes.
            let _on_screen = &on_screen;
            if first.replace(false) {
                let focus = dialog.focus_handle(cx);
                focus.focus(window, cx);
            }
            modal
                .w(px(width))
                .max_w(window.viewport_size().width - px(48.))
                .p_0()
                .close_button(false)
                // No key, backdrop click or default button closes it: Escape and Enter
                // belong to the dialog (`QuestionDialog::key`).
                .keyboard(false)
                .overlay_closable(false)
                .entrance(DialogEntrance::None)
                .on_ok(|_, _, _| false)
                .on_cancel(|_, _, _| false)
                .child(dialog.clone())
        });
    }

    /// Takes the question dialog off the screen; its form stays.
    fn hide_question(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.question_open.strong_count() > 0 {
            self.question_open = Weak::new();
            // A dialog may stay on screen for its closing transition, and GPUI does not
            // draw the web view, so the preview goes first.
            if let Some(dialog) = &self.question {
                dialog.read(cx).hide_preview();
            }
            // The newest dialog is the question dialog: Tandem's other dialogs (the command
            // center and Go to Line) close the open dialog in place of opening over it.
            window.close_dialog(cx);
        }
    }

    /// Closes the question dialog and forgets its form and the answered question.
    fn close_question(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hide_question(window, cx);
        self.question = None;
        self.answered_question = None;
    }

    /// Sends the user's answer to, or dismissal of, question `request` (`command`) and
    /// closes the dialog. The command of a dialog that no longer shows is dropped.
    pub(super) fn finish_question(
        &mut self,
        request: &str,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .question
            .as_ref()
            .is_none_or(|dialog| dialog.read(cx).request() != request)
        {
            return;
        }
        self.send(command);
        self.close_question(window, cx);
        self.answered_question = Some(request.to_owned());
        cx.notify();
    }
}

/// Whether a conversation asks who builds in it: it is new, with no message yet and no turn
/// running.
fn shows_builder_choice(state: &ChatState) -> bool {
    state.task.is_some() && state.items.is_empty() && state.turn.is_none()
}

impl Render for ConversationView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The question dialog comes back after another dialog closed it.
        if self.question_step(cx) != DialogStep::Keep {
            cx.defer_in(window, |this, window, cx| this.sync_question(window, cx));
        }
        // Each part of the panel keeps to the conversation's column itself (`column`), so the
        // transcript and the Step tab span the panel and the wheel scrolls them beside the
        // column too.
        self.chat_panel(window, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::shows_builder_choice;
    use tandem_claude::{ChatState, TurnKind};
    use tandem_core::chat::{ChatItem, ChatTask, ItemKind};

    /// A conversation that has just started: a task with no messages.
    fn new_conversation() -> ChatState {
        let mut state = ChatState::starting();
        state.task = Some(ChatTask::new("/project"));
        state
    }

    #[test]
    fn a_new_conversation_asks_who_builds() {
        assert!(shows_builder_choice(&new_conversation()));
    }

    #[test]
    fn a_conversation_with_a_message_or_a_running_turn_does_not_ask_who_builds() {
        let mut state = new_conversation();
        state.items.push(ChatItem {
            id: 1,
            created_at_ms: 1,
            kind: ItemKind::user("Add a README"),
        });
        assert!(!shows_builder_choice(&state));
        let mut state = new_conversation();
        state.turn = Some(TurnKind::Agent);
        assert!(!shows_builder_choice(&state));
    }

    #[test]
    fn no_question_shows_before_the_conversation_has_loaded() {
        assert!(!shows_builder_choice(&ChatState::starting()));
    }
}
