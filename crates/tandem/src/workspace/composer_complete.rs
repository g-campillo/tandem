//! The / and @ lists over the message box: the slash commands Claude Code reports, and
//! files to attach, from a path typed after @ or from the project's file index.
use super::commands::{CenterEntry, CenterRow, center_rows};
use super::composer_logic::{
    CommandRow, DirEntryFacts, ListKey, PathQuery, Replacement, Trigger, accept_command,
    accept_dir, command_rows, list_dir, list_takes, path_query, path_rows, remove_token,
    trigger_at,
};
use super::conversation::ConversationView;
use super::fonts::FaceStyle as _;
use super::ide::{move_selection, scrolled_top, visible_top};
use super::*;
use crate::appearance::{
    Palette, RADIUS_CONTROL, RADIUS_SMALL, palette, popup_surface, row_height, selected_text,
    ui_fonts,
};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::input::{Enter, Escape, IndentInline, MoveDown, MoveUp};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use std::ops::Range;
use tandem_claude::{Connection, SlashCommand};

/// The rows the list shows at once.
const VISIBLE_ROWS: usize = 8;
/// The height of a row with the default 13 px interface text; it grows with larger text.
/// A row's height is also one row of wheel movement.
const ROW_HEIGHT: f32 = 26.;
const LIST_WIDTH: f32 = 440.;
/// How long the project's file index is used before it is read again.
const PROJECT_FILES_FRESH: Duration = Duration::from_secs(30);
/// Space between the trigger's line and the list.
const GAP: f32 = 4.;
/// The list keeps this far from the window's edges.
const EDGE: f32 = 8.;

/// The rows of the list on screen.
#[derive(Debug, PartialEq, Eq)]
enum ListRows {
    Commands(Vec<CommandRow>),
    /// The entries of `query.dir` that match.
    Paths {
        query: PathQuery,
        rows: Vec<DirEntryFacts>,
    },
    /// Project files ranked like Quick Open; their paths are relative to `root`.
    Files {
        root: PathBuf,
        rows: Vec<CenterRow>,
    },
    /// One line that cannot be picked, such as "Commands load when Claude connects.".
    Note(String),
}

impl ListRows {
    /// How many rows can be picked.
    fn len(&self) -> usize {
        match self {
            ListRows::Commands(rows) => rows.len(),
            ListRows::Paths { rows, .. } => rows.len(),
            ListRows::Files { rows, .. } => rows.len(),
            ListRows::Note(_) => 0,
        }
    }
}

#[derive(Debug, PartialEq)]
struct ComposerList {
    trigger: Trigger,
    rows: ListRows,
    selected: usize,
    /// The first row on screen.
    top: usize,
    /// Wheel movement of less than a row, kept for the next scroll.
    wheel: f32,
}

/// A folder's entries as read, or why it could not be read.
type FolderEntries = Result<Arc<Vec<DirEntryFacts>>, String>;

/// What a background read lists.
#[derive(Clone, Debug, PartialEq, Eq)]
enum ReadTarget {
    Folder(PathBuf),
    /// The file index of the project at this root.
    Project(PathBuf),
}

/// The / and @ lists of one message box: the list on screen and what it has read.
#[derive(Default)]
pub(super) struct ComposerComplete {
    list: Option<ComposerList>,
    /// The `@` of the list on screen (`trigger_at`'s anchor).
    anchor: Option<usize>,
    /// The start of the trigger that Escape closed: its list stays closed until another starts.
    dismissed: Option<usize>,
    /// The folder listed last, kept while the user types in it and forgotten when the list
    /// closes, so the folder typed again shows the files added since.
    listed: Option<(PathBuf, FolderEntries)>,
    /// The project's file index and when it was read; read again after `PROJECT_FILES_FRESH`.
    project_files: Option<(PathBuf, Arc<Vec<String>>, Instant)>,
    /// The background read in progress (a folder or the project index), and what it reads.
    reading: Option<(ReadTarget, Task<()>)>,
}

