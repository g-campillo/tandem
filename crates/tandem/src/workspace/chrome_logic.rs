//! Pure decisions behind the window's chrome: the activity bar, the tabs, file icons and
//! the status bar. Kept free of GPUI so they are tested directly.
use super::chat_logic::BottomTab;
use lsp_types::DiagnosticSeverity;
use std::collections::HashSet;
use std::path::Path;

/// The label of an icon-only control with its shortcut, as its tooltip shows it:
/// `Explorer  ⇧⌘E`, or the label alone when there is no shortcut.
pub fn tooltip(label: &str, shortcut: &str) -> String {
    if shortcut.is_empty() {
        label.to_owned()
    } else {
        format!("{label}  {shortcut}")
    }
}

/// The buttons of the activity bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activity {
    Explorer,
    Search,
    Chat,
    Problems,
    Terminal,
    Settings,
}

impl Activity {
    /// The buttons at the top of the bar, in order. Settings sits at the bottom.
    pub const TOP: [Activity; 5] = [
        Activity::Explorer,
        Activity::Search,
        Activity::Chat,
        Activity::Problems,
        Activity::Terminal,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Activity::Explorer => "Explorer",
            Activity::Search => "Search",
            Activity::Chat => "Chat",
            Activity::Problems => "Problems",
            Activity::Terminal => "Terminal",
            Activity::Settings => "Settings",
        }
    }

    /// The title of the registry command whose shortcut the button's tooltip shows.
    pub fn command(self) -> &'static str {
        match self {
            Activity::Explorer => "Show Explorer",
            Activity::Search => "Search Project…",
            Activity::Chat => "Toggle Chat",
            Activity::Problems => "Show Problems",
            Activity::Terminal => "Toggle Terminal",
            Activity::Settings => "Settings…",
        }
    }
}

/// What the window is showing, as far as the activity bar cares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    /// The file explorer pane is on screen.
    pub explorer: bool,
    /// The explorer pane is on its project search, not on the file tree.
    pub searching: bool,
    pub chat: bool,
    pub bottom: Option<BottomTab>,
    pub settings: bool,
}

/// Whether `activity` is drawn as active: what it opens is on screen.
pub fn activity_selected(activity: Activity, shown: Shown) -> bool {
    match activity {
        Activity::Explorer => shown.explorer && !shown.searching,
        Activity::Search => shown.explorer && shown.searching,
        Activity::Chat => shown.chat,
        Activity::Problems => shown.bottom == Some(BottomTab::Problems),
        Activity::Terminal => shown.bottom == Some(BottomTab::Terminal),
        Activity::Settings => shown.settings,
    }
}

/// The kinds of file icon Tandem draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileIcon {
    Code,
    Data,
    Config,
    Text,
    Script,
    Lock,
    Image,
    Plain,
}

/// The icon of the file at `path`, chosen by its name and extension.
pub fn file_icon(path: &str) -> FileIcon {
    let name = Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(path)
        .to_lowercase();
    if name.ends_with(".lock") || name.ends_with("-lock.json") || name.ends_with("-lock.yaml") {
        return FileIcon::Lock;
    }
    let extension = name.rsplit_once('.').map_or("", |(_, extension)| extension);
    match extension {
        "rs" | "py" | "pyi" | "go" | "ts" | "tsx" | "mts" | "cts" | "js" | "jsx" | "mjs"
        | "cjs" | "java" | "c" | "h" | "cc" | "cpp" | "hpp" | "swift" | "kt" | "rb" | "php"
        | "cs" | "vue" | "svelte" | "html" | "htm" | "css" | "scss" | "less" | "xml" | "sql" => {
            FileIcon::Code
        }
        "json" | "jsonc" | "jsonl" | "csv" => FileIcon::Data,
        "toml" | "yaml" | "yml" | "ini" | "cfg" | "conf" | "env" | "plist" => FileIcon::Config,
        "md" | "markdown" | "txt" | "rst" => FileIcon::Text,
        "sh" | "bash" | "zsh" | "fish" => FileIcon::Script,
        "png" | "jpg" | "jpeg" | "gif" | "svg" | "webp" | "ico" | "icns" => FileIcon::Image,
        _ => FileIcon::Plain,
    }
}

