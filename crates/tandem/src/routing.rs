//! Opens the windows and routes shortcuts and menu commands to them. GPUI runs only the
//! newest app-wide listener of an action, so each action has one listener, installed once,
//! and it picks the target window when the action runs. The open windows are saved as they
//! change, and come back at the next launch.
//!
//! The main window shows every project that has no window of its own. A project window
//! shows one project. A project is in one window at a time.

use crate::failures;
use crate::shell::{Shell, detach_question, error_notification, project_name};
use crate::workspace::{NoticeKind, Workspace};
use anyhow::Result;
use gpui_kit::component::WindowExt as _;
use gpui_kit::*;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use tandem_core::windows::{OpenWindow, Selected, ViewKind, WindowKind};
use tandem_core::{Project, Store};

actions!(tandem, [NewWindow, OpenFolderInNewWindow]);

/// The store of the app, for the windows that open after launch.
struct AppStore(Arc<Mutex<Store>>);

impl Global for AppStore {}

/// The app's windows, for routing shortcuts and menu commands.
#[derive(Default)]
pub(crate) struct Windows {
    /// The windows with a Shell, in the order they opened, and their kind.
    entries: Vec<(AnyWindowHandle, WeakEntity<Shell>, WindowKind)>,
    /// The window of `entries` that was in front last.
    last_active: Option<AnyWindowHandle>,
    /// The Settings window while it is open.
    settings: Option<AnyWindowHandle>,
    /// The app quits, so the saved windows stay as they were at Quit while the windows close.
    quitting: bool,
}

impl Global for Windows {}

/// Where a shortcut or menu command goes.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Target<W> {
    /// A window with a root view.
    Root(W),
    /// The Settings window.
    Settings(W),
    /// No window of ours.
    Nothing,
}

/// Where a shortcut or menu command goes: the active window when it is one of ours, the
/// Settings window when that is in front, and with no active window the last active one
/// (or the only one).
pub(crate) fn action_window<W: Copy + PartialEq>(
    active: Option<W>,
    last_active: Option<W>,
    roots: &[W],
    settings: Option<W>,
) -> Target<W> {
    match active {
        Some(active) if roots.contains(&active) => Target::Root(active),
        Some(active) if settings == Some(active) => Target::Settings(active),
        Some(_) => Target::Nothing,
        None => match (last_active.filter(|last| roots.contains(last)), roots) {
            (Some(last), _) => Target::Root(last),
            (None, [only]) => Target::Root(*only),
            (None, _) => Target::Nothing,
        },
    }
}

/// The Shell window whose settings the Settings window shows: the one that was in front
/// last, else the first one. The last active window is not in `shells` once it closed.
pub(crate) fn settings_shell<W: Copy + PartialEq>(
    last_active: Option<W>,
    shells: &[W],
) -> Option<W> {
    last_active
        .filter(|last| shells.contains(last))
        .or_else(|| shells.first().copied())
}

/// Pure: whether the Settings window (`settings`) is in front (`active`) and shows the
/// settings of the Shell window `own` (`settings_shell`).
pub(crate) fn settings_in_front_of<W: Copy + PartialEq>(
    own: W,
    active: Option<W>,
    settings: Option<W>,
    settings_shell: Option<W>,
) -> bool {
    settings.is_some_and(|settings| active == Some(settings)) && settings_shell == Some(own)
}

/// Pure: the window that shows a notice raised by the Shell window `own`: the Settings
/// window when it is in front (`active`) and shows `own`'s settings, else `own`.
pub(crate) fn notice_window<W: Copy + PartialEq>(
    own: W,
    active: Option<W>,
    settings: Option<W>,
    settings_shell: Option<W>,
) -> W {
    match settings {
        Some(settings) if settings_in_front_of(own, active, Some(settings), settings_shell) => {
            settings
        }
        _ => own,
    }
}

/// Where a project opens.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Placement<W> {
    /// In the window of its own that it has already.
    Focus(W),
    /// In a new window.
    Open,
}

/// Where a project opens: the window that already has it, or a new one.
pub(crate) fn project_placement<W: Copy>(root: &str, windows: &[(W, WindowKind)]) -> Placement<W> {
    windows
        .iter()
        .find(|(_, kind)| matches!(kind, WindowKind::Project { root: own } if own == root))
        .map_or(Placement::Open, |(window, _)| Placement::Focus(*window))
}

