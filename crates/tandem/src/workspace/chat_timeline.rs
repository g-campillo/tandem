//! The chat timeline's pure decisions: which side each item sits on, where Claude's
//! header and the connector lines go, which tool calls nest under a subagent call, which
//! runs of the same tool call show as one row, each row's status dot, what each tool call
//! shows (its summary line, diff, output and search results), how tall a code block gets
//! before it scrolls, which Copy button shows that it copied, and which worked-out calls
//! are kept for drawing. Kept free of GPUI so they are tested directly.

use std::collections::HashMap;
use std::ops::Range;
use std::time::Duration;
use tandem_claude::view::{SubagentRow, SubagentStatus, SubagentView};
use tandem_core::chat::{ActivityKind, ChatItem, ItemKind, TodoItem, ToolDetail, ToolResult};

/// How many values an `ItemCache` keeps when it cuts back: the ones used most recently.
pub const CACHED_ITEMS: usize = 512;

/// Values worked out for the chat items of one task, by item id. Showing another task
/// forgets them all. It holds up to twice its limit; one value more cuts it back to the
/// `limit` values used most recently. So a value costs constant time on average however
/// long the task is, and the rows on screen, used on every frame, stay.
pub struct ItemCache<V> {
    task: Option<String>,
    /// Each value, with the use count at its last `get` or `insert`.
    values: HashMap<i64, (V, u64)>,
    /// How many times a value was asked for or kept: it orders the uses.
    uses: u64,
    limit: usize,
}

impl<V> Default for ItemCache<V> {
    fn default() -> Self {
        ItemCache::new(CACHED_ITEMS)
    }
}

impl<V> ItemCache<V> {
    pub fn new(limit: usize) -> Self {
        ItemCache {
            task: None,
            values: HashMap::new(),
            uses: 0,
            limit: limit.max(1),
        }
    }

    /// Makes `task` (by id) the one whose items the cache holds, forgetting the values of
    /// any other.
    pub fn show_task(&mut self, task: Option<&str>) {
        if self.task.as_deref() != task {
            self.values.clear();
            self.task = task.map(str::to_owned);
        }
    }

    /// The value kept for item `id`; asking counts as using it.
    pub fn get(&mut self, id: i64) -> Option<&V> {
        self.uses += 1;
        let uses = self.uses;
        self.values.get_mut(&id).map(|(value, used)| {
            *used = uses;
            &*value
        })
    }

    /// Keeps `value` for item `id`. Past twice the limit it forgets all but the `limit`
    /// values used most recently.
    pub fn insert(&mut self, id: i64, value: V) {
        self.uses += 1;
        self.values.insert(id, (value, self.uses));
        if self.values.len() > 2 * self.limit {
            let mut uses: Vec<u64> = self.values.values().map(|(_, used)| *used).collect();
            let cut = uses.len() - self.limit;
            let (_, oldest_kept, _) = uses.select_nth_unstable(cut);
            let oldest_kept = *oldest_kept;
            self.values.retain(|_, (_, used)| *used >= oldest_kept);
        }
    }

    pub fn clear(&mut self) {
        self.values.clear();
        self.task = None;
    }

    /// The ids it holds, smallest first.
    #[cfg(test)]
    pub fn ids(&self) -> Vec<i64> {
        let mut ids: Vec<i64> = self.values.keys().copied().collect();
        ids.sort_unstable();
        ids
    }
}

/// The status dot beside one of Claude's rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DotState {
    /// Still going: a ring that pulses in the text colour.
    Working,
    /// A tool call that returned: a green check.
    Done,
    /// A tool call that returned an error: a red cross.
    Failed,
    /// A tool call cut off by the end of its turn, or a denied permission: a grey square.
    Stopped,
    /// A notice, such as "Stopped." or "Step 2 done: …": the same grey square, with no
    /// name, because its text says what it is.
    Notice,
    /// Finished text or a card: a dot in the text colour.
    Plain,
}

/// What the dot slot of a row of Claude's draws for each state, so a state never shows
/// by colour alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DotMark {
    /// A filled dot: finished text or a card.
    Filled,
    /// An outlined ring that pulses: still going.
    Ring,
    /// A check: a call that returned.
    Check,
    /// A cross: a call that failed.
    Cross,
    /// A small square: a call cut off, a denied permission, or a notice.
    Square,
}

