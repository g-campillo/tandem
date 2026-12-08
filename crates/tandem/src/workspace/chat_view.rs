//! The chat panel beside the editor: header, the Chat and Step tabs while the task has a
//! build card, connection notice, the transcript or the card, and composer.
use super::chat_layout::{
    FooterFit, FooterParts, GROUPS_GAP, PickerText, PickerWidths, footer_fit, picker_texts,
    wheel_offset,
};
use super::chat_logic::{
    ChatTab, check_title, finding_label, listed_parts, task_menu_label, task_menu_name,
};
use super::chat_timeline::{
    BLOCK_PAD_X, BLOCK_PAD_Y, CopyKey, DotState, Gutter, Merged, Row, block_max_height, dot_state,
    fence_label, in_running_turn, timeline,
};
use super::chat_tools::{SPARK, claude_header, marked_row, spark, timeline_row};
use super::chrome_logic::tooltip;
use super::commands::shortcut;
use super::composer_attach::attachment_chip;
use super::conversation::{ConversationRequest, ConversationView};
use super::fonts::{Face, FaceStyle as _};
use super::panels::code_note;
use super::tool_icons::tool_icon;
use super::*;
use crate::appearance::{
    Palette, RADIUS_CARD, RADIUS_CONTROL, RADIUS_SMALL, TextRole, compact_button, interface_text,
    navigation_button, palette, panel_error, panel_metadata, panel_warning, path_button, role_size,
    row_height, solid_section, truncating_button, ui_fonts,
};
use crate::conversations::conversations;
use crate::scrolling::{overflow, overflow_bars, overflow_watch, vertical_scroll};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::base::text::CodeBlock;
use gpui_kit::component::Size as ControlSize;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Textarea;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::shimmer::ShimmerText;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::component::*;
use gpui_kit::list;
use gpui_kit::prelude::FluentBuilder;
use std::cell::Cell;
use std::rc::Rc;
use tandem_claude::queue::SendAction;
use tandem_claude::view::{
    self, BlockKind, BuildCard, ChangeRow, ChangesCard, ComposerButtons, ConnectionNotice,
    DoneCard, NoticeTone, StepBlock, StepCard, StopButton, WorkingRow,
};
use tandem_claude::{ChatState, TakeoverRequest};
use tandem_core::chat::{
    Builder, ChangeKind, ChatItem, CheckResult, DEFAULT_MODEL, Decision, Finding, Guidance,
    HelpLevel, ItemKind, Plan, StepKind,
};

const NO_PROJECT: &str = "Open a folder to start a conversation with Claude.";
const IGNORED_NOT_TRACKED: &str = "Files in ignored folders (like target/ or node_modules/) aren't tracked, so Undo can't restore them.";
const WHO_BUILDS: &str = "Claude builds: Claude edits the project’s files directly. I build: you write the code with Claude’s guidance.";

/// A menu item handler that sends `command` to the companion.
fn on_command(
    weak: &WeakEntity<ConversationView>,
    command: Command,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let weak = weak.clone();
    move |_, _, cx| {
        let _ = weak.update(cx, |view, _| view.send(command.clone()));
    }
}

/// A menu item handler that calls `action` on the conversation view.
fn on_view(
    weak: &WeakEntity<ConversationView>,
    action: impl Fn(&mut ConversationView, &mut Window, &mut Context<ConversationView>) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let weak = weak.clone();
    move |_, window, cx| {
        let _ = weak.update(cx, |view, cx| action(view, window, cx));
    }
}

/// Keep (`keep`) or Undo of `path` in `change_set`, or of every undecided file there when
/// `path` is `None`.
fn decide(keep: bool, change_set: &str, path: Option<String>) -> Command {
    let change_set = change_set.to_owned();
    if keep {
        Command::Keep { change_set, path }
    } else {
        Command::Undo { change_set, path }
    }
}

/// The side of a Copy button that its "Copied" label floats on: away from the edge the
/// button sits at, so the label stays on the card.
#[derive(Clone, Copy)]
pub(super) enum CopiedSide {
    Left,
    Right,
}

/// An icon button of `size` that puts `text` on the clipboard and then calls `copied`.
/// While `confirmed` it shows a check mark, with a small "Copied" label on its `side`.
pub(super) fn copy_control(
    id: impl Into<ElementId>,
    text: String,
    confirmed: bool,
    size: ControlSize,
    side: CopiedSide,
    copied: impl Fn(&mut App) + 'static,
    cx: &App,
) -> Div {
    let p = palette(cx.theme().mode);
    let button = Button::new(id)
        .ghost()
        .with_size(size)
        .accessibility_label(if confirmed { "Copied" } else { "Copy" })
        .tooltip("Copy")
        .on_click(move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
            copied(cx);
        });
    let button = if confirmed {
        button.icon(Icon::new(IconName::Check).text_color(p.success))
    } else {
        button.icon(IconName::Copy)
    };
    div()
        .relative()
        .flex_none()
        .child(button)
        .when(confirmed, |d| d.child(copied_label(side, p, cx)))
}

/// "Copied", floating on the `side` of a Copy button after a click: a small card in the
/// interface font, like a tooltip.
fn copied_label(side: CopiedSide, p: Palette, cx: &App) -> Div {
    let label = div().absolute().top_0().bottom_0();
    match side {
        CopiedSide::Left => label.right_full().mr_1(),
        CopiedSide::Right => label.left_full().ml_1(),
    }
    .flex()
    .items_center()
    .child(
        interface_text(TextRole::Small, cx)
            .px_2()
            .py(px(2.))
            .rounded(px(RADIUS_CONTROL))
            .border_1()
            .border_color(p.glass_border)
            .bg(p.surface)
            .shadow(vec![BoxShadow {
                color: p.glass_shadow,
                offset: point(px(0.), px(2.)),
                blur_radius: px(8.),
                spread_radius: px(0.),
                inset: false,
            }])
            .text_color(p.foreground)
            .whitespace_nowrap()
            .child("Copied"),
    )
}

/// The text of an optional guidance field, when it has any.
fn filled(text: &Option<String>) -> Option<String> {
    text.clone().filter(|text| !text.trim().is_empty())
}

/// A button labelled `label` whose menu sets the help level for `language`. Disabled, it
/// shows the label without a menu.
pub(super) fn help_level_menu(
    id: impl Into<ElementId>,
    label: String,
    language: String,
    level: HelpLevel,
    enabled: bool,
    weak: &WeakEntity<ConversationView>,
    cx: &App,
) -> AnyElement {
    let button = compact_button(Button::new(id), label, cx)
        .ghost()
        .accessibility_label(format!("Help level for {language}: {}", level.label()));
    if !enabled {
        return button.disabled(true).into_any_element();
    }
    let weak = weak.clone();
    button
        .dropdown_menu(move |menu, _, _| {
            HelpLevel::ALL.iter().fold(menu, |menu, choice| {
                menu.item(
                    PopupMenuItem::new(choice.label())
                        .checked(*choice == level)
                        .on_click(on_command(
                            &weak,
                            Command::SetHelpLevel {
                                language: language.clone(),
                                level: *choice,
                            },
                        )),
                )
            })
        })
        .into_any_element()
}

/// The button of the chat's `tab`, selected while `shown` is that tab.
fn tab_button(
    id: &'static str,
    label: String,
    icon: Lucide,
    tab: ChatTab,
    shown: ChatTab,
    cx: &mut Context<ConversationView>,
) -> Button {
    navigation_button(
        compact_button(Button::new(id), label, cx).icon(icon),
        tab == shown,
        cx,
    )
    .on_click(cx.listener(move |this, _, _, cx| this.show_chat_tab(tab, cx)))
}

/// "You" above the user's message, in the chat's small print.
fn speaker(name: &'static str, p: Palette, small: Pixels) -> Div {
    div()
        .text_size(small)
        .font_semibold()
        .text_color(p.secondary_foreground)
        .child(name)
}

/// The padding of a chat card (12 px) and its border: how far below a card's top its
/// first line starts.
const CARD_TEXT_TOP: f32 = 13.;

impl ConversationView {
    /// A Copy button of `size` for `text`, which is the button `key`; after a click it shows
    /// a check mark, with "Copied" on its `side`, for a moment.
    pub(super) fn copy_button(
        &self,
        id: impl Into<ElementId>,
        key: CopyKey,
        text: String,
        size: ControlSize,
        side: CopiedSide,
        cx: &Context<Self>,
    ) -> Div {
        let confirmed = self.copied.shows(&key);
        let weak = cx.entity().downgrade();
        copy_control(
            id,
            text,
            confirmed,
            size,
            side,
            move |cx| {
                let _ = weak.update(cx, |view, cx| view.show_copied(key.clone(), cx));
            },
            cx,
        )
    }

