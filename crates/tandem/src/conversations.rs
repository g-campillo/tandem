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
use tandem_claude::view;
use tandem_claude::{
    ChatState, Command, Companion, CompanionConfig, CompanionLink, Connection, Signal, TurnGate,
};
use tandem_core::Store;
use tandem_core::chat::{ChangeSet, ChatPrefs, Decision, TaskSummary};

/// How long a conversation that no view shows stays idle before its helper closes.
pub const IDLE_CLOSE: Duration = Duration::from_secs(60);

/// How often the registry looks for idle conversations to close.
const SWEEP_EVERY: Duration = Duration::from_secs(5);

/// The live conversations of every project, shared by every window.
pub struct Conversations {
    store: Arc<Mutex<Store>>,
    /// Never start the helper (`TANDEM_CLAUDE_OFFLINE=1`).
    offline: bool,
    /// The live conversations, by task id.
    live: HashMap<String, Live>,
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
    _sweep: Task<()>,
}

/// A conversation with a running companion.
struct Live {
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
}

/// What the registry tells the views.
pub enum ConversationEvent {
    /// The state of `task` changed.
    Changed { task: String, project: String },
    /// Claude, or a Keep or Undo, may have changed files of `project`.
    FilesChanged { project: String },
}

impl EventEmitter<ConversationEvent> for Conversations {}

/// A view's hold on a conversation: while one exists, the conversation is not suspended.
pub struct ConversationLink {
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
            gates: HashMap::new(),
            recovered: HashSet::new(),
            hosts: HashMap::new(),
            prefs: None,
            _sweep: sweep,
        }
    }

    /// Shows `task` of the project at `project` (its root): starts its companion when it has
    /// none, resumes a suspended one, and selects the task, so a restart opens it.
    pub fn show(&mut self, project: &Path, task: &str, cx: &mut Context<Self>) -> ConversationLink {
        let key = project_key(project);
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
            let id = task.to_owned();
            // Ends when the controller does, or when the registry is gone.
            cx.spawn(async move |this, cx| {
                while let Ok(signal) = signals.recv().await {
                    if this
                        .update(cx, |this, cx| this.on_signal(&id, signal, cx))
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
            self.live.insert(
                task.to_owned(),
                Live {
                    project: key.clone(),
                    companion,
                    viewers: Vec::new(),
                    idle_since: None,
                    was_running: false,
                    decided: Vec::new(),
                },
            );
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
        let builder = store.chat_prefs()?.last_builder;
        let mut task = store.create_chat_task(&key)?;
        task.builder = builder;
        store.save_chat_task(&task)?;
        Ok(task.id)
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
            .filter(|(_, live)| live.companion.state().turn.is_some())
            .count()
    }

    fn on_signal(&mut self, task: &str, signal: Signal, cx: &mut Context<Self>) {
        let Some(live) = self.live.get_mut(task) else {
            return;
        };
        match signal {
            Signal::Changed => {
                let state = live.companion.state();
                let running = state.turn.is_some();
                let decided = decided_files(&state.change_sets);
                let files = files_changed(live.was_running, running, &live.decided, &decided);
                live.was_running = running;
                live.decided = decided;
                let project = live.project.clone();
                if files {
                    cx.emit(ConversationEvent::FilesChanged {
                        project: project.clone(),
                    });
                }
                if self.prefs.as_ref() != Some(&state.prefs) {
                    self.prefs = Some(state.prefs.clone());
                    for (id, other) in &self.live {
                        if id != task {
                            other.companion.send(Command::RefreshPrefs);
                        }
                    }
                }
                cx.emit(ConversationEvent::Changed {
                    task: task.to_owned(),
                    project,
                });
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
            let state = live.companion.state();
            let facts = IdleFacts {
                viewers: live.viewers.len(),
                running: state.turn.is_some(),
                waiting: state.pending_permission.is_some(),
                preparing: state.preparing_takeover,
                suspended: state.connection == Connection::Suspended,
            };
            let held = facts.viewers > 0 || facts.running || facts.waiting || facts.preparing;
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

/// What the sweep knows about a live conversation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IdleFacts {
    /// The views that show it.
    pub viewers: usize,
    /// A turn runs.
    pub running: bool,
    /// A permission card waits for the user.
    pub waiting: bool,
    /// A takeover is being prepared.
    pub preparing: bool,
    /// Its helper is closed already.
    pub suspended: bool,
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
}
