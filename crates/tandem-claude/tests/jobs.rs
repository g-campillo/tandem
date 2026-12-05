//! The work Claude Code runs beside the conversation, and the turns it starts on its own,
//! against the scripted fake helper.

mod support;

use serde_json::{Value, json};
use support::{
    Harness, event, expect, open_ok, preamble, reply_error, reply_ok, turn_finished, turn_ok,
    wait_for_claims,
};
use tandem_claude::protocol::JobKind;
use tandem_claude::view;
use tandem_claude::{
    Command, Connection, JobOutput, Progress, ProgressState, SubagentEntry, SubagentKind,
};
use tandem_core::chat::ItemKind;

/// A job as the helper sends it, with its id as its description, started at 1000 ms.
fn job(id: &str, kind: &str, background: bool) -> Value {
    json!({
        "id": id, "kind": kind, "description": id, "tool_use_id": null, "agent_type": null,
        "background": background, "started_ms": 1000, "last_tool": null, "summary": null,
        "workflow": null
    })
}

fn jobs(list: &[Value]) -> Value {
    event(json!({"event": "jobs", "jobs": list}))
}

#[test]
fn jobs_replace_the_list_and_outlive_the_turn() {
    let harness = Harness::started(
        &[
            preamble(),
            turn_ok(),
            vec![
                jobs(&[
                    job("task_agent", "agent", false),
                    job("task_shell", "shell", true),
                ]),
                turn_finished(3, "completed"),
                jobs(&[job("task_shell", "shell", true)]),
            ],
        ]
        .concat(),
    );
    harness.wait_ready();
    harness.send(Command::Send("Run it".into()));
    let state = harness.wait_for("one job after the turn", |state| {
        state.turn.is_none() && state.jobs.len() == 1
    });
    assert_eq!(state.jobs[0].id, "task_shell");
    assert_eq!(state.jobs[0].kind, JobKind::Shell);
    assert_eq!(state.turn, None);
    assert!(view::claude_works(&state), "the shell still runs");
    harness.finish();
}

#[test]
fn a_conversation_with_jobs_is_not_suspended() {
    let harness = Harness::started(
        &[
            preamble(),
            vec![
                jobs(&[job("task_shell", "shell", true)]),
                expect(json!({"type": "refresh_usage"})),
                reply_ok(json!({})),
            ],
        ]
        .concat(),
    );
    harness.wait_ready();
    harness.wait_for("the jobs", |state| !state.jobs.is_empty());
    harness.send(Command::Suspend);
    harness.send(Command::RefreshUsage);
    harness.wait_sent("refresh_usage", |sent| {
        sent.iter().any(|frame| frame["type"] == "refresh_usage")
    });
    assert!(harness.sent_of("close_session").is_empty());
    assert!(matches!(
        harness.state().connection,
        Connection::Ready { .. }
    ));
    harness.finish();
}

#[test]
fn stop_job_asks_the_helper_to_stop_that_job() {
    let harness = Harness::started(
        &[
            preamble(),
            vec![
                jobs(&[job("task_shell", "shell", true)]),
                expect(json!({"type": "stop_job", "job": "task_shell"})),
                reply_ok(json!({})),
                jobs(&[]),
            ],
        ]
        .concat(),
    );
    harness.wait_ready();
    harness.wait_for("the shell", |state| !state.jobs.is_empty());
    harness.send(Command::StopJob("task_shell".into()));
    let state = harness.wait_for("no jobs", |state| state.jobs.is_empty());
    assert!(!view::claude_works(&state), "nothing runs any more");
    harness.finish();
}

/// Asks for the output of the shell `task_shell` and waits for its answer, which the
/// helper gives with `reply`.
fn read_shell_output(reply: Value) -> JobOutput {
    let harness = Harness::started(
        &[
            preamble(),
            vec![
                jobs(&[job("task_shell", "shell", true)]),
                expect(json!({"type": "read_job_output", "job": "task_shell"})),
                reply,
            ],
        ]
        .concat(),
    );
    harness.wait_ready();
    harness.wait_for("the shell", |state| !state.jobs.is_empty());
    harness.send(Command::ReadJobOutput("task_shell".into()));
    let state = harness.wait_for("the shell's output", |state| state.job_output.is_some());
    harness.finish();
    state.job_output.clone().unwrap()
}

