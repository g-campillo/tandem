//! Who builds: a conversation where Claude builds runs agent turns, in which Claude does the
//! work directly, and the guided plan and steps are refused. A conversation where the user
//! builds keeps the guided flow. Against the scripted fake helper: no Node, no Claude.

mod support;

use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use support::{
    Harness, event, expect, hello, open_ok, permission_request, preamble, reply_ok, session_data,
    tool_request, turn_finished, turn_ok_with,
};
use tandem_claude::prompts::AGENT_LINE;
use tandem_claude::{ChatState, Command, Connection, TakeoverRequest, TurnKind};
use tandem_core::chat::{Builder, ChatPrefs, ChatTask, ItemKind, Phase, Plan, PlanStep, StepKind};

const CLAUDE_BUILDS: &str = "Claude builds in this conversation. Choose I build under Who builds to use the plan and its steps.";
const AGENT_NO_PLAN: &str =
    "Claude builds in this conversation, so there is no plan to propose. Do the work directly.";
/// The banner for an empty message, which no guided command sets.
const TYPE_A_MESSAGE: &str = "Type a message.";

fn assistant(text: &str) -> Value {
    event(json!({"event": "assistant_text", "text": text}))
}

/// Waits until the assistant said `text` and the turn is over.
fn finished_with(harness: &Harness, text: &str) -> Arc<ChatState> {
    harness.wait_for(&format!("a finished turn ending with {text:?}"), |state| {
        state.turn.is_none()
            && state
                .items
                .iter()
                .any(|item| item.kind == ItemKind::Assistant { text: text.into() })
    })
}

/// The `response` frame Tandem sent for helper request `id`.
fn response(harness: &Harness, id: &str) -> Value {
    harness
        .sent_of("response")
        .into_iter()
        .find(|frame| frame["id"] == id)
        .unwrap_or_else(|| panic!("no response to {id}"))
}

/// The message Tandem sends for `text` in an agent turn.
fn agent_text(text: &str) -> String {
    format!("{AGENT_LINE}\n\n{text}")
}

fn plan() -> Plan {
    Plan {
        goal: "Print results as JSON".into(),
        done_when: vec!["The output parses as JSON".into()],
        steps: vec![PlanStep {
            kind: StepKind::EditFile,
            target: "src/cli.rs".into(),
            summary: "Add `json` to Args".into(),
            language: "rust".into(),
        }],
    }
}

fn plan_input() -> Value {
    json!({
        "goal": "Print results as JSON",
        "done_when": ["The output parses as JSON"],
        "steps": [
            {"kind": "edit_file", "target": "src/cli.rs", "summary": "Add `json` to Args",
             "language": "rust"}
        ]
    })
}

/// A harness with one stored task of the project, built by `builder` in `phase`.
fn seeded(builder: Builder, phase: Phase, plan: Option<Plan>) -> (Harness, ChatTask) {
    let harness = Harness::new();
    let key = harness.key();
    let task = harness.with_store(|store| {
        let mut task = store.create_chat_task(&key).unwrap();
        task.title = "Print results as JSON".into();
        task.builder = builder;
        task.phase = phase;
        task.plan = plan;
        store.save_chat_task(&task).unwrap();
        task
    });
    (harness, task)
}

fn stored_task(harness: &Harness, id: &str) -> ChatTask {
    harness.with_store(|store| store.chat_task(id).unwrap().unwrap())
}

#[test]
fn a_claude_turn_sends_the_agent_policy_and_the_agent_line() {
    let (mut harness, _) = seeded(Builder::Claude, Phase::Discuss, None);
    harness.start(
        &[
            preamble(),
            turn_ok_with(json!({"policy": "agent", "text": agent_text("Add a flag")})),
            vec![json!({"sleep_ms": 500}), turn_finished(3, "completed")],
        ]
        .concat(),
    );
    harness.wait_ready();
    harness.send(Command::Send("Add a flag".into()));

    harness.wait_for("an agent turn", |state| state.turn == Some(TurnKind::Agent));
    let state = harness.wait_for("the end of the turn", |state| {
        state.turn.is_none() && state.task.as_ref().is_some_and(|task| task.session_started)
    });
    assert_eq!(state.banner, None);
    harness.finish();
}

