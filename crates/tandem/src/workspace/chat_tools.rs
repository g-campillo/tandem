//! Claude's side of the chat timeline: the gutter with each row's status dot and the
//! lines that join the rows, and how a tool call is drawn: its summary line, its code card
//! (a command, a diff, a written file or JSON, coloured by its grammar), its folded output
//! and the calls a subagent made under it.
use super::chat_timeline::{
    CodeText, DiffSign, DotState, FoldToggle, Gutter, ItemCache, ToolBody, ToolView, code_text,
    counted, diff_text, fold, fold_label, nested_gutter, split_runs, todo_mark, tool_view,
};
use super::chat_view::copy_button;
use super::code_view::syntax_runs;
use super::fonts::FaceStyle as _;
use super::*;
use crate::appearance::{Palette, RADIUS_CONTROL, interface_text, palette};
use crate::scrolling::side_scroll;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::highlighter::HighlightTheme;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use std::ops::Range;
use std::rc::Rc;
use tandem_claude::ChatState;
use tandem_core::chat::{ChatItem, ItemKind};

/// The width of the timeline's gutter.
const GUTTER: f32 = 16.;
/// The diameter of a status dot.
const DOT: f32 = 8.;
/// Lines shown before the fold: of code (a command, a diff, a written file or JSON), and
/// of output or an error.
const CODE_LINES: usize = 12;
const OUTPUT_LINES: usize = 8;

/// The shown task's tool calls ready to draw, by chat item id.
pub(super) type ToolCache = ItemCache<Rc<PreparedTool>>;

/// One line of a tool call's code card, with its syntax colours.
pub(super) struct CodeLine {
    sign: DiffSign,
    text: SharedString,
    runs: Vec<(Range<usize>, HighlightStyle)>,
}

/// A tool call worked out once for drawing, so it is not diffed and coloured again on
/// every frame. It is made again when its result arrives or the theme changes.
pub(super) struct PreparedTool {
    theme: Arc<HighlightTheme>,
    /// Whether the call had a result, and that result's error flag and length.
    result: Option<(bool, usize)>,
    view: ToolView,
    /// The body's code: the command, the diff, the written file or the JSON.
    code: Vec<CodeLine>,
    /// Plain lines under the code: a command's output, a search's hits or the error of a
    /// call that failed.
    output: Vec<SharedString>,
    /// What the code card's Copy button copies.
    copy: Option<String>,
}

/// The fingerprint of a call's result that `PreparedTool` is kept for.
fn result_key(kind: &ItemKind) -> Option<(bool, usize)> {
    match kind {
        ItemKind::Activity {
            result: Some(result),
            ..
        } => Some((result.is_error, result.output.len())),
        _ => None,
    }
}

/// Works out how to draw the tool call `kind` in the project at `root`; `None` for an item
/// that is not a tool call.
fn prepare(kind: &ItemKind, root: &str, theme: Arc<HighlightTheme>) -> Option<PreparedTool> {
    let ItemKind::Activity {
        kind: activity,
        label,
        tool,
        detail,
        result,
        ..
    } = kind
    else {
        return None;
    };
    let view = tool_view(
        *activity,
        label,
        tool.as_deref(),
        detail.as_ref(),
        result.as_ref(),
        root,
    );
    let same = |text: &str| (DiffSign::Same, text.to_owned());
    let (lines, grammar, copy): (Vec<(DiffSign, String)>, Option<&str>, Option<String>) =
        match &view.body {
            ToolBody::Command { command, .. } => (
                command.lines().map(same).collect(),
                Some("bash"),
                Some(command.clone()),
            ),
            ToolBody::Diff { lines, grammar } => (
                lines
                    .iter()
                    .map(|line| (line.sign, line.text.clone()))
                    .collect(),
                *grammar,
                Some(diff_text(lines)),
            ),
            ToolBody::File { text, grammar } => (
                text.lines().map(same).collect(),
                *grammar,
                Some(text.clone()),
            ),
            ToolBody::Json(json) => (
                json.lines().map(same).collect(),
                Some("json"),
                Some(json.clone()),
            ),
            ToolBody::None | ToolBody::Results(_) | ToolBody::Todos(_) => (Vec::new(), None, None),
        };
    let CodeText {
        text,
        lines: ranges,
    } = code_text(lines.iter().map(|(_, text)| text.as_str()));
    let runs = grammar.map_or_else(Vec::new, |grammar| syntax_runs(&text, grammar, &theme));
    let code = lines
        .iter()
        .zip(&ranges)
        .zip(split_runs(&runs, &ranges))
        .map(|(((sign, _), range), runs)| CodeLine {
            sign: *sign,
            // An empty line still takes a line's height.
            text: if range.is_empty() {
                " ".into()
            } else {
                text[range.clone()].to_owned().into()
            },
            runs,
        })
        .collect();
    let plain = |text: &str| -> Vec<SharedString> {
        text.lines()
            .map(|line| SharedString::from(line.replace('\t', "    ")))
            .collect()
    };
    let output = match (&view.body, &view.error) {
        (
            ToolBody::Command {
                output: Some(output),
                ..
            },
            _,
        ) => plain(output),
        (ToolBody::Results(hits), _) => hits
            .iter()
            .map(|hit| SharedString::from(hit.replace('\t', "    ")))
            .collect(),
        (_, Some(error)) => plain(error),
        _ => Vec::new(),
    };
    Some(PreparedTool {
        theme,
        result: result_key(kind),
        view,
        code,
        output,
        copy,
    })
}