#[test]
fn read_job_output_fills_the_job_output() {
    let output = read_shell_output(reply_ok(json!({"output": "ready\n", "truncated": true})));
    assert_eq!(
        output,
        JobOutput {
            job: "task_shell".into(),
            text: "ready\n".into(),
            truncated: true,
            error: None,
        }
    );
}

#[test]
fn a_failed_read_keeps_its_reason() {
    let output = read_shell_output(reply_error("internal", "No task found with ID: task_shell"));
    assert_eq!(
        output,
        JobOutput {
            job: "task_shell".into(),
            text: String::new(),
            truncated: false,
            error: Some("No task found with ID: task_shell".into()),
        }
    );
}

#[test]
fn jobs_are_forgotten_when_the_helper_stops() {
    let harness = Harness::started(
        &[
            preamble(),
            vec![
                jobs(&[job("task_shell", "shell", true)]),
                json!({"exit": 1}),
            ],
        ]
        .concat(),
    );
    let state = harness.wait_for("a failed connection", |state| {
        matches!(state.connection, Connection::Failed { .. })
    });
    assert!(state.jobs.is_empty(), "{:?}", state.jobs);
}

#[test]
fn stop_interrupts_a_turn_claude_code_started_on_its_own() {
    let harness = Harness::started(
        &[
            preamble(),
            vec![
                event(json!({"event": "unprompted_turn_started"})),
                event(json!({"event": "progress", "state": "thinking", "tool": null})),
                expect(json!({"type": "interrupt"})),
                reply_ok(json!({})),
                event(json!({"event": "unprompted_turn_finished"})),
            ],
        ]
        .concat(),
    );
    harness.wait_ready();
    let state = harness.wait_for("Claude Code's own turn", |state| {
        state.unprompted_turn.is_some() && state.progress.is_some()
    });
    assert_eq!(state.turn, None);
    assert!(view::claude_works(&state), "its own turn is work");
    assert_eq!(
        state.progress,
        Some(Progress {
            state: ProgressState::Thinking,
            tool: None,
        })
    );

    harness.send(Command::Stop);
    let state = harness.wait_for("the Stopped notice", |state| {
        state.unprompted_turn.is_none()
            && state.items.last().map(|item| &item.kind)
                == Some(&ItemKind::Notice {
                    text: "Stopped.".into(),
                })
    });
    assert!(!state.stopping);
    assert_eq!(state.progress, None);
    assert!(!view::claude_works(&state));
    harness.finish();
}

#[test]
fn a_turn_claude_code_started_on_its_own_keeps_the_conversation_open_until_it_ends() {
    let mut harness = Harness::started(
        &[
            preamble(),
            vec![
                event(json!({"event": "unprompted_turn_started"})),
                event(json!({"event": "assistant_text", "text": "The logs are quiet."})),
                expect(json!({"type": "refresh_usage"})),
                reply_ok(json!({})),
                event(json!({"event": "unprompted_turn_finished"})),
                expect(json!({"type": "close_session"})),
                expect(json!({"type": "shutdown"})),
                json!({"expect_eof": true}),
            ],
        ]
        .concat(),
    );
    harness.wait_ready();
    harness.wait_for("Claude Code's own turn and its text", |state| {
        state.unprompted_turn.is_some() && !state.items.is_empty()
    });
    harness.send(Command::Suspend);
    harness.send(Command::RefreshUsage);
    harness.wait_sent("refresh_usage", |sent| {
        sent.iter().any(|frame| frame["type"] == "refresh_usage")
    });
    assert!(harness.sent_of("close_session").is_empty());

    let state = harness.wait_for("the end of its own turn", |state| {
        state.unprompted_turn.is_none()
    });
    assert_eq!(
        state.items.last().map(|item| &item.kind),
        Some(&ItemKind::Assistant {
            text: "The logs are quiet.".into()
        }),
        "a turn that was not stopped ends without a notice"
    );
    harness.send(Command::Suspend);
    harness.wait_for("a suspended conversation", |state| {
        state.connection == Connection::Suspended
    });
    assert_eq!(harness.stop(), Some(0), "sent: {:#?}", harness.sent());
}

