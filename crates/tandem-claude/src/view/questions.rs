//! The question dialog's decisions: what the user chose, what each answer says, which
//! preview shows, which keys do what, and when the dialog opens or closes.

use std::collections::BTreeMap;

use crate::protocol::UserQuestion;

/// The longest answer of the user's own that goes to Claude, in characters.
pub const OWN_ANSWER_MAX: usize = 4000;
/// The answer Claude reads as "no answer". The helper uses the same text.
pub const NO_PREFERENCE: &str = "[No preference]";
pub const NO_PREVIEWS: &str = "This question has no previews.";
pub const POINT_AT_OPTION: &str = "Point at an option, or move to it with Tab, to see its preview.";
pub const NO_PREVIEW: &str = "This option has no preview.";
pub const CHOOSE_ONE: &str = "Choose one.";
pub const CHOOSE_MANY: &str = "Choose one or more.";
/// Follows the choose hint until the user engages with the dialog (`question_key`).
const PRESS_TAB: &str = "Press Tab to answer with the keyboard.";

/// What the user chose for one question.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Picks {
    /// The chosen options, by index.
    pub chosen: Vec<usize>,
    /// The answer typed in "Your own answer".
    pub own: String,
}

impl Picks {
    /// Whether the question has an answer: an option, or text that is not only spaces.
    pub fn is_answered(&self) -> bool {
        !self.chosen.is_empty() || !self.own.trim().is_empty()
    }
}

/// The dialog's state for one question call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuestionForm {
    /// The helper's request id.
    pub request: String,
    /// The question on screen.
    pub current: usize,
    /// One per question.
    pub picks: Vec<Picks>,
    /// The option of the current question under the pointer.
    pub hovered: Option<usize>,
}

/// What Enter does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Advance {
    Next,
    Submit,
    GoTo(usize),
    Stay,
}

impl QuestionForm {
    pub fn new(request: &str, questions: usize) -> Self {
        Self {
            request: request.to_owned(),
            current: 0,
            picks: vec![Picks::default(); questions],
            hovered: None,
        }
    }

    /// Chooses option `option` of the current question: in place of the chosen one for a
    /// single choice, in or out of the choice for a multiple choice. An option the question
    /// does not have is ignored.
    pub fn pick(&mut self, questions: &[UserQuestion], option: usize) {
        let Some(question) = questions.get(self.current) else {
            return;
        };
        let Some(picks) = self.picks.get_mut(self.current) else {
            return;
        };
        if option >= question.options.len() {
            return;
        }
        if !question.multi_select {
            picks.chosen = vec![option];
        } else if let Some(at) = picks.chosen.iter().position(|&chosen| chosen == option) {
            picks.chosen.remove(at);
        } else {
            picks.chosen.push(option);
        }
    }

    pub fn set_own(&mut self, question: usize, text: &str) {
        if let Some(picks) = self.picks.get_mut(question) {
            picks.own = text.to_owned();
        }
    }

    pub fn answered(&self, question: usize) -> bool {
        self.picks.get(question).is_some_and(Picks::is_answered)
    }

    /// Whether every question has an answer.
    pub fn can_submit(&self) -> bool {
        !self.picks.is_empty() && self.picks.iter().all(Picks::is_answered)
    }

    pub fn on_last(&self) -> bool {
        self.current + 1 >= self.picks.len()
    }

    /// Shows question `question`, when there is one, with no option under the pointer.
    pub fn go_to(&mut self, question: usize) {
        if question < self.picks.len() {
            self.current = question;
            self.hovered = None;
        }
    }

    pub fn next(&mut self) {
        self.go_to(self.current + 1);
    }

    pub fn back(&mut self) {
        if self.current > 0 {
            self.go_to(self.current - 1);
        }
    }

    /// Enter: the next question; on the last one, Submit when every question has an
    /// answer, else the first question without one.
    pub fn on_enter(&self) -> Advance {
        if !self.on_last() {
            return Advance::Next;
        }
        if self.can_submit() {
            return Advance::Submit;
        }
        match self.picks.iter().position(|picks| !picks.is_answered()) {
            Some(question) if question != self.current => Advance::GoTo(question),
            _ => Advance::Stay,
        }
    }
}

