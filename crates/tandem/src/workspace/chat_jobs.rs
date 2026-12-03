//! The work Claude Code runs beside the conversation, drawn above the message box:
//! workflows with their progress, subagents and background shells with the output of the
//! one selected.
use super::chat_timeline::plain_output;
use super::chat_tools::spark;
use super::conversation::ConversationView;
use super::fonts::FaceStyle as _;
use super::*;
use crate::appearance::{Palette, palette, solid_section, ui_fonts};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use tandem_claude::view::{self, JobLine, JobOutputView, JobPanel, ShellLine, WorkflowLine};
use tandem_claude::{ChatState, JobKind};

/// How far the lines under a workflow or a subagent are indented: past the spark and the
/// gap after it, so they line up with its title.
const INDENT: f32 = 20.;

/// What the view remembers about the work panel. It is window state, never stored.
#[derive(Default)]
pub(super) struct JobsUi {
    /// The shells list under the panel's shells line is open.
    pub shells_open: bool,
    /// The shell whose output shows; it is read once a second.
    pub shell: Option<String>,
    reader: Option<Task<()>>,
}

impl ConversationView {
    /// Opens the shells list with its first shell selected, or closes it.
    fn toggle_shells(&mut self, state: &ChatState, cx: &mut Context<Self>) {
        if self.jobs.shells_open {
            self.jobs = JobsUi::default();
            cx.notify();
            return;
        }
        self.jobs.shells_open = true;
        let first = view::job_panel(state, now_ms())
            .and_then(|panel| panel.shells.into_iter().next())
            .map(|shell| shell.id);
        match first {
            Some(job) => self.select_shell(job, cx),
            None => cx.notify(),
        }
    }

    /// Shows the output of shell `job`: reads it now, then once a second while a shell is
    /// selected.
    fn select_shell(&mut self, job: String, cx: &mut Context<Self>) {
        self.send(Command::ReadJobOutput(job.clone()));
        self.jobs.shell = Some(job);
        if self.jobs.reader.is_none() {
            self.jobs.reader = Some(cx.spawn(async move |this, cx| {
                loop {
                    smol::Timer::after(Duration::from_secs(1)).await;
                    let read = this.update(cx, |this, _| {
                        let shell = this.jobs.shell.clone()?;
                        this.send(Command::ReadJobOutput(shell));
                        Some(())
                    });
                    if !matches!(read, Ok(Some(()))) {
                        break;
                    }
                }
            }));
        }
        cx.notify();
    }

    /// Follows a new state of the shown conversation: another task, or no shell left,
    /// closes the shells list; when the selected shell ended, the first one left shows.
    pub(super) fn follow_jobs(&mut self, state: &ChatState, task_changed: bool) {
        let shells: Vec<&str> = state
            .jobs
            .iter()
            .filter(|job| job.kind == JobKind::Shell)
            .map(|job| job.id.as_str())
            .collect();
        let Some(first) = shells.first().filter(|_| !task_changed) else {
            self.jobs = JobsUi::default();
            return;
        };
        if let Some(selected) = &self.jobs.shell
            && !shells.contains(&selected.as_str())
        {
            self.send(Command::ReadJobOutput((*first).to_owned()));
            self.jobs.shell = Some((*first).to_owned());
        }
    }

    /// The panel of the work Claude Code runs beside the conversation, in the interface font
    /// at the chat's small size; none while it runs nothing.
    pub(super) fn job_panel(
        &self,
        state: &ChatState,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let JobPanel {
            workflows,
            agents,
            more_agents,
            shells,
        } = view::job_panel(state, now_ms())?;
        let p = palette(cx.theme().mode);
        let (_, small, _) = self.chat_sizes(cx);
        let mut lines: Vec<AnyElement> = Vec::new();
        for workflow in &workflows {
            lines.push(self.workflow_row(workflow, p, cx));
            lines.extend(
                workflow
                    .agents
                    .iter()
                    .map(|agent| workflow_agent_row(agent, p)),
            );
            lines.extend(more_row(workflow.more_agents, p));
        }
        lines.extend(agents.iter().map(|agent| self.job_row(agent, p, cx)));
        lines.extend(more_row(more_agents, p));
        if !shells.is_empty() {
            lines.push(self.shells_row(shells.len(), p, cx));
            if self.jobs.shells_open {
                lines.extend(shells.iter().map(|shell| self.shell_row(shell, p, cx)));
                lines.extend(
                    self.jobs
                        .shell
                        .as_deref()
                        .map(|shell| self.shell_output(state, shell, p, cx)),
                );
            }
        }
        Some(
            solid_section(div(), cx)
                .id("chat-jobs")
                .v_flex()
                .min_w_0()
                .gap_1()
                .px_2()
                .py_1()
                .border_1()
                .face_family(&ui_fonts(cx).interface)
                .text_size(small)
                .children(lines)
                .into_any_element(),
        )
    }

