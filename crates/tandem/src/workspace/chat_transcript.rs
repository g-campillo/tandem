//! The transcript as a list that lays out only the rows on screen: the rows worked out at
//! the conversation's last change, and the list's scroll position, measured heights and
//! following of its end. Kept free of drawing, so it is tested without a window.

use super::chat_timeline::changed_rows;
use gpui_kit::{FollowMode, ListAlignment, ListState, px};
use std::rc::Rc;

/// How far past the top and the bottom of the view rows are laid out ahead, in pixels, so
/// a quick wheel turn does not show them blank.
const OVERDRAW: f32 = 1000.;

/// The rows of a transcript (`R`: a row of the chat, or a line of a subagent's view) and
/// the list that shows them.
pub(super) struct Transcript<R> {
    /// Where the list is scrolled, the heights it measured and whether it follows its end.
    /// A row's drawing must not call its methods: the list holds it borrowed while it lays
    /// out rows.
    pub list: ListState,
    rows: Rc<[R]>,
    /// The conversation changed since the rows were worked out.
    stale: bool,
}

impl<R> Default for Transcript<R> {
    fn default() -> Self {
        let list = ListState::new(0, ListAlignment::Top, px(OVERDRAW));
        list.set_follow_mode(FollowMode::Tail);
        Transcript {
            list,
            rows: Rc::from(Vec::new()),
            stale: true,
        }
    }
}

impl<R: PartialEq> Transcript<R> {
    /// Whether the rows must be worked out again before they are drawn.
    pub fn stale(&self) -> bool {
        self.stale
    }

    /// Marks the rows out of date: the conversation changed.
    pub fn invalidate(&mut self) {
        self.stale = true;
    }

    /// Takes the rows worked out now. The list keeps the rows the two share at the start and
    /// at the end, with their heights, and lays out the others again. Where the user
    /// scrolled stays.
    pub fn set_rows(&mut self, rows: Vec<R>) {
        if let Some((range, count)) = changed_rows(&self.rows, &rows) {
            self.list.splice(range, count);
        }
        self.rows = rows.into();
        self.stale = false;
    }

    /// The rows, shared, so a row is drawn without the transcript borrowed.
    pub fn rows(&self) -> Rc<[R]> {
        self.rows.clone()
    }

    /// Forgets the rows and starts again at the end, following it: for another task or
    /// another subagent.
    pub fn restart(&mut self) {
        self.list.reset(0);
        self.list.set_follow_mode(FollowMode::Tail);
        self.rows = Rc::from(Vec::new());
        self.stale = true;
    }

    /// Goes to the end and follows it again, as after sending a message.
    pub fn follow(&self) {
        self.list.set_follow_mode(FollowMode::Tail);
    }
}

#[cfg(test)]
mod tests {
    use super::Transcript;
    use gpui_kit::px;

    #[test]
    fn a_new_transcript_is_stale_and_follows_its_end() {
        let transcript = Transcript::<u32>::default();
        assert!(transcript.stale());
        assert!(transcript.list.is_following_tail());
        assert_eq!(transcript.list.item_count(), 0);
    }

    #[test]
    fn rows_splice_into_the_list() {
        let mut transcript = Transcript::default();
        transcript.set_rows((0..50_000u32).collect());
        assert!(!transcript.stale());
        assert_eq!(transcript.list.item_count(), 50_000);

        transcript.set_rows((0..50_001).collect());
        assert_eq!(transcript.list.item_count(), 50_001);
        assert_eq!(transcript.rows().len(), 50_001);

        transcript.invalidate();
        assert!(transcript.stale());

        // As when rows merge.
        transcript.set_rows(vec![0, 1, 2]);
        assert_eq!(transcript.list.item_count(), 3);
    }

    #[test]
    fn a_transcript_scrolled_up_stays_until_told_to_follow() {
        let mut transcript = Transcript::default();
        transcript.set_rows((0..100u32).collect());
        transcript.list.scroll_by(px(-40.));
        assert!(!transcript.list.is_following_tail());

        transcript.set_rows((0..101).collect());
        assert!(
            !transcript.list.is_following_tail(),
            "new rows leave it where the user left it"
        );

        transcript.follow();
        assert!(transcript.list.is_following_tail());
    }

    #[test]
    fn restart_forgets_the_rows_and_follows_the_end_again() {
        let mut transcript = Transcript::default();
        transcript.set_rows((0..100u32).collect());
        transcript.list.scroll_by(px(-40.));

        transcript.restart();
        assert_eq!(transcript.list.item_count(), 0);
        assert!(transcript.rows().is_empty());
        assert!(transcript.stale());
        assert!(transcript.list.is_following_tail());
    }
}