impl ComposerComplete {
    /// Closes the list and forgets its trigger and the folder it listed; the project index
    /// stays for the next list while it is fresh.
    pub(super) fn close(&mut self) {
        self.list = None;
        self.anchor = None;
        self.dismissed = None;
        self.listed = None;
    }
}

/// Where `trigger` is in the message: from its slash or its `@` to the end of its word.
fn trigger_range(trigger: &Trigger) -> &Range<usize> {
    match trigger {
        Trigger::Command { range, .. } | Trigger::File { range, .. } => range,
    }
}

impl ConversationView {
    /// Opens, updates or closes the list for the trigger at the cursor, after the message
    /// changed or a background read the list waited for ended.
    pub(super) fn composer_changed(&mut self, cx: &mut Context<Self>) {
        let (text, cursor) = self.composer_text_and_cursor(cx);
        let Some(trigger) = trigger_at(&text, cursor, self.complete.anchor) else {
            // A cursor off every trigger also ends Escape's hold, so the same trigger typed
            // again opens the list.
            self.complete.close();
            cx.notify();
            return;
        };
        let start = trigger_range(&trigger).start;
        if self.complete.dismissed == Some(start) {
            return;
        }
        self.complete.dismissed = None;
        let rows = match &trigger {
            Trigger::Command { query, .. } => {
                let state = self.state();
                let connected = state
                    .as_ref()
                    .is_some_and(|state| matches!(state.connection, Connection::Ready { .. }));
                let commands = state.as_ref().map_or(&[][..], |state| &state.commands);
                command_list(commands, connected, query)
            }
            Trigger::File { query, .. } => {
                let home = std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .unwrap_or_default();
                match path_query(query, &home) {
                    Some(path) => self.folder_rows(path, cx),
                    None => self.project_rows(query, cx),
                }
            }
        };
        self.complete.anchor = match &trigger {
            Trigger::File { range, .. } => Some(range.start),
            Trigger::Command { .. } => None,
        };
        self.complete.list = Some(next_list(self.complete.list.take(), trigger, rows));
        cx.notify();
    }

    /// Lists Claude Code's commands again when the open list shows them: the conversation's
    /// state brings them once Claude connects, and again when they change.
    pub(super) fn refresh_command_list(&mut self, cx: &mut Context<Self>) {
        if self
            .complete
            .list
            .as_ref()
            .is_some_and(|list| matches!(list.trigger, Trigger::Command { .. }))
        {
            self.composer_changed(cx);
        }
    }

    /// The message and the byte offset of its cursor.
    fn composer_text_and_cursor(&self, cx: &App) -> (SharedString, usize) {
        let composer = self.composer.read(cx);
        (composer.value(), composer.cursor())
    }

    /// The rows of the folder `query` names: from the folder listed last when it is that
    /// one, else a note while the folder is read in the background.
    fn folder_rows(&mut self, query: PathQuery, cx: &mut Context<Self>) -> ListRows {
        if let Some((dir, listed)) = &self.complete.listed
            && *dir == query.dir
        {
            return folder_list(query, listed);
        }
        let note = ListRows::Note(format!("Reading {}…", query.typed_dir));
        let dir = query.dir;
        let read_dir = dir.clone();
        self.read_in_background(
            ReadTarget::Folder(dir.clone()),
            move || {
                list_dir(&read_dir)
                    .map(Arc::new)
                    .map_err(|error| error.to_string())
            },
            move |complete, listed| complete.listed = Some((dir, listed)),
            cx,
        );
        note
    }

    /// The project files that match `query`: from the project's file index while it is
    /// fresh, else a note while the index is read in the background.
    fn project_rows(&mut self, query: &str, cx: &mut Context<Self>) -> ListRows {
        let Some(root) = self.project.clone() else {
            return ListRows::Note("Open a project to search its files.".to_owned());
        };
        if let Some((files_root, files, read_at)) = &self.complete.project_files
            && *files_root == root
            && read_at.elapsed() < PROJECT_FILES_FRESH
        {
            return project_list(root, files, query);
        }
        let read_root = root.clone();
        self.read_in_background(
            ReadTarget::Project(root.clone()),
            // A project that cannot be opened lists no files.
            move || {
                tandem_core::Project::open(&read_root)
                    .map(|project| project.index().files)
                    .unwrap_or_default()
            },
            move |complete, files| {
                complete.project_files = Some((root, Arc::new(files), Instant::now()))
            },
            cx,
        );
        ListRows::Note("Listing the project's files…".to_owned())
    }

