//! Claude's side of the chat timeline: the gutter with each row's status dot and the
//! lines that join the rows, and how a tool call is drawn: its summary line, its code card
//! (a command, a diff, a written file or JSON, coloured by its grammar), its output and the
//! calls a subagent made under it. A card longer than a few lines scrolls inside itself.
use super::chat_timeline::{
    BLOCK_PAD_X, BLOCK_PAD_Y, CodeText, CopyKey, DiffSign, DotMark, DotState, Gutter, ItemCache,
    Merged, ToolBody, ToolView, block_max_height, code_text, counted, diff_text, dot_mark,
    nested_gutter, repeat_label, split_runs, todo_mark, tool_view,
};
use super::chat_view::CopiedSide;
use super::code_view::syntax_runs;
use super::conversation::ConversationView;
use super::fonts::FaceStyle as _;
use super::tool_icons::{ToolIcon, call_icon};
use super::*;
use crate::appearance::{Palette, RADIUS_CONTROL, RADIUS_SMALL, palette, ui_fonts};
use crate::pressable::pressable;
use crate::scrolling::{ScrollBlock, scroll_block};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::Size as ControlSize;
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
/// The size of the check and the cross that show how a tool call ended.
const MARK: f32 = 12.;
/// The size of Claude's spark, the mark of a row where Claude works.
pub(super) const SPARK: f32 = 12.;
/// How long the spark takes to turn once.
const SPARK_TURN: Duration = Duration::from_millis(1600);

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
    /// The icon at the start of its summary line.
    icon: ToolIcon,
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
        icon: call_icon(tool.as_deref(), *activity),
        result: result_key(kind),
        view,
        code,
        output,
        copy,
    })
}

/// The size of the square that `mark` takes up in a row's gutter.
fn mark_size(mark: DotMark) -> f32 {
    match mark {
        DotMark::Check | DotMark::Cross => MARK,
        DotMark::Filled | DotMark::Ring | DotMark::Square => DOT,
    }
}

/// A row's status mark, which shows its state by shape as well as colour: a dot, a ring
/// that pulses while it works, a check, a cross or a square. A mark that says more than
/// the row's content has an accessible name.
pub(super) fn dot(id: impl Into<ElementId>, state: DotState, p: Palette) -> AnyElement {
    let colour = match state {
        DotState::Working | DotState::Plain => p.foreground,
        DotState::Done => p.success,
        DotState::Failed => p.error,
        DotState::Stopped | DotState::Notice => p.secondary_foreground,
    };
    let (mark, name) = dot_mark(state);
    let glyph = match mark {
        DotMark::Filled => div()
            .size(px(DOT))
            .rounded_full()
            .bg(colour)
            .into_any_element(),
        DotMark::Ring => div()
            .size(px(DOT))
            .rounded_full()
            .border_2()
            .border_color(colour)
            .with_animation(
                "pulse",
                Animation::new(Duration::from_millis(1200))
                    .repeat_synced()
                    .with_easing(pulsating_between(0.35, 1.)),
                |ring, opacity| ring.opacity(opacity),
            )
            .into_any_element(),
        DotMark::Check => Icon::new(Lucide::Check)
            .with_size(px(MARK))
            .text_color(colour)
            .into_any_element(),
        DotMark::Cross => Icon::new(Lucide::X)
            .with_size(px(MARK))
            .text_color(colour)
            .into_any_element(),
        DotMark::Square => div()
            .size(px(DOT - 1.))
            .rounded(px(1.))
            .bg(colour)
            .into_any_element(),
    };
    let size = px(mark_size(mark));
    div()
        .id(id)
        .size(size)
        .flex()
        .items_center()
        .justify_center()
        .when_some(name, |slot, name| slot.role(Role::Image).aria_label(name))
        .child(glyph)
        .into_any_element()
}

/// Claude's spark, turning while Claude works. Like every GPUI animation it stands still
/// when the system asks for reduced motion.
pub(super) fn spark(id: impl Into<ElementId>, colour: Hsla) -> AnyElement {
    Icon::new(Lucide::Asterisk)
        .xsmall()
        .text_color(colour)
        .with_animation(
            id,
            Animation::new(SPARK_TURN).repeat_synced(),
            |icon, turn| icon.transform(Transformation::rotate(percentage(turn))),
        )
        .into_any_element()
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
    marked_row(
        dot(id, state, p),
        mark_size(dot_mark(state).0),
        gutter,
        dot_top,
        gap_below,
        content,
        p,
    )
}