/// The label of each open tab: the file's name, and for files that share a name also the
/// folder each is in (`mod.rs — hover`), so that every tab can be told apart.
pub fn tab_labels(paths: &[&str]) -> Vec<String> {
    let name = |path: &str| path.rsplit('/').next().unwrap_or(path).to_owned();
    paths
        .iter()
        .map(|path| {
            let own = name(path);
            let shared = paths.iter().filter(|other| name(other) == own).count() > 1;
            match path.rsplit_once('/') {
                Some((folder, _)) if shared => format!("{own} — {}", name(folder)),
                _ => own,
            }
        })
        .collect()
}

/// A tab's accessible name: its path, and its state when it is saving or has unsaved
/// changes.
pub fn tab_name(path: &str, dirty: bool, saving: bool) -> String {
    match (saving, dirty) {
        (true, _) => format!("{path}, saving"),
        (false, true) => format!("{path}, unsaved changes"),
        (false, false) => path.to_owned(),
    }
}

/// The rows of the file tree, at most `cap`: the files whose path holds `query` (any
/// case), or with no query the folders and files under the `expanded` folders. Each
/// row is (path, name, depth, is_folder). `total` counts the rows there would be
/// without the cap.
pub struct TreeRows {
    pub rows: Vec<(String, String, usize, bool)>,
    pub total: usize,
}

/// The rows of the file tree for the project's `files`, in their order; see [`TreeRows`].
pub fn tree_rows(
    files: &[String],
    expanded: &HashSet<String>,
    query: &str,
    cap: usize,
) -> TreeRows {
    let query = query.to_lowercase();
    let mut rows = Vec::new();
    let mut total = 0;
    if !query.is_empty() {
        for path in files
            .iter()
            .filter(|path| path.to_lowercase().contains(&query))
        {
            if total < cap {
                rows.push((path.clone(), path.clone(), 0, false));
            }
            total += 1;
        }
        return TreeRows { rows, total };
    }
    let mut seen = HashSet::new();
    for path in files {
        let parts: Vec<_> = path.split('/').collect();
        let mut prefix = String::new();
        for (depth, part) in parts.iter().enumerate() {
            if depth > 0 {
                prefix.push('/');
            }
            prefix.push_str(part);
            let directory = depth + 1 < parts.len();
            // Most prefixes repeat, so look before cloning one into `seen`.
            if !seen.contains(&prefix) {
                seen.insert(prefix.clone());
                if total < cap {
                    rows.push((prefix.clone(), part.to_string(), depth, directory));
                }
                total += 1;
            }
            if directory && !expanded.contains(&prefix) {
                break;
            }
        }
    }
    TreeRows { rows, total }
}

/// The line under the file tree's rows, when there is one to show.
pub fn tree_footer(shown: usize, total: usize, query: &str) -> Option<String> {
    if !query.is_empty() && total == 0 {
        Some(format!("No files match “{query}”"))
    } else if total > shown {
        Some(format!(
            "Showing the first {shown} of {total}. Type to narrow."
        ))
    } else {
        None
    }
}

/// How many errors and warnings the language tools report for the open file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProblemCounts {
    pub errors: usize,
    pub warnings: usize,
}

/// How a diagnostic is counted and drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProblemKind {
    Error,
    Warning,
    /// Information and hints.
    Note,
}

impl ProblemKind {
    /// The kind in a word, for the accessible name of a row that shows it as an icon.
    pub fn name(self) -> &'static str {
        match self {
            ProblemKind::Error => "Error",
            ProblemKind::Warning => "Warning",
            ProblemKind::Note => "Note",
        }
    }
}

/// The kind of a diagnostic of `severity`. One without a severity counts as an error.
pub fn problem_kind(severity: Option<DiagnosticSeverity>) -> ProblemKind {
    match severity {
        None | Some(DiagnosticSeverity::ERROR) => ProblemKind::Error,
        Some(DiagnosticSeverity::WARNING) => ProblemKind::Warning,
        Some(_) => ProblemKind::Note,
    }
}

/// Counts diagnostics by severity. A diagnostic without a severity counts as an error;
/// information and hints are not counted.
pub fn problem_counts(
    severities: impl IntoIterator<Item = Option<DiagnosticSeverity>>,
) -> ProblemCounts {
    let mut counts = ProblemCounts::default();
    for severity in severities {
        match problem_kind(severity) {
            ProblemKind::Error => counts.errors += 1,
            ProblemKind::Warning => counts.warnings += 1,
            ProblemKind::Note => {}
        }
    }
    counts
}