/// Pure: the mark and the accessible name of `state`. Plain rows and notices have no name,
/// because their content says what they are.
pub fn dot_mark(state: DotState) -> (DotMark, Option<&'static str>) {
    match state {
        DotState::Plain => (DotMark::Filled, None),
        DotState::Working => (DotMark::Ring, Some("Running")),
        DotState::Done => (DotMark::Check, Some("Done")),
        DotState::Failed => (DotMark::Cross, Some("Failed")),
        DotState::Stopped => (DotMark::Square, Some("Stopped")),
        DotState::Notice => (DotMark::Square, None),
    }
}

/// Whether `item` was made during the turn that is running, which started at
/// `turn_started_ms` (`None` when no turn runs).
pub fn in_running_turn(item: &ChatItem, turn_started_ms: Option<i64>) -> bool {
    turn_started_ms.is_some_and(|started| item.created_at_ms >= started)
}

/// The dot of a row of Claude's, given whether its item belongs to the running turn. A
/// tool call works until its result arrives and is grey when its turn ended first; a call
/// saved before calls had ids never gets a result, so its dot stays plain. A pending
/// permission works too, waiting for the user.
pub fn dot_state(kind: &ItemKind, in_turn: bool) -> DotState {
    let waiting = if in_turn {
        DotState::Working
    } else {
        DotState::Stopped
    };
    match kind {
        ItemKind::Activity {
            result: Some(result),
            ..
        } if result.is_error => DotState::Failed,
        ItemKind::Activity {
            result: Some(_), ..
        } => DotState::Done,
        ItemKind::Activity { id: None, .. } => DotState::Plain,
        ItemKind::Activity { .. } => waiting,
        ItemKind::Check { result } if result.passed => DotState::Done,
        ItemKind::Permission {
            allowed: Some(true),
            ..
        } => DotState::Done,
        ItemKind::Permission {
            allowed: Some(false),
            ..
        } => DotState::Stopped,
        ItemKind::Permission { allowed: None, .. } => waiting,
        ItemKind::Notice { .. } => DotState::Notice,
        ItemKind::User { .. }
        | ItemKind::Assistant { .. }
        | ItemKind::Check { .. }
        | ItemKind::Plan { .. }
        | ItemKind::Changes { .. } => DotState::Plain,
    }
}

/// What the gutter of one of Claude's rows draws besides its dot: the "Claude" header
/// above the row, which starts each run of Claude's rows, and the connector lines to the
/// rows before and after it in the same run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Gutter {
    pub header: bool,
    pub line_above: bool,
    pub line_below: bool,
}

/// One row of the chat transcript, top to bottom. Items are indexes into the items.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    /// A message from the user, on the right.
    You(usize),
    /// One of Claude's items on the left timeline. A run of `count` same tool calls in a
    /// row (`same_call`) shows as its first call `item`; a subagent call holds the calls
    /// made under it, runs merged too.
    Claude {
        item: usize,
        count: usize,
        nested: Vec<Merged>,
        gutter: Gutter,
    },
    /// Claude's reply as it arrives.
    Streaming(Gutter),
    /// What Claude is doing while a turn runs.
    Working(Gutter),
}