    /// A workflow: its spark, its title, the bar of its finished agents, their counts, how
    /// long it has run and its Stop button.
    fn workflow_row(
        &self,
        workflow: &WorkflowLine,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let bar = div()
            .flex_1()
            .min_w(px(40.))
            .h(px(4.))
            .rounded_full()
            .bg(p.border)
            .when_some(workflow.fraction, |bar, fraction| {
                bar.child(
                    div()
                        .h_full()
                        .rounded_full()
                        .bg(p.foreground)
                        .w(relative(fraction)),
                )
            });
        div()
            .h_flex()
            .items_center()
            .gap_2()
            .min_w_0()
            .child(spark(
                SharedString::from(format!("chat-job-spark:{}", workflow.id)),
                p.foreground,
            ))
            .child(
                cut(workflow.title.clone())
                    .max_w(relative(0.4))
                    .font_semibold(),
            )
            .child(bar)
            .child(cut(workflow.counts.clone()).text_color(p.secondary_foreground))
            .children(
                workflow
                    .failed
                    .clone()
                    .map(|failed| fixed(failed).text_color(p.error)),
            )
            .children(
                workflow
                    .elapsed
                    .clone()
                    .map(|elapsed| fixed(elapsed).text_color(p.secondary_foreground)),
            )
            .child(self.stop_button(&workflow.id, cx))
            .into_any_element()
    }

    /// A subagent or another task: its spark, its title, its type, what it does, how long
    /// it has run and its Stop button.
    fn job_row(&self, job: &JobLine, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        div()
            .h_flex()
            .items_center()
            .gap_2()
            .min_w_0()
            .child(spark(
                SharedString::from(format!("chat-job-spark:{}", job.id)),
                p.foreground,
            ))
            .child(cut(job.title.clone()).font_semibold())
            .children(
                job.agent_type
                    .clone()
                    .map(|agent_type| fixed(agent_type).text_color(p.secondary_foreground)),
            )
            .children(
                job.doing
                    .clone()
                    .map(|doing| cut(doing).text_color(p.secondary_foreground)),
            )
            .child(div().flex_1())
            .children(
                job.elapsed
                    .clone()
                    .map(|elapsed| fixed(elapsed).text_color(p.secondary_foreground)),
            )
            .child(self.stop_button(&job.id, cx))
            .into_any_element()
    }