#[test]
fn a_me_turn_in_discuss_is_unchanged() {
    let (mut harness, _) = seeded(Builder::Me, Phase::Discuss, None);
    harness.start(
        &[
            preamble(),
            turn_ok_with(json!({"policy": "discuss", "text": "Add a flag"})),
            vec![json!({"sleep_ms": 500}), turn_finished(3, "completed")],
        ]
        .concat(),
    );
    harness.wait_ready();
    harness.send(Command::Send("Add a flag".into()));

    harness.wait_for("a chat turn", |state| state.turn == Some(TurnKind::Chat));
    harness.wait_for("the end of the turn", |state| {
        state.turn.is_none() && state.task.as_ref().is_some_and(|task| task.session_started)
    });
    harness.finish();
}

#[test]
fn set_builder_applies_from_the_next_message_and_is_remembered() {
    let (mut harness, task) = seeded(Builder::Me, Phase::Discuss, None);
    harness.start(
        &[
            preamble(),
            vec![
                expect(
                    json!({"type": "set_standing", "policy": "agent", "permission_mode": "ask"}),
                ),
                reply_ok(json!({})),
            ],
            turn_ok_with(json!({"policy": "agent", "text": agent_text("Add a flag")})),
            vec![assistant("Done."), turn_finished(3, "completed")],
        ]
        .concat(),
    );
    harness.wait_ready();
    harness.send(Command::SetBuilder(Builder::Claude));

    let state = harness.wait_for("Claude builds", |state| {
        state
            .task
            .as_ref()
            .is_some_and(|task| task.builder == Builder::Claude)
            && state.prefs.last_builder == Builder::Claude
    });
    assert_eq!(state.turn, None);
    assert_eq!(stored_task(&harness, &task.id).builder, Builder::Claude);
    let prefs = harness.with_store(|store| store.chat_prefs().unwrap());
    assert_eq!(prefs.last_builder, Builder::Claude);

    harness.send(Command::Send("Add a flag".into()));
    finished_with(&harness, "Done.");
    assert_eq!(harness.sent_of("turn")[0]["policy"], "agent");
    harness.finish();
}

#[test]
fn the_session_opens_with_the_standing_policy_of_who_builds() {
    for (builder, policy) in [(Builder::Claude, "agent"), (Builder::Me, "discuss")] {
        let (mut harness, _) = seeded(builder, Phase::Discuss, None);
        harness.start(
            &[
                hello(),
                open_ok(json!({"policy": policy, "permission_mode": "ask"})),
            ]
            .concat(),
        );
        harness.wait_ready();
        harness.finish();
    }
}

#[test]
fn set_builder_tells_the_helper_at_once_and_only_on_a_change() {
    let (mut harness, _) = seeded(Builder::Me, Phase::Discuss, None);
    harness.start(
        &[
            preamble(),
            vec![
                expect(
                    json!({"type": "set_standing", "policy": "agent", "permission_mode": "ask"}),
                ),
                reply_ok(json!({})),
                expect(
                    json!({"type": "set_standing", "policy": "discuss", "permission_mode": "ask"}),
                ),
                reply_ok(json!({})),
            ],
        ]
        .concat(),
    );
    harness.wait_ready();
    harness.send(Command::SetBuilder(Builder::Claude));
    harness.send(Command::SetBuilder(Builder::Claude));
    harness.send(Command::SetBuilder(Builder::Me));

    harness.wait_sent("two set_standing frames", |sent| {
        sent.iter()
            .filter(|frame| frame["type"] == "set_standing")
            .count()
            == 2
    });
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        harness.sent_of("set_standing").len(),
        2,
        "the repeated choice sent nothing"
    );
    harness.finish();
}

