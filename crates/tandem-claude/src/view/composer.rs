//! The message box's buttons and the queue above it: what Send does or why it is disabled,
//! Stop beside it while Claude works, and how the queued messages read.

use std::path::Path;

use super::turn_runs;
use crate::queue::{SendAction, send_action};
use crate::state::{ChatState, Connection, UserMessage};

/// Why Send is off while the message box holds neither text nor files.
pub const TYPE_A_MESSAGE: &str = "Type a message.";

/// Why Send is off while Claude is not ready.
pub const NOT_CONNECTED: &str = "Claude is not connected.";

/// Stop beside Send while a turn runs: Tandem's, or one Claude Code started on its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopButton {
    Stop,
    Stopping,
}

/// The buttons at the bottom right of the message box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ComposerButtons {
    /// What Send does, or why it is disabled (its tooltip).
    pub send: Result<SendAction, &'static str>,
    /// Stop beside Send while a turn runs.
    pub stop: Option<StopButton>,
}

/// The message box's buttons for a draft of `text`, with files attached when
/// `has_attachments`: files alone make a message too.
pub fn composer_buttons(state: &ChatState, text: &str, has_attachments: bool) -> ComposerButtons {
    let stop = turn_runs(state).then_some(if state.stopping {
        StopButton::Stopping
    } else {
        StopButton::Stop
    });
    let send = if !matches!(state.connection, Connection::Ready { .. }) {
        Err(NOT_CONNECTED)
    } else if text.trim().is_empty() && !has_attachments {
        Err(TYPE_A_MESSAGE)
    } else {
        Ok(send_action(state, state.prefs.while_working, text))
    };
    ComposerButtons { send, stop }
}

/// The reason Send is off, when it is worth showing under the message box: not for an
/// empty box, which shows that by itself.
pub fn shown_send_reason(reason: &'static str) -> Option<&'static str> {
    (reason != TYPE_A_MESSAGE).then_some(reason)
}

/// The queue's heading, such as "2 queued · sends when Claude finishes".
pub fn queue_heading(state: &ChatState) -> String {
    let count = state.queued.len();
    if state.queue_paused {
        format!("{count} queued · paused")
    } else if turn_runs(state) || state.preparing_takeover {
        format!("{count} queued · sends when Claude finishes")
    } else {
        format!("{count} queued")
    }
}

/// A queued message's first line, cut to 80 characters with "…" when longer or when more
/// lines follow. A message of files alone shows their names.
pub fn queued_preview(message: &UserMessage) -> String {
    const MAX: usize = 80;
    let mut lines = message
        .text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty());
    let (first, more) = match lines.next() {
        Some(first) => (first.to_owned(), lines.next().is_some()),
        None => (file_names(message), false),
    };
    match first.char_indices().nth(MAX) {
        Some((end, _)) => format!("{}…", &first[..end]),
        None if more => format!("{first}…"),
        None => first,
    }
}