/// A `subagent_text` event from the helper.
fn subagent_text(parent: &str, kind: &str, text: &str) -> Value {
    event(json!({"event": "subagent_text", "parent": parent, "kind": kind, "text": text}))
}

/// Claude's Agent call `toolu_j`, which starts a subagent.
fn agent_call() -> Value {
    event(json!({
        "event": "activity", "kind": "tool", "label": "Agent", "id": "toolu_j", "tool": "Agent",
        "parent": null,
        "detail": {"type": "agent", "description": "Find callers", "subagent_type": "explorer"}
    }))
}

fn entry(kind: SubagentKind, text: &str, at: usize) -> SubagentEntry {
    SubagentEntry {
        kind,
        text: text.into(),
        at,
    }
}

#[test]
fn subagent_text_is_kept_per_subagent_with_its_place() {
    let harness = Harness::started(
        &[
            preamble(),
            turn_ok(),
            vec![
                agent_call(),
                subagent_text("toolu_j", "prompt", "Find the callers of parse."),
                subagent_text("toolu_j", "text", "Searching src."),
                event(json!({
                    "event": "activity", "kind": "search", "label": "\"parse\"", "id": "toolu_g",
                    "tool": "Grep", "parent": "toolu_j", "detail": null
                })),
                subagent_text("toolu_j", "text", "Done."),
                turn_finished(3, "completed"),
            ],
        ]
        .concat(),
    );
    harness.wait_ready();
    harness.send(Command::Send("Find the callers".into()));
    let state = harness.wait_for("the subagent's text after the turn", |state| {
        state.turn.is_none()
            && state
                .subagents
                .get("toolu_j")
                .is_some_and(|entries| entries.len() == 3)
    });
    let nested = state
        .items
        .iter()
        .position(
            |item| matches!(&item.kind, ItemKind::Activity { id: Some(id), .. } if id == "toolu_g"),
        )
        .expect("the subagent's own tool call");
    assert_eq!(
        state.subagents["toolu_j"],
        [
            entry(SubagentKind::Prompt, "Find the callers of parse.", nested),
            entry(SubagentKind::Text, "Searching src.", nested),
            entry(SubagentKind::Text, "Done.", nested + 1),
        ]
    );
    assert_eq!(state.subagents.len(), 1);
    harness.finish();
}

#[test]
fn a_second_prompt_and_unknown_kinds_are_dropped() {
    let harness = Harness::started(
        &[
            preamble(),
            vec![
                subagent_text("toolu_j", "prompt", "Find the callers of parse."),
                subagent_text("toolu_j", "prompt", "Find the callers of parse, again."),
                subagent_text("toolu_j", "summary", "A kind a newer helper adds."),
                subagent_text("toolu_j", "text", "  "),
                subagent_text("", "text", "Nobody's."),
                subagent_text("toolu_j", "text", "Done."),
            ],
        ]
        .concat(),
    );
    harness.wait_ready();
    let state = harness.wait_for("the subagent's last text", |state| {
        state
            .subagents
            .get("toolu_j")
            .is_some_and(|entries| entries.iter().any(|entry| entry.text == "Done."))
    });
    assert_eq!(
        state.subagents["toolu_j"],
        [
            entry(SubagentKind::Prompt, "Find the callers of parse.", 0),
            entry(SubagentKind::Text, "Done.", 0),
        ]
    );
    assert_eq!(state.subagents.len(), 1, "{:?}", state.subagents);
    harness.finish();
}

