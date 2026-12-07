use super::{
    ANSI_DARK, ANSI_LIGHT, BAR, BLINK, CellLook, CursorCell, CursorLook, CursorRect, Events, Ink,
    Size, StyledRow, Terminal, TerminalFont, UnderlineLook, Writer, cell_ink, cursor_look,
    cursor_on, cursor_rect, fill_size, hex, indexed_rgb, ink_rgb, key_bindings, named_key_bytes,
    next_blink, scroll_lines, shell_command, styled_rows, view_height, viewport_row,
    visible_cursor, visible_text, wait_for_line,
};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::term::color::Colors as TermColors;
use alacritty_terminal::term::{Config, Term};
use alacritty_terminal::vte::ansi::{Color as TermColor, CursorShape, NamedColor, Processor, Rgb};
use gpui_kit::{KeyBinding, KeyContext, Keymap, Keystroke, actions};
use std::ffi::OsStr;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// zsh as a login shell in `project`, reading its startup files from `zdotdir` (with a
/// `.zshrc` holding `zshrc`) instead of the developer's own.
fn zsh_terminal(project: &Path, zdotdir: &Path, zshrc: &str) -> Terminal {
    std::fs::write(zdotdir.join(".zshrc"), zshrc).unwrap();
    let mut command = shell_command(project);
    command.env("SHELL", "/bin/zsh");
    command.env("ZDOTDIR", zdotdir);
    Terminal::spawn(command).unwrap()
}

/// The test shells' startup file: a known prompt.
const TEST_ZSHRC: &str = "PS1='tandem-test> '\n";

/// Polls the terminal's text every 20 ms for up to 5 s until `done` holds for it, and
/// panics with `what` and the grid if it never does.
fn wait_until(terminal: &Terminal, what: &str, done: impl Fn(&str) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if done(&terminal.text()) {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!(
        "the terminal never showed {what}; grid: {:?}",
        terminal.text()
    );
}

// Stands in for the toolkit's focus-moving Tab actions.
actions!(terminal_test, [MoveFocus]);

#[test]
fn scrollback_is_bounded_and_viewport_mapping_includes_history() {
    let writer: Writer = Arc::new(Mutex::new(Box::new(std::io::sink())));
    let mut term = Term::new(
        Config {
            scrolling_history: 2000,
            ..Default::default()
        },
        &Size { rows: 3, cols: 30 },
        Events(writer),
    );
    let mut parser: Processor = Processor::new();
    for line in 0..2500 {
        parser.advance(&mut term, format!("L{line:04}\r\n").as_bytes());
    }
    assert_eq!(term.grid().history_size(), 2000);
    assert!(visible_text(&term).contains("L2499"));
    term.scroll_display(Scroll::Top);
    assert!(visible_text(&term).contains("L0498"));
    assert!(!visible_text(&term).contains("L2499"));
}

#[test]
fn terminal_text_keeps_combining_characters_and_omits_wide_spacers() {
    let writer: Writer = Arc::new(Mutex::new(Box::new(std::io::sink())));
    let mut term = Term::new(
        Config::default(),
        &Size { rows: 3, cols: 30 },
        Events(writer),
    );
    let mut parser: Processor = Processor::new();
    parser.advance(&mut term, "café e\u{301} 🦀!".as_bytes());
    assert_eq!(
        visible_text(&term).lines().next().unwrap(),
        "café e\u{301} 🦀!"
    );
}

#[test]
fn closing_terminal_stops_its_foreground_job() {
    let zdotdir = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let terminal = zsh_terminal(project.path(), zdotdir.path(), TEST_ZSHRC);
    terminal.send(b"printf 'READY_FOR_JOB\\n'\r").unwrap();
    wait_for_line(&terminal, "READY_FOR_JOB").unwrap();
    // At its prompt the shell owns the terminal, so a project switch is allowed.
    assert!(!terminal.is_busy());
    terminal.send(b"sleep 30\r").unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while !terminal.is_busy() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(terminal.is_busy());
    let foreground = terminal.master.process_group_leader().unwrap();
    let shell = terminal.child.process_id().unwrap();
    drop(terminal);
    let alive = |pid: u32| {
        std::process::Command::new("/bin/kill")
            .args(["-0", &pid.to_string()])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap()
            .success()
    };
    let deadline = Instant::now() + Duration::from_secs(3);
    while alive(foreground as u32) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!alive(shell));
    assert!(!alive(foreground as u32));
}

