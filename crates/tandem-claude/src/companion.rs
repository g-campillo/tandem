//! The headless companion controller. It runs on its own thread, owns the helper process
//! and the active task, persists through the shared `Store`, and publishes an immutable
//! `ChatState` snapshot for the UI. Only `Command`s from the UI and frames from the helper
//! drive it; questions about the editor go to the UI as `Signal::Host`. The guided build
//! lives in `guided.rs` and takeovers in `takeover.rs`.

use crate::client::{HelperClient, Received};
use crate::gate::{self, GateTicket, HANDOVER_STOPS_WORK};
use crate::guided::{self, TurnProgress};
use crate::install::{Launch, retry_helps, sign_in_hint};
use crate::prompts::{self, cut};
use crate::protocol::{
    Event, HelloData, HostRequest, Incoming, JobOutputData, NameData, OpenSession, Outgoing,
    PROTOCOL_VERSION, Policy, ResponseBody, SessionData, Steer, SubagentKind, Turn, TurnStatus,
    UserQuestion, WireError,
};
use crate::queue::{SendAction, send_action};
use crate::state::{
    BufferText, CacheState, ChatState, Command, CompanionConfig, Connection, ContextUsage,
    HostAnswer, HostAsk, HostQuestion, InstallInfo, JobOutput, LimitWindow, PendingQuestion,
    Progress, QueuedMessage, Signal, SubagentEntry, TurnKind, UserMessage,
};
use crate::takeover;
use crate::view::{claude_works, waits_for_user};
use anyhow::{Context, Result, anyhow};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tandem_core::attachment::{MAX_ATTACHMENTS, TOO_MANY};
use tandem_core::chat::{
    ActivityKind, Builder, ChatItem, ChatPrefs, ChatTask, DEFAULT_MODEL, ItemKind, Mode,
    PermissionMode, Phase, Plan, TaskSummary, ToolResult, WhileWorking, is_untitled,
};
use tandem_core::{Project, Store, new_id, normalized_relative, now_ms};

const HELLO_TIMEOUT: Duration = Duration::from_secs(10);
const OPEN_TIMEOUT: Duration = Duration::from_secs(60);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(10);
const HOST_TIMEOUT: Duration = Duration::from_secs(5);
/// How long Shutdown waits for an interrupted turn to finish.
const SHUTDOWN_TURN_WAIT: Duration = Duration::from_secs(2);
/// How long `Companion::shutdown` waits for the controller thread.
const SHUTDOWN_JOIN: Duration = Duration::from_secs(4);

const MAX_MESSAGE_CHARS: usize = 100_000;
const TITLE_CHARS: usize = 60;
/// How much of a task's first message Claude reads to name the task.
const NAME_SOURCE_CHARS: usize = 2_000;

const OFFLINE_REASON: &str = "Claude is switched off for this run.";
const OFFLINE_HINT: &str = "Unset TANDEM_CLAUDE_OFFLINE and restart Tandem.";
const PROTOCOL_HINT: &str = "Reinstall Tandem, or run npm ci in the helper folder.";
const NOT_CONNECTED: &str = "Claude is not connected.";
const HELPER_STOPPED: &str = "The Claude helper stopped.";
const HELPER_TIMED_OUT: &str = "The Claude helper did not answer in time.";
const CLOSING: &str = "Tandem is closing.";
const UNEXPECTED_REPLY: &str = "The Claude helper sent a reply Tandem does not understand.";
pub(crate) const STOPPED_UNEXPECTEDLY: &str = "Claude stopped unexpectedly.";
const TURN_FAILED: &str = "Claude could not finish this turn.";
const STOPPED_NOTICE: &str = "Stopped.";
const STALE_MODEL: &str = "The saved model is no longer available; using Default.";
const MODEL_UNAVAILABLE: &str = "That model is not available.";
const EFFORT_UNAVAILABLE: &str = "That effort is not available for this model.";
const BYPASS_WHILE_WORKING: &str =
    "Wait for Claude to finish, or press Stop, before switching to or from Bypass.";
const PLAN_SHOWN: &str = "The plan is on screen with two choices: \"I'll write it\" and \"You do it\". Stop here and do not implement anything. Finish with one short sentence asking the user to review the plan.";
const PLAN_LOCKED: &str = "The plan cannot change during Build. Adapt inside the current step, or tell the user to start a new task for a different plan.";
const TOOL_UNAVAILABLE: &str = "This tool is not available right now.";
const PATH_OUTSIDE: &str = "Give a path inside the project.";
const ANSWER_FAILED: &str = "Tandem could not send this answer.";
const OUTPUT_UNREADABLE: &str = "The output could not be read.";
/// What the transcript shows for the user's Commit and Commit & push.
const COMMIT: &str = "Commit the changes";
const COMMIT_AND_PUSH: &str = "Commit and push the changes";
const NOT_A_REPOSITORY: &str = "This project is not in a git repository.";
const NO_PLAN_TO_COMMIT: &str = "Can’t commit: this conversation has no plan.";
const TASK_CLOSED: &str = "Conversation closed.";
/// The banner for a guided command (a step's guidance, "Check my work", a takeover) in a
/// conversation where Claude builds.
pub(crate) const CLAUDE_BUILDS: &str = "Claude builds in this conversation. Choose I build under Who builds to use the plan and its steps.";
/// The answer to `propose_plan` during an agent turn.
const AGENT_NO_PLAN: &str =
    "Claude builds in this conversation, so there is no plan to propose. Do the work directly.";

/// The kind and policy of a chat turn in `task`.
pub(crate) fn chat_turn(task: &ChatTask) -> (TurnKind, Policy) {
    match (task.builder, task.phase) {
        (Builder::Claude, _) => (TurnKind::Agent, Policy::Agent),
        (Builder::Me, Phase::Discuss | Phase::Plan) => (TurnKind::Chat, Policy::Discuss),
        (Builder::Me, Phase::Build | Phase::Done) => (TurnKind::Chat, Policy::Guided),
    }
}

/// The standing policy of a conversation built by `builder`: the rules for Claude Code's
/// work outside a turn of Tandem's (background subagents and workflows, turns it starts by
/// itself), the same as a turn the user starts there.
pub(crate) fn standing_policy(builder: Builder) -> Policy {
    match builder {
        Builder::Claude => Policy::Agent,
        Builder::Me => Policy::Discuss,
    }
}

/// What a Claude session is launched with: Use my Claude Code setup, and Bypass. A session
/// takes a change to either only when it opens again.
fn session_launch(prefs: &ChatPrefs) -> (bool, bool) {
    (
        prefs.use_my_setup,
        prefs.permission_mode == PermissionMode::Bypass,
    )
}

/// The UI's handle on the controller thread.
pub struct Companion {
    inbox: Sender<Inbound>,
    shared: Arc<Mutex<Arc<ChatState>>>,
    thread: Option<JoinHandle<()>>,
    /// Disconnects when the controller thread ends.
    finished: Option<Receiver<()>>,
}

impl Companion {
    /// Starts the controller thread. The receiver carries `Signal::Changed` after every
    /// state change and the controller's questions about the editor.
    pub fn start(config: CompanionConfig) -> (Companion, async_channel::Receiver<Signal>) {
        let (signals, signal_receiver) = async_channel::unbounded();
        let (inbox, inbox_receiver) = mpsc::channel();
        let shared = Arc::new(Mutex::new(Arc::new(ChatState::starting())));
        let (finished_sender, finished) = mpsc::channel::<()>();
        let publisher = Publisher {
            shared: Arc::clone(&shared),
            signals,
        };
        let controller_inbox = inbox.clone();
        let thread = thread::Builder::new()
            .name("tandem-companion".into())
            .spawn(move || {
                let _finished = finished_sender;
                run(config, publisher, controller_inbox, inbox_receiver);
            })
            .expect("start the companion thread");
        (
            Companion {
                inbox,
                shared,
                thread: Some(thread),
                finished: Some(finished),
            },
            signal_receiver,
        )
    }

    /// The latest snapshot; cheap, it clones an `Arc`.
    pub fn state(&self) -> Arc<ChatState> {
        Arc::clone(&lock(&self.shared))
    }

    pub fn send(&self, command: Command) {
        let _ = self.inbox.send(Inbound::Command(command));
    }

    /// A handle that reads the state and sends commands, for as long as the companion runs.
    pub fn link(&self) -> CompanionLink {
        CompanionLink {
            inbox: self.inbox.clone(),
            shared: Arc::clone(&self.shared),
        }
    }

    /// Sends Shutdown and waits up to about 4 s for the controller to end.
    pub fn shutdown(mut self) {
        let _ = self.inbox.send(Inbound::Command(Command::Shutdown));
        let ended = self.finished.take().is_some_and(|finished| {
            matches!(
                finished.recv_timeout(SHUTDOWN_JOIN),
                Err(RecvTimeoutError::Disconnected)
            )
        });
        if let Some(thread) = self.thread.take()
            && ended
        {
            let _ = thread.join();
        }
    }
}

impl Drop for Companion {
    fn drop(&mut self) {
        let _ = self.inbox.send(Inbound::Command(Command::Shutdown));
    }
}

/// Reads the state of a companion and sends it commands, without owning it: dropping a
/// link does not shut the companion down.
#[derive(Clone)]
pub struct CompanionLink {
    inbox: Sender<Inbound>,
    shared: Arc<Mutex<Arc<ChatState>>>,
}

impl CompanionLink {
    /// The latest snapshot; cheap, it clones an `Arc`.
    pub fn state(&self) -> Arc<ChatState> {
        Arc::clone(&lock(&self.shared))
    }

    pub fn send(&self, command: Command) {
        let _ = self.inbox.send(Inbound::Command(command));
    }
}

/// Everything the controller thread waits for, in one queue.
enum Inbound {
    Command(Command),
    /// `generation` names the helper process that sent it; older ones are ignored.
    Helper {
        generation: u64,
        received: Received,
    },
}

/// Publishes snapshots: changes are made under the lock with `Arc::make_mut`, and the lock
/// is never held for anything else.
struct Publisher {
    shared: Arc<Mutex<Arc<ChatState>>>,
    signals: async_channel::Sender<Signal>,
}

