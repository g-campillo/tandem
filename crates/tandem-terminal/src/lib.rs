use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::color::Colors as TermColors;
use alacritty_terminal::term::{Config, Term};
use alacritty_terminal::vte::ansi::{Color as TermColor, CursorShape, NamedColor, Processor, Rgb};
use anyhow::{Context as _, Result, ensure};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, IconName, Sizable, StyledExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use std::io::{Read, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;

/// The rows of the terminal.
const ROWS: u16 = 9;

/// The key context of the terminal view.
const KEY_CONTEXT: &str = "Terminal";

/// Key bindings that keep Tab and ⇧Tab for the shell while the terminal has focus. The
/// toolkit binds both to moving the focus in its `Root` context; a `NoAction` binding in
/// the deeper `Terminal` context switches those off there, so the keys reach
/// `TerminalView::key`. main.rs binds these.
pub fn key_bindings() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("tab", NoAction, Some(KEY_CONTEXT)),
        KeyBinding::new("shift-tab", NoAction, Some(KEY_CONTEXT)),
    ]
}

/// The bytes a named key sends to the shell, or `None` for a key that types its
/// character. ⇧Tab sends the back-tab sequence ESC [ Z, as xterm does.
fn named_key_bytes(key: &str, shift: bool) -> Option<&'static [u8]> {
    let bytes: &'static [u8] = match key {
        "enter" => b"\r",
        "backspace" => b"\x7f",
        "tab" if shift => b"\x1b[Z",
        "tab" => b"\t",
        "escape" => b"\x1b",
        "up" => b"\x1b[A",
        "down" => b"\x1b[B",
        "right" => b"\x1b[C",
        "left" => b"\x1b[D",
        _ => return None,
    };
    Some(bytes)
}

/// The font the terminal's output is drawn in.
#[derive(Clone, Debug, PartialEq)]
pub struct TerminalFont {
    pub family: SharedString,
    /// The size in pixels.
    pub size: f32,
    pub features: FontFeatures,
}

impl Default for TerminalFont {
    fn default() -> Self {
        Self {
            family: "Menlo".into(),
            size: 12.,
            features: FontFeatures::default(),
        }
    }
}

impl TerminalFont {
    /// The height of a row: one and a half times the size, in whole pixels.
    pub fn line_height(&self) -> f32 {
        (self.size * 1.5).round()
    }
}

/// The height of the terminal view in `font`: its rows, and 68 px for the buttons
/// above them and the padding.
pub fn view_height(font: &TerminalFont) -> f32 {
    f32::from(ROWS) * font.line_height() + 68.
}

/// The rows and columns that fill an output area `width` by `height` pixels, with cells
/// `cell_width` wide and rows `line_height` high: whole cells only, at least 3 rows and 40
/// columns, at most 300 of each. A size or cell that is not a finite positive number gives
/// the minimum.
pub fn fill_size(width: f32, height: f32, cell_width: f32, line_height: f32) -> (u16, u16) {
    let fit = |room: f32, cell: f32, least: u16| {
        if room.is_finite() && cell.is_finite() && cell > 0. {
            (room / cell).floor().clamp(f32::from(least), 300.) as u16
        } else {
            least
        }
    };
    (fit(height, line_height, 3), fit(width, cell_width, 40))
}

/// How many rows a scroll of `pixels` moves when a row is `line_height` high.
pub fn scroll_lines(pixels: f32, line_height: f32) -> i32 {
    if line_height > 0. && pixels.is_finite() {
        (pixels / line_height).round() as i32
    } else {
        0
    }
}