    /// "1 shell" or "<n> shells"; a click opens or closes the list of the shells.
    fn shells_row(&self, count: usize, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let open = self.jobs.shells_open;
        div()
            .id("chat-jobs-shells")
            .h_flex()
            .items_center()
            .gap_2()
            .min_w_0()
            .cursor_pointer()
            .rounded(px(4.))
            .hover(|style| style.bg(p.hover()))
            .role(Role::Button)
            .aria_label(if open {
                "Hide the shells"
            } else {
                "Show the shells"
            })
            .text_color(p.secondary_foreground)
            .child(Icon::new(Lucide::SquareTerminal).xsmall())
            .child(view::shells_label(count))
            .child(
                Icon::new(if open {
                    Lucide::ChevronDown
                } else {
                    Lucide::ChevronRight
                })
                .xsmall(),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(state) = this.state() {
                    this.toggle_shells(&state, cx);
                }
            }))
            .into_any_element()
    }

    /// A shell in the open list: its command and how long it has run, which a click
    /// selects, beside its Stop button.
    fn shell_row(&self, shell: &ShellLine, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let selected = self.jobs.shell.as_deref() == Some(shell.id.as_str());
        let job = shell.id.clone();
        let select = div()
            .id(SharedString::from(format!("chat-job-shell:{}", shell.id)))
            .flex_1()
            .min_w_0()
            .h_flex()
            .items_center()
            .gap_2()
            .px_1()
            .rounded(px(4.))
            .cursor_pointer()
            .when(selected, |area| area.bg(p.selected))
            .when(!selected, |area| area.hover(|style| style.bg(p.hover())))
            .child(
                cut(shell.command.clone())
                    .flex_1()
                    .face_family(&ui_fonts(cx).chat_code),
            )
            .children(
                shell
                    .elapsed
                    .clone()
                    .map(|elapsed| fixed(elapsed).text_color(p.secondary_foreground)),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.select_shell(job.clone(), cx)));
        div()
            .h_flex()
            .items_center()
            .gap_2()
            .min_w_0()
            .pl(px(INDENT))
            .child(select)
            .child(self.stop_button(&shell.id, cx))
            .into_any_element()
    }

    /// The output of the selected shell `job` as last read, without its escape sequences.
    fn shell_output(
        &self,
        state: &ChatState,
        job: &str,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let output = div().v_flex().gap_1().min_w_0().pl(px(INDENT));
        match view::job_output_view(state, job) {
            JobOutputView::Reading => output
                .text_color(p.secondary_foreground)
                .child("Reading output…"),
            JobOutputView::Empty => output
                .text_color(p.secondary_foreground)
                .child("No output yet."),
            JobOutputView::Text { text, truncated } => {
                let lines: Vec<SharedString> = plain_output(&text)
                    .lines()
                    .map(|line| SharedString::from(line.to_owned()))
                    .collect();
                output
                    .child(self.plain_card("chat-job-output", &lines, false, p, cx))
                    .when(truncated, |output| {
                        output.child(
                            div()
                                .text_color(p.secondary_foreground)
                                .child("Earlier output is not shown."),
                        )
                    })
            }
            JobOutputView::Failed(message) => output.text_color(p.error).child(message),
        }
        .into_any_element()
    }

    /// Stops the job `job`. An icon-only button, so the rows that hold it are not clickable.
    fn stop_button(&self, job: &str, cx: &mut Context<Self>) -> Button {
        let job = job.to_owned();
        Button::new(SharedString::from(format!("chat-job-stop:{job}")))
            .icon(Lucide::Square)
            .ghost()
            .xsmall()
            .accessibility_label("Stop")
            .tooltip("Stop")
            .on_click(cx.listener(move |this, _, _, _| this.send(Command::StopJob(job.clone()))))
    }
}

/// An agent of a workflow, under the workflow: its label, what it does and how long it has
/// run. Claude Code gives it no task id, so it cannot be stopped on its own.
fn workflow_agent_row(agent: &JobLine, p: Palette) -> AnyElement {
    div()
        .h_flex()
        .items_center()
        .gap_2()
        .min_w_0()
        .pl(px(INDENT))
        .child(cut(agent.title.clone()))
        .children(
            agent
                .doing
                .clone()
                .map(|doing| cut(doing).text_color(p.secondary_foreground)),
        )
        .child(div().flex_1())
        .children(
            agent
                .elapsed
                .clone()
                .map(|elapsed| fixed(elapsed).text_color(p.secondary_foreground)),
        )
        .into_any_element()
}

/// "+N more" under the lines it counts; none when `more` is 0.
fn more_row(more: usize, p: Palette) -> Option<AnyElement> {
    (more > 0).then(|| {
        div()
            .pl(px(INDENT))
            .text_color(p.secondary_foreground)
            .child(format!("+{more} more"))
            .into_any_element()
    })
}

/// Text cut with "…" when its row is narrow: a title, what a job does, a workflow's counts.
fn cut(text: String) -> Div {
    div().min_w_0().truncate().child(text)
}

/// Text that keeps its width while the text beside it is cut.
fn fixed(text: String) -> Div {
    div().flex_shrink_0().whitespace_nowrap().child(text)
}
