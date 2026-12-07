//! The work Claude Code runs beside the conversation, drawn above the message box:
//! workflows with their progress, phases and agents, subagents and background shells with
//! the output of the one selected; and the read-only view of a subagent, which shows in
//! place of the transcript and the composer.
use super::chat_logic::ellipsize;
use super::chat_timeline::{DotState, SubagentLine, plain_output, subagent_lines};
use super::chat_tools::{SPARK, marked_row, spark, timeline_row};
use super::chat_transcript::Transcript;
use super::conversation::ConversationView;
use super::fonts::FaceStyle as _;
use super::*;
use crate::appearance::{
    Palette, compact_button, navigation_button, palette, solid_section, ui_fonts,
};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::shimmer::ShimmerText;
use gpui_kit::component::*;
use gpui_kit::list;
use gpui_kit::prelude::FluentBuilder;
use std::cell::RefCell;
use tandem_claude::view::{
    self, JobLine, JobOutputView, JobPanel, ShellLine, SubagentStatus, SubagentView, WorkflowLine,
};
use tandem_claude::{ChatState, JobKind};

/// How far the lines under a workflow or a subagent are indented: past the spark and the
/// gap after it, so they line up with its title.
const INDENT: f32 = 20.;

/// How many characters of a shell's command its Stop button's accessible name keeps.
const STOP_NAME_CHARS: usize = 40;

/// What the view remembers about the work panel and the subagents opened. It is window
/// state, never stored.
#[derive(Default)]
pub(super) struct JobsUi {
    /// The shells list under the panel's shells line is open.
    pub shells_open: bool,
    /// The shell whose output shows; it is read once a second.
    pub shell: Option<String>,
    reader: Option<Task<()>>,
    /// The subagents opened, by the tool use id of their Agent call, outermost first; the
    /// last one shows.
    pub trail: Vec<String>,
    /// The shown subagent's transcript: its lines and the list that lays out those on
    /// screen.
    pub transcript: RefCell<Transcript<SubagentLine>>,
}

impl JobsUi {
    /// Closes the shells list and stops reading output. The subagents opened stay.
    fn close_shells(&mut self) {
        self.shells_open = false;
        self.shell = None;
        self.reader = None;
    }
}

impl ConversationView {
    /// Opens the shells list with its first shell selected, or closes it.
    fn toggle_shells(&mut self, state: &ChatState, cx: &mut Context<Self>) {
        if self.jobs.shells_open {
            self.jobs.close_shells();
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

    /// Follows a new state of the shown conversation: another task closes the shells list
    /// and the subagents opened, and no shell left closes the shells list; when the
    /// selected shell ended, the first one left shows.
    pub(super) fn follow_jobs(&mut self, state: &ChatState, task_changed: bool) {
        if task_changed {
            self.jobs = JobsUi::default();
            return;
        }
        let shells: Vec<&str> = state
            .jobs
            .iter()
            .filter(|job| job.kind == JobKind::Shell)
            .map(|job| job.id.as_str())
            .collect();
        let Some(first) = shells.first() else {
            self.jobs.close_shells();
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
            lines.extend(workflow.phases.clone().map(|phases| phases_row(phases, p)));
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
            lines.push(self.shells_row(shells.len(), cx));
            if self.jobs.shells_open {
                lines.extend(shells.iter().map(|shell| self.shell_row(shell, cx)));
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

    /// A workflow: its spark, its title, the bar of its finished agents, their counts, its
    /// failed and queued agents, how long it has run and its Stop button.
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
                    .queued
                    .clone()
                    .map(|queued| fixed(queued).text_color(p.secondary_foreground)),
            )
            .children(
                workflow
                    .elapsed
                    .clone()
                    .map(|elapsed| fixed(elapsed).text_color(p.secondary_foreground)),
            )
            .child(self.stop_button(&workflow.id, &workflow.title, cx))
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
            .children(job.view.clone().map(|call| {
                self.view_subagent_button(
                    SharedString::from(format!("chat-job-view:{}", job.id)),
                    call,
                    cx,
                )
            }))
            .child(self.stop_button(&job.id, &job.title, cx))
            .into_any_element()
    }

    /// "1 shell" or "<n> shells", a button that opens or closes the list of the shells.
    fn shells_row(&self, count: usize, cx: &mut Context<Self>) -> AnyElement {
        let open = self.jobs.shells_open;
        let (_, small, _) = self.chat_sizes(cx);
        Button::new("chat-jobs-shells")
            .ghost()
            .xsmall()
            // As wide as its content, at the panel's left.
            .self_start()
            .icon(Lucide::SquareTerminal)
            .child(div().text_size(small).child(view::shells_label(count)))
            .child(
                Icon::new(if open {
                    Lucide::ChevronDown
                } else {
                    Lucide::ChevronRight
                })
                .xsmall(),
            )
            .accessibility_label(if open {
                "Hide the shells"
            } else {
                "Show the shells"
            })
            .toggled(open)
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(state) = this.state() {
                    this.toggle_shells(&state, cx);
                }
            }))
            .into_any_element()
    }