#[test]
fn the_shell_command_is_a_login_shell_in_the_project_folder() {
    let command = shell_command(Path::new("/tmp/project"));
    assert!(command.is_default_prog());
    assert_eq!(
        command.get_cwd().map(|cwd| cwd.as_os_str()),
        Some(OsStr::new("/tmp/project"))
    );
    assert_eq!(command.get_env("TERM"), Some(OsStr::new("xterm-256color")));
    assert_eq!(command.get_env("TERM_PROGRAM"), Some(OsStr::new("Tandem")));
    assert_eq!(command.get_env("TERM_SESSION_ID"), None);
    assert_ne!(command.get_env("PS1"), Some(OsStr::new("tandem$ ")));
    assert_ne!(command.get_env("ENV"), Some(OsStr::new("/dev/null")));
    let inherited: Vec<_> =
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    let path: Vec<_> = std::env::split_paths(command.get_env("PATH").unwrap()).collect();
    assert!(path.starts_with(&inherited), "{path:?}");
}

#[test]
fn the_shell_reads_the_users_startup_files_and_shows_their_prompt_and_aliases() {
    let zdotdir = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    std::fs::write(
        zdotdir.path().join(".zprofile"),
        "export TANDEM_PROFILE=loaded\n",
    )
    .unwrap();
    let terminal = zsh_terminal(
        project.path(),
        zdotdir.path(),
        "PS1='tandem-test> '\nalias tandem_hello='print ALIAS_WORKS'\n",
    );
    wait_for_line(&terminal, "tandem-test>").unwrap();
    terminal.send(b"tandem_hello\r").unwrap();
    wait_for_line(&terminal, "ALIAS_WORKS").unwrap();
    terminal
        .send(b"[[ -o login ]] && print LOGIN_SHELL\r")
        .unwrap();
    wait_for_line(&terminal, "LOGIN_SHELL").unwrap();
    terminal
        .send(b"print -r -- profile=$TANDEM_PROFILE\r")
        .unwrap();
    wait_for_line(&terminal, "profile=loaded").unwrap();
    terminal.send(b"print -r -- $TERM $TERM_PROGRAM\r").unwrap();
    wait_for_line(&terminal, "xterm-256color Tandem").unwrap();
    terminal.send(b"pwd -P\r").unwrap();
    let folder = project.path().canonicalize().unwrap();
    wait_for_line(&terminal, folder.to_str().unwrap()).unwrap();
}

#[test]
fn named_keys_send_their_control_sequences() {
    let keys: [(&str, bool, &[u8]); 9] = [
        ("tab", false, b"\t"),
        ("tab", true, b"\x1b[Z"),
        ("enter", false, b"\r"),
        ("backspace", false, &[0x7f]),
        ("escape", false, &[0x1b]),
        ("up", false, b"\x1b[A"),
        ("down", false, b"\x1b[B"),
        ("right", false, b"\x1b[C"),
        ("left", false, b"\x1b[D"),
    ];
    for (key, shift, bytes) in keys {
        assert_eq!(
            named_key_bytes(key, shift),
            Some(bytes),
            "{key}, shift {shift}"
        );
    }
    // These type their character.
    assert_eq!(named_key_bytes("a", false), None);
    assert_eq!(named_key_bytes("space", false), None);
}