#[test]
fn set_builder_without_a_ready_session_sends_nothing() {
    let (mut harness, _) = seeded(Builder::Me, Phase::Discuss, None);
    let mut session = session_data();
    session["auth"] = json!({"ok": false, "reason": "signed_out",
        "detail": "Claude Code is not signed in."});
    harness.start(
        &[
            hello(),
            vec![expect(json!({"type": "open_session"})), reply_ok(session)],
        ]
        .concat(),
    );
    harness.wait_for("signed out", |state| {
        matches!(state.connection, Connection::SignedOut { .. })
    });
    harness.send(Command::SetBuilder(Builder::Claude));
    harness.wait_for("Claude builds", |state| {
        state
            .task
            .as_ref()
            .is_some_and(|task| task.builder == Builder::Claude)
    });
    std::thread::sleep(Duration::from_millis(300));
    assert!(harness.sent_of("set_standing").is_empty());
    harness.finish();
}

#[test]
fn set_builder_while_a_turn_runs_changes_only_the_next_turn() {
    let (mut harness, task) = seeded(Builder::Me, Phase::Discuss, None);
    harness.start(
        &[
            preamble(),
            turn_ok_with(json!({"policy": "discuss", "text": "First"})),
            vec![
                // The permission card holds the turn while the builder changes.
                permission_request("r1", "npm test"),
                expect(
                    json!({"type": "set_standing", "policy": "agent", "permission_mode": "ask"}),
                ),
                reply_ok(json!({})),
                expect(json!({"type": "response", "id": "r1", "allow": true})),
                assistant("First reply."),
                turn_finished(3, "completed"),
            ],
            turn_ok_with(json!({"policy": "agent", "text": agent_text("Second")})),
            vec![assistant("Second reply."), turn_finished(4, "completed")],
        ]
        .concat(),
    );
    harness.wait_ready();
    harness.send(Command::Send("First".into()));
    harness.wait_for("the permission card", |state| {
        state.pending_permission.is_some()
    });

    harness.send(Command::SetBuilder(Builder::Claude));
    let state = harness.wait_for("Claude builds", |state| {
        state
            .task
            .as_ref()
            .is_some_and(|task| task.builder == Builder::Claude)
    });
    assert_eq!(
        state.turn,
        Some(TurnKind::Chat),
        "the running turn stays a chat turn"
    );
    assert_eq!(stored_task(&harness, &task.id).builder, Builder::Claude);

    harness.send(Command::Permission { allow: true });
    finished_with(&harness, "First reply.");
    harness.send(Command::Send("Second".into()));
    finished_with(&harness, "Second reply.");
    let policies: Vec<Value> = harness
        .sent_of("turn")
        .iter()
        .map(|frame| frame["policy"].clone())
        .collect();
    assert_eq!(policies, [json!("discuss"), json!("agent")]);
    harness.finish();
}

#[test]
fn guided_commands_are_refused_while_claude_builds() {
    let (mut harness, task) = seeded(Builder::Claude, Phase::Build, Some(plan()));
    harness.start(&preamble());
    harness.wait_ready();

    let commands = [
        Command::CheckMyWork,
        Command::ChooseGuided,
        Command::GuideStep,
        Command::Takeover {
            request: TakeoverRequest::Step,
            saved: vec![],
        },
        Command::Takeover {
            request: TakeoverRequest::Rest,
            saved: vec![],
        },
    ];
    for command in commands {
        // An empty message sets another banner, so each command's banner is its own.
        harness.send(Command::Send(String::new().into()));
        harness.wait_for("the empty-message banner", |state| {
            state.banner.as_deref() == Some(TYPE_A_MESSAGE)
        });
        harness.send(command.clone());
        let state = harness.wait_for(&format!("the banner for {command:?}"), |state| {
            state.banner.as_deref() == Some(CLAUDE_BUILDS)
        });
        assert_eq!(state.turn, None, "{command:?}");
        assert!(!state.preparing_takeover, "{command:?}");
    }

    let state = harness.state();
    assert!(harness.sent_of("turn").is_empty());
    assert!(state.change_sets.is_empty());
    let stored = harness.with_store(|store| store.change_sets(&task.id).unwrap());
    assert!(stored.is_empty(), "no change set is created");
    let saved = stored_task(&harness, &task.id);
    assert_eq!((saved.phase, saved.current_step), (Phase::Build, 0));
    harness.finish();
}