impl Publisher {
    fn snapshot(&self) -> Arc<ChatState> {
        Arc::clone(&lock(&self.shared))
    }

    fn update(&self, change: impl FnOnce(&mut ChatState)) {
        {
            let mut shared = lock(&self.shared);
            change(Arc::make_mut(&mut shared));
        }
        // An error means the UI is gone.
        let _ = self.signals.try_send(Signal::Changed);
    }
}

fn run(
    config: CompanionConfig,
    publisher: Publisher,
    inbox_sender: Sender<Inbound>,
    inbox: Receiver<Inbound>,
) {
    match load(&config) {
        Ok((project, state)) => {
            publisher.update(|shared| *shared = state);
            let mut controller = Controller {
                config,
                project,
                publisher,
                inbox,
                inbox_sender,
                queue: VecDeque::new(),
                client: None,
                generation: 0,
                launch: None,
                hello: None,
                recap: false,
                permission: None,
                waiting_permissions: VecDeque::new(),
                turn_mode: PermissionMode::Ask,
                closing: false,
                progress: TurnProgress::default(),
                tool_items: HashMap::new(),
                naming: HashMap::new(),
                reading: HashMap::new(),
                claim: None,
                starting_turn: false,
                opened_with: None,
                standing: None,
                next_queued: 1,
            };
            controller.connect();
            controller.serve();
        }
        Err(error) => {
            publisher.update(|state| {
                state.connection = Connection::Unavailable {
                    reason: format!("{error:#}"),
                    hint: String::new(),
                    can_retry: false,
                }
            });
            while let Ok(inbound) = inbox.recv() {
                if matches!(inbound, Inbound::Command(Command::Shutdown)) {
                    return;
                }
            }
        }
    }
}

/// Opens the project, settles takeovers that Tandem closed during when `config.recover` is
/// set, and loads the preferences, the task list and the task with its items and change
/// sets. The task is `config.task`, which must belong to the project, or else the selected
/// task (a new one when the project has none).
fn load(config: &CompanionConfig) -> Result<(Project, ChatState)> {
    let project = Project::open(&config.project)?;
    let recovery_problem = if config.recover {
        takeover::recover(&project, &config.store)
    } else {
        None
    };
    let key = project.key().to_owned();
    let mut store = lock(&config.store);
    let prefs = store.chat_prefs()?;
    let selected = match &config.task {
        Some(id) => Some(
            store
                .chat_task(id)?
                .filter(|task| task.project == key)
                .ok_or_else(|| anyhow!("That conversation no longer exists."))?,
        ),
        None => match store.selected_chat_task(&key)? {
            Some(id) => store.chat_task(&id)?,
            None => None,
        },
    };
    let task = match selected {
        Some(task) => task,
        None => match store.chat_tasks(&key)?.first() {
            Some(latest) => {
                let task = store
                    .chat_task(&latest.id)?
                    .context("A chat task disappeared while loading")?;
                store.select_chat_task(&key, &task.id)?;
                task
            }
            None => {
                let mut task = store.create_chat_task(&key)?;
                task.builder = prefs.last_builder;
                store.save_chat_task(&task)?;
                task
            }
        },
    };
    let items = store.chat_items(&task.id)?;
    let tasks = store.chat_tasks(&key)?;
    let change_sets = store.change_sets(&task.id)?;
    let guidance = guided::stored_guidance(&store, &task, &prefs);
    drop(store);
    let mut state = ChatState::starting();
    match guidance {
        Ok(guidance) => state.guidance = guidance,
        Err(error) => state.banner = Some(guided::guidance_load_error(&error)),
    }
    if recovery_problem.is_some() {
        state.banner = recovery_problem;
    }
    state.change_sets = change_sets;
    state.prefs = prefs;
    state.tasks = tasks;
    state.task = Some(task);
    state.items = items;
    Ok((project, state))
}

/// A helper request that failed: the helper's error code, if it sent one, and a message
/// for the user.
struct HelperError {
    code: Option<String>,
    message: String,
}

impl HelperError {
    fn local(message: impl Into<String>) -> HelperError {
        HelperError {
            code: None,
            message: message.into(),
        }
    }
}

impl From<WireError> for HelperError {
    fn from(error: WireError) -> HelperError {
        HelperError {
            code: Some(error.code),
            message: error.message,
        }
    }
}

/// A permission card waiting for the user.
struct PendingPermission {
    request: String,
    item: i64,
}

/// A name asked of Claude for a task after its first message.
struct PendingName {
    task: String,
    /// The title the task got at once; Claude's name replaces only this one.
    immediate: String,
}

/// A permission request that arrived while another card was waiting.
struct PermissionAsk {
    request: String,
    title: String,
    detail: String,
    command: Option<String>,
}

/// The controller's state on its own thread. The guided build's methods live in
/// `guided.rs`, the takeover's in `takeover.rs`.
pub(crate) struct Controller {
    config: CompanionConfig,
    pub(crate) project: Project,
    publisher: Publisher,
    inbox: Receiver<Inbound>,
    inbox_sender: Sender<Inbound>,
    /// Messages that arrived while a request waited for its reply, oldest first.
    queue: VecDeque<Inbound>,
    client: Option<HelperClient>,
    generation: u64,
    /// The launch of the current helper.
    launch: Option<Launch>,
    /// Set once the current helper answered `hello`.
    hello: Option<HelloData>,
    /// The next chat turn starts with a recap, because Claude lost the conversation.
    recap: bool,
    permission: Option<PendingPermission>,
    waiting_permissions: VecDeque<PermissionAsk>,
    /// The permission mode the running turn was started with; Ask after a fallback.
    turn_mode: PermissionMode,
    /// Set by Shutdown: new helper requests are refused instead of reaching the UI.
    pub(crate) closing: bool,
    /// What the running turn achieved so far.
    pub(crate) progress: TurnProgress,
    /// The active task's tool calls still waiting for their result: tool use id to the id
    /// of the chat item that shows the call.
    tool_items: HashMap<String, i64>,
    /// Names asked of Claude and not answered yet, by the id of their `name_task` command.
    naming: HashMap<u64, PendingName>,
    /// The jobs whose output was asked for, by the id of the request.
    reading: HashMap<u64, String>,
    /// The active task's claim on the project's `TurnGate`, held from just before a turn
    /// (or a takeover's snapshot) until the turn ends, and on while Claude Code works beyond
    /// it (`gate::works_beyond_turn`); `settle_claim` keeps it right.
    pub(crate) claim: Option<GateTicket>,
    /// True while `start_turn_with` sends a turn, so `settle_claim` leaves the claim it just
    /// took alone (a reopened session forgets its jobs meanwhile).
    starting_turn: bool,
    /// What the open session was launched with (`session_launch`); `None` without a helper.
    opened_with: Option<(bool, bool)>,
    /// The standing rules the helper has, from `open_session` or `set_standing`: the policy
    /// and permission mode for Claude Code's work outside a turn. `None` without a helper.
    standing: Option<(Policy, PermissionMode)>,
    /// The id of the next message queued while Claude works.
    next_queued: u64,
}

/// A banner for a failure: what didn't happen, then the error and its causes.
pub(crate) fn failure(summary: &str, error: impl std::fmt::Display) -> String {
    format!("{summary} Details: {error:#}")
}

impl Controller {
    pub(crate) fn snapshot(&self) -> Arc<ChatState> {
        self.publisher.snapshot()
    }

    pub(crate) fn update(&self, change: impl FnOnce(&mut ChatState)) {
        self.publisher.update(change);
    }

    pub(crate) fn set_banner(&self, text: impl Into<String>) {
        let text = text.into();
        self.update(|state| state.banner = Some(text));
    }

    pub(crate) fn with_store<T>(&self, work: impl FnOnce(&mut Store) -> Result<T>) -> Result<T> {
        work(&mut lock(&self.config.store))
    }

    /// The saved preferences. Another conversation may have changed them since this
    /// controller's snapshot, so every change starts from these, never from the snapshot.
    pub(crate) fn fresh_prefs(&self) -> ChatPrefs {
        self.with_store(|store| store.chat_prefs())
            .unwrap_or_else(|_| self.snapshot().prefs.clone())
    }

    /// Shows the saved preferences when they differ from the shown ones, and returns them.
    fn refresh_prefs(&self) -> ChatPrefs {
        let prefs = self.fresh_prefs();
        if self.snapshot().prefs != prefs {
            let shown = prefs.clone();
            self.update(|state| state.prefs = shown);
        }
        prefs
    }

    /// Claims the project's gate for a turn of the active task and holds the claim in
    /// `self.claim`; `false` when the gate refuses it (the banner says why). A turn keeps a
    /// claim that is already held; a `handover` (a takeover) always claims anew.
    pub(crate) fn claim_turn(&mut self, handover: bool) -> bool {
        if self.claim.is_some() && !handover {
            return true;
        }
        let Some(task) = self.snapshot().task.as_ref().map(|task| task.id.clone()) else {
            return false;
        };
        match self.config.gate.claim(&task, handover) {
            Ok(ticket) => {
                self.claim = Some(ticket);
                true
            }
            Err(message) => {
                self.set_banner(message);
                false
            }
        }
    }

    /// Keeps the claim, as a plain one, while Claude Code works in this conversation beyond
    /// a turn of Tandem's (`gate::works_beyond_turn`), and drops it once nothing that can
    /// change the project runs. Runs whenever a turn ends and whenever the jobs or a turn
    /// Claude Code started by itself change. When the gate refuses the claim (another
    /// conversation took over meanwhile), a turn Claude Code started by itself is stopped.
    pub(crate) fn settle_claim(&mut self) {
        if self.starting_turn {
            return;
        }
        let state = self.snapshot();
        if state.turn.is_some() || state.preparing_takeover {
            return;
        }
        if !gate::works_beyond_turn(&state) {
            self.claim = None;
            return;
        }
        if self.claim.as_ref().is_some_and(|ticket| !ticket.handover()) {
            return;
        }
        let Some(task) = state.task.as_ref().map(|task| task.id.clone()) else {
            self.claim = None;
            return;
        };
        match self.config.gate.claim(&task, false) {
            Ok(ticket) => self.claim = Some(ticket),
            Err(_) => {
                self.claim = None;
                if state.unprompted_turn.is_some() && !state.stopping {
                    self.set_banner(HANDOVER_STOPS_WORK);
                    self.stop();
                }
            }
        }
    }