/// The transcript's rows for `items`, followed by the streaming reply and the working
/// row when they show. Tool calls a subagent made (`parent` set) sit under the call that
/// started the subagent, and calls of a subagent started by another subagent under the
/// outermost one; a call whose subagent is not in the chat keeps a row of its own. A run
/// of the same tool call in a row, at the top level or under one subagent call, is one row
/// (`same_call`).
pub fn timeline(items: &[ChatItem], streaming: bool, working: bool) -> Vec<Row> {
    // The top-level row each tool use id belongs to.
    let mut owner = std::collections::HashMap::<&str, usize>::new();
    // (item, nested items) of each top-level row.
    let mut rows: Vec<(usize, Vec<usize>)> = Vec::new();
    for (index, item) in items.iter().enumerate() {
        if let ItemKind::Activity { id, parent, .. } = &item.kind {
            let parent_row = parent
                .as_deref()
                .and_then(|parent| owner.get(parent).copied());
            if let Some(row) = parent_row {
                if let Some((_, nested)) = rows.get_mut(row) {
                    nested.push(index);
                }
                if let Some(id) = id {
                    owner.insert(id, row);
                }
                continue;
            }
            if let Some(id) = id {
                owner.insert(id, rows.len());
            }
        }
        rows.push((index, Vec::new()));
    }
    // Each run of the same call in a row becomes one row: at the top level here, and
    // under each subagent call through `merge_calls`. A row with nested calls never
    // merges. `None` stands for each tail row.
    let mut runs: Vec<Option<(Merged, Vec<Merged>)>> = Vec::with_capacity(rows.len() + 2);
    for (index, nested) in rows {
        if nested.is_empty()
            && let Some(Some((run, run_nested))) = runs.last_mut()
            && run_nested.is_empty()
            && same_call(&items[run.item].kind, &items[index].kind)
        {
            run.count += 1;
            continue;
        }
        runs.push(Some((
            Merged {
                item: index,
                count: 1,
            },
            merge_calls(items, &nested),
        )));
    }
    let you = |row: &Option<(Merged, Vec<Merged>)>| matches!(row, Some((run, _)) if matches!(items[run.item].kind, ItemKind::User { .. }));
    let tail = usize::from(streaming) + usize::from(working);
    runs.extend(std::iter::repeat_n(None, tail));
    let claude_at = |at: Option<usize>| at.and_then(|at| runs.get(at)).is_some_and(|row| !you(row));
    let mut shown = Vec::with_capacity(runs.len());
    for (at, row) in runs.iter().enumerate() {
        let line_above = claude_at(at.checked_sub(1));
        let gutter = Gutter {
            header: !line_above,
            line_above,
            line_below: claude_at(Some(at + 1)),
        };
        shown.push(match row {
            Some((run, _)) if you(row) => Row::You(run.item),
            Some((run, nested)) => Row::Claude {
                item: run.item,
                count: run.count,
                nested: nested.clone(),
                gutter,
            },
            None if streaming && at + tail == runs.len() => Row::Streaming(gutter),
            None => Row::Working(gutter),
        });
    }
    shown
}

/// The gutter of the `index`th of `count` calls nested under a subagent call: joined to
/// its neighbours, with no header.
pub fn nested_gutter(index: usize, count: usize) -> Gutter {
    Gutter {
        header: false,
        line_above: index > 0,
        line_below: index + 1 < count,
    }
}

/// A run of the same tool call in a row, shown as one row: the first call's index in the
/// items and how many calls the run holds (1 for a call alone).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Merged {
    pub item: usize,
    pub count: usize,
}

/// Whether `a` and `b` are the same tool call: the same tool and label, made by the same
/// caller, with the same input and the same result (its output and its error and
/// truncated flags). Their ids are not compared. A call without a result yet, a call saved
/// before calls had details and a subagent call never match, so they always keep a row.
pub fn same_call(a: &ItemKind, b: &ItemKind) -> bool {
    match (a, b) {
        (
            ItemKind::Activity {
                kind,
                label,
                tool,
                parent,
                detail: Some(detail),
                result: Some(result),
                ..
            },
            ItemKind::Activity {
                kind: other_kind,
                label: other_label,
                tool: other_tool,
                parent: other_parent,
                detail: Some(other_detail),
                result: Some(other_result),
                ..
            },
        ) => {
            !matches!(detail, ToolDetail::Agent { .. })
                && kind == other_kind
                && label == other_label
                && tool == other_tool
                && parent == other_parent
                && detail == other_detail
                && result == other_result
        }
        _ => false,
    }
}

/// The items at `indexes`, in order, with each run of the same call in a row
/// (`same_call`) made one.
pub fn merge_calls(items: &[ChatItem], indexes: &[usize]) -> Vec<Merged> {
    let mut merged: Vec<Merged> = Vec::with_capacity(indexes.len());
    for &index in indexes {
        if let Some(run) = merged.last_mut()
            && let (Some(first), Some(next)) = (items.get(run.item), items.get(index))
            && same_call(&first.kind, &next.kind)
        {
            run.count += 1;
            continue;
        }
        merged.push(Merged {
            item: index,
            count: 1,
        });
    }
    merged
}

/// The mark after the line of a row that stands for `count` calls: "× 2", "× 1,000",
/// "× 50,000".
pub fn repeat_label(count: usize) -> String {
    let digits = count.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    format!("× {grouped}")
}

