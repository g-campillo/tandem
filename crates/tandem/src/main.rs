mod appearance;
mod assets;
mod confirm;
mod conversations;
mod launch;
mod native_web;
mod native_window;
mod pressable;
mod routing;
mod scrolling;
mod shell;
mod workspace;

use anyhow::{Context as _, Result};
use gpui_kit::*;
use launch::LaunchStep;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tandem_core::{Project, Store};
use workspace::*;

fn main() -> Result<()> {
    let mut arguments = std::env::args_os().skip(1);
    let mut project = None;
    let mut restore = true;
    let home = match std::env::var_os("HOME").context("HOME is unavailable") {
        Ok(home) => home,
        Err(error) => launch::fail(LaunchStep::Arguments, &error),
    };
    let mut state_dir = PathBuf::from(home).join("Library/Application Support/Tandem/workspace");
    while let Some(argument) = arguments.next() {
        match argument.to_str() {
            Some("--state-dir") => match arguments.next() {
                Some(directory) => state_dir = PathBuf::from(directory),
                None => launch::fail(
                    LaunchStep::Arguments,
                    &anyhow::anyhow!("--state-dir needs a directory"),
                ),
            },
            Some("--no-restore") => restore = false,
            Some("--runtime-status") => match runtime_status() {
                Ok(line) => {
                    println!("{line}");
                    return Ok(());
                }
                Err(error) => {
                    eprintln!("{error:#}");
                    std::process::exit(1);
                }
            },
            Some("--help") => {
                println!(
                    "Tandem local editor\nUsage: tandem [FOLDER] [--state-dir DIRECTORY] [--no-restore] [--runtime-status]\n  --runtime-status  print which Claude helper and Node.js Tandem would start, then exit"
                );
                return Ok(());
            }
            Some(value) if value.starts_with('-') => launch::fail(
                LaunchStep::Arguments,
                &anyhow::anyhow!("Unknown option: {value}"),
            ),
            _ => {
                if project.is_some() {
                    launch::fail(
                        LaunchStep::Arguments,
                        &anyhow::anyhow!("Open one project per window"),
                    );
                }
                project = Some(PathBuf::from(argument));
            }
        }
    }
    // The folder argument opens as a project, by its canonical path.
    let folder = match project.map(|path| Project::open(&path)).transpose() {
        Ok(project) => project.map(|project| project.key().to_owned()),
        Err(error) => launch::fail(LaunchStep::OpenProject, &error),
    };
    let store = match Store::open(&state_dir) {
        Ok(store) => Arc::new(Mutex::new(store)),
        Err(error) => launch::fail(LaunchStep::OpenState, &error),
    };
    // The windows open at the last quit. Damaged saved windows count as none.
    let windows = {
        let store = store.lock().unwrap();
        routing::launch_windows(
            store.open_windows().unwrap_or_default(),
            folder,
            !restore,
            store.last_project().unwrap_or_default(),
            |root| Path::new(root).is_dir(),
        )
    };
    gpui_kit::application()
        .with_assets(assets::TandemAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            // Reduce transparency and Increase contrast, before the first window draws.
            refresh_display(cx);
            conversations::install(
                store.clone(),
                std::env::var_os("TANDEM_CLAUDE_OFFLINE").is_some_and(|value| value == "1"),
                cx,
            );
            routing::install(store.clone(), cx);
            // Every Workspace starts from the saved look, layout and editor settings, and
            // adopts what another Workspace changes.
            {
                let store = store.lock().unwrap();
                cx.set_global(SharedLook(store.appearance_prefs().unwrap_or_default()));
                cx.set_global(SharedPanes(store.pane_layout().unwrap_or_default()));
                cx.set_global(shell::SidebarSideGlobal(
                    store.sidebar_side().unwrap_or_default(),
                ));
                cx.set_global(shell::ChatWidthGlobal(
                    store.chat_width().unwrap_or_default(),
                ));
                cx.set_global(shell::TerminalWidthGlobal(
                    store.terminal_pane_width().unwrap_or_default(),
                ));
            }
            cx.set_global(EditorPrefsVersion(0));
            cx.bind_keys([
                KeyBinding::new("cmd-,", Settings, None),
                KeyBinding::new("cmd-o", OpenProject, None),
                KeyBinding::new("cmd-s", Save, None),
                KeyBinding::new("cmd-alt-s", SaveAll, None),
                KeyBinding::new("cmd-shift-s", SaveCopy, None),
                KeyBinding::new("cmd-p", QuickOpen, None),
                KeyBinding::new("cmd-shift-f", ProjectSearch, None),
                // Override the toolkit's Input-scoped replace shortcut so project
                // search is consistent even inside editors and search fields.
                KeyBinding::new("cmd-shift-f", ProjectSearch, Some("Input")),
                KeyBinding::new("cmd-f", FindInFile, Some("Input")),
                KeyBinding::new("cmd-f", FindInFile, None),
                KeyBinding::new("cmd-alt-f", ReplaceInFile, Some("Input")),
                KeyBinding::new("cmd-alt-f", ReplaceInFile, None),
                KeyBinding::new("cmd-n", NewFile, None),
                KeyBinding::new("cmd-w", CloseFile, None),
                KeyBinding::new("cmd-shift-d", Changes, None),
                KeyBinding::new("cmd-=", ZoomIn, None),
                KeyBinding::new("cmd--", ZoomOut, None),
                KeyBinding::new("ctrl-`", ToggleTerminal, None),
                KeyBinding::new("cmd-q", Quit, None),
                KeyBinding::new("cmd-alt-b", ToggleChat, None),
                KeyBinding::new("cmd-l", FocusChat, None),
                KeyBinding::new("cmd-shift-m", ShowProblems, None),
                KeyBinding::new("alt-shift-f", FormatFile, None),
                KeyBinding::new("shift-f12", References, None),
                KeyBinding::new("cmd-shift-o", Symbols, None),
                KeyBinding::new("cmd-.", StopClaude, None),
                // The toolkit binds ⌘. to code actions inside inputs, which Tandem does not
                // offer; Stop must work from the editor and the composer too.
                KeyBinding::new("cmd-.", StopClaude, Some("Input")),
                KeyBinding::new("cmd-alt-c", CheckMyWork, None),
            ]);
            cx.bind_keys(commands::key_bindings());
            // Tab and ⇧Tab go to the shell while the terminal has focus.
            cx.bind_keys(tandem_terminal::key_bindings());
            cx.set_menus(commands::extend_menus(vec![
                Menu::new("Tandem").items([
                    MenuItem::action("Settings…", Settings),
                    MenuItem::action("Quit Tandem", Quit),
                ]),
                Menu::new("File").items([
                    MenuItem::action("Open Folder…", OpenProject),
                    MenuItem::action("New Window", routing::NewWindow),
                    MenuItem::action("Open Folder in New Window…", routing::OpenFolderInNewWindow),
                    MenuItem::action("Recent Projects", ShowRecent),
                    MenuItem::action("New File", NewFile),
                    MenuItem::action("Save", Save),
                    MenuItem::action("Save All", SaveAll),
                    MenuItem::action("Save Copy…", SaveCopy),
                    MenuItem::action("Close File", CloseFile),
                ]),
                Menu::new("Edit").items([
                    MenuItem::action("Undo", gpui_kit::component::input::Undo),
                    MenuItem::action("Redo", gpui_kit::component::input::Redo),
                    MenuItem::action("Cut", gpui_kit::component::input::Cut),
                    MenuItem::action("Copy", gpui_kit::component::input::Copy),
                    MenuItem::action("Paste", gpui_kit::component::input::Paste),
                    MenuItem::action("Find in File", FindInFile),
                    MenuItem::action("Replace in File", ReplaceInFile),
                ]),
                Menu::new("View").items([
                    MenuItem::action("Chat", ToggleChat),
                    MenuItem::action("Swap File Tree and Chat", SwapPanes),
                    MenuItem::action("Quick Open", QuickOpen),
                    MenuItem::action("Search Project", ProjectSearch),
                    MenuItem::action("Compare with Disk", Changes),
                    MenuItem::action("Terminal", ToggleTerminal),
                    MenuItem::action("Problems", ShowProblems),
                    MenuItem::action("Increase Text Size", ZoomIn),
                    MenuItem::action("Decrease Text Size", ZoomOut),
                ]),
                Menu::new("Code").items([
                    MenuItem::action("Format Buffer", FormatFile),
                    MenuItem::action("References at Cursor", References),
                    MenuItem::action("Document Symbols", Symbols),
                ]),
                Menu::new("Chat").items([
                    MenuItem::action("Focus Chat", FocusChat),
                    MenuItem::action("New Conversation", NewTask),
                    MenuItem::action("Stop Claude", StopClaude),
                    MenuItem::action("Check My Work", CheckMyWork),
                ]),
            ]));
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    shut_down_and_quit(cx);
                }
            })
            .detach();
            // Each app-wide action has one listener, which finds its window when it runs.
            install_actions(cx);
            shell::install_actions(cx);
            commands::install(cx);
            cx.on_action(|_: &Quit, cx| ask_to_quit(cx));
            let mut first = None;
            for window in windows {
                let handle = match routing::open_shell_window(window.kind.clone(), Some(window), cx)
                {
                    Ok(handle) => handle,
                    Err(error) => launch::fail(LaunchStep::OpenWindow, &error),
                };
                first.get_or_insert(handle);
            }
            if let Some(first) = first {
                let _ = first.update(cx, |_, window, _| window.activate_window());
            }
            cx.activate(true);
        });
    Ok(())
}