/// A key of the question dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuestionKey {
    /// Choose this option of the current question.
    Pick(usize),
    Enter,
    Dismiss,
}

/// What key `key` (GPUI's name, such as "1", "enter" or "escape") does. Escape always
/// dismisses. Digits 1 to 4 choose an option of the current question, which has `options`.
/// Digits and Enter count only once the user has `engaged` with the dialog (clicked in it
/// or pressed Tab), so keys meant for the window behind do not answer a dialog that opened
/// by itself, and never while the user types their own answer: the input keeps the digits,
/// and its Enter comes as its PressEnter event. The caller passes only keys without ⌘, ⌃
/// or ⌥.
pub fn question_key(key: &str, typing: bool, engaged: bool, options: usize) -> Option<QuestionKey> {
    match key {
        "escape" => Some(QuestionKey::Dismiss),
        _ if typing || !engaged => None,
        "enter" => Some(QuestionKey::Enter),
        _ => key
            .parse::<usize>()
            .ok()
            .filter(|digit| (1..=4).contains(digit) && *digit <= options)
            .map(|digit| QuestionKey::Pick(digit - 1)),
    }
}

/// The hint over the options: how many the user may choose and, until they have `engaged`
/// with the dialog, that Tab lets the keys answer.
pub fn choose_hint(multiple: bool, engaged: bool) -> String {
    let choose = if multiple { CHOOSE_MANY } else { CHOOSE_ONE };
    if engaged {
        choose.to_owned()
    } else {
        format!("{choose} {PRESS_TAB}")
    }
}

/// The chip of question `index` (from 0): its header, or "Question n" without one.
pub fn chip_label(question: &UserQuestion, index: usize) -> String {
    if question.header.trim().is_empty() {
        format!("Question {}", index + 1)
    } else {
        question.header.clone()
    }
}

/// The text Claude reads for one question. The chosen labels come in the options' order,
/// joined by ", ". A label that holds ", " or a double quote is written as a JSON string,
/// as Claude Code joins a multiple choice. The user's own answer is trimmed, cut to
/// `OWN_ANSWER_MAX` characters, and follows the labels after " — ". With neither, the text
/// is `NO_PREFERENCE`.
pub fn answer_text(question: &UserQuestion, picks: &Picks) -> String {
    let mut chosen = picks.chosen.clone();
    chosen.sort_unstable();
    chosen.dedup();
    let labels = chosen
        .iter()
        .filter_map(|&index| question.options.get(index))
        .map(|option| quoted_label(&option.label))
        .collect::<Vec<_>>()
        .join(", ");
    let own: String = picks.own.trim().chars().take(OWN_ANSWER_MAX).collect();
    match (labels.is_empty(), own.is_empty()) {
        (true, true) => NO_PREFERENCE.to_owned(),
        (false, true) => labels,
        (true, false) => own,
        (false, false) => format!("{labels} — {own}"),
    }
}

fn quoted_label(label: &str) -> String {
    if label.contains(", ") || label.contains('"') {
        serde_json::to_string(label).unwrap_or_else(|_| label.to_owned())
    } else {
        label.to_owned()
    }
}

/// The answers by question text, and the preview of the chosen option by question text for
/// each single-choice question whose chosen option has one.
pub fn question_answers(
    questions: &[UserQuestion],
    form: &QuestionForm,
) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
    let mut answers = BTreeMap::new();
    let mut previews = BTreeMap::new();
    for (question, picks) in questions.iter().zip(&form.picks) {
        answers.insert(question.question.clone(), answer_text(question, picks));
        let chosen = picks
            .chosen
            .first()
            .and_then(|&index| question.options.get(index));
        if !question.multi_select
            && let Some(preview) = chosen.and_then(|option| option.preview.clone())
        {
            previews.insert(question.question.clone(), preview);
        }
    }
    (answers, previews)
}