/// An empty element over the output area of a fill view. After layout it notes the area's
/// size in `room` and, when that size fits another grid than the `drawn` rows and
/// columns, asks for another frame, which resizes the grid. `Window::refresh` does nothing
/// while the window draws, so the request waits for the next frame.
fn fill_watch(
    room: Rc<std::cell::Cell<Option<(f32, f32)>>>,
    drawn: (u16, u16),
    cell_width: f32,
    line_height: f32,
) -> impl IntoElement {
    canvas(
        move |bounds, window, _| {
            let (width, height) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            room.set(Some((width, height)));
            if fill_size(width, height, cell_width, line_height) != drawn {
                window.on_next_frame(|window, _| window.refresh());
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// The cursor as the view draws it: its cell among the visible rows and the shape the
/// program asked for.
#[derive(Clone, Debug, PartialEq)]
struct CursorCell {
    /// The row, counted from the top of the visible rows.
    row: usize,
    column: usize,
    /// How many cells it covers: 2 on a wide character, otherwise 1.
    cells: usize,
    /// Never `CursorShape::Hidden`: a hidden cursor has no `CursorCell`.
    shape: CursorShape,
    /// The character under the cursor with its combining marks. A block cursor draws it
    /// in the background colour.
    text: String,
}

/// The visible row of a cursor on grid line `line` (0 is the top of the screen) while the
/// view is scrolled back `display_offset` rows, or `None` when that row is below the
/// `screen_lines` visible rows.
fn viewport_row(line: i32, display_offset: usize, screen_lines: usize) -> Option<usize> {
    let row = i64::from(line) + i64::try_from(display_offset).ok()?;
    usize::try_from(row).ok().filter(|row| *row < screen_lines)
}

/// The cursor of `term` as the view draws it, or `None` while the program hides it
/// (DECTCEM, `ESC [ ? 25 l`) or the view is scrolled back so far that its row is off
/// screen.
fn visible_cursor(term: &Term<Events>) -> Option<CursorCell> {
    // Alacritty reports a hidden cursor as `CursorShape::Hidden` and moves a cursor on
    // the right half of a wide character to its left half.
    let cursor = term.renderable_content().cursor;
    if cursor.shape == CursorShape::Hidden {
        return None;
    }
    let row = viewport_row(
        cursor.point.line.0,
        term.grid().display_offset(),
        term.screen_lines(),
    )?;
    let cell = &term.grid()[cursor.point];
    let cells = if cell.flags.contains(Flags::WIDE_CHAR) {
        2
    } else {
        1
    };
    let mut text = String::from(cell.c);
    if let Some(extra) = cell.zerowidth() {
        text.extend(extra);
    }
    Some(CursorCell {
        row,
        column: cursor.point.column.0,
        cells,
        shape: cursor.shape,
        text,
    })
}

/// How the cursor is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CursorLook {
    /// A filled cell; the character under it is drawn in the background colour.
    Block,
    /// A bar under the cell.
    Underline,
    /// A bar at the cell's left edge.
    Beam,
    /// The cell's outline.
    Hollow,
}

/// How a cursor the program shaped `shape` is drawn: as asked while the terminal has
/// focus, as a hollow block without focus, and not at all when the program hides it.
fn cursor_look(shape: CursorShape, focused: bool) -> Option<CursorLook> {
    match shape {
        CursorShape::Hidden => None,
        _ if !focused => Some(CursorLook::Hollow),
        CursorShape::Block => Some(CursorLook::Block),
        CursorShape::Underline => Some(CursorLook::Underline),
        CursorShape::Beam => Some(CursorLook::Beam),
        CursorShape::HollowBlock => Some(CursorLook::Hollow),
    }
}

/// How long a blinking cursor stays on, and then off.
const BLINK: Duration = Duration::from_millis(500);

/// Whether the cursor is drawn `elapsed` after its blink last restarted (on focus, a key
/// press or new output). Without focus it is always drawn; with focus it is on for the
/// first 500 ms, off for the next 500 ms, and so on. Under Reduce motion it never blinks.
fn cursor_on(focused: bool, reduce_motion: bool, elapsed: Duration) -> bool {
    !focused || reduce_motion || (elapsed.as_nanos() / BLINK.as_nanos()).is_multiple_of(2)
}

/// How long after `elapsed` a blinking cursor next turns on or off: more than zero and
/// at most 500 ms.
fn next_blink(elapsed: Duration) -> Duration {
    let into = elapsed.as_nanos() % BLINK.as_nanos();
    BLINK - Duration::from_nanos(u64::try_from(into).unwrap_or(0))
}

/// The thickness of a beam or an underline cursor, in pixels.
const BAR: f32 = 2.;

/// Where the cursor is drawn, in pixels from the top left corner of the output.
#[derive(Clone, Copy, Debug, PartialEq)]
struct CursorRect {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

/// The rectangle `look` paints for `cursor` when a cell is `cell_width` wide and a row
/// `line_height` high.
fn cursor_rect(
    look: CursorLook,
    cursor: &CursorCell,
    cell_width: f32,
    line_height: f32,
) -> CursorRect {
    let x = cursor.column as f32 * cell_width;
    let y = cursor.row as f32 * line_height;
    let width = cursor.cells as f32 * cell_width;
    match look {
        CursorLook::Block | CursorLook::Hollow => CursorRect {
            x,
            y,
            width,
            height: line_height,
        },
        CursorLook::Beam => CursorRect {
            x,
            y,
            width: BAR,
            height: line_height,
        },
        CursorLook::Underline => CursorRect {
            x,
            y: y + line_height - BAR,
            width,
            height: BAR,
        },
    }
}

#[derive(Clone, Copy)]
struct Size {
    rows: u16,
    cols: u16,
}
impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows.into()
    }
    fn screen_lines(&self) -> usize {
        self.rows.into()
    }
    fn columns(&self) -> usize {
        self.cols.into()
    }
}
impl Size {
    fn pty(self) -> PtySize {
        PtySize {
            rows: self.rows,
            cols: self.cols,
            pixel_width: 0,
            pixel_height: 0,
        }
    }
}

type Writer = Arc<Mutex<Box<dyn Write + Send>>>;
struct Events(Writer);
impl EventListener for Events {
    fn send_event(&self, event: Event) {
        if let Event::PtyWrite(text) = event
            && let Ok(mut writer) = self.0.lock()
        {
            let _ = writer.write_all(text.as_bytes());
        }
        // No OSC clipboard writes, external links, or host actions in this probe.
    }
}

pub struct Terminal {
    master: Box<dyn MasterPty + Send>,
    writer: Writer,
    child: Box<dyn Child + Send + Sync>,
    grid: Arc<Mutex<Term<Events>>>,
    revision: Arc<AtomicU64>,
}

/// The command that starts the user's shell in `cwd`: `$SHELL` (else the account's shell,
/// else /bin/sh), started as a login shell the way Terminal starts it (`argv[0]` is "-zsh"),
/// so it reads the user's startup files: their prompt, aliases, functions and PATH.
fn shell_command(cwd: &Path) -> CommandBuilder {
    // A builder without arguments runs portable-pty's default program: the shell above,
    // as a login shell.
    let mut command = CommandBuilder::new_default_prog();
    command.cwd(cwd);
    command.env("TERM", "xterm-256color");
    // Programs may send 24-bit colour, and macOS `ls` colours its output only with CLICOLOR
    // set. The user's startup files can still change either.
    command.env("COLORTERM", "truecolor");
    command.env("CLICOLOR", "1");
    // Name this terminal to the shell. A Tandem started from Terminal would otherwise pass
    // on Terminal's name and session, and macOS's /etc/zshrc would then load Terminal's
    // session restore (/etc/zshrc_Apple_Terminal) here.
    command.env("TERM_PROGRAM", "Tandem");
    command.env("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION"));
    command.env_remove("TERM_SESSION_ID");
    // Finder launches have a sparse PATH. Add the usual tool folders after the inherited
    // ones; the shell's startup files (path_helper, Homebrew's shellenv) put theirs first.
    let mut paths: Vec<PathBuf> =
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    if let Some(home) = std::env::var_os("HOME") {
        for candidate in [
            PathBuf::from(home).join(".cargo/bin"),
            PathBuf::from("/opt/homebrew/bin"),
            PathBuf::from("/usr/local/bin"),
        ] {
            if candidate.is_dir() && !paths.contains(&candidate) {
                paths.push(candidate);
            }
        }
    }
    if let Ok(path) = std::env::join_paths(paths) {
        command.env("PATH", path);
    }
    command
}

impl Terminal {
    /// Starts the user's shell (see `shell_command`) in `cwd`.
    pub fn new(cwd: &Path) -> Result<Self> {
        Self::spawn(shell_command(cwd))
    }

    /// Runs `command` in a new PTY of the terminal's size and reads its output into the grid.
    fn spawn(command: CommandBuilder) -> Result<Self> {
        let size = Size {
            rows: ROWS,
            cols: 100,
        };
        let pair = native_pty_system().openpty(size.pty())?;
        let child = pair.slave.spawn_command(command)?;
        let mut reader = pair.master.try_clone_reader()?;
        let writer = Arc::new(Mutex::new(pair.master.take_writer()?));
        let grid = Arc::new(Mutex::new(Term::new(
            Config {
                scrolling_history: 2000,
                ..Default::default()
            },
            &size,
            Events(writer.clone()),
        )));
        let revision = Arc::new(AtomicU64::new(0));
        let updated = revision.clone();
        let output = grid.clone();
        std::thread::spawn(move || {
            let mut parser: Processor = Processor::new();
            let mut bytes = [0u8; 4096];
            while let Ok(length) = reader.read(&mut bytes) {
                if length == 0 {
                    break;
                }
                if let Ok(mut term) = output.lock() {
                    parser.advance(&mut *term, &bytes[..length]);
                } else {
                    break;
                }
                updated.fetch_add(1, Ordering::Relaxed);
            }
        });
        Ok(Self {
            master: pair.master,
            writer,
            child,
            grid,
            revision,
        })
    }

    fn send(&self, bytes: &[u8]) -> Result<()> {
        self.scroll(Scroll::Bottom);
        let mut writer = self
            .writer
            .lock()
            .map_err(|_| anyhow::anyhow!("terminal writer unavailable"))?;
        writer.write_all(bytes)?;
        writer.flush()?;
        Ok(())
    }

    fn text(&self) -> String {
        let Ok(term) = self.grid.lock() else {
            return String::new();
        };
        visible_text(&term)
    }

    /// The visible text, the visible rows with their looks and the cursor, read under one
    /// lock so that they agree.
    fn snapshot(&self) -> (String, Vec<StyledRow>, Option<CursorCell>) {
        let Ok(term) = self.grid.lock() else {
            return (String::new(), Vec::new(), None);
        };
        (
            visible_text(&term),
            styled_rows(&term),
            visible_cursor(&term),
        )
    }

    fn resize(&self, rows: u16, cols: u16) -> Result<()> {
        let size = Size { rows, cols };
        self.master.resize(size.pty())?;
        self.grid
            .lock()
            .map_err(|_| anyhow::anyhow!("terminal grid unavailable"))?
            .resize(size);
        self.revision.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

fn visible_text(term: &Term<Events>) -> String {
    let mut lines = vec![String::new(); term.screen_lines()];
    for cell in term.grid().display_iter() {
        if cell
            .cell
            .flags
            .contains(alacritty_terminal::term::cell::Flags::WIDE_CHAR_SPACER)
        {
            continue;
        }
        let row = cell.point.line.0 + term.grid().display_offset() as i32;
        if let Some(line) = lines.get_mut(row as usize) {
            line.push(cell.cell.c);
            if let Some(extra) = cell.cell.zerowidth() {
                line.extend(extra);
            }
        }
    }
    lines
        .into_iter()
        .map(|line| line.trim_end().to_string())
        .collect::<Vec<_>>()
        .join("\n")
}

/// A colour as the view paints it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Ink {
    /// The theme's text colour.
    #[default]
    Text,
    /// The theme's background colour, for inverse video of default text.
    Back,
    /// Entry `n` of the 256-colour palette. Entries 0–15 come from `ANSI_DARK` or
    /// `ANSI_LIGHT` when the row is drawn, so a theme change recolours the output at once.
    Indexed(u8),
    /// An exact colour: 24-bit colour, or a palette entry the program redefined (OSC 4).
    Rgb(Rgb),
}

/// How a cell's underline is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum UnderlineLook {
    #[default]
    None,
    /// Single, double, dotted and dashed underlines.
    Straight,
    /// A curly underline (SGR 4:3).
    Wavy,
}

/// How a run of cells is drawn. The default is plain text in the theme's colours.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct CellLook {
    fg: Ink,
    /// `None`: no background of its own, so the panel shows through.
    bg: Option<Ink>,
    bold: bool,
    dim: bool,
    italic: bool,
    underline: UnderlineLook,
    strikeout: bool,
}

