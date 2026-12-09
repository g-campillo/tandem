//! The command center in the title bar: one dialog that finds files by name (Quick Open,
//! ⌘P), lists the commands when the query starts with `>` (the command palette, ⇧⌘P), and
//! finds the symbols of the project when it starts with `#` (Go to Symbol in Workspace,
//! ⌘T).
use super::*;
use crate::workspace::fonts::FaceStyle as _;
use crate::workspace::ide::icons::symbol_icon;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::command::{Command as Palette, CommandItem, CommandState};
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex};
use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;
use tandem_lsp::features::symbols::SymbolHit;

/// The most files Quick Open lists for one query.
pub const MAX_FILE_ROWS: usize = 50;

/// What choosing a row does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CenterEntry {
    /// Opens the file at this project-relative path.
    File(String),
    /// Runs the command at this index of `commands()`.
    Command(usize),
    /// Opens the file at this project-relative path at this line (1-based); `kind` is the
    /// symbol's SymbolKind number, for its icon.
    Symbol {
        path: String,
        line: usize,
        kind: u32,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CenterRow {
    pub entry: CenterEntry,
    /// The file's name, or the command's title.
    pub label: String,
    /// The file's folder, or the command's shortcut. May be empty.
    pub detail: String,
}

/// Whether `query` asks for commands instead of files.
pub fn is_command_query(query: &str) -> bool {
    query.trim_start().starts_with('>')
}

/// Whether `query` asks for the symbols of the project instead of files.
pub fn is_symbol_query(query: &str) -> bool {
    query.trim_start().starts_with('#')
}

/// The rows of the workspace symbols `hits`, in their order: each symbol's name, then its
/// container (when it has one) and its project-relative path and 1-based line. Symbols
/// in files outside the project `root` (the standard library, dependencies) are skipped.
pub fn symbol_rows(hits: &[SymbolHit], root: &Path) -> Vec<CenterRow> {
    hits.iter()
        .filter_map(|hit| {
            let path = hit
                .path
                .strip_prefix(root)
                .ok()
                .and_then(|relative| normalized_relative(relative).ok())?;
            let line = hit.line as usize + 1;
            let place = format!("{path}:{line}");
            Some(CenterRow {
                label: hit.name.clone(),
                detail: match &hit.container {
                    Some(container) => format!("{container} · {place}"),
                    None => place,
                },
                entry: CenterEntry::Symbol {
                    path,
                    line,
                    kind: hit.kind,
                },
            })
        })
        .collect()
}

/// The rows the command center shows for `query`.
///
/// A query that starts with `>` lists the commands whose title or menu contains the rest
/// of the query, in registry order. Any other query lists at most `MAX_FILE_ROWS` files
/// whose path contains it: first the files whose name starts with it, then those whose
/// name contains it, then those with it elsewhere in their path, each group in the order
/// of `files`. Matching ignores case; an empty query matches everything.
pub fn center_rows(query: &str, files: &[String], specs: &[CommandSpec]) -> Vec<CenterRow> {
    if is_command_query(query) {
        let needle = query.trim_start()[1..].trim().to_lowercase();
        return specs
            .iter()
            .enumerate()
            .filter(|(_, spec)| {
                spec.title.to_lowercase().contains(&needle)
                    || spec.menu.title().to_lowercase().contains(&needle)
            })
            .map(|(index, spec)| CenterRow {
                entry: CenterEntry::Command(index),
                label: spec.title.to_owned(),
                detail: spec.shortcut.to_owned(),
            })
            .collect();
    }
    let needle = query.trim().to_lowercase();
    let mut ranked: Vec<(u8, &String)> = files
        .iter()
        .filter_map(|path| {
            let lower = path.to_lowercase();
            let name = lower.rsplit('/').next().unwrap_or(&lower);
            if name.starts_with(&needle) {
                Some((0, path))
            } else if name.contains(&needle) {
                Some((1, path))
            } else if lower.contains(&needle) {
                Some((2, path))
            } else {
                None
            }
        })
        .collect();
    // A stable sort keeps the order of `files` inside each group.
    ranked.sort_by_key(|(rank, _)| *rank);
    ranked
        .into_iter()
        .take(MAX_FILE_ROWS)
        .map(|(_, path)| {
            let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
            CenterRow {
                entry: CenterEntry::File(path.clone()),
                label: name.to_owned(),
                detail: folder.to_owned(),
            }
        })
        .collect()
}

/// What the command center lists when no row answers `query`: the symbol search's
/// progress or why it cannot search, else that nothing matches.
pub fn center_empty_text(
    query: &str,
    searching: bool,
    refusal: Option<&'static str>,
) -> &'static str {
    if is_symbol_query(query) {
        match (searching, refusal) {
            (true, _) => "Searching symbols…",
            (false, Some(refusal)) => refusal,
            (false, None) => "No symbols match.",
        }
    } else if is_command_query(query) {
        "No commands match."
    } else {
        "No files match."
    }
}