/// What changed from the rows `old` to `new`: the range of `old` that `new` replaces and
/// how many rows take its place, keeping the rows the two share at the start and at the
/// end. `None` when they are the same.
pub fn changed_rows<T: PartialEq>(old: &[T], new: &[T]) -> Option<(Range<usize>, usize)> {
    let start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    if start == old.len() && start == new.len() {
        return None;
    }
    let end = old[start..]
        .iter()
        .rev()
        .zip(new[start..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    Some((start..old.len() - end, new.len() - start - end))
}

/// One line of a subagent's read-only transcript, top to bottom, with the gutter that
/// joins each row of its timeline to the next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SubagentLine {
    /// What Claude asked it, above its timeline.
    Prompt(String),
    Text {
        text: String,
        gutter: Gutter,
    },
    Thinking {
        text: String,
        gutter: Gutter,
    },
    /// A tool call it made (`item`, an index into the items), `count` times in a row
    /// (`same_call`), and for a subagent it started, the calls made under that one.
    Tool {
        item: usize,
        count: usize,
        nested: Vec<Merged>,
        gutter: Gutter,
    },
    Result {
        text: String,
        gutter: Gutter,
    },
    /// What it is doing and for how long, while it runs.
    Working {
        doing: String,
        elapsed: Option<String>,
        gutter: Gutter,
    },
}

/// The lines of `view`, the read-only view of a subagent whose calls are among `items`:
/// its prompt, its rows with each run of the same call in a row made one, and its working
/// line while it runs.
pub fn subagent_lines(view: &SubagentView, items: &[ChatItem]) -> Vec<SubagentLine> {
    // (row, how many same calls it stands for)
    let mut rows: Vec<(&SubagentRow, usize)> = Vec::with_capacity(view.rows.len());
    for row in &view.rows {
        if let SubagentRow::Tool { item, nested } = row
            && nested.is_empty()
            && let Some((
                SubagentRow::Tool {
                    item: first,
                    nested: first_nested,
                },
                count,
            )) = rows.last_mut()
            && first_nested.is_empty()
            && let (Some(a), Some(b)) = (items.get(*first), items.get(*item))
            && same_call(&a.kind, &b.kind)
        {
            *count += 1;
            continue;
        }
        rows.push((row, 1));
    }
    let working = match &view.status {
        SubagentStatus::Running { doing, elapsed } => Some((doing.clone(), elapsed.clone())),
        _ => None,
    };
    let total = rows.len() + usize::from(working.is_some());
    let mut lines = Vec::with_capacity(total + 1);
    lines.extend(view.prompt.clone().map(SubagentLine::Prompt));
    for (at, (row, count)) in rows.into_iter().enumerate() {
        let gutter = nested_gutter(at, total);
        lines.push(match row {
            SubagentRow::Text(text) => SubagentLine::Text {
                text: text.clone(),
                gutter,
            },
            SubagentRow::Thinking(text) => SubagentLine::Thinking {
                text: text.clone(),
                gutter,
            },
            SubagentRow::Tool { item, nested } => SubagentLine::Tool {
                item: *item,
                count,
                nested: merge_calls(items, nested),
                gutter,
            },
            SubagentRow::Result(text) => SubagentLine::Result {
                text: text.clone(),
                gutter,
            },
        });
    }
    if let Some((doing, elapsed)) = working {
        lines.push(SubagentLine::Working {
            doing,
            elapsed,
            gutter: nested_gutter(total - 1, total),
        });
    }
    lines
}

/// The most lines of code or output a block in the chat shows at once; a longer one
/// scrolls inside itself.
pub const BLOCK_LINES: usize = 16;
/// The space between a code block's border and its text: at the sides, and above and
/// below.
pub const BLOCK_PAD_X: f32 = 8.;
pub const BLOCK_PAD_Y: f32 = 4.;

/// The tallest a code or output block in the chat may be with lines `line_height` pixels
/// high: `BLOCK_LINES` lines, the padding above and below them and the 1 px border.
pub fn block_max_height(line_height: f32) -> f32 {
    BLOCK_LINES as f32 * line_height + 2. * BLOCK_PAD_Y + 2.
}

/// How long a Copy button shows that it copied: a check mark, with "Copied" beside it.
pub const COPY_CONFIRMATION: Duration = Duration::from_millis(1200);

/// One of the chat's Copy buttons.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CopyKey {
    /// The code card of the tool call with this item id.
    Tool(i64),
    /// The fenced code block that starts `offset` bytes into the Markdown view `view`.
    Block { view: String, offset: usize },
    /// The sign-in command of the chat's connection notice.
    SignIn,
    /// The sign-in command in Settings.
    SettingsSignIn,
    /// The code or command of the step's guidance block with this index.
    Step(usize),
}

/// The Copy button that shows it just copied: only the last one clicked, until its time
/// runs out or another copy takes over.
#[derive(Debug, Default)]
pub struct CopyConfirmation {
    shown: Option<(CopyKey, u64)>,
    copies: u64,
}

