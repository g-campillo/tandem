//! What Tandem says when something fails: one sentence on what didn't happen, then what
//! to do next where there is something to do. The error itself goes in the notification's
//! body (`Workspace::fail`, `Shell::fail`), under the summary.

/// Opening the main window failed (New Window, or a project shown in it).
pub(crate) const OPEN_MAIN_WINDOW: &str = "Couldn’t open the main window.";
/// Opening a window of its own for a project failed.
pub(crate) const OPEN_NEW_WINDOW: &str = "Couldn’t open a new window.";
/// The system's folder picker didn't open. It gives no error to show.
pub(crate) const FOLDER_PICKER: &str =
    "Couldn’t open the folder picker. Try File → Open Folder… again.";
/// The folder picked or named didn't open as a project.
pub(crate) const OPEN_PROJECT: &str =
    "Couldn’t open the project. Check that the folder still exists and that you can read it.";
/// The conversation a project opens on couldn't be found or made.
pub(crate) const OPEN_CONVERSATIONS: &str = "Couldn’t open this project’s conversations.";
/// New Conversation failed.
pub(crate) const START_CONVERSATION: &str = "Couldn’t start a new conversation.";
/// A file didn't open in a tab.
pub(crate) const OPEN_FILE: &str = "Couldn’t open the file.";
/// Compare with Disk couldn't read the file on disk.
pub(crate) const COMPARE: &str = "Couldn’t compare the file with the one on disk.";
/// Use Disk Version couldn't read the file on disk.
pub(crate) const RELOAD: &str = "Couldn’t load the file from disk. Your draft is unchanged.";
/// A terminal's shell didn't start.
pub(crate) const START_TERMINAL: &str = "Couldn’t start the terminal.";
/// The Settings window didn't open.
pub(crate) const OPEN_SETTINGS: &str = "Couldn’t open Settings.";
/// The drafts couldn't be kept, so the window didn't close.
pub(crate) const KEEP_DRAFTS_CLOSE_WINDOW: &str = "Couldn’t keep your unsaved changes for recovery, so the window stays open. Save your files, then close it.";
/// The drafts couldn't be kept, so another project didn't open.
pub(crate) const KEEP_DRAFTS_SWITCH: &str = "Couldn’t keep your unsaved changes for recovery, so the project didn’t change. Save your files, then try again.";
/// The drafts couldn't be kept, so the tab didn't close.
pub(crate) const KEEP_DRAFTS_CLOSE_FILE: &str = "Couldn’t keep your unsaved changes for recovery, so the file stays open. Save it, then close it.";
/// The drafts couldn't be kept, so Use Disk Version didn't run.
pub(crate) const KEEP_DRAFTS_RELOAD: &str =
    "Couldn’t keep your unsaved changes for recovery, so the file wasn’t reloaded.";
/// The drafts couldn't be kept, so closing every saved tab (⌘K ⌘W) didn't close any.
pub(crate) const KEEP_DRAFTS_CLOSE_ALL: &str = "Couldn’t keep your unsaved changes for recovery, so no file was closed. Save your files, then try again.";
/// The drafts weren't backed up for recovery. The backup runs again every half second
/// while there are unsaved changes, and the notification replaces itself.
pub(crate) const BACK_UP_DRAFTS: &str =
    "Couldn’t back up your unsaved changes for recovery. Tandem keeps trying.";
/// Save Copy… failed; the draft stays in its tab.
pub(crate) const SAVE_COPY: &str = "Couldn’t save a copy. Your draft is unchanged.";
/// The empty new files didn't close before a takeover, so Claude didn't start.
pub(crate) const CLOSE_EMPTY_FILES: &str =
    "Couldn’t close the empty new files, so Claude didn’t start.";
/// A file didn't save before Claude was to start (its own failure showed already).
pub(crate) const SAVE_BEFORE_CLAUDE: &str =
    "Couldn’t save every file, so Claude didn’t start. Your changes are kept.";
/// The language server failed to run the command of an accepted completion.
pub(crate) const COMPLETION_EXTRAS: &str =
    "Couldn’t finish the completion, so its extra changes, such as an import, weren’t made.";
