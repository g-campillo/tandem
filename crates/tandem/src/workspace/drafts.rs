//! The unsent message of each conversation: its text and attachments, kept while another
//! conversation shows. Drafts live in memory only and are gone when Tandem quits.
use std::collections::HashMap;
use tandem_core::chat::Attachment;

/// A conversation: its project key (the root as `ConversationLink::project` has it) and its
/// task id.
pub(crate) type DraftKey = (String, String);

/// What the message box holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Draft {
    pub(crate) text: String,
    pub(crate) attachments: Vec<Attachment>,
}

impl Draft {
    /// Whether the draft has no text and no attachments.
    pub(crate) fn is_empty(&self) -> bool {
        self.text.is_empty() && self.attachments.is_empty()
    }
}

/// The drafts of the conversations that do not show.
#[derive(Default)]
pub(crate) struct Drafts(HashMap<DraftKey, Draft>);

impl Drafts {
    /// The message box moves from conversation `outgoing`, whose draft is `draft`, to
    /// `incoming`. Keeps `draft` for `outgoing` (an empty one forgets its earlier draft) and
    /// takes out the draft of `incoming`, empty when it has none. `None` when both are the
    /// same conversation: the box stays as it is.
    pub(crate) fn switch(
        &mut self,
        outgoing: Option<DraftKey>,
        draft: Draft,
        incoming: Option<DraftKey>,
    ) -> Option<Draft> {
        if outgoing == incoming {
            return None;
        }
        if let Some(key) = outgoing {
            if draft.is_empty() {
                self.0.remove(&key);
            } else {
                self.0.insert(key, draft);
            }
        }
        Some(
            incoming
                .and_then(|key| self.0.remove(&key))
                .unwrap_or_default(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Draft, DraftKey, Drafts};
    use tandem_core::chat::{Attachment, AttachmentKind};

    fn key(project: &str, task: &str) -> DraftKey {
        (project.to_owned(), task.to_owned())
    }

    fn text(text: &str) -> Draft {
        Draft {
            text: text.to_owned(),
            attachments: Vec::new(),
        }
    }

    #[test]
    fn a_switch_keeps_the_outgoing_draft_and_gives_the_incoming_one_its_own() {
        let mut drafts = Drafts::default();
        let incoming = drafts.switch(Some(key("/p", "a")), text("first"), Some(key("/p", "b")));
        assert_eq!(incoming, Some(Draft::default()));
        let incoming = drafts.switch(Some(key("/p", "b")), text("second"), Some(key("/p", "a")));
        assert_eq!(incoming, Some(text("first")));
    }

    #[test]
    fn attachments_travel_with_the_text() {
        let mut drafts = Drafts::default();
        let draft = Draft {
            text: "see this".to_owned(),
            attachments: vec![Attachment {
                path: "/tmp/a.txt".into(),
                kind: AttachmentKind::Text,
            }],
        };
        drafts.switch(Some(key("/p", "a")), draft.clone(), Some(key("/p", "b")));
        let incoming = drafts.switch(Some(key("/p", "b")), Draft::default(), Some(key("/p", "a")));
        assert_eq!(incoming, Some(draft));
    }

    #[test]
    fn the_same_conversation_leaves_the_message_box_alone() {
        let mut drafts = Drafts::default();
        drafts.switch(Some(key("/p", "b")), text("kept"), Some(key("/p", "a")));
        let incoming = drafts.switch(Some(key("/p", "a")), text("typed"), Some(key("/p", "a")));
        assert_eq!(incoming, None);
        assert_eq!(drafts.0.len(), 1);
        assert_eq!(drafts.0.get(&key("/p", "b")), Some(&text("kept")));
    }

    #[test]
    fn an_empty_draft_forgets_the_earlier_one() {
        let mut drafts = Drafts::default();
        drafts.switch(Some(key("/p", "a")), text("old"), Some(key("/p", "b")));
        let incoming = drafts.switch(Some(key("/p", "b")), Draft::default(), Some(key("/p", "a")));
        assert_eq!(incoming, Some(text("old")));
        drafts.switch(Some(key("/p", "a")), Draft::default(), Some(key("/p", "b")));
        let incoming = drafts.switch(Some(key("/p", "b")), Draft::default(), Some(key("/p", "a")));
        assert_eq!(incoming, Some(Draft::default()));
        assert!(drafts.0.is_empty());
    }

    #[test]
    fn showing_no_conversation_keeps_the_draft_and_empties_the_box() {
        let mut drafts = Drafts::default();
        let incoming = drafts.switch(Some(key("/p", "a")), text("x"), None);
        assert_eq!(incoming, Some(Draft::default()));
        assert_eq!(drafts.0.get(&key("/p", "a")), Some(&text("x")));
    }

    #[test]
    fn text_typed_with_no_conversation_shown_is_dropped() {
        let mut drafts = Drafts::default();
        drafts.switch(Some(key("/p", "a")), text("kept"), None);
        let incoming = drafts.switch(None, text("stray"), Some(key("/p", "a")));
        assert_eq!(incoming, Some(text("kept")));
        assert!(drafts.0.is_empty());
    }

    #[test]
    fn the_same_task_id_in_two_projects_keeps_two_drafts() {
        let mut drafts = Drafts::default();
        drafts.switch(Some(key("/p", "a")), text("in p"), Some(key("/q", "a")));
        let incoming = drafts.switch(Some(key("/q", "a")), text("in q"), Some(key("/p", "a")));
        assert_eq!(incoming, Some(text("in p")));
        let incoming = drafts.switch(Some(key("/p", "a")), Draft::default(), Some(key("/q", "a")));
        assert_eq!(incoming, Some(text("in q")));
    }
}
