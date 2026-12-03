//! Files attached to a message to Claude: which kinds Claude can read and how large each
//! may be. The helper checks the same limits when it reads the files
//! (helper/src/attachments.mjs); change both together.
use crate::chat::{Attachment, AttachmentKind};
use std::fs;
use std::io::Read;
use std::path::Path;

pub const MAX_ATTACHMENTS: usize = 10;
pub const MAX_TEXT_BYTES: u64 = 256 * 1024;
pub const MAX_IMAGE_BYTES: u64 = 3_750_000;
pub const MAX_PDF_BYTES: u64 = 10 * 1024 * 1024;
/// How much of a file `check` reads to tell its kind.
pub const HEAD_BYTES: usize = 8 * 1024;
pub const TOO_MANY: &str = "Attach at most 10 files to one message.";

/// The kind of a file `len` bytes long that starts with `head`, or why Claude cannot be
/// given it, as the clause after "Could not attach <name>: ".
pub fn classify(len: u64, head: &[u8]) -> Result<AttachmentKind, &'static str> {
    let (kind, limit, too_large) = if image_type(head).is_some() {
        (
            AttachmentKind::Image,
            MAX_IMAGE_BYTES,
            "it is larger than 3.75 MB, the limit for an image",
        )
    } else if head.starts_with(b"%PDF-") {
        (
            AttachmentKind::Pdf,
            MAX_PDF_BYTES,
            "it is larger than 10 MB, the limit for a PDF",
        )
    } else if is_text(head) {
        (
            AttachmentKind::Text,
            MAX_TEXT_BYTES,
            "it is larger than 256 KB, the limit for a text file",
        )
    } else {
        return Err("Claude reads only text files, PNG, JPEG, GIF and WebP images, and PDFs");
    };
    if len > limit {
        Err(too_large)
    } else {
        Ok(kind)
    }
}

/// The media type of an image Claude reads, from the file's first bytes.
pub fn image_type(head: &[u8]) -> Option<&'static str> {
    if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

/// UTF-8 without NUL bytes; a character cut off at the end of `head` still counts.
fn is_text(head: &[u8]) -> bool {
    !head.contains(&0)
        && match std::str::from_utf8(head) {
            Ok(_) => true,
            Err(error) => error.error_len().is_none(),
        }
}