/// The appearance wasn't saved. The next change saves it again.
pub(crate) const SAVE_APPEARANCE: &str =
    "Couldn’t save the appearance. Tandem tries again at your next change.";
/// The panes' sizes and places weren't saved.
pub(crate) const SAVE_PANES: &str =
    "Couldn’t save the pane layout, so it resets at the next launch.";
/// The Agents sidebar's side wasn't saved.
pub(crate) const SAVE_SIDEBAR_SIDE: &str =
    "Couldn’t save the sidebar side, so it resets at the next launch.";
/// The chat's width wasn't saved.
pub(crate) const SAVE_CHAT_WIDTH: &str =
    "Couldn’t save the chat width, so it resets at the next launch.";
/// The Agents view's terminal width wasn't saved.
pub(crate) const SAVE_TERMINAL_WIDTH: &str =
    "Couldn’t save the terminal width, so it resets at the next launch.";
/// The editor settings weren't saved.
pub(crate) const SAVE_EDITOR_SETTINGS: &str =
    "Couldn’t save the editor settings, so they reset at the next launch.";
/// The snippets folder couldn't be made, so Finder didn't show it.
pub(crate) const SNIPPETS_FOLDER: &str = "Couldn’t create the snippets folder.";
/// A Settings button that shows a folder in Finder couldn't open Finder.
pub(crate) const SHOW_IN_FINDER: &str = "Couldn’t show the folder in Finder.";
/// Trusting or distrusting a language tool wasn't saved, so the tool didn't change.
pub(crate) const SAVE_TOOL_TRUST: &str =
    "Couldn’t save your choice for this language tool, so nothing changed.";
/// The message box's + button: the system's file picker didn't open. It gives no error.
pub(crate) const FILE_PICKER: &str =
    "Couldn’t open the file picker. Drag the files onto the message box instead.";
/// Show Hover: the language server failed to describe the symbol at the cursor.
pub(crate) const SYMBOL_INFO: &str = "Couldn’t get information for this symbol.";
/// The command center's symbol search (#) failed in the language server.
pub(crate) const SEARCH_SYMBOLS: &str = "Couldn’t search the project’s symbols.";
/// The language server failed to list the code actions at the cursor.
pub(crate) const QUICK_FIXES: &str = "Couldn’t get the quick fixes.";
/// Organize Imports failed in the language server.
pub(crate) const ORGANIZE_IMPORTS: &str = "Couldn’t organize the imports.";
/// The language server failed to fill in the code action the user chose.
pub(crate) const APPLY_FIX: &str = "Couldn’t apply the fix.";
/// A code action's edit from the language server didn't read as an edit.
pub(crate) const READ_SERVER_CHANGE: &str = "Couldn’t read the change the language server sent.";
/// The completion the user chose didn't fit into the text.
pub(crate) const INSERT_COMPLETION: &str = "Couldn’t insert the completion.";
/// A file of the user's own snippets didn't read; said once per distinct error.
pub(crate) const READ_SNIPPETS: &str = "Couldn’t read your snippets. Check the snippet files in the snippets folder (Settings → Editor).";
/// The language server failed to find the function at the cursor for the call hierarchy.
pub(crate) const CALL_HIERARCHY: &str = "Couldn’t show the call hierarchy.";
/// Rename Symbol failed in the language server.
pub(crate) const RENAME: &str = "Couldn’t rename the symbol.";