    /// Markdown in the chat, in the chat's text and code fonts. A fenced code block looks
    /// like a tool call's code card, scrolls inside itself when long or wide, and has its
    /// language and a Copy button in its top-right corner.
    pub(super) fn chat_markdown(
        &self,
        id: impl Into<ElementId>,
        text: impl Into<SharedString>,
        cx: &Context<Self>,
    ) -> TextView {
        let id = id.into();
        let fonts = ui_fonts(cx);
        let (chat, code) = (&fonts.chat, &fonts.chat_code);
        let p = palette(cx.theme().mode);
        let code_font = || {
            StyleRefinement::default()
                .font_family(code.family.clone())
                .font_features(code.features.clone())
                .text_size(px(code.size))
        };
        let mut block = code_font()
            .line_height(px(code.line_height()))
            .text_color(p.foreground)
            .bg(p.content)
            .border_1()
            .border_color(p.border)
            .rounded(px(RADIUS_CONTROL))
            .px(px(BLOCK_PAD_X))
            .py(px(BLOCK_PAD_Y))
            .max_h(px(block_max_height(code.line_height())))
            // In a row the code keeps the width of its longest line, which scrolls sideways
            // rather than wrapping.
            .flex()
            .flex_row()
            .items_start()
            .whitespace_nowrap();
        // A scrolling block is the toolkit's: it passes the wheel on to the transcript
        // once the block cannot scroll further.
        block.overflow.x = Some(Overflow::Scroll);
        block.overflow.y = Some(Overflow::Scroll);
        let mut style = TextViewStyle::default().code_block(block);
        // The editor's highlight theme, so code has the editor's colours.
        style.highlight_theme = cx.theme().highlight_theme.clone();
        let actions = self.code_block_actions(&id, cx);
        TextView::markdown(id, text)
            .style(style)
            .code_block_actions(actions)
            .inline_code_style(code_font())
            .font_family(chat.family.clone())
            .font_features(chat.features.clone())
            .text_size(px(chat.size))
            .selectable(true)
    }