    /// Runs `read` in the background, unless the read of `target` already runs, then hands
    /// its result to `store` and updates the list. Another read in progress is dropped.
    fn read_in_background<T: Send + 'static>(
        &mut self,
        target: ReadTarget,
        read: impl FnOnce() -> T + Send + 'static,
        store: impl FnOnce(&mut ComposerComplete, T) + 'static,
        cx: &mut Context<Self>,
    ) {
        if self
            .complete
            .reading
            .as_ref()
            .is_some_and(|(reading, _)| *reading == target)
        {
            return;
        }
        let task = cx.spawn(async move |view, cx| {
            let result = cx.background_spawn(async move { read() }).await;
            let _ = view.update(cx, |view, cx| {
                view.complete.reading = None;
                store(&mut view.complete, result);
                view.composer_changed(cx);
            });
        });
        self.complete.reading = Some((target, task));
    }

    /// Hands `key` to the open list; true when the list took it, so the message box does
    /// not get it.
    pub(super) fn list_key(
        &mut self,
        key: ListKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(list) = self.complete.list.as_mut() else {
            return false;
        };
        let len = list.rows.len();
        if !list_takes(key, len > 0) {
            return false;
        }
        match key {
            ListKey::Up | ListKey::Down => {
                let delta = if key == ListKey::Up { -1 } else { 1 };
                list.selected = move_selection(list.selected, len, delta, true);
                list.top = visible_top(list.selected, list.top, len, VISIBLE_ROWS);
                cx.notify();
            }
            ListKey::Accept => {
                let selected = list.selected;
                self.accept_row(selected, window, cx);
            }
            ListKey::Close => {
                let start = trigger_range(&list.trigger).start;
                self.complete.list = None;
                self.complete.anchor = None;
                self.complete.dismissed = Some(start);
                cx.notify();
            }
        }
        true
    }

    /// Picks row `index` of the list: a command goes into the message, a folder opens in
    /// the list, and a file is attached and its token leaves the message.
    fn accept_row(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(list) = &self.complete.list else {
            return;
        };
        let (text, cursor) = self.composer_text_and_cursor(cx);
        if trigger_at(&text, cursor, self.complete.anchor).as_ref() != Some(&list.trigger) {
            // The cursor moved since the list was made.
            self.composer_changed(cx);
            return;
        }
        let range = trigger_range(&list.trigger).clone();
        match &list.rows {
            ListRows::Commands(rows) => {
                let Some(row) = rows.get(index) else {
                    return;
                };
                let replacement = accept_command(range, &row.name);
                self.replace_in_message(replacement, window, cx);
                self.complete.close();
                cx.notify();
            }
            ListRows::Paths { query, rows } => {
                let Some(row) = rows.get(index) else {
                    return;
                };
                if row.is_dir {
                    let replacement = accept_dir(range, &query.typed_dir, &row.name);
                    self.replace_in_message(replacement, window, cx);
                    self.composer_changed(cx);
                } else {
                    let path = query.dir.join(&row.name);
                    self.attach_from_list(path, &text, range, window, cx);
                }
            }
            ListRows::Files { root, rows } => {
                let Some(CenterEntry::File(path)) = rows.get(index).map(|row| &row.entry) else {
                    return;
                };
                let path = root.join(path);
                self.attach_from_list(path, &text, range, window, cx);
            }
            ListRows::Note(_) => {}
        }
    }

    /// Attaches the file at `path` picked for the trigger at `range` of `text`, takes the
    /// trigger out of the message and closes the list.
    fn attach_from_list(
        &mut self,
        path: PathBuf,
        text: &str,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.attach_paths(vec![path], cx);
        self.replace_in_message(remove_token(text, range), window, cx);
        self.complete.close();
        cx.notify();
    }

    /// Makes `replacement` in the message as one edit, as `ide_replace` does in the editor.
    fn replace_in_message(
        &self,
        replacement: Replacement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.composer.update(cx, |composer, cx| {
            composer.set_selected_range(replacement.range, cx);
            composer.replace(replacement.text, window, cx);
        });
    }

    /// Moves the rows on screen by the wheel's movement `dy` (toward the top when positive),
    /// one row being `row` high.
    fn scroll_list(&mut self, dy: Pixels, row: Pixels, cx: &mut Context<Self>) {
        let Some(list) = self.complete.list.as_mut() else {
            return;
        };
        list.wheel -= f32::from(dy) / f32::from(row);
        let rows = list.wheel.trunc();
        list.wheel -= rows;
        let top = scrolled_top(list.top, list.rows.len(), VISIBLE_ROWS, rows as isize);
        if top != list.top {
            list.top = top;
            cx.notify();
        }
    }

    /// Adds to the message box `message` the capture listeners that hand Up, Down, Tab,
    /// Enter and Escape to the open list, and keep a key the list takes from the message.
    /// Enter counts only without ⌘, ⇧ or the secondary flag.
    pub(super) fn list_keys(&self, message: Div, cx: &mut Context<Self>) -> Div {
        message
            .capture_action(list_key_listener(|_: &MoveUp, _| Some(ListKey::Up), cx))
            .capture_action(list_key_listener(|_: &MoveDown, _| Some(ListKey::Down), cx))
            .capture_action(list_key_listener(
                |_: &IndentInline, _| Some(ListKey::Accept),
                cx,
            ))
            .capture_action(list_key_listener(
                |enter: &Enter, window| {
                    (!enter.secondary && !enter.shift && !window.modifiers().platform)
                        .then_some(ListKey::Accept)
                },
                cx,
            ))
            .capture_action(list_key_listener(|_: &Escape, _| Some(ListKey::Close), cx))
    }

    /// The open list over the message box, above the trigger's line, or `None` while the
    /// message box does not have the focus or the trigger is not laid out.
    pub(super) fn composer_list(
        &self,
        focused: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let list = self.complete.list.as_ref().filter(|_| focused)?;
        let start = trigger_range(&list.trigger).start;
        let trigger = self.composer.read(cx).range_to_bounds(&(start..start))?;
        let p = palette(cx.theme().mode);
        let interface = ui_fonts(cx).interface.clone();
        let height = row_height(ROW_HEIGHT, interface.size);
        let rows: Vec<AnyElement> = match &list.rows {
            ListRows::Note(note) => vec![
                div()
                    .h(px(height))
                    .flex()
                    .items_center()
                    .px(px(6.))
                    .text_color(p.secondary_foreground)
                    .truncate()
                    .child(note.clone())
                    .into_any_element(),
            ],
            rows => (list.top..rows.len().min(list.top + VISIBLE_ROWS))
                .map(|index| list_row(rows, index, index == list.selected, height, &p, cx))
                .collect(),
        };
        let card = popup_surface(
            div()
                .id("composer-list")
                .occlude()
                .w(px(LIST_WIDTH))
                .flex_shrink_0()
                .flex()
                .flex_col()
                .p(px(4.)),
            RADIUS_CONTROL,
            cx,
        )
        .face(&interface)
        .children(rows)
        .on_scroll(cx.listener(move |view, event: &ScrollEvent, _, cx| {
            cx.stop_propagation();
            view.scroll_list(event.delta.pixel_delta(px(height)).y, px(height), cx);
        }));
        Some(
            deferred(
                anchored()
                    .anchor(Anchor::BottomLeft)
                    .attach(trigger, Anchor::TopLeft)
                    .offset(point(px(0.), px(-GAP)))
                    .snap_to_window_with_margin(px(EDGE))
                    .child(card),
            )
            .with_priority(gpui_kit::base::POPUP_PRIORITY)
            .into_any_element(),
        )
    }
}