/// The row of the recent project at `root`: its folder's name, then the whole path.
pub fn recent_row(root: &str) -> (String, String) {
    let name = Path::new(root)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| root.to_owned());
    (name, root.to_owned())
}

/// Pure: what a search of Recent Projects matches for the project at `root` besides its
/// folder's name (`recent_row`): nothing while no other root of `roots` has the same
/// name; else the shortest end of its path, two folders or longer, that no other root
/// of that name ends with ("work/api" beside "personal/api"), or its whole path when
/// none does.
pub fn recent_keywords(root: &str, roots: &[String]) -> Vec<String> {
    let name = recent_row(root).0;
    let twins: Vec<Vec<String>> = roots
        .iter()
        .filter(|other| other.as_str() != root && recent_row(other).0 == name)
        .map(|other| path_parts(other))
        .collect();
    if twins.is_empty() {
        return Vec::new();
    }
    let own = path_parts(root);
    for len in 2..=own.len() {
        let end = &own[own.len() - len..];
        if twins.iter().all(|twin| !twin.ends_with(end)) {
            return vec![end.join("/")];
        }
    }
    vec![root.to_owned()]
}

/// The folder names of the path `root`, outermost first.
fn path_parts(root: &str) -> Vec<String> {
    Path::new(root)
        .components()
        .filter_map(|part| match part {
            std::path::Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect()
}

impl Workspace {
    /// Opens the command center with `prefix` as its query: `""` finds files (⌘P), `">"`
    /// lists the commands (⇧⌘P), `"#"` finds the symbols of the project (⌘T). Closes it
    /// instead when a dialog is already open.
    pub(in crate::workspace) fn open_center(
        &mut self,
        prefix: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_active_dialog(cx) {
            window.close_dialog(cx);
            return;
        }
        let state = self
            .commands
            .palette
            .get_or_insert_with(|| cx.new(|cx| CommandState::new(window, cx)))
            .clone();
        state.update(cx, |state, cx| state.set_query(prefix, window, cx));
        self.reset_workspace_symbols();
        let weak = cx.entity().downgrade();
        let first = Cell::new(true);
        // Dialogs are drawn outside the workspace, so they do not inherit its font features.
        let face = self.look.fonts.interface.clone();
        // What each row on screen does, for `on_confirm`, which is given a row's index.
        let shown: Rc<RefCell<Vec<CenterEntry>>> = Rc::default();
        window.open_dialog(cx, move |dialog, window, cx| {
            if first.replace(false) {
                let focus = state.read(cx).focus_handle(cx);
                focus.focus(window, cx);
            }
            // The dialog is drawn again whenever the query changes, so the rows always
            // answer the query on screen. The toolkit's own filter is off.
            let query = state.read(cx).query(cx);
            let (rows, pending, refusal) = if is_symbol_query(&query) {
                // The language server answers later; the search redraws the dialog then.
                let rest = query.trim_start()[1..].trim();
                weak.update(cx, |view, cx| {
                    view.request_workspace_symbols(rest, window, cx);
                    let rows = view
                        .project
                        .as_ref()
                        .map(|project| symbol_rows(view.workspace_symbol_hits(), &project.root))
                        .unwrap_or_default();
                    (
                        rows,
                        view.workspace_symbols_pending(),
                        view.workspace_symbols_refusal(),
                    )
                })
                .unwrap_or_default()
            } else {
                let rows = weak
                    .upgrade()
                    .map(|view| center_rows(&query, &view.read(cx).index.files, &commands()))
                    .unwrap_or_default();
                (rows, false, None)
            };
            // The search field spins while the server searches; the toolkit hides the empty
            // text meanwhile.
            if state.read(cx).is_loading() != pending {
                state.update(cx, |state, cx| state.set_loading(pending, window, cx));
            }
            *shown.borrow_mut() = rows.iter().map(|row| row.entry.clone()).collect();
            let items = rows.into_iter().map(|row| {
                let icon = match row.entry {
                    CenterEntry::File(_) => Lucide::File,
                    CenterEntry::Command(_) => Lucide::ChevronRight,
                    CenterEntry::Symbol { kind, .. } => symbol_icon(kind),
                };
                let (label, detail) = (row.label.clone(), row.detail);
                // No `.action(…)`: the toolkit would dispatch it while the search field
                // has focus. `run_command` dispatches it once the focus is back.
                CommandItem::new()
                    .label(row.label)
                    .icon(icon)
                    .child(move |_, cx| {
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .justify_between()
                            .gap_4()
                            .child(label.clone())
                            .child(
                                div()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(detail.clone()),
                            )
                    })
            });
            let (weak, shown) = (weak.clone(), shown.clone());
            dialog.close_button(false).w(px(560.)).p_0().child(
                Palette::new(&state)
                    .face_family(&face)
                    .bordered(false)
                    .filterable(false)
                    .placeholder("Search files by name · > commands · # symbols")
                    .items(items)
                    .empty(move |_, _, cx| {
                        div()
                            .py_6()
                            .w_full()
                            .text_center()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(center_empty_text(&query, pending, refusal))
                    })
                    .on_confirm(move |index, window, cx| {
                        let entry = shown.borrow().get(index.row).cloned();
                        window.close_dialog(cx);
                        let _ = weak.update(cx, |view, cx| match entry {
                            Some(CenterEntry::File(path)) => {
                                view.open_file(path, false, None, window, cx);
                            }
                            Some(CenterEntry::Command(index)) => {
                                view.run_command(index, window, cx)
                            }
                            Some(CenterEntry::Symbol { path, line, .. }) => {
                                view.open_file(path, false, Some(line), window, cx);
                            }
                            None => {}
                        });
                    }),
            )
        });
    }

    /// Opens Recent Projects (⌃R): the last projects opened, to search and pick from with
    /// the keyboard. Closes it instead when a dialog is already open.
    pub(in crate::workspace) fn open_recent(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_active_dialog(cx) {
            window.close_dialog(cx);
            return;
        }
        let state = self
            .commands
            .recent
            .get_or_insert_with(|| cx.new(|cx| CommandState::new(window, cx)))
            .clone();
        state.update(cx, |state, cx| state.set_query("", window, cx));
        let weak = cx.entity().downgrade();
        let first = Cell::new(true);
        // Dialogs are drawn outside the workspace, so they do not inherit its font features.
        let face = self.look.fonts.interface.clone();
        let roots: Rc<Vec<String>> = Rc::new(self.recent.iter().take(12).cloned().collect());
        window.open_dialog(cx, move |dialog, window, cx| {
            if first.replace(false) {
                let focus = state.read(cx).focus_handle(cx);
                focus.focus(window, cx);
            }
            let items = roots.iter().map(|root| {
                let (name, path) = recent_row(root);
                let (label, detail) = (name.clone(), path);
                CommandItem::new()
                    .label(name)
                    // Projects with the same folder name are also found by the end of their
                    // path that tells them apart.
                    .keywords(recent_keywords(root, &roots))
                    .icon(Lucide::Folder)
                    .child(move |_, cx| {
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .justify_between()
                            .gap_4()
                            .child(label.clone())
                            .child(
                                div()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(detail.clone()),
                            )
                    })
            });
            let none_saved = roots.is_empty();
            let (weak, roots) = (weak.clone(), roots.clone());
            dialog.close_button(false).w(px(560.)).p_0().child(
                Palette::new(&state)
                    .face_family(&face)
                    .bordered(false)
                    .filterable(true)
                    .placeholder("Search recent projects")
                    .items(items)
                    .empty(move |_, _, cx| {
                        div()
                            .py_6()
                            .w_full()
                            .text_center()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(if none_saved {
                                "No recent projects"
                            } else {
                                "No matching projects"
                            })
                    })
                    .on_confirm(move |index, window, cx| {
                        // The toolkit filters the rows but gives each one's index in `roots`.
                        let Some(root) = roots.get(index.row).cloned() else {
                            return;
                        };
                        window.close_dialog(cx);
                        let _ = weak.update(cx, |_, cx| {
                            cx.emit(WorkspaceEvent::OpenFolder(PathBuf::from(root)))
                        });
                    }),
            )
        });
    }

    /// Runs the registry command at `index`. `close_dialog` has already put the focus back
    /// where it was before the command center opened, and `dispatch_action` targets the
    /// focused element, so toolkit actions reach the editor and Tandem actions their
    /// app-level handler.
    fn run_command(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(spec) = commands().into_iter().nth(index) else {
            return;
        };
        if spec.scope == KeyScope::Editor {
            let editor = self
                .diff
                .is_none()
                .then(|| self.active.and_then(|index| self.tabs.get(index)))
                .flatten()
                .map(|tab| tab.editor.clone());
            let Some(editor) = editor else {
                self.message(OPEN_FILE_FIRST, false, cx);
                return;
            };
            editor.update(cx, |editor, cx| editor.focus(window, cx));
        }
        window.dispatch_action(spec.action(), cx);
    }
}

#[cfg(test)]
mod tests {
    // Explicit imports: `super::*` would bring in GPUI's `test` macro through `gpui_kit::*`
    // and shadow Rust's `#[test]`.
    use super::super::commands;
    use super::{
        CenterEntry, CenterRow, MAX_FILE_ROWS, center_empty_text, center_rows, is_command_query,
        is_symbol_query, recent_keywords, recent_row, symbol_rows,
    };
    use std::path::{Path, PathBuf};
    use tandem_lsp::features::symbols::SymbolHit;

    fn files(paths: &[&str]) -> Vec<String> {
        paths.iter().map(|path| (*path).to_owned()).collect()
    }

    fn labels(query: &str, paths: &[&str]) -> Vec<String> {
        center_rows(query, &files(paths), &commands())
            .into_iter()
            .map(|row| row.label)
            .collect()
    }

    #[test]
    fn a_query_that_starts_with_an_angle_bracket_asks_for_commands() {
        assert!(is_command_query(">"));
        assert!(is_command_query(">save"));
        assert!(is_command_query("  > save"));
        assert!(!is_command_query(""));
        assert!(!is_command_query("save >"));
    }

    #[test]
    fn a_query_that_starts_with_a_hash_asks_for_symbols() {
        assert!(is_symbol_query("#"));
        assert!(is_symbol_query("#Squa"));
        assert!(is_symbol_query("  # Squa"));
        assert!(!is_symbol_query(""));
        assert!(!is_symbol_query("Squa #"));
        assert!(!is_symbol_query(">#"));
        assert!(!is_command_query("#>"));
    }

    fn hit(name: &str, container: Option<&str>, kind: u32, path: &str, line: u32) -> SymbolHit {
        SymbolHit {
            name: name.into(),
            container: container.map(Into::into),
            kind,
            path: PathBuf::from(path),
            line,
        }
    }

    #[test]
    fn symbol_rows_show_the_name_then_the_container_and_where_with_a_one_based_line() {
        let hits = [
            hit("Square", None, 23, "/project/src/lib.rs", 4),
            hit(
                "area",
                Some("impl Shape for Square"),
                6,
                "/project/src/lib.rs",
                9,
            ),
            hit("main", None, 12, "/project/main.rs", 0),
        ];
        assert_eq!(
            symbol_rows(&hits, Path::new("/project")),
            [
                CenterRow {
                    entry: CenterEntry::Symbol {
                        path: "src/lib.rs".into(),
                        line: 5,
                        kind: 23
                    },
                    label: "Square".into(),
                    detail: "src/lib.rs:5".into(),
                },
                CenterRow {
                    entry: CenterEntry::Symbol {
                        path: "src/lib.rs".into(),
                        line: 10,
                        kind: 6
                    },
                    label: "area".into(),
                    detail: "impl Shape for Square · src/lib.rs:10".into(),
                },
                CenterRow {
                    entry: CenterEntry::Symbol {
                        path: "main.rs".into(),
                        line: 1,
                        kind: 12
                    },
                    label: "main".into(),
                    detail: "main.rs:1".into(),
                },
            ]
        );
    }

    #[test]
    fn symbols_outside_the_project_are_skipped() {
        let hits = [
            hit(
                "HashMap",
                Some("std::collections"),
                23,
                "/toolchain/lib/rs/map.rs",
                200,
            ),
            hit("Escape", None, 23, "/project/../elsewhere/lib.rs", 1),
            hit("Prefix", None, 23, "/projectile/lib.rs", 1),
            hit("Root", None, 2, "/project", 0),
            hit("Square", None, 23, "/project/src/lib.rs", 4),
        ];
        let labels: Vec<String> = symbol_rows(&hits, Path::new("/project"))
            .into_iter()
            .map(|row| row.label)
            .collect();
        assert_eq!(labels, ["Square"]);
    }

    #[test]
    fn an_empty_query_lists_the_first_files_in_index_order() {
        let rows = center_rows("", &files(&["b.rs", "src/a.rs"]), &commands());
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].entry, CenterEntry::File("b.rs".into()));
        assert_eq!(
            (rows[0].label.as_str(), rows[0].detail.as_str()),
            ("b.rs", "")
        );
        assert_eq!(
            (rows[1].label.as_str(), rows[1].detail.as_str()),
            ("a.rs", "src")
        );
    }

    #[test]
    fn files_are_ranked_by_where_the_query_matches() {
        let paths = [
            "view/readme.md",
            "src/preview.rs",
            "src/view.rs",
            "src/other.rs",
            "docs/View.md",
        ];
        assert_eq!(
            labels("view", &paths),
            ["view.rs", "View.md", "preview.rs", "readme.md"]
        );
        assert_eq!(labels(" VIEW ", &paths), labels("view", &paths));
        assert!(labels("nothing", &paths).is_empty());
    }

    #[test]
    fn at_most_fifty_files_are_listed() {
        let many: Vec<String> = (0..200)
            .map(|index| format!("src/file{index}.rs"))
            .collect();
        let rows = center_rows("file", &many, &commands());
        assert_eq!(rows.len(), MAX_FILE_ROWS);
        assert_eq!(rows[0].entry, CenterEntry::File("src/file0.rs".into()));
    }

    #[test]
    fn the_command_prefix_alone_lists_every_command_in_registry_order() {
        let specs = commands();
        let rows = center_rows(">", &files(&["src/save.rs"]), &specs);
        assert_eq!(rows.len(), specs.len());
        for (index, (row, spec)) in rows.iter().zip(&specs).enumerate() {
            assert_eq!(row.entry, CenterEntry::Command(index));
            assert_eq!(row.label, spec.title);
            assert_eq!(row.detail, spec.shortcut);
        }
    }

    #[test]
    fn commands_are_filtered_by_title_and_by_menu() {
        let specs = commands();
        let rows = center_rows("> save all", &[], &specs);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].label, "Save All");
        assert_eq!(rows[0].detail, "⌥⌘S");
        let CenterEntry::Command(index) = rows[0].entry else {
            panic!("a command row must carry a command");
        };
        assert_eq!(specs[index].title, "Save All");
        // A menu's name finds its commands.
        let selection = center_rows(">selection", &[], &specs);
        assert!(selection.iter().any(|row| row.label == "Select Line"));
        assert!(center_rows(">no such command", &[], &specs).is_empty());
    }

    #[test]
    fn center_empty_text_explains_an_empty_list() {
        assert_eq!(center_empty_text("#foo", true, None), "Searching symbols…");
        let refusal = "Workspace symbols need the language tools of the open file.";
        assert_eq!(center_empty_text("#foo", false, Some(refusal)), refusal);
        assert_eq!(center_empty_text("#foo", false, None), "No symbols match.");
        assert_eq!(center_empty_text(">x", false, None), "No commands match.");
        assert_eq!(center_empty_text("x", false, None), "No files match.");
    }

    #[test]
    fn recent_row_names_the_folder() {
        assert_eq!(
            recent_row("/Users/a/code/tandem"),
            ("tandem".into(), "/Users/a/code/tandem".into())
        );
        assert_eq!(recent_row("/"), ("/".into(), "/".into()));
    }

    #[test]
    fn a_project_with_a_unique_name_has_no_keywords() {
        let roots = files(&["/Users/a/code/tandem", "/Users/a/code/api"]);
        assert!(recent_keywords("/Users/a/code/tandem", &roots).is_empty());
    }

    #[test]
    fn twins_match_the_end_of_their_path_that_differs() {
        let roots = files(&["/Users/a/work/api", "/Users/a/personal/api"]);
        assert_eq!(recent_keywords("/Users/a/work/api", &roots), ["work/api"]);
        assert_eq!(
            recent_keywords("/Users/a/personal/api", &roots),
            ["personal/api"]
        );
    }

    #[test]
    fn a_deeper_difference_takes_a_longer_end() {
        let roots = files(&["/a/x/api", "/b/x/api"]);
        assert_eq!(recent_keywords("/a/x/api", &roots), ["a/x/api"]);
    }

    #[test]
    fn a_path_that_ends_another_falls_back_to_the_whole_path() {
        let roots = files(&["/x/api", "/y/z/x/api"]);
        assert_eq!(recent_keywords("/x/api", &roots), ["/x/api"]);
    }
}
