//! Pure decisions of the message box: its attachments, its lists and its queue edits.
use std::path::Path;
use tandem_core::attachment::{MAX_ATTACHMENTS, TOO_MANY};
use tandem_core::chat::Attachment;

/// The draft's attachments after adding `checked` (each a checked file or the sentence
/// that says why it cannot be attached): a path already attached is skipped, at most
/// `MAX_ATTACHMENTS` are kept, and the problems come back to show, `TOO_MANY` once.
pub fn add_attachments(
    existing: &[Attachment],
    checked: Vec<Result<Attachment, String>>,
) -> (Vec<Attachment>, Vec<String>) {
    let mut attachments = existing.to_vec();
    let mut problems = Vec::new();
    let mut too_many = false;
    for result in checked {
        match result {
            Ok(attachment) if attachments.iter().any(|kept| kept.path == attachment.path) => {}
            Ok(_) if attachments.len() >= MAX_ATTACHMENTS => {
                if !too_many {
                    too_many = true;
                    problems.push(TOO_MANY.to_owned());
                }
            }
            Ok(attachment) => attachments.push(attachment),
            Err(problem) => problems.push(problem),
        }
    }
    (attachments, problems)
}

/// The name a chip shows: the file name, or the whole path when it has none.
pub fn chip_label(path: &str) -> String {
    Path::new(path).file_name().map_or_else(
        || path.to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use tandem_core::chat::AttachmentKind;

    fn text_file(path: &str) -> Attachment {
        Attachment {
            path: path.to_owned(),
            kind: AttachmentKind::Text,
        }
    }

    /// `count` text files named `/f<n>`, the first `/f{from}`.
    fn files(from: usize, count: usize) -> Vec<Attachment> {
        (from..from + count)
            .map(|index| text_file(&format!("/f{index}")))
            .collect()
    }

    #[test]
    fn added_files_go_after_the_attached_ones_in_order_and_one_already_attached_is_skipped() {
        let existing = vec![text_file("/a.rs")];
        let checked = vec![
            Ok(text_file("/b.rs")),
            Ok(text_file("/a.rs")),
            Ok(text_file("/c.rs")),
            Ok(text_file("/b.rs")),
        ];
        let (attachments, problems) = add_attachments(&existing, checked);
        assert_eq!(
            attachments,
            vec![text_file("/a.rs"), text_file("/b.rs"), text_file("/c.rs")]
        );
        assert!(problems.is_empty());
    }

    #[test]
    fn adding_three_files_to_nine_keeps_ten_and_says_so_once() {
        let existing = files(0, 9);
        let checked = files(9, 3).into_iter().map(Ok).collect();
        let (attachments, problems) = add_attachments(&existing, checked);
        assert_eq!(attachments, files(0, 10));
        assert_eq!(problems, vec![TOO_MANY.to_owned()]);
    }

    #[test]
    fn check_errors_come_back_in_order() {
        let checked = vec![
            Err("Could not attach src: it is a folder.".to_owned()),
            Ok(text_file("/a.rs")),
            Err("Could not attach a.zip: Claude reads only text files, PNG, JPEG, GIF and WebP images, and PDFs.".to_owned()),
        ];
        let (attachments, problems) = add_attachments(&[], checked);
        assert_eq!(attachments, vec![text_file("/a.rs")]);
        assert_eq!(
            problems,
            vec![
                "Could not attach src: it is a folder.".to_owned(),
                "Could not attach a.zip: Claude reads only text files, PNG, JPEG, GIF and WebP images, and PDFs.".to_owned(),
            ]
        );
    }

    #[test]
    fn a_chip_shows_the_file_name_or_the_whole_path_when_it_has_none() {
        assert_eq!(chip_label("/a/b/c.rs"), "c.rs");
        assert_eq!(chip_label("/"), "/");
    }
}
