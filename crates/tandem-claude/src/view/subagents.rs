//! What the read-only view of a subagent shows: what Claude asked it, what it said and the
//! tool calls it made.

use std::collections::HashMap;

use super::{format_elapsed, tool_display_name, turn_runs};
use crate::protocol::{JobKind, SubagentKind};
use crate::state::{ChatState, SubagentEntry};
use tandem_core::chat::{ChatItem, ItemKind, ToolDetail};

/// The read-only view of one subagent, opened from its Agent call or its line in the panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubagentView {
    /// The Agent call's description, else the job's, else "Subagent".
    pub title: String,
    /// The subagent type, such as "explorer".
    pub agent_type: Option<String>,
    /// What Claude asked it to do, when Tandem saw it.
    pub prompt: Option<String>,
    pub rows: Vec<SubagentRow>,
    pub status: SubagentStatus,
}

/// One row of a subagent's transcript.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SubagentRow {
    Text(String),
    Thinking(String),
    /// A tool call it made (an index into `ChatState::items`) and, for a subagent it
    /// started in turn, the calls made under that one.
    Tool {
        item: usize,
        nested: Vec<usize>,
    },
    /// Its final report: a background subagent's report, or the result of its Agent call
    /// when Tandem has nothing else of it.
    Result(String),
}

/// Where a subagent is: still working, or how it ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SubagentStatus {
    /// "Running <tool>…" or "Working…", and for how long.
    Running {
        doing: String,
        elapsed: Option<String>,
    },
    Finished,
    Failed,
    Stopped,
}

/// The tool use id of the subagent that `item` started, when it is an Agent (or Task)
/// call with an id.
pub fn viewable_subagent(item: &ChatItem) -> Option<&str> {
    match &item.kind {
        ItemKind::Activity {
            id: Some(id),
            detail: Some(ToolDetail::Agent { .. }),
            ..
        } => Some(id),
        _ => None,
    }
}

/// The subagent started by the Agent call `tool_use_id`, at `now_ms`; none when neither
/// the call nor a job of it is known.
pub fn subagent_view(state: &ChatState, tool_use_id: &str, now_ms: i64) -> Option<SubagentView> {
    let call = state
        .items
        .iter()
        .find(|item| viewable_subagent(item) == Some(tool_use_id));
    let job = state
        .jobs
        .iter()
        .find(|job| job.kind == JobKind::Agent && job.tool_use_id.as_deref() == Some(tool_use_id));
    if call.is_none() && job.is_none() {
        return None;
    }
    let (description, subagent_type, result) = match call.map(|call| &call.kind) {
        Some(ItemKind::Activity {
            detail:
                Some(ToolDetail::Agent {
                    description,
                    subagent_type,
                    ..
                }),
            result,
            ..
        }) => (
            Some(description.as_str()),
            subagent_type.as_deref(),
            result.as_ref(),
        ),
        _ => (None, None, None),
    };
    let title = non_empty(description)
        .or_else(|| non_empty(job.map(|job| job.description.as_str())))
        .unwrap_or("Subagent")
        .to_owned();
    let agent_type = non_empty(subagent_type)
        .or_else(|| non_empty(job.and_then(|job| job.agent_type.as_deref())))
        .map(str::to_owned);
    let entries = state
        .subagents
        .get(tool_use_id)
        .map_or(&[][..], Vec::as_slice);
    let prompt = entries
        .iter()
        .find(|entry| entry.kind == SubagentKind::Prompt)
        .map(|entry| entry.text.clone());

    let status = match job {
        Some(job) => SubagentStatus::Running {
            doing: non_empty(job.last_tool.as_deref()).map_or_else(
                || "Working…".to_owned(),
                |tool| format!("Running {}…", tool_display_name(tool)),
            ),
            elapsed: job
                .started_ms
                .map(|started| format_elapsed(now_ms - started)),
        },
        None => {
            let ended = entries
                .iter()
                .rev()
                .find(|entry| entry.kind == SubagentKind::Ended);
            match (ended, result) {
                (Some(ended), _) => match ended.text.trim() {
                    "failed" => SubagentStatus::Failed,
                    "stopped" => SubagentStatus::Stopped,
                    _ => SubagentStatus::Finished,
                },
                (None, Some(result)) if result.is_error => SubagentStatus::Failed,
                (None, Some(_)) => SubagentStatus::Finished,
                // A foreground subagent whose task_started has not come yet.
                (None, None) if turn_runs(state) => SubagentStatus::Running {
                    doing: "Working…".to_owned(),
                    elapsed: None,
                },
                (None, None) => SubagentStatus::Stopped,
            }
        }
    };

    let mut rows = merged_rows(entries, tool_rows(state, tool_use_id));
    let running = matches!(status, SubagentStatus::Running { .. });
    if entries.is_empty()
        && !running
        && let Some(result) = result.filter(|result| !result.output.trim().is_empty())
    {
        // After a restart Tandem has only the call's result. For a background subagent it
        // is Claude Code's launch message.
        rows.push(SubagentRow::Result(result.output.clone()));
    }
    Some(SubagentView {
        title,
        agent_type,
        prompt,
        rows,
        status,
    })
}

