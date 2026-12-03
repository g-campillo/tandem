//! Pure decisions of the message box: its attachments, its lists and its queue edits.
use std::ops::Range;
use std::path::{Path, PathBuf};
use tandem_claude::SlashCommand;
use tandem_core::attachment::{MAX_ATTACHMENTS, TOO_MANY};
use tandem_core::chat::Attachment;
use tandem_core::edit::fuzzy::fuzzy_match;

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

/// What the list completes, found at the cursor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trigger {
    /// `/name` at the very start of the message. `range` runs from the slash to the end
    /// of the word; `query` is the text between the slash and the cursor.
    Command { range: Range<usize>, query: String },
    /// `@` and what follows. `range` runs from the `@` to the end of the word; `query`
    /// is the text between the `@` and the cursor.
    File { range: Range<usize>, query: String },
}

/// The trigger at byte offset `cursor` of `text`. `anchor` is the `@` of the list on
/// screen, which keeps a path query with spaces open.
pub fn trigger_at(text: &str, cursor: usize, anchor: Option<usize>) -> Option<Trigger> {
    if !text.is_char_boundary(cursor) {
        return None;
    }
    let end = text[cursor..]
        .find(char::is_whitespace)
        .map_or(text.len(), |offset| cursor + offset);
    if text.starts_with('/') && cursor >= 1 && !text[1..cursor].contains(char::is_whitespace) {
        return Some(Trigger::Command {
            range: 0..end,
            query: text[1..cursor].to_owned(),
        });
    }
    let file = |start: usize| Trigger::File {
        range: start..end,
        query: text[start + 1..cursor].to_owned(),
    };
    if let Some(anchor) = anchor.filter(|&anchor| anchor_holds(text, anchor, cursor)) {
        return Some(file(anchor));
    }
    let start = text[..cursor]
        .char_indices()
        .rev()
        .find(|(_, character)| character.is_whitespace())
        .map_or(0, |(index, character)| index + character.len_utf8());
    text[start..cursor].starts_with('@').then(|| file(start))
}

/// Whether the `@` at `anchor` still starts the query that ends at `cursor`: the query
/// stays on one line, and only a path may hold spaces.
fn anchor_holds(text: &str, anchor: usize, cursor: usize) -> bool {
    if anchor >= cursor || !text.get(anchor..).is_some_and(|rest| rest.starts_with('@')) {
        return false;
    }
    let query = &text[anchor + 1..cursor];
    !query.contains('\n') && (query.starts_with(['/', '~']) || !query.contains(char::is_whitespace))
}

/// One row of the command list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandRow {
    pub name: String,
    pub hint: String,
    pub description: String,
    /// The matched byte ranges of `name` (empty for an alias match or an empty query).
    pub matches: Vec<Range<usize>>,
}

/// The commands that match `query`: all of them by name for an empty query, else those
/// whose name or an alias fuzzy-matches (`tandem_core::edit::fuzzy::fuzzy_match`), best
/// score first, then by name.
pub fn command_rows(commands: &[SlashCommand], query: &str) -> Vec<CommandRow> {
    let mut ranked: Vec<(i32, CommandRow)> = commands
        .iter()
        .filter_map(|command| {
            let by_name = fuzzy_match(query, &command.name);
            let by_alias = command
                .aliases
                .iter()
                .filter_map(|alias| fuzzy_match(query, alias))
                .map(|found| found.score)
                .max();
            let score = by_name.as_ref().map(|found| found.score).max(by_alias)?;
            Some((
                score,
                CommandRow {
                    name: command.name.clone(),
                    hint: command.argument_hint.clone(),
                    description: command.description.clone(),
                    matches: by_name.map(|found| found.ranges).unwrap_or_default(),
                },
            ))
        })
        .collect();
    ranked.sort_by(|(score, row), (other_score, other_row)| {
        other_score
            .cmp(score)
            .then_with(|| row.name.cmp(&other_row.name))
    });
    ranked.into_iter().map(|(_, row)| row).collect()
}

