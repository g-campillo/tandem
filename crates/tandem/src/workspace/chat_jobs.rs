//! The work Claude Code runs beside the conversation, drawn above the message box:
//! workflows with their progress, subagents and background shells.
use super::chat_tools::spark;
use super::conversation::ConversationView;
use super::fonts::FaceStyle as _;
use super::*;
use crate::appearance::{Palette, palette, solid_section, ui_fonts};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use tandem_claude::ChatState;
use tandem_claude::view::{self, JobLine, JobPanel, WorkflowLine};

/// How far the lines under a workflow or a subagent are indented: past the spark and the
/// gap after it, so they line up with its title.
const INDENT: f32 = 20.;

impl ConversationView {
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
            lines.push(
                div()
                    .h_flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .text_color(p.secondary_foreground)
                    .child(Icon::new(Lucide::SquareTerminal).xsmall())
                    .child(view::shells_label(shells.len()))
                    .into_any_element(),
            );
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
