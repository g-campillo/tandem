//! The question dialog: Claude's questions from one AskUserQuestion call, one at a time,
//! with the preview of an option beside them. The conversation view opens and closes it
//! (`ConversationView::sync_question`). Its decisions are in `tandem_claude::view`.
use super::conversation::ConversationView;
use super::fonts::FaceStyle as _;
use super::*;
use crate::appearance::{
    TextRole, compact_button, interface_text, navigation_button, palette, row_height, ui_fonts,
};
use crate::native_web::{PreviewLook, WebPreview};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex,
};
use std::rc::Rc;
use tandem_claude::view::{
    Advance, Picks, PreviewShown, QuestionForm, QuestionKey, chip_label, choose_hint, has_previews,
    preview_shown, previewed_option, question_answers, question_key,
};
use tandem_claude::{PendingQuestion, UserQuestion};

const OWN_ANSWER: &str = "Your own answer";
const BACK: &str = "Back";
const NEXT: &str = "Next";
const SUBMIT: &str = "Submit";
const DISMISS: &str = "Dismiss";
/// The dialog's width with a preview column, and without one.
const WIDE: f32 = 960.;
const NARROW: f32 = 560.;
/// The width of the question column beside the previews.
const QUESTION_COLUMN: f32 = 420.;
/// The height of the dialog: chips, question, previews and buttons.
const BODY_HEIGHT: f32 = 520.;
/// The options whose key, 1 to 4, shows on their card.
const KEYED_OPTIONS: usize = 4;

/// Lives while the question dialog is on screen: the dialog layer keeps the builder that
/// owns it (`ConversationView::open_question_dialog`). The web view goes with it.
pub(super) struct OnScreen {
    web: Option<Rc<WebPreview>>,
}

impl Drop for OnScreen {
    fn drop(&mut self) {
        if let Some(web) = &self.web {
            web.hide();
        }
    }
}

pub(super) struct QuestionDialog {
    questions: Vec<UserQuestion>,
    form: QuestionForm,
    /// The "Your own answer" input of each question.
    own: Vec<Entity<InputState>>,
    /// The focus of each option card by option index, shared by the questions: as many as
    /// the most options a question has. The preview follows the focused option.
    option_focus: Vec<FocusHandle>,
    focus: FocusHandle,
    /// Whether the user has clicked in the dialog or pressed Tab in it; until then digits
    /// and Enter do nothing.
    engaged: bool,
    conversation: WeakEntity<ConversationView>,
    /// The web view of the previews: none without previews, or where there is no web view.
    web: Option<Rc<WebPreview>>,
    _own_events: Vec<Subscription>,
}

impl QuestionDialog {
    pub(super) fn new(
        pending: &PendingQuestion,
        conversation: WeakEntity<ConversationView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let own: Vec<Entity<InputState>> = pending
            .questions
            .iter()
            .map(|_| cx.new(|cx| InputState::new(window, cx).placeholder(OWN_ANSWER)))
            .collect();
        let own_events = own
            .iter()
            .enumerate()
            .map(|(question, input)| {
                cx.subscribe_in(
                    input,
                    window,
                    move |this, input, event: &InputEvent, window, cx| match event {
                        InputEvent::Change => {
                            let text = input.read(cx).value().to_string();
                            this.form.set_own(question, &text);
                            cx.notify();
                        }
                        // Enter in the input moves on, as it does elsewhere in the dialog.
                        InputEvent::PressEnter { .. } => this.advance(window, cx),
                        _ => {}
                    },
                )
            })
            .collect();
        let most_options = pending
            .questions
            .iter()
            .map(|question| question.options.len())
            .max()
            .unwrap_or(0);
        let option_focus = (0..most_options).map(|_| cx.focus_handle()).collect();
        Self {
            questions: pending.questions.clone(),
            form: QuestionForm::new(&pending.request, pending.questions.len()),
            own,
            option_focus,
            focus: cx.focus_handle(),
            engaged: false,
            conversation,
            web: has_previews(&pending.questions)
                .then(|| WebPreview::new(window))
                .flatten()
                .map(Rc::new),
            _own_events: own_events,
        }
    }