    /// A shell in the open list: a button with its command and how long it has run, which
    /// selects it, beside its Stop button.
    fn shell_row(&self, shell: &ShellLine, cx: &mut Context<Self>) -> AnyElement {
        let selected = self.jobs.shell.as_deref() == Some(shell.id.as_str());
        let job = shell.id.clone();
        let (_, small, _) = self.chat_sizes(cx);
        let label = match &shell.elapsed {
            Some(elapsed) => format!("{}, running for {elapsed}", shell.command),
            None => shell.command.clone(),
        };
        let select = navigation_button(
            Button::new(SharedString::from(format!("chat-job-shell:{}", shell.id))),
            selected,
            cx,
        )
        .xsmall()
        .flex_1()
        .min_w_0()
        .accessibility_label(label)
        .child(
            cut(shell.command.clone())
                .flex_1()
                .text_size(small)
                .face_family(&ui_fonts(cx).chat_code),
        )
        .children(
            shell
                .elapsed
                .clone()
                .map(|elapsed| fixed(elapsed).text_size(small)),
        )
        .on_click(cx.listener(move |this, _, _, cx| this.select_shell(job.clone(), cx)));
        div()
            .h_flex()
            .items_center()
            .gap_2()
            .min_w_0()
            .pl(px(INDENT))
            .child(select)
            .child(self.stop_button(&shell.id, &ellipsize(&shell.command, STOP_NAME_CHARS), cx))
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

    /// Shows the subagent started by the Agent call `call` in place of the transcript, on
    /// top of the subagents opened before.
    pub(super) fn open_subagent(&mut self, call: String, cx: &mut Context<Self>) {
        if self.jobs.trail.last() == Some(&call) {
            self.jobs.transcript.get_mut().follow();
        } else {
            self.jobs.trail.push(call);
            // Another subagent starts at its latest line.
            self.jobs.transcript.get_mut().restart();
        }
        cx.notify();
    }

    /// Goes back one level: to the subagent that started the shown one, or to the chat.
    fn close_subagent(&mut self, cx: &mut Context<Self>) {
        self.jobs.trail.pop();
        // The subagent shown again starts at its latest line.
        self.jobs.transcript.get_mut().restart();
        cx.notify();
    }

    /// The subagent the user opened last; none when none is open or it is gone, and then
    /// the chat shows as usual.
    pub(super) fn shown_subagent(&self, state: &ChatState) -> Option<SubagentView> {
        view::subagent_view(state, self.jobs.trail.last()?, now_ms())
    }

    /// "View": opens the read-only view of the subagent started by the Agent call `call`.
    pub(super) fn view_subagent_button(
        &self,
        id: impl Into<ElementId>,
        call: String,
        cx: &mut Context<Self>,
    ) -> Button {
        compact_button(Button::new(id).icon(Lucide::Eye), "View", cx)
            .on_click(cx.listener(move |this, _, _, cx| this.open_subagent(call.clone(), cx)))
    }

    /// The read-only view of `subagent` in `panel`: a header with Back, its title, type and
    /// status; its transcript; and a footer with the work panel and the read-only note in
    /// place of the message box.
    pub(super) fn subagent_panel(
        &self,
        panel: Div,
        state: &ChatState,
        subagent: SubagentView,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx.theme().mode);
        let (_, small, _) = self.chat_sizes(cx);
        // Worked out on every frame, as `subagent` is; the list lays out again only the
        // lines that changed, such as the working line's time.
        self.jobs
            .transcript
            .borrow_mut()
            .set_rows(subagent_lines(&subagent, &state.items));
        let SubagentView {
            title,
            agent_type,
            status,
            ..
        } = subagent;
        let back = if self.jobs.trail.len() == 1 {
            "Back to the conversation"
        } else {
            "Back to the subagent that started it"
        };
        let (word, word_colour) = match &status {
            SubagentStatus::Running { .. } => ("Working", p.secondary_foreground),
            SubagentStatus::Finished => ("Finished", p.secondary_foreground),
            SubagentStatus::Failed => ("Failed", p.error),
            SubagentStatus::Stopped => ("Stopped", p.secondary_foreground),
        };
        let header = h_flex()
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .p_2()
            .border_b_1()
            .border_color(p.border)
            .face(&ui_fonts(cx).interface)
            .child(
                Button::new("chat-subagent-back")
                    .icon(Lucide::ArrowLeft)
                    .ghost()
                    .small()
                    .label("Back")
                    .tooltip(back)
                    .accessibility_label(back)
                    .on_click(cx.listener(|this, _, _, cx| this.close_subagent(cx))),
            )
            .child(cut(title).font_semibold())
            .children(
                agent_type.map(|agent_type| fixed(agent_type).text_color(p.secondary_foreground)),
            )
            .child(div().flex_1())
            .child(fixed(word.to_owned()).text_color(word_colour));

        let lines = self.jobs.transcript.borrow().list.clone();
        let body = div().v_flex().flex_1().min_h_0().min_w_0().child(
            list(
                lines,
                cx.processor(|this, index: usize, _window, cx| this.subagent_line(index, cx)),
            )
            .flex_1()
            .min_h_0()
            .w_full(),
        );

        let footer = div()
            .v_flex()
            .flex_shrink_0()
            .min_w_0()
            .gap_2()
            .p_2()
            .border_t_1()
            .border_color(p.border)
            .children(self.job_panel(state, cx))
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .text_size(small)
                    .text_color(p.secondary_foreground)
                    .child(Icon::new(Lucide::Eye).xsmall())
                    .child("Read-only. Only Claude can message this subagent."),
            );
        panel
            .child(header)
            .child(body)
            .child(footer)
            .into_any_element()
    }

    /// The line `index` of the shown subagent's transcript, drawn when the list lays it
    /// out, with the transcript's padding around it. A line the state no longer has draws
    /// nothing.
    fn subagent_line(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let lines = self.jobs.transcript.borrow().rows();
        let (Some(state), Some(line)) = (self.state(), lines.get(index)) else {
            return div().into_any_element();
        };
        let p = palette(cx.theme().mode);
        let (_, small, _) = self.chat_sizes(cx);
        let dot_top = self.dot_top(0., cx);
        let text_row = |content: AnyElement, gutter| {
            timeline_row(
                ("chat-subagent-dot", index),
                DotState::Plain,
                gutter,
                dot_top,
                12.,
                content,
                p,
            )
            .into_any_element()
        };
        let label = |label: &'static str| div().text_size(small).font_semibold().child(label);
        let content = match line {
            SubagentLine::Prompt(prompt) => {
                let prompt: Vec<SharedString> = prompt
                    .lines()
                    .map(|line| SharedString::from(line.to_owned()))
                    .collect();
                div()
                    .v_flex()
                    .gap_1()
                    .min_w_0()
                    .pb_3()
                    .child(
                        div()
                            .text_size(small)
                            .font_semibold()
                            .text_color(p.secondary_foreground)
                            .child("Prompt from Claude"),
                    )
                    .child(self.plain_card("chat-subagent-prompt", &prompt, false, p, cx))
                    .into_any_element()
            }
            SubagentLine::Text { text, gutter } => text_row(
                self.chat_markdown(
                    ("chat-subagent-text", index),
                    view::display_markdown(text),
                    cx,
                )
                .into_any_element(),
                *gutter,
            ),
            SubagentLine::Thinking { text, gutter } => text_row(
                div()
                    .v_flex()
                    .min_w_0()
                    .text_size(small)
                    .text_color(p.secondary_foreground)
                    .child(label("Thinking"))
                    .child(div().min_w_0().child(text.clone()))
                    .into_any_element(),
                *gutter,
            ),
            SubagentLine::Tool {
                item,
                count,
                nested,
                gutter,
            } => match state.items.get(*item) {
                Some(item) => self.claude_row(&state, item, *count, nested, *gutter, cx),
                None => div().into_any_element(),
            },
            SubagentLine::Result { text, gutter } => text_row(
                div()
                    .v_flex()
                    .min_w_0()
                    .child(label("Result"))
                    .child(self.chat_markdown(
                        ("chat-subagent-text", index),
                        view::display_markdown(text),
                        cx,
                    ))
                    .into_any_element(),
                *gutter,
            ),
            SubagentLine::Working {
                doing,
                elapsed,
                gutter,
            } => marked_row(
                spark("chat-subagent-spark", p.foreground),
                SPARK,
                *gutter,
                dot_top,
                4.,
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .text_size(small)
                    .text_color(p.secondary_foreground)
                    .child(ShimmerText::new(doing.clone()).id("chat-subagent-working"))
                    .children(elapsed.clone().map(|elapsed| div().child(elapsed))),
                p,
            )
            .into_any_element(),
        };
        div()
            .w_full()
            .min_w_0()
            .px_3()
            .when(index == 0, |line| line.pt_3())
            .when(index + 1 == lines.len(), |line| line.pb_3())
            .line_height(px(self.chat_line_height(cx)))
            .child(content)
            .into_any_element()
    }

    /// Stops the job `job`, named `name` for a screen reader, since every row has one. An
    /// icon-only button, so the rows that hold it are not clickable.
    fn stop_button(&self, job: &str, name: &str, cx: &mut Context<Self>) -> Button {
        let job = job.to_owned();
        Button::new(SharedString::from(format!("chat-job-stop:{job}")))
            .icon(Lucide::Square)
            .ghost()
            .xsmall()
            .accessibility_label(format!("Stop {name}"))
            .tooltip("Stop")
            .on_click(cx.listener(move |this, _, _, _| this.send(Command::StopJob(job.clone()))))
    }
}

/// A workflow's phases with their finished agents, on one line under the workflow.
fn phases_row(phases: String, p: Palette) -> AnyElement {
    div()
        .h_flex()
        .min_w_0()
        .pl(px(INDENT))
        .text_color(p.secondary_foreground)
        .child(cut(phases))
        .into_any_element()
}

/// An agent of a workflow, under the workflow: its label, its agent type, what it does and
/// how long it has run. Claude Code gives it no task id, so it cannot be stopped on its own.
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
                .agent_type
                .clone()
                .map(|agent_type| fixed(agent_type).text_color(p.secondary_foreground)),
        )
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