/// The file at the absolute `path` as an attachment, or the sentence that says why it
/// cannot be one, such as "Could not attach a.zip: Claude reads only text files, …".
pub fn check(path: &Path) -> Result<Attachment, String> {
    let name = path
        .file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy();
    let refuse = |reason: &str| format!("Could not attach {name}: {reason}.");
    if !path.is_absolute() {
        return Err(refuse("its path is not absolute"));
    }
    let Some(text) = path.to_str() else {
        return Err(refuse("its path is not valid UTF-8"));
    };
    let metadata = fs::metadata(path).map_err(|_| refuse("it cannot be read"))?;
    if metadata.is_dir() {
        return Err(refuse("it is a folder"));
    }
    if !metadata.is_file() {
        return Err(refuse("it is not a regular file"));
    }
    let mut head = Vec::with_capacity(HEAD_BYTES);
    fs::File::open(path)
        .and_then(|file| file.take(HEAD_BYTES as u64).read_to_end(&mut head))
        .map_err(|_| refuse("it cannot be read"))?;
    let kind = classify(metadata.len(), &head).map_err(refuse)?;
    Ok(Attachment {
        path: text.to_owned(),
        kind,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";

    #[test]
    fn classify_tells_images_pdfs_and_text_apart() {
        let cases: [(&[u8], AttachmentKind); 8] = [
            (PNG, AttachmentKind::Image),
            (&[0xFF, 0xD8, 0xFF, 0xE0, 0, 0x10], AttachmentKind::Image),
            (b"GIF87a\x01\0", AttachmentKind::Image),
            (b"GIF89a\x01\0", AttachmentKind::Image),
            (b"RIFF\x24\0\0\0WEBPVP8 ", AttachmentKind::Image),
            (b"%PDF-1.7\n%\xe2\xe3", AttachmentKind::Pdf),
            (b"fn main() {}\n", AttachmentKind::Text),
            ("Grüße, 世界".as_bytes(), AttachmentKind::Text),
        ];
        for (head, kind) in cases {
            assert_eq!(classify(head.len() as u64, head), Ok(kind), "{head:?}");
        }
    }

    #[test]
    fn image_type_names_the_media_type() {
        assert_eq!(image_type(PNG), Some("image/png"));
        assert_eq!(image_type(&[0xFF, 0xD8, 0xFF, 0xDB]), Some("image/jpeg"));
        assert_eq!(image_type(b"GIF89a"), Some("image/gif"));
        assert_eq!(image_type(b"RIFF\0\0\0\0WEBP"), Some("image/webp"));
        assert_eq!(image_type(b"RIFF\0\0\0\0WAVE"), None);
        assert_eq!(image_type(b"RIFF"), None);
        assert_eq!(image_type(b"%PDF-1.7"), None);
    }

    #[test]
    fn each_kind_is_accepted_at_its_limit_and_refused_one_byte_over() {
        let cases: [(&[u8], u64, AttachmentKind, &str); 3] = [
            (
                b"hello",
                MAX_TEXT_BYTES,
                AttachmentKind::Text,
                "it is larger than 256 KB, the limit for a text file",
            ),
            (
                PNG,
                MAX_IMAGE_BYTES,
                AttachmentKind::Image,
                "it is larger than 3.75 MB, the limit for an image",
            ),
            (
                b"%PDF-1.4",
                MAX_PDF_BYTES,
                AttachmentKind::Pdf,
                "it is larger than 10 MB, the limit for a PDF",
            ),
        ];
        for (head, limit, kind, too_large) in cases {
            assert_eq!(classify(limit, head), Ok(kind), "{kind:?}");
            assert_eq!(classify(limit + 1, head), Err(too_large), "{kind:?}");
        }
        assert_eq!(MAX_TEXT_BYTES, 262_144);
        assert_eq!(MAX_IMAGE_BYTES, 3_750_000);
        assert_eq!(MAX_PDF_BYTES, 10_485_760);
    }

    #[test]
    fn a_nul_byte_or_invalid_utf8_is_not_text() {
        let refused = Err("Claude reads only text files, PNG, JPEG, GIF and WebP images, and PDFs");
        assert_eq!(classify(3, b"a\0b"), refused);
        assert_eq!(classify(5, b"ab\xffcd"), refused);
        assert_eq!(classify(6, b"PK\x03\x04\0\0"), refused);
    }

    #[test]
    fn a_character_cut_at_the_end_of_the_head_is_still_text() {
        let head = "abcé".as_bytes();
        let cut = &head[..head.len() - 1];
        assert_eq!(classify(1_000, cut), Ok(AttachmentKind::Text));
    }

    #[test]
    fn an_empty_file_is_text() {
        assert_eq!(classify(0, b""), Ok(AttachmentKind::Text));
    }

    #[test]
    fn check_refuses_a_relative_path() {
        assert_eq!(
            check(Path::new("notes/a.txt")),
            Err("Could not attach a.txt: its path is not absolute.".to_owned())
        );
    }

    #[cfg(unix)]
    #[test]
    fn check_refuses_a_path_that_is_not_utf8() {
        use std::os::unix::ffi::OsStrExt;
        let path = Path::new(std::ffi::OsStr::from_bytes(b"/tmp/\xff.txt"));
        assert_eq!(
            check(path),
            Err("Could not attach \u{FFFD}.txt: its path is not valid UTF-8.".to_owned())
        );
    }

    #[test]
    fn check_refuses_a_folder_and_a_missing_file() {
        let directory = tempfile::tempdir().unwrap();
        let folder = directory.path().join("src");
        fs::create_dir(&folder).unwrap();
        assert_eq!(
            check(&folder),
            Err("Could not attach src: it is a folder.".to_owned())
        );
        assert_eq!(
            check(&directory.path().join("gone.txt")),
            Err("Could not attach gone.txt: it cannot be read.".to_owned())
        );
    }

    #[cfg(unix)]
    #[test]
    fn check_refuses_a_device() {
        assert_eq!(
            check(Path::new("/dev/null")),
            Err("Could not attach null: it is not a regular file.".to_owned())
        );
    }

    #[test]
    fn check_names_the_whole_path_when_there_is_no_file_name() {
        assert_eq!(
            check(Path::new("/")),
            Err("Could not attach /: it is a folder.".to_owned())
        );
    }

    #[test]
    fn check_attaches_a_text_file_and_an_image() {
        let directory = tempfile::tempdir().unwrap();
        let notes = directory.path().join("notes.md");
        fs::write(&notes, "# Notes\n").unwrap();
        assert_eq!(
            check(&notes),
            Ok(Attachment {
                path: notes.to_str().unwrap().to_owned(),
                kind: AttachmentKind::Text,
            })
        );
        let image = directory.path().join("shot.png");
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        bytes.resize(HEAD_BYTES * 2, 0);
        fs::write(&image, bytes).unwrap();
        assert_eq!(
            check(&image),
            Ok(Attachment {
                path: image.to_str().unwrap().to_owned(),
                kind: AttachmentKind::Image,
            })
        );
    }

    #[test]
    fn check_refuses_a_text_file_over_its_limit() {
        let directory = tempfile::tempdir().unwrap();
        let log = directory.path().join("big.log");
        fs::write(&log, "a".repeat(MAX_TEXT_BYTES as usize + 1)).unwrap();
        assert_eq!(
            check(&log),
            Err(
                "Could not attach big.log: it is larger than 256 KB, the limit for a text file."
                    .to_owned()
            )
        );
    }
}