/// One of Claude's rows with `mark` (`size` pixels square) where the dot would be, centred
/// on the dot's centre, so the lines to the rows before and after still meet it.
pub(super) fn marked_row(
    mark: AnyElement,
    size: f32,
    gutter: Gutter,
    dot_top: f32,
    gap_below: f32,
    content: impl IntoElement,
    p: Palette,
) -> Div {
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
                        .top(px(dot_top + (DOT - size) / 2.))
                        .left(px(centre - size / 2.))
                        .child(mark),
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

impl ConversationView {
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
        let mut cache = self.tools.borrow_mut();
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
            .map(|project| project.to_string_lossy().into_owned())
            .unwrap_or_default();
        let prepared = Rc::new(prepare(&item.kind, &root, theme)?);
        cache.insert(item.id, prepared.clone());
        Some(prepared)
    }

    /// Opens or folds the search hits or subagent calls of the tool call `item_id`.
    fn toggle_tool(&mut self, item_id: i64, cx: &mut Context<Self>) {
        if !self.expanded.remove(&item_id) {
            self.expanded.insert(item_id);
        }
        cx.notify();
    }

    /// A tool call on the timeline: its summary line, then its card, its output or error,
    /// and for a subagent call the calls it made (`nested`, runs of items of `state`) while
    /// the user has them open. `count` same calls in a row show as this one.
    pub(super) fn tool_content(
        &self,
        state: &ChatState,
        item: &ChatItem,
        count: usize,
        nested: &[Merged],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(tool) = self.prepared_tool(state, item, cx) else {
            return div().into_any_element();
        };
        let p = palette(cx.theme().mode);
        let id = item.id;
        let expanded = self.expanded.contains(&id);
        // Search hits and subagent calls open with the summary line; the rest show and
        // scroll in their cards.
        let hits = matches!(tool.view.body, ToolBody::Results(_));
        let disclosure = hits || !nested.is_empty();
        let summary = self.tool_summary(
            &tool,
            item,
            disclosure.then_some(expanded),
            nested.iter().map(|run| run.count).sum(),
            count,
            cx,
        );
        // A subagent's View button sits beside its summary line, never inside the line,
        // which a click opens or folds.
        let summary = match tandem_claude::view::viewable_subagent(item) {
            Some(call) => div()
                .flex()
                .flex_row()
                .items_start()
                .gap_1()
                .min_w_0()
                .child(div().flex_1().min_w_0().child(summary))
                .child(self.view_subagent_button(
                    ("chat-agent-view", id as usize),
                    call.to_owned(),
                    cx,
                ))
                .into_any_element(),
            None => summary,
        };
        let column = div().v_flex().min_w_0().gap_1().child(summary);
        let column = match &tool.view.body {
            ToolBody::Todos(todos) => column.child(self.todo_list(todos, p)),
            ToolBody::Results(_) if expanded => column.child(self.plain_card(
                ("chat-tool-hits", id as usize),
                &tool.output,
                false,
                p,
                cx,
            )),
            ToolBody::Command { failed, .. } => {
                column.child(self.command_card(id, &tool, *failed, p, cx))
            }
            _ => column
                .when(!tool.code.is_empty(), |d| {
                    d.child(self.code_card(
                        ("chat-tool-code", id as usize),
                        &tool.code,
                        matches!(tool.view.body, ToolBody::Diff { .. }),
                        p,
                        cx,
                    ))
                })
                .when(!hits && !tool.output.is_empty(), |d| {
                    d.child(self.plain_card(
                        ("chat-tool-error", id as usize),
                        &tool.output,
                        true,
                        p,
                        cx,
                    ))
                }),
        };
        column
            .when(expanded && !nested.is_empty(), |d| {
                d.child(div().v_flex().min_w_0().pt_1().children(
                    nested.iter().enumerate().filter_map(|(at, run)| {
                        let child = state.items.get(run.item)?;
                        Some(self.claude_row(
                            state,
                            child,
                            run.count,
                            &[],
                            nested_gutter(at, nested.len()),
                            cx,
                        ))
                    }),
                ))
            })
            .into_any_element()
    }

    /// The line at the top of a tool call. With `disclosure` (whether it is open) a click,
    /// Enter or Space on its icon and text opens or folds the call's hits or subagent calls;
    /// `nested` subagent calls are counted after it, and `repeats` same calls in a row show
    /// as `× N`.
    fn tool_summary(
        &self,
        tool: &PreparedTool,
        item: &ChatItem,
        disclosure: Option<bool>,
        nested: usize,
        repeats: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let legacy = matches!(&item.kind, ItemKind::Activity { detail: None, .. });
        let item_id = item.id;
        let p = palette(cx.theme().mode);
        let code = &ui_fonts(cx).chat_code;
        let summary = &tool.view.summary;
        // The tool's icon, as large as the chat text and centred on the summary's first line,
        // in the title's colour.
        let chat = &ui_fonts(cx).chat;
        let icon = div()
            .flex_none()
            .h(px(chat.line_height()))
            .mr(px(2.))
            .flex()
            .items_center()
            .child(
                Icon::new(tool.icon)
                    .with_size(px(chat.size))
                    .when(legacy, |icon| icon.text_color(p.secondary_foreground)),
            );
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
            .when(repeats > 1, |d| {
                d.child(
                    div()
                        .text_color(p.secondary_foreground)
                        .child(repeat_label(repeats)),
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
        let summary = div()
            .id(("chat-tool-summary", item_id as usize))
            .flex_1()
            .flex()
            .flex_row()
            .items_start()
            .gap_1()
            .min_w_0()
            .child(icon)
            .child(line.flex_1());
        let summary = match disclosure {
            Some(open) => {
                let view = cx.entity().downgrade();
                pressable(
                    summary
                        .rounded(px(RADIUS_SMALL))
                        .hover(|style| style.bg(p.hover()))
                        .aria_expanded(open),
                    format!("chat-tool-summary-{item_id}"),
                    if open { "Hide details" } else { "Show details" },
                    move |_, cx| {
                        let _ = view.update(cx, |this, cx| this.toggle_tool(item_id, cx));
                    },
                )
                .into_any_element()
            }
            None => summary.into_any_element(),
        };
        // The copy button sits beside the part that opens the details, never inside it.
        div()
            .flex()
            .flex_row()
            .items_start()
            .gap_1()
            .min_w_0()
            .child(summary)
            .when_some(tool.copy.clone(), |d, text| {
                d.child(self.copy_button(
                    ("chat-tool-copy", item_id as usize),
                    CopyKey::Tool(item_id),
                    text,
                    ControlSize::XSmall,
                    CopiedSide::Left,
                    cx,
                ))
            })
            .into_any_element()
    }

    /// A box of code lines in the chat code font. In a diff, removed lines are tinted red
    /// and added ones green, each after its sign.
    fn code_card(
        &self,
        id: impl Into<ElementId>,
        lines: &[CodeLine],
        diff: bool,
        p: Palette,
        cx: &App,
    ) -> AnyElement {
        let code = &ui_fonts(cx).chat_code;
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
                .px(px(BLOCK_PAD_X))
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
        self.card_frame(id, p, cx)
            .child(
                div()
                    .v_flex()
                    .min_w_full()
                    .py(px(BLOCK_PAD_Y))
                    .whitespace_nowrap()
                    .children(rows),
            )
            .into_any_element()
    }

    /// `lines` as plain text in the chat code font; tinted red for an error.
    pub(super) fn plain_card(
        &self,
        id: impl Into<ElementId>,
        lines: &[SharedString],
        error: bool,
        p: Palette,
        cx: &App,
    ) -> AnyElement {
        let frame = self.card_frame(id, p, cx).when(error, |d| {
            d.bg(p.error_surface)
                .border_color(p.error.alpha(0.4))
                .text_color(p.error)
        });
        frame
            .child(
                div()
                    .v_flex()
                    .min_w_full()
                    .px(px(BLOCK_PAD_X))
                    .py(px(BLOCK_PAD_Y))
                    .whitespace_nowrap()
                    .children(lines.iter().cloned()),
            )
            .into_any_element()
    }

    /// A Bash call's card: the command after a `$`, then its output, tinted red when it
    /// `failed`.
    fn command_card(
        &self,
        item_id: i64,
        tool: &PreparedTool,
        failed: bool,
        p: Palette,
        cx: &App,
    ) -> AnyElement {
        let code = &ui_fonts(cx).chat_code;
        let commands = tool.code.iter().enumerate().map(|(at, line)| {
            div()
                .flex()
                .flex_row()
                .min_w_full()
                .px(px(BLOCK_PAD_X))
                .child(
                    div()
                        .flex_none()
                        .w(px(code.size * 1.2))
                        .text_color(p.secondary_foreground)
                        .child(if at == 0 { "$" } else { " " }),
                )
                .child(StyledText::new(line.text.clone()).with_highlights(line.runs.clone()))
        });
        let output = (!tool.output.is_empty()).then(|| {
            div()
                .v_flex()
                .min_w_full()
                .px(px(BLOCK_PAD_X))
                .py(px(BLOCK_PAD_Y))
                .border_t_1()
                .border_color(p.border)
                .text_color(if failed {
                    p.error
                } else {
                    p.secondary_foreground
                })
                .children(tool.output.iter().cloned())
        });
        // A failed command is tinted red, with or without output. The tint is the box's, so
        // the strips kept for the scroll bars beside and under the output share it. Above
        // the red output the command keeps the content colour; alone, it shows on the tint.
        let tinted = failed;
        let command_on_content = tinted && output.is_some();
        self.card_frame(("chat-tool-command", item_id as usize), p, cx)
            .when(failed, |d| d.border_color(p.error.alpha(0.4)))
            .when(tinted, |d| d.bg(p.error_surface))
            .child(
                div()
                    .v_flex()
                    .min_w_full()
                    .whitespace_nowrap()
                    .child(
                        div()
                            .v_flex()
                            .min_w_full()
                            .py(px(BLOCK_PAD_Y))
                            .when(command_on_content, |d| d.bg(p.content))
                            .children(commands),
                    )
                    .children(output),
            )
            .into_any_element()
    }

    /// The box around a tool call's code or output: the chat code font on the content
    /// colour, scrolling inside itself past `BLOCK_LINES` lines or the box's width.
    fn card_frame(&self, id: impl Into<ElementId>, p: Palette, cx: &App) -> ScrollBlock {
        let code = &ui_fonts(cx).chat_code;
        scroll_block(id, px(block_max_height(code.line_height())))
            .min_w_0()
            .bg(p.content)
            .border_1()
            .border_color(p.border)
            .rounded(px(RADIUS_CONTROL))
            .face(code)
            .line_height(px(code.line_height()))
            .text_color(p.foreground)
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