/// A capture listener that hands action `A` to the open list as the key `key` maps it to,
/// and stops it there when the list takes it.
fn list_key_listener<A: Action>(
    key: impl Fn(&A, &Window) -> Option<ListKey> + 'static,
    cx: &Context<ConversationView>,
) -> impl Fn(&A, &mut Window, &mut App) + 'static {
    cx.listener(move |view, action: &A, window, cx| {
        if let Some(key) = key(action, window)
            && view.list_key(key, window, cx)
        {
            cx.stop_propagation();
        }
    })
}

/// Row `index` of `rows`. A click picks it, and the focus stays in the message.
fn list_row(
    rows: &ListRows,
    index: usize,
    selected: bool,
    height: f32,
    p: &Palette,
    cx: &Context<ConversationView>,
) -> AnyElement {
    let (text, weight) = selected_text(selected, p);
    let muted = if selected {
        p.selected_foreground.opacity(0.75)
    } else {
        p.secondary_foreground
    };
    let icon = |name: Lucide| Icon::new(name).with_size(px(14.)).text_color(muted);
    let row = div()
        .id(("composer-list-row", index))
        .role(Role::ListBoxOption)
        .aria_selected(selected)
        .h(px(height))
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(6.))
        .px(px(6.))
        .rounded(px(RADIUS_SMALL))
        .text_color(text)
        .when(selected, |row| row.bg(p.selected))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |view, _, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
                view.accept_row(index, window, cx);
            }),
        );
    match rows {
        ListRows::Commands(rows) => {
            let command = &rows[index];
            let matched = HighlightStyle {
                color: Some(p.accent),
                font_weight: Some(FontWeight::SEMIBOLD),
                ..HighlightStyle::default()
            };
            // The ranges are of the name; the label starts with the slash.
            let label = StyledText::new(format!("/{}", command.name)).with_highlights(
                command
                    .matches
                    .iter()
                    .map(|range| (range.start + 1..range.end + 1, matched)),
            );
            row.child(
                div()
                    .flex_shrink_0()
                    .max_w(px(LIST_WIDTH * 0.5))
                    .truncate()
                    .font_weight(weight)
                    .child(label),
            )
            .when(!command.hint.is_empty(), |row| {
                row.child(
                    div()
                        .flex_shrink_0()
                        .max_w(px(LIST_WIDTH * 0.3))
                        .truncate()
                        .text_color(muted)
                        .child(command.hint.clone()),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_right()
                    .text_color(muted)
                    .child(command.description.clone()),
            )
        }
        ListRows::Paths { rows, .. } => {
            let entry = &rows[index];
            let (kind, name) = if entry.is_dir {
                (Lucide::Folder, format!("{}/", entry.name))
            } else {
                (Lucide::File, entry.name.clone())
            };
            row.child(icon(kind))
                .child(div().min_w_0().truncate().font_weight(weight).child(name))
        }
        ListRows::Files { rows, .. } => {
            let file = &rows[index];
            row.child(icon(Lucide::File))
                .child(
                    div()
                        .flex_shrink_0()
                        .max_w(px(LIST_WIDTH * 0.5))
                        .truncate()
                        .font_weight(weight)
                        .child(file.label.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(muted)
                        .child(file.detail.clone()),
                )
        }
        ListRows::Note(_) => row,
    }
    .into_any_element()
}

/// The command list for `query`: the commands that match, or the note that says why none
/// shows.
fn command_list(commands: &[SlashCommand], connected: bool, query: &str) -> ListRows {
    let rows = command_rows(commands, query);
    if !rows.is_empty() {
        ListRows::Commands(rows)
    } else if !connected {
        ListRows::Note("Commands load when Claude connects.".to_owned())
    } else if commands.is_empty() {
        ListRows::Note("Claude Code listed no commands.".to_owned())
    } else {
        ListRows::Note(format!("No command matches /{query}."))
    }
}

/// The list of the folder `query` names, read as `listed`.
fn folder_list(query: PathQuery, listed: &FolderEntries) -> ListRows {
    let entries = match listed {
        Ok(entries) => entries,
        Err(_) => return ListRows::Note(format!("Cannot read {}", query.typed_dir)),
    };
    let rows = path_rows(entries, &query.prefix);
    if !rows.is_empty() {
        ListRows::Paths { query, rows }
    } else if query.prefix.is_empty() {
        ListRows::Note(format!("Nothing in {}.", query.typed_dir))
    } else {
        ListRows::Note(format!(
            "Nothing in {} starts with {}.",
            query.typed_dir, query.prefix
        ))
    }
}

/// The files of the project at `root` (its index `files`) that match `query`, ranked like
/// Quick Open.
fn project_list(root: PathBuf, files: &[String], query: &str) -> ListRows {
    let rows = center_rows(query, files, &[]);
    if rows.is_empty() {
        ListRows::Note(format!("No project file matches {query}."))
    } else {
        ListRows::Files { root, rows }
    }
}

/// The list for `trigger` with `rows`, after `previous`: the selection and the rows on
/// screen stay while the trigger and the kind of rows stay, else the first row is selected.
fn next_list(previous: Option<ComposerList>, trigger: Trigger, rows: ListRows) -> ComposerList {
    let (selected, top) = previous
        .filter(|previous| {
            previous.trigger == trigger
                && std::mem::discriminant(&previous.rows) == std::mem::discriminant(&rows)
        })
        .map_or((0, 0), |previous| (previous.selected, previous.top));
    let len = rows.len();
    let selected = selected.min(len.saturating_sub(1));
    ComposerList {
        top: visible_top(selected, top, len, VISIBLE_ROWS),
        trigger,
        rows,
        selected,
        wheel: 0.,
    }
}

#[cfg(test)]
mod tests {
    // Explicit imports: `super::*` would bring in GPUI's `test` macro through `gpui_kit::*`
    // and shadow Rust's `#[test]`.
    use super::{
        ComposerComplete, ComposerList, ListRows, command_list, folder_list, next_list,
        project_list,
    };
    use crate::workspace::commands::CenterEntry;
    use crate::workspace::composer_logic::{DirEntryFacts, PathQuery, Trigger};
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Instant;
    use tandem_claude::SlashCommand;

    fn command(name: &str) -> SlashCommand {
        SlashCommand {
            name: name.to_owned(),
            description: String::new(),
            argument_hint: String::new(),
            aliases: Vec::new(),
        }
    }

    fn note(text: &str) -> ListRows {
        ListRows::Note(text.to_owned())
    }

    fn entry(name: &str, is_dir: bool) -> DirEntryFacts {
        DirEntryFacts {
            name: name.to_owned(),
            is_dir,
        }
    }

    /// `~/x/` and the start of a name in it.
    fn in_x(prefix: &str) -> PathQuery {
        PathQuery {
            typed_dir: "~/x/".to_owned(),
            dir: PathBuf::from("/home/me/x"),
            prefix: prefix.to_owned(),
        }
    }

    fn command_trigger(query: &str) -> Trigger {
        Trigger::Command {
            range: 0..query.len() + 1,
            query: query.to_owned(),
        }
    }

    /// A command list of `count` rows for `trigger` with row `selected` selected.
    fn commands_list(trigger: Trigger, count: usize, selected: usize) -> ComposerList {
        let commands: Vec<SlashCommand> = (0..count)
            .map(|index| command(&format!("c{index}")))
            .collect();
        ComposerList {
            trigger,
            rows: command_list(&commands, true, ""),
            selected,
            top: 0,
            wheel: 0.,
        }
    }

    #[test]
    fn the_command_list_waits_for_claude_to_connect() {
        assert_eq!(
            command_list(&[], false, ""),
            note("Commands load when Claude connects.")
        );
    }

    #[test]
    fn the_command_list_says_when_claude_code_listed_none_or_none_matches() {
        assert_eq!(
            command_list(&[], true, ""),
            note("Claude Code listed no commands.")
        );
        assert_eq!(
            command_list(&[command("review")], true, "zz"),
            note("No command matches /zz.")
        );
    }

    #[test]
    fn commands_already_listed_show_while_claude_is_not_connected() {
        let ListRows::Commands(rows) = command_list(&[command("review")], false, "rev") else {
            panic!("expected commands");
        };
        assert_eq!(rows[0].name, "review");
    }

    #[test]
    fn a_folder_that_cannot_be_read_says_so() {
        assert_eq!(
            folder_list(in_x("a"), &Err("Permission denied".to_owned())),
            note("Cannot read ~/x/")
        );
    }

    #[test]
    fn a_folder_without_a_match_says_what_was_looked_for() {
        let listed = Ok(Arc::new(vec![
            entry("b.rs", false),
            entry(".hidden", false),
        ]));
        assert_eq!(
            folder_list(in_x("a"), &listed),
            note("Nothing in ~/x/ starts with a.")
        );
        let hidden_only = Ok(Arc::new(vec![entry(".hidden", false)]));
        assert_eq!(
            folder_list(in_x(""), &hidden_only),
            note("Nothing in ~/x/.")
        );
    }

    #[test]
    fn a_folder_lists_the_entries_that_match_with_folders_first() {
        let listed = Ok(Arc::new(vec![
            entry("app.rs", false),
            entry("assets", true),
            entry("b.rs", false),
        ]));
        assert_eq!(
            folder_list(in_x("a"), &listed),
            ListRows::Paths {
                query: in_x("a"),
                rows: vec![entry("assets", true), entry("app.rs", false)],
            }
        );
    }

    #[test]
    fn closing_the_list_forgets_the_folder_and_keeps_the_project_index() {
        let read_at = Instant::now();
        let mut complete = ComposerComplete {
            listed: Some((
                PathBuf::from("/home/me/x"),
                Ok(Arc::new(vec![entry("a", false)])),
            )),
            project_files: Some((PathBuf::from("/project"), Arc::new(Vec::new()), read_at)),
            ..ComposerComplete::default()
        };
        complete.close();
        // The folder is read again the next time it is typed, so files added since show.
        assert!(complete.listed.is_none());
        assert_eq!(
            complete
                .project_files
                .as_ref()
                .map(|(root, _, at)| (root.clone(), *at)),
            Some((PathBuf::from("/project"), read_at))
        );
    }

    #[test]
    fn project_files_rank_like_quick_open_and_a_miss_says_so() {
        let root = PathBuf::from("/project");
        let files = vec!["src/main.rs".to_owned(), "src/cli.rs".to_owned()];
        let ListRows::Files {
            root: listed_root,
            rows,
        } = project_list(root.clone(), &files, "cli")
        else {
            panic!("expected files");
        };
        assert_eq!(listed_root, root);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].entry, CenterEntry::File("src/cli.rs".to_owned()));
        assert_eq!(rows[0].label, "cli.rs");
        assert_eq!(rows[0].detail, "src");
        assert_eq!(
            project_list(root, &files, "zz"),
            note("No project file matches zz.")
        );
    }

    #[test]
    fn a_new_list_selects_its_first_row() {
        let rows = commands_list(command_trigger(""), 3, 0).rows;
        let list = next_list(None, command_trigger(""), rows);
        assert_eq!((list.selected, list.top), (0, 0));
    }

    #[test]
    fn the_selection_stays_while_the_trigger_and_the_kind_of_rows_stay() {
        let previous = ComposerList {
            top: 4,
            ..commands_list(command_trigger(""), 12, 10)
        };
        let rows = commands_list(command_trigger(""), 12, 0).rows;
        let list = next_list(Some(previous), command_trigger(""), rows);
        assert_eq!((list.selected, list.top), (10, 4));
        // Fewer rows keep the selection on the last one.
        let rows = commands_list(command_trigger(""), 2, 0).rows;
        let list = next_list(Some(list), command_trigger(""), rows);
        assert_eq!((list.selected, list.top), (1, 0));
    }

    #[test]
    fn another_query_or_kind_of_rows_selects_the_first_row() {
        let previous = commands_list(command_trigger(""), 3, 2);
        let rows = commands_list(command_trigger("c"), 3, 0).rows;
        let list = next_list(Some(previous), command_trigger("c"), rows);
        assert_eq!(list.selected, 0);
        let previous = commands_list(command_trigger(""), 3, 2);
        let list = next_list(Some(previous), command_trigger(""), note("Reading ~/x/…"));
        assert_eq!(list.selected, 0);
    }
}
