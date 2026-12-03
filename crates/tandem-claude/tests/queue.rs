//! Messages sent while Claude works, against the scripted fake helper: Steer gives the
//! message to the running turn, the queue waits for the running turn, Stop and a failed turn
//! pause it, and Send now resumes it.

mod support;

use serde_json::{Value, json};
use std::sync::Arc;
use support::{
    Harness, event, expect, open_ok, preamble, reply_error, reply_ok, turn_finished, turn_ok_with,
};
use tandem_claude::{ChatState, Command, Connection, UserMessage};
use tandem_core::chat::{Attachment, AttachmentKind, ChatPrefs, ItemKind, WhileWorking};

/// The last thing Claude says in a script's final turn.
const DONE: &str = "Done.";

fn assistant(text: &str) -> Value {
    event(json!({"event": "assistant_text", "text": text}))
}

/// A harness whose saved preference queues the messages sent while Claude works.
fn queueing() -> Harness {
    let harness = Harness::new();
    harness.with_store(|store| {
        store
            .save_chat_prefs(&ChatPrefs {
                while_working: WhileWorking::Queue,
                ..ChatPrefs::default()
            })
            .unwrap()
    });
    harness
}

/// The texts of the user's messages in the transcript, in order.
fn user_texts(state: &ChatState) -> Vec<&str> {
    state
        .items
        .iter()
        .filter_map(|item| match &item.kind {
            ItemKind::User { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

/// The texts of the queued messages, oldest first.
fn queued_texts(state: &ChatState) -> Vec<&str> {
    state
        .queued
        .iter()
        .map(|queued| queued.message.text.as_str())
        .collect()
}

/// The text of every `turn` frame Tandem sent, in order.
fn turn_texts(harness: &Harness) -> Vec<String> {
    harness
        .sent_of("turn")
        .iter()
        .map(|frame| frame["text"].as_str().unwrap_or_default().to_owned())
        .collect()
}

/// Waits until Claude said `DONE` and the turn is over.
fn finished(harness: &Harness) -> Arc<ChatState> {
    harness.wait_for("the last turn to finish", |state| {
        state.turn.is_none()
            && state
                .items
                .iter()
                .any(|item| item.kind == ItemKind::Assistant { text: DONE.into() })
    })
}

/// Sends `first` and waits for its turn, then sends `message` while Claude works.
fn send_during_first(harness: &Harness, message: impl Into<UserMessage>) {
    harness.wait_ready();
    harness.send(Command::Send("first".into()));
    harness.wait_for("the first turn", |state| state.turn.is_some());
    harness.send(Command::Send(message.into()));
}

/// Sends `first` and waits for its turn, then sends `second` and waits until it is queued.
fn queue_behind_first(harness: &Harness) {
    send_during_first(harness, "second");
    harness.wait_for("a queued message", |state| state.queued.len() == 1);
}

#[test]
fn a_message_sent_while_claude_works_waits_and_goes_when_the_turn_completes() {
    let mut harness = queueing();
    harness.start(
        &[
            preamble(),
            turn_ok_with(json!({"text": "first"})),
            vec![json!({"sleep_ms": 800}), turn_finished(3, "completed")],
            turn_ok_with(json!({"text": "second"})),
            vec![assistant(DONE), turn_finished(4, "completed")],
        ]
        .concat(),
    );
    queue_behind_first(&harness);

    let waiting = harness.state();
    assert!(waiting.turn.is_some());
    assert_eq!(queued_texts(&waiting), ["second"]);
    assert_eq!(user_texts(&waiting), ["first"]);
    assert!(!waiting.queue_paused);
    assert_eq!(waiting.banner, None);

    let state = finished(&harness);
    assert_eq!(user_texts(&state), ["first", "second"]);
    assert!(state.queued.is_empty());
    assert!(!state.queue_paused);
    assert_eq!(turn_texts(&harness), ["first", "second"]);
    harness.finish();
}

#[test]
fn stop_pauses_the_queue_and_send_now_sends_it() {
    let mut harness = queueing();
    harness.start(
        &[
            preamble(),
            turn_ok_with(json!({"text": "first"})),
            vec![
                expect(json!({"type": "interrupt"})),
                reply_ok(json!({})),
                turn_finished(3, "interrupted"),
            ],
            turn_ok_with(json!({"text": "second"})),
            vec![assistant(DONE), turn_finished(5, "completed")],
        ]
        .concat(),
    );
    queue_behind_first(&harness);
    harness.send(Command::Stop);

    let stopped = harness.wait_for("a stopped turn and a paused queue", |state| {
        state.turn.is_none() && state.queue_paused
    });
    assert_eq!(queued_texts(&stopped), ["second"]);
    assert_eq!(turn_texts(&harness), ["first"]);

    harness.send(Command::ResumeQueue);
    let state = finished(&harness);
    assert_eq!(user_texts(&state), ["first", "second"]);
    assert!(state.queued.is_empty());
    assert!(!state.queue_paused);
    assert_eq!(turn_texts(&harness), ["first", "second"]);
    harness.finish();
}

#[test]
fn a_failed_turn_pauses_the_queue() {
    let mut harness = queueing();
    harness.start(
        &[
            preamble(),
            turn_ok_with(json!({"text": "first"})),
            vec![json!({"sleep_ms": 800}), turn_finished(3, "error")],
        ]
        .concat(),
    );
    queue_behind_first(&harness);

    let state = harness.wait_for("a failed turn and a paused queue", |state| {
        state.turn.is_none() && state.queue_paused
    });
    assert_eq!(queued_texts(&state), ["second"]);
    assert_eq!(user_texts(&state), ["first"]);
    assert_eq!(turn_texts(&harness), ["first"]);
    harness.finish();
}

#[test]
fn a_helper_that_stops_during_the_turn_pauses_the_queue() {
    let mut harness = queueing();
    harness.start(
        &[
            preamble(),
            turn_ok_with(json!({"text": "first"})),
            vec![json!({"sleep_ms": 800}), json!({"exit": 1})],
        ]
        .concat(),
    );
    queue_behind_first(&harness);

    let state = harness.wait_for("a failed connection", |state| {
        matches!(state.connection, Connection::Failed { .. })
    });
    assert_eq!(state.turn, None);
    assert_eq!(queued_texts(&state), ["second"]);
    assert!(state.queue_paused);
}

#[test]
fn a_new_queued_message_resumes_a_paused_queue() {
    let mut harness = queueing();
    harness.start(
        &[
            preamble(),
            turn_ok_with(json!({"text": "first"})),
            vec![
                expect(json!({"type": "interrupt"})),
                reply_ok(json!({})),
                turn_finished(3, "interrupted"),
            ],
            turn_ok_with(json!({"text": "third"})),
            vec![json!({"sleep_ms": 800}), turn_finished(5, "completed")],
            turn_ok_with(json!({"text": "second"})),
            vec![turn_finished(6, "completed")],
            turn_ok_with(json!({"text": "fourth"})),
            vec![assistant(DONE), turn_finished(7, "completed")],
        ]
        .concat(),
    );
    queue_behind_first(&harness);
    harness.send(Command::Stop);
    harness.wait_for("a stopped turn and a paused queue", |state| {
        state.turn.is_none() && state.queue_paused
    });

    harness.send(Command::Send("third".into()));
    let third = harness.wait_for("the third message's turn", |state| {
        state.turn.is_some() && user_texts(state).contains(&"third")
    });
    assert_eq!(queued_texts(&third), ["second"]);
    assert!(third.queue_paused);

    harness.send(Command::Send("fourth".into()));
    let resumed = harness.wait_for("a second queued message", |state| state.queued.len() == 2);
    assert_eq!(queued_texts(&resumed), ["second", "fourth"]);
    assert!(!resumed.queue_paused);

    let state = finished(&harness);
    assert_eq!(user_texts(&state), ["first", "third", "second", "fourth"]);
    assert!(state.queued.is_empty());
    assert_eq!(turn_texts(&harness), ["first", "third", "second", "fourth"]);
    harness.finish();
}

#[test]
fn unqueueing_a_message_takes_it_out() {
    let mut harness = queueing();
    harness.start(
        &[
            preamble(),
            turn_ok_with(json!({"text": "Start a long job"})),
            vec![json!({"sleep_ms": 800}), turn_finished(3, "completed")],
            turn_ok_with(json!({"text": "second"})),
            vec![assistant(DONE), turn_finished(4, "completed")],
        ]
        .concat(),
    );
    harness.wait_ready();
    harness.send(Command::Send("Start a long job".into()));
    harness.wait_for("the first turn", |state| state.turn.is_some());
    harness.send(Command::Send("first".into()));
    harness.send(Command::Send("second".into()));
    let waiting = harness.wait_for("two queued messages", |state| state.queued.len() == 2);
    assert_eq!(queued_texts(&waiting), ["first", "second"]);
    assert_ne!(waiting.queued[0].id, waiting.queued[1].id);

    harness.send(Command::UnqueueMessage(waiting.queued[0].id));
    let left = harness.wait_for("one queued message", |state| state.queued.len() == 1);
    assert_eq!(queued_texts(&left), ["second"]);

    let state = finished(&harness);
    assert_eq!(user_texts(&state), ["Start a long job", "second"]);
    assert_eq!(turn_texts(&harness), ["Start a long job", "second"]);
    harness.finish();
}

#[test]
fn a_new_task_clears_a_paused_queue() {
    let mut harness = queueing();
    harness.start(
        &[
            preamble(),
            turn_ok_with(json!({"text": "first"})),
            vec![
                expect(json!({"type": "interrupt"})),
                reply_ok(json!({})),
                turn_finished(3, "interrupted"),
                expect(json!({"type": "close_session"})),
                reply_ok(json!({})),
            ],
            open_ok(json!({})),
        ]
        .concat(),
    );
    queue_behind_first(&harness);
    harness.send(Command::Stop);
    harness.wait_for("a stopped turn and a paused queue", |state| {
        state.turn.is_none() && state.queue_paused
    });

    harness.send(Command::NewTask);
    let state = harness.wait_for("the new task", |state| state.items.is_empty());
    assert!(state.queued.is_empty());
    assert!(!state.queue_paused);
    harness.wait_sent("the new task's session", |sent| {
        sent.iter()
            .filter(|frame| frame["type"] == "open_session")
            .count()
            == 2
    });
    assert_eq!(turn_texts(&harness), ["first"]);
    harness.finish();
}

#[test]
fn closing_tandem_sends_nothing_from_the_queue() {
    let mut harness = queueing();
    harness.start(
        &[
            preamble(),
            turn_ok_with(json!({"text": "first"})),
            vec![
                expect(json!({"type": "interrupt"})),
                turn_finished(3, "interrupted"),
                expect(json!({"type": "close_session"})),
                expect(json!({"type": "shutdown"})),
                json!({"expect_eof": true}),
            ],
        ]
        .concat(),
    );
    queue_behind_first(&harness);
    let task_id = harness.state().task.as_ref().unwrap().id.clone();
    let store = Arc::clone(&harness.store);
    harness.finish();

    let items = store.lock().unwrap().chat_items(&task_id).unwrap();
    let users = items
        .iter()
        .filter(|item| matches!(item.kind, ItemKind::User { .. }))
        .count();
    assert_eq!(users, 1);
}

#[test]
fn set_while_working_saves_the_preference() {
    let harness = Harness::started(&preamble());
    let ready = harness.wait_ready();
    assert_eq!(ready.prefs.while_working, WhileWorking::Steer);

    harness.send(Command::SetWhileWorking(WhileWorking::Queue));
    harness.wait_for("the Queue choice", |state| {
        state.prefs.while_working == WhileWorking::Queue
    });
    let saved = harness.with_store(|store| store.chat_prefs().unwrap());
    assert_eq!(saved.while_working, WhileWorking::Queue);
    harness.finish();
}

#[test]
fn a_message_sent_while_claude_works_steers_the_turn() {
    let harness = Harness::started(
        &[
            preamble(),
            turn_ok_with(json!({"text": "first"})),
            vec![
                expect(json!({"type": "steer", "text": "also tests"})),
                reply_ok(json!({})),
                assistant(DONE),
                turn_finished(3, "completed"),
            ],
        ]
        .concat(),
    );
    send_during_first(&harness, "also tests");

    let state = finished(&harness);
    let kinds: Vec<&ItemKind> = state.items.iter().map(|item| &item.kind).collect();
    assert_eq!(
        kinds,
        [
            &ItemKind::user("first"),
            &ItemKind::user("also tests"),
            &ItemKind::Assistant { text: DONE.into() },
        ]
    );
    assert_eq!(turn_texts(&harness), ["first"]);
    assert!(state.queued.is_empty());
    assert_eq!(state.banner, None);
    harness.finish();
}

#[test]
fn a_steer_carries_its_attachments() {
    let mut harness = Harness::new();
    let path = harness.temp.path().join("notes.txt");
    std::fs::write(&path, "Run the tests first.").unwrap();
    let path = path.to_str().expect("UTF-8 path").to_owned();
    harness.start(
        &[
            preamble(),
            turn_ok_with(json!({"text": "first"})),
            vec![
                expect(json!({"type": "steer", "text": "Read this", "attachments": [path]})),
                reply_ok(json!({})),
                assistant(DONE),
                turn_finished(3, "completed"),
            ],
        ]
        .concat(),
    );
    let attachments = vec![Attachment {
        path: path.clone(),
        kind: AttachmentKind::Text,
    }];
    send_during_first(
        &harness,
        UserMessage {
            text: "Read this".into(),
            attachments: attachments.clone(),
        },
    );

    let state = finished(&harness);
    assert_eq!(
        state.items[1].kind,
        ItemKind::User {
            text: "Read this".into(),
            attachments,
        }
    );
    assert_eq!(harness.sent_of("steer")[0]["attachments"], json!([path]));
    assert_eq!(turn_texts(&harness), ["first"]);
    harness.finish();
}

#[test]
fn a_steer_the_turn_can_no_longer_take_is_queued() {
    let harness = Harness::started(
        &[
            preamble(),
            turn_ok_with(json!({"text": "first"})),
            vec![
                expect(json!({"type": "steer", "text": "also tests"})),
                reply_error(
                    "no_turn",
                    "Claude is not working on a turn that can take a message.",
                ),
                turn_finished(3, "completed"),
            ],
            turn_ok_with(json!({"text": "also tests"})),
            vec![assistant(DONE), turn_finished(5, "completed")],
        ]
        .concat(),
    );
    send_during_first(&harness, "also tests");

    let state = finished(&harness);
    assert_eq!(user_texts(&state), ["first", "also tests"]);
    assert_eq!(turn_texts(&harness), ["first", "also tests"]);
    assert_eq!(harness.sent_of("steer").len(), 1);
    assert!(state.queued.is_empty());
    assert_eq!(state.banner, None);
    harness.finish();
}

#[test]
fn a_slash_command_sent_while_claude_works_is_queued() {
    let harness = Harness::started(
        &[
            preamble(),
            turn_ok_with(json!({"text": "first"})),
            vec![json!({"sleep_ms": 800}), turn_finished(3, "completed")],
            turn_ok_with(json!({"text": "/compact"})),
            vec![assistant(DONE), turn_finished(4, "completed")],
        ]
        .concat(),
    );
    send_during_first(&harness, "/compact");
    let waiting = harness.wait_for("a queued message", |state| state.queued.len() == 1);
    assert_eq!(queued_texts(&waiting), ["/compact"]);

    let state = finished(&harness);
    assert_eq!(user_texts(&state), ["first", "/compact"]);
    assert_eq!(turn_texts(&harness), ["first", "/compact"]);
    assert!(harness.sent_of("steer").is_empty());
    harness.finish();
}

#[test]
fn a_steer_with_an_unreadable_file_shows_the_banner() {
    const UNREADABLE: &str = "Could not attach a.txt: it cannot be read.";
    let mut harness = Harness::new();
    let path = harness.temp.path().join("a.txt");
    let path = path.to_str().expect("UTF-8 path").to_owned();
    harness.start(
        &[
            preamble(),
            turn_ok_with(json!({"text": "first"})),
            vec![
                expect(json!({"type": "steer", "text": "Read this", "attachments": [path]})),
                reply_error("attachment", UNREADABLE),
                json!({"sleep_ms": 800}),
                assistant(DONE),
                turn_finished(3, "completed"),
            ],
        ]
        .concat(),
    );
    send_during_first(
        &harness,
        UserMessage {
            text: "Read this".into(),
            attachments: vec![Attachment {
                path,
                kind: AttachmentKind::Text,
            }],
        },
    );

    let refused = harness.wait_for("the attachment banner", |state| {
        state.banner.as_deref() == Some(UNREADABLE)
    });
    assert!(refused.turn.is_some());
    assert_eq!(user_texts(&refused), ["first"]);
    assert!(refused.queued.is_empty());

    let state = finished(&harness);
    assert_eq!(user_texts(&state), ["first"]);
    assert!(state.queued.is_empty());
    assert_eq!(turn_texts(&harness), ["first"]);
    harness.finish();
}

#[test]
fn the_queue_choice_never_steers() {
    let mut harness = queueing();
    harness.start(
        &[
            preamble(),
            turn_ok_with(json!({"text": "first"})),
            vec![json!({"sleep_ms": 800}), turn_finished(3, "completed")],
            turn_ok_with(json!({"text": "second"})),
            vec![assistant(DONE), turn_finished(4, "completed")],
        ]
        .concat(),
    );
    queue_behind_first(&harness);

    let state = finished(&harness);
    assert_eq!(user_texts(&state), ["first", "second"]);
    assert!(harness.sent_of("steer").is_empty());
    harness.finish();
}

#[test]
fn a_message_sent_while_claude_replies_on_its_own_waits_for_that_reply() {
    let mut harness = Harness::new();
    harness.start(
        &[
            preamble(),
            vec![
                event(json!({"event": "unprompted_turn_started"})),
                json!({"sleep_ms": 800}),
                event(json!({"event": "unprompted_turn_finished"})),
            ],
            turn_ok_with(json!({"text": "second"})),
            vec![assistant(DONE), turn_finished(3, "completed")],
        ]
        .concat(),
    );
    harness.wait_ready();
    harness.wait_for("Claude Code's own turn", |state| {
        state.unprompted_turn.is_some()
    });
    harness.send(Command::Send("second".into()));

    let waiting = harness.wait_for("a queued message", |state| state.queued.len() == 1);
    assert_eq!(queued_texts(&waiting), ["second"]);
    assert!(harness.sent_of("steer").is_empty());

    let state = finished(&harness);
    assert_eq!(user_texts(&state), ["second"]);
    assert!(state.queued.is_empty());
    assert!(!state.queue_paused);
    assert_eq!(turn_texts(&harness), ["second"]);
    harness.finish();
}