/// The projects that the main window does not show, because they have their own window.
pub(crate) fn own_window_projects<W>(windows: &[(W, WindowKind)]) -> HashSet<String> {
    windows
        .iter()
        .filter_map(|(_, kind)| match kind {
            WindowKind::Project { root } => Some(root.clone()),
            WindowKind::Main => None,
        })
        .collect()
}

/// The windows that open at launch. A folder argument opens only a window of its project, in
/// the Code view, and --no-restore only the main window, with nothing selected. Otherwise the
/// saved windows come back, the main window first. A project window whose folder is gone
/// (`exists` says so) does not come back, and a project comes back in one window only. The
/// main window keeps a conversation whose folder is gone: its sidebar says so. With no
/// window left (an upgrade or a first launch), the main window opens in the Agents view on
/// the last project, or with nothing selected.
pub(crate) fn launch_windows(
    mut saved: Vec<OpenWindow>,
    folder: Option<String>,
    no_restore: bool,
    last_project: Option<String>,
    exists: impl Fn(&str) -> bool,
) -> Vec<OpenWindow> {
    if let Some(root) = folder {
        return vec![OpenWindow {
            kind: WindowKind::Project { root },
            view: ViewKind::Code,
            selected: None,
        }];
    }
    let main = |project: Option<String>| OpenWindow {
        kind: WindowKind::Main,
        view: ViewKind::Agents,
        // With no task, the Shell opens the project's initial conversation.
        selected: project.map(|project| Selected {
            project,
            task: String::new(),
        }),
    };
    if no_restore {
        return vec![main(None)];
    }
    // The main window first, as the windows are saved, so it keeps the project it shows.
    saved.sort_by_key(|window| window.kind != WindowKind::Main);
    let mut windows: Vec<OpenWindow> = Vec::new();
    let mut shown = HashSet::new();
    for window in saved {
        let (keep, project) = match &window.kind {
            WindowKind::Main => (
                !windows.iter().any(|kept| kept.kind == WindowKind::Main),
                window
                    .selected
                    .as_ref()
                    .map(|selected| selected.project.clone()),
            ),
            WindowKind::Project { root } => {
                (exists(root) && !shown.contains(root), Some(root.clone()))
            }
        };
        if keep {
            shown.extend(project);
            windows.push(window);
        }
    }
    if windows.is_empty() {
        windows.push(main(last_project));
    }
    windows
}

/// Keeps the store for the windows that open later, and installs New Window and Open Folder
/// in New Window. Call it once, before the first window opens.
pub(crate) fn install(store: Arc<Mutex<Store>>, cx: &mut App) {
    cx.set_global(AppStore(store));
    // Both work with no window open, so they look for no target window. They run after
    // the window that dispatched them is released.
    cx.on_action(|_: &NewWindow, cx| {
        cx.defer(|cx| {
            if let Err(error) = open_main(cx) {
                report(failures::OPEN_MAIN_WINDOW, Some(format!("{error:#}")), cx);
            }
        })
    });
    cx.on_action(|_: &OpenFolderInNewWindow, cx| choose_folder_for_new_window(cx));
}

/// Opens a window with a Shell of `kind`, which comes back as `restore` says, and registers
/// it so shortcuts and menu commands reach it.
pub(crate) fn open_shell_window(
    kind: WindowKind,
    restore: Option<OpenWindow>,
    cx: &mut App,
) -> Result<AnyWindowHandle> {
    let store = cx.global::<AppStore>().0.clone();
    let shell_kind = kind.clone();
    let (window, shell) = gpui_kit::open_window(
        WindowOptions {
            // The Shell sets the blur behind this transparent window.
            window_background: WindowBackgroundAppearance::Transparent,
            window_min_size: Some(size(px(900.0), px(600.0))),
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1280.0), px(820.0)),
                cx,
            ))),
            ..gpui_kit::component::TitleBar::window_options()
        },
        cx,
        move |window, cx| {
            let shell = cx.new(|cx| Shell::new(store, shell_kind, restore, window, cx));
            let closing = shell.downgrade();
            // Settings stays open for the other windows (see `unregister`).
            window.on_window_should_close(cx, move |window, cx| {
                closing
                    .update(cx, |shell, cx| shell.should_close(window, cx))
                    .unwrap_or(true)
            });
            shell
        },
    )?;
    // The component RootPlugin supplies an opaque background by default. Override only
    // this root so app chrome can expose the native material; component/editor/popover
    // surfaces keep their opaque theme colors.
    #[cfg(target_os = "macos")]
    window.update(cx, |_, window, cx| {
        gpui_kit::base::Root::update(window, cx, |root, _, cx| {
            root.style().background = Some(Hsla::transparent_black().into());
            cx.notify();
        });
    })?;
    register(window, shell.downgrade(), kind, cx);
    cx.observe_release(&shell, move |_, cx| unregister(window, cx))
        .detach();
    Ok(window)
}