fn non_empty(text: Option<&str>) -> Option<&str> {
    text.filter(|text| !text.is_empty())
}

/// The calls the subagent `tool_use_id` made, as (item, nested items). The calls of a
/// subagent it started fold under that one's call, as they do in the chat.
fn tool_rows(state: &ChatState, tool_use_id: &str) -> Vec<(usize, Vec<usize>)> {
    // The row each tool use id belongs to.
    let mut owner = HashMap::<&str, usize>::new();
    let mut rows: Vec<(usize, Vec<usize>)> = Vec::new();
    for (index, item) in state.items.iter().enumerate() {
        let ItemKind::Activity {
            id,
            parent: Some(parent),
            ..
        } = &item.kind
        else {
            continue;
        };
        let row = if parent == tool_use_id {
            rows.push((index, Vec::new()));
            rows.len() - 1
        } else if let Some(&row) = owner.get(parent.as_str()) {
            rows[row].1.push(index);
            row
        } else {
            continue;
        };
        if let Some(id) = id {
            owner.insert(id, row);
        }
    }
    rows
}

/// The subagent's text, thinking and report in arrival order, each before the first tool
/// call that came after it.
fn merged_rows(entries: &[SubagentEntry], tools: Vec<(usize, Vec<usize>)>) -> Vec<SubagentRow> {
    let mut said = entries.iter().filter(|entry| {
        matches!(
            entry.kind,
            SubagentKind::Text | SubagentKind::Thinking | SubagentKind::Report
        )
    });
    let mut rows = Vec::new();
    let mut next = said.next();
    for (item, nested) in tools {
        while let Some(entry) = next.filter(|entry| entry.at <= item) {
            push_said(&mut rows, entry);
            next = said.next();
        }
        rows.push(SubagentRow::Tool { item, nested });
    }
    while let Some(entry) = next {
        push_said(&mut rows, entry);
        next = said.next();
    }
    rows
}