    /// What sits in the top-right corner of each fenced code block of the Markdown view
    /// `view`: the fence's language, the block's Copy button, and its scroll bars.
    fn code_block_actions(
        &self,
        view: &ElementId,
        cx: &Context<Self>,
    ) -> impl Fn(&CodeBlock, &mut Window, &mut App) -> Div + Send + Sync + 'static {
        let view = view.to_string();
        // The block of this view whose Copy button shows that it copied, by its offset.
        let confirmed = match self.copied.shown() {
            Some(CopyKey::Block {
                view: shown,
                offset,
            }) if *shown == view => Some(*offset),
            _ => None,
        };
        let weak = cx.entity().downgrade();
        let p = palette(cx.theme().mode);
        let line = ui_fonts(cx).chat_code.line_height();
        move |block, window, cx| {
            let offset = block.span.map_or(0, |span| span.start);
            let key = CopyKey::Block {
                view: view.clone(),
                offset,
            };
            let weak = weak.clone();
            let copy = copy_control(
                "copy",
                block.code().to_string(),
                confirmed == Some(offset),
                ControlSize::XSmall,
                CopiedSide::Left,
                move |cx| {
                    let _ = weak.update(cx, |view, cx| view.show_copied(key.clone(), cx));
                },
                cx,
            );
            let label = fence_label(block.lang().as_deref()).map(|label| {
                interface_text(TextRole::Caption, cx)
                    .text_color(p.secondary_foreground)
                    .child(label)
            });
            // The toolkit keeps the scroll position of a scrolling code block as keyed
            // state named so (gpui-base 0.9.1 `text/node.rs`, `block_element_id`), in the
            // scope these actions are built in. Its own bar is vertical only and shows
            // only while scrolling; these bars match the tool cards'.
            let bars = block.span.map(|span| {
                let handle = window
                    .use_keyed_state(("codeblock-scroll", span.start), cx, |_, _| {
                        ScrollHandle::default()
                    })
                    .read(cx)
                    .clone();
                let drawn = overflow(&handle);
                (overflow_bars(&handle, drawn), overflow_watch(handle, drawn))
            });
            // The toolkit insets the actions by half a rem from the block's top and right
            // edges; the row reaches back to just inside the border, so its fill (the
            // block's) hides the code that runs under it and the toolkit's grey backdrop,
            // and it is as high as the first line of code, so the button sits on that line.
            // Its left padding keeps a clear gap between the code cut off under it and the
            // label, so the two do not read as one line.
            let reach = window.rem_size() * 0.5 - px(1.);
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .mt(-reach)
                .mr(-reach)
                .pt(px(BLOCK_PAD_Y))
                .pr(reach)
                .pb(px(2.))
                .pl(px(12.))
                .h(px(BLOCK_PAD_Y + line + 2.))
                .rounded_tr(px(RADIUS_CONTROL - 1.))
                .rounded_bl(px(RADIUS_CONTROL - 1.))
                .bg(p.content)
                .children(label)
                .child(copy)
                .children(bars.map(|(bar, watch)| div().children(bar).child(watch)))
        }
    }

    /// The chat's text size, its small print (speaker names, notes, hints: one pixel
    /// less) and its badges (two less); none below 10.
    pub(super) fn chat_sizes(&self, cx: &App) -> (Pixels, Pixels, Pixels) {
        let size = ui_fonts(cx).chat.size;
        (px(size), px((size - 1.).max(10.)), px((size - 2.).max(10.)))
    }

    /// The height of a line of the transcript: one and a half times the chat's text
    /// size, so a row's dot can be centred on its first line.
    pub(super) fn chat_line_height(&self, cx: &App) -> f32 {
        (ui_fonts(cx).chat.size * 1.5).round()
    }

    /// How far down a row its dot sits: centred on its first line, which is `inset`
    /// pixels below the row's top.
    pub(super) fn dot_top(&self, inset: f32, cx: &App) -> f32 {
        inset + (self.chat_line_height(cx) - 8.) / 2.
    }

    /// The chat panel. While the task has a build card, the Chat and Step tabs under the
    /// header switch between the transcript and the card filling the panel; the composer
    /// stays under both.
    pub(super) fn chat_panel(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx.theme().mode);
        let state = self.state();
        let panel = div()
            .v_flex()
            .face(&ui_fonts(cx).chat)
            .size_full()
            .min_w_0()
            .min_h_0()
            .when(self.shows_header(), |panel| {
                panel.child(self.chat_header(state.as_deref(), cx))
            });
        // A subagent the user opened shows in place of the transcript and the composer.
        if let Some(state) = state.as_deref()
            && let Some(subagent) = self.shown_subagent(state)
        {
            return self.subagent_panel(panel, state, subagent, cx);
        }
        match state {
            Some(state) => {
                // The project's branch is how the view knows the project is in git.
                let card = view::build_card(&state, self.branch.is_some());
                // Without a card there are no tabs, and the chat is its transcript.
                let tab = if card.is_some() {
                    self.tab_memory.tab
                } else {
                    ChatTab::Chat
                };
                let tabs = card.as_ref().map(|card| self.chat_tabs(card, tab, cx));
                // Above either tab: it says why the card's buttons are disabled.
                let notice = view::connection_notice(&state.connection)
                    .map(|notice| self.connection_card(notice, state.turn.is_some(), cx));
                let bar = match (&card, tab) {
                    (Some(card), ChatTab::Chat) => Some(self.card_bar(card, cx)),
                    _ => None,
                };
                let content = match card {
                    Some(card) if tab == ChatTab::Step => self.card_tab(card, cx),
                    _ => self.chat_body(&state, cx),
                };
                let builder = self.builder_choice(&state, cx);
                let composer = self.chat_composer(&state, bar, window, cx);
                // The transcript and the Step tab span the panel and centre their own content
                // (`chat_body`, `card_tab`); the other parts keep to the column.
                panel
                    .children(tabs.map(|tabs| self.column(tabs, cx)))
                    .children(notice.map(|notice| self.column(notice, cx)))
                    .child(content)
                    .children(builder.map(|builder| self.column(builder, cx)))
                    .child(self.column(composer, cx))
            }
            None => panel.child(
                div()
                    .flex_1()
                    .min_h_0()
                    .p_4()
                    .text_color(p.secondary_foreground)
                    .child(NO_PROJECT),
            ),
        }
        .into_any_element()
    }

    fn chat_header(&self, state: Option<&ChatState>, cx: &mut Context<Self>) -> AnyElement {
        let task_menu = state.map(|state| self.task_menu(state, cx));
        let interface = &ui_fonts(cx).interface;
        div()
            // Controls, so in the interface font rather than the chat's that the panel sets.
            .face(interface)
            .h_flex()
            .flex_wrap()
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .p_2()
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap_1()
                    .text_size(px(interface.size + 1.))
                    .font_semibold()
                    .child(Icon::new(Lucide::MessageSquare).small())
                    .child("Chat · Claude"),
            )
            .children(task_menu)
            .child(div().flex_1().min_w_0())
            .child(
                Button::new("chat-settings")
                    .icon(IconName::Settings2)
                    .ghost()
                    .small()
                    .accessibility_label("Settings")
                    .tooltip(tooltip("Settings", shortcut("Settings…")))
                    .on_click(
                        cx.listener(|_, _, _, cx| cx.emit(ConversationRequest::OpenSettings)),
                    ),
            )
            .into_any_element()
    }

    /// The Chat tab and the tab of the build card, under the header. The second is named
    /// after the card: "Step <n> of <total>", "Final check" or "Task complete".
    fn chat_tabs(&self, card: &BuildCard, shown: ChatTab, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx.theme().mode);
        let chat = tab_button(
            "chat-tab-chat",
            "Chat".to_owned(),
            Lucide::MessageSquare,
            ChatTab::Chat,
            shown,
            cx,
        );
        let step = tab_button(
            "chat-tab-step",
            view::card_tab_label(card),
            Lucide::ListChecks,
            ChatTab::Step,
            shown,
            cx,
        );
        div()
            // Controls, so in the interface font rather than the chat's that the panel sets.
            .face(&ui_fonts(cx).interface)
            .h_flex()
            .flex_shrink_0()
            .items_center()
            .gap_1()
            .min_w_0()
            .px_2()
            .pb_2()
            .border_b_1()
            .border_color(p.border)
            .child(chat)
            .child(step)
            .into_any_element()
    }

    /// The shown conversation's title, with a menu to start a conversation or show another
    /// of the project's. Each row says whether Claude works or waits for you there.
    fn task_menu(&self, state: &ChatState, cx: &mut Context<Self>) -> AnyElement {
        let active = state.task.as_ref().map(|task| task.id.clone());
        let title = state
            .task
            .as_ref()
            .map_or_else(|| "Tasks".to_owned(), |task| task.title.clone());
        let name = task_menu_name(
            state
                .task
                .as_ref()
                .map(|task| (task.title.as_str(), task.phase, task.closed)),
        );
        let can_create = self.project.is_some();
        let tasks: Vec<(String, String, bool)> = {
            let registry = conversations(cx);
            let registry = registry.read(cx);
            self.project
                .as_ref()
                .map(|project| registry.summaries(&project.to_string_lossy()))
                .unwrap_or_default()
                .iter()
                .map(|task| {
                    (
                        task.id.clone(),
                        task_menu_label(
                            &task.title,
                            task.phase,
                            task.closed,
                            registry.activity(&task.id),
                        ),
                        active.as_deref() == Some(task.id.as_str()),
                    )
                })
                .collect()
        };
        let weak = cx.entity().downgrade();
        // The default variant's border and fill and the caret make it read as a button
        // that opens a menu, not as text.
        let button = truncating_button(Button::new("chat-task"), title, cx)
            .accessibility_label(name)
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                let menu = menu
                    .item(
                        PopupMenuItem::new("New conversation")
                            .disabled(!can_create)
                            .on_click(on_view(&weak, |_, _, cx| {
                                cx.emit(ConversationRequest::NewConversation)
                            })),
                    )
                    .separator();
                tasks.iter().fold(menu, |menu, (id, label, active)| {
                    let row = PopupMenuItem::new(label.clone()).checked(*active);
                    // The shown conversation stays as it is.
                    let row = if *active {
                        row
                    } else {
                        let id = id.clone();
                        row.on_click(on_view(&weak, move |_, _, cx| {
                            cx.emit(ConversationRequest::SelectConversation(id.clone()))
                        }))
                    };
                    menu.item(row)
                })
            });
        // The menu puts the button in a box as wide as the whole title. This box may
        // shrink to the header's width, so a long title is cut with "…" instead of
        // running past the pane.
        div()
            .min_w_0()
            .max_w_full()
            .child(button)
            .into_any_element()
    }

    fn chat_body(&self, state: &ChatState, cx: &mut Context<Self>) -> AnyElement {
        // The rows are worked out again only after the conversation changed, not on every
        // frame; the list keeps the rows that stayed the same with their heights. It
        // follows its end until the user scrolls up, and again once they are back at the
        // bottom.
        {
            let mut transcript = self.transcript.borrow_mut();
            if transcript.stale() {
                let working = view::working_row(state, now_ms()).is_some();
                transcript.set_rows(timeline(&state.items, state.streaming.is_some(), working));
            }
        }
        let rows = self.transcript.borrow().list.clone();
        // It spans the panel, so the wheel scrolls the transcript beside its column too.
        div()
            .v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(
                list(
                    rows,
                    cx.processor(|this, index: usize, _window, cx| this.transcript_row(index, cx)),
                )
                .flex_1()
                .min_h_0()
                .w_full(),
            )
            .into_any_element()
    }

    /// The transcript's row `index`, drawn when the list lays it out: in the column, with
    /// the chat's face and line height, the transcript's padding above the first row and
    /// below the last. It reads the conversation's state now, so the Working row's time and
    /// a streamed reply are current. A row the state no longer has draws nothing.
    fn transcript_row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let rows = self.transcript.borrow().rows();
        let (Some(state), Some(row)) = (self.state(), rows.get(index)) else {
            return div().into_any_element();
        };
        let content = match row {
            Row::You(item) => match state.items.get(*item) {
                Some(item) => self.you_row(item, cx),
                None => div().into_any_element(),
            },
            Row::Claude {
                item,
                count,
                nested,
                gutter,
            } => match state.items.get(*item) {
                Some(item) => self.claude_row(&state, item, *count, nested, *gutter, cx),
                None => div().into_any_element(),
            },
            Row::Streaming(gutter) => self.streaming_row(&state, *gutter, cx),
            Row::Working(gutter) => {
                let working = view::working_row(&state, now_ms());
                self.working_row(working.as_ref(), *gutter, cx)
            }
        };
        let last = index + 1 == rows.len();
        div()
            .flex()
            .justify_center()
            .w_full()
            .min_w_0()
            .child(
                div()
                    .v_flex()
                    .w_full()
                    .when_some(self.column_width(cx), |column, width| column.max_w(width))
                    .min_w_0()
                    .px_3()
                    .when(index == 0, |column| column.pt_3())
                    .when(last, |column| column.pb_3())
                    .face(&ui_fonts(cx).chat)
                    .line_height(px(self.chat_line_height(cx)))
                    .child(content),
            )
            .into_any_element()
    }

    /// A message from the user: a soft bubble on the right under "You", apart from
    /// Claude's timeline on the left.
    fn you_row(&self, item: &ChatItem, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx.theme().mode);
        let (_, small, _) = self.chat_sizes(cx);
        let (text, attachments) = match &item.kind {
            ItemKind::User { text, attachments } => (text.clone(), attachments.as_slice()),
            _ => (String::new(), &[][..]),
        };
        // A message of files alone shows only their chips.
        let bubble = (!text.is_empty() || attachments.is_empty()).then(|| {
            div()
                .max_w(relative(0.85))
                .min_w_0()
                .px_3()
                .py_2()
                .rounded(px(RADIUS_CARD))
                .bg(p.selected)
                .text_color(p.selected_foreground)
                .child(text)
        });
        let chips = (!attachments.is_empty()).then(|| {
            div()
                .id(("chat-item-chips", item.id as usize))
                .flex()
                .flex_wrap()
                .justify_end()
                .gap_1()
                .max_w(relative(0.85))
                .children(attachments.iter().enumerate().map(|(index, attachment)| {
                    attachment_chip(("chip", index), attachment, None, cx)
                }))
        });
        div()
            .id(("chat-item", item.id as usize))
            .v_flex()
            .items_end()
            .gap_1()
            .min_w_0()
            .pb_3()
            .child(speaker("You", p, small))
            .children(bubble)
            .children(chips)
            .into_any_element()
    }

    /// `row` after the "Claude" header when it starts a run of Claude's rows.
    fn with_header(&self, gutter: Gutter, row: impl IntoElement, cx: &App) -> AnyElement {
        if !gutter.header {
            return row.into_any_element();
        }
        let p = palette(cx.theme().mode);
        let (_, small, _) = self.chat_sizes(cx);
        div()
            .v_flex()
            .min_w_0()
            .child(claude_header(p, small))
            .child(row)
            .into_any_element()
    }

    /// One of Claude's items on the timeline, with its dot. `count` same tool calls in a
    /// row show as this one; a subagent call holds the calls it made (`nested`, runs of
    /// items of `state`).
    pub(super) fn claude_row(
        &self,
        state: &ChatState,
        item: &ChatItem,
        count: usize,
        nested: &[Merged],
        gutter: Gutter,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx.theme().mode);
        let (_, small, _) = self.chat_sizes(cx);
        let code = ui_fonts(cx).chat_code.clone();
        let id = item.id as usize;
        let dot = dot_state(&item.kind, in_running_turn(item, state.turn_started_ms));
        let card_top = self.dot_top(CARD_TEXT_TOP, cx);
        let card = |content: AnyElement| (content, card_top, 12.);
        let (content, dot_top, gap) = match &item.kind {
            ItemKind::User { text, .. } | ItemKind::Notice { text } => (
                div()
                    .min_w_0()
                    .text_size(small)
                    .text_color(p.secondary_foreground)
                    .child(text.clone())
                    .into_any_element(),
                self.dot_top(0., cx),
                12.,
            ),
            ItemKind::Assistant { text } => (
                self.chat_markdown(("chat-text", id), view::display_markdown(text), cx)
                    .into_any_element(),
                self.dot_top(0., cx),
                12.,
            ),
            ItemKind::Activity { .. } => (
                self.tool_content(state, item, count, nested, cx),
                self.dot_top(0., cx),
                8.,
            ),
            ItemKind::Plan { plan } => card(self.plan_card(state, item.id, plan, cx)),
            ItemKind::Permission {
                title,
                detail,
                command,
                allowed,
            } => {
                let pending = allowed.is_none() && state.pending_permission == Some(item.id);
                card(
                    solid_section(div(), cx)
                        .v_flex()
                        .min_w_0()
                        .gap_2()
                        .p_3()
                        .border_1()
                        .when(pending, |d| d.border_color(p.warning))
                        .child(div().font_semibold().child(title.clone()))
                        .when(!detail.is_empty(), |d| d.child(div().child(detail.clone())))
                        .when_some(command.clone(), |d, command| {
                            d.child(
                                code_note(("chat-permission-command", id), command, cx).face(&code),
                            )
                        })
                        .when(pending, |d| {
                            d.child(
                                div()
                                    .h_flex()
                                    .flex_wrap()
                                    .gap_2()
                                    .child(
                                        compact_button(
                                            Button::new(("chat-allow", id)),
                                            "Allow",
                                            cx,
                                        )
                                        .icon(IconName::Check)
                                        .primary()
                                        .tooltip(tooltip("Allow", shortcut("Allow Request")))
                                        .on_click(
                                            cx.listener(|this, _, _, _| {
                                                this.send(Command::Permission { allow: true })
                                            }),
                                        ),
                                    )
                                    .child(
                                        compact_button(Button::new(("chat-deny", id)), "Deny", cx)
                                            .icon(IconName::Ban)
                                            .tooltip(tooltip("Deny", shortcut("Deny Request")))
                                            .on_click(cx.listener(|this, _, _, _| {
                                                this.send(Command::Permission { allow: false })
                                            })),
                                    ),
                            )
                        })
                        .when_some(*allowed, |d, allowed| {
                            d.child(
                                div()
                                    .text_size(small)
                                    .text_color(p.secondary_foreground)
                                    .child(if allowed { "Allowed" } else { "Denied" }),
                            )
                        })
                        .into_any_element(),
                )
            }
            ItemKind::Check { result } => card(self.check_card(id, result, cx)),
            ItemKind::Changes { change_set } => match view::changes_card(state, change_set) {
                Some(changes) => card(self.changes_card(id, changes, cx)),
                None => (
                    div()
                        .text_size(small)
                        .text_color(p.secondary_foreground)
                        .child("Changed files")
                        .into_any_element(),
                    self.dot_top(0., cx),
                    12.,
                ),
            },
        };
        let row = timeline_row(("chat-dot", id), dot, gutter, dot_top, gap, content, p)
            .id(("chat-item", id));
        self.with_header(gutter, row, cx)
    }

    /// Claude's reply as it arrives, with a working dot.
    fn streaming_row(
        &self,
        state: &ChatState,
        gutter: Gutter,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx.theme().mode);
        let text = state.streaming.clone().unwrap_or_default();
        let row = timeline_row(
            "chat-streaming-dot",
            DotState::Working,
            gutter,
            self.dot_top(0., cx),
            12.,
            self.chat_markdown("chat-streaming-text", view::display_markdown(&text), cx),
            p,
        );
        self.with_header(gutter, row, cx)
    }

    /// The row at the bottom while Claude works: Claude's turning spark, the icon of the tool
    /// Claude runs, what Claude is doing and for how long.
    fn working_row(
        &self,
        working: Option<&WorkingRow>,
        gutter: Gutter,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx.theme().mode);
        let (_, small, _) = self.chat_sizes(cx);
        let (label, elapsed, tool) = working.map_or_else(
            || ("Working…".to_owned(), None, None),
            |working| {
                (
                    working.label.clone(),
                    working.elapsed.clone(),
                    working.tool.clone(),
                )
            },
        );
        let content = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .text_size(small)
            .text_color(p.secondary_foreground)
            .children(tool.map(|tool| Icon::new(tool_icon(&tool)).with_size(small)))
            .child(ShimmerText::new(label).id("chat-working-label"))
            .children(elapsed.map(|elapsed| div().child(elapsed)));
        let row = marked_row(
            spark("chat-working-spark", p.foreground),
            SPARK,
            gutter,
            self.dot_top(0., cx),
            4.,
            content,
            p,
        );
        self.with_header(gutter, row, cx)
    }

    /// What the chat shows while Claude is not ready: what happened and what to do, the
    /// technical detail smaller under it, the command to run, and Reconnect when it can
    /// help. A problem the user can fix is in the warning colours, a stop or a refusal in
    /// the error colours, and Starting has a spinner beside its title.
    fn connection_card(
        &self,
        notice: ConnectionNotice,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let command = notice.command.clone();
        let can_retry = notice.can_retry;
        let (size, _, _) = self.chat_sizes(cx);
        let code = &ui_fonts(cx).chat_code;
        let title = div().font_semibold().child(notice.title);
        let card = match notice.tone {
            NoticeTone::Progress => solid_section(div(), cx).min_w_0().p_3().child(
                div()
                    .h_flex()
                    .gap_2()
                    .child(Spinner::new().xsmall())
                    .child(title),
            ),
            NoticeTone::Warning => panel_warning(title, cx),
            NoticeTone::Error => panel_error(title, cx),
        };
        card.v_flex()
            .flex_shrink_0()
            .gap_2()
            .m_2()
            .border_1()
            .when(!notice.body.is_empty(), |d| {
                d.child(div().text_size(size).child(notice.body))
            })
            .when_some(notice.detail, |d, detail| {
                d.child(panel_metadata(detail, cx))
            })
            .when_some(command, |d, command| {
                let copied = command.clone();
                d.child(code_note("chat-sign-in", command, cx).face(code))
                    .child(div().h_flex().child(self.copy_button(
                        "chat-copy-sign-in",
                        CopyKey::SignIn,
                        copied,
                        ControlSize::Small,
                        CopiedSide::Right,
                        cx,
                    )))
            })
            .when(can_retry, |d| {
                d.child(
                    compact_button(Button::new("chat-reconnect"), "Reconnect", cx)
                        .icon(IconName::RefreshCw)
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, _, _| this.send(Command::Reconnect))),
                )
            })
            .into_any_element()
    }

    fn plan_card(
        &self,
        state: &ChatState,
        item_id: i64,
        plan: &Plan,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let actions = view::plan_actions_visible(state, item_id);
        solid_section(div(), cx)
            .v_flex()
            .min_w_0()
            .gap_2()
            .p_3()
            .border_1()
            .child(div().font_semibold().child("Plan"))
            .child(div().min_w_0().child(format!("Goal: {}", plan.goal)))
            .child(div().child("Done when:"))
            .children(
                plan.done_when
                    .iter()
                    .map(|criterion| div().min_w_0().pl_2().child(format!("• {criterion}"))),
            )
            .children(plan.steps.iter().enumerate().map(|(index, step)| {
                div().min_w_0().child(format!(
                    "{}. {}  ({})",
                    index + 1,
                    step.summary,
                    step.target
                ))
            }))
            .when(actions, |d| {
                d.child(
                    div()
                        .h_flex()
                        .flex_wrap()
                        .gap_2()
                        .child(
                            compact_button(
                                Button::new(("chat-write-it", item_id as usize)),
                                "I'll write it",
                                cx,
                            )
                            .icon(Lucide::Pencil)
                            .primary()
                            .on_click(
                                cx.listener(|this, _, _, _| this.send(Command::ChooseGuided)),
                            ),
                        )
                        .child(
                            compact_button(
                                Button::new(("chat-you-do-it", item_id as usize)),
                                "You do it",
                                cx,
                            )
                            .icon(IconName::Bot)
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(ConversationRequest::BeginTakeover(TakeoverRequest::Rest))
                            })),
                        ),
                )
            })
            .into_any_element()
    }

    /// What one takeover changed: a row per file with Keep and Undo, until each is decided.
    fn changes_card(
        &self,
        item_id: usize,
        card: ChangesCard,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx.theme().mode);
        let (_, small, _) = self.chat_sizes(cx);
        let can_act = card.can_act;
        let rows: Vec<AnyElement> = card
            .rows
            .iter()
            .enumerate()
            .map(|(index, row)| self.change_row(item_id, index, &card.id, row, can_act, cx))
            .collect();
        let decide_all = |label: &'static str, keep: bool| {
            let command = decide(keep, &card.id, None);
            compact_button(
                Button::new(SharedString::from(format!(
                    "chat-changes-{item_id}-{}",
                    if keep { "keep-all" } else { "undo-all" }
                ))),
                label,
                cx,
            )
            .icon(if keep {
                IconName::Check
            } else {
                IconName::Undo2
            })
            .disabled(!can_act)
            .on_click(cx.listener(move |this, _, _, _| this.send(command.clone())))
        };
        let footer = (card.undecided > 0).then(|| {
            div()
                .h_flex()
                .flex_wrap()
                .gap_2()
                .child(decide_all("Keep all", true))
                .child(decide_all("Undo all", false))
        });
        solid_section(div(), cx)
            .v_flex()
            .min_w_0()
            .gap_2()
            .p_3()
            .border_1()
            .when(card.undecided > 0, |d| d.border_color(p.warning))
            .child(
                div()
                    .font_semibold()
                    .child(format!("Claude changed {} file(s)", card.rows.len())),
            )
            .children(rows)
            .children(footer)
            .child(
                div()
                    .min_w_0()
                    .text_size(small)
                    .text_color(p.secondary_foreground)
                    .child(IGNORED_NOT_TRACKED),
            )
            .into_any_element()
    }

    /// One changed file: its kind, its path (a button that opens it while the file exists)
    /// and Keep and Undo, or what the user decided.
    fn change_row(
        &self,
        item_id: usize,
        index: usize,
        change_set: &str,
        row: &ChangeRow,
        can_act: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx.theme().mode);
        let (_, small, badge_size) = self.chat_sizes(cx);
        let id = |part: &str| SharedString::from(format!("chat-change-{item_id}-{index}-{part}"));
        let (badge, colour, surface) = match row.kind {
            ChangeKind::Created => ("Created", p.success, p.success_surface),
            ChangeKind::Modified => ("Modified", p.warning, p.warning_surface),
            ChangeKind::Deleted => ("Deleted", p.error, p.error_surface),
        };
        // A deleted file, or a created one that Undo removed, has nothing to open.
        let gone = row.kind == ChangeKind::Deleted
            || (row.kind == ChangeKind::Created && row.decision == Decision::Undone);
        let path = if gone {
            div()
                .flex_1()
                .min_w_0()
                .px_2()
                .child(row.path.clone())
                .into_any_element()
        } else {
            let open = row.path.clone();
            div()
                .flex_1()
                .min_w_0()
                .child(
                    path_button(Button::new(id("open")), row.path.clone(), cx)
                        .ghost()
                        .disabled(!can_act)
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(ConversationRequest::OpenFile {
                                path: open.clone(),
                                line: None,
                            })
                        })),
                )
                .into_any_element()
        };
        let decided = |word: &'static str| {
            div()
                .flex_none()
                .text_size(small)
                .text_color(p.secondary_foreground)
                .child(word)
                .into_any_element()
        };
        let decision = match row.decision {
            Decision::Undecided => {
                let keep = decide(true, change_set, Some(row.path.clone()));
                let undo = decide(false, change_set, Some(row.path.clone()));
                div()
                    .h_flex()
                    .flex_none()
                    .gap_1()
                    .child(
                        compact_button(Button::new(id("keep")), "Keep", cx)
                            .icon(IconName::Check)
                            .disabled(!can_act)
                            .on_click(cx.listener(move |this, _, _, _| this.send(keep.clone()))),
                    )
                    .child(
                        compact_button(Button::new(id("undo")), "Undo", cx)
                            .icon(IconName::Undo2)
                            .disabled(!can_act || !row.undoable)
                            .when(!row.undoable, |button| {
                                button.tooltip("Too large to restore")
                            })
                            .on_click(cx.listener(move |this, _, _, _| this.send(undo.clone()))),
                    )
                    .into_any_element()
            }
            Decision::Kept => decided("Kept"),
            Decision::Undone => decided("Undone"),
        };
        div()
            .id(id("row"))
            .h_flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .min_w_0()
            .child(
                div()
                    .flex_none()
                    .px_1()
                    .rounded(px(RADIUS_SMALL))
                    .border_1()
                    .border_color(colour)
                    .bg(surface)
                    .text_color(colour)
                    .text_size(badge_size)
                    .font_semibold()
                    .child(badge),
            )
            .child(path)
            .child(decision)
            .into_any_element()
    }

    /// Claude's verdict from "Check my work" or the final check, with each finding.
    fn check_card(
        &self,
        item_id: usize,
        result: &CheckResult,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx.theme().mode);
        let (colour, surface) = if result.passed {
            (p.success, p.success_surface)
        } else {
            (p.warning, p.warning_surface)
        };
        let findings: Vec<AnyElement> = result
            .findings
            .iter()
            .enumerate()
            .map(|(index, finding)| self.finding_row(item_id, index, finding, cx))
            .collect();
        solid_section(div(), cx)
            .v_flex()
            .min_w_0()
            .gap_2()
            .p_3()
            .border_1()
            .border_color(colour)
            .bg(surface)
            .child(
                div()
                    .min_w_0()
                    .font_semibold()
                    .text_color(colour)
                    .child(check_title(result)),
            )
            .when(!result.explanation.trim().is_empty(), |d| {
                d.child(self.chat_markdown(
                    ("chat-check-text", item_id),
                    view::display_markdown(&result.explanation),
                    cx,
                ))
            })
            .children(findings)
            .into_any_element()
    }

    /// One finding of a check; a finding with a path opens that file at its line.
    fn finding_row(
        &self,
        item_id: usize,
        index: usize,
        finding: &Finding,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx.theme().mode);
        let (_, small, _) = self.chat_sizes(cx);
        let label = finding_label(finding);
        let head = match finding.path.clone() {
            Some(path) => {
                let line = finding.line.map(|line| line as usize);
                path_button(
                    Button::new(SharedString::from(format!(
                        "chat-finding-{item_id}-{index}"
                    ))),
                    label,
                    cx,
                )
                .ghost()
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(ConversationRequest::OpenFile {
                        path: path.clone(),
                        line,
                    })
                }))
                .into_any_element()
            }
            None => div().min_w_0().child(label).into_any_element(),
        };
        div()
            .v_flex()
            .min_w_0()
            .gap_1()
            .child(head)
            .child(
                div()
                    .min_w_0()
                    .pl_2()
                    .text_size(small)
                    .child(format!("Why: {}", finding.why)),
            )
            .when_some(filled(&finding.hint), |d, hint| {
                d.child(
                    div()
                        .min_w_0()
                        .pl_2()
                        .text_size(small)
                        .text_color(p.secondary_foreground)
                        .child(format!("Hint: {hint}")),
                )
            })
            .into_any_element()
    }

    /// The Step tab: the build card between the tabs and the composer. The tab spans the
    /// panel with the card in the conversation's column; a wheel or swipe beside the card
    /// scrolls the card. The step card fills the column, its title and buttons staying put
    /// while the guidance scrolls between them; the shorter final check and Task complete
    /// cards sit at the top and scroll when the panel is lower than they are.
    fn card_tab(&self, card: BuildCard, cx: &mut Context<Self>) -> AnyElement {
        let (card, hover) = match card {
            BuildCard::Step(card) => {
                let hover = self.code_hover_card(&card, cx);
                (self.step_card(*card, cx), hover)
            }
            BuildCard::Final { can_act } => (self.final_card(can_act, cx), None),
            BuildCard::Done(card) => (self.done_card(card, cx), None),
        };
        div()
            .h_flex()
            .justify_center()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .on_scroll(cx.listener(Self::scroll_card_beside))
            .child(
                div()
                    .v_flex()
                    .h_full()
                    .w_full()
                    .when_some(self.column_width(cx), |column, width| column.max_w(width))
                    .min_w_0()
                    .min_h_0()
                    .p_2()
                    .child(card)
                    .children(hover),
            )
            .into_any_element()
    }

    /// A wheel or swipe over the Step tab: beside the card it scrolls the card as if it
    /// were over the card's scroll area. Over that area it does nothing, as the area
    /// scrolls itself (GPUI scrolls every scroll area under the pointer).
    fn scroll_card_beside(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let handle = &self.step_scroll;
        if handle.bounds().contains(&event.position) {
            return;
        }
        let delta = event.delta.pixel_delta(window.line_height());
        let offset = handle.offset();
        if let Some(y) = wheel_offset(
            f32::from(offset.y),
            f32::from(handle.max_offset().y),
            f32::from(delta.y),
        ) {
            handle.set_offset(point(offset.x, px(y)));
            cx.notify();
        }
    }

    /// The build card on the Chat tab: one line with the card's title, which opens the Step
    /// tab, and the card's main button. The title ends in "…" when the line is too narrow;
    /// the button keeps its width.
    fn card_bar(&self, card: &BuildCard, cx: &mut Context<Self>) -> AnyElement {
        let bar = view::card_bar(card);
        // Two buttons side by side rather than a clickable row with a button in it: a click
        // on the toolkit's button also reaches the row under it.
        let open = truncating_button(Button::new("chat-bar-open"), bar.title.clone(), cx)
            .ghost()
            .icon(IconName::ChevronUp)
            .flex_1()
            .accessibility_label(format!("Show {}: {}", bar.tab, bar.title))
            .tooltip(format!("Show {}", bar.tab))
            // The toolkit centres a button's content, so the rest of the line goes after the
            // title to keep it at the left.
            .child(div().flex_1())
            .on_click(cx.listener(|this, _, _, cx| this.show_chat_tab(ChatTab::Step, cx)));
        let check = bar.check.map(|label| {
            compact_button(Button::new("chat-bar-check"), label, cx)
                .icon(IconName::Check)
                .primary()
                .disabled(!bar.can_act)
                .on_click(cx.listener(|this, _, _, _| this.send(Command::CheckMyWork)))
        });
        solid_section(div(), cx)
            .h_flex()
            .items_center()
            .gap_1()
            .min_w_0()
            .p_1()
            .border_1()
            .child(open)
            .children(check)
            .into_any_element()
    }

    fn step_card(&self, card: StepCard, cx: &mut Context<Self>) -> AnyElement {
        let index = card.index;
        let can_act = card.can_act;
        let weak = cx.entity().downgrade();
        let title = view::step_title(&card);
        let body = match &card.guidance {
            Some(guidance) => self.guidance_view(&card, guidance, cx),
            None => self.unguided_view(&card, cx),
        };
        // The title and the buttons stay put; the guidance between them scrolls.
        solid_section(div().id(("chat-step-card", index)), cx)
            .v_flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .gap_2()
            .p_3()
            .border_1()
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .flex_shrink_0()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .child(div().flex_1().min_w_0().font_semibold().child(title))
                    .child(help_level_menu(
                        ("chat-step-help", index),
                        format!("Help: {} ▾", card.level.label()),
                        card.language.clone(),
                        card.level,
                        can_act,
                        &weak,
                        cx,
                    )),
            )
            .child(
                vertical_scroll(("chat-step-body", index))
                    .track_scroll(&self.step_scroll)
                    .aria_label("Step")
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .child(body.flex_shrink_0()),
            )
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .flex_shrink_0()
                    .gap_2()
                    .when(card.kind != StepKind::RunCommand, |d| {
                        d.child(
                            compact_button(Button::new(("chat-step-open", index)), "Open file", cx)
                                .icon(Lucide::FileCode)
                                .on_click(cx.listener(|this, _, _, cx| this.open_step_file(cx))),
                        )
                    })
                    .child(
                        compact_button(
                            Button::new(("chat-step-check", index)),
                            "Check my work",
                            cx,
                        )
                        .icon(IconName::Check)
                        .primary()
                        .disabled(!can_act)
                        .on_click(cx.listener(|this, _, _, _| this.send(Command::CheckMyWork))),
                    )
                    .child(
                        compact_button(Button::new(("chat-step-do-it", index)), "Do it for me", cx)
                            .icon(Lucide::Play)
                            .disabled(!can_act)
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(ConversationRequest::BeginTakeover(TakeoverRequest::Step))
                            })),
                    )
                    .child(
                        compact_button(
                            Button::new(("chat-step-build-rest", index)),
                            "Build the rest for me",
                            cx,
                        )
                        .icon(Lucide::ListChecks)
                        .disabled(!can_act)
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.emit(ConversationRequest::BeginTakeover(TakeoverRequest::Rest))
                        })),
                    ),
            )
            .into_any_element()
    }

    /// The step's guidance: summary, why, then code, pseudocode or the command, whose parts
    /// are explained when the user points at them or lists them with Explain the parts, and
    /// the explanations of the parts that are in none of them.
    fn guidance_view(&self, card: &StepCard, guidance: &Guidance, cx: &mut Context<Self>) -> Div {
        let index = card.index;
        let blocks = view::step_blocks(guidance, &card.language);
        let p = palette(cx.theme().mode);
        let (_, small, _) = self.chat_sizes(cx);
        let unmatched = (!blocks.unmatched.is_empty()).then(|| {
            let rows = self.part_rows(
                blocks
                    .unmatched
                    .iter()
                    .map(|item| (item.part.as_str(), item.explanation.as_str())),
                cx,
            );
            div()
                .v_flex()
                .min_w_0()
                .gap_1()
                .child(
                    div()
                        .text_size(small)
                        .font_semibold()
                        .text_color(p.secondary_foreground)
                        .child("More explanations"),
                )
                .children(rows)
        });
        let blocks: Vec<AnyElement> = blocks
            .blocks
            .iter()
            .map(|block| self.step_block(index, block, cx))
            .collect();
        div()
            .v_flex()
            .min_w_0()
            .gap_2()
            .child(self.chat_markdown(
                ("chat-step-summary", index),
                view::display_markdown(&guidance.summary),
                cx,
            ))
            .child(self.chat_markdown(
                ("chat-step-why", index),
                view::display_markdown(&format!("Why: {}", guidance.why)),
                cx,
            ))
            .when_some(view::where_line(guidance), |d, place| {
                d.child(self.chat_markdown(
                    ("chat-step-where", index),
                    view::display_markdown(&format!("Where: {place}")),
                    cx,
                ))
            })
            .children(blocks)
            .children(unmatched)
    }

    /// One row per part: the part's name on its own line, its explanation under it.
    fn part_rows<'a>(&self, items: impl Iterator<Item = (&'a str, &'a str)>, cx: &App) -> Vec<Div> {
        let p = palette(cx.theme().mode);
        let code = &ui_fonts(cx).chat_code;
        items
            .map(|(part, explanation)| {
                div()
                    .v_flex()
                    .gap_1()
                    .min_w_0()
                    .child(
                        div().h_flex().min_w_0().child(
                            div()
                                .max_w_full()
                                .truncate()
                                .px_1()
                                .rounded(px(RADIUS_SMALL))
                                .bg(p.content)
                                .face(code)
                                .child(part.to_owned()),
                        ),
                    )
                    .child(div().min_w_0().child(explanation.to_owned()))
            })
            .collect()
    }

    /// One code block of the step's guidance with what goes with it: the Pseudocode label,
    /// how to read the explanations of its parts, Explain the parts with the parts it lists,
    /// or the row of buttons under code and commands.
    fn step_block(&self, index: usize, block: &StepBlock, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx.theme().mode);
        let (_, small, _) = self.chat_sizes(cx);
        let code = self.code_view(index, block, cx);
        let hint = (!block.parts.is_empty()).then(|| {
            div()
                .text_size(small)
                .text_color(p.secondary_foreground)
                .child("Point at a part to see what it does, or select Explain the parts.")
        });
        let explain = (!block.parts.is_empty()).then(|| self.explain_parts(index, block, cx));
        let column = div().v_flex().min_w_0().gap_2();
        match block.kind {
            BlockKind::Code => {
                column
                    .child(code)
                    .children(hint)
                    .children(explain)
                    .child(div().h_flex().child(self.copy_button(
                        ("chat-step-copy-code", index),
                        CopyKey::Step(index),
                        block.copy.clone(),
                        ControlSize::Small,
                        CopiedSide::Right,
                        cx,
                    )))
            }
            BlockKind::Pseudocode => column
                .child(
                    div()
                        .text_size(small)
                        .font_semibold()
                        .text_color(p.secondary_foreground)
                        .child("Pseudocode"),
                )
                .child(code)
                .children(hint)
                .children(explain),
            BlockKind::Command => column.child(code).children(hint).children(explain).child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .gap_2()
                    .child(self.copy_button(
                        ("chat-step-copy-command", index),
                        CopyKey::Step(index),
                        block.copy.clone(),
                        ControlSize::Small,
                        CopiedSide::Right,
                        cx,
                    ))
                    .child(
                        compact_button(
                            Button::new(("chat-step-terminal", index)),
                            "Open Terminal",
                            cx,
                        )
                        .icon(IconName::SquareTerminal)
                        .on_click(
                            cx.listener(|_, _, _, cx| cx.emit(ConversationRequest::ShowTerminal)),
                        ),
                    ),
            ),
        }
        .into_any_element()
    }

    /// Explain the parts under a block that has explained parts: it lists each part once,
    /// with its explanation, under the button, and Hide explanations takes the list away.
    fn explain_parts(&self, index: usize, block: &StepBlock, cx: &mut Context<Self>) -> Div {
        let (_, small, _) = self.chat_sizes(cx);
        let key = (index, block.kind);
        let listed = self.explained.contains(&key);
        let label = if listed {
            "Hide explanations"
        } else {
            "Explain the parts"
        };
        let toggle = Button::new(("chat-explain-parts", index * 4 + block.kind as usize))
            .ghost()
            .xsmall()
            .child(div().text_size(small).child(label))
            .accessibility_label(label)
            .toggled(listed)
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.explained.remove(&key) {
                    this.explained.insert(key);
                }
                cx.notify();
            }));
        let rows = if listed {
            self.part_rows(listed_parts(&block.parts).into_iter(), cx)
        } else {
            Vec::new()
        };
        div()
            .v_flex()
            .min_w_0()
            .gap_2()
            .child(div().h_flex().child(toggle))
            .children(rows)
    }

    /// The step before its guidance arrives: the plan's summary, and either a note that
    /// Claude is preparing it or a button to ask for it.
    fn unguided_view(&self, card: &StepCard, cx: &mut Context<Self>) -> Div {
        let p = palette(cx.theme().mode);
        let (_, small, _) = self.chat_sizes(cx);
        div()
            .v_flex()
            .min_w_0()
            .gap_2()
            .child(self.chat_markdown(
                ("chat-step-plan-summary", card.index),
                view::display_markdown(&card.summary),
                cx,
            ))
            .child(if card.preparing {
                div()
                    .text_size(small)
                    .text_color(p.secondary_foreground)
                    .child("Preparing this step…")
                    .into_any_element()
            } else {
                compact_button(
                    Button::new(("chat-step-guide", card.index)),
                    "Guide me through this step",
                    cx,
                )
                .icon(Lucide::Sparkles)
                .disabled(!card.can_act)
                .on_click(cx.listener(|this, _, _, _| this.send(Command::GuideStep)))
                .into_any_element()
            })
    }

    /// Every step is finished: Claude checks the "done when" criteria.
    fn final_card(&self, can_act: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx.theme().mode);
        let (_, small, _) = self.chat_sizes(cx);
        solid_section(vertical_scroll("chat-final-card"), cx)
            .track_scroll(&self.step_scroll)
            .aria_label("Check the finished task")
            .v_flex()
            .min_w_0()
            .min_h_0()
            .gap_2()
            .p_3()
            .border_1()
            .child(
                div()
                    .flex_shrink_0()
                    .font_semibold()
                    .child("All steps are finished"),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(small)
                    .text_color(p.secondary_foreground)
                    .child("Claude checks the \"done when\" criteria."),
            )
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .flex_shrink_0()
                    .gap_2()
                    .child(
                        compact_button(Button::new("chat-check-again"), "Check again", cx)
                            .icon(IconName::Check)
                            .primary()
                            .disabled(!can_act)
                            .on_click(cx.listener(|this, _, _, _| this.send(Command::CheckMyWork))),
                    )
                    .child(
                        compact_button(Button::new("chat-fix-it"), "Fix it for me", cx)
                            .icon(Lucide::Wrench)
                            .disabled(!can_act)
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(ConversationRequest::BeginTakeover(TakeoverRequest::Rest))
                            })),
                    ),
            )
            .into_any_element()
    }

    /// The task passed its final check: the goal, what the task took, and Commit and Commit
    /// & push (in a git project), which Claude carries out, and Close conversation. It sits on
    /// the timeline with a green dot, like the cards in the transcript.
    fn done_card(&self, card: DoneCard, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx.theme().mode);
        let (_, small, _) = self.chat_sizes(cx);
        let commit = |id: &'static str, label: &'static str, push: bool, tip: &'static str| {
            compact_button(Button::new(id), label, cx)
                .icon(if push {
                    Lucide::Upload
                } else {
                    Lucide::GitCommitHorizontal
                })
                .tooltip(tip)
                .disabled(!card.can_act)
                .on_click(cx.listener(move |this, _, _, _| this.send(Command::CommitWork { push })))
        };
        let close = compact_button(Button::new("chat-close-task"), "Close conversation", cx)
            .icon(Lucide::CircleCheckBig)
            .tooltip("Mark the conversation closed. Its chat stays open.")
            .disabled(!card.can_close)
            .on_click(cx.listener(|this, _, _, _| this.send(Command::CloseTask)));
        let buttons = div()
            .h_flex()
            .flex_wrap()
            .flex_shrink_0()
            .gap_2()
            .when(card.git, |d| {
                d.child(
                    commit(
                        "chat-commit",
                        "Commit",
                        false,
                        "Claude commits this conversation’s changes",
                    )
                    .primary(),
                )
                .child(commit(
                    "chat-commit-push",
                    "Commit & push",
                    true,
                    "Claude commits this conversation’s changes and pushes the branch",
                ))
            })
            .child(if card.git { close } else { close.primary() });
        let content = solid_section(vertical_scroll("chat-done-card"), cx)
            .track_scroll(&self.step_scroll)
            .aria_label("Task complete")
            .v_flex()
            .min_w_0()
            .min_h_0()
            .gap_2()
            .p_3()
            .border_1()
            .child(div().flex_shrink_0().font_semibold().child("Task complete"))
            .child(div().flex_shrink_0().min_w_0().child(self.chat_markdown(
                "chat-done-goal",
                view::display_markdown(&card.goal),
                cx,
            )))
            .when(!card.summary.is_empty(), |d| {
                d.child(
                    div()
                        .flex_shrink_0()
                        .text_size(small)
                        .text_color(p.secondary_foreground)
                        .child(card.summary.clone()),
                )
            })
            .child(buttons);
        timeline_row(
            "chat-done-dot",
            DotState::Done,
            Gutter::default(),
            self.dot_top(CARD_TEXT_TOP, cx),
            0.,
            content,
            p,
        )
        .min_h_0()
        .into_any_element()
    }

    /// The composer: on the Chat tab the build card's bar (`bar`), the panel of the work
    /// Claude Code runs (`job_panel`), the queued messages, then one box with the message,
    /// why Send is off under it (`shown_send_reason`) and, inside the box at the bottom
    /// right, Send with Stop beside it while Claude works; under the box the row of pickers
    /// and usage rings (`composer_footer`).
    fn chat_composer(
        &self,
        state: &ChatState,
        bar: Option<AnyElement>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx.theme().mode);
        let buttons = view::composer_buttons(
            state,
            &self.composer.read(cx).value(),
            !self.draft_attachments.is_empty(),
        );
        // Why Send is off shows under the message: a disabled button takes no focus, so
        // its tooltip never reaches a keyboard user.
        let send_reason = buttons.send.err().and_then(view::shown_send_reason);
        let focused = self.composer.focus_handle(cx).is_focused(window);
        let focus = p.focus;
        // The box draws the field's border, fill and focus ring, so the button sits inside
        // them, beside the message at its bottom right: the box is one line tall while the
        // message is, and grows with it up to eight lines.
        let message = div()
            .h_flex()
            .items_end()
            .min_w_0()
            .rounded(px(RADIUS_CONTROL))
            .border_1()
            .border_color(cx.theme().input)
            .bg(cx.theme().input_background())
            .when(focused, |d| d.focus_ring_style(window, cx))
            // A click anywhere in the box, such as beside the button, goes to the message.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.composer.focus_handle(cx).focus(window, cx)),
            )
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                this.attach_paths(paths.paths().to_vec(), cx)
            }))
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.border_color(focus))
            .child(
                div()
                    .flex_none()
                    .pl(px(6.))
                    .pb(px(6.))
                    .child(self.attach_button(cx)),
            )
            .child(
                // The field fills its frame, so a column of its own gives it the width
                // between the buttons.
                div()
                    .v_flex()
                    .flex_1()
                    .min_w_0()
                    .children(self.draft_chips(cx))
                    .child(
                        Textarea::new(&self.composer)
                            .appearance(false)
                            .aria_label("Message Claude")
                            .face(&ui_fonts(cx).chat),
                    )
                    .children(send_reason.map(|reason| {
                        // Inset like the message's text, and as far from the box's bottom
                        // edge as the buttons beside it.
                        interface_text(TextRole::Small, cx)
                            .px(ControlSize::default().input_px())
                            .pb(px(6.))
                            .text_color(p.secondary_foreground)
                            .child(reason)
                    })),
            )
            .child(
                div()
                    .flex_none()
                    .pr(px(6.))
                    .pb(px(6.))
                    .child(self.composer_actions(buttons, cx)),
            );
        let message = self
            .list_keys(message, cx)
            .children(self.composer_list(focused, cx));
        div()
            .v_flex()
            .flex_shrink_0()
            .min_w_0()
            .gap_2()
            .p_2()
            .when(self.shows_composer_divider(), |composer| {
                composer.border_t_1().border_color(p.border)
            })
            .children(bar)
            .children(self.job_panel(state, cx))
            .when_some(state.banner.clone(), |d, banner| {
                d.child(panel_error(div().child(banner), cx))
            })
            .children(self.queue_panel(state, cx))
            .child(message)
            .child(self.composer_footer(state, window, cx))
            .into_any_element()
    }

    /// The row under the message box: the Model, Effort, Permissions and Who builds pickers,
    /// then the usage rings at the right, on one line. Where the row is too narrow, the
    /// pickers and the rings shorten (`FooterFit`); if even icons are too wide, the last
    /// pickers are cut off rather than the rings moving onto a line of their own.
    fn composer_footer(
        &self,
        state: &ChatState,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let weak = cx.entity().downgrade();
        let efforts = view::effort_choices(state);
        let texts = picker_texts(state, !efforts.is_empty());
        let face = ui_fonts(cx).interface.clone();
        let parts = FooterParts {
            rem: f32::from(window.rem_size()),
            text_size: face.size,
            pickers: texts
                .iter()
                .map(|text| PickerWidths {
                    full: text_width(window, &face, face.size, &text.full),
                    short: text_width(window, &face, face.size, &text.short),
                    icon_from: text.icon_from,
                })
                .collect(),
            captions: self
                .rings
                .read(cx)
                .caption_texts()
                .iter()
                .map(|caption| {
                    text_width(
                        window,
                        &face,
                        role_size(TextRole::Caption, face.size),
                        caption,
                    )
                })
                .collect(),
        };
        let fit = self
            .footer_room
            .get()
            .map_or(FooterFit::Full, |room| footer_fit(room, &parts));
        // The rings are drawn after this row in the same frame.
        self.rings
            .update(cx, |rings, _| rings.show_captions(fit.shows_captions()));
        // Clipped only at `Icons`: at the roomier fits the measured room leaves the pickers
        // enough space, and their focus rings are never cut.
        let pickers = div()
            .h_flex()
            .items_center()
            .gap_1()
            .flex_1()
            .min_w_0()
            .when(fit == FooterFit::Icons, |pickers| pickers.overflow_hidden())
            .child(model_menu(state, &texts.model, fit, &weak, cx))
            .when_some(texts.effort.as_ref(), |pickers, text| {
                pickers.child(effort_menu(state, efforts, text, fit, &weak, cx))
            })
            .child(permission_menu_with(
                |_| {
                    picker_button(
                        "chat-permissions",
                        Lucide::Shield,
                        &texts.permissions,
                        fit,
                        cx,
                    )
                },
                state,
                &weak,
            ))
            .child(builder_menu(state, &texts.builder, fit, &weak, cx));
        div()
            .relative()
            .h_flex()
            .items_center()
            .gap(px(GROUPS_GAP))
            .w_full()
            .min_w_0()
            .child(pickers)
            .child(
                div()
                    .flex_none()
                    .h_flex()
                    .items_center()
                    .child(self.rings.clone()),
            )
            .child(footer_watch(self.footer_room.clone(), parts, fit))
            .into_any_element()
    }

    /// Stop, while a turn runs, then Send, which steers or queues while Claude works and is
    /// named for what it does; a list icon marks a message that will wait in the queue.
    fn composer_actions(&self, buttons: ComposerButtons, cx: &mut Context<Self>) -> AnyElement {
        let stop = buttons.stop.map(|stop| match stop {
            StopButton::Stop => Button::new("chat-stop")
                .icon(IconName::Square)
                .danger()
                .small()
                .accessibility_label("Stop Claude")
                .tooltip(tooltip("Stop Claude", shortcut("Stop Claude")))
                .on_click(cx.listener(|this, _, _, _| this.send(Command::Stop))),
            StopButton::Stopping => Button::new("chat-stopping")
                .icon(Spinner::new())
                .small()
                .disabled(true)
                .accessibility_label("Stopping…")
                .tooltip("Stopping…"),
        });
        let send = Button::new("chat-send")
            .icon(match buttons.send {
                Ok(SendAction::Queue) => Lucide::ListEnd,
                _ => Lucide::ArrowUp,
            })
            .primary()
            .small();
        let send = match buttons.send {
            Ok(action) => send
                .accessibility_label(action.label())
                .tooltip(match action {
                    SendAction::Send => tooltip("Send", "↵"),
                    SendAction::Steer => {
                        tooltip("Send to Claude now: it reads this at its next step", "↵")
                    }
                    SendAction::Queue => tooltip("Queue: sends when Claude finishes", "↵"),
                })
                .on_click(cx.listener(|this, _, window, cx| this.chat_send(window, cx))),
            // The toolkit's Button takes no accessible description, so the name carries
            // the reason.
            Err(reason) => send
                .disabled(true)
                .accessibility_label(format!("Send. {reason}"))
                .tooltip(reason),
        };
        h_flex()
            .gap_1()
            .children(stop)
            .child(send)
            .into_any_element()
    }
}