/// The counts the status bar shows for the file at `active`: the last check's, when
/// it was of that file.
pub fn shown_counts(
    checked: Option<&(String, ProblemCounts)>,
    active: Option<&str>,
) -> Option<ProblemCounts> {
    match (checked, active) {
        (Some((path, counts)), Some(active)) if path == active => Some(*counts),
        _ => None,
    }
}

/// One count, or an en dash when the file has not been checked.
pub fn count_text(count: Option<usize>) -> String {
    count.map_or_else(|| "–".to_owned(), |count| count.to_string())
}

/// `n` and the noun that agrees with it: "1 file", "3 files".
pub fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// `count` and `word`, with an s when the count is not one: `1 error`, `2 errors`.
fn plural(count: usize, word: &str) -> String {
    if count == 1 {
        format!("1 {word}")
    } else {
        format!("{count} {word}s")
    }
}

/// The status bar's accessible name: the counts in words, or why there are none.
/// `tools` tells whether a language tool runs for the active file.
pub fn problems_label(counts: Option<ProblemCounts>, tools: bool) -> String {
    match counts {
        Some(counts) => format!(
            "{}, {}",
            plural(counts.errors, "error"),
            plural(counts.warnings, "warning")
        ),
        None if tools => "Problems not checked yet".to_owned(),
        None => "No language tools".to_owned(),
    }
}

/// What the Problems panel says about the open file's check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProblemsState {
    NoFile,
    Checking,
    Clean,
    Listed,
    Stale,
    NoTools,
}

/// The panel's state: `file` when a file is open, `busy` while a check runs, `tools`
/// when a language tool runs for the open file, `current` when the last check is of the
/// code as it is now, and `rows` the problems that check listed.
pub fn problems_state(
    file: bool,
    busy: bool,
    tools: bool,
    current: bool,
    rows: usize,
) -> ProblemsState {
    if !file {
        ProblemsState::NoFile
    } else if busy {
        ProblemsState::Checking
    } else if !tools {
        ProblemsState::NoTools
    } else if current && rows == 0 {
        ProblemsState::Clean
    } else if current {
        ProblemsState::Listed
    } else {
        ProblemsState::Stale
    }
}

/// The Problems panel's line about the open file's check in `state`.
pub fn problems_status(state: ProblemsState) -> &'static str {
    match state {
        ProblemsState::NoFile => "Open a file to see its problems.",
        ProblemsState::Checking => "Checking…",
        ProblemsState::Clean => "The language server reports no problems in this file.",
        ProblemsState::Listed => "Problems the language server reports in this file.",
        ProblemsState::Stale => "Not checked since the last change. Choose Check now.",
        ProblemsState::NoTools => {
            "Turn on language tools for this file’s language in Settings → Language tools to see its problems."
        }
    }
}

