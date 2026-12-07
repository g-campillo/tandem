//! What the chat shows of the work Claude Code runs beside the conversation
//! (`ChatState::jobs`): subagents, background shells and workflows.

use super::{format_elapsed, tool_display_name};
use crate::protocol::{Job, JobKind, WorkflowPhase};
use crate::state::ChatState;
use tandem_core::chat::{ItemKind, ToolDetail};

/// The most agents the panel lists under one workflow, and the most subagents; a
/// "+N more" line counts the rest.
pub const PANEL_LINES: usize = 4;

/// Whether Claude works in the conversation: a turn runs (Tandem's, or one Claude Code
/// started on its own), or Claude Code runs a subagent, a shell or a workflow that it
/// started.
pub fn claude_works(state: &ChatState) -> bool {
    turn_runs(state) || !state.jobs.is_empty()
}

/// Whether the conversation waits for the user: a permission card or Claude's questions.
pub fn waits_for_user(state: &ChatState) -> bool {
    state.pending_permission.is_some() || state.pending_question.is_some()
}

/// Whether a turn runs: Tandem's, or one Claude Code started on its own. While one runs the
/// composer shows Stop and the transcript its Working row; work beside the conversation
/// alone shows neither.
pub fn turn_runs(state: &ChatState) -> bool {
    state.turn.is_some() || state.unprompted_turn.is_some()
}

/// When the running turn started: Tandem's turn, else Claude Code's own.
pub fn turn_started_ms(state: &ChatState) -> Option<i64> {
    if state.turn.is_some() {
        state.turn_started_ms
    } else {
        state.unprompted_turn
    }
}