#[test]
fn switching_task_forgets_subagent_text() {
    let harness = Harness::started(
        &[
            preamble(),
            turn_ok(),
            vec![
                agent_call(),
                subagent_text("toolu_j", "prompt", "Find the callers of parse."),
                turn_finished(3, "completed"),
                expect(json!({"type": "close_session"})),
                reply_ok(json!({})),
            ],
            open_ok(json!({"resume": null})),
        ]
        .concat(),
    );
    harness.wait_ready();
    harness.send(Command::Send("Find the callers".into()));
    let state = harness.wait_for("the subagent's prompt after the turn", |state| {
        state.turn.is_none() && !state.subagents.is_empty()
    });
    let first = state.task.clone().unwrap();
    harness.send(Command::NewTask);
    let state = harness.wait_for("the new task", |state| {
        state.task.as_ref().is_some_and(|task| task.id != first.id)
    });
    assert!(state.subagents.is_empty(), "{:?}", state.subagents);
    // The new task's session opens after the old one closes; the script ends with it.
    harness.wait_sent("the new task's session", |sent| {
        sent.iter()
            .filter(|frame| frame["type"] == "open_session")
            .count()
            == 2
    });
    harness.wait_ready();
    harness.finish();
}

#[test]
fn a_background_agent_keeps_the_gate_claim_until_it_ends() {
    let harness = Harness::started(
        &[
            preamble(),
            turn_ok(),
            vec![
                jobs(&[job("task_agent", "agent", true)]),
                turn_finished(3, "completed"),
                expect(json!({"type": "stop_job", "job": "task_agent"})),
                reply_ok(json!({})),
                jobs(&[]),
            ],
        ]
        .concat(),
    );
    harness.wait_ready();
    harness.send(Command::Send("Start an agent".into()));
    harness.wait_for("the agent after the turn", |state| {
        state.turn.is_none() && !state.jobs.is_empty()
    });
    assert_eq!(
        harness.gate.claims(),
        1,
        "the turn's claim stays while the agent runs"
    );

    harness.send(Command::StopJob("task_agent".into()));
    harness.wait_for("no jobs", |state| state.jobs.is_empty());
    wait_for_claims(&harness.gate, 0);
    harness.finish();
}

#[test]
fn a_workflow_keeps_the_gate_claim_and_a_shell_does_not() {
    let harness = Harness::started(
        &[
            preamble(),
            turn_ok(),
            vec![
                jobs(&[
                    job("task_workflow", "workflow", true),
                    job("task_shell", "shell", true),
                ]),
                turn_finished(3, "completed"),
                expect(json!({"type": "stop_job", "job": "task_workflow"})),
                reply_ok(json!({})),
                jobs(&[job("task_shell", "shell", true)]),
            ],
        ]
        .concat(),
    );
    harness.wait_ready();
    harness.send(Command::Send("Start a workflow".into()));
    harness.wait_for("the workflow and the shell after the turn", |state| {
        state.turn.is_none() && state.jobs.len() == 2
    });
    assert_eq!(
        harness.gate.claims(),
        1,
        "the turn's claim stays while the workflow runs"
    );

    harness.send(Command::StopJob("task_workflow".into()));
    let state = harness.wait_for("the shell alone", |state| state.jobs.len() == 1);
    assert_eq!(state.jobs[0].kind, JobKind::Shell);
    wait_for_claims(&harness.gate, 0);
    assert_eq!(harness.state().jobs.len(), 1, "the shell still runs");
    harness.finish();
}

#[test]
fn a_turn_claude_code_starts_by_itself_holds_the_gate_claim() {
    let harness = Harness::started(
        &[
            preamble(),
            vec![
                event(json!({"event": "unprompted_turn_started"})),
                expect(json!({"type": "interrupt"})),
                reply_ok(json!({})),
                event(json!({"event": "unprompted_turn_finished"})),
            ],
        ]
        .concat(),
    );
    harness.wait_ready();
    harness.wait_for("Claude Code's own turn", |state| {
        state.unprompted_turn.is_some()
    });
    wait_for_claims(&harness.gate, 1);

    harness.send(Command::Stop);
    harness.wait_for("the end of its own turn", |state| {
        state.unprompted_turn.is_none()
    });
    wait_for_claims(&harness.gate, 0);
    harness.finish();
}