#[test]
fn tab_and_shift_tab_reach_the_terminal_instead_of_moving_the_focus() {
    let mut keymap = Keymap::new(vec![
        KeyBinding::new("tab", MoveFocus, Some("Root")),
        KeyBinding::new("shift-tab", MoveFocus, Some("Root")),
    ]);
    keymap.add_bindings(key_bindings());
    let context = |name: &str| KeyContext::parse(name).unwrap();
    let in_terminal = [context("Root"), context("Workspace"), context("Terminal")];
    let elsewhere = [context("Root"), context("Workspace")];
    for key in ["tab", "shift-tab"] {
        let input = [Keystroke::parse(key).unwrap()];
        let (bindings, _) = keymap.bindings_for_input(&input, &in_terminal);
        assert!(bindings.is_empty(), "{key} in the terminal");
        let (bindings, _) = keymap.bindings_for_input(&input, &elsewhere);
        assert_eq!(bindings.len(), 1, "{key} elsewhere");
    }
}

#[test]
fn tab_completes_a_file_name_and_lists_several_matches() {
    let zdotdir = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    for name in ["alpha_one.txt", "alpha_two.txt", "beta.txt"] {
        std::fs::write(project.path().join(name), "").unwrap();
    }
    let terminal = zsh_terminal(project.path(), zdotdir.path(), TEST_ZSHRC);
    wait_for_line(&terminal, "tandem-test>").unwrap();
    terminal.send(b"ls bet").unwrap();
    terminal.send(b"\t").unwrap();
    wait_for_line(&terminal, "tandem-test> ls beta.txt").unwrap();
    // ⌃U clears the line.
    terminal.send(b"\x15").unwrap();
    terminal.send(b"ls alpha_").unwrap();
    terminal.send(b"\t").unwrap();
    wait_until(&terminal, "both matches under the prompt", |text| {
        text.lines()
            .any(|line| line.contains("alpha_one.txt") && line.contains("alpha_two.txt"))
            && text.lines().any(|line| line == "tandem-test> ls alpha_")
    });
}

#[test]
fn the_default_font_is_menlo_at_12_with_the_terminals_former_height() {
    let font = TerminalFont::default();
    assert_eq!(font.family.as_ref(), "Menlo");
    assert_eq!(font.size, 12.);
    assert_eq!(font.line_height(), 18.);
    assert_eq!(view_height(&font), 230.);
}

#[test]
fn a_larger_font_makes_taller_rows_and_a_taller_view() {
    let font = TerminalFont {
        size: 14.,
        ..TerminalFont::default()
    };
    assert_eq!(font.line_height(), 21.);
    assert_eq!(view_height(&font), 257.);
}

#[test]
fn fill_size_counts_whole_rows_and_columns() {
    assert_eq!(fill_size(800., 400., 8., 18.), (22, 100));
}

#[test]
fn fill_size_keeps_at_least_three_rows_and_forty_columns() {
    assert_eq!(fill_size(100., 20., 8., 18.), (3, 40));
}

#[test]
fn fill_size_keeps_at_most_three_hundred_of_each() {
    assert_eq!(fill_size(10_000., 10_000., 2., 2.), (300, 300));
}

#[test]
fn fill_size_gives_the_minimum_for_a_size_or_cell_that_is_not_usable() {
    assert_eq!(fill_size(f32::NAN, 400., 8., 18.), (22, 40));
    assert_eq!(fill_size(800., 400., 0., 0.), (3, 40));
}

#[test]
fn scroll_lines_counts_whole_rows_of_the_row_height() {
    assert_eq!(scroll_lines(36., 18.), 2);
    assert_eq!(scroll_lines(-18., 18.), -1);
    assert_eq!(scroll_lines(8., 18.), 0);
    assert_eq!(scroll_lines(36., 0.), 0);
    assert_eq!(scroll_lines(f32::NAN, 18.), 0);
}