/// Brings the main window to the front, or opens one when none is open (New Window).
pub(crate) fn open_main(cx: &mut App) -> Result<AnyWindowHandle> {
    match main_window(cx) {
        Some((handle, _)) => {
            activate(handle, cx);
            Ok(handle)
        }
        None => open_shell_window(WindowKind::Main, None, cx),
    }
}

/// Opens the project at `root` (its key) in a window of its own, on conversation `task` or
/// the project's initial conversation. A project that has its own window already comes to
/// the front there. The main window lets the project go first: it saves and closes the
/// project's editor, and when the editor cannot close now the project stays where it is.
/// Its conversations keep running, because they belong to the app. Its terminals end, so
/// while one runs a command the main window asks first.
pub(crate) fn open_project_window(root: String, task: Option<String>, cx: &mut App) {
    open_project_window_after(root, task, false, cx);
}

/// `open_project_window`, once the user has `confirmed` that the command running in a
/// terminal of the project may stop, or before they were asked.
fn open_project_window_after(root: String, task: Option<String>, confirmed: bool, cx: &mut App) {
    // The window that asked has finished its update by then.
    cx.defer(move |cx| {
        if let Placement::Focus(handle) = project_placement(&root, &window_kinds(cx)) {
            reveal(handle, root, task, cx);
            return;
        }
        if let Some((handle, main)) = main_window(cx) {
            let busy = main
                .upgrade()
                .is_some_and(|main| main.read(cx).busy_terminal_for(&root, cx));
            if busy && !confirmed {
                ask_to_detach(handle, root, task, cx);
                return;
            }
            let detached = handle.update(cx, |_, window, cx| {
                main.update(cx, |shell, cx| shell.detach_project(&root, window, cx))
            });
            if !matches!(detached, Ok(Ok(true))) {
                return;
            }
        }
        let kind = WindowKind::Project { root: root.clone() };
        let restore = OpenWindow {
            kind: kind.clone(),
            view: ViewKind::Agents,
            selected: task.map(|task| Selected {
                project: root,
                task,
            }),
        };
        if let Err(error) = open_shell_window(kind, Some(restore), cx) {
            report(failures::OPEN_NEW_WINDOW, Some(format!("{error:#}")), cx);
        }
    });
}

/// Asks in the main window `handle`, brought to the front, whether the command running in
/// a terminal of the project at `root` may stop; "Stop and Open" opens the project in a
/// window of its own, on conversation `task`.
fn ask_to_detach(handle: AnyWindowHandle, root: String, task: Option<String>, cx: &mut App) {
    let (question, answers) = detach_question(&project_name(&root));
    let answer = handle.update(cx, |_, window, cx| {
        window.activate_window();
        window.prompt(PromptLevel::Warning, &question, None, &answers, cx)
    });
    let Ok(answer) = answer else {
        return;
    };
    cx.spawn(async move |cx| {
        if matches!(answer.await, Ok(1)) {
            cx.update(|cx| open_project_window_after(root, task, true, cx));
        }
    })
    .detach();
}

/// Shows conversation `task` of the project `project` (its key), or the project's initial
/// conversation, in the window that has the project: its own window, else the main window,
/// which opens when none is open. That window comes to the front.
pub(crate) fn show_elsewhere(project: String, task: Option<String>, cx: &mut App) {
    cx.defer(move |cx| {
        let handle = match project_placement(&project, &window_kinds(cx)) {
            Placement::Focus(handle) => handle,
            Placement::Open => match open_main(cx) {
                Ok(handle) => handle,
                Err(error) => {
                    report(failures::OPEN_MAIN_WINDOW, Some(format!("{error:#}")), cx);
                    return;
                }
            },
        };
        reveal(handle, project, task, cx);
    });
}

/// Brings the window `handle` to the front, showing conversation `task` of `project` (or
/// the project's initial conversation when the window shows another project).
fn reveal(handle: AnyWindowHandle, project: String, task: Option<String>, cx: &mut App) {
    defer_on_shell(
        handle,
        move |shell, window, cx| shell.reveal(project, task, window, cx),
        cx,
    );
}