/// A status dot; a working one pulses.
pub(super) fn dot(id: impl Into<ElementId>, state: DotState, p: Palette) -> AnyElement {
    let colour = match state {
        DotState::Working | DotState::Plain => p.foreground,
        DotState::Done => p.success,
        DotState::Failed => p.error,
        DotState::Stopped => p.secondary_foreground,
    };
    let dot = div().size(px(DOT)).rounded_full().bg(colour);
    if state == DotState::Working {
        dot.with_animation(
            id,
            Animation::new(Duration::from_millis(1200))
                .repeat_synced()
                .with_easing(pulsating_between(0.35, 1.)),
            |dot, opacity| dot.opacity(opacity),
        )
        .into_any_element()
    } else {
        dot.into_any_element()
    }
}

/// One of Claude's rows: the gutter, with the dot `dot_top` pixels down and the lines to
/// the rows before and after, then `content`, which keeps `gap_below` pixels under it so
/// the line to the next row runs through that space.
pub(super) fn timeline_row(
    id: impl Into<ElementId>,
    state: DotState,
    gutter: Gutter,
    dot_top: f32,
    gap_below: f32,
    content: impl IntoElement,
    p: Palette,
) -> Div {
    let id = id.into();
    let centre = GUTTER / 2.;
    let line = || {
        div()
            .absolute()
            .left(px(centre - 0.5))
            .w(px(1.))
            .bg(p.border)
    };
    div()
        .flex()
        .flex_row()
        .min_w_0()
        .gap_2()
        .child(
            div()
                .relative()
                .flex_none()
                .w(px(GUTTER))
                .when(gutter.line_above, |d| {
                    d.child(line().top_0().h(px(dot_top + DOT / 2.)))
                })
                .when(gutter.line_below, |d| {
                    d.child(line().top(px(dot_top + DOT / 2.)).bottom_0())
                })
                .child(
                    div()
                        .absolute()
                        .top(px(dot_top))
                        .left(px(centre - DOT / 2.))
                        .child(dot(id, state, p)),
                ),
        )
        .child(div().flex_1().min_w_0().pb(px(gap_below)).child(content))
}

/// The "Claude" header that starts a run of Claude's rows: the sparkles in the gutter,
/// the name beside them.
pub(super) fn claude_header(p: Palette, small: Pixels) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .pb_1()
        .text_color(p.secondary_foreground)
        .child(
            div()
                .flex_none()
                .w(px(GUTTER))
                .flex()
                .justify_center()
                .child(Icon::new(Lucide::Sparkles).xsmall()),
        )
        .child(div().text_size(small).font_semibold().child("Claude"))
}