/// One visible row as the view draws it.
#[derive(Clone, Debug, Default, PartialEq)]
struct StyledRow {
    text: String,
    /// Byte ranges of `text`, in order, together covering all of it, each with the look
    /// of its cells. Neighbouring ranges have different looks.
    spans: Vec<(Range<usize>, CellLook)>,
}

/// The colour `value` written as 0xRRGGBB.
const fn hex(value: u32) -> Rgb {
    Rgb {
        r: (value >> 16) as u8,
        g: (value >> 8) as u8,
        b: value as u8,
    }
}

/// The 16 ANSI colours in Tandem's dark look: black, red, green, yellow, blue, magenta, cyan
/// and white, then their bright variants. Each has a contrast of at least 4.5:1 on the panel
/// and on the glass behind it. Black is a visible grey because zsh-syntax-highlighting draws
/// comments in black.
const ANSI_DARK: [Rgb; 16] = [
    hex(0x8B8B8B),
    hex(0xFF7B72),
    hex(0x3FB950),
    hex(0xD29922),
    hex(0x58A6FF),
    hex(0xBC8CFF),
    hex(0x39C5CF),
    hex(0xC8C8C8),
    hex(0xA0A0A0),
    hex(0xFFA198),
    hex(0x56D364),
    hex(0xE3B341),
    hex(0x79C0FF),
    hex(0xD2A8FF),
    hex(0x56D4DD),
    hex(0xFFFFFF),
];