/// Adds one piece of what the subagent said. A report the last text already said is not
/// shown twice.
fn push_said(rows: &mut Vec<SubagentRow>, entry: &SubagentEntry) {
    let row = match entry.kind {
        SubagentKind::Text => SubagentRow::Text(entry.text.clone()),
        SubagentKind::Thinking => SubagentRow::Thinking(entry.text.clone()),
        SubagentKind::Report => {
            let last_text = rows.iter().rev().find_map(|row| match row {
                SubagentRow::Text(text) => Some(text.trim()),
                _ => None,
            });
            if last_text == Some(entry.text.trim()) {
                return;
            }
            SubagentRow::Result(entry.text.clone())
        }
        SubagentKind::Prompt | SubagentKind::Ended | SubagentKind::Other => return,
    };
    rows.push(row);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Job;
    use crate::state::TurnKind;
    use tandem_core::chat::{ActivityKind, ToolResult};

    /// The clock of these tests.
    const NOW: i64 = 100_000;

    fn item(index: usize, kind: ItemKind) -> ChatItem {
        ChatItem {
            id: index as i64 + 1,
            created_at_ms: 1,
            kind,
        }
    }

    fn call(
        id: Option<&str>,
        tool: &str,
        parent: Option<&str>,
        detail: Option<ToolDetail>,
    ) -> ItemKind {
        ItemKind::Activity {
            kind: ActivityKind::Tool,
            label: tool.into(),
            id: id.map(Into::into),
            tool: Some(tool.into()),
            parent: parent.map(Into::into),
            detail,
            result: None,
        }
    }

    fn agent_detail(description: &str, subagent_type: Option<&str>) -> ToolDetail {
        ToolDetail::Agent {
            description: description.into(),
            subagent_type: subagent_type.map(Into::into),
            truncated: false,
        }
    }

    /// The Agent call `id`, made by Claude or, with `parent`, by another subagent.
    fn agent_call(id: &str, description: &str, parent: Option<&str>) -> ItemKind {
        call(
            Some(id),
            "Agent",
            parent,
            Some(agent_detail(description, Some("explorer"))),
        )
    }

    /// A Grep call `id` made by the subagent `parent`.
    fn grep_call(id: &str, parent: &str) -> ItemKind {
        call(
            Some(id),
            "Grep",
            Some(parent),
            Some(ToolDetail::Grep {
                pattern: "parse".into(),
                path: None,
                glob: None,
                truncated: false,
            }),
        )
    }

    fn with_result(kind: ItemKind, output: &str, is_error: bool) -> ItemKind {
        match kind {
            ItemKind::Activity {
                kind,
                label,
                id,
                tool,
                parent,
                detail,
                ..
            } => ItemKind::Activity {
                kind,
                label,
                id,
                tool,
                parent,
                detail,
                result: Some(ToolResult {
                    output: output.into(),
                    is_error,
                    truncated: false,
                }),
            },
            other => other,
        }
    }

    fn entry(kind: SubagentKind, text: &str, at: usize) -> SubagentEntry {
        SubagentEntry {
            kind,
            text: text.into(),
            at,
        }
    }

    fn agent_job(tool_use_id: &str, description: &str) -> Job {
        Job {
            id: "task_agent".into(),
            kind: JobKind::Agent,
            description: description.into(),
            tool_use_id: Some(tool_use_id.into()),
            agent_type: Some("general".into()),
            background: true,
            started_ms: Some(NOW - 65_000),
            last_tool: None,
            summary: None,
            workflow: None,
        }
    }

    /// A state whose chat holds `kinds`, in order.
    fn state_with(kinds: Vec<ItemKind>) -> ChatState {
        let mut state = ChatState::starting();
        state.items = kinds
            .into_iter()
            .enumerate()
            .map(|(index, kind)| item(index, kind))
            .collect();
        state
    }

    fn view(state: &ChatState) -> SubagentView {
        subagent_view(state, "toolu_a", NOW).expect("a view of toolu_a")
    }

    #[test]
    fn only_agent_calls_with_an_id_and_a_detail_are_viewable() {
        // (the call, the subagent it opens, what it is)
        let cases = [
            (
                agent_call("toolu_a", "Look", None),
                Some("toolu_a"),
                "an Agent call",
            ),
            (
                call(
                    Some("toolu_b"),
                    "Bash",
                    None,
                    Some(ToolDetail::Bash {
                        command: "ls".into(),
                        description: None,
                        truncated: false,
                    }),
                ),
                None,
                "a Bash call",
            ),
            (
                call(None, "Agent", None, Some(agent_detail("Look", None))),
                None,
                "an Agent call without an id",
            ),
            (
                ItemKind::activity(ActivityKind::Tool, "Agent"),
                None,
                "a call saved before tool details",
            ),
            (
                call(Some("toolu_c"), "Agent", None, None),
                None,
                "an Agent call without a detail",
            ),
        ];
        for (kind, viewable, what) in cases {
            assert_eq!(viewable_subagent(&item(0, kind)), viewable, "{what}");
        }
    }

    #[test]
    fn no_view_for_an_unknown_subagent() {
        let mut state = state_with(vec![agent_call("toolu_other", "Look", None)]);
        state.jobs = vec![agent_job("toolu_other", "Look")];
        state
            .subagents
            .insert("toolu_a".into(), vec![entry(SubagentKind::Text, "Hi.", 0)]);
        assert_eq!(subagent_view(&state, "toolu_a", NOW), None);
    }

    #[test]
    fn the_view_merges_text_and_tool_calls_in_arrival_order() {
        let mut state = state_with(vec![
            ItemKind::User {
                text: "Find the callers.".into(),
                attachments: Vec::new(),
            },
            agent_call("toolu_a", "Find callers", None),
            grep_call("toolu_g", "toolu_a"),
        ]);
        state.subagents.insert(
            "toolu_a".into(),
            vec![
                entry(SubagentKind::Prompt, "Find the callers of parse.", 2),
                entry(SubagentKind::Thinking, "Search src for parse(.", 2),
                entry(SubagentKind::Text, "Searching src.", 2),
                entry(SubagentKind::Text, "parse is called once.", 3),
            ],
        );
        let shown = view(&state);
        assert_eq!(shown.prompt.as_deref(), Some("Find the callers of parse."));
        assert_eq!(
            shown.rows,
            vec![
                SubagentRow::Thinking("Search src for parse(.".into()),
                SubagentRow::Text("Searching src.".into()),
                SubagentRow::Tool {
                    item: 2,
                    nested: vec![],
                },
                SubagentRow::Text("parse is called once.".into()),
            ]
        );
    }

    #[test]
    fn a_deeper_subagent_s_calls_fold_under_its_call() {
        let state = state_with(vec![
            agent_call("toolu_a", "Look around", None),
            agent_call("toolu_child", "Look deeper", Some("toolu_a")),
            grep_call("toolu_g1", "toolu_child"),
            grep_call("toolu_unrelated", "toolu_other"),
            grep_call("toolu_g2", "toolu_child"),
            grep_call("toolu_g3", "toolu_a"),
        ]);
        assert_eq!(
            view(&state).rows,
            vec![
                SubagentRow::Tool {
                    item: 1,
                    nested: vec![2, 4],
                },
                SubagentRow::Tool {
                    item: 5,
                    nested: vec![],
                },
            ]
        );
    }

    #[test]
    fn a_report_shows_as_the_result_unless_the_last_text_said_it() {
        // (entries after the prompt, rows, what it is)
        let cases = [
            (
                vec![
                    entry(SubagentKind::Text, "Looking.", 1),
                    entry(SubagentKind::Report, "Found it.", 1),
                ],
                vec![
                    SubagentRow::Text("Looking.".into()),
                    SubagentRow::Result("Found it.".into()),
                ],
                "a report after other text",
            ),
            (
                vec![
                    entry(SubagentKind::Text, "Found it.\n", 1),
                    entry(SubagentKind::Report, "  Found it.", 1),
                ],
                vec![SubagentRow::Text("Found it.\n".into())],
                "a report the last text already said",
            ),
            (
                vec![
                    entry(SubagentKind::Text, "Found it.", 1),
                    entry(SubagentKind::Text, "Done.", 1),
                    entry(SubagentKind::Report, "Found it.", 1),
                ],
                vec![
                    SubagentRow::Text("Found it.".into()),
                    SubagentRow::Text("Done.".into()),
                    SubagentRow::Result("Found it.".into()),
                ],
                "a report an earlier text said",
            ),
        ];
        for (entries, rows, what) in cases {
            let mut state = state_with(vec![agent_call("toolu_a", "Look", None)]);
            let mut all = vec![entry(SubagentKind::Prompt, "Look.", 1)];
            all.extend(entries);
            all.push(entry(SubagentKind::Ended, "completed", 1));
            state.subagents.insert("toolu_a".into(), all);
            let shown = view(&state);
            assert_eq!(shown.rows, rows, "{what}");
            assert_eq!(shown.status, SubagentStatus::Finished, "{what}");
        }
    }

    #[test]
    fn after_a_restart_the_result_of_the_agent_call_shows() {
        let finished = state_with(vec![with_result(
            agent_call("toolu_a", "Look", None),
            "Args is parsed once.",
            false,
        )]);
        let shown = view(&finished);
        assert_eq!(
            shown.rows.last(),
            Some(&SubagentRow::Result("Args is parsed once.".into()))
        );
        assert_eq!(shown.status, SubagentStatus::Finished);

        let failed = state_with(vec![with_result(
            agent_call("toolu_a", "Look", None),
            "It broke.",
            true,
        )]);
        assert_eq!(
            view(&failed).status,
            SubagentStatus::Failed,
            "an error result"
        );

        let mut seen = finished.clone();
        seen.subagents.insert(
            "toolu_a".into(),
            vec![entry(SubagentKind::Prompt, "Look.", 1)],
        );
        assert!(
            !view(&seen)
                .rows
                .iter()
                .any(|row| matches!(row, SubagentRow::Result(_))),
            "with entries the call's result is not a row"
        );

        let empty = state_with(vec![with_result(
            agent_call("toolu_a", "Look", None),
            " \n",
            false,
        )]);
        assert_eq!(view(&empty).rows, vec![], "an empty result");
    }

    #[test]
    fn the_end_comes_from_claude_code() {
        // (the last end, the call's result is an error, status)
        let cases = [
            ("completed", true, SubagentStatus::Finished),
            ("failed", false, SubagentStatus::Failed),
            ("stopped", false, SubagentStatus::Stopped),
            ("something new", true, SubagentStatus::Finished),
        ];
        for (ended, is_error, status) in cases {
            let mut state = state_with(vec![with_result(
                agent_call("toolu_a", "Look", None),
                "Done.",
                is_error,
            )]);
            state.subagents.insert(
                "toolu_a".into(),
                vec![
                    entry(SubagentKind::Ended, "failed", 1),
                    entry(SubagentKind::Ended, ended, 1),
                ],
            );
            assert_eq!(view(&state).status, status, "ended {ended:?}");
        }
    }

    #[test]
    fn a_running_subagent_says_what_it_does() {
        let mut state = state_with(vec![with_result(
            agent_call("toolu_a", "Watch the logs", None),
            "Launched in the background.",
            false,
        )]);
        state.jobs = vec![Job {
            last_tool: Some("Grep".into()),
            ..agent_job("toolu_a", "Watch the logs")
        }];
        let shown = view(&state);
        assert_eq!(
            shown.status,
            SubagentStatus::Running {
                doing: "Running Grep…".into(),
                elapsed: Some("1m 05s".into()),
            }
        );
        assert_eq!(shown.rows, vec![], "no result row while it runs");

        state.jobs[0].last_tool = Some("mcp__brain__brain_search".into());
        assert_eq!(
            view(&state).status,
            SubagentStatus::Running {
                doing: "Running brain_search (brain)…".into(),
                elapsed: Some("1m 05s".into()),
            }
        );
        state.jobs[0].last_tool = None;
        state.jobs[0].started_ms = None;
        assert_eq!(
            view(&state).status,
            SubagentStatus::Running {
                doing: "Working…".into(),
                elapsed: None,
            }
        );
    }

    #[test]
    fn a_subagent_without_a_job_or_result_runs_while_the_turn_runs_and_is_stopped_after() {
        let mut state = state_with(vec![agent_call("toolu_a", "Look", None)]);
        state.turn = Some(TurnKind::Chat);
        assert_eq!(
            view(&state).status,
            SubagentStatus::Running {
                doing: "Working…".into(),
                elapsed: None,
            }
        );
        state.turn = None;
        assert_eq!(view(&state).status, SubagentStatus::Stopped);
    }

    #[test]
    fn the_title_falls_back_to_the_job_then_subagent() {
        // (the call's description, the job's description, title, agent type)
        let cases = [
            (
                Some("Find callers"),
                Some("Watch"),
                "Find callers",
                Some("explorer"),
            ),
            (Some(""), Some("Watch"), "Watch", Some("explorer")),
            (None, Some("Watch"), "Watch", Some("general")),
            (Some(""), Some(""), "Subagent", Some("explorer")),
            (None, Some(""), "Subagent", Some("general")),
            (Some(""), None, "Subagent", Some("explorer")),
        ];
        for (call, job, title, agent_type) in cases {
            let mut state = state_with(
                call.map(|call| agent_call("toolu_a", call, None))
                    .into_iter()
                    .collect(),
            );
            state.jobs = job
                .map(|job| agent_job("toolu_a", job))
                .into_iter()
                .collect();
            let shown = view(&state);
            assert_eq!(shown.title, title, "call {call:?}, job {job:?}");
            assert_eq!(
                shown.agent_type.as_deref(),
                agent_type,
                "call {call:?}, job {job:?}"
            );
        }
    }
}