impl Workspace {
    /// The tool call `item` of `state`'s task worked out for drawing, from the cache when
    /// it is current.
    fn prepared_tool(
        &self,
        state: &ChatState,
        item: &ChatItem,
        cx: &App,
    ) -> Option<Rc<PreparedTool>> {
        let theme = cx.theme().highlight_theme.clone();
        let result = result_key(&item.kind);
        let mut cache = self.chat.tools.borrow_mut();
        cache.show_task(state.task.as_ref().map(|task| task.id.as_str()));
        if let Some(hit) = cache
            .get(item.id)
            .filter(|hit| hit.result == result && Arc::ptr_eq(&hit.theme, &theme))
        {
            return Some(hit.clone());
        }
        let root = self
            .project
            .as_ref()
            .map(|project| project.root.to_string_lossy().into_owned())
            .unwrap_or_default();
        let prepared = Rc::new(prepare(&item.kind, &root, theme)?);
        cache.insert(item.id, prepared.clone(), &state.items);
        Some(prepared)
    }

    /// Opens or folds the lines, hits or subagent calls of the tool call `item_id`.
    fn toggle_tool(&mut self, item_id: i64, cx: &mut Context<Self>) {
        if !self.chat.expanded.remove(&item_id) {
            self.chat.expanded.insert(item_id);
        }
        cx.notify();
    }

    /// A tool call on the timeline: its summary line, then its card, its folded output or
    /// error, and for a subagent call the calls it made (`nested`, items of `state`) while
    /// the user has them open.
    pub(super) fn tool_content(
        &self,
        state: &ChatState,
        item: &ChatItem,
        nested: &[usize],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(tool) = self.prepared_tool(state, item, cx) else {
            return div().into_any_element();
        };
        let p = palette(cx.theme().mode);
        let id = item.id;
        let expanded = self.chat.expanded.contains(&id);
        let legacy = matches!(&item.kind, ItemKind::Activity { detail: None, .. });
        let disclosure = matches!(tool.view.body, ToolBody::Results(_)) || !nested.is_empty();
        // Search hits and subagent calls open with the summary line; the rest fold.
        let folded_output = !matches!(tool.view.body, ToolBody::Results(_));
        let (shown, toggle) = if folded_output {
            fold(
                &[tool.code.len(), tool.output.len()],
                &[CODE_LINES, OUTPUT_LINES],
                expanded,
            )
        } else {
            (vec![tool.code.len(), 0], None)
        };
        let column = div().v_flex().min_w_0().gap_1().child(self.tool_summary(
            &tool,
            legacy,
            disclosure.then_some(expanded),
            nested.len(),
            id,
            cx,
        ));
        let column = match &tool.view.body {
            ToolBody::Todos(todos) => column.child(self.todo_list(todos, p)),
            ToolBody::Results(_) if expanded => column.child(self.plain_card(
                ("chat-tool-hits", id as usize),
                &tool.output,
                tool.output.len(),
                false,
                p,
            )),
            ToolBody::Command { failed, .. } => {
                column.child(self.command_card(id, &tool, shown[0], shown[1], *failed, p))
            }
            _ => column
                .when(!tool.code.is_empty(), |d| {
                    d.child(self.code_card(
                        ("chat-tool-code", id as usize),
                        &tool.code[..shown[0]],
                        matches!(tool.view.body, ToolBody::Diff { .. }),
                        p,
                    ))
                })
                .when(folded_output && !tool.output.is_empty(), |d| {
                    d.child(self.plain_card(
                        ("chat-tool-error", id as usize),
                        &tool.output,
                        shown[1],
                        true,
                        p,
                    ))
                }),
        };
        column
            .children(toggle.map(|toggle| self.fold_toggle(id, toggle, cx)))
            .when(expanded && !nested.is_empty(), |d| {
                d.child(div().v_flex().min_w_0().pt_1().children(
                    nested.iter().enumerate().filter_map(|(at, index)| {
                        let child = state.items.get(*index)?;
                        Some(self.claude_row(
                            state,
                            child,
                            &[],
                            nested_gutter(at, nested.len()),
                            cx,
                        ))
                    }),
                ))
            })
            .into_any_element()
    }