impl CopyConfirmation {
    /// Confirms a copy by the button `key` in place of any earlier confirmation, and
    /// returns the ticket that ends it.
    pub fn copied(&mut self, key: CopyKey) -> u64 {
        self.copies += 1;
        self.shown = Some((key, self.copies));
        self.copies
    }

    /// Ends the confirmation that `ticket` started, unless a later copy took over. Returns
    /// whether one ended, so the chat is drawn again only then.
    pub fn expire(&mut self, ticket: u64) -> bool {
        let current = self
            .shown
            .as_ref()
            .is_some_and(|(_, shown)| *shown == ticket);
        if current {
            self.shown = None;
        }
        current
    }

    /// Whether the button `key` shows that it copied.
    pub fn shows(&self, key: &CopyKey) -> bool {
        self.shown() == Some(key)
    }

    /// The button that shows that it copied.
    pub fn shown(&self) -> Option<&CopyKey> {
        self.shown.as_ref().map(|(key, _)| key)
    }

    pub fn clear(&mut self) {
        self.shown = None;
    }
}

/// The small label beside a fenced code block's Copy button: the fence's language, when
/// it names one.
pub fn fence_label(lang: Option<&str>) -> Option<String> {
    lang.map(str::trim)
        .filter(|lang| !lang.is_empty())
        .map(str::to_owned)
}

/// How a line of a diff changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffSign {
    Same,
    Removed,
    Added,
    /// Between two edits of a multi-edit; its text is empty.
    Gap,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLine {
    pub sign: DiffSign,
    pub text: String,
}

/// The most cells the line diff fills in; past it, the changed middle shows as removed
/// then added whole.
const DIFF_CELLS: usize = 400_000;

