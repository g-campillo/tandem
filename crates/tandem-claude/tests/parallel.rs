//! Conversations in parallel: a companion opens a given conversation and leaves the
//! project's selection alone, only the first companion of a project settles the takeovers
//! that Tandem closed during, an idle conversation can be suspended and resumed, a link
//! drives a companion without owning it, conversations of one project run turns at the same
//! time, a takeover never overlaps another conversation's turn, and conversations share the
//! saved preferences. Against the scripted fake helper: no Node, no Claude.

mod support;

use serde_json::{Value, json};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use support::{
    Harness, Peer, event, expect, open_ok, preamble, reply_ok, turn_finished, turn_ok,
    turn_ok_with, wait_for_claims,
};
use tandem_claude::gate::{HANDOVER_RUNNING, HANDOVER_STOPS_WORK, HANDOVER_WAITS};
use tandem_claude::{ChatState, Command, Connection, TakeoverRequest, TurnKind};
use tandem_core::chat::{
    Builder, ChangeSetStatus, ChatPrefs, ChatTask, ItemKind, Mode, PermissionMode, Phase, Plan,
    PlanStep, StepKind,
};

const CLI: &str = "pub struct Args {}\n";
const CLAUDE_CLI: &str = "pub struct Args {\n    pub json: bool,\n}\n";
const NO_LONGER_EXISTS: &str = "no longer exists";

fn assistant(text: &str) -> Value {
    event(json!({"event": "assistant_text", "text": text}))
}

fn has_assistant(state: &ChatState, text: &str) -> bool {
    state
        .items
        .iter()
        .any(|item| item.kind == ItemKind::Assistant { text: text.into() })
}

/// Waits until the assistant said `text` and the turn is over.
fn finished_with(harness: &Harness, text: &str) -> Arc<ChatState> {
    harness.wait_for(&format!("a finished turn ending with {text:?}"), |state| {
        state.turn.is_none() && has_assistant(state, text)
    })
}

fn task(state: &ChatState) -> &ChatTask {
    state.task.as_ref().expect("a task")
}

/// A harness with two stored tasks of the project, A and B, where A is selected.
fn two_tasks() -> (Harness, ChatTask, ChatTask) {
    let harness = Harness::new();
    let key = harness.key();
    let (a, b) = harness.with_store(|store| {
        let a = store.create_chat_task(&key).unwrap();
        let b = store.create_chat_task(&key).unwrap();
        store.select_chat_task(&key, &a.id).unwrap();
        (a, b)
    });
    (harness, a, b)
}

/// A project with `src/cli.rs` and a stored task in Build at its first step, ready for a
/// takeover.
fn takeover_setup() -> (Harness, ChatTask) {
    let harness = Harness::new();
    std::fs::write(harness.project.join("src/cli.rs"), CLI).unwrap();
    let key = harness.key();
    let task = harness.with_store(|store| {
        let mut task = store.create_chat_task(&key).unwrap();
        task.title = "Print results as JSON".into();
        task.phase = Phase::Build;
        task.plan = Some(Plan {
            goal: "Print results as JSON when --json is set".into(),
            done_when: vec!["`--json` prints valid JSON".into()],
            steps: vec![PlanStep {
                kind: StepKind::EditFile,
                target: "src/cli.rs".into(),
                summary: "Add a `json` flag to Args".into(),
                language: "rust".into(),
            }],
        });
        store.save_chat_task(&task).unwrap();
        task
    });
    (harness, task)
}