/// A terminal `rows` by 30 with 2,000 rows of history that has read `input`.
fn term_after(rows: u16, input: &str) -> Term<Events> {
    let writer: Writer = Arc::new(Mutex::new(Box::new(std::io::sink())));
    let mut term = Term::new(
        Config {
            scrolling_history: 2000,
            ..Default::default()
        },
        &Size { rows, cols: 30 },
        Events(writer),
    );
    let mut parser: Processor = Processor::new();
    parser.advance(&mut term, input.as_bytes());
    term
}

#[test]
fn viewport_row_adds_the_scrollback_and_drops_rows_below_the_screen() {
    assert_eq!(viewport_row(2, 0, 3), Some(2));
    assert_eq!(viewport_row(0, 2, 3), Some(2));
    assert_eq!(viewport_row(1, 1, 3), Some(2));
    assert_eq!(viewport_row(2, 1, 3), None);
    assert_eq!(viewport_row(0, 3, 3), None);
    assert_eq!(viewport_row(-1, 0, 3), None);
    assert_eq!(viewport_row(0, 0, 0), None);
}

#[test]
fn the_cursor_follows_the_output_as_a_block_over_a_blank_cell() {
    let cursor = visible_cursor(&term_after(3, "tandem$ ab")).unwrap();
    assert_eq!(
        cursor,
        CursorCell {
            row: 0,
            column: 10,
            cells: 1,
            shape: CursorShape::Block,
            text: " ".into(),
        }
    );
    let cursor = visible_cursor(&term_after(3, "one\r\ntwo\r\nx")).unwrap();
    assert_eq!((cursor.row, cursor.column), (2, 1));
}

#[test]
fn the_cursor_carries_the_character_under_it_with_its_combining_marks() {
    // ESC [ 1 G moves the cursor back to the first column.
    let cursor = visible_cursor(&term_after(3, "e\u{301}x\x1b[1G")).unwrap();
    assert_eq!((cursor.column, cursor.cells), (0, 1));
    assert_eq!(cursor.text, "e\u{301}");
}

#[test]
fn a_cursor_on_a_wide_character_covers_both_of_its_cells() {
    for input in ["\u{1F980}\x1b[1G", "\u{1F980}\x1b[2G"] {
        let cursor = visible_cursor(&term_after(3, input)).unwrap();
        assert_eq!((cursor.column, cursor.cells), (0, 2), "{input:?}");
        assert_eq!(cursor.text, "\u{1F980}");
    }
}

#[test]
fn the_program_sets_the_cursor_shape() {
    let shape = |input: &str| visible_cursor(&term_after(3, input)).map(|cursor| cursor.shape);
    assert_eq!(shape(""), Some(CursorShape::Block));
    assert_eq!(shape("\x1b[6 q"), Some(CursorShape::Beam));
    assert_eq!(shape("\x1b[5 q"), Some(CursorShape::Beam));
    assert_eq!(shape("\x1b[4 q"), Some(CursorShape::Underline));
    assert_eq!(shape("\x1b[6 q\x1b[2 q"), Some(CursorShape::Block));
    assert_eq!(shape("\x1b[6 q\x1b[0 q"), Some(CursorShape::Block));
}

#[test]
fn the_program_hides_and_shows_the_cursor() {
    assert_eq!(visible_cursor(&term_after(3, "\x1b[?25l")), None);
    assert!(visible_cursor(&term_after(3, "\x1b[?25l\x1b[?25h")).is_some());
    assert_eq!(visible_cursor(&term_after(3, "\x1b[6 q\x1b[?25l")), None);
}