/// The question before Quit is on screen, so a second Quit does not ask again.
#[derive(Default)]
struct QuitQuestion(bool);

impl Global for QuitQuestion {}

/// Quit. While Claude works in a conversation or a terminal runs a command, it first asks
/// in the window that a shortcut reaches, with Keep Running as the default (Return), and
/// "Stop and Quit" quits.
fn ask_to_quit(cx: &mut App) {
    let running = conversations::conversations(cx).read(cx).running_count();
    let question = shell::close_question(running, routing::busy_terminals(cx), true);
    let Some((question, answers)) = question else {
        quit(cx);
        return;
    };
    if cx.default_global::<QuitQuestion>().0 {
        return;
    }
    let target = match routing::action_target(cx) {
        routing::Target::Root(handle) | routing::Target::Settings(handle) => Some(handle),
        routing::Target::Nothing => routing::window_kinds(cx).first().map(|(handle, _)| *handle),
    };
    let Some(handle) = target else {
        quit(cx);
        return;
    };
    cx.default_global::<QuitQuestion>().0 = true;
    // The window that dispatched Quit is busy until the action ends.
    cx.defer(move |cx| {
        let answer = handle.update(cx, |_, window, cx| {
            window.prompt(PromptLevel::Warning, &question, None, &answers, cx)
        });
        let Ok(answer) = answer else {
            cx.default_global::<QuitQuestion>().0 = false;
            return;
        };
        cx.spawn(async move |cx| {
            let stop = matches!(answer.await, Ok(1));
            cx.update(|cx| {
                cx.default_global::<QuitQuestion>().0 = false;
                if stop {
                    quit(cx);
                }
            });
        })
        .detach();
    });
}

/// Saves every window and the list of open windows, then quits once every Claude session has
/// shut down. Stops when a window cannot close now; that window says why.
fn quit(cx: &mut App) {
    // Every window flushes, so each one says why it cannot close.
    let mut close = true;
    for shell in routing::shells(cx) {
        close &= shell
            .update(cx, |shell, cx| shell.flush_for_close(cx))
            .unwrap_or(true);
    }
    if close {
        routing::save_windows_for_quit(cx);
        shut_down_and_quit(cx);
    }
}

/// Quits once the companion of every conversation has shut down. Each interrupts a running
/// turn, so the app quits within about 4 s.
fn shut_down_and_quit(cx: &mut App) {
    let shutdown =
        conversations::conversations(cx).update(cx, |registry, cx| registry.shutdown_all(cx));
    cx.spawn(async move |cx| {
        shutdown.await;
        cx.update(|cx| cx.quit());
    })
    .detach();
}