/// Brings the window `handle` to the front, once GPUI releases the window.
fn activate(handle: AnyWindowHandle, cx: &mut App) {
    cx.defer(move |cx| {
        let _ = handle.update(cx, |_, window, _| window.activate_window());
    });
}

/// Asks for a project folder with the system's folder picker, then opens it in a window of
/// its own (Open Folder in New Window).
fn choose_folder_for_new_window(cx: &mut App) {
    let chosen = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some("Open project folder".into()),
    });
    cx.spawn(async move |cx| {
        let path = match chosen.await {
            Ok(Ok(paths)) => paths.and_then(|paths| paths.into_iter().next()),
            _ => {
                cx.update(|cx| report(failures::FOLDER_PICKER, None, cx));
                None
            }
        };
        if let Some(path) = path {
            cx.update(|cx| match Project::open(&path) {
                Ok(project) => open_project_window(project.key().to_owned(), None, cx),
                Err(error) => report(failures::OPEN_PROJECT, Some(format!("{error:#}")), cx),
            });
        }
    })
    .detach();
}

/// Shows `summary` as an error that stays until the user closes it, with `detail` (the
/// error itself) below it, in the window that a shortcut would reach, or prints them when no
/// window can show them.
fn report(summary: &str, detail: Option<String>, cx: &mut App) {
    match action_target(cx) {
        Target::Root(handle) => {
            let summary = summary.to_owned();
            defer_on_shell(
                handle,
                move |shell, _, cx| shell.show_notice(summary, NoticeKind::Error, detail, cx),
                cx,
            )
        }
        Target::Settings(handle) => {
            let note = error_notification(summary, detail.as_deref());
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, cx| window.push_notification(note, cx));
            })
        }
        Target::Nothing => {
            eprintln!("{summary}");
            if let Some(detail) = detail {
                eprintln!("{detail}");
            }
        }
    }
}

/// Adds the window `handle` with its Shell, so shortcuts and menu commands reach it.
fn register(handle: AnyWindowHandle, shell: WeakEntity<Shell>, kind: WindowKind, cx: &mut App) {
    let windows = cx.default_global::<Windows>();
    windows.entries.retain(|(entry, _, _)| *entry != handle);
    windows.entries.push((handle, shell, kind));
    save_windows(cx);
    redraw_shells(cx);
}

/// Removes the window `handle`, once it has closed.
fn unregister(handle: AnyWindowHandle, cx: &mut App) {
    let windows = cx.default_global::<Windows>();
    windows.entries.retain(|(entry, _, _)| *entry != handle);
    if windows.last_active == Some(handle) {
        windows.last_active = None;
    }
    save_windows(cx);
    settings_follow_shells(cx);
    redraw_shells(cx);
}

/// Makes an open Settings window show the settings of a window that is left, once a window
/// has closed (see `settings_shell`). Settings closes with the last window, because the app
/// quits once no window is left.
fn settings_follow_shells(cx: &mut App) {
    if settings_window(cx).is_none() {
        return;
    }
    match settings_shell_window(cx) {
        Some(handle) => defer_on_shell(
            handle,
            |shell, window, cx| shell.retarget_settings(window, cx),
            cx,
        ),
        None => close_settings(cx),
    }
}

/// Draws every Shell again once the windows changed, so the main window's sidebar marks the
/// projects with a window of their own.
fn redraw_shells(cx: &mut App) {
    cx.defer(|cx| {
        for shell in shells(cx) {
            let _ = shell.update(cx, |_, cx| cx.notify());
        }
    });
}

/// Saves the open windows for the next launch (see `save_open_windows`), once the window
/// that changed is released: a Shell calls it while it is updated, and a Shell cannot be read
/// then.
pub(crate) fn save_windows(cx: &mut App) {
    cx.defer(save_open_windows);
}

/// Saves the open windows for the next launch now, and saves nothing after: as the app quits,
/// its windows close one by one, and the saved list stays as it was at Quit.
pub(crate) fn save_windows_for_quit(cx: &mut App) {
    save_open_windows(cx);
    cx.default_global::<Windows>().quitting = true;
}