/// What the preview column shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewShown<'a> {
    /// An option's HTML.
    Page(&'a str),
    /// A note in place of a page.
    Note(&'static str),
}

/// The option whose preview shows: the one under the pointer, else the one with the
/// keyboard focus.
pub fn previewed_option(hovered: Option<usize>, focused: Option<usize>) -> Option<usize> {
    hovered.or(focused)
}

/// The preview of the option under the pointer, else of the first chosen option.
pub fn preview_shown<'a>(
    question: &'a UserQuestion,
    picks: &Picks,
    hovered: Option<usize>,
) -> PreviewShown<'a> {
    if question
        .options
        .iter()
        .all(|option| option.preview.is_none())
    {
        return PreviewShown::Note(NO_PREVIEWS);
    }
    let shown = hovered
        .filter(|&index| index < question.options.len())
        .or_else(|| picks.chosen.iter().copied().min());
    match shown.and_then(|index| question.options.get(index)) {
        None => PreviewShown::Note(POINT_AT_OPTION),
        Some(option) => option
            .preview
            .as_deref()
            .map_or(PreviewShown::Note(NO_PREVIEW), PreviewShown::Page),
    }
}

/// Whether any option of `questions` has a preview: the dialog then has a preview column.
pub fn has_previews(questions: &[UserQuestion]) -> bool {
    questions.iter().any(|question| {
        question
            .options
            .iter()
            .any(|option| option.preview.is_some())
    })
}

/// What the conversation view does with its question dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogStep {
    Keep,
    /// Opens the dialog: with a new form when `fresh`, else with the kept one.
    Open {
        fresh: bool,
    },
    /// Closes the dialog, if open, and drops the form.
    Close,
}