/// A line diff of `old` and `new`: their longest common lines stay, and within each
/// change the removed lines come before the added ones.
pub fn line_diff(old: &str, new: &str) -> Vec<DiffLine> {
    let (old, new): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    let prefix = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let suffix = old[prefix..]
        .iter()
        .rev()
        .zip(new[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let line = |sign, text: &str| DiffLine {
        sign,
        text: text.to_owned(),
    };
    let (old_mid, new_mid) = (
        &old[prefix..old.len() - suffix],
        &new[prefix..new.len() - suffix],
    );
    let mut diff: Vec<DiffLine> = old[..prefix]
        .iter()
        .map(|text| line(DiffSign::Same, text))
        .collect();
    let (n, m) = (old_mid.len(), new_mid.len());
    if n.saturating_mul(m) > DIFF_CELLS {
        diff.extend(old_mid.iter().map(|text| line(DiffSign::Removed, text)));
        diff.extend(new_mid.iter().map(|text| line(DiffSign::Added, text)));
    } else {
        // shared[i][j]: the longest common lines of old_mid[i..] and new_mid[j..].
        let width = m + 1;
        let mut shared = vec![0u32; (n + 1) * width];
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                shared[i * width + j] = if old_mid[i] == new_mid[j] {
                    shared[(i + 1) * width + j + 1] + 1
                } else {
                    shared[(i + 1) * width + j].max(shared[i * width + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < n || j < m {
            if i < n && j < m && old_mid[i] == new_mid[j] {
                diff.push(line(DiffSign::Same, old_mid[i]));
                (i, j) = (i + 1, j + 1);
            } else if i < n && (j == m || shared[(i + 1) * width + j] >= shared[i * width + j + 1])
            {
                diff.push(line(DiffSign::Removed, old_mid[i]));
                i += 1;
            } else {
                diff.push(line(DiffSign::Added, new_mid[j]));
                j += 1;
            }
        }
    }
    diff.extend(
        old[old.len() - suffix..]
            .iter()
            .map(|text| line(DiffSign::Same, text)),
    );
    diff
}

/// A diff as the lines of a unified diff: each after its sign (` `, `-` or `+`), with an
/// `@@` hunk mark between the edits of a multi-edit.
pub fn diff_text(lines: &[DiffLine]) -> String {
    lines
        .iter()
        .map(|line| match line.sign {
            DiffSign::Same => format!(" {}", line.text),
            DiffSign::Removed => format!("-{}", line.text),
            DiffSign::Added => format!("+{}", line.text),
            DiffSign::Gap => "@@".to_owned(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The (added, removed) line counts of a diff.
pub fn diff_counts(lines: &[DiffLine]) -> (usize, usize) {
    let count = |sign| lines.iter().filter(|line| line.sign == sign).count();
    (count(DiffSign::Added), count(DiffSign::Removed))
}

/// Tool output as plain text: terminal escape sequences and other control characters
/// removed, each line as a terminal leaves it after carriage returns overwrite it (the
/// text after the last one), and no blank lines at the end.
pub fn plain_output(text: &str) -> String {
    let mut clean = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.next() {
                // A control sequence: parameters and intermediates up to a final byte.
                Some('[') => {
                    for c in chars.by_ref() {
                        if ('\u{40}'..='\u{7e}').contains(&c) {
                            break;
                        }
                    }
                }
                // An operating system command, ended by BEL or ESC \.
                Some(']') => {
                    while let Some(c) = chars.next() {
                        if c == '\u{7}' {
                            break;
                        }
                        if c == '\u{1b}' && chars.peek() == Some(&'\\') {
                            chars.next();
                            break;
                        }
                    }
                }
                // Intermediates, then the final byte, as in ESC ( B.
                Some(c) if ('\u{20}'..='\u{2f}').contains(&c) => {
                    while chars
                        .next_if(|c| ('\u{20}'..='\u{2f}').contains(c))
                        .is_some()
                    {}
                    chars.next();
                }
                _ => {}
            },
            '\n' | '\t' | '\r' => clean.push(c),
            c if c.is_control() => {}
            c => clean.push(c),
        }
    }
    let lines: Vec<&str> = clean
        .lines()
        .map(|line| {
            line.rsplit('\r')
                .find(|part| !part.is_empty())
                .unwrap_or_default()
        })
        .collect();
    let end = lines
        .iter()
        .rposition(|line| !line.trim().is_empty())
        .map_or(0, |last| last + 1);
    lines[..end].join("\n")
}

/// Lines of code joined for one text element: `text` holds them with line breaks between
/// and tabs as four spaces, and `lines` the byte range of each in it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CodeText {
    pub text: String,
    pub lines: Vec<Range<usize>>,
}

/// `lines` as one `CodeText`.
pub fn code_text<'a>(lines: impl IntoIterator<Item = &'a str>) -> CodeText {
    let mut code = CodeText::default();
    for (index, line) in lines.into_iter().enumerate() {
        if index > 0 {
            code.text.push('\n');
        }
        let start = code.text.len();
        code.text.push_str(&line.replace('\t', "    "));
        code.lines.push(start..code.text.len());
    }
    code
}

/// `runs` (sorted byte ranges of a text that do not overlap) cut at the text's `lines`,
/// each line's runs counted from the line's start.
pub fn split_runs<T: Clone>(
    runs: &[(Range<usize>, T)],
    lines: &[Range<usize>],
) -> Vec<Vec<(Range<usize>, T)>> {
    lines
        .iter()
        .map(|line| {
            runs.iter()
                .filter(|(run, _)| run.start < line.end && line.start < run.end)
                .map(|(run, style)| {
                    let start = run.start.max(line.start) - line.start;
                    let end = run.end.min(line.end) - line.start;
                    (start..end, style.clone())
                })
                .collect()
        })
        .collect()
}

/// The lines a Read call read, from its 1-based first line `offset` and line count
/// `limit`; `None` for the whole file.
pub fn read_range(offset: Option<u64>, limit: Option<u64>) -> Option<String> {
    let first = offset.unwrap_or(1).max(1);
    match (offset, limit) {
        (None, None) => None,
        (_, Some(1)) => Some(format!("line {first}")),
        (_, Some(count)) => Some(format!(
            "lines {first}–{}",
            first.saturating_add(count.saturating_sub(1))
        )),
        (Some(_), None) => Some(format!("from line {first}")),
    }
}

/// The box before a todo: ☐ pending, ◐ in progress, ☑ completed.
pub fn todo_mark(status: &str) -> &'static str {
    match status {
        "in_progress" => "◐",
        "completed" => "☑",
        _ => "☐",
    }
}

/// Which search tool ran.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchKind {
    Grep,
    Glob,
}

/// Whether a line of search output is a note rather than a hit.
fn search_note(line: &str) -> bool {
    line.starts_with("Found ")
        || line.starts_with("No files found")
        || line.starts_with("No matches found")
        || line.starts_with("(Results are truncated")
}

/// The hits in a search tool's output, one per line, with paths inside the project at
/// `root` made relative to it.
pub fn search_results(output: &str, root: &str) -> Vec<String> {
    let prefix = format!("{}/", root.trim_end_matches('/'));
    output
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.is_empty() && !search_note(line))
        .map(|line| line.strip_prefix(&prefix).unwrap_or(line).to_owned())
        .collect()
}

/// What a search found, from its output: the count it states ("12 files"), else its hits
/// counted as files (Glob) or lines (Grep), or "No matches". `None` for empty output.
pub fn search_count(kind: SearchKind, output: &str) -> Option<String> {
    let first = output.lines().next()?.trim();
    if let Some(found) = first.strip_prefix("Found ") {
        return Some(found.trim_end_matches('.').to_owned());
    }
    if first.starts_with("No files found") || first.starts_with("No matches found") {
        return Some("No matches".into());
    }
    let hits = output
        .lines()
        .filter(|line| !line.trim().is_empty() && !search_note(line.trim()))
        .count();
    let unit = match kind {
        SearchKind::Glob => "file",
        SearchKind::Grep => "line",
    };
    Some(counted(hits, unit))
}

/// `count` of `unit`: "1 file", "3 files".
pub fn counted(count: usize, unit: &str) -> String {
    if count == 1 {
        format!("1 {unit}")
    } else {
        format!("{count} {unit}s")
    }
}

/// The line at the top of a tool call: what it did (bold), what it acted on (a path,
/// pattern, URL or query, in the code font), a note in the secondary colour, and for
/// edits the added and removed line counts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToolSummary {
    pub title: String,
    pub subject: Option<String>,
    pub note: Option<String>,
    /// (added, removed) lines.
    pub counts: Option<(usize, usize)>,
}

/// What shows under a tool call's summary line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolBody {
    None,
    /// A shell command and, once it returned, its plain output (`None` when empty).
    Command {
        command: String,
        output: Option<String>,
        failed: bool,
    },
    /// An edit's diff, coloured by the file's grammar when known.
    Diff {
        lines: Vec<DiffLine>,
        grammar: Option<&'static str>,
    },
    /// A written file's text.
    File {
        text: String,
        grammar: Option<&'static str>,
    },
    /// A search's hits.
    Results(Vec<String>),
    Todos(Vec<TodoItem>),
    /// Another tool's input.
    Json(String),
}

