//! What the chat shows of the work Claude Code runs beside the conversation
//! (`ChatState::jobs`): subagents, background shells and workflows.

use crate::state::ChatState;

/// Whether Claude works in the conversation: a turn runs (Tandem's, or one Claude Code
/// started on its own), or Claude Code runs a subagent, a shell or a workflow that it
/// started.
pub fn claude_works(state: &ChatState) -> bool {
    state.turn.is_some() || state.unprompted_turn.is_some() || !state.jobs.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{Job, JobKind};
    use crate::state::TurnKind;

    fn shell(id: &str) -> Job {
        Job {
            id: id.into(),
            kind: JobKind::Shell,
            description: "npm run dev".into(),
            tool_use_id: None,
            agent_type: None,
            background: true,
            started_ms: Some(1000),
            last_tool: None,
            summary: None,
            workflow: None,
        }
    }

    #[test]
    fn claude_works_while_a_turn_or_a_job_runs() {
        // (a turn of Tandem's, a turn of Claude Code's own, jobs, works, what it is)
        let cases = [
            (false, false, false, false, "nothing runs"),
            (true, false, false, true, "a turn"),
            (false, false, true, true, "jobs only"),
            (true, false, true, true, "a turn and jobs"),
            (false, true, false, true, "Claude Code's own turn"),
            (false, true, true, true, "its own turn and jobs"),
        ];
        for (turn, unprompted, jobs, works, what) in cases {
            let mut state = ChatState::starting();
            state.turn = turn.then_some(TurnKind::Chat);
            state.unprompted_turn = unprompted.then_some(1000);
            if jobs {
                state.jobs = vec![shell("task_shell")];
            }
            assert_eq!(claude_works(&state), works, "{what}");
        }
    }
}
