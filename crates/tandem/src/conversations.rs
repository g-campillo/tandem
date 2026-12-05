//! The app-wide registry of conversations. It owns one companion, and so one Claude
//! session, for each live conversation, so conversations run in parallel, and every window
//! shares it. A view holds a `ConversationLink` while it shows a conversation. A conversation
//! that no view shows closes its helper after `IDLE_CLOSE` of idleness and resumes its
//! session when a view shows it again.

use crate::workspace::Workspace;
use anyhow::{Result, anyhow};
use gpui_kit::{App, AppContext as _, Context, Entity, EventEmitter, Global, Task, WeakEntity};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::rc::{Rc, Weak};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tandem_claude::view::{self, claude_works};
use tandem_claude::{
    ChatState, Command, Companion, CompanionConfig, CompanionLink, Connection, Signal, TurnGate,
    gate,
};
use tandem_core::Store;
use tandem_core::chat::{ChangeSet, ChatPrefs, Decision, NEW_TASK_TITLE, TaskSummary};

/// How long a conversation that no view shows stays idle before its helper closes.
pub const IDLE_CLOSE: Duration = Duration::from_secs(60);

/// How often the registry looks for idle conversations to close.
const SWEEP_EVERY: Duration = Duration::from_secs(5);

/// The live conversations of every project, shared by every window.
pub struct Conversations {
    store: Arc<Mutex<Store>>,
    /// Never start the helper (`TANDEM_CLAUDE_OFFLINE=1`).
    offline: bool,
    /// The live conversations, by the id of the task each serves (`settle_keys`).
    live: HashMap<String, Live>,
    /// The serial of the newest live conversation.
    next_serial: u64,
    /// The turn gate of each project, by project key, shared by its companions.
    gates: HashMap<String, TurnGate>,
    /// The projects whose interrupted takeovers this process settled: only the first
    /// companion of a project may do this.
    recovered: HashSet<String>,
    /// The editor of each project, by project key, which answers its conversations'
    /// questions about open buffers.
    hosts: HashMap<String, WeakEntity<Workspace>>,
    /// The preferences last seen, so a change in one conversation reaches the others.
    prefs: Option<ChatPrefs>,
    /// The tasks of each project, by project key, newest first, as the task menu lists
    /// them.
    summaries: HashMap<String, Vec<TaskSummary>>,
    _sweep: Task<()>,
}

/// A conversation with a running companion.
struct Live {
    /// Tells this conversation's signals apart from the others'. The task id cannot: the
    /// task a companion serves can change (`settle_keys`).
    serial: u64,
    /// The project key.
    project: String,
    companion: Companion,
    /// The views that show this conversation; a dead `Weak` is a view that stopped.
    viewers: Vec<Weak<()>>,
    /// When the sweep first saw this conversation idle and shown by no view.
    idle_since: Option<Instant>,
    /// Whether a turn ran at the last state change, so its end can be noticed.
    was_running: bool,
    /// The decided files of each change set at the last state change, so a Keep or Undo
    /// (which can restore or remove files) is noticed.
    decided: Vec<(String, usize)>,
    /// The number of jobs at the last state change, so the end of one is noticed: it may
    /// have changed files.
    jobs: usize,
    /// The project's tasks as this conversation listed them at the last state change, so a
    /// new task, a new title or a new phase is noticed.
    tasks: Vec<TaskSummary>,
}

/// What the registry tells the views.
pub enum ConversationEvent {
    /// The state of `task` changed.
    Changed { task: String, project: String },
    /// Claude, or a Keep or Undo, may have changed files of `project`.
    FilesChanged { project: String },
    /// The tasks of `project` changed: one was added, or its title or phase changed.
    TasksChanged { project: String },
}

impl EventEmitter<ConversationEvent> for Conversations {}

/// What Claude does in a conversation now, as the task menu shows it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ConversationActivity {
    /// A turn runs, or Claude Code runs work it started (a subagent, a shell or a workflow).
    pub running: bool,
    /// A permission card waits for the user.
    pub waiting: bool,
}