#[test]
fn scrolling_back_moves_the_cursor_down_and_then_off_the_screen() {
    // Five lines in three rows leave two in the history and the cursor on the last row.
    let mut term = term_after(3, "L0\r\nL1\r\nL2\r\nL3\r\nL4");
    assert_eq!(visible_cursor(&term).map(|cursor| cursor.row), Some(2));
    term.scroll_display(Scroll::Delta(1));
    assert_eq!(visible_cursor(&term), None);
    term.scroll_display(Scroll::Bottom);
    assert_eq!(visible_cursor(&term).map(|cursor| cursor.row), Some(2));

    // ESC [ H puts the cursor on the top row, which stays on screen one row lower.
    let mut term = term_after(3, "L0\r\nL1\r\nL2\r\nL3\r\nL4\x1b[H");
    term.scroll_display(Scroll::Delta(1));
    assert_eq!(visible_cursor(&term).map(|cursor| cursor.row), Some(1));
    term.scroll_display(Scroll::Top);
    assert_eq!(visible_cursor(&term).map(|cursor| cursor.row), Some(2));
}

#[test]
fn focus_keeps_the_programs_shape_and_without_focus_the_cursor_is_hollow() {
    for (shape, focused) in [
        (CursorShape::Block, CursorLook::Block),
        (CursorShape::Underline, CursorLook::Underline),
        (CursorShape::Beam, CursorLook::Beam),
        (CursorShape::HollowBlock, CursorLook::Hollow),
    ] {
        assert_eq!(cursor_look(shape, true), Some(focused), "{shape:?}");
        assert_eq!(
            cursor_look(shape, false),
            Some(CursorLook::Hollow),
            "{shape:?}"
        );
    }
    assert_eq!(cursor_look(CursorShape::Hidden, true), None);
    assert_eq!(cursor_look(CursorShape::Hidden, false), None);
}

#[test]
fn the_cursor_rectangle_fills_its_cells_or_draws_a_bar() {
    let at = |cells: usize| CursorCell {
        row: 2,
        column: 3,
        cells,
        shape: CursorShape::Block,
        text: " ".into(),
    };
    let rect = |x: f32, y: f32, width: f32, height: f32| CursorRect {
        x,
        y,
        width,
        height,
    };
    assert_eq!(
        cursor_rect(CursorLook::Block, &at(1), 7.5, 18.),
        rect(22.5, 36., 7.5, 18.)
    );
    assert_eq!(
        cursor_rect(CursorLook::Hollow, &at(1), 7.5, 18.),
        rect(22.5, 36., 7.5, 18.)
    );
    assert_eq!(
        cursor_rect(CursorLook::Block, &at(2), 7.5, 18.),
        rect(22.5, 36., 15., 18.)
    );
    assert_eq!(
        cursor_rect(CursorLook::Beam, &at(2), 7.5, 18.),
        rect(22.5, 36., BAR, 18.)
    );
    assert_eq!(
        cursor_rect(CursorLook::Underline, &at(1), 7.5, 18.),
        rect(22.5, 52., 7.5, BAR)
    );
    assert_eq!(BAR, 2.);
}

#[test]
fn a_focused_cursor_is_on_for_500_ms_then_off_for_500_ms() {
    let ms = Duration::from_millis;
    assert_eq!(BLINK, ms(500));
    for (elapsed, on) in [
        (0, true),
        (499, true),
        (500, false),
        (999, false),
        (1000, true),
        (1500, false),
        (60_250, true),
    ] {
        assert_eq!(cursor_on(true, false, ms(elapsed)), on, "{elapsed} ms");
    }
    assert!(cursor_on(true, false, ms(500) - Duration::from_nanos(1)));
}

#[test]
fn an_unfocused_cursor_never_blinks() {
    for elapsed in [0, 499, 500, 999, 1500, 60_750] {
        assert!(
            cursor_on(false, false, Duration::from_millis(elapsed)),
            "{elapsed} ms"
        );
    }
}

#[test]
fn a_cursor_is_steady_under_reduce_motion() {
    for elapsed in [0, 499, 500, 999, 1500, 60_750] {
        assert!(
            cursor_on(true, true, Duration::from_millis(elapsed)),
            "{elapsed} ms"
        );
    }
}