/// A picker's button under the message box: its icon and its text at `fit`, or its icon
/// alone, square, once `fit` leaves it no text; then its tooltip gives its name. Its
/// accessible name is the picker's name either way.
fn picker_button(
    id: &'static str,
    icon: Lucide,
    text: &PickerText,
    fit: FooterFit,
    cx: &App,
) -> Button {
    let button = match text.at(fit) {
        Some(shown) => compact_button(Button::new(id), shown.to_owned(), cx).icon(icon),
        None => {
            let side = px(row_height(28., ui_fonts(cx).interface.size));
            Button::new(id)
                .icon(icon)
                .small()
                .w(side)
                .h(side)
                .rounded(px(RADIUS_CONTROL))
                .tooltip(text.name.clone())
        }
    };
    button.accessibility_label(text.name.clone())
}

/// The width of `text` in `face`'s family and features at `size` pixels, as the window
/// lays it out.
fn text_width(window: &Window, face: &Face, size: f32, text: &str) -> f32 {
    let run = TextRun {
        len: text.len(),
        font: Font {
            family: face.family.clone(),
            features: face.features.clone(),
            fallbacks: None,
            weight: FontWeight::default(),
            style: FontStyle::Normal,
        },
        color: Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window.text_system().shape_line(
        SharedString::from(text.to_owned()),
        px(size),
        &[run],
        None,
    );
    f32::from(line.width)
}

/// An empty element over the row under the message box. After layout it notes the row's
/// width in `room` and, when that width gives another fit than the `drawn` one, asks for
/// another frame, which draws the row at the new fit. `Window::refresh` does nothing while
/// the window draws, so the request waits for the next frame.
fn footer_watch(
    room: Rc<Cell<Option<f32>>>,
    parts: FooterParts,
    drawn: FooterFit,
) -> impl IntoElement {
    canvas(
        move |bounds, window, _| {
            let width = f32::from(bounds.size.width);
            room.set(Some(width));
            if footer_fit(width, &parts) != drawn {
                window.on_next_frame(|window, _| window.refresh());
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// The model picker: Default plus every model Claude Code offers.
fn model_menu(
    state: &ChatState,
    text: &PickerText,
    fit: FooterFit,
    weak: &WeakEntity<ConversationView>,
    cx: &App,
) -> AnyElement {
    let selected = state.prefs.model.clone();
    // "Default" already stands for the listed default model.
    let choices: Vec<(String, String)> =
        std::iter::once((DEFAULT_MODEL.to_owned(), "Default".to_owned()))
            .chain(
                state
                    .models
                    .iter()
                    .filter(|model| model.value != DEFAULT_MODEL)
                    .map(|model| (model.value.clone(), model.name.clone())),
            )
            .collect();
    let weak = weak.clone();
    picker_button("chat-model", Lucide::Cpu, text, fit, cx)
        .ghost()
        .dropdown_menu(move |menu, _, _| {
            choices.iter().fold(menu, |menu, (value, name)| {
                menu.item(
                    PopupMenuItem::new(name.clone())
                        .checked(*value == selected)
                        .on_click(on_command(&weak, Command::SetModel(value.clone()))),
                )
            })
        })
        .into_any_element()
}

/// The Who builds picker: "Claude builds", where Claude edits the project's files directly,
/// or "I build", the guided flow.
fn builder_menu(
    state: &ChatState,
    text: &PickerText,
    fit: FooterFit,
    weak: &WeakEntity<ConversationView>,
    cx: &App,
) -> AnyElement {
    let builder = state
        .task
        .as_ref()
        .map_or(state.prefs.last_builder, |task| task.builder);
    let icon = match builder {
        Builder::Claude => Lucide::Bot,
        Builder::Me => Lucide::Hammer,
    };
    let weak = weak.clone();
    picker_button("chat-builder", icon, text, fit, cx)
        .ghost()
        .tooltip(WHO_BUILDS)
        .dropdown_menu(move |menu, _, _| {
            Builder::ALL.iter().fold(menu, |menu, choice| {
                menu.item(
                    PopupMenuItem::new(choice.label())
                        .checked(*choice == builder)
                        .on_click(on_command(&weak, Command::SetBuilder(*choice))),
                )
            })
        })
        .into_any_element()
}

/// The effort picker for the selected model: Default plus each effort level it offers.
fn effort_menu(
    state: &ChatState,
    efforts: Vec<String>,
    text: &PickerText,
    fit: FooterFit,
    weak: &WeakEntity<ConversationView>,
    cx: &App,
) -> AnyElement {
    let selected = state.prefs.effort.clone();
    let weak = weak.clone();
    picker_button("chat-effort", Lucide::Gauge, text, fit, cx)
        .ghost()
        .dropdown_menu(move |menu, _, _| {
            let menu = menu.item(
                PopupMenuItem::new("Default")
                    .checked(selected.is_none())
                    .on_click(on_command(&weak, Command::SetEffort(None))),
            );
            efforts.iter().fold(menu, |menu, effort| {
                menu.item(
                    PopupMenuItem::new(effort.clone())
                        .checked(selected.as_deref() == Some(effort.as_str()))
                        .on_click(on_command(&weak, Command::SetEffort(Some(effort.clone())))),
                )
            })
        })
        .into_any_element()
}

/// The permissions picker on a button the caller styles: `button` gets the picker's
/// label and returns the button; the tooltip, the warning colour for Bypass and the
/// menu are added here.
pub(super) fn permission_menu_with(
    button: impl FnOnce(String) -> Button,
    state: &ChatState,
    weak: &WeakEntity<ConversationView>,
) -> AnyElement {
    let picker = view::permission_picker(state);
    let button = button(picker.label.clone()).tooltip(picker.tooltip);
    let button = if picker.warn {
        button.warning()
    } else {
        button.ghost()
    };
    let weak = weak.clone();
    button
        .dropdown_menu(move |menu, _, _| {
            picker.choices.iter().fold(menu, |menu, choice| {
                menu.item(
                    PopupMenuItem::new(choice.label)
                        .checked(choice.checked)
                        .disabled(!choice.enabled)
                        .on_click(on_command(&weak, Command::SetPermissionMode(choice.mode))),
                )
            })
        })
        .into_any_element()
}