/// Saves every Shell window as the next launch restores it: the main window first, then the
/// project windows in the order they opened. An empty list is not saved, so the last window
/// that closes comes back at the next launch.
fn save_open_windows(cx: &mut App) {
    let Some(windows) = cx.try_global::<Windows>() else {
        return;
    };
    if windows.quitting {
        return;
    }
    let shells: Vec<_> = windows
        .entries
        .iter()
        .filter_map(|(_, shell, _)| shell.upgrade())
        .collect();
    let mut open: Vec<OpenWindow> = shells
        .iter()
        .map(|shell| shell.read(cx).snapshot())
        .collect();
    if open.is_empty() {
        return;
    }
    open.sort_by_key(|window| window.kind != WindowKind::Main);
    if let Some(AppStore(store)) = cx.try_global::<AppStore>()
        && let Ok(mut store) = store.lock()
    {
        // Only the next launch reads it: a failure changes nothing now.
        let _ = store.save_open_windows(&open);
    }
}

/// Records that the window `handle` came to the front.
pub(crate) fn set_last_active(handle: AnyWindowHandle, cx: &mut App) {
    cx.default_global::<Windows>().last_active = Some(handle);
}

/// The Shell window whose settings the Settings window shows (see `settings_shell`).
pub(crate) fn settings_shell_window(cx: &App) -> Option<AnyWindowHandle> {
    let windows = cx.try_global::<Windows>()?;
    let handles: Vec<_> = windows
        .entries
        .iter()
        .map(|(handle, _, _)| *handle)
        .collect();
    settings_shell(windows.last_active, &handles)
}

/// The Settings window while it is open.
pub(crate) fn settings_window(cx: &App) -> Option<AnyWindowHandle> {
    cx.try_global::<Windows>()
        .and_then(|windows| windows.settings)
}

/// Records the Settings window when it opens, and `None` once it has closed.
pub(crate) fn set_settings_window(handle: Option<AnyWindowHandle>, cx: &mut App) {
    cx.default_global::<Windows>().settings = handle;
}

/// Closes the Settings window when it is open.
pub(crate) fn close_settings(cx: &mut App) {
    if let Some(handle) = settings_window(cx) {
        set_settings_window(None, cx);
        let _ = handle.update(cx, |_, window, _| window.remove_window());
    }
}

/// The number of terminals in every window that run a command.
pub(crate) fn busy_terminals(cx: &App) -> usize {
    shells(cx)
        .iter()
        .filter_map(WeakEntity::upgrade)
        .map(|shell| shell.read(cx).busy_terminals_here(cx))
        .sum()
}

/// The Shell of every registered window, in the order the windows opened.
pub(crate) fn shells(cx: &App) -> Vec<WeakEntity<Shell>> {
    cx.try_global::<Windows>().map_or_else(Vec::new, |windows| {
        windows
            .entries
            .iter()
            .map(|(_, shell, _)| shell.clone())
            .collect()
    })
}

/// Every registered window and its kind, in the order the windows opened.
pub(crate) fn window_kinds(cx: &App) -> Vec<(AnyWindowHandle, WindowKind)> {
    cx.try_global::<Windows>().map_or_else(Vec::new, |windows| {
        windows
            .entries
            .iter()
            .map(|(handle, _, kind)| (*handle, kind.clone()))
            .collect()
    })
}

/// The main window and its Shell, when one is open.
fn main_window(cx: &App) -> Option<(AnyWindowHandle, WeakEntity<Shell>)> {
    cx.try_global::<Windows>().and_then(|windows| {
        windows
            .entries
            .iter()
            .find(|(_, _, kind)| *kind == WindowKind::Main)
            .map(|(handle, shell, _)| (*handle, shell.clone()))
    })
}

/// Where a shortcut or menu command goes now (see `action_window`).
pub(crate) fn action_target(cx: &App) -> Target<AnyWindowHandle> {
    let Some(windows) = cx.try_global::<Windows>() else {
        return Target::Nothing;
    };
    let handles: Vec<_> = windows
        .entries
        .iter()
        .map(|(handle, _, _)| *handle)
        .collect();
    action_window(
        cx.active_window(),
        windows.last_active,
        &handles,
        windows.settings,
    )
}

/// The Shell of the window `handle`, when it is registered.
fn shell_of(handle: AnyWindowHandle, cx: &App) -> Option<WeakEntity<Shell>> {
    cx.try_global::<Windows>().and_then(|windows| {
        windows
            .entries
            .iter()
            .find(|(entry, _, _)| *entry == handle)
            .map(|(_, shell, _)| shell.clone())
    })
}

/// Runs `handler` on the Shell of the window `handle`. Dispatch runs while GPUI has
/// borrowed the window, so the update is deferred until that borrow is released instead of
/// losing the action.
pub(crate) fn defer_on_shell(
    handle: AnyWindowHandle,
    handler: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    cx: &mut App,
) {
    let Some(shell) = shell_of(handle, cx) else {
        return;
    };
    cx.defer(move |cx| {
        let _ = handle.update(cx, |_, window, cx| {
            shell.update(cx, |shell, cx| handler(shell, window, cx))
        });
    });
}