/// A view's hold on a conversation: while one exists, the conversation is not suspended.
pub struct ConversationLink {
    /// The task the view asked for. `Command::SelectTask` or `Command::NewTask` can switch
    /// the companion to another task; the registry's events then go on naming this task
    /// until the next `show`.
    pub task: String,
    /// The project key.
    pub project: String,
    link: CompanionLink,
    _viewer: Rc<()>,
}

impl ConversationLink {
    /// The latest snapshot; cheap, it clones an `Arc`.
    pub fn state(&self) -> Arc<ChatState> {
        self.link.state()
    }

    pub fn send(&self, command: Command) {
        self.link.send(command);
    }
}

struct ConversationsGlobal(Entity<Conversations>);

impl Global for ConversationsGlobal {}

/// Creates the registry. Call it once, before the first window opens.
pub fn install(store: Arc<Mutex<Store>>, offline: bool, cx: &mut App) {
    let registry = cx.new(|cx| Conversations::new(store, offline, cx));
    cx.set_global(ConversationsGlobal(registry));
}

/// The registry that `install` created.
pub fn conversations(cx: &App) -> Entity<Conversations> {
    cx.global::<ConversationsGlobal>().0.clone()
}

/// The key of a project root that `Project::open` gave: the canonical path, as text.
fn project_key(project: &Path) -> String {
    project.to_string_lossy().into_owned()
}

impl Conversations {
    fn new(store: Arc<Mutex<Store>>, offline: bool, cx: &mut Context<Self>) -> Self {
        let sweep = cx.spawn(async move |this, cx| {
            loop {
                smol::Timer::after(SWEEP_EVERY).await;
                if this.update(cx, |this, _| this.sweep()).is_err() {
                    break;
                }
            }
        });
        Self {
            store,
            offline,
            live: HashMap::new(),
            next_serial: 0,
            gates: HashMap::new(),
            recovered: HashSet::new(),
            hosts: HashMap::new(),
            prefs: None,
            summaries: HashMap::new(),
            _sweep: sweep,
        }
    }