/// The dialog's step. `pending` is the request id of the shown conversation's pending
/// question, and `form` the request of the kept form. `open` says whether the dialog is on
/// screen. `answered` is the request the user last answered or dismissed, which stays pending
/// until the controller hears back, so the dialog must not open for it again.
pub fn dialog_step(
    pending: Option<&str>,
    form: Option<&str>,
    open: bool,
    answered: Option<&str>,
) -> DialogStep {
    match pending.filter(|request| Some(*request) != answered) {
        None if open || form.is_some() => DialogStep::Close,
        None => DialogStep::Keep,
        Some(request) if form == Some(request) && open => DialogStep::Keep,
        Some(request) if form == Some(request) => DialogStep::Open { fresh: false },
        Some(_) => DialogStep::Open { fresh: true },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::QuestionOption;

    fn option(label: &str, preview: Option<&str>) -> QuestionOption {
        QuestionOption {
            label: label.into(),
            description: String::new(),
            preview: preview.map(Into::into),
        }
    }

    /// A single choice of A, B and C, where only A has a preview.
    fn single() -> UserQuestion {
        UserQuestion {
            question: "Which layout?".into(),
            header: "Layout".into(),
            multi_select: false,
            options: vec![
                option("A", Some("<p>A</p>")),
                option("B", None),
                option("C", None),
            ],
        }
    }

    /// A multiple choice of A, B and C, without previews.
    fn multi() -> UserQuestion {
        UserQuestion {
            question: "Which checks?".into(),
            header: "Checks".into(),
            multi_select: true,
            options: vec![option("A", None), option("B", None), option("C", None)],
        }
    }

    fn picks(chosen: &[usize], own: &str) -> Picks {
        Picks {
            chosen: chosen.to_vec(),
            own: own.into(),
        }
    }

    #[test]
    fn a_single_choice_keeps_one_option() {
        let questions = [single()];
        let mut form = QuestionForm::new("r1", 1);
        form.pick(&questions, 0);
        form.pick(&questions, 1);
        assert_eq!(form.picks[0].chosen, vec![1]);
    }

    #[test]
    fn a_multiple_choice_toggles_options() {
        let questions = [multi()];
        let mut form = QuestionForm::new("r1", 1);
        form.pick(&questions, 0);
        form.pick(&questions, 1);
        form.pick(&questions, 0);
        assert_eq!(form.picks[0].chosen, vec![1]);
    }

    #[test]
    fn an_option_the_question_does_not_have_is_ignored() {
        let questions = [single(), multi()];
        let mut form = QuestionForm::new("r1", 2);
        form.pick(&questions, 3);
        assert!(form.picks[0].chosen.is_empty(), "a single choice");
        form.next();
        form.pick(&questions, 7);
        assert!(form.picks[1].chosen.is_empty(), "a multiple choice");

        let mut longer = QuestionForm::new("r2", 2);
        longer.next();
        longer.pick(&[single()], 0);
        assert_eq!(
            longer.picks,
            vec![Picks::default(); 2],
            "a question it does not have"
        );
    }

    #[test]
    fn own_text_answers_a_question_and_spaces_alone_do_not() {
        let mut form = QuestionForm::new("r1", 2);
        form.set_own(0, "   ");
        assert!(!form.answered(0), "spaces alone");
        form.set_own(0, " keep it narrow ");
        assert!(form.answered(0), "text");
        assert!(!form.answered(1), "nothing");
        form.set_own(5, "lost");
        assert!(!form.answered(5), "a question it does not have");
    }

    #[test]
    fn submit_needs_every_question_answered() {
        let questions = [single(), multi()];
        let mut form = QuestionForm::new("r1", 2);
        assert!(!form.can_submit(), "nothing answered");
        form.pick(&questions, 0);
        assert!(!form.can_submit(), "one of two answered");
        form.set_own(1, "both");
        assert!(form.can_submit(), "both answered");
        assert!(!QuestionForm::new("r2", 0).can_submit(), "no questions");
    }

    #[test]
    fn enter_moves_on_then_submits() {
        let questions = [single(), multi()];
        let mut form = QuestionForm::new("r1", 2);
        assert_eq!(form.on_enter(), Advance::Next);
        form.pick(&questions, 0);
        form.next();
        form.pick(&questions, 2);
        assert_eq!(form.on_enter(), Advance::Submit);
    }

    #[test]
    fn enter_on_the_last_question_goes_to_the_first_one_without_an_answer() {
        let questions = [single(), multi()];
        let mut form = QuestionForm::new("r1", 2);
        form.next();
        form.pick(&questions, 1);
        assert_eq!(form.on_enter(), Advance::GoTo(0), "the first is unanswered");

        let mut form = QuestionForm::new("r2", 2);
        form.pick(&questions, 0);
        form.next();
        assert_eq!(form.on_enter(), Advance::Stay, "the current is unanswered");

        assert_eq!(
            QuestionForm::new("r3", 1).on_enter(),
            Advance::Stay,
            "one question"
        );
    }

    #[test]
    fn back_and_go_to_stay_inside_the_questions_and_forget_the_hovered_option() {
        let mut form = QuestionForm::new("r1", 2);
        form.back();
        assert_eq!(form.current, 0, "back from the first");

        form.hovered = Some(1);
        form.next();
        assert_eq!((form.current, form.hovered), (1, None), "next");

        form.next();
        form.go_to(5);
        assert_eq!(form.current, 1, "past the last");

        form.hovered = Some(2);
        form.back();
        assert_eq!((form.current, form.hovered), (0, None), "back");

        form.hovered = Some(0);
        form.go_to(1);
        assert_eq!((form.current, form.hovered), (1, None), "go to");
    }

    #[test]
    fn digits_choose_options_unless_the_user_types() {
        assert_eq!(
            question_key("2", false, true, 3),
            Some(QuestionKey::Pick(1))
        );
        assert_eq!(
            question_key("4", false, true, 3),
            None,
            "an option it does not have"
        );
        assert_eq!(question_key("0", false, true, 3), None, "zero");
        assert_eq!(question_key("5", false, true, 4), None, "past 4");
        assert_eq!(
            question_key("2", true, true, 3),
            None,
            "a digit while typing"
        );
        assert_eq!(
            question_key("enter", false, true, 3),
            Some(QuestionKey::Enter)
        );
        assert_eq!(
            question_key("enter", true, true, 3),
            None,
            "Enter while typing"
        );
        assert_eq!(
            question_key("escape", true, true, 3),
            Some(QuestionKey::Dismiss)
        );
        assert_eq!(
            question_key("escape", false, true, 3),
            Some(QuestionKey::Dismiss)
        );
        assert_eq!(question_key("a", false, true, 3), None, "a letter");
    }

    #[test]
    fn digits_and_enter_wait_for_engagement() {
        assert_eq!(question_key("2", false, false, 3), None, "a digit");
        assert_eq!(question_key("enter", false, false, 3), None, "Enter");
        assert_eq!(
            question_key("escape", false, false, 3),
            Some(QuestionKey::Dismiss),
            "Escape"
        );
    }

    #[test]
    fn choose_hint_asks_for_tab_until_engaged() {
        assert!(
            choose_hint(false, false).ends_with("Press Tab to answer with the keyboard."),
            "not engaged"
        );
        assert_eq!(
            choose_hint(false, false),
            format!("{CHOOSE_ONE} Press Tab to answer with the keyboard.")
        );
        assert_eq!(choose_hint(false, true), CHOOSE_ONE, "a single choice");
        assert_eq!(choose_hint(true, true), CHOOSE_MANY, "a multiple choice");
    }

    #[test]
    fn a_chip_shows_the_header_or_the_question_number() {
        assert_eq!(chip_label(&single(), 0), "Layout");
        let mut bare = single();
        bare.header = String::new();
        assert_eq!(chip_label(&bare, 1), "Question 2");
        bare.header = "  ".into();
        assert_eq!(chip_label(&bare, 0), "Question 1");
    }

    #[test]
    fn the_answer_lists_labels_in_option_order() {
        let questions = [multi()];
        let mut form = QuestionForm::new("r1", 1);
        form.pick(&questions, 2);
        form.pick(&questions, 0);
        assert_eq!(answer_text(&questions[0], &form.picks[0]), "A, C");
    }

    #[test]
    fn a_label_with_a_comma_or_a_quote_is_written_as_a_json_string() {
        let mut question = multi();
        question.options = vec![
            option("Red, green", None),
            option("Blue", None),
            option(r#"Say "hi""#, None),
        ];
        assert_eq!(
            answer_text(&question, &picks(&[0, 1], "")),
            r#""Red, green", Blue"#
        );
        assert_eq!(answer_text(&question, &picks(&[2], "")), r#""Say \"hi\"""#);
    }

    #[test]
    fn own_text_follows_the_labels_after_a_dash() {
        assert_eq!(
            answer_text(&single(), &picks(&[0], "keep it narrow")),
            "A — keep it narrow"
        );
        assert_eq!(
            answer_text(&single(), &picks(&[], "keep it narrow")),
            "keep it narrow"
        );
    }

    #[test]
    fn own_text_is_trimmed_and_cut_to_4000_characters() {
        assert_eq!(answer_text(&single(), &picks(&[], "  narrow \n")), "narrow");
        let long = format!(" {}", "é".repeat(OWN_ANSWER_MAX + 100));
        let answer = answer_text(&single(), &picks(&[], &long));
        assert_eq!(answer, "é".repeat(OWN_ANSWER_MAX));
    }

    #[test]
    fn no_choice_and_no_text_is_no_preference() {
        assert_eq!(answer_text(&single(), &Picks::default()), NO_PREFERENCE);
        assert_eq!(answer_text(&single(), &picks(&[], "   ")), NO_PREFERENCE);
        assert_eq!(NO_PREFERENCE, "[No preference]");
    }

    #[test]
    fn answers_carry_the_preview_of_a_single_choice_only() {
        let mut several = single();
        several.question = "Which layouts?".into();
        several.multi_select = true;
        let questions = [single(), several];
        let mut form = QuestionForm::new("r1", 2);
        form.pick(&questions, 0);
        form.next();
        form.pick(&questions, 0);

        let (answers, previews) = question_answers(&questions, &form);
        assert_eq!(
            answers,
            BTreeMap::from([
                ("Which layout?".to_owned(), "A".to_owned()),
                ("Which layouts?".to_owned(), "A".to_owned()),
            ])
        );
        assert_eq!(
            previews,
            BTreeMap::from([("Which layout?".to_owned(), "<p>A</p>".to_owned())])
        );
    }

    #[test]
    fn the_preview_follows_the_pointer_then_the_first_choice() {
        let mut question = multi();
        for option in &mut question.options {
            option.preview = Some(format!("<p>{}</p>", option.label));
        }
        let chosen = picks(&[2, 1], "");
        assert_eq!(
            preview_shown(&question, &chosen, Some(0)),
            PreviewShown::Page("<p>A</p>"),
            "the pointer"
        );
        assert_eq!(
            preview_shown(&question, &chosen, None),
            PreviewShown::Page("<p>B</p>"),
            "the first choice"
        );
        assert_eq!(
            preview_shown(&question, &chosen, Some(7)),
            PreviewShown::Page("<p>B</p>"),
            "an option it does not have"
        );
    }

    #[test]
    fn a_question_without_previews_or_an_option_without_one_shows_a_note() {
        assert_eq!(
            preview_shown(&multi(), &picks(&[0], ""), Some(0)),
            PreviewShown::Note(NO_PREVIEWS)
        );
        assert_eq!(
            preview_shown(&single(), &Picks::default(), None),
            PreviewShown::Note(POINT_AT_OPTION)
        );
        assert_eq!(
            preview_shown(&single(), &Picks::default(), Some(1)),
            PreviewShown::Note(NO_PREVIEW)
        );
    }

    #[test]
    fn previewed_option_prefers_the_pointer() {
        assert_eq!(previewed_option(Some(2), Some(0)), Some(2));
        assert_eq!(previewed_option(None, Some(1)), Some(1));
        assert_eq!(previewed_option(None, None), None);
    }

    #[test]
    fn has_previews_finds_a_preview_in_any_question() {
        assert!(!has_previews(&[]));
        assert!(!has_previews(&[multi()]));
        assert!(has_previews(&[multi(), single()]));
    }

    #[test]
    fn the_dialog_opens_fresh_for_a_new_question() {
        assert_eq!(
            dialog_step(Some("r1"), None, false, None),
            DialogStep::Open { fresh: true }
        );
    }

    #[test]
    fn the_dialog_stays_while_it_shows_the_pending_question() {
        assert_eq!(
            dialog_step(Some("r1"), Some("r1"), true, None),
            DialogStep::Keep
        );
    }

    #[test]
    fn a_dialog_another_dialog_closed_opens_again_with_its_form() {
        assert_eq!(
            dialog_step(Some("r1"), Some("r1"), false, None),
            DialogStep::Open { fresh: false }
        );
    }

    #[test]
    fn the_dialog_closes_when_the_question_goes() {
        assert_eq!(dialog_step(None, Some("r1"), true, None), DialogStep::Close);
        assert_eq!(
            dialog_step(None, Some("r1"), false, None),
            DialogStep::Close,
            "a kept form"
        );
        assert_eq!(
            dialog_step(None, None, false, None),
            DialogStep::Keep,
            "nothing"
        );
    }

    #[test]
    fn the_dialog_stays_shut_for_the_question_the_user_answered() {
        assert_eq!(
            dialog_step(Some("r1"), None, false, Some("r1")),
            DialogStep::Keep
        );
    }

    #[test]
    fn a_newer_question_gets_a_fresh_form() {
        assert_eq!(
            dialog_step(Some("r2"), Some("r1"), true, None),
            DialogStep::Open { fresh: true }
        );
        assert_eq!(
            dialog_step(Some("r2"), None, false, Some("r1")),
            DialogStep::Open { fresh: true },
            "after an answer"
        );
    }
}
