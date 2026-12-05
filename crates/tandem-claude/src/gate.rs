//! Which conversations of one project run a turn, or work beyond a turn that can change
//! files, so a takeover (which snapshots the project and can undo every change in it) never
//! overlaps another conversation's turn, background subagent or workflow.

use crate::companion::lock;
use crate::protocol::JobKind;
use crate::state::ChatState;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// The banner for a takeover asked for while another conversation of the project runs.
pub const HANDOVER_WAITS: &str =
    "Another conversation in this project is running. Claude can take over when it finishes.";
/// The banner for a turn asked for while another conversation of the project runs a
/// takeover.
pub const HANDOVER_RUNNING: &str =
    "Claude is taking over in another conversation of this project. Send this when it finishes.";
/// The banner when Claude Code started a turn by itself after another conversation of the
/// project took over, so Tandem stopped that turn.
pub const HANDOVER_STOPS_WORK: &str = "Claude is taking over in another conversation of this project, so Claude stopped here. Send a message when it finishes.";

/// Shared by the companions of one project. Cloning shares the claims.
#[derive(Clone, Default, Debug)]
pub struct TurnGate {
    inner: Arc<Mutex<GateClaims>>,
}

#[derive(Default, Debug)]
struct GateClaims {
    /// The serial of the newest claim.
    next: u64,
    /// The claims by task: the serial of the claim, and whether it is a handover.
    claims: HashMap<String, (u64, bool)>,
}

/// Holds a claim until dropped. A newer claim for the same task replaces it, and dropping
/// the replaced ticket leaves the newer claim alone.
#[derive(Debug)]
pub struct GateTicket {
    gate: TurnGate,
    task: String,
    serial: u64,
    /// Whether this claim is a handover.
    handover: bool,
}

impl TurnGate {
    /// Claims a turn for `task`. Fails while another task holds a handover, and, for a
    /// handover, while any other task holds a claim.
    pub fn claim(&self, task: &str, handover: bool) -> Result<GateTicket, &'static str> {
        let mut gate = lock(&self.inner);
        // Whether each claim of another task is a handover.
        let others: Vec<bool> = gate
            .claims
            .iter()
            .filter(|(holder, _)| holder.as_str() != task)
            .map(|(_, &(_, held))| held)
            .collect();
        if others.contains(&true) {
            return Err(HANDOVER_RUNNING);
        }
        if handover && !others.is_empty() {
            return Err(HANDOVER_WAITS);
        }
        gate.next += 1;
        let serial = gate.next;
        gate.claims.insert(task.to_owned(), (serial, handover));
        Ok(GateTicket {
            gate: self.clone(),
            task: task.to_owned(),
            serial,
            handover,
        })
    }

    /// The number of claims held, for tests and for the registry's counts.
    pub fn claims(&self) -> usize {
        lock(&self.inner).claims.len()
    }
}

impl GateTicket {
    /// Whether this claim is a handover: a takeover's.
    pub fn handover(&self) -> bool {
        self.handover
    }
}

/// Whether Claude Code works in a conversation beyond a turn of Tandem's in a way that can
/// change the project: a turn it started by itself, or a subagent or a workflow. Such a
/// conversation keeps its claim, so a takeover elsewhere waits for that work as for a turn.
/// Shells and other tasks (monitors, MCP tasks) do not count, so a dev server left running
/// never blocks a takeover.
pub fn works_beyond_turn(state: &ChatState) -> bool {
    state.unprompted_turn.is_some()
        || state
            .jobs
            .iter()
            .any(|job| matches!(job.kind, JobKind::Agent | JobKind::Workflow))
}

impl Drop for GateTicket {
    fn drop(&mut self) {
        let mut gate = lock(&self.gate.inner);
        if gate
            .claims
            .get(&self.task)
            .is_some_and(|(serial, _)| *serial == self.serial)
        {
            gate.claims.remove(&self.task);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Job;
    use serde_json::json;

    #[test]
    fn two_tasks_hold_claims_together() {
        let gate = TurnGate::default();
        let a = gate.claim("a", false).expect("a claims");
        let b = gate.claim("b", false).expect("b claims beside a");
        assert_eq!(gate.claims(), 2);
        drop((a, b));
    }

    #[test]
    fn a_handover_is_refused_while_another_task_holds_a_claim() {
        let gate = TurnGate::default();
        let _a = gate.claim("a", false).unwrap();
        assert_eq!(gate.claim("b", true).unwrap_err(), HANDOVER_WAITS);
        assert_eq!(gate.claims(), 1);
    }

    #[test]
    fn a_claim_is_refused_while_another_task_holds_a_handover() {
        let gate = TurnGate::default();
        let _a = gate.claim("a", true).unwrap();
        assert_eq!(gate.claim("b", false).unwrap_err(), HANDOVER_RUNNING);
        assert_eq!(gate.claim("b", true).unwrap_err(), HANDOVER_RUNNING);
        assert_eq!(gate.claims(), 1);
    }

    #[test]
    fn the_same_task_claims_again_and_dropping_the_older_ticket_keeps_the_newer_claim() {
        let gate = TurnGate::default();
        let older = gate.claim("a", false).unwrap();
        let newer = gate
            .claim("a", true)
            .expect("a claims a handover beside its own claim");
        assert_eq!(gate.claims(), 1);
        drop(older);
        assert_eq!(gate.claims(), 1);
        assert_eq!(
            gate.claim("b", false).unwrap_err(),
            HANDOVER_RUNNING,
            "the newer claim is a handover"
        );
        drop(newer);
        assert_eq!(gate.claims(), 0);
    }

    #[test]
    fn dropping_the_last_ticket_frees_the_gate() {
        let gate = TurnGate::default();
        let a = gate.claim("a", true).unwrap();
        let shared = gate.clone();
        drop(a);
        assert_eq!(shared.claims(), 0);
        let _b = shared
            .claim("b", true)
            .expect("a handover once the gate is free");
        assert_eq!(gate.claims(), 1);
    }

    #[test]
    fn a_ticket_says_whether_it_is_a_handover() {
        let gate = TurnGate::default();
        let plain = gate.claim("a", false).unwrap();
        assert!(!plain.handover());
        drop(plain);
        let handover = gate.claim("b", true).unwrap();
        assert!(handover.handover());
    }

    #[test]
    fn work_beyond_a_turn_is_a_subagent_a_workflow_or_an_own_turn() {
        let job = |id: &str, kind: &str| {
            serde_json::from_value::<Job>(json!({"id": id, "kind": kind})).expect("a job")
        };
        let cases = [
            (vec![], None, false, "no jobs"),
            (vec![job("s", "shell")], None, false, "a shell"),
            (vec![job("o", "other")], None, false, "another task"),
            (vec![job("a", "agent")], None, true, "a subagent"),
            (vec![job("w", "workflow")], None, true, "a workflow"),
            (
                vec![job("s", "shell"), job("a", "agent")],
                None,
                true,
                "a shell and a subagent",
            ),
            (
                vec![],
                Some(1),
                true,
                "a turn Claude Code started by itself",
            ),
        ];
        for (jobs, unprompted_turn, expected, what) in cases {
            let mut state = ChatState::starting();
            state.jobs = jobs;
            state.unprompted_turn = unprompted_turn;
            assert_eq!(works_beyond_turn(&state), expected, "{what}");
        }
    }
}