/// The 16 ANSI colours in Tandem's light look, in the order of `ANSI_DARK`. Each has a
/// contrast of at least 4.5:1 on the panel and on the glass behind it. White is a mid grey,
/// for the same reason black is a grey in the dark look: programs draw text in it.
const ANSI_LIGHT: [Rgb; 16] = [
    hex(0x1F1F1F),
    hex(0xCE222E),
    hex(0x116329),
    hex(0x4D2D00),
    hex(0x0966D5),
    hex(0x7C4AD9),
    hex(0x17757C),
    hex(0x5E5E5E),
    hex(0x474747),
    hex(0xA40E26),
    hex(0x197A35),
    hex(0x633C01),
    hex(0x1669C6),
    hex(0x7A51CD),
    hex(0x267387),
    hex(0x6A6A6A),
];

/// Entry `index` of the xterm 256-colour palette in the dark or light look: the 16 ANSI
/// colours of that look, a 6×6×6 colour cube, then 24 greys.
fn indexed_rgb(index: u8, dark: bool) -> Rgb {
    const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    match index {
        0..=15 => {
            let ansi = if dark { &ANSI_DARK } else { &ANSI_LIGHT };
            ansi[usize::from(index)]
        }
        16..=231 => {
            let i = usize::from(index - 16);
            Rgb {
                r: LEVELS[i / 36],
                g: LEVELS[i / 6 % 6],
                b: LEVELS[i % 6],
            }
        }
        _ => {
            let level = 8 + 10 * (index - 232);
            Rgb {
                r: level,
                g: level,
                b: level,
            }
        }
    }
}

/// The colour `ink` paints in the dark or light look, or `None` for the theme's text and
/// background colours, which the view takes from the theme.
fn ink_rgb(ink: Ink, dark: bool) -> Option<Rgb> {
    match ink {
        Ink::Indexed(index) => Some(indexed_rgb(index, dark)),
        Ink::Rgb(color) => Some(color),
        Ink::Text | Ink::Back => None,
    }
}