#[test]
fn the_next_blink_is_at_the_next_half_second_boundary() {
    let ms = Duration::from_millis;
    assert_eq!(next_blink(ms(0)), ms(500));
    assert_eq!(next_blink(ms(120)), ms(380));
    assert_eq!(next_blink(ms(500)), ms(500));
    assert_eq!(next_blink(ms(1499)), ms(1));
    assert_eq!(
        next_blink(ms(1499) + Duration::from_nanos(999_999)),
        Duration::from_nanos(1)
    );
    // Waking at the boundary it names always lands in the other half of the blink.
    for elapsed in [0, 1, 250, 499, 500, 777, 1000, 12_345] {
        let now = ms(elapsed);
        let wait = next_blink(now);
        assert!(wait > Duration::ZERO && wait <= BLINK, "{elapsed} ms");
        assert_ne!(
            cursor_on(true, false, now),
            cursor_on(true, false, now + wait),
            "{elapsed} ms"
        );
    }
}

#[test]
fn the_shell_command_asks_for_colour() {
    let command = shell_command(Path::new("/tmp/project"));
    assert_eq!(command.get_env("COLORTERM"), Some(OsStr::new("truecolor")));
    assert_eq!(command.get_env("CLICOLOR"), Some(OsStr::new("1")));
    assert_eq!(command.get_env("TERM"), Some(OsStr::new("xterm-256color")));
}

#[test]
fn the_256_colour_palette_follows_xterm() {
    let rgb = |r, g, b| Rgb { r, g, b };
    for (index, color) in [
        (16, rgb(0, 0, 0)),
        (21, rgb(0, 0, 255)),
        (196, rgb(255, 0, 0)),
        (208, rgb(255, 135, 0)),
        (231, rgb(255, 255, 255)),
        (232, rgb(8, 8, 8)),
        (244, rgb(128, 128, 128)),
        (255, rgb(238, 238, 238)),
    ] {
        assert_eq!(indexed_rgb(index, true), color, "{index}");
    }
    for index in 0..16 {
        assert_eq!(
            indexed_rgb(index, true),
            ANSI_DARK[usize::from(index)],
            "{index}"
        );
        assert_eq!(
            indexed_rgb(index, false),
            ANSI_LIGHT[usize::from(index)],
            "{index}"
        );
    }
    for index in 16..=255 {
        assert_eq!(
            indexed_rgb(index, true),
            indexed_rgb(index, false),
            "{index}"
        );
    }
}