/// Every summary above, for the test that pins their shape.
#[cfg(test)]
pub(crate) const ALL: &[&str] = &[
    OPEN_MAIN_WINDOW,
    OPEN_NEW_WINDOW,
    FOLDER_PICKER,
    OPEN_PROJECT,
    OPEN_CONVERSATIONS,
    START_CONVERSATION,
    OPEN_FILE,
    COMPARE,
    RELOAD,
    START_TERMINAL,
    OPEN_SETTINGS,
    KEEP_DRAFTS_CLOSE_WINDOW,
    KEEP_DRAFTS_SWITCH,
    KEEP_DRAFTS_CLOSE_FILE,
    KEEP_DRAFTS_RELOAD,
    KEEP_DRAFTS_CLOSE_ALL,
    SAVE_APPEARANCE,
    SAVE_PANES,
    SAVE_SIDEBAR_SIDE,
    SAVE_CHAT_WIDTH,
    SAVE_TERMINAL_WIDTH,
    SAVE_EDITOR_SETTINGS,
    SNIPPETS_FOLDER,
    SHOW_IN_FINDER,
    SAVE_TOOL_TRUST,
    FILE_PICKER,
    SYMBOL_INFO,
    SEARCH_SYMBOLS,
    QUICK_FIXES,
    ORGANIZE_IMPORTS,
    APPLY_FIX,
    READ_SERVER_CHANGE,
    INSERT_COMPLETION,
    READ_SNIPPETS,
    CALL_HIERARCHY,
    RENAME,
    BACK_UP_DRAFTS,
    SAVE_COPY,
    CLOSE_EMPTY_FILES,
    SAVE_BEFORE_CLAUDE,
    COMPLETION_EXTRAS,
];

/// A file of the last session that didn't open again when its project opened.
pub(crate) fn restore_failed(path: &str) -> String {
    format!("Couldn’t reopen {path} from the last session.")
}

/// A lookup failed in the language server: Go to Definition, Go to Type Definition or Go to
/// Implementation. `what` is what was looked for, such as "definition".
pub(crate) fn find_failed(what: &str) -> String {
    format!("Couldn’t find the {what}.")
}

/// Format Document failed for the file `name`.
pub(crate) fn format_failed(name: &str) -> String {
    format!("Couldn’t format {name}.")
}

/// Saving the file `name` failed.
pub(crate) fn save_failed(name: &str) -> String {
    format!("Couldn’t save {name}.")
}

/// Expanding a function `name` in the call hierarchy failed in the language server.
pub(crate) fn calls_failed(name: &str) -> String {
    format!("Couldn’t list the calls of {name}.")
}

/// A notification's title and body. With a `detail` (the error), `text` is the title
/// and the detail is the body. Without one, there is no title and `text` is the body.
pub(crate) fn note_parts(text: &str, detail: Option<&str>) -> (Option<String>, String) {
    match detail {
        Some(detail) => (Some(text.to_owned()), detail.to_owned()),
        None => (None, text.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ALL, calls_failed, find_failed, format_failed, note_parts, restore_failed, save_failed,
    };
    use std::collections::HashSet;

    #[test]
    fn failure_summaries_say_what_did_not_happen() {
        for summary in ALL {
            assert!(summary.starts_with("Couldn’t "), "{summary}");
            assert!(summary.ends_with('.'), "{summary}");
            assert!(!summary.contains('\''), "{summary}");
            assert!(!summary.contains("Could not"), "{summary}");
            assert!(!summary.contains("Cannot"), "{summary}");
        }
        let distinct: HashSet<&str> = ALL.iter().copied().collect();
        assert_eq!(distinct.len(), ALL.len(), "a summary is listed twice");
    }

    #[test]
    fn note_parts_titles_the_error_with_the_summary() {
        assert_eq!(
            note_parts("Couldn’t open the file.", Some("No such file")),
            (
                Some("Couldn’t open the file.".into()),
                "No such file".into()
            )
        );
        assert_eq!(
            note_parts("Open a file first.", None),
            (None, "Open a file first.".into())
        );
    }

    #[test]
    fn named_failures_name_their_subject() {
        assert_eq!(find_failed("definition"), "Couldn’t find the definition.");
        assert_eq!(format_failed("main.rs"), "Couldn’t format main.rs.");
        assert_eq!(calls_failed("run"), "Couldn’t list the calls of run.");
        assert_eq!(save_failed("src/main.rs"), "Couldn’t save src/main.rs.");
    }

    #[test]
    fn restore_failed_names_the_file() {
        assert_eq!(
            restore_failed("src/a.rs"),
            "Couldn’t reopen src/a.rs from the last session."
        );
    }
}