/// Polls the project until `src/cli.rs` holds `text`, for up to 5 s.
fn wait_for_cli(harness: &Harness, text: &str) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while std::fs::read_to_string(harness.project.join("src/cli.rs"))
        .ok()
        .as_deref()
        != Some(text)
    {
        assert!(
            Instant::now() < deadline,
            "src/cli.rs never became {text:?}"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

/// The ids of the project's change sets that are still open.
fn open_change_sets(harness: &Harness) -> Vec<String> {
    let key = harness.key();
    harness
        .with_store(|store| store.open_change_sets(&key).unwrap())
        .into_iter()
        .map(|set| set.id)
        .collect()
}

#[test]
fn a_task_opened_by_id_keeps_the_projects_selection() {
    let (mut harness, a, b) = two_tasks();
    harness.task = Some(b.id.clone());
    harness.start(&preamble());
    let state = harness.wait_ready();
    assert_eq!(task(&state).id, b.id);
    let key = harness.key();
    let selected = harness.with_store(|store| store.selected_chat_task(&key).unwrap());
    assert_eq!(selected, Some(a.id));
    harness.finish();
}

#[test]
fn a_task_of_another_project_or_a_missing_task_is_unavailable() {
    let mut harness = Harness::new();
    let other = harness.temp.path().join("other");
    std::fs::create_dir_all(&other).unwrap();
    let other_task = harness.with_store(|store| {
        store
            .create_chat_task(other.to_str().expect("UTF-8 folder"))
            .unwrap()
    });
    for id in [other_task.id, "missing".to_owned()] {
        harness.task = Some(id.clone());
        harness.start(&preamble());
        let state = harness.wait_for("an unavailable conversation", |state| {
            matches!(state.connection, Connection::Unavailable { .. })
        });
        let Connection::Unavailable { reason, .. } = &state.connection else {
            unreachable!()
        };
        assert!(reason.contains(NO_LONGER_EXISTS), "{id}: {reason}");
        assert_eq!(state.task, None, "{id}");
        assert!(harness.sent().is_empty(), "{id}: {:#?}", harness.sent());
    }
    harness.stop();
}

#[test]
fn without_recover_an_open_takeover_stays_open() {
    let (mut harness, _) = takeover_setup();
    harness.start(
        &[
            preamble(),
            turn_ok_with(json!({"policy": "takeover"})),
            // The turn never finishes; the helper reads until Tandem lets go of it.
            vec![json!({"write_file": {
                "path": harness.project.join("src/cli.rs").to_str().unwrap(),
                "text": CLAUDE_CLI
            }})],
        ]
        .concat(),
    );
    harness.wait_ready();
    harness.send(Command::Takeover {
        request: TakeoverRequest::Rest,
        saved: Vec::new(),
    });
    let state = harness.wait_for("a takeover turn", |state| {
        matches!(state.turn, Some(TurnKind::Takeover { .. }))
    });
    let Some(TurnKind::Takeover { change_set: id, .. }) = state.turn.clone() else {
        unreachable!()
    };
    wait_for_cli(&harness, CLAUDE_CLI);
    harness.abandon();

    // A second companion of the project leaves the takeover alone. Claude is switched off,
    // so the helper never starts.
    harness.recover = false;
    harness.start_with(None, true);
    let state = harness.wait_for("the loaded project", |state| {
        matches!(state.connection, Connection::Unavailable { .. })
    });
    assert_eq!(open_change_sets(&harness), std::slice::from_ref(&id));
    assert!(
        state
            .change_sets
            .iter()
            .any(|set| set.id == id && set.status == ChangeSetStatus::Open),
        "{:#?}",
        state.change_sets
    );

    // The first companion of the project settles it.
    harness.recover = true;
    harness.start_with(None, true);
    harness.wait_for("the recovered takeover", |state| {
        state
            .change_sets
            .iter()
            .any(|set| set.id == id && set.status == ChangeSetStatus::Review)
    });
    assert!(open_change_sets(&harness).is_empty());
}

#[test]
fn suspend_closes_an_idle_conversation_and_reconnect_resumes_it() {
    let mut harness = Harness::started(
        &[
            preamble(),
            turn_ok(),
            vec![
                assistant("Hello."),
                turn_finished(3, "completed"),
                expect(json!({"type": "close_session"})),
                expect(json!({"type": "shutdown"})),
                json!({"expect_eof": true}),
            ],
        ]
        .concat(),
    );
    harness.wait_ready();
    harness.send(Command::Send("hi".into()));
    finished_with(&harness, "Hello.");

    harness.send(Command::Suspend);
    let state = harness.wait_for("a suspended conversation", |state| {
        state.connection == Connection::Suspended
    });
    assert_eq!(state.turn, None);
    assert_eq!(
        harness.exit_status(),
        Some(0),
        "sent: {:#?}",
        harness.sent()
    );

    // A reconnect runs the same script from its first line.
    harness.send(Command::Reconnect);
    let state = harness.wait_ready();
    let opened = harness.sent_of("open_session");
    assert_eq!(opened.len(), 2, "{opened:#?}");
    let reopened = opened.last().unwrap();
    assert_eq!(reopened["resume"], task(&state).session_id.as_str());
    assert!(reopened["session_id"].is_null(), "{reopened:#?}");
    // The script waits for a turn again, so it does not end cleanly.
    harness.stop();
}

#[test]
fn suspend_does_nothing_while_a_turn_runs() {
    let harness = Harness::started(
        &[
            preamble(),
            turn_ok(),
            vec![
                expect(json!({"type": "refresh_usage"})),
                reply_ok(json!({})),
                assistant("Done."),
                turn_finished(3, "completed"),
            ],
        ]
        .concat(),
    );
    harness.wait_ready();
    harness.send(Command::Send("hi".into()));
    harness.wait_for("a running turn", |state| state.turn.is_some());
    harness.send(Command::Suspend);
    // Sent only while the connection is ready, and handled after Suspend.
    harness.send(Command::RefreshUsage);
    let state = finished_with(&harness, "Done.");
    assert!(
        matches!(state.connection, Connection::Ready { .. }),
        "{:#?}",
        state.connection
    );
    assert!(harness.sent_of("close_session").is_empty());
    harness.finish();
}

#[test]
fn a_link_reads_and_drives_the_companion() {
    let harness = Harness::started(
        &[
            preamble(),
            turn_ok(),
            vec![
                assistant("Hello."),
                turn_finished(3, "completed"),
                expect(json!({"type": "refresh_usage"})),
                reply_ok(json!({})),
            ],
        ]
        .concat(),
    );
    harness.wait_ready();
    let link = harness.companion().link();
    assert!(Arc::ptr_eq(&link.state(), &harness.state()));

    link.send(Command::Send("hi".into()));
    finished_with(&harness, "Hello.");
    assert!(has_assistant(&link.state(), "Hello."));

    // Dropping the link leaves the companion running.
    drop(link);
    harness.send(Command::RefreshUsage);
    harness.finish();
}

/// Waits until the peer's assistant said `text` and its turn is over.
fn peer_finished_with(peer: &Peer, text: &str) -> Arc<ChatState> {
    peer.wait_for(&format!("a finished turn ending with {text:?}"), |state| {
        state.turn.is_none() && has_assistant(state, text)
    })
}

/// A turn that holds on for `ms` before Claude says `text` and the turn completes.
fn slow_turn(turn: Vec<Value>, ms: u64, text: &str) -> Vec<Value> {
    [
        turn,
        vec![
            json!({ "sleep_ms": ms }),
            assistant(text),
            turn_finished(3, "completed"),
        ],
    ]
    .concat()
}

/// A turn in which Claude says `text` and completes at once.
fn quick_turn(turn: Vec<Value>, text: &str) -> Vec<Value> {
    [turn, vec![assistant(text), turn_finished(3, "completed")]].concat()
}

/// A takeover setup with a second task, B, whose peer runs `peer_lines`; the harness opens
/// the takeover task, A, and its helper runs `lines`. Both connections are ready.
fn handover_setup(lines: &[Value], peer_lines: &[Value]) -> (Harness, Peer, ChatTask) {
    let (mut harness, a) = takeover_setup();
    let key = harness.key();
    let b = harness.with_store(|store| store.create_chat_task(&key).unwrap());
    harness.task = Some(a.id.clone());
    harness.start(lines);
    let peer = harness.start_peer(&b.id, peer_lines);
    assert_eq!(task(&harness.wait_ready()).id, a.id);
    assert_eq!(task(&peer.wait_ready()).id, b.id);
    (harness, peer, a)
}

fn take_over_step() -> Command {
    Command::Takeover {
        request: TakeoverRequest::Step,
        saved: Vec::new(),
    }
}

#[test]
fn two_conversations_run_turns_at_the_same_time() {
    let (mut harness, a, b) = two_tasks();
    harness.start(&[preamble(), slow_turn(turn_ok(), 300, "A done.")].concat());
    let peer = harness.start_peer(
        &b.id,
        &[preamble(), quick_turn(turn_ok(), "B done.")].concat(),
    );
    assert_eq!(task(&harness.wait_ready()).id, a.id);
    assert_eq!(task(&peer.wait_ready()).id, b.id);

    harness.send(Command::Send("Hello from A".into()));
    harness.wait_for("A's running turn", |state| state.turn.is_some());
    peer.send(Command::Send("Hello from B".into()));
    peer_finished_with(&peer, "B done.");
    assert_eq!(
        harness.state().turn,
        Some(TurnKind::Chat),
        "B's turn ran while A's turn ran"
    );

    finished_with(&harness, "A done.");
    assert_eq!(harness.gate.claims(), 0);
    peer.finish();
    harness.finish();
}

#[test]
fn a_handover_waits_while_another_conversation_runs() {
    let (harness, peer, a) = handover_setup(
        &[
            preamble(),
            quick_turn(turn_ok_with(json!({"policy": "takeover"})), "Step taken."),
        ]
        .concat(),
        &[preamble(), slow_turn(turn_ok(), 500, "B done.")].concat(),
    );
    let stored = || harness.with_store(|store| store.chat_task(&a.id).unwrap().unwrap());
    let before = stored();
    peer.send(Command::Send("Hello from B".into()));
    peer.wait_for("B's running turn", |state| state.turn.is_some());

    harness.send(take_over_step());
    let state = harness.wait_for("the handover banner", |state| {
        state.banner.as_deref() == Some(HANDOVER_WAITS)
    });
    assert!(peer.state().turn.is_some(), "B still runs");
    assert_eq!(state.turn, None);
    assert!(!state.preparing_takeover);
    assert_eq!(task(&state).mode, Mode::Guided);
    assert_eq!(stored(), before, "the task stays unchanged");
    assert!(state.change_sets.is_empty(), "{:#?}", state.change_sets);
    let sets = harness.with_store(|store| store.change_sets(&a.id).unwrap());
    assert!(sets.is_empty(), "no snapshot is taken: {sets:#?}");
    assert!(harness.sent_of("turn").is_empty(), "{:#?}", harness.sent());

    peer_finished_with(&peer, "B done.");
    harness.send(take_over_step());
    let state = finished_with(&harness, "Step taken.");
    assert_eq!(harness.sent_of("turn")[0]["policy"], "takeover");
    assert_eq!(state.change_sets.len(), 1, "{:#?}", state.change_sets);
    assert_eq!(state.banner, None);
    assert_eq!(harness.gate.claims(), 0);
    peer.finish();
    harness.finish();
}

#[test]
fn other_conversations_wait_during_a_handover() {
    let (harness, peer, _) = handover_setup(
        &[
            preamble(),
            slow_turn(
                turn_ok_with(json!({"policy": "takeover"})),
                500,
                "Step taken.",
            ),
        ]
        .concat(),
        &[preamble(), quick_turn(turn_ok(), "B done.")].concat(),
    );
    harness.send(take_over_step());
    harness.wait_for("A's takeover", |state| {
        matches!(state.turn, Some(TurnKind::Takeover { .. }))
    });

    peer.send(Command::Send("Hello from B".into()));
    let state = peer.wait_for("the handover banner", |state| {
        state.banner.as_deref() == Some(HANDOVER_RUNNING)
    });
    assert!(harness.state().turn.is_some(), "A's takeover still runs");
    assert_eq!(state.turn, None);
    assert!(state.items.is_empty(), "{:#?}", state.items);
    assert!(peer.sent_of("turn").is_empty(), "{:#?}", peer.sent());

    finished_with(&harness, "Step taken.");
    peer.send(Command::Send("Hello from B".into()));
    let state = peer_finished_with(&peer, "B done.");
    assert_eq!(peer.sent_of("turn").len(), 1);
    assert_eq!(state.banner, None);
    assert_eq!(state.items[0].kind, ItemKind::user("Hello from B"));
    peer.finish();
    harness.finish();
}

/// The `jobs` event with one job of `kind` (`agent`, `shell` or `workflow`) that goes on
/// after its turn, with the id `task_<kind>`, or with no job.
fn background(kind: Option<&str>) -> Value {
    let jobs: Vec<Value> = kind
        .into_iter()
        .map(|kind| json!({"id": format!("task_{kind}"), "kind": kind, "description": kind, "background": true}))
        .collect();
    event(json!({"event": "jobs", "jobs": jobs}))
}

#[test]
fn a_handover_waits_for_background_agents_of_another_conversation() {
    let (harness, peer, _) = handover_setup(
        &[
            preamble(),
            quick_turn(turn_ok_with(json!({"policy": "takeover"})), "Step taken."),
        ]
        .concat(),
        &[
            preamble(),
            turn_ok(),
            vec![
                background(Some("agent")),
                assistant("Started."),
                turn_finished(3, "completed"),
                expect(json!({"type": "stop_job", "job": "task_agent"})),
                reply_ok(json!({})),
                background(None),
            ],
        ]
        .concat(),
    );
    peer.send(Command::Send("Start an agent".into()));
    peer.wait_for("B's turn over with its agent", |state| {
        state.turn.is_none() && has_assistant(state, "Started.") && state.jobs.len() == 1
    });
    assert_eq!(harness.gate.claims(), 1, "B keeps its claim for the agent");

    harness.send(take_over_step());
    let state = harness.wait_for("the handover banner", |state| {
        state.banner.as_deref() == Some(HANDOVER_WAITS)
    });
    assert!(!state.preparing_takeover);
    assert!(harness.sent_of("turn").is_empty(), "{:#?}", harness.sent());

    peer.send(Command::StopJob("task_agent".into()));
    peer.wait_for("B's jobs to end", |state| state.jobs.is_empty());
    wait_for_claims(&harness.gate, 0);
    harness.send(take_over_step());
    finished_with(&harness, "Step taken.");
    assert_eq!(harness.sent_of("turn")[0]["policy"], "takeover");
    wait_for_claims(&harness.gate, 0);
    peer.finish();
    harness.finish();
}

#[test]
fn a_handover_does_not_wait_for_background_shells_of_another_conversation() {
    let (harness, peer, _) = handover_setup(
        &[
            preamble(),
            quick_turn(turn_ok_with(json!({"policy": "takeover"})), "Step taken."),
        ]
        .concat(),
        &[
            preamble(),
            turn_ok(),
            vec![
                background(Some("shell")),
                assistant("Started."),
                turn_finished(3, "completed"),
            ],
        ]
        .concat(),
    );
    peer.send(Command::Send("Start a shell".into()));
    peer.wait_for("B's turn over with its shell", |state| {
        state.turn.is_none() && has_assistant(state, "Started.") && state.jobs.len() == 1
    });
    wait_for_claims(&harness.gate, 0);

    harness.send(take_over_step());
    let state = finished_with(&harness, "Step taken.");
    assert_eq!(state.banner, None);
    assert_eq!(harness.sent_of("turn")[0]["policy"], "takeover");
    assert_eq!(peer.state().jobs.len(), 1, "B's shell still runs");
    peer.finish();
    harness.finish();
}

#[test]
fn a_takeover_that_leaves_a_background_agent_keeps_a_plain_claim() {
    let (harness, peer, _) = handover_setup(
        &[
            preamble(),
            turn_ok_with(json!({"policy": "takeover"})),
            vec![
                background(Some("agent")),
                assistant("Step taken."),
                turn_finished(3, "completed"),
                expect(json!({"type": "stop_job", "job": "task_agent"})),
                reply_ok(json!({})),
                background(None),
            ],
        ]
        .concat(),
        &[preamble(), quick_turn(turn_ok(), "B done.")].concat(),
    );
    harness.send(take_over_step());
    harness.wait_for("the takeover over with its agent", |state| {
        state.turn.is_none() && has_assistant(state, "Step taken.") && state.jobs.len() == 1
    });
    assert_eq!(harness.gate.claims(), 1, "A keeps a claim for its agent");

    // A handover would refuse B's turn with HANDOVER_RUNNING.
    peer.send(Command::Send("Hello from B".into()));
    let state = peer_finished_with(&peer, "B done.");
    assert_eq!(state.banner, None);

    harness.send(Command::StopJob("task_agent".into()));
    harness.wait_for("A's jobs to end", |state| state.jobs.is_empty());
    wait_for_claims(&harness.gate, 0);
    peer.finish();
    harness.finish();
}

#[test]
fn a_turn_claude_code_starts_by_itself_during_a_handover_is_stopped() {
    let (harness, peer, _) = handover_setup(
        &[
            preamble(),
            slow_turn(
                turn_ok_with(json!({"policy": "takeover"})),
                1000,
                "Step taken.",
            ),
        ]
        .concat(),
        &[
            preamble(),
            vec![
                expect(json!({"type": "refresh_usage"})),
                reply_ok(json!({})),
                event(json!({"event": "unprompted_turn_started"})),
                expect(json!({"type": "interrupt"})),
                reply_ok(json!({})),
                event(json!({"event": "unprompted_turn_finished"})),
            ],
        ]
        .concat(),
    );
    harness.send(take_over_step());
    harness.wait_for("A's takeover", |state| {
        matches!(state.turn, Some(TurnKind::Takeover { .. }))
    });

    // Lets B's script go on to Claude Code's own turn.
    peer.send(Command::RefreshUsage);
    let state = peer.wait_for("B's stopped turn", |state| {
        state.unprompted_turn.is_none()
            && state.items.last().map(|item| &item.kind)
                == Some(&ItemKind::Notice {
                    text: "Stopped.".into(),
                })
    });
    assert_eq!(state.banner.as_deref(), Some(HANDOVER_STOPS_WORK));
    assert!(harness.state().turn.is_some(), "A's takeover still runs");

    finished_with(&harness, "Step taken.");
    wait_for_claims(&harness.gate, 0);
    peer.finish();
    harness.finish();
}

#[test]
fn a_claude_mode_conversation_runs_beside_a_me_conversation() {
    let (mut harness, mut a, b) = two_tasks();
    a.builder = Builder::Claude;
    harness.with_store(|store| store.save_chat_task(&a).unwrap());
    harness.start(
        &[
            preamble(),
            slow_turn(turn_ok_with(json!({"policy": "agent"})), 300, "A done."),
        ]
        .concat(),
    );
    let peer = harness.start_peer(
        &b.id,
        &[
            preamble(),
            quick_turn(turn_ok_with(json!({"policy": "discuss"})), "B done."),
        ]
        .concat(),
    );
    assert_eq!(task(&harness.wait_ready()).builder, Builder::Claude);
    assert_eq!(task(&peer.wait_ready()).builder, Builder::Me);

    harness.send(Command::Send("Build it".into()));
    harness.wait_for("A's agent turn", |state| state.turn.is_some());
    peer.send(Command::Send("Talk it over".into()));
    peer_finished_with(&peer, "B done.");
    assert_eq!(
        harness.state().turn,
        Some(TurnKind::Agent),
        "B's discuss turn ran while A's agent turn ran"
    );

    finished_with(&harness, "A done.");
    peer.finish();
    harness.finish();
}

/// Changes the saved preferences through the store, as another conversation does.
fn save_prefs_elsewhere(harness: &Harness, change: impl FnOnce(&mut ChatPrefs)) {
    harness.with_store(|store| {
        let mut prefs = store.chat_prefs().unwrap();
        change(&mut prefs);
        store.save_chat_prefs(&prefs).unwrap();
    });
}

fn saved_prefs(harness: &Harness) -> ChatPrefs {
    harness.with_store(|store| store.chat_prefs().unwrap())
}

/// The `type` of every frame Tandem has written to the harness's helper so far.
fn sent_types(harness: &Harness) -> Vec<String> {
    harness
        .sent()
        .iter()
        .map(|frame| frame["type"].as_str().expect("a frame type").to_owned())
        .collect()
}

#[test]
fn a_turn_uses_the_model_another_conversation_chose() {
    let harness = Harness::started(
        &[
            preamble(),
            quick_turn(turn_ok_with(json!({"model": "opus"})), "Hello."),
        ]
        .concat(),
    );
    harness.wait_ready();
    save_prefs_elsewhere(&harness, |prefs| prefs.model = "opus".into());

    harness.send(Command::Send("hi".into()));
    let state = finished_with(&harness, "Hello.");
    assert_eq!(state.prefs.model, "opus");
    harness.finish();
}

#[test]
fn a_change_in_one_conversation_keeps_the_others_changes() {
    let harness = Harness::started(&preamble());
    harness.wait_ready();
    save_prefs_elsewhere(&harness, |prefs| prefs.model = "opus".into());

    harness.send(Command::SetEffort(Some("high".into())));
    let state = harness.wait_for("the high effort", |state| {
        state.prefs.effort.as_deref() == Some("high")
    });
    assert_eq!(state.prefs.model, "opus");
    let saved = saved_prefs(&harness);
    assert_eq!(saved.model, "opus");
    assert_eq!(saved.effort.as_deref(), Some("high"));
    harness.finish();
}

#[test]
fn refresh_prefs_updates_the_shown_prefs() {
    let harness = Harness::started(
        &[
            preamble(),
            vec![
                expect(json!({"type": "refresh_usage"})),
                reply_ok(json!({})),
            ],
        ]
        .concat(),
    );
    harness.wait_ready();
    save_prefs_elsewhere(&harness, |prefs| {
        prefs.model = "opus".into();
        prefs.permission_mode = PermissionMode::Bypass;
    });

    harness.send(Command::RefreshPrefs);
    let state = harness.wait_for("the saved prefs", |state| state.prefs.model == "opus");
    assert_eq!(state.prefs, saved_prefs(&harness));
    // Handled after RefreshPrefs, so every frame RefreshPrefs sent comes before it.
    harness.send(Command::RefreshUsage);
    harness.wait_sent("the refresh_usage frame", |sent| {
        sent.iter().any(|frame| frame["type"] == "refresh_usage")
    });
    assert_eq!(
        sent_types(&harness),
        ["hello", "open_session", "refresh_usage"]
    );
    harness.finish();
}

#[test]
fn a_mode_chosen_in_another_conversation_reaches_work_outside_a_turn() {
    let harness = Harness::started(
        &[
            preamble(),
            vec![
                expect(
                    json!({"type": "set_standing", "policy": "discuss", "permission_mode": "auto"}),
                ),
                reply_ok(json!({})),
                expect(json!({"type": "refresh_usage"})),
                reply_ok(json!({})),
            ],
        ]
        .concat(),
    );
    harness.wait_ready();
    save_prefs_elsewhere(&harness, |prefs| {
        prefs.permission_mode = PermissionMode::Auto;
    });
    harness.send(Command::RefreshPrefs);
    harness.wait_sent("the set_standing frame", |sent| {
        sent.iter().any(|frame| frame["type"] == "set_standing")
    });

    save_prefs_elsewhere(&harness, |prefs| prefs.model = "opus".into());
    harness.send(Command::RefreshPrefs);
    // Handled after RefreshPrefs, so every frame RefreshPrefs sent comes before it.
    harness.send(Command::RefreshUsage);
    harness.wait_sent("the refresh_usage frame", |sent| {
        sent.iter().any(|frame| frame["type"] == "refresh_usage")
    });
    assert_eq!(
        sent_types(&harness),
        ["hello", "open_session", "set_standing", "refresh_usage"],
        "a change that leaves the rules alone sends nothing"
    );
    harness.finish();
}

#[test]
fn a_turn_after_bypass_was_chosen_elsewhere_reopens_the_session() {
    let harness = Harness::started(
        &[
            preamble(),
            turn_ok_with(json!({"permission_mode": "ask"})),
            vec![
                assistant("first"),
                turn_finished(3, "completed"),
                expect(json!({"type": "close_session"})),
                reply_ok(json!({})),
            ],
            open_ok(json!({"permission_mode": "bypass", "session_id": null})),
            turn_ok_with(json!({"permission_mode": "bypass"})),
            vec![assistant("second"), turn_finished(6, "completed")],
        ]
        .concat(),
    );
    harness.wait_ready();
    harness.send(Command::Send("hi".into()));
    finished_with(&harness, "first");

    save_prefs_elsewhere(&harness, |prefs| {
        prefs.permission_mode = PermissionMode::Bypass;
    });
    harness.send(Command::Send("again".into()));
    let state = finished_with(&harness, "second");
    assert_eq!(state.prefs.permission_mode, PermissionMode::Bypass);
    assert_eq!(
        sent_types(&harness),
        [
            "hello",
            "open_session",
            "turn",
            "close_session",
            "open_session",
            "turn"
        ]
    );
    let opened = harness.sent_of("open_session");
    let session = opened[0]["session_id"].as_str().expect("a new session");
    assert_eq!(opened[1]["resume"], session);
    // The message says what Bypass allows, as when Bypass was chosen in this conversation.
    assert_eq!(
        harness.sent_of("turn")[1]["text"],
        format!("again\n\n{}", tandem_claude::prompts::BYPASS_EDITS)
    );
    harness.finish();
}