/// A path typed after `@`: the folder to list and the start of the name in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathQuery {
    /// The folder as typed, ending with "/" ("~/src/", "/", "/Users/").
    pub typed_dir: String,
    /// The folder to list, with "~" expanded.
    pub dir: PathBuf,
    pub prefix: String,
}

/// `None` for a bare word, which searches the project instead.
pub fn path_query(query: &str, home: &Path) -> Option<PathQuery> {
    let under_home = if query == "~" {
        Some("")
    } else {
        query.strip_prefix("~/")
    };
    if let Some(rest) = under_home {
        let (folder, prefix) = rest.rsplit_once('/').unwrap_or(("", rest));
        let typed_dir = if folder.is_empty() {
            "~/".to_owned()
        } else {
            format!("~/{folder}/")
        };
        return Some(PathQuery {
            typed_dir,
            dir: home.join(folder),
            prefix: prefix.to_owned(),
        });
    }
    if !query.starts_with('/') {
        return None;
    }
    let slash = query.rfind('/')?;
    Some(PathQuery {
        typed_dir: query[..=slash].to_owned(),
        dir: PathBuf::from(if slash == 0 { "/" } else { &query[..slash] }),
        prefix: query[slash + 1..].to_owned(),
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirEntryFacts {
    pub name: String,
    pub is_dir: bool,
}

/// The most entries `list_dir` reads and `path_rows` returns.
pub const MAX_DIR_ENTRIES: usize = 5_000;
pub const MAX_PATH_ROWS: usize = 200;

/// The entries of `dir` (a symlink counts as what it points to; entries whose name is
/// not UTF-8 or whose kind cannot be read are skipped).
pub fn list_dir(dir: &Path) -> std::io::Result<Vec<DirEntryFacts>> {
    Ok(std::fs::read_dir(dir)?
        .take(MAX_DIR_ENTRIES)
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let name = entry.file_name().into_string().ok()?;
            let file_type = entry.file_type().ok()?;
            let is_dir = if file_type.is_symlink() {
                std::fs::metadata(entry.path()).ok()?.is_dir()
            } else {
                file_type.is_dir()
            };
            Some(DirEntryFacts { name, is_dir })
        })
        .collect())
}

/// The entries whose name starts with `prefix`, ignoring case; hidden ones only when
/// `prefix` starts with "."; folders first, then by name ignoring case.
pub fn path_rows(entries: &[DirEntryFacts], prefix: &str) -> Vec<DirEntryFacts> {
    let wanted = prefix.to_lowercase();
    let show_hidden = prefix.starts_with('.');
    let mut rows: Vec<DirEntryFacts> = entries
        .iter()
        .filter(|entry| {
            (show_hidden || !entry.name.starts_with('.'))
                && entry.name.to_lowercase().starts_with(&wanted)
        })
        .cloned()
        .collect();
    rows.sort_by_cached_key(|entry| (!entry.is_dir, entry.name.to_lowercase()));
    rows.truncate(MAX_PATH_ROWS);
    rows
}

/// An edit of the message: replace `range` with `text`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replacement {
    pub range: Range<usize>,
    pub text: String,
}

/// Picking command `name`: "/name " in place of the trigger.
pub fn accept_command(range: Range<usize>, name: &str) -> Replacement {
    Replacement {
        range,
        text: format!("/{name} "),
    }
}

/// Picking folder `name`: "@<typed_dir><name>/" in place of the trigger; the list stays open.
pub fn accept_dir(range: Range<usize>, typed_dir: &str, name: &str) -> Replacement {
    Replacement {
        range,
        text: format!("@{typed_dir}{name}/"),
    }
}