/// How the chat shows one tool call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolView {
    pub summary: ToolSummary,
    pub body: ToolBody,
    /// The output of a call that failed, when the body does not show it already.
    pub error: Option<String>,
}

/// Text that is not blank, trimmed.
fn filled(text: Option<&str>) -> Option<String> {
    text.map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

/// "in <path>", "in <glob>" or "in <path> (<glob>)": where a search looked.
fn search_place(path: Option<&str>, glob: Option<&str>) -> Option<String> {
    match (filled(path), filled(glob)) {
        (Some(path), Some(glob)) => Some(format!("in {path} ({glob})")),
        (Some(place), None) | (None, Some(place)) => Some(format!("in {place}")),
        (None, None) => None,
    }
}

/// Notes joined with " · ".
fn notes(parts: impl IntoIterator<Item = Option<String>>) -> Option<String> {
    let parts: Vec<String> = parts.into_iter().flatten().collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// How the chat shows a tool call of `kind` and `label` to `tool` with `detail` and,
/// once it returned, `result`, in the project at `root`. A call saved without details
/// shows its old one-line activity text as its title.
pub fn tool_view(
    kind: ActivityKind,
    label: &str,
    tool: Option<&str>,
    detail: Option<&ToolDetail>,
    result: Option<&ToolResult>,
    root: &str,
) -> ToolView {
    let output = result.map(|result| {
        let output = plain_output(&result.output);
        if result.is_error {
            // Claude Code wraps the errors it reports in these tags.
            output
                .replace("<tool_use_error>", "")
                .replace("</tool_use_error>", "")
        } else {
            output
        }
    });
    let error = result
        .filter(|result| result.is_error)
        .and(output.clone())
        .filter(|output| !output.is_empty());
    let summary = |title: &str, subject: Option<&str>, note: Option<String>| ToolSummary {
        title: title.to_owned(),
        subject: subject.map(str::to_owned),
        note,
        counts: None,
    };
    let Some(detail) = detail else {
        return ToolView {
            summary: summary(&tandem_claude::view::activity_text(kind, label), None, None),
            body: ToolBody::None,
            error,
        };
    };
    let (summary, body) = match detail {
        ToolDetail::Bash {
            command,
            description,
            ..
        } => {
            let body = ToolBody::Command {
                command: command.clone(),
                output: output.filter(|output| !output.is_empty()),
                failed: result.is_some_and(|result| result.is_error),
            };
            return ToolView {
                summary: summary("Bash", None, filled(description.as_deref())),
                body,
                error: None,
            };
        }
        ToolDetail::Edit {
            path,
            old,
            new,
            replace_all,
            ..
        } => {
            let lines = line_diff(old, new);
            let note = replace_all.then(|| "every occurrence".to_owned());
            (
                ToolSummary {
                    counts: Some(diff_counts(&lines)),
                    ..summary("Edit", Some(path), note)
                },
                ToolBody::Diff {
                    lines,
                    grammar: tandem_claude::view::grammar_for_path(path),
                },
            )
        }
        ToolDetail::MultiEdit { path, edits, .. } => {
            let mut lines = Vec::new();
            for (index, edit) in edits.iter().enumerate() {
                if index > 0 {
                    lines.push(DiffLine {
                        sign: DiffSign::Gap,
                        text: String::new(),
                    });
                }
                lines.extend(line_diff(&edit.old, &edit.new));
            }
            (
                ToolSummary {
                    counts: Some(diff_counts(&lines)),
                    ..summary("Edit", Some(path), Some(counted(edits.len(), "edit")))
                },
                ToolBody::Diff {
                    lines,
                    grammar: tandem_claude::view::grammar_for_path(path),
                },
            )
        }
        ToolDetail::Write { path, content, .. } => (
            summary(
                "Write",
                Some(path),
                Some(counted(content.lines().count(), "line")),
            ),
            ToolBody::File {
                text: content.clone(),
                grammar: tandem_claude::view::grammar_for_path(path),
            },
        ),
        ToolDetail::Read {
            path,
            offset,
            limit,
            ..
        } => (
            summary("Read", Some(path), read_range(*offset, *limit)),
            ToolBody::None,
        ),
        ToolDetail::Grep {
            pattern,
            path,
            glob,
            ..
        } => search(
            SearchKind::Grep,
            pattern,
            search_place(path.as_deref(), glob.as_deref()),
            result.filter(|result| !result.is_error),
            root,
        ),
        ToolDetail::Glob { pattern, path, .. } => search(
            SearchKind::Glob,
            pattern,
            search_place(path.as_deref(), None),
            result.filter(|result| !result.is_error),
            root,
        ),
        ToolDetail::WebSearch { query, .. } => {
            (summary("Web search", Some(query), None), ToolBody::None)
        }
        ToolDetail::WebFetch { url, .. } => (summary("Fetch", Some(url), None), ToolBody::None),
        ToolDetail::TodoWrite { todos, .. } => {
            let done = todos
                .iter()
                .filter(|todo| todo.status == "completed")
                .count();
            let note = (!todos.is_empty()).then(|| format!("{done} of {} done", todos.len()));
            (summary("Todos", None, note), ToolBody::Todos(todos.clone()))
        }
        ToolDetail::Agent {
            description,
            subagent_type,
            ..
        } => (
            summary(
                "Agent",
                filled(subagent_type.as_deref()).as_deref(),
                filled(Some(description)),
            ),
            ToolBody::None,
        ),
        ToolDetail::Other { json, .. } => {
            let title = tool
                .filter(|tool| !tool.is_empty())
                .map_or_else(|| label.to_owned(), tandem_claude::view::tool_display_name);
            let pretty = serde_json::from_str::<serde_json::Value>(json)
                .ok()
                .and_then(|value| serde_json::to_string_pretty(&value).ok())
                .unwrap_or_else(|| json.clone());
            let body = if pretty.trim().is_empty() {
                ToolBody::None
            } else {
                ToolBody::Json(pretty)
            };
            (summary(&title, None, None), body)
        }
    };
    ToolView {
        summary,
        body,
        error,
    }
}

/// The summary and hits of a search for `pattern` in `place`.
fn search(
    kind: SearchKind,
    pattern: &str,
    place: Option<String>,
    result: Option<&ToolResult>,
    root: &str,
) -> (ToolSummary, ToolBody) {
    let count = result.and_then(|result| search_count(kind, &result.output));
    let hits = result.map_or_else(Vec::new, |result| search_results(&result.output, root));
    (
        ToolSummary {
            title: "Search".into(),
            subject: Some(pattern.to_owned()),
            note: notes([place, count]),
            counts: None,
        },
        if hits.is_empty() {
            ToolBody::None
        } else {
            ToolBody::Results(hits)
        },
    )
}

#[cfg(test)]
mod tests;