    /// Shows `task` of the project at `project` (its root): starts its companion when no
    /// companion serves it, resumes a suspended one, and selects the task, so a restart
    /// opens it.
    pub fn show(&mut self, project: &Path, task: &str, cx: &mut Context<Self>) -> ConversationLink {
        let key = project_key(project);
        settle_keys(&mut self.live, &key);
        if !self.summaries.contains_key(&key) {
            self.refresh_summaries(&key, cx);
        }
        if !self.live.contains_key(task) {
            let (companion, signals) = Companion::start(CompanionConfig {
                project: project.to_path_buf(),
                store: self.store.clone(),
                launch: None,
                offline: self.offline,
                name_tasks: true,
                task: Some(task.to_owned()),
                recover: self.recovered.insert(key.clone()),
                gate: self.gates.entry(key.clone()).or_default().clone(),
            });
            self.next_serial += 1;
            let serial = self.next_serial;
            // Ends when the controller does, or when the registry is gone.
            cx.spawn(async move |this, cx| {
                while let Ok(signal) = signals.recv().await {
                    if this
                        .update(cx, |this, cx| this.on_signal(serial, signal, cx))
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
            self.live
                .insert(task.to_owned(), Live::new(serial, key.clone(), companion));
        }
        let live = self.live.get_mut(task).expect("the conversation is live");
        if live.companion.state().connection == Connection::Suspended {
            live.companion.send(Command::Reconnect);
        }
        if let Ok(mut store) = self.store.lock() {
            // The selection only tells the next launch what to open: a failure changes
            // nothing now.
            let _ = store.select_chat_task(&key, task);
        }
        let viewer = Rc::new(());
        live.viewers.push(Rc::downgrade(&viewer));
        live.idle_since = None;
        ConversationLink {
            task: task.to_owned(),
            project: key,
            link: live.companion.link(),
            _viewer: viewer,
        }
    }

    /// The conversation to show when the project at `project` opens: the selected one,
    /// else the newest, else a new one that starts with the last builder chosen.
    pub fn initial_task(&self, project: &Path) -> Result<String> {
        let key = project_key(project);
        let mut store = self
            .store
            .lock()
            .map_err(|_| anyhow!("Recovery store unavailable"))?;
        let selected = store.selected_chat_task(&key)?;
        let tasks = store.chat_tasks(&key)?;
        if let Some(id) = pick_initial(selected.as_deref(), &tasks) {
            return Ok(id);
        }
        new_task(&mut store, &key)
    }

    /// Starts a new conversation in the project at `project` and returns its task: the
    /// newest task that has no items, runs nothing and no view shows
    /// (`reusable_new_task`), else a new task that starts with the last builder chosen.
    pub fn create(&mut self, project: &Path, cx: &mut Context<Self>) -> Result<String> {
        let key = project_key(project);
        settle_keys(&mut self.live, &key);
        let id = {
            let mut store = self
                .store
                .lock()
                .map_err(|_| anyhow!("Recovery store unavailable"))?;
            let mut candidates = Vec::new();
            for summary in store.chat_tasks(&key)? {
                // The first message names a task, so only a task that still has the new
                // task's title can be empty. This reads the items of no other task.
                if summary.title != NEW_TASK_TITLE {
                    continue;
                }
                let items = store.chat_items(&summary.id)?.len();
                let in_use = self.live.get(&summary.id).is_some_and(|live| {
                    let facts = live.facts();
                    facts.viewers > 0 || facts.busy()
                });
                candidates.push((summary, items, in_use));
            }
            match reusable_new_task(&candidates) {
                Some(id) => id,
                None => new_task(&mut store, &key)?,
            }
        };
        self.refresh_summaries(&key, cx);
        Ok(id)
    }

    /// The tasks of `project`, newest first, as the task menu lists them.
    pub fn summaries(&self, project: &str) -> Vec<TaskSummary> {
        self.summaries.get(project).cloned().unwrap_or_default()
    }

    /// Reads the tasks of `project` again and tells the views. After a failure the task
    /// menu keeps the tasks it lists.
    fn refresh_summaries(&mut self, project: &str, cx: &mut Context<Self>) {
        let tasks = self
            .store
            .lock()
            .ok()
            .and_then(|store| store.chat_tasks(project).ok());
        if let Some(tasks) = tasks {
            self.summaries.insert(project.to_owned(), tasks);
            cx.emit(ConversationEvent::TasksChanged {
                project: project.to_owned(),
            });
        }
    }

    /// What Claude does in conversation `task` now; nothing when it is not live.
    pub fn activity(&self, task: &str) -> ConversationActivity {
        self.live
            .get(task)
            .map_or_else(ConversationActivity::default, |live| {
                let state = live.companion.state();
                ConversationActivity {
                    running: claude_works(&state),
                    waiting: state.pending_permission.is_some(),
                }
            })
    }

    /// Makes `host` the editor that answers the questions of `project`'s conversations.
    pub fn set_host(&mut self, project: &str, host: WeakEntity<Workspace>) {
        self.hosts.insert(project.to_owned(), host);
    }

    /// Forgets `host` as the editor of `project`; another editor stays.
    pub fn clear_host(&mut self, project: &str, host: &WeakEntity<Workspace>) {
        if self
            .hosts
            .get(project)
            .is_some_and(|known| known.entity_id() == host.entity_id())
        {
            self.hosts.remove(project);
        }
    }

    /// Whether Claude edits files of `project` in any of its conversations: a takeover runs
    /// or is being prepared.
    pub fn takeover_running(&self, project: &str) -> bool {
        self.live
            .values()
            .filter(|live| live.project == project)
            .any(|live| view::takeover_running(&live.companion.state()))
    }

    /// The number of conversations of `project` that run a turn, leaving out `except`.
    pub fn running_in(&self, project: &str, except: Option<&str>) -> usize {
        self.live
            .iter()
            .filter(|(task, live)| live.project == project && except != Some(task.as_str()))
            // Work Claude Code runs in the background does not count: a takeover waits for
            // turns only.
            .filter(|(_, live)| live.companion.state().turn.is_some())
            .count()
    }

    /// The number of conversations of `project` that a takeover waits for, leaving out
    /// `except`: those that run a turn, and those where Claude Code runs a subagent, a
    /// workflow or a turn of its own (`gate::works_beyond_turn`). Background shells do not
    /// count. The controller's gate refuses the same takeovers; this lets the UI refuse
    /// before it saves files.
    pub fn takeover_waits_for(&self, project: &str, except: Option<&str>) -> usize {
        self.live
            .iter()
            .filter(|(task, live)| live.project == project && except != Some(task.as_str()))
            .filter(|(_, live)| {
                let state = live.companion.state();
                state.turn.is_some() || gate::works_beyond_turn(&state)
            })
            .count()
    }

    /// The number of conversations of every project where Claude works.
    pub fn running_count(&self) -> usize {
        self.running_where(|_| true)
    }

    /// The number of conversations where Claude works (a turn, or work it started) in the
    /// projects that `in_set` picks by their key.
    pub fn running_where(&self, in_set: impl Fn(&str) -> bool) -> usize {
        self.running(in_set).count()
    }

    /// Stops the turn, or else the work Claude Code runs, of each conversation where Claude
    /// works in the projects that `in_set` picks by their key.
    pub fn stop_where(&self, in_set: impl Fn(&str) -> bool) {
        for live in self.running(in_set) {
            let state = live.companion.state();
            live.companion.send(Command::Stop);
            // While a turn runs, Claude Code's interrupt stops the background tasks itself.
            if state.turn.is_none() && state.unprompted_turn.is_none() {
                for job in &state.jobs {
                    live.companion.send(Command::StopJob(job.id.clone()));
                }
            }
        }
    }

    /// The conversations where Claude works (a turn, or work it started) in the projects
    /// that `in_set` picks by their key.
    fn running(&self, in_set: impl Fn(&str) -> bool) -> impl Iterator<Item = &Live> {
        self.live
            .values()
            .filter(move |live| in_set(&live.project))
            .filter(|live| claude_works(&live.companion.state()))
    }

    /// Shuts down the companion of every conversation, for Quit. Each shuts down on a thread of
    /// its own: it interrupts a running turn and waits at most about 4 s, so all of them end
    /// within about 4 s. The task ends when all have ended. No conversation is live
    /// afterwards.
    pub fn shutdown_all(&mut self, cx: &mut Context<Self>) -> Task<()> {
        let shutdowns: Vec<Task<()>> = self
            .live
            .drain()
            .map(|(_, live)| {
                let companion = live.companion;
                cx.background_spawn(async move { companion.shutdown() })
            })
            .collect();
        cx.background_spawn(async move {
            for shutdown in shutdowns {
                shutdown.await;
            }
        })
    }

    fn on_signal(&mut self, serial: u64, signal: Signal, cx: &mut Context<Self>) {
        let Some((task, live)) = self.live.iter_mut().find(|(_, live)| live.serial == serial)
        else {
            // `settle_keys` closed this conversation's companion.
            return;
        };
        let task = task.clone();
        match signal {
            Signal::Changed => {
                let state = live.companion.state();
                let running = state.turn.is_some() || state.unprompted_turn.is_some();
                let decided = decided_files(&state.change_sets);
                let files = files_changed(live.was_running, running, &live.decided, &decided);
                let job_ended = state.jobs.len() < live.jobs;
                let tasks = live.tasks != state.tasks;
                live.was_running = running;
                live.decided = decided;
                live.jobs = state.jobs.len();
                if tasks {
                    live.tasks = state.tasks.clone();
                }
                let project = live.project.clone();
                if files || job_ended {
                    cx.emit(ConversationEvent::FilesChanged {
                        project: project.clone(),
                    });
                }
                if tasks {
                    // The lists of the project's other conversations can be older: read
                    // the store.
                    self.refresh_summaries(&project, cx);
                }
                if self.prefs.as_ref() != Some(&state.prefs) {
                    self.prefs = Some(state.prefs.clone());
                    for (id, other) in &self.live {
                        if *id != task {
                            other.companion.send(Command::RefreshPrefs);
                        }
                    }
                }
                cx.emit(ConversationEvent::Changed { task, project });
            }
            Signal::Host(ask) => {
                // Without an editor, `ask` is dropped, and the controller reads that as
                // "nothing open": the disk has every file and no buffer is dirty.
                if let Some(host) = self.hosts.get(&live.project).and_then(WeakEntity::upgrade) {
                    host.update(cx, |workspace, cx| workspace.answer_host(ask, cx));
                }
            }
        }
    }

    /// Closes the helper of each conversation that `should_close`.
    fn sweep(&mut self) {
        let now = Instant::now();
        for live in self.live.values_mut() {
            live.viewers.retain(|viewer| viewer.strong_count() > 0);
            let facts = live.facts();
            let held = facts.viewers > 0 || facts.busy();
            let idle_for = if held {
                live.idle_since = None;
                Duration::ZERO
            } else {
                now - *live.idle_since.get_or_insert(now)
            };
            if should_close(facts, idle_for) {
                live.companion.send(Command::Suspend);
            }
        }
    }
}

impl Live {
    fn new(serial: u64, project: String, companion: Companion) -> Live {
        Live {
            serial,
            project,
            companion,
            viewers: Vec::new(),
            idle_since: None,
            was_running: false,
            decided: Vec::new(),
            jobs: 0,
            tasks: Vec::new(),
        }
    }

    /// What holds this conversation open now.
    fn facts(&self) -> IdleFacts {
        let state = self.companion.state();
        IdleFacts {
            viewers: self
                .viewers
                .iter()
                .filter(|viewer| viewer.strong_count() > 0)
                .count(),
            running: claude_works(&state),
            waiting: state.pending_permission.is_some(),
            preparing: state.preparing_takeover,
            suspended: state.connection == Connection::Suspended,
        }
    }
}

/// Files each live conversation of `project` under the task its companion serves now. A
/// `Command::SelectTask` or `Command::NewTask` can switch a companion to another task,
/// and the registry then still has it under the task it was shown with. When two companions serve one task, the one that `holds_more` stays and the other
/// is dropped, which shuts it down.
fn settle_keys(live: &mut HashMap<String, Live>, project: &str) {
    let moved: Vec<(String, String)> = live
        .iter()
        .filter(|(_, live)| live.project == project)
        .filter_map(|(key, live)| {
            // A companion that is still loading serves the task it was started with.
            let served = live.companion.state().task.as_ref()?.id.clone();
            (served != *key).then(|| (key.clone(), served))
        })
        .collect();
    // Take out every moved conversation first, so two that swapped tasks swap places.
    let moving: Vec<(String, Live)> = moved
        .into_iter()
        .filter_map(|(key, served)| Some((served, live.remove(&key)?)))
        .collect();
    for (served, mover) in moving {
        match live.remove(&served) {
            Some(filed) if !holds_more(mover.facts(), filed.facts()) => {
                live.insert(served, filed);
            }
            // Drops the conversation filed under `served`, if any.
            _ => {
                live.insert(served, mover);
            }
        }
    }
}

/// Whether a conversation with `a` stays rather than one with `b` when both serve one
/// task: a turn, a permission card or a takeover being prepared counts first, then a view.
pub fn holds_more(a: IdleFacts, b: IdleFacts) -> bool {
    let rank = |facts: IdleFacts| (facts.busy(), facts.viewers > 0);
    rank(a) > rank(b)
}

/// What holds a live conversation open, for the sweep and for `settle_keys`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IdleFacts {
    /// The views that show it.
    pub viewers: usize,
    /// A turn runs, or Claude Code runs work it started (a subagent, a shell or a workflow).
    pub running: bool,
    /// A permission card waits for the user.
    pub waiting: bool,
    /// A takeover is being prepared.
    pub preparing: bool,
    /// Its helper is closed already.
    pub suspended: bool,
}

impl IdleFacts {
    /// Claude works, a permission card waits, or a takeover is being prepared.
    pub fn busy(self) -> bool {
        self.running || self.waiting || self.preparing
    }
}

/// Creates a task in `project` that starts with the last builder chosen, and returns its id.
fn new_task(store: &mut Store, project: &str) -> Result<String> {
    let builder = store.chat_prefs()?.last_builder;
    let mut task = store.create_chat_task(project)?;
    task.builder = builder;
    store.save_chat_task(&task)?;
    Ok(task.id)
}

/// The task that a new conversation reuses: the newest of `tasks` (newest first, each with
/// its number of items and whether it is in use) that has no items and is not in use. In
/// use means that a view shows it, a turn runs, a permission card waits or a takeover is
/// being prepared.
pub fn reusable_new_task(tasks: &[(TaskSummary, usize, bool)]) -> Option<String> {
    tasks
        .iter()
        .find(|(_, items, in_use)| *items == 0 && !in_use)
        .map(|(task, ..)| task.id.clone())
}

/// The task to open first: `selected` when `tasks` lists it, else the newest (`tasks` is
/// newest first), else none.
pub fn pick_initial(selected: Option<&str>, tasks: &[TaskSummary]) -> Option<String> {
    selected
        .and_then(|id| tasks.iter().find(|task| task.id == id))
        .or_else(|| tasks.first())
        .map(|task| task.id.clone())
}

/// Whether to close the helper of a conversation that has been idle for `idle_for`: no view
/// shows it, no turn runs, no permission card waits, no takeover is being prepared, it is
/// not suspended yet, and it has been idle for at least `IDLE_CLOSE`.
pub fn should_close(facts: IdleFacts, idle_for: Duration) -> bool {
    facts.viewers == 0
        && !facts.running
        && !facts.waiting
        && !facts.preparing
        && !facts.suspended
        && idle_for >= IDLE_CLOSE
}

/// The number of decided (kept or undone) files of each change set.
pub fn decided_files(sets: &[ChangeSet]) -> Vec<(String, usize)> {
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

/// Whether Claude, or a Keep or Undo, may have changed the project's files since the last
/// state change: a turn ended, or the decided files of the change sets changed.
pub fn files_changed(
    was_running: bool,
    running: bool,
    old_decided: &[(String, usize)],
    new_decided: &[(String, usize)],
) -> bool {
    (was_running && !running) || old_decided != new_decided
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use tandem_core::chat::Phase;

    fn summary(id: &str) -> TaskSummary {
        TaskSummary {
            id: id.into(),
            title: format!("Task {id}"),
            phase: Phase::Discuss,
            updated_at_ms: 0,
            closed: false,
        }
    }

    #[test]
    fn pick_initial_opens_the_selected_task() {
        let tasks = [summary("newest"), summary("older")];
        assert_eq!(
            pick_initial(Some("older"), &tasks).as_deref(),
            Some("older")
        );
    }

    #[test]
    fn pick_initial_opens_the_newest_task_when_the_selected_one_is_not_listed() {
        let tasks = [summary("newest"), summary("older")];
        assert_eq!(
            pick_initial(Some("gone"), &tasks).as_deref(),
            Some("newest")
        );
        assert_eq!(pick_initial(None, &tasks).as_deref(), Some("newest"));
    }

    #[test]
    fn pick_initial_gives_nothing_for_a_project_without_tasks() {
        assert_eq!(pick_initial(Some("gone"), &[]), None);
        assert_eq!(pick_initial(None, &[]), None);
    }

    /// A task for `reusable_new_task`: its number of items, and whether it is in use.
    fn candidate(id: &str, items: usize, in_use: bool) -> (TaskSummary, usize, bool) {
        (summary(id), items, in_use)
    }

    #[test]
    fn a_new_conversation_reuses_the_newest_empty_task_that_nothing_uses() {
        let tasks = [
            candidate("full", 3, false),
            candidate("in use", 0, true),
            candidate("newer", 0, false),
            candidate("older", 0, false),
        ];
        assert_eq!(reusable_new_task(&tasks).as_deref(), Some("newer"));
    }

    #[test]
    fn a_new_conversation_reuses_no_task_when_every_empty_one_is_in_use_or_none_is_empty() {
        let in_use = [candidate("in use", 0, true), candidate("full", 2, false)];
        assert_eq!(reusable_new_task(&in_use), None);
        assert_eq!(reusable_new_task(&[candidate("full", 1, false)]), None);
        assert_eq!(reusable_new_task(&[]), None);
    }

    #[test]
    fn an_idle_conversation_that_nobody_shows_closes_after_a_minute() {
        assert!(should_close(IdleFacts::default(), IDLE_CLOSE));
        assert!(should_close(
            IdleFacts::default(),
            IDLE_CLOSE + Duration::from_secs(30)
        ));
    }

    #[test]
    fn a_conversation_stays_open_while_anything_holds_it() {
        let idle = IdleFacts::default();
        let held = [
            IdleFacts { viewers: 1, ..idle },
            IdleFacts {
                running: true,
                ..idle
            },
            IdleFacts {
                waiting: true,
                ..idle
            },
            IdleFacts {
                preparing: true,
                ..idle
            },
            IdleFacts {
                suspended: true,
                ..idle
            },
        ];
        for facts in held {
            assert!(!should_close(facts, IDLE_CLOSE * 10), "{facts:?}");
        }
    }

    #[test]
    fn a_conversation_stays_open_before_a_minute_of_idleness() {
        let idle = IdleFacts::default();
        assert!(!should_close(idle, Duration::ZERO));
        assert!(!should_close(idle, IDLE_CLOSE - Duration::from_millis(1)));
    }

    fn decided(counts: &[(&str, usize)]) -> Vec<(String, usize)> {
        counts
            .iter()
            .map(|(id, count)| ((*id).into(), *count))
            .collect()
    }

    #[test]
    fn files_may_have_changed_at_the_end_of_a_turn() {
        let sets = decided(&[("a", 0)]);
        assert!(files_changed(true, false, &sets, &sets));
    }

    #[test]
    fn files_may_have_changed_when_a_change_set_has_more_decided_files() {
        assert!(files_changed(
            false,
            false,
            &decided(&[("a", 1)]),
            &decided(&[("a", 2)])
        ));
        assert!(files_changed(
            false,
            false,
            &decided(&[]),
            &decided(&[("a", 1)])
        ));
    }

    #[test]
    fn files_did_not_change_while_running_or_when_nothing_changed() {
        let sets = decided(&[("a", 1), ("b", 0)]);
        assert!(!files_changed(false, true, &sets, &sets));
        assert!(!files_changed(true, true, &sets, &sets));
        assert!(!files_changed(false, false, &sets, &sets));
    }

    /// A project with two tasks, `a` and `b`, whose companions never start the helper.
    struct Fixture {
        _temp: tempfile::TempDir,
        project: PathBuf,
        store: Arc<Mutex<Store>>,
        gate: TurnGate,
        a: String,
        b: String,
        next_serial: u64,
    }

    impl Fixture {
        fn new() -> Fixture {
            let temp = tempfile::tempdir().expect("temp dir");
            let project = temp.path().join("project");
            std::fs::create_dir_all(project.join("src")).expect("project folder");
            let project = project.canonicalize().expect("canonical project");
            let mut store = Store::open(&temp.path().join("state")).expect("open the store");
            let key = project_key(&project);
            let a = store.create_chat_task(&key).expect("task a").id;
            let b = store.create_chat_task(&key).expect("task b").id;
            Fixture {
                _temp: temp,
                project,
                store: Arc::new(Mutex::new(store)),
                gate: TurnGate::default(),
                a,
                b,
                next_serial: 0,
            }
        }

        fn key(&self) -> String {
            project_key(&self.project)
        }

        /// A live conversation whose companion has opened `task`.
        fn live(&mut self, task: &str) -> Live {
            let (companion, _signals) = Companion::start(CompanionConfig {
                project: self.project.clone(),
                store: self.store.clone(),
                launch: None,
                offline: true,
                name_tasks: false,
                task: Some(task.to_owned()),
                recover: false,
                gate: self.gate.clone(),
            });
            self.next_serial += 1;
            let live = Live::new(self.next_serial, self.key(), companion);
            wait_until_it_serves(&live, task);
            live
        }
    }

    /// Waits up to 5 s for the companion of `live` to serve `task`.
    fn wait_until_it_serves(live: &Live, task: &str) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while live.companion.state().task.as_ref().map(|t| t.id.as_str()) != Some(task) {
            assert!(
                Instant::now() < deadline,
                "the companion serves {:?}, not {task}",
                live.companion.state().task.as_ref().map(|t| &t.id)
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Switches the companion of `live` to `task`, as the task menu does.
    fn switch(live: &Live, task: &str) {
        live.companion.send(Command::SelectTask(task.to_owned()));
        wait_until_it_serves(live, task);
    }

    fn serial_of(live: &HashMap<String, Live>, task: &str) -> Option<u64> {
        live.get(task).map(|live| live.serial)
    }

    #[test]
    fn a_conversation_whose_companion_switched_tasks_is_filed_under_its_new_task() {
        let mut fixture = Fixture::new();
        let (a, b, key) = (fixture.a.clone(), fixture.b.clone(), fixture.key());
        let shown = fixture.live(&a);
        let serial = shown.serial;
        switch(&shown, &b);
        let mut live = HashMap::from([(a.clone(), shown)]);

        settle_keys(&mut live, &key);
        assert_eq!(serial_of(&live, &b), Some(serial), "b reuses its companion");
        assert!(!live.contains_key(&a), "a gets a companion of its own");

        switch(&live[&b], &a);
        settle_keys(&mut live, &key);
        assert_eq!(serial_of(&live, &a), Some(serial), "a reuses its companion");
        assert!(!live.contains_key(&b), "b gets a companion of its own");
    }

    #[test]
    fn two_conversations_that_swapped_tasks_swap_places() {
        let mut fixture = Fixture::new();
        let (a, b, key) = (fixture.a.clone(), fixture.b.clone(), fixture.key());
        let first = fixture.live(&a);
        let second = fixture.live(&b);
        let (first_serial, second_serial) = (first.serial, second.serial);
        switch(&first, &b);
        switch(&second, &a);
        let mut live = HashMap::from([(a.clone(), first), (b.clone(), second)]);

        settle_keys(&mut live, &key);
        assert_eq!(serial_of(&live, &a), Some(second_serial));
        assert_eq!(serial_of(&live, &b), Some(first_serial));
    }

    #[test]
    fn of_two_companions_on_one_task_the_shown_one_stays() {
        let mut fixture = Fixture::new();
        let (a, b, key) = (fixture.a.clone(), fixture.b.clone(), fixture.key());
        let idle = fixture.live(&a);
        let mut shown = fixture.live(&b);
        let viewer = Rc::new(());
        shown.viewers.push(Rc::downgrade(&viewer));
        let shown_serial = shown.serial;
        switch(&shown, &a);
        let mut live = HashMap::from([(a.clone(), idle), (b.clone(), shown)]);

        settle_keys(&mut live, &key);
        assert_eq!(live.len(), 1, "one companion serves a");
        assert_eq!(serial_of(&live, &a), Some(shown_serial));
    }

    #[test]
    fn of_two_idle_companions_on_one_task_the_one_filed_there_stays() {
        let mut fixture = Fixture::new();
        let (a, b, key) = (fixture.a.clone(), fixture.b.clone(), fixture.key());
        let filed = fixture.live(&a);
        let moved = fixture.live(&b);
        let filed_serial = filed.serial;
        switch(&moved, &a);
        let mut live = HashMap::from([(a.clone(), filed), (b.clone(), moved)]);

        settle_keys(&mut live, &key);
        assert_eq!(live.len(), 1, "one companion serves a");
        assert_eq!(serial_of(&live, &a), Some(filed_serial));
    }

    #[test]
    fn settling_leaves_the_conversations_of_other_projects_alone() {
        let mut fixture = Fixture::new();
        let (a, b) = (fixture.a.clone(), fixture.b.clone());
        let shown = fixture.live(&a);
        switch(&shown, &b);
        let mut live = HashMap::from([(a.clone(), shown)]);

        settle_keys(&mut live, "/another/project");
        assert!(live.contains_key(&a));
    }

    #[test]
    fn a_busy_conversation_holds_more_than_a_shown_one_and_a_shown_one_more_than_an_idle_one() {
        let idle = IdleFacts::default();
        let shown = IdleFacts { viewers: 1, ..idle };
        for busy in [
            IdleFacts {
                running: true,
                ..idle
            },
            IdleFacts {
                waiting: true,
                ..idle
            },
            IdleFacts {
                preparing: true,
                ..idle
            },
        ] {
            assert!(holds_more(busy, shown), "{busy:?}");
            assert!(!holds_more(shown, busy), "{busy:?}");
        }
        assert!(holds_more(shown, idle));
        assert!(!holds_more(idle, shown));
        assert!(!holds_more(idle, idle), "a tie keeps the one filed there");
        assert!(!holds_more(shown, IdleFacts { viewers: 2, ..idle }));
    }
}