/// The names of the files attached to `message`, such as "main.rs, notes.txt".
fn file_names(message: &UserMessage) -> String {
    message
        .attachments
        .iter()
        .map(|attachment| {
            Path::new(&attachment.path).file_name().map_or_else(
                || attachment.path.clone(),
                |name| name.to_string_lossy().into_owned(),
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{QueuedMessage, TurnKind};
    use tandem_core::chat::{Attachment, AttachmentKind, WhileWorking};

    fn ready() -> ChatState {
        let mut state = ChatState::starting();
        state.connection = Connection::Ready {
            subscription: "Claude Ultra".into(),
            claude_code: "2.1.325".into(),
        };
        state
    }

    fn queued(state: &mut ChatState, count: u64) {
        state.queued = (1..=count)
            .map(|id| QueuedMessage {
                id,
                message: UserMessage::from(format!("message {id}")),
            })
            .collect();
    }

    fn file(path: &str) -> Attachment {
        Attachment {
            path: path.to_owned(),
            kind: AttachmentKind::Text,
        }
    }

    #[test]
    fn a_ready_conversation_sends_text_or_files_and_asks_for_a_message_without_either() {
        let state = ready();
        let sends = ComposerButtons {
            send: Ok(SendAction::Send),
            stop: None,
        };
        assert_eq!(composer_buttons(&state, "hello", false), sends);
        assert_eq!(composer_buttons(&state, "  ", true), sends);
        assert_eq!(
            composer_buttons(&state, " \n ", false),
            ComposerButtons {
                send: Err("Type a message."),
                stop: None,
            }
        );
    }

    #[test]
    fn a_chat_turn_shows_stop_beside_steer_or_queue() {
        let mut state = ready();
        state.turn = Some(TurnKind::Chat);
        assert_eq!(
            composer_buttons(&state, "also tests", false),
            ComposerButtons {
                send: Ok(SendAction::Steer),
                stop: Some(StopButton::Stop),
            }
        );
        assert_eq!(
            composer_buttons(&state, "", false),
            ComposerButtons {
                send: Err("Type a message."),
                stop: Some(StopButton::Stop),
            }
        );
        state.prefs.while_working = WhileWorking::Queue;
        assert_eq!(
            composer_buttons(&state, "also tests", false).send,
            Ok(SendAction::Queue)
        );
    }

    #[test]
    fn a_turn_that_stops_shows_stopping_and_queues() {
        let mut state = ready();
        state.turn = Some(TurnKind::Chat);
        state.stopping = true;
        assert_eq!(
            composer_buttons(&state, "hello", false),
            ComposerButtons {
                send: Ok(SendAction::Queue),
                stop: Some(StopButton::Stopping),
            }
        );
    }

    #[test]
    fn without_a_connection_send_says_claude_is_not_connected() {
        let mut state = ready();
        state.connection = Connection::Starting;
        assert_eq!(
            composer_buttons(&state, "hello", true),
            ComposerButtons {
                send: Err("Claude is not connected."),
                stop: None,
            }
        );
    }

    #[test]
    fn shown_send_reason_hides_the_empty_box_reason() {
        assert_eq!(shown_send_reason(TYPE_A_MESSAGE), None);
        assert_eq!(shown_send_reason(NOT_CONNECTED), Some(NOT_CONNECTED));
    }

    #[test]
    fn the_queue_heading_says_whether_the_queue_waits_or_is_paused() {
        let mut state = ready();
        queued(&mut state, 2);
        assert_eq!(queue_heading(&state), "2 queued");
        state.turn = Some(TurnKind::Agent);
        assert_eq!(
            queue_heading(&state),
            "2 queued · sends when Claude finishes"
        );
        state.turn = None;
        state.preparing_takeover = true;
        assert_eq!(
            queue_heading(&state),
            "2 queued · sends when Claude finishes"
        );
        state.queue_paused = true;
        assert_eq!(queue_heading(&state), "2 queued · paused");
    }

    #[test]
    fn a_short_message_previews_whole() {
        assert_eq!(queued_preview(&UserMessage::from("Add tests")), "Add tests");
    }

    #[test]
    fn a_long_line_is_cut_to_80_characters() {
        let long = "é".repeat(81);
        assert_eq!(
            queued_preview(&UserMessage::from(long.as_str())),
            format!("{}…", "é".repeat(80))
        );
        let exact = "x".repeat(80);
        assert_eq!(queued_preview(&UserMessage::from(exact.as_str())), exact);
    }

    #[test]
    fn a_message_of_several_lines_previews_its_first_line() {
        assert_eq!(
            queued_preview(&UserMessage::from("\nFix the build\nthen run the tests")),
            "Fix the build…"
        );
    }

    #[test]
    fn a_message_of_files_alone_previews_their_names() {
        let message = UserMessage {
            text: " ".into(),
            attachments: vec![file("/project/src/main.rs"), file("/tmp/notes.txt")],
        };
        assert_eq!(queued_preview(&message), "main.rs, notes.txt");
    }

    #[test]
    fn claude_codes_own_turn_shows_stop_and_queues_the_message() {
        let mut state = ready();
        state.unprompted_turn = Some(0);
        assert_eq!(
            composer_buttons(&state, "hello", false),
            ComposerButtons {
                send: Ok(SendAction::Queue),
                stop: Some(StopButton::Stop),
            }
        );
        queued(&mut state, 1);
        assert_eq!(
            queue_heading(&state),
            "1 queued · sends when Claude finishes"
        );
    }
}