    /// The token of the dialog on screen.
    pub(super) fn on_screen(&self) -> OnScreen {
        OnScreen {
            web: self.web.clone(),
        }
    }

    /// Hides the web view. The next render shows it again when the preview is a page.
    pub(super) fn hide_preview(&self) {
        if let Some(web) = &self.web {
            web.hide();
        }
    }

    /// The helper's request id of the questions shown.
    pub(super) fn request(&self) -> &str {
        &self.form.request
    }

    /// The dialog's width: room for a preview column when an option has a preview.
    pub(super) fn width(&self) -> f32 {
        if has_previews(&self.questions) {
            WIDE
        } else {
            NARROW
        }
    }

    /// Whether the user types in the shown question's own answer.
    fn typing(&self, window: &Window, cx: &App) -> bool {
        self.own
            .get(self.form.current)
            .is_some_and(|input| input.focus_handle(cx).is_focused(window))
    }

    /// Digits choose an option, Enter moves on or submits, Escape dismisses. Digits and
    /// Enter wait until the user has clicked in the dialog or pressed Tab in it. A key with
    /// ⌘, ⌃, ⌥ or ⇧ is left to the rest of the app.
    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Tab and Shift-Tab still move the focus: they only engage the dialog.
        if event.keystroke.key == "tab" {
            self.engage(cx);
        }
        let modifiers = &event.keystroke.modifiers;
        if modifiers.platform || modifiers.control || modifiers.alt || modifiers.shift {
            return;
        }
        let options = self
            .questions
            .get(self.form.current)
            .map_or(0, |question| question.options.len());
        let typing = self.typing(window, cx);
        let engaged = self.engaged || typing;
        let Some(key) = question_key(&event.keystroke.key, typing, engaged, options) else {
            return;
        };
        cx.stop_propagation();
        match key {
            QuestionKey::Pick(option) => self.choose(option, cx),
            QuestionKey::Enter => self.advance(window, cx),
            QuestionKey::Dismiss => self.dismiss(window, cx),
        }
    }

    /// Lets digits and Enter answer the dialog, and drops the hint's "Press Tab".
    fn engage(&mut self, cx: &mut Context<Self>) {
        if !self.engaged {
            self.engaged = true;
            cx.notify();
        }
    }

    fn choose(&mut self, option: usize, cx: &mut Context<Self>) {
        self.form.pick(&self.questions, option);
        cx.notify();
    }

    /// Shows question `question` and takes the focus from its own answer, so the digits
    /// choose its options.
    fn show_question(&mut self, question: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.form.go_to(question);
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Enter: the next question, the first one without an answer, or Submit.
    fn advance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.form.on_enter() {
            Advance::Next => self.show_question(self.form.current + 1, window, cx),
            Advance::GoTo(question) => self.show_question(question, window, cx),
            Advance::Submit => self.submit(window, cx),
            Advance::Stay => {}
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.form.can_submit() {
            return;
        }
        let (answers, previews) = question_answers(&self.questions, &self.form);
        let request = self.form.request.clone();
        self.finish(
            Command::AnswerQuestion {
                request,
                answers,
                previews,
            },
            window,
            cx,
        );
    }

    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let request = self.form.request.clone();
        self.finish(Command::DismissQuestion { request }, window, cx);
    }

    /// Hands `command` to the conversation view, which sends it and closes the dialog. That
    /// runs once this update has ended, because closing the dialog lets go of this view.
    fn finish(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        let request = self.form.request.clone();
        let conversation = self.conversation.clone();
        window.defer(cx, move |window, cx| {
            let _ = conversation.update(cx, |view, cx| {
                view.finish_question(&request, command, window, cx)
            });
        });
    }

    /// One chip per question, which shows it; a check marks a question with an answer.
    fn chips(&self, cx: &mut Context<Self>) -> Div {
        let chips = self.questions.iter().enumerate().map(|(index, question)| {
            let chip = navigation_button(
                Button::new(("question-chip", index)),
                index == self.form.current,
                cx,
            )
            .child(chip_label(question, index))
            .on_click(
                cx.listener(move |this, _, window, cx| this.show_question(index, window, cx)),
            );
            if self.form.answered(index) {
                chip.icon(Lucide::Check)
            } else {
                chip
            }
        });
        h_flex().flex_wrap().gap_2().px_4().pt_4().children(chips)
    }

    /// The question, its options as cards, and the user's own answer.
    fn question_column(
        &self,
        question: &UserQuestion,
        picks: &Picks,
        wide: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = palette(cx.theme().mode);
        let multiple = question.multi_select;
        let hint = choose_hint(multiple, self.engaged);
        let options = question.options.iter().enumerate().map(|(index, option)| {
            let chosen = picks.chosen.contains(&index);
            let icon = match (multiple, chosen) {
                (false, false) => Lucide::Circle,
                (false, true) => Lucide::CircleDot,
                (true, false) => Lucide::Square,
                (true, true) => Lucide::SquareCheck,
            };
            let description = (!option.description.is_empty()).then(|| {
                div()
                    .min_w_0()
                    .whitespace_normal()
                    .font_weight(FontWeight::NORMAL)
                    .text_color(p.secondary_foreground)
                    .child(option.description.clone())
            });
            let shortcut = (index < KEYED_OPTIONS).then(|| {
                div()
                    .text_color(p.secondary_foreground)
                    .child((index + 1).to_string())
            });
            let card = navigation_button(Button::new(("question-option", index)), chosen, cx)
                .track_focus(&self.option_focus[index])
                .h_auto()
                .w_full()
                .p_3()
                .border_1()
                .border_color(if chosen { p.accent } else { p.border })
                .accessibility_label(option.label.clone())
                .child(
                    div()
                        .h_flex()
                        .items_start()
                        .gap_2()
                        .child(Icon::new(icon).small())
                        .child(
                            div()
                                .v_flex()
                                .gap_1()
                                .min_w_0()
                                .child(div().font_semibold().child(option.label.clone()))
                                .children(description),
                        ),
                )
                // The toolkit centres a button's content, so the key goes after a spacer.
                .child(div().flex_1())
                .children(shortcut)
                .on_click(cx.listener(move |this, _, _, cx| this.choose(index, cx)));
            div()
                .id(("question-option-row", index))
                .w_full()
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    let before = this.form.hovered;
                    if *hovered {
                        this.form.hovered = Some(index);
                    } else if this.form.hovered == Some(index) {
                        this.form.hovered = None;
                    }
                    if this.form.hovered != before {
                        cx.notify();
                    }
                }))
                .child(card)
        });
        let face = &ui_fonts(cx).interface;
        let own = Input::new(&self.own[self.form.current])
            .small()
            .face(face)
            .h(px(row_height(28., face.size)))
            .line_height(px(face.line_height()))
            .aria_label(OWN_ANSWER);
        let column = div()
            .id("question-column")
            .v_flex()
            .gap_3()
            .p_4()
            .min_h_0()
            .overflow_y_scroll();
        let column = if wide {
            column.w(px(QUESTION_COLUMN)).flex_shrink_0()
        } else {
            column.flex_1()
        };
        column
            .child(
                interface_text(TextRole::Emphasis, cx)
                    .font_semibold()
                    .whitespace_normal()
                    .child(question.question.clone()),
            )
            .child(div().text_color(p.secondary_foreground).child(hint))
            .children(options)
            .child(own)
    }

    /// The preview of the option under the pointer, else of the option with the keyboard
    /// focus, else of the first chosen option. The HTML shows in the web view, or as text
    /// where there is none.
    fn preview_column(
        &self,
        question: &UserQuestion,
        picks: &Picks,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = palette(cx.theme().mode);
        let column = div()
            .id("question-preview")
            .flex_1()
            .min_w_0()
            .h_full()
            .border_l_1()
            .border_color(p.border);
        let focused = self
            .option_focus
            .iter()
            .position(|focus| focus.is_focused(window));
        let shown = previewed_option(self.form.hovered, focused);
        match preview_shown(question, picks, shown) {
            PreviewShown::Page(html) => match &self.web {
                Some(web) => {
                    web.load(html, &preview_look(cx));
                    let web = web.clone();
                    // GPUI does not draw the web view: it goes over the column where the column
                    // is painted.
                    column.child(
                        canvas(move |bounds, _, _| web.place(bounds), |_, _, _, _| {}).size_full(),
                    )
                }
                None => column
                    .p_4()
                    .overflow_y_scroll()
                    .face(&ui_fonts(cx).chat_code)
                    .whitespace_normal()
                    .child(html.to_owned()),
            },
            PreviewShown::Note(note) => {
                self.hide_preview();
                column
                    .flex()
                    .items_center()
                    .justify_center()
                    .p_4()
                    .text_color(p.secondary_foreground)
                    .child(note)
            }
        }
    }

    /// Dismiss on the left; Back, Next and Submit on the right.
    fn footer(&self, cx: &mut Context<Self>) -> Div {
        let p = palette(cx.theme().mode);
        let dismiss = compact_button(Button::new("question-dismiss"), DISMISS, cx)
            .ghost()
            .on_click(cx.listener(|this, _, window, cx| this.dismiss(window, cx)));
        let back = (self.questions.len() > 1).then(|| {
            compact_button(Button::new("question-back"), BACK, cx)
                .disabled(self.form.current == 0)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.show_question(this.form.current.saturating_sub(1), window, cx)
                }))
        });
        let next = (!self.form.on_last()).then(|| {
            compact_button(Button::new("question-next"), NEXT, cx).on_click(cx.listener(
                |this, _, window, cx| this.show_question(this.form.current + 1, window, cx),
            ))
        });
        let submit = compact_button(Button::new("question-submit"), SUBMIT, cx)
            .primary()
            .disabled(!self.form.can_submit())
            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx)));
        h_flex()
            .justify_between()
            .gap_2()
            .px_4()
            .py_3()
            .border_t_1()
            .border_color(p.border)
            .child(dismiss)
            .child(h_flex().gap_2().children(back).children(next).child(submit))
    }
}