/// The heading of the list: the counts of every problem the last check found (`all`,
/// their severities), then, when the list shows fewer (`listed`), how many it shows.
pub fn problems_summary(all: &[Option<DiagnosticSeverity>], listed: usize) -> String {
    let counts = problem_counts(all.iter().copied());
    let notes = all
        .iter()
        .filter(|severity| problem_kind(**severity) == ProblemKind::Note)
        .count();
    let mut summary = format!(
        "{}, {}",
        plural(counts.errors, "error"),
        plural(counts.warnings, "warning")
    );
    if notes > 0 {
        summary.push_str(&format!(", {}", plural(notes, "note")));
    }
    if listed < all.len() {
        summary.push_str(&format!(" · showing the first {listed} of {}", all.len()));
    }
    summary
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTHING: Shown = Shown {
        explorer: false,
        searching: false,
        chat: false,
        bottom: None,
        settings: false,
    };

    #[test]
    fn tooltip_joins_the_label_and_the_shortcut() {
        assert_eq!(tooltip("Explorer", "⇧⌘E"), "Explorer  ⇧⌘E");
        assert_eq!(tooltip("Refresh files", ""), "Refresh files");
    }

    #[test]
    fn nothing_is_selected_when_nothing_is_shown() {
        for activity in Activity::TOP.into_iter().chain([Activity::Settings]) {
            assert!(!activity_selected(activity, NOTHING), "{activity:?}");
        }
    }

    #[test]
    fn explorer_and_search_share_the_pane_and_only_one_is_selected() {
        let files = Shown {
            explorer: true,
            ..NOTHING
        };
        assert!(activity_selected(Activity::Explorer, files));
        assert!(!activity_selected(Activity::Search, files));
        let search = Shown {
            searching: true,
            ..files
        };
        assert!(!activity_selected(Activity::Explorer, search));
        assert!(activity_selected(Activity::Search, search));
        // A hidden pane selects neither, whatever it would show.
        let hidden = Shown {
            explorer: false,
            ..search
        };
        assert!(!activity_selected(Activity::Explorer, hidden));
        assert!(!activity_selected(Activity::Search, hidden));
    }

    #[test]
    fn chat_bottom_tabs_and_settings_follow_what_is_shown() {
        let shown = Shown {
            chat: true,
            bottom: Some(BottomTab::Terminal),
            settings: true,
            ..NOTHING
        };
        assert!(activity_selected(Activity::Chat, shown));
        assert!(activity_selected(Activity::Terminal, shown));
        assert!(!activity_selected(Activity::Problems, shown));
        assert!(activity_selected(Activity::Settings, shown));
        let problems = Shown {
            bottom: Some(BottomTab::Problems),
            ..NOTHING
        };
        assert!(activity_selected(Activity::Problems, problems));
        assert!(!activity_selected(Activity::Terminal, problems));
    }

    #[test]
    fn every_activity_has_a_label_and_a_command() {
        for activity in Activity::TOP.into_iter().chain([Activity::Settings]) {
            assert!(!activity.label().is_empty());
            assert!(!activity.command().is_empty());
        }
        assert_eq!(Activity::TOP.len(), 5);
        assert!(!Activity::TOP.contains(&Activity::Settings));
    }

    #[test]
    fn file_icon_follows_the_extension() {
        let rows = [
            ("src/main.rs", FileIcon::Code),
            ("app/View.TSX", FileIcon::Code),
            ("App.vue", FileIcon::Code),
            ("App.svelte", FileIcon::Code),
            ("x.mts", FileIcon::Code),
            ("x.cts", FileIcon::Code),
            ("a.less", FileIcon::Code),
            ("old.htm", FileIcon::Code),
            ("package.json", FileIcon::Data),
            ("Cargo.toml", FileIcon::Config),
            (".env", FileIcon::Config),
            ("README.md", FileIcon::Text),
            ("scripts/build.sh", FileIcon::Script),
            ("logo.svg", FileIcon::Image),
            ("Makefile", FileIcon::Plain),
            ("notes", FileIcon::Plain),
            ("", FileIcon::Plain),
        ];
        for (path, icon) in rows {
            assert_eq!(file_icon(path), icon, "{path}");
        }
    }

    #[test]
    fn file_icon_knows_lock_files_by_name() {
        for path in ["Cargo.lock", "web/package-lock.json", "pnpm-lock.yaml"] {
            assert_eq!(file_icon(path), FileIcon::Lock, "{path}");
        }
    }

    #[test]
    fn tab_labels_are_file_names() {
        assert_eq!(
            tab_labels(&["src/main.rs", "Cargo.toml", "docs/tandem/ux.md"]),
            ["main.rs", "Cargo.toml", "ux.md"]
        );
        assert!(tab_labels(&[]).is_empty());
    }

    #[test]
    fn tab_labels_add_the_folder_to_files_that_share_a_name() {
        assert_eq!(
            tab_labels(&["src/hover/mod.rs", "src/edit/mod.rs", "mod.rs", "src/a.rs"]),
            ["mod.rs — hover", "mod.rs — edit", "mod.rs", "a.rs"]
        );
    }

    #[test]
    fn tab_name_adds_the_state_of_the_file() {
        assert_eq!(tab_name("src/a.rs", false, false), "src/a.rs");
        assert_eq!(
            tab_name("src/a.rs", true, false),
            "src/a.rs, unsaved changes"
        );
        assert_eq!(tab_name("src/a.rs", true, true), "src/a.rs, saving");
        assert_eq!(tab_name("src/a.rs", false, true), "src/a.rs, saving");
    }

    #[test]
    fn problem_counts_counts_errors_and_warnings_only() {
        let counts = problem_counts([
            Some(DiagnosticSeverity::ERROR),
            Some(DiagnosticSeverity::WARNING),
            Some(DiagnosticSeverity::WARNING),
            Some(DiagnosticSeverity::INFORMATION),
            Some(DiagnosticSeverity::HINT),
            None,
        ]);
        assert_eq!(
            counts,
            ProblemCounts {
                errors: 2,
                warnings: 2
            }
        );
        assert_eq!(problem_counts([]), ProblemCounts::default());
    }

    #[test]
    fn problems_label_uses_singular_and_plural() {
        let label =
            |errors, warnings| problems_label(Some(ProblemCounts { errors, warnings }), true);
        assert_eq!(label(0, 0), "0 errors, 0 warnings");
        assert_eq!(label(1, 1), "1 error, 1 warning");
        assert_eq!(label(2, 12), "2 errors, 12 warnings");
        // Counts are counts whatever the tools do now.
        let counts = ProblemCounts {
            errors: 1,
            warnings: 0,
        };
        assert_eq!(problems_label(Some(counts), false), "1 error, 0 warnings");
    }

    #[test]
    fn problems_label_explains_missing_counts() {
        assert_eq!(problems_label(None, false), "No language tools");
        assert_eq!(problems_label(None, true), "Problems not checked yet");
    }

    #[test]
    fn tree_rows_count_past_the_cap() {
        let files: Vec<String> = (0..300).map(|i| format!("File_{i}.rs")).collect();
        let tree = tree_rows(&files, &HashSet::new(), "", 250);
        assert_eq!(tree.rows.len(), 250);
        assert_eq!(tree.total, 300);
        assert_eq!(
            tree.rows[0],
            ("File_0.rs".to_owned(), "File_0.rs".to_owned(), 0, false)
        );
        assert_eq!(tree.rows[249].0, "File_249.rs");

        let found = tree_rows(&files, &HashSet::new(), "file_29", 250);
        let paths: Vec<&str> = found.rows.iter().map(|row| row.0.as_str()).collect();
        let expected: Vec<String> = std::iter::once("File_29.rs".to_owned())
            .chain((290..300).map(|i| format!("File_{i}.rs")))
            .collect();
        assert_eq!(paths, expected);
        assert_eq!(found.total, 11);
        // A match is listed by its whole path, at the top level.
        assert!(
            found
                .rows
                .iter()
                .all(|row| row.0 == row.1 && row.2 == 0 && !row.3)
        );

        let capped = tree_rows(&files, &HashSet::new(), "FILE_2", 5);
        assert_eq!(capped.rows.len(), 5);
        assert_eq!(capped.total, 111);
    }

    #[test]
    fn tree_rows_list_folders_and_the_files_of_expanded_ones() {
        let files: Vec<String> = ["src/a.rs", "src/b.rs", "tests/c.rs", "README.md"]
            .map(String::from)
            .to_vec();
        let row = |path: &str, name: &str, depth, folder| {
            (path.to_owned(), name.to_owned(), depth, folder)
        };
        let closed = tree_rows(&files, &HashSet::new(), "", 250);
        assert_eq!(
            closed.rows,
            [
                row("src", "src", 0, true),
                row("tests", "tests", 0, true),
                row("README.md", "README.md", 0, false),
            ]
        );
        assert_eq!(closed.total, 3);

        let expanded = HashSet::from(["src".to_owned()]);
        let open = tree_rows(&files, &expanded, "", 250);
        assert_eq!(
            open.rows,
            [
                row("src", "src", 0, true),
                row("src/a.rs", "a.rs", 1, false),
                row("src/b.rs", "b.rs", 1, false),
                row("tests", "tests", 0, true),
                row("README.md", "README.md", 0, false),
            ]
        );
        // Folder rows count towards the cap like file rows.
        let capped = tree_rows(&files, &expanded, "", 2);
        assert_eq!(capped.rows, open.rows[..2]);
        assert_eq!(capped.total, 5);
    }

    #[test]
    fn tree_footer_says_what_is_hidden() {
        assert_eq!(
            tree_footer(250, 300, "").as_deref(),
            Some("Showing the first 250 of 300. Type to narrow.")
        );
        assert_eq!(
            tree_footer(0, 0, "zzz").as_deref(),
            Some("No files match “zzz”")
        );
        assert_eq!(tree_footer(10, 10, ""), None);
        assert_eq!(tree_footer(0, 0, ""), None);
        assert_eq!(tree_footer(3, 3, "src"), None);
    }

    #[test]
    fn shown_counts_follow_the_checked_file() {
        let counts = ProblemCounts {
            errors: 2,
            warnings: 1,
        };
        let checked = ("src/a.rs".to_owned(), counts);
        assert_eq!(shown_counts(Some(&checked), Some("src/a.rs")), Some(counts));
        assert_eq!(shown_counts(Some(&checked), Some("src/b.rs")), None);
        assert_eq!(shown_counts(Some(&checked), None), None);
        assert_eq!(shown_counts(None, Some("src/a.rs")), None);
    }

    #[test]
    fn count_agrees_with_its_number() {
        assert_eq!(count(1, "file", "files"), "1 file");
        assert_eq!(count(0, "file", "files"), "0 files");
        assert_eq!(count(3, "file", "files"), "3 files");
    }

    #[test]
    fn count_text_is_the_count_or_a_dash() {
        assert_eq!(count_text(None), "–");
        assert_eq!(count_text(Some(3)), "3");
        assert_eq!(count_text(Some(0)), "0");
    }

    #[test]
    fn problem_kind_reads_the_severity() {
        assert_eq!(
            problem_kind(Some(DiagnosticSeverity::ERROR)),
            ProblemKind::Error
        );
        assert_eq!(problem_kind(None), ProblemKind::Error);
        assert_eq!(
            problem_kind(Some(DiagnosticSeverity::WARNING)),
            ProblemKind::Warning
        );
        assert_eq!(
            problem_kind(Some(DiagnosticSeverity::INFORMATION)),
            ProblemKind::Note
        );
        assert_eq!(
            problem_kind(Some(DiagnosticSeverity::HINT)),
            ProblemKind::Note
        );
        assert_eq!(ProblemKind::Error.name(), "Error");
        assert_eq!(ProblemKind::Warning.name(), "Warning");
        assert_eq!(ProblemKind::Note.name(), "Note");
    }

    #[test]
    fn problems_summary_counts_every_problem_found() {
        let rows = [
            Some(DiagnosticSeverity::ERROR),
            Some(DiagnosticSeverity::ERROR),
            Some(DiagnosticSeverity::WARNING),
            Some(DiagnosticSeverity::INFORMATION),
        ];
        assert_eq!(problems_summary(&rows, 4), "2 errors, 1 warning, 1 note");
        // The counts are of every problem found, not only of the 200 the list shows.
        let found: Vec<_> = std::iter::repeat_n(Some(DiagnosticSeverity::ERROR), 230)
            .chain(std::iter::repeat_n(Some(DiagnosticSeverity::WARNING), 20))
            .collect();
        assert_eq!(
            problems_summary(&found, 200),
            "230 errors, 20 warnings · showing the first 200 of 250"
        );
        // Notes are written only when there are any; hints are notes too.
        assert_eq!(
            problems_summary(&[Some(DiagnosticSeverity::WARNING)], 1),
            "0 errors, 1 warning"
        );
        assert_eq!(
            problems_summary(
                &[
                    None,
                    Some(DiagnosticSeverity::HINT),
                    Some(DiagnosticSeverity::INFORMATION)
                ],
                3
            ),
            "1 error, 0 warnings, 2 notes"
        );
    }

    #[test]
    fn problems_state_follows_the_check() {
        // No file first, then busy, then no tools, then whether the check is of the
        // current code.
        assert_eq!(
            problems_state(false, true, true, true, 3),
            ProblemsState::NoFile
        );
        assert_eq!(
            problems_state(true, true, true, true, 3),
            ProblemsState::Checking
        );
        assert_eq!(
            problems_state(true, false, false, false, 0),
            ProblemsState::NoTools
        );
        assert_eq!(
            problems_state(true, false, true, true, 0),
            ProblemsState::Clean
        );
        assert_eq!(
            problems_state(true, false, true, true, 2),
            ProblemsState::Listed
        );
        assert_eq!(
            problems_state(true, false, true, false, 0),
            ProblemsState::Stale
        );
    }

    #[test]
    fn problems_status_says_what_to_do() {
        assert_eq!(
            problems_status(ProblemsState::NoFile),
            "Open a file to see its problems."
        );
        assert_eq!(problems_status(ProblemsState::Checking), "Checking…");
        assert_eq!(
            problems_status(ProblemsState::Stale),
            "Not checked since the last change. Choose Check now."
        );
        assert!(problems_status(ProblemsState::NoTools).contains("Settings → Language tools"));
        for state in [
            ProblemsState::NoFile,
            ProblemsState::Checking,
            ProblemsState::Clean,
            ProblemsState::Listed,
            ProblemsState::Stale,
            ProblemsState::NoTools,
        ] {
            assert!(!problems_status(state).contains('\''), "{state:?}");
        }
    }
}
