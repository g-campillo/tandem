//! Conversations in parallel: a companion opens a given conversation and leaves the
//! project's selection alone, only the first companion of a project settles the takeovers
//! that Tandem closed during, an idle conversation can be suspended and resumed, and a link
//! drives a companion without owning it. Against the scripted fake helper: no Node, no
//! Claude.

mod support;

use serde_json::{Value, json};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use support::{Harness, event, expect, preamble, reply_ok, turn_finished, turn_ok, turn_ok_with};
use tandem_claude::{ChatState, Command, Connection, TakeoverRequest, TurnKind};
use tandem_core::chat::{ChangeSetStatus, ChatTask, ItemKind, Phase, Plan, PlanStep, StepKind};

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
fn takeover_setup() -> Harness {
    let harness = Harness::new();
    std::fs::write(harness.project.join("src/cli.rs"), CLI).unwrap();
    let key = harness.key();
    harness.with_store(|store| {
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
    });
    harness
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
    let mut harness = takeover_setup();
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