/// How preview pages look: the window's colours and interface font.
fn preview_look(cx: &App) -> PreviewLook {
    let p = palette(cx.theme().mode);
    PreviewLook {
        dark: cx.theme().mode.is_dark(),
        // The page is drawn by WebKit on a layer of its own, so it stays opaque.
        background: p.content.alpha(1.),
        foreground: p.foreground,
        font: ui_fonts(cx).interface.family.to_string(),
    }
}

impl Focusable for QuestionDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for QuestionDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(question) = self.questions.get(self.form.current) else {
            return div().into_any_element();
        };
        let picks = self
            .form
            .picks
            .get(self.form.current)
            .cloned()
            .unwrap_or_default();
        let wide = has_previews(&self.questions);
        let chips = (self.questions.len() > 1).then(|| self.chips(cx));
        let column = self.question_column(question, &picks, wide, cx);
        let preview = wide.then(|| self.preview_column(question, &picks, window, cx));
        let footer = self.footer(cx);
        div()
            .id("question-dialog")
            .track_focus(&self.focus)
            // Capture, so these keys work with the focus anywhere in the dialog. Digits and
            // Enter in the own answer are left to the input (`question_key`).
            .capture_key_down(cx.listener(Self::key))
            // A click anywhere in the dialog engages it; the click still reaches the options.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.engage(cx)),
            )
            // Dialogs are drawn outside the views, so they do not inherit their font.
            .face(&ui_fonts(cx).interface)
            .v_flex()
            .w_full()
            .h(px(BODY_HEIGHT))
            .children(chips)
            .child(
                div()
                    .h_flex()
                    .flex_1()
                    .min_h_0()
                    .child(column)
                    .children(preview),
            )
            .child(footer)
            .into_any_element()
    }
}