/// Runs `handler` on the Workspace that the window `handle` shows, deferred as
/// `defer_on_shell` is. Only the Code view shows a Workspace: in the Agents view the
/// editor's commands do nothing.
pub(crate) fn defer_on_workspace(
    handle: AnyWindowHandle,
    handler: fn(&mut Workspace, &mut Window, &mut Context<Workspace>),
    cx: &mut App,
) {
    let Some(shell) = shell_of(handle, cx) else {
        return;
    };
    cx.defer(move |cx| {
        let _ = handle.update(cx, |_, window, cx| {
            let workspace = shell
                .update(cx, |shell, cx| shell.code_workspace(window, cx))
                .ok()
                .flatten();
            if let Some(workspace) = workspace {
                workspace.update(cx, |view, cx| handler(view, window, cx));
            }
        });
    });
}

/// Pure: the window a shortcut or menu command acts on. With Settings in front, that is
/// the window Settings shows the settings of (`settings_shell`).
pub(crate) fn routed_window<W>(target: Target<W>, settings_shell: Option<W>) -> Option<W> {
    match target {
        Target::Root(window) => Some(window),
        Target::Settings(_) => settings_shell,
        Target::Nothing => None,
    }
}

/// Runs `handler` on the Shell of the window the command acts on (`routed_window`), the
/// one behind Settings when Settings is in front, deferred until GPUI releases the window.
pub(crate) fn on_shell<A: Action>(
    cx: &mut App,
    handler: fn(&mut Shell, &mut Window, &mut Context<Shell>),
) {
    cx.on_action(move |_: &A, cx| {
        if let Some(handle) = routed_window(action_target(cx), settings_shell_window(cx)) {
            defer_on_shell(handle, handler, cx);
        }
    });
}