/// The panel above the message box while Claude Code runs work beside the conversation.
#[derive(Clone, Debug, PartialEq)]
pub struct JobPanel {
    pub workflows: Vec<WorkflowLine>,
    /// Subagents, then other tasks, each in the order they started; at most `PANEL_LINES`.
    pub agents: Vec<JobLine>,
    /// The subagents and other tasks beyond `PANEL_LINES`.
    pub more_agents: usize,
    /// Background shells, oldest first.
    pub shells: Vec<ShellLine>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorkflowLine {
    pub id: String,
    /// The workflow's name, else its description, else "Workflow".
    pub title: String,
    /// The finished share of its agents so far, 0 to 1; none before it has any.
    pub fraction: Option<f32>,
    /// "<finished> of <total> agents", or "Starting…" before it has any.
    pub counts: String,
    /// "<n> failed" when any failed.
    pub failed: Option<String>,
    /// "<n> queued" while Claude Code holds agents in its queue.
    pub queued: Option<String>,
    /// Each phase's finished agents out of its agents, "plan-a 2/2 · plan-b 1/3", when the
    /// workflow has two phases or more.
    pub phases: Option<String>,
    pub elapsed: Option<String>,
    /// Its running agents, with their agent type; at most `PANEL_LINES`.
    pub agents: Vec<JobLine>,
    pub more_agents: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobLine {
    /// The job's id; empty for an agent of a workflow, which Claude Code gives none.
    pub id: String,
    pub title: String,
    /// The subagent type, such as "explorer".
    pub agent_type: Option<String>,
    /// What it does now: Claude Code's summary, else the tool it called last.
    pub doing: Option<String>,
    pub elapsed: Option<String>,
    /// The tool use id to open its read-only view; only subagents started with the Agent
    /// tool have one.
    pub view: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellLine {
    pub id: String,
    /// The command from its Bash call in the chat, else the job's description.
    pub command: String,
    pub elapsed: Option<String>,
}

/// The panel at `now_ms`; none while Claude Code runs nothing beside the conversation.
pub fn job_panel(state: &ChatState, now_ms: i64) -> Option<JobPanel> {
    if state.jobs.is_empty() {
        return None;
    }
    let elapsed = |started: Option<i64>| started.map(|started| format_elapsed(now_ms - started));
    let mut workflows = Vec::new();
    let (mut agents, mut others, mut shells) = (Vec::new(), Vec::new(), Vec::new());
    for job in &state.jobs {
        match job.kind {
            JobKind::Workflow => workflows.push(workflow_line(job, elapsed)),
            JobKind::Agent => agents.push(job_line(job, "Subagent", elapsed)),
            JobKind::Other => others.push(job_line(job, "Background task", elapsed)),
            JobKind::Shell => shells.push(ShellLine {
                id: job.id.clone(),
                command: shell_command(state, job),
                elapsed: elapsed(job.started_ms),
            }),
        }
    }
    agents.append(&mut others);
    let more_agents = capped(&mut agents);
    Some(JobPanel {
        workflows,
        agents,
        more_agents,
        shells,
    })
}

/// "1 shell", "2 shells".
pub fn shells_label(count: usize) -> String {
    if count == 1 {
        "1 shell".into()
    } else {
        format!("{count} shells")
    }
}

/// What the panel shows of the selected shell's output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JobOutputView {
    /// Nothing read yet for this shell.
    Reading,
    Empty,
    Text {
        text: String,
        truncated: bool,
    },
    Failed(String),
}

/// What the panel shows of the output of shell `job`, from its latest read.
pub fn job_output_view(state: &ChatState, job: &str) -> JobOutputView {
    match &state.job_output {
        Some(output) if output.job == job => match &output.error {
            Some(error) => JobOutputView::Failed(error.clone()),
            None if output.text.trim().is_empty() => JobOutputView::Empty,
            None => JobOutputView::Text {
                text: output.text.clone(),
                truncated: output.truncated,
            },
        },
        _ => JobOutputView::Reading,
    }
}

/// Cuts `lines` at `PANEL_LINES` and says how many were cut.
fn capped(lines: &mut Vec<JobLine>) -> usize {
    let more = lines.len().saturating_sub(PANEL_LINES);
    lines.truncate(PANEL_LINES);
    more
}

fn non_empty(text: Option<&str>) -> Option<&str> {
    text.filter(|text| !text.is_empty())
}

fn workflow_line(job: &Job, elapsed: impl Fn(Option<i64>) -> Option<String>) -> WorkflowLine {
    let progress = job.workflow.as_ref();
    let title = non_empty(progress.and_then(|progress| progress.name.as_deref()))
        .or(non_empty(Some(&job.description)))
        .unwrap_or("Workflow")
        .to_owned();
    let (fraction, counts, failed) = match progress {
        Some(progress) if progress.total > 0 => {
            let finished = progress.done + progress.failed;
            (
                Some((finished as f32 / progress.total as f32).min(1.)),
                format!("{finished} of {} agents", progress.total),
                (progress.failed > 0).then(|| format!("{} failed", progress.failed)),
            )
        }
        _ => (None, "Starting…".to_owned(), None),
    };
    let queued = progress
        .filter(|progress| progress.queued > 0)
        .map(|progress| format!("{} queued", progress.queued));
    let phases = progress
        .filter(|progress| progress.phases.len() > 1)
        .map(|progress| phases_label(&progress.phases));
    let mut agents: Vec<JobLine> = progress
        .into_iter()
        .flat_map(|progress| &progress.agents)
        .map(|agent| JobLine {
            id: String::new(),
            title: agent.label.clone(),
            agent_type: non_empty(agent.agent_type.as_deref()).map(str::to_owned),
            doing: non_empty(agent.last_tool.as_deref()).map(tool_display_name),
            elapsed: elapsed(agent.started_ms),
            view: None,
        })
        .collect();
    let more_agents = capped(&mut agents);
    WorkflowLine {
        id: job.id.clone(),
        title,
        fraction,
        counts,
        failed,
        queued,
        phases,
        elapsed: elapsed(job.started_ms),
        agents,
        more_agents,
    }
}

/// "plan-a 2/2 · plan-b 1/3": each phase's finished agents (done, skipped or failed) out of
/// its agents so far. A phase without a title is called by its place, "Phase 2".
fn phases_label(phases: &[WorkflowPhase]) -> String {
    phases
        .iter()
        .enumerate()
        .map(|(place, phase)| {
            let finished = phase.done + phase.failed;
            match non_empty(Some(&phase.title)) {
                Some(title) => format!("{title} {finished}/{}", phase.total),
                None => format!("Phase {} {finished}/{}", place + 1, phase.total),
            }
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

/// A subagent or another task; `fallback` titles one without a description.
fn job_line(job: &Job, fallback: &str, elapsed: impl Fn(Option<i64>) -> Option<String>) -> JobLine {
    JobLine {
        id: job.id.clone(),
        title: non_empty(Some(&job.description))
            .unwrap_or(fallback)
            .to_owned(),
        agent_type: job.agent_type.clone(),
        doing: non_empty(job.summary.as_deref())
            .map(str::to_owned)
            .or_else(|| non_empty(job.last_tool.as_deref()).map(tool_display_name)),
        elapsed: elapsed(job.started_ms),
        view: non_empty(job.tool_use_id.as_deref())
            .filter(|_| job.kind == JobKind::Agent)
            .map(str::to_owned),
    }
}

/// The command of the Bash call that started the shell `job`, else its description.
fn shell_command(state: &ChatState, job: &Job) -> String {
    let call = job.tool_use_id.as_deref();
    let command = state.items.iter().rev().find_map(|item| match &item.kind {
        ItemKind::Activity {
            id: Some(id),
            detail: Some(ToolDetail::Bash { command, .. }),
            ..
        } if Some(id.as_str()) == call => Some(command.as_str()),
        _ => None,
    });
    non_empty(command).unwrap_or(&job.description).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{QuestionOption, UserQuestion, WorkflowAgent, WorkflowProgress};
    use crate::state::{JobOutput, PendingQuestion, TurnKind};
    use tandem_core::chat::{ActivityKind, ChatItem};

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

    #[test]
    fn a_permission_card_or_pending_questions_wait_for_the_user() {
        let mut state = ChatState::starting();
        assert!(!waits_for_user(&state), "nothing waits");

        state.pending_permission = Some(1);
        assert!(waits_for_user(&state), "a permission card");

        let mut state = ChatState::starting();
        state.pending_question = Some(PendingQuestion {
            request: "r1".into(),
            questions: vec![UserQuestion {
                question: "Which layout?".into(),
                header: "Layout".into(),
                multi_select: false,
                options: vec![QuestionOption {
                    label: "Sidebar".into(),
                    description: "Menu on the left".into(),
                    preview: None,
                }],
            }],
        });
        assert!(waits_for_user(&state), "Claude's questions");
    }

    /// The clock of these tests: 100 s after the jobs' clock starts.
    const NOW: i64 = 100_000;

    fn job(id: &str, kind: JobKind, description: &str) -> Job {
        Job {
            id: id.into(),
            kind,
            description: description.into(),
            tool_use_id: None,
            agent_type: None,
            background: true,
            started_ms: Some(NOW - 12_000),
            last_tool: None,
            summary: None,
            workflow: None,
        }
    }

    fn running(label: &str, started_ms: Option<i64>, last_tool: Option<&str>) -> WorkflowAgent {
        WorkflowAgent {
            label: label.into(),
            agent_type: None,
            started_ms,
            last_tool: last_tool.map(Into::into),
        }
    }

    fn phase(title: &str, done: u32, failed: u32, total: u32) -> WorkflowPhase {
        WorkflowPhase {
            title: title.into(),
            done,
            failed,
            total,
        }
    }

    fn workflow(name: Option<&str>, total: u32, agents: Vec<WorkflowAgent>) -> Job {
        Job {
            workflow: Some(WorkflowProgress {
                name: name.map(Into::into),
                done: 0,
                failed: 0,
                queued: 0,
                total,
                phases: Vec::new(),
                agents,
            }),
            ..job("task_flow", JobKind::Workflow, "Run the plan")
        }
    }

    fn panel(jobs: Vec<Job>) -> JobPanel {
        let mut state = ChatState::starting();
        state.jobs = jobs;
        job_panel(&state, NOW).expect("a panel while jobs run")
    }

    fn bash_call(id: &str, command: &str) -> ChatItem {
        ChatItem {
            id: 1,
            created_at_ms: 1,
            kind: ItemKind::Activity {
                kind: ActivityKind::Command,
                label: command.into(),
                id: Some(id.into()),
                tool: Some("Bash".into()),
                parent: None,
                detail: Some(ToolDetail::Bash {
                    command: command.into(),
                    description: None,
                    truncated: false,
                }),
                result: None,
            },
        }
    }

    #[test]
    fn no_panel_without_jobs() {
        assert_eq!(job_panel(&ChatState::starting(), NOW), None);
    }

    #[test]
    fn a_workflow_shows_its_finished_share_and_running_agents() {
        let mut flow = workflow(
            Some("build-execute"),
            8,
            vec![
                running(
                    "plan #2 implement",
                    Some(NOW - 65_000),
                    Some("mcp__tandem__show_step"),
                ),
                running("plan #3 review", Some(NOW - 5_000), Some("Edit")),
            ],
        );
        let progress = flow.workflow.as_mut().unwrap();
        (progress.done, progress.failed, progress.queued) = (3, 1, 2);
        let panel = panel(vec![flow]);
        assert_eq!(panel.workflows.len(), 1);
        let line = &panel.workflows[0];
        assert_eq!(line.id, "task_flow");
        assert_eq!(line.title, "build-execute");
        assert_eq!(line.fraction, Some(0.5));
        assert_eq!(line.counts, "4 of 8 agents");
        assert_eq!(line.failed.as_deref(), Some("1 failed"));
        assert_eq!(line.queued.as_deref(), Some("2 queued"));
        assert_eq!(line.phases, None);
        assert_eq!(line.elapsed.as_deref(), Some("12s"));
        assert_eq!(
            line.agents,
            vec![
                JobLine {
                    id: String::new(),
                    title: "plan #2 implement".into(),
                    agent_type: None,
                    doing: Some("show_step (tandem)".into()),
                    elapsed: Some("1m 05s".into()),
                    view: None,
                },
                JobLine {
                    id: String::new(),
                    title: "plan #3 review".into(),
                    agent_type: None,
                    doing: Some("Edit".into()),
                    elapsed: Some("5s".into()),
                    view: None,
                },
            ]
        );
        assert_eq!(line.more_agents, 0);
        assert!(panel.agents.is_empty() && panel.shells.is_empty());
    }

    #[test]
    fn a_workflow_with_two_phases_or_more_shows_each_phases_finished_agents() {
        // (phases, the phase line)
        let cases = [
            (vec![], None),
            (vec![phase("plan", 1, 0, 3)], None),
            (
                vec![phase("plan-a", 2, 0, 2), phase("plan-b", 0, 1, 3)],
                Some("plan-a 2/2 · plan-b 1/3"),
            ),
            (
                vec![phase("", 1, 0, 1), phase("b", 0, 0, 2)],
                Some("Phase 1 1/1 · b 0/2"),
            ),
        ];
        for (phases, expected) in cases {
            let mut flow = workflow(Some("flow"), 5, vec![]);
            flow.workflow.as_mut().unwrap().phases = phases.clone();
            let line = panel(vec![flow]).workflows.remove(0);
            assert_eq!(line.phases.as_deref(), expected, "{phases:?}");
        }
    }

    #[test]
    fn a_workflow_counts_its_queued_agents_when_it_has_any() {
        for (queued, expected) in [(0, None), (3, Some("3 queued"))] {
            let mut flow = workflow(Some("flow"), 5, vec![]);
            flow.workflow.as_mut().unwrap().queued = queued;
            let line = panel(vec![flow]).workflows.remove(0);
            assert_eq!(line.queued.as_deref(), expected, "{queued}");
        }
    }

    #[test]
    fn a_workflow_agent_shows_its_agent_type() {
        let agents = vec![
            WorkflowAgent {
                agent_type: Some("implementer".into()),
                ..running("a", Some(NOW), None)
            },
            WorkflowAgent {
                agent_type: Some(String::new()),
                ..running("b", Some(NOW), None)
            },
            running("c", Some(NOW), None),
        ];
        let line = panel(vec![workflow(Some("flow"), 3, agents)])
            .workflows
            .remove(0);
        let types: Vec<Option<&str>> = line
            .agents
            .iter()
            .map(|agent| agent.agent_type.as_deref())
            .collect();
        assert_eq!(types, [Some("implementer"), None, None]);
    }

    #[test]
    fn a_workflow_without_agents_is_starting() {
        let cases = [
            (workflow(Some("build-execute"), 0, vec![]), "no agents yet"),
            (
                Job {
                    workflow: None,
                    ..workflow(None, 0, vec![])
                },
                "no workflow progress",
            ),
        ];
        for (flow, what) in cases {
            let line = panel(vec![flow]).workflows.remove(0);
            assert_eq!(line.fraction, None, "{what}");
            assert_eq!(line.counts, "Starting…", "{what}");
            assert_eq!(line.failed, None, "{what}");
        }
    }

    #[test]
    fn a_workflow_lists_four_agents_and_counts_the_rest() {
        let agents = (1..=6)
            .map(|n| running(&format!("agent {n}"), Some(NOW), None))
            .collect();
        let line = panel(vec![workflow(Some("flow"), 6, agents)])
            .workflows
            .remove(0);
        let titles: Vec<&str> = line
            .agents
            .iter()
            .map(|agent| agent.title.as_str())
            .collect();
        assert_eq!(titles, ["agent 1", "agent 2", "agent 3", "agent 4"]);
        assert_eq!(line.more_agents, 2);
    }

    #[test]
    fn workflow_titles_fall_back_to_the_description_then_workflow() {
        // (workflow name, description, title)
        let cases = [
            (Some("build-execute"), "Run the plan", "build-execute"),
            (Some(""), "Run the plan", "Run the plan"),
            (None, "Run the plan", "Run the plan"),
            (None, "", "Workflow"),
            (Some(""), "", "Workflow"),
        ];
        for (name, description, title) in cases {
            let flow = Job {
                description: description.into(),
                ..workflow(name, 0, vec![])
            };
            assert_eq!(
                panel(vec![flow]).workflows[0].title,
                title,
                "name {name:?}, description {description:?}"
            );
        }
        let bare = Job {
            workflow: None,
            ..job("task_flow", JobKind::Workflow, "")
        };
        assert_eq!(
            panel(vec![bare]).workflows[0].title,
            "Workflow",
            "no progress"
        );
    }

    #[test]
    fn subagents_show_their_type_and_what_they_do() {
        let watcher = Job {
            agent_type: Some("general".into()),
            last_tool: Some("Bash".into()),
            summary: Some("Tailing the logs".into()),
            ..job("task_watch", JobKind::Agent, "Watch the logs")
        };
        let explorer = Job {
            agent_type: Some("explorer".into()),
            last_tool: Some("mcp__brain__brain_search".into()),
            summary: Some(String::new()),
            ..job("task_explore", JobKind::Agent, "")
        };
        let monitor = job("task_monitor", JobKind::Other, "");
        let mixed = panel(vec![monitor, watcher, explorer]);
        assert_eq!(
            mixed.agents,
            vec![
                JobLine {
                    id: "task_watch".into(),
                    title: "Watch the logs".into(),
                    agent_type: Some("general".into()),
                    doing: Some("Tailing the logs".into()),
                    elapsed: Some("12s".into()),
                    view: None,
                },
                JobLine {
                    id: "task_explore".into(),
                    title: "Subagent".into(),
                    agent_type: Some("explorer".into()),
                    doing: Some("brain_search (brain)".into()),
                    elapsed: Some("12s".into()),
                    view: None,
                },
                JobLine {
                    id: "task_monitor".into(),
                    title: "Background task".into(),
                    agent_type: None,
                    doing: None,
                    elapsed: Some("12s".into()),
                    view: None,
                },
            ],
            "agents come before other tasks; the summary wins over the last tool"
        );
        assert_eq!(mixed.more_agents, 0);

        let five = panel(
            (1..=5)
                .map(|n| job(&format!("task_{n}"), JobKind::Agent, &format!("agent {n}")))
                .collect(),
        );
        let ids: Vec<&str> = five.agents.iter().map(|agent| agent.id.as_str()).collect();
        assert_eq!(ids, ["task_1", "task_2", "task_3", "task_4"]);
        assert_eq!(five.more_agents, 1);
    }

    #[test]
    fn only_agent_jobs_can_be_viewed() {
        let started = |kind, tool_use_id: Option<&str>| Job {
            tool_use_id: tool_use_id.map(Into::into),
            ..job("task_job", kind, "Look around")
        };
        // (the job, the tool use id its View opens, what it is)
        let cases = [
            (
                started(JobKind::Agent, Some("toolu_a")),
                Some("toolu_a"),
                "a subagent",
            ),
            (
                started(JobKind::Agent, None),
                None,
                "a subagent without a call",
            ),
            (started(JobKind::Agent, Some("")), None, "an empty call id"),
            (
                started(JobKind::Other, Some("toolu_m")),
                None,
                "another task",
            ),
        ];
        for (job, view, what) in cases {
            let panel = panel(vec![job]);
            assert_eq!(panel.agents[0].view.as_deref(), view, "{what}");
        }
        let flow = workflow(Some("flow"), 1, vec![running("agent", Some(NOW), None)]);
        assert_eq!(
            panel(vec![flow]).workflows[0].agents[0].view,
            None,
            "an agent of a workflow"
        );
    }

    #[test]
    fn a_shell_shows_the_command_of_its_bash_call() {
        let started = Job {
            tool_use_id: Some("toolu_s".into()),
            ..job("task_shell", JobKind::Shell, "Start the dev server")
        };
        // (items in the chat, command)
        let cases = [
            (vec![bash_call("toolu_s", "npm run dev")], "npm run dev"),
            (vec![], "Start the dev server"),
            (vec![bash_call("toolu_other", "ls")], "Start the dev server"),
            (vec![bash_call("toolu_s", "")], "Start the dev server"),
        ];
        for (items, command) in cases {
            let mut state = ChatState::starting();
            state.items = items.clone();
            state.jobs = vec![started.clone()];
            let panel = job_panel(&state, NOW).unwrap();
            assert_eq!(
                panel.shells,
                vec![ShellLine {
                    id: "task_shell".into(),
                    command: command.into(),
                    elapsed: Some("12s".into()),
                }],
                "{items:?}"
            );
            assert!(
                panel.workflows.is_empty() && panel.agents.is_empty(),
                "{items:?}"
            );
        }
    }

    #[test]
    fn elapsed_is_missing_without_a_start_time() {
        let flow = Job {
            started_ms: None,
            ..workflow(Some("flow"), 1, vec![running("agent", None, None)])
        };
        let agent = Job {
            started_ms: None,
            ..job("task_agent", JobKind::Agent, "Look around")
        };
        let shell = Job {
            started_ms: None,
            ..shell("task_shell")
        };
        let panel = panel(vec![flow, agent, shell]);
        assert_eq!(panel.workflows[0].elapsed, None, "the workflow");
        assert_eq!(panel.workflows[0].agents[0].elapsed, None, "its agent");
        assert_eq!(panel.agents[0].elapsed, None, "a subagent");
        assert_eq!(panel.shells[0].elapsed, None, "a shell");
    }

    #[test]
    fn shells_label_counts_shells() {
        let cases = [(1, "1 shell"), (2, "2 shells"), (5, "5 shells")];
        for (count, label) in cases {
            assert_eq!(shells_label(count), label, "{count} shells");
        }
    }

    #[test]
    fn job_output_view_says_what_the_panel_shows() {
        let read = |job: &str, text: &str, truncated: bool, error: Option<&str>| JobOutput {
            job: job.into(),
            text: text.into(),
            truncated,
            error: error.map(Into::into),
        };
        // (the last read, what the panel shows of task_shell, what it is)
        let cases = [
            (None, JobOutputView::Reading, "nothing read yet"),
            (
                Some(read("task_other", "ready", false, None)),
                JobOutputView::Reading,
                "another shell's output",
            ),
            (
                Some(read("task_shell", "", false, Some("No task found"))),
                JobOutputView::Failed("No task found".into()),
                "a failed read",
            ),
            (
                Some(read("task_shell", " \n\t\n", false, None)),
                JobOutputView::Empty,
                "whitespace only",
            ),
            (
                Some(read("task_shell", "ready\n", true, None)),
                JobOutputView::Text {
                    text: "ready\n".into(),
                    truncated: true,
                },
                "text whose start was cut",
            ),
        ];
        for (output, shown, what) in cases {
            let mut state = ChatState::starting();
            state.job_output = output;
            assert_eq!(job_output_view(&state, "task_shell"), shown, "{what}");
        }
    }

    #[test]
    fn claude_codes_own_turn_shows_stop_and_the_working_row() {
        use crate::view::{StopButton, WorkingRow, composer_buttons, working_row};
        let mut state = ChatState::starting();
        state.unprompted_turn = Some(NOW - 7_000);
        assert_eq!(
            composer_buttons(&state, "", false).stop,
            Some(StopButton::Stop),
            "Stop"
        );
        assert_eq!(
            working_row(&state, NOW),
            Some(WorkingRow {
                label: "Working…".into(),
                elapsed: Some("7s".into()),
                tool: None,
            }),
            "the Working row counts from the start of Claude Code's own turn"
        );
        state.stopping = true;
        assert_eq!(
            composer_buttons(&state, "", false).stop,
            Some(StopButton::Stopping),
            "Stopping"
        );

        // Tandem's turn runs too: its own start counts.
        state.turn = Some(TurnKind::Chat);
        state.turn_started_ms = Some(NOW - 3_000);
        assert_eq!(
            working_row(&state, NOW)
                .and_then(|row| row.elapsed)
                .as_deref(),
            Some("3s"),
            "Tandem's turn"
        );
    }

    #[test]
    fn jobs_alone_show_neither_stop_nor_the_working_row() {
        use crate::view::{composer_buttons, working_row};
        let mut state = ChatState::starting();
        state.jobs = vec![shell("task_shell")];
        assert_eq!(
            composer_buttons(&state, "", false).stop,
            None,
            "the composer's Stop interrupts a turn, not the work beside it"
        );
        assert_eq!(working_row(&state, NOW), None);
    }
}