    fn serve(&mut self) {
        loop {
            let inbound = match self.queue.pop_front() {
                Some(inbound) => inbound,
                None => match self.inbox.recv() {
                    Ok(inbound) => inbound,
                    Err(_) => Inbound::Command(Command::Shutdown),
                },
            };
            match inbound {
                Inbound::Command(Command::Shutdown) => {
                    self.shutdown();
                    return;
                }
                Inbound::Command(command) => self.command(command),
                Inbound::Helper {
                    generation,
                    received,
                } if generation == self.generation && self.client.is_some() => {
                    self.helper(received);
                }
                Inbound::Helper { .. } => {}
            }
        }
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::NewTask => self.new_task(),
            Command::SelectTask(id) => self.select_task(&id),
            Command::Send(message) => self.send_message(&message),
            Command::Stop => self.stop(),
            Command::StopJob(job) => self.stop_job(job),
            Command::ReadJobOutput(job) => self.read_job_output(job),
            Command::Permission { allow } => self.answer_permission(allow),
            Command::AnswerQuestion {
                request,
                answers,
                previews,
            } => self.answer_question(
                &request,
                ResponseBody::Question {
                    answers,
                    previews,
                    dismissed: false,
                },
            ),
            Command::DismissQuestion { request } => {
                self.answer_question(&request, ResponseBody::dismissed_question())
            }
            Command::SetModel(value) => self.set_model(value),
            Command::SetEffort(value) => self.set_effort(value),
            Command::SetUseMySetup(value) => self.set_use_my_setup(value),
            Command::SetPermissionMode(mode) => self.set_permission_mode(mode),
            Command::SetBuilder(builder) => self.set_builder(builder),
            Command::ChooseGuided => self.choose_guided(),
            Command::GuideStep => self.guide_step(),
            Command::CheckMyWork => self.check_my_work(),
            Command::SetHelpLevel { language, level } => self.set_help_level(&language, level),
            Command::Takeover { request, saved } => self.take_over(request, &saved),
            Command::Keep { change_set, path } => self.keep(&change_set, path.as_deref()),
            Command::Undo { change_set, path } => self.undo(&change_set, path.as_deref()),
            Command::CommitWork { push } => self.commit_work(push),
            Command::CloseTask => self.close_task(),
            Command::RefreshUsage => self.refresh_usage(),
            Command::RefreshPrefs => {
                self.refresh_prefs();
                self.send_standing();
            }
            Command::SetWhileWorking(choice) => self.set_while_working(choice),
            Command::UnqueueMessage(id) => self.unqueue(id),
            Command::ResumeQueue => self.resume_queue(),
            Command::Reconnect => {
                if self.snapshot().turn.is_none() {
                    self.connect();
                }
            }
            Command::Suspend => self.suspend(),
            // `serve` ends the loop on Shutdown before it gets here.
            Command::Shutdown => {}
        }
    }

    // ----- Connection -----

    fn connect(&mut self) {
        self.drop_client();
        self.update(|state| state.connection = Connection::Starting);
        if self.config.offline {
            self.update(|state| {
                state.connection = Connection::Unavailable {
                    reason: OFFLINE_REASON.into(),
                    hint: OFFLINE_HINT.into(),
                    can_retry: false,
                }
            });
            return;
        }
        let launch = match self.config.launch.clone() {
            Some(launch) => launch,
            None => match Launch::discover() {
                Ok(launch) => launch,
                Err(error) => {
                    self.update(|state| {
                        state.connection = Connection::Unavailable {
                            reason: format!("{error:#}"),
                            hint: String::new(),
                            can_retry: retry_helps(&error),
                        }
                    });
                    return;
                }
            },
        };
        let install = install_info(&launch);
        self.generation += 1;
        let generation = self.generation;
        let sender = self.inbox_sender.clone();
        let sink = Box::new(move |received| {
            let _ = sender.send(Inbound::Helper {
                generation,
                received,
            });
        });
        match HelperClient::spawn(&launch, sink) {
            Ok(client) => self.client = Some(client),
            Err(error) => {
                self.update(|state| {
                    state.install = install;
                    state.connection = Connection::Failed {
                        message: format!("{error:#}"),
                    };
                });
                return;
            }
        }
        self.launch = Some(launch);
        self.update(|state| state.install = install);

        let hello = match self
            .request(|id| Outgoing::Hello { id }, HELLO_TIMEOUT)
            .and_then(|data| {
                serde_json::from_value::<HelloData>(data)
                    .map_err(|_| HelperError::local(UNEXPECTED_REPLY))
            }) {
            Ok(hello) => hello,
            Err(error) => return self.fail(error.message),
        };
        if hello.protocol != PROTOCOL_VERSION {
            self.drop_client();
            let reason = format!(
                "The Claude helper speaks protocol {}; this Tandem needs {PROTOCOL_VERSION}.",
                hello.protocol
            );
            self.update(|state| {
                state.connection = Connection::Unavailable {
                    reason,
                    hint: PROTOCOL_HINT.into(),
                    can_retry: false,
                }
            });
            return;
        }
        self.hello = Some(hello);
        self.open_session();
    }

    /// Opens the Claude session of the active task: resumed when it was used before, new
    /// otherwise. A conversation that cannot be resumed is replaced by a fresh session once.
    /// Whenever the task has a conversation that its session never saw, the next turn
    /// carries a recap.
    fn open_session(&mut self) {
        let mut retried = false;
        loop {
            let state = self.snapshot();
            let Some(task) = state.task.clone() else {
                return;
            };
            self.recap = !task.session_started
                && state.items.iter().any(|item| {
                    matches!(
                        item.kind,
                        ItemKind::User { .. } | ItemKind::Assistant { .. }
                    )
                });
            let (session_id, resume) = if task.session_started {
                (None, Some(task.session_id.clone()))
            } else {
                (Some(task.session_id.clone()), None)
            };
            let launched = session_launch(&state.prefs);
            let open = OpenSession {
                cwd: self.project.key().to_owned(),
                session_id,
                resume,
                use_my_setup: state.prefs.use_my_setup,
                model: state.prefs.model.clone(),
                effort: state.prefs.effort.clone(),
                permission_mode: state.prefs.permission_mode,
                policy: standing_policy(task.builder),
                system_append: prompts::SYSTEM_APPEND.to_owned(),
            };
            let standing = (open.policy, open.permission_mode);
            match self.request(|id| Outgoing::OpenSession { id, open }, OPEN_TIMEOUT) {
                Ok(data) => {
                    self.standing = Some(standing);
                    return self.session_opened(data, launched);
                }
                Err(error) if error.code.as_deref() == Some("resume_failed") && !retried => {
                    retried = true;
                    let mut task = task;
                    task.session_id = new_id();
                    task.session_started = false;
                    self.save_task(task);
                }
                Err(error) => return self.fail(error.message),
            }
        }
    }

    /// `launched` is what the session was opened with (`session_launch`).
    fn session_opened(&mut self, data: Value, launched: (bool, bool)) {
        let Ok(session) = serde_json::from_value::<SessionData>(data) else {
            return self.fail(UNEXPECTED_REPLY.into());
        };
        self.opened_with = Some(launched);
        if !session.auth.ok {
            let connection = if session.auth.reason.as_deref() == Some("signed_out") {
                Connection::SignedOut {
                    hint: sign_in_hint(
                        self.launch
                            .as_ref()
                            .and_then(|launch| launch.helper.as_ref()),
                    ),
                }
            } else {
                Connection::Refused {
                    reason: session.auth.detail.unwrap_or_else(|| {
                        "This Claude account cannot be used with Tandem.".into()
                    }),
                }
            };
            self.update(|state| state.connection = connection);
            return;
        }
        let claude_code = session
            .claude_code_version
            .or_else(|| self.hello.as_ref().map(|hello| hello.claude_code.clone()))
            .unwrap_or_default();
        let subscription = session
            .account
            .subscription
            .unwrap_or_else(|| "Claude subscription".into());
        let mut prefs = self.fresh_prefs();
        let stale = prefs.model != DEFAULT_MODEL
            && !session
                .models
                .iter()
                .any(|model| model.value == prefs.model);
        if stale {
            prefs.model = DEFAULT_MODEL.into();
            prefs.effort = None;
            self.save_prefs(&prefs);
        }
        let models = session.models;
        let commands = session.commands;
        self.update(|state| {
            state.connection = Connection::Ready {
                subscription,
                claude_code,
            };
            state.models = models;
            state.commands = commands;
            state.prefs = prefs;
            if stale {
                state.banner = Some(STALE_MODEL.into());
            }
        });
    }

    /// Closes the current session and opens the active task's one, when the helper is up.
    fn reopen_session(&mut self) {
        if self.client.is_none() || self.hello.is_none() {
            return;
        }
        // Opening a session replaces any open one, so a failed close changes nothing.
        let _ = self.request(|id| Outgoing::CloseSession { id }, COMMAND_TIMEOUT);
        self.forget_jobs();
        self.open_session();
    }

    /// Closes the session and the helper of an idle conversation; `Reconnect` resumes it.
    /// A conversation where Claude works (a turn, or work it started), waits for the user (a
    /// permission or Claude's questions) or prepares a takeover stays open.
    fn suspend(&mut self) {
        let state = self.snapshot();
        if claude_works(&state) || waits_for_user(&state) || state.preparing_takeover {
            return;
        }
        if let Some(client) = &self.client {
            let _ = client.command(|id| Outgoing::CloseSession { id });
            let _ = client.command(|id| Outgoing::Shutdown { id });
        }
        self.drop_client();
        self.update(|state| state.connection = Connection::Suspended);
    }

    /// Asks the helper to fetch the plan's usage now. The reply is not waited for, so the
    /// controller never stops for it (an unread reply is dropped in `helper`); new figures
    /// come as a `limits` event. Without a ready session there is nothing to fetch.
    fn refresh_usage(&self) {
        if !matches!(self.snapshot().connection, Connection::Ready { .. }) {
            return;
        }
        if let Some(client) = &self.client {
            let _ = client.command(|id| Outgoing::RefreshUsage { id });
        }
    }

    /// Asks the helper to stop one job. The reply is not waited for (an unread reply is
    /// dropped in `helper`); the job leaves `ChatState::jobs` when Claude Code reports it
    /// stopped.
    fn stop_job(&self, job: String) {
        if !matches!(self.snapshot().connection, Connection::Ready { .. }) {
            return;
        }
        if let Some(client) = &self.client {
            let _ = client.command(|id| Outgoing::StopJob { id, job });
        }
    }

    /// Asks for the output of job `job`. The reply is not waited for; `helper` puts it in
    /// `ChatState::job_output`. A read of the same job still waiting is not repeated.
    fn read_job_output(&mut self, job: String) {
        if !matches!(self.snapshot().connection, Connection::Ready { .. })
            || self.reading.values().any(|pending| *pending == job)
        {
            return;
        }
        if let Some(client) = &self.client
            && let Ok(id) = client.command(|id| Outgoing::ReadJobOutput {
                id,
                job: job.clone(),
            })
        {
            self.reading.insert(id, job);
        }
    }

    /// The helper's answer to a `read_job_output`.
    fn job_output_read(&mut self, job: String, ok: bool, data: Value, error: Option<WireError>) {
        let output = match (ok, serde_json::from_value::<JobOutputData>(data)) {
            (true, Ok(data)) => JobOutput {
                job,
                text: data.output,
                truncated: data.truncated,
                error: None,
            },
            (true, Err(_)) => JobOutput {
                job,
                text: String::new(),
                truncated: false,
                error: Some(OUTPUT_UNREADABLE.into()),
            },
            (false, _) => JobOutput {
                job,
                text: String::new(),
                truncated: false,
                error: Some(error.map_or_else(|| OUTPUT_UNREADABLE.into(), |error| error.message)),
            },
        };
        self.update(|state| state.job_output = Some(output));
    }

    /// The connection failed. A helper that already stopped is reported by its `Closed`
    /// message instead, which carries the end of its stderr.
    fn fail(&mut self, message: String) {
        self.update(|state| state.connection = Connection::Failed { message });
        if !self.closed_queued() {
            self.drop_client();
        }
    }

    fn closed_queued(&self) -> bool {
        self.queue.iter().any(|inbound| {
            matches!(inbound, Inbound::Helper { generation, received: Received::Closed { .. } }
                if *generation == self.generation)
        })
    }

    fn drop_client(&mut self) {
        if let Some(mut client) = self.client.take() {
            client.shutdown();
        }
        // Whatever the old helper still sends is ignored.
        self.generation += 1;
        self.hello = None;
        self.opened_with = None;
        self.standing = None;
        // The next helper numbers its commands from 1 again, so the names asked of this one
        // are forgotten.
        self.naming.clear();
        self.reading.clear();
        self.forget_jobs();
    }

    /// Forgets the jobs of a session that is gone: closing a session or its helper ends
    /// them in Claude Code. A turn Claude Code runs on its own ends with them.
    fn forget_jobs(&mut self) {
        self.update(|state| {
            state.jobs.clear();
            state.job_output = None;
        });
        self.end_unprompted_turn();
        self.settle_claim();
    }

    /// Sends a command and waits for its reply, queueing everything else that arrives
    /// meanwhile to be handled afterwards in arrival order.
    fn request(
        &mut self,
        build: impl FnOnce(u64) -> Outgoing,
        timeout: Duration,
    ) -> Result<Value, HelperError> {
        if self.closed_queued() {
            return Err(HelperError::local(HELPER_STOPPED));
        }
        if self
            .queue
            .iter()
            .any(|inbound| matches!(inbound, Inbound::Command(Command::Shutdown)))
        {
            return Err(HelperError::local(CLOSING));
        }
        let client = self
            .client
            .as_ref()
            .ok_or_else(|| HelperError::local(NOT_CONNECTED))?;
        let id = client
            .command(build)
            .map_err(|error| HelperError::local(format!("{error:#}")))?;
        let deadline = Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let Ok(inbound) = self.inbox.recv_timeout(remaining) else {
                return Err(HelperError::local(HELPER_TIMED_OUT));
            };
            match inbound {
                Inbound::Helper { generation, .. } if generation != self.generation => {}
                Inbound::Helper {
                    received:
                        Received::Frame(Incoming::Reply {
                            id: reply,
                            ok,
                            data,
                            error,
                        }),
                    ..
                } if reply == id => {
                    return if ok {
                        Ok(data)
                    } else {
                        Err(error.map_or_else(
                            || HelperError::local("The Claude helper refused the request."),
                            HelperError::from,
                        ))
                    };
                }
                closed @ Inbound::Helper {
                    received: Received::Closed { .. },
                    ..
                } => {
                    self.queue.push_back(closed);
                    return Err(HelperError::local(HELPER_STOPPED));
                }
                shutdown @ Inbound::Command(Command::Shutdown) => {
                    self.queue.push_back(shutdown);
                    return Err(HelperError::local(CLOSING));
                }
                other => self.queue.push_back(other),
            }
        }
    }

    /// Answers a helper request; an answer that cannot be sent becomes a short refusal so
    /// Claude is never left waiting.
    fn respond(&self, request: &str, body: ResponseBody) {
        let Some(client) = &self.client else {
            return;
        };
        let is_tool = matches!(body, ResponseBody::Tool { .. });
        if client.respond(request, body).is_err() && is_tool {
            let _ = client.respond(
                request,
                ResponseBody::Tool {
                    ok: false,
                    text: ANSWER_FAILED.into(),
                },
            );
        }
    }

    // ----- Helper messages -----

    fn helper(&mut self, received: Received) {
        match received {
            Received::Closed { error, stderr_tail } => self.helper_stopped(&stderr_tail, error),
            Received::Frame(Incoming::Event(event)) => self.event(event),
            Received::Frame(Incoming::Request { id, request }) if self.closing => {
                let refusal = match request {
                    HostRequest::Tool { .. } => ResponseBody::Tool {
                        ok: false,
                        text: CLOSING.into(),
                    },
                    HostRequest::Permission { .. } => ResponseBody::Permission { allow: false },
                    HostRequest::Question { .. } => ResponseBody::dismissed_question(),
                };
                self.respond(&id, refusal);
            }
            Received::Frame(Incoming::Request { id, request }) => match request {
                HostRequest::Tool { name, input } => {
                    let (ok, text) = match name.as_str() {
                        "propose_plan" => self.propose_plan(input),
                        "read_editor_buffer" => self.read_editor_buffer(&input),
                        "show_step" => self.show_step(input),
                        "report_check" => self.report_check(input),
                        "step_done" => self.step_done(input),
                        _ => (false, TOOL_UNAVAILABLE.to_owned()),
                    };
                    self.respond(&id, ResponseBody::Tool { ok, text });
                }
                HostRequest::Permission {
                    title,
                    detail,
                    command,
                    ..
                } => self.permission_requested(PermissionAsk {
                    request: id,
                    title,
                    detail,
                    command,
                }),
                HostRequest::Question { questions } => self.question_requested(id, questions),
            },
            // Claude's name for a task, or a job's output; any other reply has nobody waiting
            // for it any more.
            Received::Frame(Incoming::Reply {
                id,
                ok,
                data,
                error,
            }) => {
                if let Some(pending) = self.naming.remove(&id)
                    && ok
                {
                    self.task_named(pending, data);
                } else if let Some(job) = self.reading.remove(&id) {
                    self.job_output_read(job, ok, data, error);
                }
            }
        }
    }

    fn event(&mut self, event: Event) {
        match event {
            Event::TurnStarted { .. } | Event::Unknown => {}
            Event::QuestionCancelled { id } => self.question_cancelled(&id),
            Event::PermissionModeFallback { wanted, reason } => {
                self.permission_mode_fallback(wanted, &reason);
            }
            Event::TextDelta { text } => self.update(|state| {
                state
                    .streaming
                    .get_or_insert_with(String::new)
                    .push_str(&text)
            }),
            Event::AssistantText { text } => {
                let item = self.store_item(ItemKind::Assistant { text });
                self.update(|state| {
                    state.items.extend(item);
                    state.streaming = None;
                });
            }
            Event::Activity {
                kind,
                label,
                id,
                tool,
                parent,
                detail,
            } => self.tool_call(ItemKind::Activity {
                kind: ActivityKind::from_wire(&kind),
                label,
                id,
                tool,
                parent,
                detail,
                result: None,
            }),
            Event::ToolResult {
                id,
                output,
                is_error,
                truncated,
            } => self.tool_result(
                &id,
                ToolResult {
                    output,
                    is_error,
                    truncated,
                },
            ),
            Event::Jobs { jobs } => {
                self.update(|state| state.jobs = jobs);
                self.settle_claim();
            }
            Event::SubagentText { parent, kind, text } => {
                if parent.is_empty() || text.trim().is_empty() || kind == SubagentKind::Other {
                    return;
                }
                self.update(|state| {
                    let at = state.items.len();
                    let entries = state.subagents.entry(parent).or_default();
                    // Claude Code may send a prompt twice; the first one stays.
                    if kind == SubagentKind::Prompt
                        && entries
                            .iter()
                            .any(|entry| entry.kind == SubagentKind::Prompt)
                    {
                        return;
                    }
                    entries.push(SubagentEntry { kind, text, at });
                });
            }
            Event::UnpromptedTurnStarted => {
                self.update(|state| {
                    state.unprompted_turn.get_or_insert_with(now_ms);
                });
                self.settle_claim();
            }
            Event::UnpromptedTurnFinished => self.end_unprompted_turn(),
            Event::Progress { state, tool } => self.update(|chat| {
                if chat.turn.is_some() || chat.unprompted_turn.is_some() {
                    chat.progress = Some(Progress { state, tool });
                }
            }),
            Event::UsageContext {
                used: Some(used),
                max: Some(max),
                percent,
                model,
                categories,
                auto_compact_at,
            } if max > 0 => self.update(|chat| {
                chat.usage.context = Some(ContextUsage {
                    used,
                    max,
                    // `used` and `max` are whole token counts, well inside f64's exact range.
                    percent: percent.unwrap_or(used as f64 * 100.0 / max as f64),
                });
                if model.is_some() {
                    chat.usage.model = model;
                }
                // A figure without categories (a live one, or from an older helper) keeps the
                // last ones.
                if let Some(rows) = categories {
                    chat.usage.context_categories =
                        crate::state::ContextCategories::from_wire(max, &rows, auto_compact_at);
                }
            }),
            Event::UsageContext { .. } => {}
            Event::Cache {
                at_ms: Some(at_ms),
                ttl,
            } => self.update(|chat| {
                chat.usage.cache = Some(CacheState::from_wire(at_ms, ttl.as_deref()));
            }),
            Event::Cache { .. } => {}
            Event::Limits {
                five_hour,
                seven_day,
                scoped,
                ..
            } => self.update(|chat| {
                chat.usage.merge_limits(
                    five_hour.as_ref().map(LimitWindow::from),
                    seven_day.as_ref().map(LimitWindow::from),
                    scoped
                        .into_iter()
                        .map(|limit| {
                            let window = LimitWindow {
                                pct: limit.pct,
                                resets_at_s: limit.resets_at,
                            };
                            (limit.name, window)
                        })
                        .collect(),
                );
            }),
            Event::SessionInfo { model } => {
                if model.is_some() {
                    self.update(|chat| chat.usage.model = model);
                }
            }
            Event::Commands { commands } => self.update(|state| state.commands = commands),
            Event::Notice { text } => self.append_item(ItemKind::Notice { text }),
            Event::AuthRefused { detail, .. } => {
                let turn = self.snapshot().turn.clone();
                if let Some(kind) = &turn {
                    self.settle_takeover(kind, TurnStatus::Error);
                }
                self.end_turn(None);
                if let Some(kind) = turn {
                    self.after_turn(kind, TurnStatus::Error);
                }
                self.pause_queue();
                self.drop_client();
                self.update(|state| state.connection = Connection::Refused { reason: detail });
            }
            Event::PermissionCancelled { id } => self.permission_cancelled(&id),
            Event::TurnFinished { status, error, .. } => {
                let Some(kind) = self.snapshot().turn.clone() else {
                    return;
                };
                self.settle_takeover(&kind, status);
                match status {
                    TurnStatus::Completed => self.end_turn(None),
                    TurnStatus::Interrupted => self.end_turn(Some(STOPPED_NOTICE.into())),
                    TurnStatus::Error => self.end_turn_with_error(error),
                }
                self.after_turn(kind, status);
                if status == TurnStatus::Error {
                    self.pause_queue();
                }
                self.drain_queue();
            }
            Event::SessionClosed { reason } => {
                let tail = self
                    .client
                    .as_ref()
                    .map(HelperClient::stderr_tail)
                    .unwrap_or_default();
                self.helper_stopped(&tail, Some(reason).filter(|reason| !reason.is_empty()));
            }
        }
    }

    /// Shows a tool call and remembers its item, so its result can be added when it comes.
    fn tool_call(&mut self, kind: ItemKind) {
        let tool_use = match &kind {
            ItemKind::Activity { id, .. } => id.clone(),
            _ => None,
        };
        if let Some(item) = self.store_item(kind) {
            if let Some(tool_use) = tool_use {
                self.tool_items.insert(tool_use, item.id);
            }
            self.update(|state| state.items.push(item));
        }
    }

    /// Adds a result to the item of its tool call, saved and shown. A result for a call
    /// this task did not show is ignored.
    fn tool_result(&mut self, tool_use: &str, result: ToolResult) {
        let Some(item_id) = self.tool_items.remove(tool_use) else {
            return;
        };
        let state = self.snapshot();
        let Some(mut kind) = state
            .items
            .iter()
            .find(|item| item.id == item_id)
            .map(|item| item.kind.clone())
        else {
            return;
        };
        let ItemKind::Activity { result: slot, .. } = &mut kind else {
            return;
        };
        *slot = Some(result);
        if let Err(error) = self.with_store(|store| store.update_chat_item(item_id, &kind)) {
            self.set_banner(failure(
                "Couldn’t save the chat, so its latest messages may be missing after a restart.",
                &error,
            ));
        }
        self.update(|state| {
            if let Some(item) = state.items.iter_mut().find(|item| item.id == item_id) {
                item.kind = kind;
            }
        });
    }

    /// Ends the running turn: drops streaming text and progress, marks an unanswered
    /// permission card denied, drops a pending question and appends `notice` when given.
    /// Tool calls still waiting for a result keep none. The gate claim goes, unless Claude
    /// Code works on beyond the turn (`settle_claim`).
    fn end_turn(&mut self, notice: Option<String>) {
        if !gate::works_beyond_turn(&self.snapshot()) {
            // Before the shown turn ends, so whoever sees it end finds the claim gone.
            self.claim = None;
        }
        self.deny_permissions(false);
        self.dismiss_question(false);
        let item = notice.and_then(|text| self.store_item(ItemKind::Notice { text }));
        self.update(|state| {
            state.streaming = None;
            state.turn = None;
            state.stopping = false;
            state.progress = None;
            state.turn_started_ms = None;
            state.items.extend(item);
        });
        self.settle_claim();
    }

    /// Ends Claude Code's own turn. Unless a turn of Tandem's runs too, what the running turn
    /// showed goes, as at the end of a turn, and a turn the user stopped says so.
    fn end_unprompted_turn(&mut self) {
        let state = self.snapshot();
        if state.unprompted_turn.is_none() {
            return;
        }
        if state.turn.is_some() {
            return self.update(|state| state.unprompted_turn = None);
        }
        self.deny_permissions(false);
        self.dismiss_question(false);
        let notice = if state.stopping {
            self.store_item(ItemKind::Notice {
                text: STOPPED_NOTICE.into(),
            })
        } else {
            None
        };
        self.update(|state| {
            state.unprompted_turn = None;
            state.streaming = None;
            state.stopping = false;
            state.progress = None;
            state.items.extend(notice);
        });
        self.settle_claim();
        // A message sent during Claude Code's own turn waited for it.
        self.drain_queue();
    }

    fn end_turn_with_error(&mut self, error: Option<String>) {
        let text = error
            .filter(|error| !error.trim().is_empty())
            .unwrap_or_else(|| TURN_FAILED.into());
        self.end_turn(Some(text.clone()));
        self.set_banner(text);
    }

    /// The helper exited, or its Claude session ended on its own.
    fn helper_stopped(&mut self, stderr_tail: &str, error: Option<String>) {
        if let Some(kind) = self.snapshot().turn.clone() {
            self.settle_takeover(&kind, TurnStatus::Error);
            self.end_turn_with_error(None);
            self.after_turn(kind, TurnStatus::Error);
            self.pause_queue();
        }
        let detail = stderr_tail
            .lines()
            .rev()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .map(str::to_owned)
            .or(error);
        let message = match detail {
            Some(detail) => format!("{STOPPED_UNEXPECTEDLY} {detail}"),
            None => STOPPED_UNEXPECTEDLY.to_owned(),
        };
        self.drop_client();
        self.update(|state| state.connection = Connection::Failed { message });
    }

    // ----- Tools -----

    fn propose_plan(&mut self, input: Value) -> (bool, String) {
        let state = self.snapshot();
        if state.turn == Some(TurnKind::Agent) {
            return (false, AGENT_NO_PLAN.into());
        }
        let Some(mut task) = state.task.clone() else {
            return (false, PLAN_LOCKED.into());
        };
        if !matches!(task.phase, Phase::Discuss | Phase::Plan) || state.turn != Some(TurnKind::Chat)
        {
            return (false, PLAN_LOCKED.into());
        }
        let plan = serde_json::from_value::<Plan>(input)
            .map_err(|error| anyhow!("The plan does not have the expected fields: {error}."))
            .and_then(Plan::normalized);
        let plan = match plan {
            Ok(plan) => plan,
            Err(error) => return (false, format!("{error:#}")),
        };
        task.plan = Some(plan.clone());
        task.phase = Phase::Plan;
        self.save_task(task);
        self.append_item(ItemKind::Plan { plan });
        (true, PLAN_SHOWN.into())
    }

    fn read_editor_buffer(&self, input: &Value) -> (bool, String) {
        let raw = input
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let Ok(path) = normalized_relative(Path::new(raw)) else {
            return (false, PATH_OUTSIDE.into());
        };
        let buffer = match self.ask_host(HostQuestion::ReadBuffer { path: path.clone() }) {
            Some(HostAnswer::Buffer(buffer)) => buffer,
            _ => None,
        };
        match buffer {
            Some(BufferText { text, dirty: true }) => {
                (true, format!("Unsaved editor contents of {path}:\n{text}"))
            }
            Some(BufferText { text, dirty: false }) => {
                (true, format!("Editor contents of {path} (saved):\n{text}"))
            }
            None => match self.project.open_document(&path, false) {
                Ok(document) => (
                    true,
                    format!("Saved contents of {path}:\n{}", document.text),
                ),
                Err(error) => (false, format!("Cannot read {path}: {error:#}")),
            },
        }
    }

    /// Asks the UI thread and waits up to 5 s; no answer counts as "nothing open".
    pub(crate) fn ask_host(&self, question: HostQuestion) -> Option<HostAnswer> {
        let (reply, answer) = mpsc::sync_channel(1);
        self.publisher
            .signals
            .try_send(Signal::Host(HostAsk { question, reply }))
            .ok()?;
        answer.recv_timeout(HOST_TIMEOUT).ok()
    }

    // ----- Permissions -----

    fn permission_requested(&mut self, ask: PermissionAsk) {
        if self.mode_in_force() == PermissionMode::Bypass {
            // Bypass shows no card. The helper already allows these itself; this is the last
            // gate before the UI.
            return self.respond(&ask.request, ResponseBody::Permission { allow: true });
        }
        if self.permission.is_some() {
            self.waiting_permissions.push_back(ask);
        } else {
            self.show_permission(ask);
        }
    }

    fn show_permission(&mut self, ask: PermissionAsk) {
        let kind = ItemKind::Permission {
            title: ask.title,
            detail: ask.detail,
            command: ask.command,
            allowed: None,
        };
        let Some(item) = self.store_item(kind) else {
            // A card that cannot be shown cannot be allowed.
            self.respond(&ask.request, ResponseBody::Permission { allow: false });
            return;
        };
        self.permission = Some(PendingPermission {
            request: ask.request,
            item: item.id,
        });
        self.update(|state| {
            state.pending_permission = Some(item.id);
            state.items.push(item);
        });
    }

    fn show_next_permission(&mut self) {
        if let Some(next) = self.waiting_permissions.pop_front() {
            self.show_permission(next);
        }
    }

    fn answer_permission(&mut self, allow: bool) {
        let Some(pending) = self.permission.take() else {
            return;
        };
        self.respond(&pending.request, ResponseBody::Permission { allow });
        self.decide_permission(pending.item, allow);
        self.show_next_permission();
    }

    fn permission_cancelled(&mut self, request: &str) {
        if self
            .permission
            .as_ref()
            .is_some_and(|pending| pending.request == request)
        {
            if let Some(pending) = self.permission.take() {
                self.decide_permission(pending.item, false);
            }
            self.show_next_permission();
        } else {
            self.waiting_permissions
                .retain(|ask| ask.request != request);
        }
    }

    /// Denies the card on screen and every waiting request, telling the helper when
    /// `respond` is set.
    fn deny_permissions(&mut self, respond: bool) {
        let waiting: Vec<PermissionAsk> = self.waiting_permissions.drain(..).collect();
        if let Some(pending) = self.permission.take() {
            if respond {
                self.respond(&pending.request, ResponseBody::Permission { allow: false });
            }
            self.decide_permission(pending.item, false);
        }
        if respond {
            for ask in waiting {
                self.respond(&ask.request, ResponseBody::Permission { allow: false });
            }
        }
    }

    /// Records the answer on the Permission item and clears `pending_permission`.
    fn decide_permission(&mut self, item_id: i64, allow: bool) {
        let state = self.snapshot();
        let decided =
            state
                .items
                .iter()
                .find(|item| item.id == item_id)
                .and_then(|item| match &item.kind {
                    ItemKind::Permission {
                        title,
                        detail,
                        command,
                        ..
                    } => Some(ItemKind::Permission {
                        title: title.clone(),
                        detail: detail.clone(),
                        command: command.clone(),
                        allowed: Some(allow),
                    }),
                    _ => None,
                });
        if let Some(kind) = &decided
            && let Err(error) = self.with_store(|store| store.update_chat_item(item_id, kind))
        {
            self.set_banner(failure(
                "Couldn’t save the chat, so its latest messages may be missing after a restart.",
                &error,
            ));
        }
        self.update(|state| {
            if let Some(kind) = decided
                && let Some(item) = state.items.iter_mut().find(|item| item.id == item_id)
            {
                item.kind = kind;
            }
            state.pending_permission = None;
        });
    }

    // ----- Questions -----

    /// Shows Claude's questions. A call with none, or one that comes while other questions
    /// wait, is dismissed at once: the dialog shows one call's questions at a time.
    fn question_requested(&mut self, request: String, questions: Vec<UserQuestion>) {
        if questions.is_empty() || self.snapshot().pending_question.is_some() {
            return self.respond(&request, ResponseBody::dismissed_question());
        }
        self.update(|state| state.pending_question = Some(PendingQuestion { request, questions }));
    }

    /// Sends the user's answer to the pending question `request`. An answer to a question
    /// that no longer waits is dropped.
    fn answer_question(&mut self, request: &str, body: ResponseBody) {
        if self.question_waits(request) {
            self.respond(request, body);
            self.update(|state| state.pending_question = None);
        }
    }

    /// Claude Code withdrew question `request`, as when the turn was interrupted.
    fn question_cancelled(&mut self, request: &str) {
        if self.question_waits(request) {
            self.update(|state| state.pending_question = None);
        }
    }

    /// Clears the pending question, and dismisses it to the helper when `respond` is set.
    fn dismiss_question(&mut self, respond: bool) {
        let Some(pending) = self.snapshot().pending_question.clone() else {
            return;
        };
        if respond {
            self.respond(&pending.request, ResponseBody::dismissed_question());
        }
        self.update(|state| state.pending_question = None);
    }

    fn question_waits(&self, request: &str) -> bool {
        self.snapshot()
            .pending_question
            .as_ref()
            .is_some_and(|pending| pending.request == request)
    }

    // ----- Commands -----

    fn send_message(&mut self, message: &UserMessage) {
        // The message tells Claude what the permission mode allows, so it follows the
        // saved mode, as the turn does.
        let prefs = self.refresh_prefs();
        let state = self.snapshot();
        let text = message.text.trim();
        let problem = if !matches!(state.connection, Connection::Ready { .. }) {
            Some(NOT_CONNECTED)
        } else if state.task.is_none() {
            Some("There is no conversation to send this to.")
        } else if text.is_empty() && message.attachments.is_empty() {
            Some("Type a message.")
        } else if text.chars().count() > MAX_MESSAGE_CHARS {
            Some("That message is too long: the limit is 100,000 characters.")
        } else if message.attachments.len() > MAX_ATTACHMENTS {
            Some(TOO_MANY)
        } else {
            None
        };
        if let Some(problem) = problem {
            return self.set_banner(problem);
        }
        if state.turn.is_some() || state.unprompted_turn.is_some() || state.preparing_takeover {
            let message = UserMessage {
                text: text.to_owned(),
                attachments: message.attachments.clone(),
            };
            return match send_action(&state, prefs.while_working, text) {
                SendAction::Steer => self.steer(message),
                _ => self.enqueue(message),
            };
        }
        self.start_message(message);
    }

    /// Sends a checked message while Claude is idle: a chat turn, or the answer that a
    /// paused takeover waits for.
    fn start_message(&mut self, message: &UserMessage) {
        // A message from the queue follows the prefs saved while it waited.
        self.refresh_prefs();
        let state = self.snapshot();
        let text = message.text.trim();
        let Some(mut task) = state.task.clone() else {
            return;
        };
        if task.phase == Phase::Build && task.mode == Mode::Takeover {
            // Claude paused a takeover of the remaining steps to ask something.
            return self.continue_takeover(&UserMessage {
                text: text.to_owned(),
                attachments: message.attachments.clone(),
            });
        }
        if !self.claim_turn(false) {
            return;
        }
        let (kind, policy) = chat_turn(&task);
        let prompt = match kind {
            TurnKind::Agent => prompts::agent(&task, &state.items, text, self.recap),
            _ => prompts::with_permissions(
                prompts::chat(&task, &state.items, text, self.recap),
                state.prefs.permission_mode,
            ),
        };
        self.append_item(ItemKind::User {
            text: text.to_owned(),
            attachments: message.attachments.clone(),
        });
        let mut naming = None;
        // Files sent alone leave the task to be named by the first message with text.
        if is_untitled(&task.title) && !text.is_empty() {
            task.title = title_from(text.lines().next().unwrap_or(text));
            naming = Some(PendingName {
                task: task.id.clone(),
                immediate: task.title.clone(),
            });
            self.save_task(task);
        }
        self.start_turn_with(kind, prompt, policy, message.paths());
        if let Some(pending) = naming {
            self.request_name(pending, text);
        }
    }

    /// Gives a message sent while Claude works to the running turn; Claude reads it at its
    /// next step. A message the turn can no longer take waits in the queue.
    fn steer(&mut self, message: UserMessage) {
        let steer = Steer {
            text: message.text.clone(),
            attachments: message.paths(),
        };
        match self.request(|id| Outgoing::Steer { id, steer }, COMMAND_TIMEOUT) {
            // The message shows at once; Claude reads it at its next step.
            Ok(_) => self.append_item(ItemKind::User {
                text: message.text,
                attachments: message.attachments,
            }),
            // The file cannot be read or the frame is wrong: sending it later fails the same
            // way.
            Err(error) if matches!(error.code.as_deref(), Some("attachment" | "bad_request")) => {
                self.set_banner(error.message)
            }
            // The turn ended meanwhile, or the helper could not take it: it waits for the
            // next turn.
            Err(_) => self.enqueue(message),
        }
    }

    /// Puts a message sent while Claude works at the end of the queue. Queueing resumes a
    /// paused queue.
    fn enqueue(&mut self, message: UserMessage) {
        let id = self.next_queued;
        self.next_queued += 1;
        self.update(|state| {
            state.queued.push(QueuedMessage { id, message });
            state.queue_paused = false;
        });
    }

    /// Sends the oldest queued message once Claude is idle and ready, unless the queue is
    /// paused or Tandem is closing.
    fn drain_queue(&mut self) {
        let state = self.snapshot();
        if self.closing
            || state.queue_paused
            || state.turn.is_some()
            || state.unprompted_turn.is_some()
            || state.preparing_takeover
            || state.pending_permission.is_some()
            || !matches!(state.connection, Connection::Ready { .. })
        {
            return;
        }
        let Some(next) = state.queued.first().cloned() else {
            return;
        };
        let shown = state.items.len();
        self.update(|state| {
            state.queued.remove(0);
        });
        self.start_message(&next.message);
        let after = self.snapshot();
        if after.turn.is_none() && !after.preparing_takeover {
            // Refused (the banner says why). A message the transcript did not take goes back
            // to the front; either way the queue waits for Send now.
            let back = after.items.len() == shown;
            self.update(|state| {
                if back {
                    state.queued.insert(0, next);
                }
                state.queue_paused = !state.queued.is_empty();
            });
        }
    }

    /// Stops the queue from sending until Send now or a new queued message; an empty
    /// queue stays unpaused.
    fn pause_queue(&self) {
        self.update(|state| state.queue_paused = !state.queued.is_empty());
    }

    /// Takes the queued message `id` out of the queue.
    fn unqueue(&mut self, id: u64) {
        self.update(|state| {
            state.queued.retain(|queued| queued.id != id);
            if state.queued.is_empty() {
                state.queue_paused = false;
            }
        });
    }

    /// "Send now": resumes the queue and sends its next message when Claude is idle.
    fn resume_queue(&mut self) {
        self.update(|state| state.queue_paused = false);
        self.drain_queue();
    }

    /// Asks Claude for a short name for the task that `text` began, without waiting: the
    /// reply comes back like any other frame and `task_named` applies it.
    fn request_name(&mut self, pending: PendingName, text: &str) {
        if !self.config.name_tasks {
            return;
        }
        let Some(client) = &self.client else {
            return;
        };
        let cwd = self.project.key().to_owned();
        let text = cut(text, NAME_SOURCE_CHARS).to_owned();
        if let Ok(id) = client.command(|id| Outgoing::NameTask { id, cwd, text }) {
            self.naming.insert(id, pending);
        }
    }

    /// Claude's name for a task replaces the title the task got at its first message,
    /// unless that title changed meanwhile. The task may no longer be the active one.
    fn task_named(&mut self, pending: PendingName, data: Value) {
        let Ok(NameData { title }) = serde_json::from_value(data) else {
            return;
        };
        let title = title_from(title.lines().next().unwrap_or_default());
        if title.is_empty() {
            return;
        }
        let state = self.snapshot();
        if let Some(task) = state.task.as_ref().filter(|task| task.id == pending.task) {
            if task.title == pending.immediate {
                let mut task = task.clone();
                task.title = title;
                self.save_task(task);
            }
            return;
        }
        let key = self.project.key().to_owned();
        let renamed = self.with_store(|store| {
            let Some(mut task) = store.chat_task(&pending.task)? else {
                return Ok(None);
            };
            if task.title != pending.immediate {
                return Ok(None);
            }
            task.title = title;
            store.save_chat_task(&task)?;
            store.chat_tasks(&key).map(Some)
        });
        match renamed {
            Ok(Some(tasks)) => self.update(|state| state.tasks = tasks),
            Ok(None) => {}
            Err(error) => self.set_banner(failure(
                "Couldn’t save this conversation’s progress.",
                &error,
            )),
        }
    }

    /// "Commit" or "Commit & push" on the Task complete card: a chat turn in which Claude
    /// commits the finished task's changes with git, and pushes them when `push` is set.
    /// It runs under the guided policy: in Ask and Auto Claude's edit tools stay closed, in
    /// Bypass they do not. Which files go into the commit rests on Claude following the
    /// prompt (stage the task's files by name, leave out unrelated and secret ones) and on
    /// the permission mode, which decides whether each git command asks first. A task
    /// without a plan has nothing to describe the commit with, so the banner says so.
    fn commit_work(&mut self, push: bool) {
        let state = self.snapshot();
        let Some(task) = state.task.as_ref().filter(|task| {
            task.phase == Phase::Done
                && !task.closed
                && state.turn.is_none()
                && matches!(state.connection, Connection::Ready { .. })
        }) else {
            return;
        };
        let Some(plan) = &task.plan else {
            return self.set_banner(NO_PLAN_TO_COMMIT);
        };
        if tandem_core::git::head_branch(&self.project.root).is_none() {
            return self.set_banner(NOT_A_REPOSITORY);
        }
        let unsaved = self.dirty_paths();
        let mut prompt = if self.recap {
            prompts::recap_block(task, &state.items)
        } else {
            String::new()
        };
        prompt.push_str(&prompts::commit(plan, push, &unsaved));
        self.append_item(ItemKind::user(if push { COMMIT_AND_PUSH } else { COMMIT }));
        self.start_turn(TurnKind::Chat, prompt, Policy::Guided);
    }

    /// "Close conversation" on the Task complete card: marks the finished task closed, which
    /// takes the card away. The task stays selected and its chat usable. Works without Claude.
    fn close_task(&mut self) {
        let state = self.snapshot();
        let Some(task) = state
            .task
            .as_ref()
            .filter(|task| task.phase == Phase::Done && !task.closed && state.turn.is_none())
        else {
            return;
        };
        let mut task = task.clone();
        task.closed = true;
        self.save_task(task);
        self.append_item(ItemKind::Notice {
            text: TASK_CLOSED.into(),
        });
    }

    /// Starts a turn; `false` when the project's gate or the helper refused it (the banner
    /// says why). The turn holds the task's claim on the gate, which it keeps when one is
    /// held already, as a takeover's is.
    pub(crate) fn start_turn(&mut self, kind: TurnKind, text: String, policy: Policy) -> bool {
        self.start_turn_with(kind, text, policy, Vec::new())
    }

    /// `start_turn` for a message with files attached: the helper reads the files at the
    /// absolute paths in `attachments` and gives them to Claude with `text`.
    pub(crate) fn start_turn_with(
        &mut self,
        kind: TurnKind,
        text: String,
        policy: Policy,
        attachments: Vec<String>,
    ) -> bool {
        if !self.claim_turn(false) {
            return false;
        }
        self.starting_turn = true;
        let started = self.send_turn(kind, text, policy, attachments);
        self.starting_turn = false;
        if !started {
            self.settle_claim();
        }
        started
    }

    /// Sends the turn under the claim `start_turn_with` took; `false` when the helper refused
    /// it (the banner says why).
    fn send_turn(
        &mut self,
        kind: TurnKind,
        text: String,
        policy: Policy,
        attachments: Vec<String>,
    ) -> bool {
        let mut prefs = self.refresh_prefs();
        // Another conversation switched Use my Claude Code setup, or switched to or from
        // Bypass: the session follows the saved prefs before the turn.
        if self
            .opened_with
            .is_some_and(|launched| launched != session_launch(&prefs))
        {
            self.reopen_session();
            // The reopened session may have replaced a model it no longer offers.
            prefs = self.snapshot().prefs.clone();
        }
        self.turn_mode = prefs.permission_mode;
        let turn = Turn {
            text,
            policy,
            model: prefs.model,
            effort: prefs.effort,
            permission_mode: prefs.permission_mode,
            attachments,
        };
        match self.request(|id| Outgoing::Turn { id, turn }, COMMAND_TIMEOUT) {
            Ok(_) => {
                self.recap = false;
                self.progress = TurnProgress::default();
                self.update(|state| {
                    state.turn = Some(kind);
                    state.banner = None;
                    // A takeover goes from preparing to running in one step.
                    state.preparing_takeover = false;
                    state.progress = None;
                    state.turn_started_ms = Some(now_ms());
                });
                if let Some(mut task) = self.snapshot().task.clone() {
                    task.session_started = true;
                    self.save_task(task);
                }
                true
            }
            Err(error) => {
                self.set_banner(error.message);
                false
            }
        }
    }

    /// Interrupts the running turn: Tandem's, or one Claude Code started on its own.
    fn stop(&mut self) {
        let state = self.snapshot();
        if (state.turn.is_none() && state.unprompted_turn.is_none()) || state.stopping {
            return;
        }
        self.pause_queue();
        self.deny_permissions(true);
        self.dismiss_question(true);
        self.update(|state| state.stopping = true);
        if let Err(error) = self.request(|id| Outgoing::Interrupt { id }, COMMAND_TIMEOUT)
            && !self.closed_queued()
        {
            self.update(|state| {
                state.stopping = false;
                state.banner = Some(error.message);
            });
        }
    }

    fn new_task(&mut self) {
        let state = self.snapshot();
        if state.turn.is_some() || state.items.is_empty() {
            return;
        }
        let key = self.project.key().to_owned();
        let builder = state.prefs.last_builder;
        let created = self.with_store(|store| {
            let mut task = store.create_chat_task(&key)?;
            task.builder = builder;
            store.save_chat_task(&task)?;
            Ok((task, store.chat_tasks(&key)?))
        });
        match created {
            Ok((task, tasks)) => self.switch_task(task, Vec::new(), tasks),
            Err(error) => self.set_banner(failure("Couldn’t start a new conversation.", &error)),
        }
    }

    fn select_task(&mut self, id: &str) {
        let state = self.snapshot();
        if state.turn.is_some() || state.task.as_ref().is_some_and(|task| task.id == id) {
            return;
        }
        let key = self.project.key().to_owned();
        let loaded = self.with_store(|store| {
            let task = store.chat_task(id)?.context("That task no longer exists")?;
            store.select_chat_task(&key, id)?;
            Ok((task, store.chat_items(id)?, store.chat_tasks(&key)?))
        });
        match loaded {
            Ok((task, items, tasks)) => self.switch_task(task, items, tasks),
            Err(error) => self.set_banner(failure("Couldn’t open that conversation.", &error)),
        }
    }

    fn switch_task(&mut self, task: ChatTask, items: Vec<ChatItem>, tasks: Vec<TaskSummary>) {
        self.permission = None;
        self.waiting_permissions.clear();
        self.tool_items.clear();
        self.update(|state| {
            state.task = Some(task);
            state.items = items;
            state.tasks = tasks;
            state.streaming = None;
            state.pending_permission = None;
            state.pending_question = None;
            state.banner = None;
            state.guidance = None;
            state.subagents.clear();
            state.usage.forget_session();
            state.queued.clear();
            state.queue_paused = false;
        });
        self.refresh_guidance();
        self.refresh_change_sets();
        self.reopen_session();
    }

    fn set_model(&mut self, value: String) {
        let state = self.snapshot();
        let model = state.models.iter().find(|model| model.value == value);
        if value != DEFAULT_MODEL && model.is_none() {
            return self.set_banner(MODEL_UNAVAILABLE);
        }
        let mut prefs = self.fresh_prefs();
        let effort_fits = prefs
            .effort
            .as_ref()
            .is_some_and(|effort| model.is_some_and(|model| model.efforts.contains(effort)));
        if !effort_fits {
            prefs.effort = None;
        }
        prefs.model = value;
        self.save_prefs(&prefs);
        self.update(|state| state.prefs = prefs);
    }

    fn set_effort(&mut self, value: Option<String>) {
        let mut prefs = self.fresh_prefs();
        if let Some(effort) = &value {
            let listed = self
                .snapshot()
                .models
                .iter()
                .find(|model| model.value == prefs.model)
                .is_some_and(|model| model.efforts.contains(effort));
            if !listed {
                return self.set_banner(EFFORT_UNAVAILABLE);
            }
        }
        prefs.effort = value;
        self.save_prefs(&prefs);
        self.update(|state| state.prefs = prefs);
    }

    fn set_while_working(&mut self, choice: WhileWorking) {
        let mut prefs = self.fresh_prefs();
        prefs.while_working = choice;
        self.save_prefs(&prefs);
        self.update(|state| state.prefs = prefs);
    }

    fn set_use_my_setup(&mut self, value: bool) {
        if self.snapshot().turn.is_some() {
            return;
        }
        let mut prefs = self.fresh_prefs();
        prefs.use_my_setup = value;
        self.save_prefs(&prefs);
        self.update(|state| state.prefs = prefs);
        if self
            .opened_with
            .is_some_and(|(use_my_setup, _)| use_my_setup != value)
        {
            self.reopen_session();
        }
    }

    /// Who builds in the active task, from its next message; a running turn keeps its kind.
    /// Work Claude Code runs outside a turn (background subagents and workflows, turns it
    /// starts by itself) follows the new choice at once, or from the end of a running turn.
    /// The choice is also saved as the builder that new tasks start with.
    fn set_builder(&mut self, builder: Builder) {
        let state = self.snapshot();
        if let Some(task) = state.task.as_ref().filter(|task| task.builder != builder) {
            let mut task = task.clone();
            task.builder = builder;
            self.save_task(task);
            self.send_standing();
        }
        let mut prefs = self.fresh_prefs();
        if prefs.last_builder != builder {
            prefs.last_builder = builder;
            self.save_prefs(&prefs);
            self.update(|state| state.prefs = prefs);
        }
    }

    /// Gives the helper the standing rules for the active task's Who builds and the shown
    /// permission mode, when they differ from the ones it has. Claude Code takes Bypass only
    /// in a session launched for it (`session_launch`), so a session that was not keeps its
    /// standing mode until it reopens before the next turn. The reply is not waited for (an
    /// unread reply is dropped in `helper`).
    fn send_standing(&mut self) {
        let state = self.snapshot();
        if !matches!(state.connection, Connection::Ready { .. }) {
            return;
        }
        let (Some(task), Some((_, sent_mode))) = (state.task.as_ref(), self.standing) else {
            return;
        };
        let wanted = state.prefs.permission_mode;
        let launched_bypass = self.opened_with.is_some_and(|(_, bypass)| bypass);
        let mode = if wanted == PermissionMode::Bypass && !launched_bypass {
            sent_mode
        } else {
            wanted
        };
        let standing = (standing_policy(task.builder), mode);
        if self.standing == Some(standing) {
            return;
        }
        let Some(client) = &self.client else {
            return;
        };
        let (policy, permission_mode) = standing;
        let _ = client.command(|id| Outgoing::SetStanding {
            id,
            policy,
            permission_mode,
        });
        self.standing = Some(standing);
    }

    /// The permission mode the helper decided a request with: the running turn's, else the
    /// standing one (Ask before a session has any).
    fn mode_in_force(&self) -> PermissionMode {
        if self.snapshot().turn.is_some() {
            self.turn_mode
        } else {
            self.standing.map_or(PermissionMode::Ask, |(_, mode)| mode)
        }
    }

    /// Saves the permission mode; it rides on the next turn. Claude Code accepts its bypass
    /// mode only in a session launched for it, so crossing into or out of Bypass, compared
    /// with the open session, reopens the session (resumed), which has to wait until Claude
    /// is idle. Without a reopen, work outside a turn takes the new mode at once
    /// (`send_standing`).
    fn set_permission_mode(&mut self, mode: PermissionMode) {
        let mut prefs = self.fresh_prefs();
        let reopens = self
            .opened_with
            .is_some_and(|(_, bypass)| bypass != (mode == PermissionMode::Bypass));
        if mode == prefs.permission_mode && !reopens {
            return;
        }
        if reopens && self.snapshot().turn.is_some() {
            return self.set_banner(BYPASS_WHILE_WORKING);
        }
        prefs.permission_mode = mode;
        self.save_prefs(&prefs);
        self.update(|state| state.prefs = prefs);
        if reopens {
            self.reopen_session();
        } else {
            self.send_standing();
        }
    }

    /// Claude Code refused `wanted`: the turn runs in Ask, and so do the next ones and the
    /// work outside a turn until the user chooses again.
    fn permission_mode_fallback(&mut self, wanted: PermissionMode, reason: &str) {
        self.turn_mode = PermissionMode::Ask;
        let mut prefs = self.fresh_prefs();
        if prefs.permission_mode == wanted {
            prefs.permission_mode = PermissionMode::Ask;
            self.save_prefs(&prefs);
            self.update(|state| state.prefs = prefs);
        }
        self.send_standing();
        self.append_item(ItemKind::Notice {
            text: format!(
                "{} is not available, so Tandem is using Ask. Claude Code said: {reason}",
                wanted.label()
            ),
        });
    }

    /// Interrupts a running turn (waiting up to 2 s for it to finish), then closes the
    /// session and the helper.
    fn shutdown(&mut self) {
        self.closing = true;
        if self.snapshot().turn.is_some() && self.client.is_some() {
            self.deny_permissions(true);
            if let Some(client) = &self.client {
                let _ = client.command(|id| Outgoing::Interrupt { id });
            }
            self.update(|state| state.stopping = true);
            let deadline = Instant::now() + SHUTDOWN_TURN_WAIT;
            while self.snapshot().turn.is_some()
                && self.client.is_some()
                && Instant::now() < deadline
            {
                let inbound = match self.queue.pop_front() {
                    Some(inbound) => inbound,
                    None => match self
                        .inbox
                        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                    {
                        Ok(inbound) => inbound,
                        Err(_) => break,
                    },
                };
                if let Inbound::Helper {
                    generation,
                    received,
                } = inbound
                    && generation == self.generation
                {
                    self.helper(received);
                }
            }
            self.deny_permissions(false);
        }
        if let Some(client) = &self.client {
            let _ = client.command(|id| Outgoing::CloseSession { id });
            let _ = client.command(|id| Outgoing::Shutdown { id });
        }
        self.drop_client();
    }

    // ----- Persistence -----

    /// Saves the task and publishes it with the refreshed task list.
    pub(crate) fn save_task(&mut self, task: ChatTask) {
        let key = self.project.key().to_owned();
        let saved = self.with_store(|store| {
            store.save_chat_task(&task)?;
            store.chat_tasks(&key)
        });
        self.update(|state| {
            match saved {
                Ok(tasks) => state.tasks = tasks,
                Err(error) => {
                    state.banner = Some(failure(
                        "Couldn’t save this conversation’s progress.",
                        &error,
                    ))
                }
            }
            state.task = Some(task);
        });
    }

    pub(crate) fn save_prefs(&self, prefs: &ChatPrefs) {
        if let Err(error) = self.with_store(|store| store.save_chat_prefs(prefs)) {
            self.set_banner(failure(
                "Couldn’t save the chat settings, so they reset at the next launch.",
                &error,
            ));
        }
    }

    /// Stores an item for the active task; a failure becomes the banner.
    fn store_item(&self, kind: ItemKind) -> Option<ChatItem> {
        let task_id = self.snapshot().task.as_ref()?.id.clone();
        match self.with_store(|store| store.append_chat_item(&task_id, &kind)) {
            Ok(item) => Some(item),
            Err(error) => {
                self.set_banner(failure(
                    "Couldn’t save the chat, so its latest messages may be missing after a restart.",
                    &error,
                ));
                None
            }
        }
    }

    pub(crate) fn append_item(&self, kind: ItemKind) {
        if let Some(item) = self.store_item(kind) {
            self.update(|state| state.items.push(item));
        }
    }
}