/// The ink of a cell colour, and whether the colour is a dim one. Palette entries the
/// program redefined in `colors` (OSC 4) become exact colours.
fn cell_ink(color: TermColor, colors: &TermColors) -> (Ink, bool) {
    let palette = |index: u8| colors[usize::from(index)].map_or(Ink::Indexed(index), Ink::Rgb);
    match color {
        TermColor::Spec(color) => (Ink::Rgb(color), false),
        TermColor::Indexed(index) => (palette(index), false),
        TermColor::Named(name) if (name as usize) < 16 => (palette(name as u8), false),
        TermColor::Named(NamedColor::Background) => (Ink::Back, false),
        TermColor::Named(NamedColor::DimForeground) => (Ink::Text, true),
        TermColor::Named(name) if (NamedColor::DimBlack..=NamedColor::DimWhite).contains(&name) => {
            (
                palette((name as usize - NamedColor::DimBlack as usize) as u8),
                true,
            )
        }
        // The foreground, the bright foreground and the cursor colour.
        TermColor::Named(_) => (Ink::Text, false),
    }
}

/// How `cell` is drawn: its colours, with inverse and hidden text applied, and its text
/// attributes. Bold does not brighten the colours.
fn cell_look(cell: &Cell, colors: &TermColors) -> CellLook {
    let (mut fg, dim_color) = cell_ink(cell.fg, colors);
    // The default background paints nothing.
    let mut bg = Some(cell_ink(cell.bg, colors).0).filter(|ink| *ink != Ink::Back);
    let flags = cell.flags;
    if flags.contains(Flags::INVERSE) {
        (fg, bg) = (bg.unwrap_or(Ink::Back), Some(fg));
    }
    if flags.contains(Flags::HIDDEN) {
        fg = bg.unwrap_or(Ink::Back);
    }
    let underline = if flags.contains(Flags::UNDERCURL) {
        UnderlineLook::Wavy
    } else if flags.intersects(
        Flags::UNDERLINE
            | Flags::DOUBLE_UNDERLINE
            | Flags::DOTTED_UNDERLINE
            | Flags::DASHED_UNDERLINE,
    ) {
        UnderlineLook::Straight
    } else {
        UnderlineLook::None
    };
    CellLook {
        fg,
        bg,
        bold: flags.contains(Flags::BOLD),
        dim: flags.contains(Flags::DIM) || dim_color,
        italic: flags.contains(Flags::ITALIC),
        underline,
        strikeout: flags.contains(Flags::STRIKEOUT),
    }
}

/// The visible rows of `term` with their looks: each row's text, without its trailing blank
/// cells, in spans of neighbouring cells that look the same.
fn styled_rows(term: &Term<Events>) -> Vec<StyledRow> {
    let mut rows = vec![StyledRow::default(); term.screen_lines()];
    // How much of each row's text to keep: up to the end of its last cell that is not blank.
    let mut kept = vec![0; rows.len()];
    for cell in term.grid().display_iter() {
        if cell.cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
            continue;
        }
        let line = cell.point.line.0 + term.grid().display_offset() as i32;
        let Some(index) = usize::try_from(line)
            .ok()
            .filter(|index| *index < rows.len())
        else {
            continue;
        };
        let row = &mut rows[index];
        let start = row.text.len();
        row.text.push(cell.cell.c);
        let marks = cell.cell.zerowidth().unwrap_or_default();
        row.text.extend(marks);
        let end = row.text.len();
        let look = cell_look(cell.cell, term.colors());
        match row.spans.last_mut() {
            Some((range, last)) if *last == look => range.end = end,
            _ => row.spans.push((start..end, look)),
        }
        // A blank cell shows nothing: a space without marks, background, underline or
        // strikeout. Coloured spaces, such as a status bar's, are kept.
        let blank = cell.cell.c == ' '
            && marks.is_empty()
            && look.bg.is_none()
            && look.underline == UnderlineLook::None
            && !look.strikeout;
        if !blank {
            kept[index] = end;
        }
    }
    for (row, end) in rows.iter_mut().zip(kept) {
        row.text.truncate(end);
        row.spans.retain_mut(|(range, _)| {
            range.end = range.end.min(end);
            range.start < range.end
        });
    }
    rows
}

/// How much dim (faint) text fades.
const DIM_FADE: f32 = 0.4;

/// `color` as a GPUI colour.
fn hsla(color: Rgb) -> Hsla {
    rgb((u32::from(color.r) << 16) | (u32::from(color.g) << 8) | u32::from(color.b)).into()
}

/// The toolkit style that draws `look` in the theme of `cx`: default text and background
/// follow the theme, and palette colours use the theme's dark or light set.
fn highlight(look: CellLook, cx: &App) -> HighlightStyle {
    let dark = cx.theme().mode.is_dark();
    let paint = |ink: Ink| match ink_rgb(ink, dark) {
        Some(color) => hsla(color),
        None if ink == Ink::Back => cx.theme().background.alpha(1.),
        None => cx.theme().foreground,
    };
    HighlightStyle {
        color: Some(paint(look.fg)),
        background_color: look.bg.map(paint),
        font_weight: look.bold.then_some(FontWeight::BOLD),
        font_style: look.italic.then_some(FontStyle::Italic),
        underline: (look.underline != UnderlineLook::None).then(|| UnderlineStyle {
            thickness: px(1.),
            wavy: look.underline == UnderlineLook::Wavy,
            ..Default::default()
        }),
        strikethrough: look.strikeout.then(|| StrikethroughStyle {
            thickness: px(1.),
            ..Default::default()
        }),
        fade_out: look.dim.then_some(DIM_FADE),
    }
}