/// Picking a file: the trigger goes away, and with it one space after it when it starts the
/// message or follows whitespace, so no double space is left.
pub fn remove_token(text: &str, range: Range<usize>) -> Replacement {
    let starts_word = text[..range.start]
        .chars()
        .next_back()
        .is_none_or(char::is_whitespace);
    let end = if starts_word && text[range.end..].starts_with(' ') {
        range.end + 1
    } else {
        range.end
    };
    Replacement {
        range: range.start..end,
        text: String::new(),
    }
}

/// A key the open list may take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListKey {
    Up,
    Down,
    Accept,
    Close,
}

/// Whether the open list takes `key`: Close always, the others only with rows to pick.
pub fn list_takes(key: ListKey, has_rows: bool) -> bool {
    key == ListKey::Close || has_rows
}

/// The message box after a click on the queued message `queued`: the message, then on a
/// line of its own the draft that was there, unless it was blank.
pub fn merge_draft(queued: &str, draft: &str) -> String {
    if draft.trim().is_empty() {
        queued.to_owned()
    } else {
        format!("{queued}\n{draft}")
    }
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
    fn command(name: &str, hint: &str, aliases: &[&str]) -> SlashCommand {
        SlashCommand {
            name: name.to_owned(),
            description: format!("{name} description"),
            argument_hint: hint.to_owned(),
            aliases: aliases.iter().map(|alias| (*alias).to_owned()).collect(),
        }
    }

    fn some_commands() -> Vec<SlashCommand> {
        vec![
            command("security-review", "", &[]),
            command("review", "", &["pr-review"]),
            command("compact", "<instructions>", &[]),
            command("pr-comments", "", &[]),
        ]
    }

    fn names(rows: &[CommandRow]) -> Vec<&str> {
        rows.iter().map(|row| row.name.as_str()).collect()
    }

    fn command_trigger(range: Range<usize>, query: &str) -> Option<Trigger> {
        Some(Trigger::Command {
            range,
            query: query.to_owned(),
        })
    }

    fn file_trigger(range: Range<usize>, query: &str) -> Option<Trigger> {
        Some(Trigger::File {
            range,
            query: query.to_owned(),
        })
    }

    #[test]
    fn a_slash_at_the_start_opens_the_command_list_up_to_the_end_of_the_word() {
        assert_eq!(trigger_at("/re", 3, None), command_trigger(0..3, "re"));
        assert_eq!(
            trigger_at("/review now", 3, None),
            command_trigger(0..7, "re")
        );
        assert_eq!(trigger_at("/", 1, None), command_trigger(0..1, ""));
    }

    #[test]
    fn a_slash_after_a_space_or_past_the_first_word_opens_nothing() {
        assert_eq!(trigger_at("/a b", 4, None), None);
        assert_eq!(trigger_at(" /a", 3, None), None);
        assert_eq!(trigger_at("/re", 0, None), None);
    }

    #[test]
    fn an_at_sign_that_starts_a_word_opens_the_file_list() {
        assert_eq!(
            trigger_at("see @src/ma", 11, None),
            file_trigger(4..11, "src/ma")
        );
        assert_eq!(trigger_at("@", 1, None), file_trigger(0..1, ""));
        assert_eq!(trigger_at("me@x.com", 8, None), None);
    }

    #[test]
    fn offsets_are_bytes_and_a_cursor_off_a_char_boundary_or_past_the_end_opens_nothing() {
        assert_eq!(trigger_at("é @a", 5, None), file_trigger(3..5, "a"));
        assert_eq!(trigger_at("é @a", 1, None), None);
        assert_eq!(trigger_at("@a", 3, None), None);
    }

    #[test]
    fn a_cursor_inside_a_word_extends_the_range_to_the_end_of_the_word() {
        assert_eq!(
            trigger_at("see @src/main.rs now", 8, None),
            file_trigger(4..16, "src")
        );
        assert_eq!(
            trigger_at("see @src/main.rs\nnow", 8, None),
            file_trigger(4..16, "src")
        );
    }

    #[test]
    fn the_anchor_keeps_a_path_with_spaces_open() {
        let text = "@~/My Folder/a";
        assert_eq!(
            trigger_at(text, 14, Some(0)),
            file_trigger(0..14, "~/My Folder/a")
        );
        assert_eq!(trigger_at(text, 14, None), None);
        assert_eq!(trigger_at("x~/My Folder/a", 14, Some(0)), None);
    }

    #[test]
    fn the_anchor_does_not_hold_a_bare_word_with_spaces_or_a_new_line() {
        assert_eq!(trigger_at("@ab cd", 6, Some(0)), None);
        assert_eq!(trigger_at("@ab @cd", 7, Some(0)), file_trigger(4..7, "cd"));
        assert_eq!(trigger_at("@~/a\nb", 6, Some(0)), None);
    }

    #[test]
    fn an_empty_query_lists_every_command_by_name() {
        let rows = command_rows(&some_commands(), "");
        assert_eq!(
            names(&rows),
            vec!["compact", "pr-comments", "review", "security-review"]
        );
        assert!(rows.iter().all(|row| row.matches.is_empty()));
        assert_eq!(
            rows[0],
            CommandRow {
                name: "compact".to_owned(),
                hint: "<instructions>".to_owned(),
                description: "compact description".to_owned(),
                matches: Vec::new(),
            }
        );
    }

    #[test]
    fn a_query_ranks_the_best_name_match_first_with_its_matched_ranges() {
        let rows = command_rows(&some_commands(), "rev");
        assert_eq!(names(&rows), vec!["review", "security-review"]);
        assert_eq!(rows[0].matches, vec![0..3]);
        assert_eq!(rows[1].matches, vec![9..12]);
    }

    #[test]
    fn an_alias_match_lists_the_command_without_matched_ranges() {
        let rows = command_rows(&some_commands(), "pr-r");
        assert_eq!(names(&rows), vec!["review"]);
        assert!(rows[0].matches.is_empty());
    }

    #[test]
    fn a_query_that_matches_nothing_lists_nothing() {
        assert!(command_rows(&some_commands(), "zzz").is_empty());
    }

    fn path(typed_dir: &str, dir: &Path, prefix: &str) -> Option<PathQuery> {
        Some(PathQuery {
            typed_dir: typed_dir.to_owned(),
            dir: dir.to_path_buf(),
            prefix: prefix.to_owned(),
        })
    }

    #[test]
    fn a_tilde_path_lists_a_folder_under_home() {
        let home = Path::new("/Users/me");
        assert_eq!(path_query("~", home), path("~/", home, ""));
        assert_eq!(path_query("~/", home), path("~/", home, ""));
        assert_eq!(path_query("~/Doc", home), path("~/", home, "Doc"));
        assert_eq!(
            path_query("~/a/b", home),
            path("~/a/", &home.join("a"), "b")
        );
    }

    #[test]
    fn an_absolute_path_lists_its_folder() {
        let home = Path::new("/Users/me");
        assert_eq!(path_query("/", home), path("/", Path::new("/"), ""));
        assert_eq!(
            path_query("/Users/x/pr", home),
            path("/Users/x/", Path::new("/Users/x"), "pr")
        );
    }

    #[test]
    fn a_bare_word_or_another_users_home_is_not_a_path() {
        let home = Path::new("/Users/me");
        assert_eq!(path_query("~user/x", home), None);
        assert_eq!(path_query("src/ma", home), None);
        assert_eq!(path_query("", home), None);
    }

    fn entry(name: &str, is_dir: bool) -> DirEntryFacts {
        DirEntryFacts {
            name: name.to_owned(),
            is_dir,
        }
    }

    #[test]
    fn path_rows_match_the_prefix_ignoring_case_with_folders_first() {
        let entries = vec![
            entry("readme.md", false),
            entry("Src", true),
            entry("Release", true),
            entry("rust.toml", false),
            entry("lib", true),
        ];
        assert_eq!(
            path_rows(&entries, "R"),
            vec![
                entry("Release", true),
                entry("readme.md", false),
                entry("rust.toml", false),
            ]
        );
        assert_eq!(
            path_rows(&entries, ""),
            vec![
                entry("lib", true),
                entry("Release", true),
                entry("Src", true),
                entry("readme.md", false),
                entry("rust.toml", false),
            ]
        );
    }

    #[test]
    fn hidden_entries_show_only_for_a_prefix_that_starts_with_a_dot() {
        let entries = vec![
            entry(".git", true),
            entry(".env", false),
            entry("src", true),
        ];
        assert_eq!(path_rows(&entries, ""), vec![entry("src", true)]);
        assert_eq!(
            path_rows(&entries, "."),
            vec![entry(".git", true), entry(".env", false)]
        );
        assert_eq!(path_rows(&entries, ".E"), vec![entry(".env", false)]);
    }

    #[test]
    fn path_rows_stop_at_the_cap() {
        let entries: Vec<DirEntryFacts> = (0..MAX_PATH_ROWS + 50)
            .map(|index| entry(&format!("f{index:04}"), false))
            .collect();
        let rows = path_rows(&entries, "f");
        assert_eq!(rows.len(), MAX_PATH_ROWS);
        assert_eq!(rows[0], entry("f0000", false));
    }

    #[cfg(unix)]
    #[test]
    fn list_dir_counts_a_symlink_to_a_folder_as_a_folder() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("notes.txt"), "hi").unwrap();
        std::fs::create_dir(dir.path().join("src")).unwrap();
        std::os::unix::fs::symlink(dir.path().join("src"), dir.path().join("link")).unwrap();
        std::os::unix::fs::symlink(dir.path().join("gone"), dir.path().join("broken")).unwrap();
        let mut entries = list_dir(dir.path()).unwrap();
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        assert_eq!(
            entries,
            vec![
                entry("link", true),
                entry("notes.txt", false),
                entry("src", true),
            ]
        );
    }

    #[test]
    fn list_dir_of_a_missing_folder_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert!(list_dir(&dir.path().join("missing")).is_err());
    }

    #[test]
    fn picking_a_command_writes_it_with_a_space_after() {
        assert_eq!(
            accept_command(0..3, "review"),
            Replacement {
                range: 0..3,
                text: "/review ".to_owned(),
            }
        );
    }

    #[test]
    fn picking_a_folder_writes_its_path_with_a_slash_after() {
        assert_eq!(
            accept_dir(4..9, "~/", "src"),
            Replacement {
                range: 4..9,
                text: "@~/src/".to_owned(),
            }
        );
    }

    #[test]
    fn picking_a_file_removes_the_token_and_one_space_after_it() {
        let removal = |range: Range<usize>| Replacement {
            range,
            text: String::new(),
        };
        assert_eq!(remove_token("see @a.rs now", 4..9), removal(4..10));
        assert_eq!(remove_token("see @a.rs", 4..9), removal(4..9));
        assert_eq!(remove_token("@a.rs now", 0..5), removal(0..6));
        assert_eq!(remove_token("x@a.rs now", 1..6), removal(1..6));
        assert_eq!(remove_token("see @a.rs\nnow", 4..9), removal(4..9));
    }

    #[test]
    fn a_queued_message_takes_a_blank_draft_s_place() {
        assert_eq!(merge_draft("Add tests", ""), "Add tests");
        assert_eq!(merge_draft("Add tests", " \n "), "Add tests");
    }

    #[test]
    fn a_queued_message_goes_above_the_draft() {
        assert_eq!(merge_draft("Add tests", "and docs"), "Add tests\nand docs");
    }

    #[test]
    fn the_list_takes_close_always_and_the_other_keys_only_with_rows() {
        for key in [ListKey::Up, ListKey::Down, ListKey::Accept] {
            assert!(list_takes(key, true));
            assert!(!list_takes(key, false));
        }
        assert!(list_takes(ListKey::Close, true));
        assert!(list_takes(ListKey::Close, false));
    }
}