#[test]
fn propose_plan_in_an_agent_turn_is_refused() {
    let (mut harness, task) = seeded(Builder::Claude, Phase::Discuss, None);
    harness.start(
        &[
            preamble(),
            turn_ok_with(json!({"policy": "agent"})),
            vec![
                tool_request("r1", "propose_plan", plan_input()),
                expect(json!({"type": "response", "id": "r1", "ok": false, "text": AGENT_NO_PLAN})),
                assistant("I will do the work directly."),
                turn_finished(3, "completed"),
            ],
        ]
        .concat(),
    );
    harness.wait_ready();
    harness.send(Command::Send("Plan a --json flag".into()));
    let state = finished_with(&harness, "I will do the work directly.");

    let refused = response(&harness, "r1");
    assert_eq!(refused["ok"], false);
    assert_eq!(refused["text"], AGENT_NO_PLAN);
    let current = state.task.clone().unwrap();
    assert_eq!(current.phase, Phase::Discuss);
    assert_eq!(current.plan, None);
    assert!(
        !state
            .items
            .iter()
            .any(|item| matches!(item.kind, ItemKind::Plan { .. }))
    );
    assert_eq!(stored_task(&harness, &task.id).phase, Phase::Discuss);
    harness.finish();
}

#[test]
fn a_new_task_starts_with_the_last_builder() {
    let mut harness = Harness::new();
    harness.with_store(|store| {
        store
            .save_chat_prefs(&ChatPrefs {
                last_builder: Builder::Claude,
                ..ChatPrefs::default()
            })
            .unwrap()
    });
    harness.start(&preamble());

    let state = harness.wait_ready();
    let task = state.task.clone().expect("a created task");
    assert_eq!(task.builder, Builder::Claude);
    assert_eq!(stored_task(&harness, &task.id).builder, Builder::Claude);
    harness.finish();
}

#[test]
fn new_task_starts_with_the_last_builder_not_the_current_one() {
    let (mut harness, first) = seeded(Builder::Me, Phase::Discuss, None);
    harness.with_store(|store| {
        store
            .save_chat_prefs(&ChatPrefs {
                last_builder: Builder::Claude,
                ..ChatPrefs::default()
            })
            .unwrap()
    });
    harness.start(
        &[
            preamble(),
            turn_ok_with(json!({"policy": "discuss", "text": "Hello"})),
            vec![
                assistant("Hi."),
                turn_finished(3, "completed"),
                expect(json!({"type": "close_session"})),
                reply_ok(json!({})),
            ],
            open_ok(json!({"resume": null})),
        ]
        .concat(),
    );
    harness.wait_ready();
    harness.send(Command::Send("Hello".into()));
    finished_with(&harness, "Hi.");

    harness.send(Command::NewTask);
    let state = harness.wait_for("the new task", |state| {
        state.task.as_ref().is_some_and(|task| task.id != first.id)
    });
    let created = state.task.clone().unwrap();
    assert_eq!(created.builder, Builder::Claude);
    assert_eq!(stored_task(&harness, &created.id).builder, Builder::Claude);
    assert_eq!(stored_task(&harness, &first.id).builder, Builder::Me);
    harness.wait_sent("the new task's session", |sent| {
        sent.iter()
            .filter(|frame| frame["type"] == "open_session")
            .count()
            == 2
    });
    harness.finish();
}