/// Runs `handler` on the Workspace that the window the command acts on (`routed_window`)
/// shows in its Code view, the window behind Settings when Settings is in front, deferred
/// until GPUI releases the window.
pub(crate) fn on_workspace<A: Action>(
    cx: &mut App,
    handler: fn(&mut Workspace, &mut Window, &mut Context<Workspace>),
) {
    cx.on_action(move |_: &A, cx| {
        if let Some(handle) = routed_window(action_target(cx), settings_shell_window(cx)) {
            defer_on_workspace(handle, handler, cx);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{
        Placement, Target, action_window, launch_windows, notice_window, own_window_projects,
        project_placement, routed_window, settings_in_front_of, settings_shell,
    };
    use std::collections::HashSet;
    use tandem_core::windows::{OpenWindow, Selected, ViewKind, WindowKind};

    fn project(root: &str) -> WindowKind {
        WindowKind::Project {
            root: root.to_owned(),
        }
    }

    fn main_window(view: ViewKind, selected: Option<(&str, &str)>) -> OpenWindow {
        OpenWindow {
            kind: WindowKind::Main,
            view,
            selected: selected.map(|(project, task)| Selected {
                project: project.to_owned(),
                task: task.to_owned(),
            }),
        }
    }

    fn project_window(root: &str, view: ViewKind, task: &str) -> OpenWindow {
        OpenWindow {
            kind: project(root),
            view,
            selected: Some(Selected {
                project: root.to_owned(),
                task: task.to_owned(),
            }),
        }
    }

    /// Every folder exists but `/gone`.
    fn exists(root: &str) -> bool {
        root != "/gone"
    }

    #[test]
    fn a_folder_argument_opens_only_a_window_of_its_project_in_the_code_view() {
        let saved = vec![
            main_window(ViewKind::Agents, Some(("/a", "1"))),
            project_window("/b", ViewKind::Code, "2"),
        ];
        let expected = vec![OpenWindow {
            kind: project("/folder"),
            view: ViewKind::Code,
            selected: None,
        }];
        assert_eq!(
            launch_windows(
                saved.clone(),
                Some("/folder".to_owned()),
                false,
                Some("/last".to_owned()),
                exists,
            ),
            expected
        );
        assert_eq!(
            launch_windows(saved, Some("/folder".to_owned()), true, None, exists),
            expected
        );
    }

    #[test]
    fn no_restore_opens_the_main_window_in_the_agents_view_with_nothing_selected() {
        let saved = vec![
            main_window(ViewKind::Code, Some(("/a", "1"))),
            project_window("/b", ViewKind::Code, "2"),
        ];
        assert_eq!(
            launch_windows(saved, None, true, Some("/last".to_owned()), exists),
            vec![main_window(ViewKind::Agents, None)]
        );
    }

    #[test]
    fn the_saved_windows_come_back_in_their_views_with_their_conversations() {
        let saved = vec![
            main_window(ViewKind::Agents, Some(("/a", "1"))),
            project_window("/b", ViewKind::Code, "2"),
        ];
        assert_eq!(
            launch_windows(saved.clone(), None, false, Some("/last".to_owned()), exists),
            saved
        );
    }

    #[test]
    fn a_saved_project_window_whose_folder_is_missing_does_not_come_back() {
        let saved = vec![
            main_window(ViewKind::Code, Some(("/a", "1"))),
            project_window("/gone", ViewKind::Code, "2"),
            project_window("/c", ViewKind::Agents, "3"),
        ];
        assert_eq!(
            launch_windows(saved, None, false, None, exists),
            vec![
                main_window(ViewKind::Code, Some(("/a", "1"))),
                project_window("/c", ViewKind::Agents, "3"),
            ]
        );
    }

    #[test]
    fn a_saved_main_window_keeps_a_conversation_whose_folder_is_missing() {
        let saved = vec![main_window(ViewKind::Code, Some(("/gone", "1")))];
        assert_eq!(
            launch_windows(saved.clone(), None, false, None, exists),
            saved
        );
    }

    #[test]
    fn only_the_main_window_is_left_when_every_project_window_is_missing() {
        let saved = vec![project_window("/gone", ViewKind::Code, "2")];
        assert_eq!(
            launch_windows(saved, None, false, Some("/last".to_owned()), exists),
            vec![main_window(ViewKind::Agents, Some(("/last", "")))]
        );
    }

    #[test]
    fn a_project_comes_back_in_one_window_only() {
        let saved = vec![
            main_window(ViewKind::Agents, Some(("/a", "1"))),
            project_window("/b", ViewKind::Code, "2"),
            project_window("/b", ViewKind::Agents, "3"),
            main_window(ViewKind::Code, Some(("/c", "4"))),
        ];
        assert_eq!(
            launch_windows(saved, None, false, None, exists),
            vec![
                main_window(ViewKind::Agents, Some(("/a", "1"))),
                project_window("/b", ViewKind::Code, "2"),
            ]
        );
        // The main window shows its project; a window of the same project does not open.
        let saved = vec![
            project_window("/a", ViewKind::Code, "2"),
            main_window(ViewKind::Agents, Some(("/a", "1"))),
        ];
        assert_eq!(
            launch_windows(saved, None, false, None, exists),
            vec![main_window(ViewKind::Agents, Some(("/a", "1")))]
        );
    }

    #[test]
    fn with_nothing_saved_the_main_window_opens_the_last_project_in_the_agents_view() {
        assert_eq!(
            launch_windows(Vec::new(), None, false, Some("/last".to_owned()), exists),
            vec![main_window(ViewKind::Agents, Some(("/last", "")))]
        );
    }

    #[test]
    fn with_nothing_saved_and_no_last_project_the_main_window_opens_with_nothing_selected() {
        assert_eq!(
            launch_windows(Vec::new(), None, false, None, exists),
            vec![main_window(ViewKind::Agents, None)]
        );
    }

    #[test]
    fn a_project_with_its_own_window_is_focused_there() {
        let windows = [
            (1, WindowKind::Main),
            (2, project("/b")),
            (3, project("/c")),
        ];
        assert_eq!(project_placement("/b", &windows), Placement::Focus(2));
        assert_eq!(project_placement("/c", &windows), Placement::Focus(3));
    }

    #[test]
    fn a_project_in_the_main_window_or_in_no_window_opens_a_window() {
        let windows = [(1, WindowKind::Main), (2, project("/b"))];
        assert_eq!(project_placement("/a", &windows), Placement::Open);
        assert_eq!(
            project_placement("/a", &[] as &[(u32, WindowKind)]),
            Placement::Open
        );
    }

    #[test]
    fn only_project_windows_have_their_own_window_projects() {
        let windows = [
            (1, WindowKind::Main),
            (2, project("/b")),
            (3, project("/c")),
        ];
        assert_eq!(
            own_window_projects(&windows),
            HashSet::from(["/b".to_owned(), "/c".to_owned()])
        );
        assert!(own_window_projects(&[(1, WindowKind::Main)]).is_empty());
    }

    #[test]
    fn with_two_shell_windows_the_active_one_gets_the_action() {
        assert_eq!(
            action_window(Some(1), Some(2), &[1, 2], None),
            Target::Root(1)
        );
        assert_eq!(
            action_window(Some(2), Some(1), &[1, 2], None),
            Target::Root(2)
        );
    }

    #[test]
    fn an_active_root_gets_the_action() {
        assert_eq!(
            action_window(Some(2), Some(1), &[1, 2], Some(9)),
            Target::Root(2)
        );
    }

    #[test]
    fn the_active_settings_window_gets_the_action() {
        assert_eq!(
            action_window(Some(9), Some(1), &[1, 2], Some(9)),
            Target::Settings(9)
        );
    }

    #[test]
    fn an_active_window_that_is_not_ours_gets_nothing() {
        assert_eq!(
            action_window(Some(5), Some(1), &[1, 2], Some(9)),
            Target::Nothing
        );
        assert_eq!(action_window(Some(5), Some(1), &[1], None), Target::Nothing);
    }

    #[test]
    fn with_no_active_window_the_last_active_root_gets_the_action() {
        assert_eq!(
            action_window(None, Some(2), &[1, 2], Some(9)),
            Target::Root(2)
        );
    }

    #[test]
    fn with_no_active_window_and_no_last_active_the_only_root_gets_the_action() {
        assert_eq!(action_window(None, None, &[1], None), Target::Root(1));
    }

    #[test]
    fn with_no_active_window_two_roots_and_no_last_active_nothing_gets_the_action() {
        assert_eq!(action_window(None, None, &[1, 2], Some(9)), Target::Nothing);
        assert_eq!(action_window::<u32>(None, None, &[], None), Target::Nothing);
    }

    #[test]
    fn settings_follows_the_last_active_shell_window() {
        assert_eq!(settings_shell(Some(2), &[1, 2, 3]), Some(2));
        assert_eq!(settings_shell(Some(1), &[1, 2, 3]), Some(1));
    }

    #[test]
    fn with_no_last_active_window_settings_follows_the_first_shell_window() {
        assert_eq!(settings_shell(None, &[1, 2]), Some(1));
        assert_eq!(settings_shell(None, &[3]), Some(3));
    }

    #[test]
    fn once_the_last_active_window_is_closed_settings_follows_the_first_shell_window() {
        assert_eq!(settings_shell(Some(1), &[2, 3]), Some(2));
    }

    #[test]
    fn with_no_shell_window_settings_follows_nothing() {
        assert_eq!(settings_shell::<u32>(None, &[]), None);
        assert_eq!(settings_shell(Some(1), &[]), None);
    }

    #[test]
    fn a_last_active_window_that_was_unregistered_is_not_used() {
        assert_eq!(action_window(None, Some(3), &[1, 2], None), Target::Nothing);
        assert_eq!(action_window(None, Some(3), &[1], None), Target::Root(1));
    }

    #[test]
    fn settings_in_front_of_needs_settings_in_front_showing_this_window() {
        assert!(settings_in_front_of(1, Some(9), Some(9), Some(1)));
        // Settings shows another window's settings.
        assert!(!settings_in_front_of(1, Some(9), Some(9), Some(2)));
        // Settings is open but behind.
        assert!(!settings_in_front_of(1, Some(1), Some(9), Some(1)));
        // Settings is closed.
        assert!(!settings_in_front_of(1, Some(9), None, Some(1)));
        assert!(!settings_in_front_of(1, None, None, None));
    }

    #[test]
    fn notice_window_uses_settings_only_when_it_shows_this_window() {
        assert_eq!(notice_window(1, Some(9), Some(9), Some(1)), 9);
        // Settings shows another window's settings.
        assert_eq!(notice_window(1, Some(9), Some(9), Some(2)), 1);
        // Settings is open but behind.
        assert_eq!(notice_window(1, Some(1), Some(9), Some(1)), 1);
        assert_eq!(notice_window(1, None, None, None), 1);
    }

    #[test]
    fn commands_with_settings_in_front_go_to_its_window() {
        assert_eq!(routed_window(Target::Settings(9), Some(2)), Some(2));
        assert_eq!(routed_window(Target::Settings(9), None), None);
        assert_eq!(routed_window(Target::Root(1), Some(2)), Some(1));
        assert_eq!(routed_window(Target::<u32>::Nothing, Some(2)), None);
    }
}