impl Terminal {
    fn scroll(&self, scroll: Scroll) {
        if let Ok(mut term) = self.grid.lock() {
            term.scroll_display(scroll);
        }
        self.revision.fetch_add(1, Ordering::Relaxed);
    }
    fn is_busy(&self) -> bool {
        #[cfg(unix)]
        {
            self.master
                .process_group_leader()
                .zip(self.child.process_id())
                .is_some_and(|(foreground, shell)| foreground != shell as i32)
        }
        #[cfg(not(unix))]
        {
            false
        }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Some(foreground) = self.master.process_group_leader()
            && foreground > 1
        {
            // This group belongs to our own PTY, never to the caller's shell.
            unsafe {
                libc::kill(-foreground, libc::SIGHUP);
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub struct TerminalView {
    terminal: Terminal,
    focus: FocusHandle,
    text: String,
    /// The visible rows with their colours and styles, as of the last output.
    rows: Vec<StyledRow>,
    revision: u64,
    columns: u16,
    /// The rows of the terminal's grid; `ROWS` until a fill view resizes it.
    screen_rows: u16,
    /// Whether the view fills its parent's height and fits the grid to it (`filling`).
    fill: bool,
    /// The output area's width and height at its last layout, in a fill view.
    room: Rc<std::cell::Cell<Option<(f32, f32)>>>,
    font: TerminalFont,
    /// The cursor as of the last output; `None` while it is hidden or scrolled off.
    cursor: Option<CursorCell>,
    /// Whether the terminal has keyboard focus in the active window. Only then does the
    /// cursor blink.
    focused: bool,
    /// When the blink last restarted: on focus, a key press or new output.
    blink_origin: Instant,
    /// Redraws the view each time the cursor turns on or off. It runs only while the
    /// terminal is focused; dropping it stops the blink.
    blink: Option<Task<()>>,
    /// The focus, blur and window activation watchers, made on the first render because
    /// they need the window.
    watchers: Vec<Subscription>,
}

pub fn start() -> Result<Terminal> {
    let home = PathBuf::from(std::env::var_os("HOME").context("HOME unavailable")?);
    let cwd = home.join("Library/Caches/Tandem/m0-terminal");
    std::fs::create_dir_all(&cwd)?;
    Terminal::new(&cwd)
}

impl TerminalView {
    pub fn resize_columns(&mut self, columns: u16) {
        self.resize_to(ROWS, columns.clamp(40, 300));
    }

    /// The view fills its parent: its rows and columns follow the output area's size. The
    /// Agents view's terminal pane uses it; the Code view's panel keeps 9 rows.
    pub fn filling(mut self) -> Self {
        self.fill = true;
        self
    }

    /// Resizes the grid and the PTY to `rows` by `columns` when that differs from now.
    fn resize_to(&mut self, rows: u16, columns: u16) {
        if (rows, columns) != (self.screen_rows, self.columns)
            && self.terminal.resize(rows, columns).is_ok()
        {
            self.screen_rows = rows;
            self.columns = columns;
        }
    }

    pub fn is_busy(&self) -> bool {
        self.terminal.is_busy()
    }
    pub fn new(terminal: Terminal, cx: &mut Context<Self>) -> Self {
        cx.spawn(async move |view, cx| {
            loop {
                smol::Timer::after(Duration::from_millis(33)).await;
                if view
                    .update(cx, |view, cx| {
                        let revision = view.terminal.revision.load(Ordering::Relaxed);
                        if revision != view.revision {
                            view.revision = revision;
                            (view.text, view.rows, view.cursor) = view.terminal.snapshot();
                            view.restart_blink(cx);
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        Self {
            terminal,
            focus: cx.focus_handle(),
            text: String::new(),
            rows: Vec::new(),
            revision: 0,
            columns: 100,
            screen_rows: ROWS,
            fill: false,
            room: Rc::default(),
            font: TerminalFont::default(),
            cursor: None,
            focused: false,
            blink_origin: Instant::now(),
            blink: None,
            watchers: Vec::new(),
        }
    }

    /// Shows the cursor at once and blinks it from now on, while the terminal is focused.
    /// Without focus it does nothing: the cursor is a steady hollow block then. Under
    /// Reduce motion it stops the blink, and the cursor stays on.
    fn restart_blink(&mut self, cx: &mut Context<Self>) {
        if !self.focused {
            return;
        }
        // A steady cursor needs no timer.
        if cx.reduce_motion() {
            self.blink = None;
            cx.notify();
            return;
        }
        let origin = Instant::now();
        self.blink_origin = origin;
        // Replacing the task drops, and so cancels, the one timed from the old origin.
        self.blink = Some(cx.spawn(async move |view, cx| {
            loop {
                smol::Timer::after(next_blink(origin.elapsed())).await;
                if view
                    .update(cx, |view, cx| {
                        // A hidden cursor has nothing to blink, so skip the redraw.
                        if view.cursor.is_some() {
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
        cx.notify();
    }

    /// Follows keyboard focus and the window's activation: the cursor is drawn as the
    /// program asks only while the terminal has focus in the active window, and as a
    /// hollow block otherwise.
    fn sync_focus(&mut self, window: &Window, cx: &mut Context<Self>) {
        let focused = self.focus.is_focused(window) && window.is_window_active();
        if focused != self.focused {
            self.focused = focused;
            if focused {
                self.restart_blink(cx);
            } else {
                self.blink = None;
            }
            cx.notify();
        }
    }

    /// The cursor drawn over the output at its cell, or `None` while it is hidden or in the
    /// off half of its blink.
    fn cursor_overlay(&self, cell_width: f32, line_height: f32, cx: &App) -> Option<Div> {
        let cursor = self.cursor.as_ref()?;
        let look = cursor_look(cursor.shape, self.focused)?;
        if !cursor_on(
            self.focused,
            cx.reduce_motion(),
            self.blink_origin.elapsed(),
        ) {
            return None;
        }
        let rect = cursor_rect(look, cursor, cell_width, line_height);
        let ink = cx.theme().foreground;
        let overlay = div()
            .absolute()
            .left(px(rect.x))
            .top(px(rect.y))
            .w(px(rect.width))
            .h(px(rect.height));
        Some(match look {
            // Inverse video: the cell in the text colour, its character in the background
            // colour, so the character stays readable.
            CursorLook::Block => overlay
                .bg(ink)
                .overflow_hidden()
                .whitespace_nowrap()
                .text_color(cx.theme().background.alpha(1.))
                .child(cursor.text.clone()),
            CursorLook::Hollow => overlay.border_1().border_color(ink),
            CursorLook::Beam | CursorLook::Underline => overlay.bg(ink),
        })
    }

    /// Draws the output in `font` from now on.
    pub fn set_font(&mut self, font: TerminalFont, cx: &mut Context<Self>) {
        if self.font != font {
            self.font = font;
            cx.notify();
        }
    }

    /// The width of one character of the terminal's font, in pixels.
    pub fn cell_width(&self, window: &Window) -> f32 {
        let font = Font {
            family: self.font.family.clone(),
            features: self.font.features.clone(),
            fallbacks: None,
            weight: FontWeight::NORMAL,
            style: FontStyle::Normal,
        };
        let id = window.text_system().resolve_font(&font);
        window
            .text_system()
            .ch_advance(id, px(self.font.size))
            .map_or(self.font.size * 0.6, f32::from)
    }

    fn key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        let bytes = if key.modifiers.platform && key.key == "v" {
            cx.read_from_clipboard()
                .and_then(|item| item.text())
                .unwrap_or_default()
                .into_bytes()
        } else if key.modifiers.control && key.key.len() == 1 {
            vec![key.key.as_bytes()[0] & 0x1f]
        } else if key.modifiers.platform {
            return;
        } else if let Some(bytes) = named_key_bytes(&key.key, key.modifiers.shift) {
            bytes.to_vec()
        } else {
            key.key_char.as_deref().unwrap_or("").as_bytes().to_vec()
        };
        if !bytes.is_empty() {
            let _ = self.terminal.send(&bytes);
            self.restart_blink(cx);
            cx.stop_propagation();
        }
    }
}

impl Focusable for TerminalView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for TerminalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.watchers.is_empty() {
            self.watchers = vec![
                cx.on_focus(&self.focus, window, |this, window, cx| {
                    this.sync_focus(window, cx)
                }),
                cx.on_blur(&self.focus, window, |this, window, cx| {
                    this.sync_focus(window, cx)
                }),
                cx.observe_window_activation(window, |this, window, cx| {
                    this.sync_focus(window, cx)
                }),
            ];
            // The watchers start listening after this frame, so a terminal focused before its
            // first frame (opening it focuses it) would miss its focus event and draw an
            // unfocused cursor.
            self.sync_focus(window, cx);
        }
        let line = self.font.line_height();
        let cell = self.cell_width(window);
        let watch = self.fill.then(|| {
            if let Some((width, height)) = self.room.get() {
                let (rows, columns) = fill_size(width, height, cell, line);
                self.resize_to(rows, columns);
            }
            fill_watch(
                self.room.clone(),
                (self.screen_rows, self.columns),
                cell,
                line,
            )
        });
        let cursor = self.cursor_overlay(cell, line, cx);
        let ring = if self.focus.is_focused(window) {
            cx.theme().ring
        } else {
            Hsla::transparent_black()
        };
        div()
            .id("human-terminal")
            .role(Role::Group)
            .aria_label(
                "Human terminal. Click to type. Control C interrupts the foreground command.",
            )
            .track_focus(&self.focus)
            .key_context(KEY_CONTEXT)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| window.focus(&this.focus, cx)),
            )
            .on_key_down(cx.listener(|this, event, _, cx| this.key(event, cx)))
            .on_scroll(cx.listener(move |this, event: &ScrollEvent, _, cx| {
                let lines = scroll_lines(f32::from(event.delta.pixel_delta(px(line)).y), line);
                this.terminal.scroll(Scroll::Delta(lines));
                cx.stop_propagation();
            }))
            .v_flex()
            .w_full()
            .min_w_0()
            .when(self.fill, |root| root.h_full())
            .when(!self.fill, |root| {
                root.h(px(view_height(&self.font))).flex_shrink_0()
            })
            .overflow_hidden()
            // The view clips what lies outside it, so the toolkit's focus ring, drawn outside
            // the edge, would not show. A border inside the edge carries the focus instead,
            // transparent without it so nothing moves. The padding gives up the border's
            // pixel, so the content keeps the inset the panel's sizing counts on.
            .border_1()
            .border_color(ring)
            .rounded(cx.theme().radius_lg)
            .p(window.rem_size() * 0.5 - px(1.))
            .text_color(cx.theme().foreground)
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .min_w_0()
                    .flex_shrink_0()
                    .gap_1()
                    .mb_1()
                    .child(
                        Button::new("terminal-interrupt")
                            .icon(IconName::Square)
                            .small()
                            .ghost()
                            .accessibility_label("Interrupt")
                            .tooltip("Interrupt  ⌃C")
                            .on_click(cx.listener(|this, _, _, _| {
                                let _ = this.terminal.send(&[3]);
                            })),
                    )
                    .child(
                        Button::new("terminal-copy")
                            .icon(IconName::Copy)
                            .small()
                            .ghost()
                            .accessibility_label("Copy Visible Output")
                            .tooltip("Copy Visible Output")
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(this.text.clone()))
                            })),
                    )
                    .child(
                        Button::new("terminal-bottom")
                            .icon(IconName::ArrowDown)
                            .small()
                            .ghost()
                            .accessibility_label("Latest Output")
                            .tooltip("Latest Output")
                            .on_click(
                                cx.listener(|this, _, _, _| this.terminal.scroll(Scroll::Bottom)),
                            ),
                    ),
            )
            .child(
                div()
                    .id("terminal-output")
                    .relative()
                    .role(Role::Label)
                    .aria_label(self.text.clone())
                    .font_family(self.font.family.clone())
                    .font_features(self.font.features.clone())
                    .text_size(px(self.font.size))
                    .line_height(px(line))
                    .when(self.fill, |output| output.flex_1().min_h_0())
                    .children(self.rows.iter().map(|row| {
                        // Default text keeps the style it inherits.
                        let highlights = row
                            .spans
                            .iter()
                            .filter(|(_, look)| *look != CellLook::default())
                            .map(|(range, look)| (range.clone(), highlight(*look, cx)));
                        div()
                            .h(px(line))
                            .child(StyledText::new(row.text.clone()).with_highlights(highlights))
                    }))
                    .children(cursor)
                    .children(watch),
            )
    }
}

fn wait_for_line(terminal: &Terminal, expected: &str) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if terminal.text().lines().any(|line| line.trim() == expected) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    anyhow::bail!(
        "terminal fixture did not produce {expected:?}; fixture grid: {:?}",
        terminal.text()
    )
}

pub fn check() -> Result<()> {
    let home = PathBuf::from(std::env::var_os("HOME").context("HOME unavailable")?);
    let cwd = home.join("Library/Caches/Tandem/m0-terminal");
    std::fs::create_dir_all(&cwd)?;
    let terminal = Terminal::new(&cwd)?;
    let pid = terminal
        .child
        .process_id()
        .context("terminal child PID unavailable")?;
    terminal.send("printf '\\033[31mTANDEM_UNICODE_café\\033[0m\\n'\r".as_bytes())?;
    wait_for_line(&terminal, "TANDEM_UNICODE_café")?;
    terminal.resize(10, 100)?;
    terminal.send(b"stty size\r")?;
    wait_for_line(&terminal, "10 100")?;
    terminal.send(b"sleep 30\r")?;
    std::thread::sleep(Duration::from_millis(150));
    terminal.send(&[3])?;
    terminal.send(b"printf 'TANDEM_AFTER_INTERRUPT\\n'\r")?;
    wait_for_line(&terminal, "TANDEM_AFTER_INTERRUPT")?;
    drop(terminal);
    let alive = std::process::Command::new("/bin/kill")
        .args(["-0", &pid.to_string()])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()?
        .success();
    ensure!(!alive, "terminal child survived cleanup");
    let receipt = serde_json::json!({"gate": "M0-B terminal slice", "pty": "portable-pty 0.9.0", "engine": "alacritty_terminal 0.26.0", "unicode_and_ansi": true, "resize": true, "ctrl_c": true, "child_reaped": true,
        "limitations": ["probe renderer uses plain monochrome cells", "selection/scrollback UI and terminal IME are not implemented", "the cursor is placed by cell width, so it can sit off its character on a line with wide characters drawn in a fallback font"]});
    std::fs::write(
        ".tandem-local/m0/terminal-receipt.json",
        serde_json::to_string_pretty(&receipt)?,
    )?;
    println!("Native PTY, terminal parsing, resize, Ctrl-C and child cleanup passed.");
    Ok(())
}
