//! What a message sent while Claude works does: steer the running turn or wait in the queue.

use crate::state::{ChatState, TurnKind};
use tandem_core::chat::{Mode, Phase, WhileWorking};

/// What Send does with a message, given what Claude is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendAction {
    /// Nothing runs: the message starts a turn.
    Send,
    /// Claude gets the message in the running turn.
    Steer,
    /// The message waits for the running turn to end.
    Queue,
}

impl SendAction {
    /// The Send button's accessible name for this action.
    pub fn label(self) -> &'static str {
        match self {
            SendAction::Send => "Send",
            SendAction::Steer => "Steer Claude",
            SendAction::Queue => "Queue message",
        }
    }
}

/// Whether a message with `text` can join the running turn: a Chat or Agent turn that is
/// not stopping, outside a takeover, and not a slash command.
pub fn steerable(state: &ChatState, text: &str) -> bool {
    matches!(state.turn, Some(TurnKind::Chat | TurnKind::Agent))
        && !state.stopping
        && !state.preparing_takeover
        && !text.trim_start().starts_with('/')
        && !state
            .task
            .as_ref()
            .is_some_and(|task| task.phase == Phase::Build && task.mode == Mode::Takeover)
}

/// What Send does with `text` in `state` when the user chose `choice` for messages sent
/// while Claude works. A turn Claude Code started on its own cannot take a message, so the
/// message waits for it.
pub fn send_action(state: &ChatState, choice: WhileWorking, text: &str) -> SendAction {
    if state.turn.is_none() && state.unprompted_turn.is_none() && !state.preparing_takeover {
        SendAction::Send
    } else if choice == WhileWorking::Steer && steerable(state, text) {
        SendAction::Steer
    } else {
        SendAction::Queue
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tandem_core::chat::{ChatTask, HelpLevel, TakeoverScope};

    fn idle() -> ChatState {
        let mut state = ChatState::starting();
        state.task = Some(ChatTask::new("/project"));
        state
    }

    fn running(kind: TurnKind) -> ChatState {
        let mut state = idle();
        state.turn = Some(kind);
        state
    }

    #[test]
    fn an_idle_conversation_sends() {
        for choice in [WhileWorking::Steer, WhileWorking::Queue] {
            assert_eq!(send_action(&idle(), choice, "hello"), SendAction::Send);
        }
    }

    #[test]
    fn a_chat_or_agent_turn_takes_the_message_with_steer() {
        for kind in [TurnKind::Chat, TurnKind::Agent] {
            let state = running(kind.clone());
            assert!(steerable(&state, "hello"), "{kind:?}");
            assert_eq!(
                send_action(&state, WhileWorking::Steer, "hello"),
                SendAction::Steer,
                "{kind:?}"
            );
        }
    }

    #[test]
    fn guidance_checks_and_takeovers_queue_the_message() {
        let kinds = [
            TurnKind::Guidance {
                step: 0,
                level: HelpLevel::Beginner,
            },
            TurnKind::Check { step: 0 },
            TurnKind::FinalCheck,
            TurnKind::Takeover {
                scope: TakeoverScope::Step(0),
                change_set: "set".into(),
            },
        ];
        for kind in kinds {
            let state = running(kind.clone());
            assert!(!steerable(&state, "hello"), "{kind:?}");
            assert_eq!(
                send_action(&state, WhileWorking::Steer, "hello"),
                SendAction::Queue,
                "{kind:?}"
            );
        }
    }

    #[test]
    fn a_turn_that_stops_or_a_takeover_in_preparation_queues_the_message() {
        let mut stopping = running(TurnKind::Chat);
        stopping.stopping = true;
        let mut preparing = idle();
        preparing.preparing_takeover = true;
        let mut preparing_in_a_turn = running(TurnKind::Chat);
        preparing_in_a_turn.preparing_takeover = true;
        for state in [stopping, preparing, preparing_in_a_turn] {
            assert_eq!(
                send_action(&state, WhileWorking::Steer, "hello"),
                SendAction::Queue
            );
        }
    }

    #[test]
    fn a_slash_command_queues() {
        let state = running(TurnKind::Chat);
        for text in ["/compact", "  /compact"] {
            assert!(!steerable(&state, text), "{text:?}");
            assert_eq!(
                send_action(&state, WhileWorking::Steer, text),
                SendAction::Queue,
                "{text:?}"
            );
        }
    }

    #[test]
    fn a_chat_turn_in_a_paused_takeover_queues_the_message() {
        let mut state = running(TurnKind::Chat);
        let task = state.task.as_mut().unwrap();
        task.phase = Phase::Build;
        task.mode = Mode::Takeover;
        assert!(!steerable(&state, "hello"));
        assert_eq!(
            send_action(&state, WhileWorking::Steer, "hello"),
            SendAction::Queue
        );
    }

    #[test]
    fn a_turn_claude_code_started_on_its_own_queues_the_message() {
        let mut state = idle();
        state.unprompted_turn = Some(0);
        assert!(!steerable(&state, "hello"));
        for choice in [WhileWorking::Steer, WhileWorking::Queue] {
            assert_eq!(send_action(&state, choice, "hello"), SendAction::Queue);
        }
    }

    #[test]
    fn the_queue_choice_always_queues_while_claude_works() {
        for kind in [TurnKind::Chat, TurnKind::Agent] {
            assert_eq!(
                send_action(&running(kind.clone()), WhileWorking::Queue, "hello"),
                SendAction::Queue,
                "{kind:?}"
            );
        }
    }

    #[test]
    fn send_action_labels_name_the_action() {
        assert_eq!(SendAction::Send.label(), "Send");
        assert_eq!(SendAction::Steer.label(), "Steer Claude");
        assert_eq!(SendAction::Queue.label(), "Queue message");
    }
}