fn install_info(launch: &Launch) -> Option<InstallInfo> {
    let (node, helper) = (launch.node.as_ref()?, launch.helper.as_ref()?);
    Some(InstallInfo {
        node_path: node.path.display().to_string(),
        node_version: node.version.clone(),
        helper_dir: helper.dir.display().to_string(),
        bundled: helper.bundled,
    })
}

/// A task title: the first 60 characters.
fn title_from(text: &str) -> String {
    cut(text.trim(), TITLE_CHARS).trim_end().to_owned()
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_turn_follows_who_builds_and_the_phase() {
        let cases = [
            (
                Builder::Claude,
                Phase::Discuss,
                TurnKind::Agent,
                Policy::Agent,
            ),
            (Builder::Claude, Phase::Plan, TurnKind::Agent, Policy::Agent),
            (
                Builder::Claude,
                Phase::Build,
                TurnKind::Agent,
                Policy::Agent,
            ),
            (Builder::Claude, Phase::Done, TurnKind::Agent, Policy::Agent),
            (Builder::Me, Phase::Discuss, TurnKind::Chat, Policy::Discuss),
            (Builder::Me, Phase::Plan, TurnKind::Chat, Policy::Discuss),
            (Builder::Me, Phase::Build, TurnKind::Chat, Policy::Guided),
            (Builder::Me, Phase::Done, TurnKind::Chat, Policy::Guided),
        ];
        for (builder, phase, kind, policy) in cases {
            let mut task = ChatTask::new("/project");
            task.builder = builder;
            task.phase = phase;
            assert_eq!(chat_turn(&task), (kind, policy), "{builder:?} {phase:?}");
        }
    }

    #[test]
    fn standing_policy_follows_who_builds() {
        let cases = [
            (Builder::Claude, Policy::Agent),
            (Builder::Me, Policy::Discuss),
        ];
        for (builder, policy) in cases {
            assert_eq!(standing_policy(builder), policy, "{builder:?}");
        }
    }

    #[test]
    fn failure_banners_put_the_summary_first() {
        assert_eq!(
            failure("Couldn’t save the chat.", anyhow::anyhow!("disk full")),
            "Couldn’t save the chat. Details: disk full"
        );
        assert_eq!(
            failure(
                "Couldn’t save the chat.",
                anyhow::anyhow!("disk full").context("write failed")
            ),
            "Couldn’t save the chat. Details: write failed: disk full"
        );
    }
}