    /// The line at the top of a tool call. With `disclosure` (whether it is open) a click
    /// on it opens or folds the call's hits or subagent calls; `nested` subagent calls are
    /// counted after it.
    fn tool_summary(
        &self,
        tool: &PreparedTool,
        legacy: bool,
        disclosure: Option<bool>,
        nested: usize,
        item_id: i64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx.theme().mode);
        let code = &self.look.fonts.chat_code;
        let summary = &tool.view.summary;
        let line = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_x(px(6.))
            .min_w_0()
            .child(
                div()
                    .min_w_0()
                    .when(!legacy, |d| d.font_semibold())
                    .when(legacy, |d| d.text_color(p.secondary_foreground))
                    .child(summary.title.clone()),
            )
            .when_some(summary.subject.clone(), |d, subject| {
                d.child(div().min_w_0().face(code).child(subject))
            })
            .when_some(summary.counts, |d, (added, removed)| {
                // A side with no lines stays grey.
                let tint = |count: usize, colour| {
                    if count > 0 {
                        colour
                    } else {
                        p.secondary_foreground
                    }
                };
                d.child(
                    div()
                        .flex()
                        .flex_row()
                        .gap_1()
                        .face(code)
                        .child(
                            div()
                                .text_color(tint(added, p.success))
                                .child(format!("+{added}")),
                        )
                        .child(
                            div()
                                .text_color(tint(removed, p.error))
                                .child(format!("−{removed}")),
                        ),
                )
            })
            .when_some(summary.note.clone(), |d, note| {
                d.child(
                    div()
                        .min_w_0()
                        .text_color(p.secondary_foreground)
                        .child(note),
                )
            })
            .when(nested > 0, |d| {
                d.child(
                    div()
                        .text_color(p.secondary_foreground)
                        .child(counted(nested, "tool call")),
                )
            })
            .when_some(disclosure, |d, open| {
                d.child(
                    Icon::new(if open {
                        Lucide::ChevronDown
                    } else {
                        Lucide::ChevronRight
                    })
                    .xsmall()
                    .text_color(p.secondary_foreground),
                )
            });
        let row = div()
            .flex()
            .flex_row()
            .items_start()
            .gap_1()
            .min_w_0()
            .child(line.flex_1())
            .when_some(tool.copy.clone(), |d, text| {
                d.child(copy_button(("chat-tool-copy", item_id as usize), text).xsmall())
            });
        match disclosure {
            Some(open) => row
                .id(("chat-tool-summary", item_id as usize))
                .cursor_pointer()
                .rounded(px(4.))
                .hover(|style| style.bg(p.hover()))
                .role(Role::Button)
                .aria_label(if open { "Hide details" } else { "Show details" })
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_tool(item_id, cx)))
                .into_any_element(),
            None => row.into_any_element(),
        }
    }

    /// A box of code lines in the chat code font, scrolling sideways when wide. In a diff,
    /// removed lines are tinted red and added ones green, each after its sign.
    fn code_card(
        &self,
        id: impl Into<ElementId>,
        lines: &[CodeLine],
        diff: bool,
        p: Palette,
    ) -> AnyElement {
        let code = &self.look.fonts.chat_code;
        let rows = lines.iter().map(|line| {
            let (background, sign, colour) = match line.sign {
                DiffSign::Removed => (Some(p.error_surface), "-", p.error),
                DiffSign::Added => (Some(p.success_surface), "+", p.success),
                DiffSign::Gap => (None, "⋯", p.secondary_foreground),
                DiffSign::Same => (None, " ", p.secondary_foreground),
            };
            div()
                .flex()
                .flex_row()
                .min_w_full()
                .px_2()
                .when_some(background, |d, background| d.bg(background))
                .when(diff, |d| {
                    d.child(
                        div()
                            .flex_none()
                            .w(px(code.size))
                            .text_color(colour)
                            .child(sign),
                    )
                })
                .child(StyledText::new(line.text.clone()).with_highlights(line.runs.clone()))
        });
        self.card_frame(id, p)
            .child(
                div()
                    .v_flex()
                    .flex_none()
                    .w_auto()
                    .min_w_full()
                    .py_1()
                    .whitespace_nowrap()
                    .children(rows),
            )
            .into_any_element()
    }

    /// The first `shown` of `lines` as plain text in the chat code font; tinted red for
    /// an error.
    fn plain_card(
        &self,
        id: impl Into<ElementId>,
        lines: &[SharedString],
        shown: usize,
        error: bool,
        p: Palette,
    ) -> AnyElement {
        let frame = self.card_frame(id, p).when(error, |d| {
            d.bg(p.error_surface)
                .border_color(p.error.alpha(0.4))
                .text_color(p.error)
        });
        frame
            .child(
                div()
                    .v_flex()
                    .flex_none()
                    .w_auto()
                    .min_w_full()
                    .px_2()
                    .py_1()
                    .whitespace_nowrap()
                    .children(lines[..shown.min(lines.len())].iter().cloned()),
            )
            .into_any_element()
    }

    /// A Bash call's card: the first `command_lines` lines of the command after a `$`,
    /// then the first `output_lines` lines of its output, tinted red when it `failed`.
    fn command_card(
        &self,
        item_id: i64,
        tool: &PreparedTool,
        command_lines: usize,
        output_lines: usize,
        failed: bool,
        p: Palette,
    ) -> AnyElement {
        let code = &self.look.fonts.chat_code;
        let commands = tool.code[..command_lines]
            .iter()
            .enumerate()
            .map(|(at, line)| {
                div()
                    .flex()
                    .flex_row()
                    .min_w_full()
                    .px_2()
                    .child(
                        div()
                            .flex_none()
                            .w(px(code.size * 1.2))
                            .text_color(p.secondary_foreground)
                            .child(if at == 0 { "$" } else { " " }),
                    )
                    .child(StyledText::new(line.text.clone()).with_highlights(line.runs.clone()))
            });
        let output = (output_lines > 0).then(|| {
            div()
                .v_flex()
                .min_w_full()
                .px_2()
                .py_1()
                .border_t_1()
                .border_color(p.border)
                .text_color(if failed {
                    p.error
                } else {
                    p.secondary_foreground
                })
                .when(failed, |d| d.bg(p.error_surface))
                .children(tool.output[..output_lines].iter().cloned())
        });
        self.card_frame(("chat-tool-command", item_id as usize), p)
            .when(failed, |d| d.border_color(p.error.alpha(0.4)))
            .child(
                div()
                    .v_flex()
                    .flex_none()
                    .w_auto()
                    .min_w_full()
                    .whitespace_nowrap()
                    .child(div().v_flex().min_w_full().py_1().children(commands))
                    .children(output),
            )
            .into_any_element()
    }

    /// The box around a tool call's code or output: the chat code font on the content
    /// colour, scrolling sideways.
    fn card_frame(&self, id: impl Into<ElementId>, p: Palette) -> crate::scrolling::SideScroll {
        let code = &self.look.fonts.chat_code;
        side_scroll(id)
            .min_w_0()
            .bg(p.content)
            .border_1()
            .border_color(p.border)
            .rounded(px(RADIUS_CONTROL))
            .face(code)
            .line_height(px(code.line_height()))
            .text_color(p.foreground)
    }

    /// The button under folded lines that shows the rest, or folds them again.
    fn fold_toggle(&self, item_id: i64, toggle: FoldToggle, cx: &mut Context<Self>) -> AnyElement {
        let label = fold_label(toggle);
        let p = palette(cx.theme().mode);
        div()
            .flex()
            .flex_row()
            .child(
                Button::new(("chat-tool-fold", item_id as usize))
                    .ghost()
                    .xsmall()
                    .accessibility_label(label.clone())
                    .text_color(p.secondary_foreground)
                    .icon(match toggle {
                        FoldToggle::More(_) => Lucide::ChevronDown,
                        FoldToggle::Less => Lucide::ChevronUp,
                    })
                    .child(interface_text(-1., cx).child(label))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_tool(item_id, cx))),
            )
            .into_any_element()
    }

    /// Claude's todo list: a box per item, done items struck through and the one in
    /// progress in bold.
    fn todo_list(&self, todos: &[tandem_core::chat::TodoItem], p: Palette) -> AnyElement {
        div()
            .v_flex()
            .min_w_0()
            .children(todos.iter().map(|todo| {
                let done = todo.status == "completed";
                div()
                    .flex()
                    .flex_row()
                    .gap_2()
                    .min_w_0()
                    .child(div().flex_none().child(todo_mark(&todo.status)))
                    .child(
                        div()
                            .min_w_0()
                            .when(done, |d| {
                                d.line_through().text_color(p.secondary_foreground)
                            })
                            .when(todo.status == "in_progress", |d| d.font_semibold())
                            .child(todo.content.clone()),
                    )
            }))
            .into_any_element()
    }
}