/// The WCAG contrast ratio of `a` and `b`, from 1 (the same) to 21 (black on white).
fn contrast(a: Rgb, b: Rgb) -> f64 {
    let luminance = |color: Rgb| {
        let channel = |value: u8| {
            let c = f64::from(value) / 255.;
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(color.r) + 0.7152 * channel(color.g) + 0.0722 * channel(color.b)
    };
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[test]
fn the_ansi_colours_read_well_on_both_looks() {
    // Per look: the content, the terminal panel, then the glass composited over a dark and
    // over a bright wallpaper.
    for (look, colors, backgrounds) in [
        (
            "dark",
            ANSI_DARK,
            [hex(0x161616), hex(0x1E1E1E), hex(0x181818), hex(0x242424)],
        ),
        (
            "light",
            ANSI_LIGHT,
            [hex(0xFAFAFA), hex(0xF2F2F2), hex(0xECECEC), hex(0xFBFBFB)],
        ),
    ] {
        for (index, color) in colors.into_iter().enumerate() {
            for background in backgrounds {
                let ratio = contrast(color, background);
                assert!(
                    ratio >= 4.5,
                    "{look} colour {index} on {background:?}: {ratio:.2}"
                );
            }
        }
    }
}

#[test]
fn ink_rgb_resolves_palette_colours_per_look_and_leaves_theme_colours_to_the_view() {
    assert_eq!(ink_rgb(Ink::Indexed(1), true), Some(ANSI_DARK[1]));
    assert_eq!(ink_rgb(Ink::Indexed(1), false), Some(ANSI_LIGHT[1]));
    let color = Rgb { r: 1, g: 2, b: 3 };
    for dark in [true, false] {
        assert_eq!(ink_rgb(Ink::Rgb(color), dark), Some(color));
        assert_eq!(ink_rgb(Ink::Text, dark), None);
        assert_eq!(ink_rgb(Ink::Back, dark), None);
    }
}

#[test]
fn named_and_dim_colours_map_to_inks() {
    let colors = TermColors::default();
    let named = |name| cell_ink(TermColor::Named(name), &colors);
    assert_eq!(named(NamedColor::Red), (Ink::Indexed(1), false));
    assert_eq!(named(NamedColor::BrightBlue), (Ink::Indexed(12), false));
    assert_eq!(named(NamedColor::Foreground), (Ink::Text, false));
    assert_eq!(named(NamedColor::BrightForeground), (Ink::Text, false));
    assert_eq!(named(NamedColor::Cursor), (Ink::Text, false));
    assert_eq!(named(NamedColor::Background), (Ink::Back, false));
    assert_eq!(named(NamedColor::DimRed), (Ink::Indexed(1), true));
    assert_eq!(named(NamedColor::DimWhite), (Ink::Indexed(7), true));
    assert_eq!(named(NamedColor::DimForeground), (Ink::Text, true));
    assert_eq!(
        cell_ink(TermColor::Indexed(208), &colors),
        (Ink::Indexed(208), false)
    );
    let color = Rgb { r: 1, g: 2, b: 3 };
    assert_eq!(
        cell_ink(TermColor::Spec(color), &colors),
        (Ink::Rgb(color), false)
    );
}

/// The top visible row after `input`, as the view draws it.
fn first_row(input: &str) -> StyledRow {
    styled_rows(&term_after(3, input)).remove(0)
}

/// Default text drawn in `ink`.
fn ink(ink: Ink) -> CellLook {
    CellLook {
        fg: ink,
        ..CellLook::default()
    }
}

/// Checks that the spans of `row` follow each other without gaps over all of its text, and
/// that no two neighbours share a look.
fn assert_spans_cover_the_row(row: &StyledRow) {
    let mut end = 0;
    for (range, _) in &row.spans {
        assert_eq!(range.start, end, "{row:?}");
        assert!(range.end > range.start, "{row:?}");
        end = range.end;
    }
    assert_eq!(end, row.text.len(), "{row:?}");
    for pair in row.spans.windows(2) {
        assert_ne!(pair[0].1, pair[1].1, "{row:?}");
    }
}

#[test]
fn rows_group_cells_with_the_same_look_into_one_span() {
    let row = first_row("plain");
    assert_eq!(row.text, "plain");
    assert_eq!(row.spans, [(0..5, CellLook::default())]);

    let row = first_row("\x1b[31mred\x1b[0m plain");
    assert_eq!(row.text, "red plain");
    assert_eq!(
        row.spans,
        [(0..3, ink(Ink::Indexed(1))), (3..9, CellLook::default())]
    );

    // The wide character is one cell, and the ranges count bytes.
    let row = first_row("\u{1F980}\x1b[32mok");
    assert_eq!(row.text, "\u{1F980}ok");
    assert_eq!(
        row.spans,
        [(0..4, CellLook::default()), (4..6, ink(Ink::Indexed(2)))]
    );

    let row = first_row("e\u{301}x");
    assert_eq!(row.text, "e\u{301}x");
    assert_eq!(row.spans, [(0..4, CellLook::default())]);

    for input in [
        "plain",
        "\x1b[31mred\x1b[0m plain",
        "\u{1F980}\x1b[32mok",
        "e\u{301}x",
        "a\x1b[1mb\x1b[0mc\r\n\x1b[44m \x1b[0m\r\n\x1b[7mz",
    ] {
        for row in styled_rows(&term_after(3, input)) {
            assert_spans_cover_the_row(&row);
        }
    }
}

#[test]
fn sgr_attributes_set_the_look() {
    let look = |input: &str| first_row(input).spans[0].1;
    assert_eq!(
        look("\x1b[1;92mx"),
        CellLook {
            bold: true,
            ..ink(Ink::Indexed(10))
        }
    );
    assert_eq!(look("\x1b[38;5;208mx"), ink(Ink::Indexed(208)));
    assert_eq!(
        look("\x1b[38;2;10;20;30;48;2;40;50;60mx"),
        CellLook {
            bg: Some(Ink::Rgb(Rgb {
                r: 40,
                g: 50,
                b: 60
            })),
            ..ink(Ink::Rgb(Rgb {
                r: 10,
                g: 20,
                b: 30
            }))
        }
    );
    assert_eq!(
        look("\x1b[44mx"),
        CellLook {
            bg: Some(Ink::Indexed(4)),
            ..CellLook::default()
        }
    );
    // Inverse video swaps the colours, default ones included.
    assert_eq!(
        look("\x1b[7mx"),
        CellLook {
            bg: Some(Ink::Text),
            ..ink(Ink::Back)
        }
    );
    assert_eq!(
        look("\x1b[7;31;42mx"),
        CellLook {
            bg: Some(Ink::Indexed(1)),
            ..ink(Ink::Indexed(2))
        }
    );
    assert_eq!(
        look("\x1b[2;3;4;9mx"),
        CellLook {
            dim: true,
            italic: true,
            underline: UnderlineLook::Straight,
            strikeout: true,
            ..CellLook::default()
        }
    );
    assert_eq!(
        look("\x1b[4:3mx"),
        CellLook {
            underline: UnderlineLook::Wavy,
            ..CellLook::default()
        }
    );
    // Hidden text is drawn in its background colour.
    assert_eq!(look("\x1b[8;31mx"), ink(Ink::Back));
    // OSC 4 redefines red.
    assert_eq!(
        look("\x1b]4;1;rgb:12/34/56\x1b\\\x1b[31mx"),
        ink(Ink::Rgb(Rgb {
            r: 0x12,
            g: 0x34,
            b: 0x56
        }))
    );
}

#[test]
fn trailing_blanks_are_cut_but_coloured_spaces_stay() {
    let row = first_row("ab   ");
    assert_eq!(row.text, "ab");
    assert_eq!(row.spans, [(0..2, CellLook::default())]);

    let row = first_row("\x1b[44m  \x1b[0m  ");
    assert_eq!(row.text, "  ");
    assert_eq!(
        row.spans,
        [(
            0..2,
            CellLook {
                bg: Some(Ink::Indexed(4)),
                ..CellLook::default()
            }
        )]
    );

    let row = first_row("\x1b[4m  ");
    assert_eq!(row.text, "  ");
    assert_eq!(
        row.spans,
        [(
            0..2,
            CellLook {
                underline: UnderlineLook::Straight,
                ..CellLook::default()
            }
        )]
    );

    let term = term_after(3, "");
    let rows = styled_rows(&term);
    assert_eq!(rows.len(), term.screen_lines());
    assert!(
        rows.iter().all(|row| *row == StyledRow::default()),
        "{rows:?}"
    );
}

#[test]
fn a_coloured_zsh_prompt_reaches_the_grid() {
    let zdotdir = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let terminal = zsh_terminal(
        project.path(),
        zdotdir.path(),
        "PS1='%F{green}tandem-test%f> '\n",
    );
    wait_for_line(&terminal, "tandem-test>").unwrap();
    let term = terminal.grid.lock().unwrap();
    let rows = styled_rows(&term);
    let prompt = rows
        .iter()
        .find(|row| row.text == "tandem-test>")
        .unwrap_or_else(|| panic!("no prompt row in {rows:?}"));
    assert_eq!(
        prompt.spans,
        [(0..11, ink(Ink::Indexed(2))), (11..12, CellLook::default())]
    );
}
