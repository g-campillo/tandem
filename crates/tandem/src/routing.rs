//! Routes shortcuts and menu commands to a window. GPUI runs only the newest app-wide
//! listener of an action, so each action has one listener, installed once, and it picks the
//! target window when the action runs.

use crate::shell::Shell;
use crate::workspace::Workspace;
use gpui_kit::{Action, AnyWindowHandle, App, Context, Global, WeakEntity, Window};

/// The app's windows, for routing shortcuts and menu commands.
#[derive(Default)]
pub(crate) struct Windows {
    /// The windows with a root view, in the order they opened.
    entries: Vec<(AnyWindowHandle, WindowRoot)>,
    /// The window of `entries` that was in front last.
    last_active: Option<AnyWindowHandle>,
    /// The Settings window while it is open.
    settings: Option<AnyWindowHandle>,
}

impl Global for Windows {}

/// The root view of a window.
#[derive(Clone)]
pub(crate) enum WindowRoot {
    Shell(WeakEntity<Shell>),
}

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

/// Adds the window `handle` with its root view, so shortcuts and menu commands reach it.
pub(crate) fn register(handle: AnyWindowHandle, root: WindowRoot, cx: &mut App) {
    let windows = cx.default_global::<Windows>();
    windows.entries.retain(|(entry, _)| *entry != handle);
    windows.entries.push((handle, root));
}

/// Removes the window `handle`, once it has closed.
pub(crate) fn unregister(handle: AnyWindowHandle, cx: &mut App) {
    let windows = cx.default_global::<Windows>();
    windows.entries.retain(|(entry, _)| *entry != handle);
    if windows.last_active == Some(handle) {
        windows.last_active = None;
    }
}

/// Records that the window `handle` came to the front.
pub(crate) fn set_last_active(handle: AnyWindowHandle, cx: &mut App) {
    cx.default_global::<Windows>().last_active = Some(handle);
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

/// The root views of every registered window, in the order the windows opened.
pub(crate) fn roots(cx: &App) -> Vec<WindowRoot> {
    cx.try_global::<Windows>().map_or_else(Vec::new, |windows| {
        windows
            .entries
            .iter()
            .map(|(_, root)| root.clone())
            .collect()
    })
}

/// Where a shortcut or menu command goes now (see `action_window`).
pub(crate) fn action_target(cx: &App) -> Target<AnyWindowHandle> {
    let Some(windows) = cx.try_global::<Windows>() else {
        return Target::Nothing;
    };
    let handles: Vec<_> = windows.entries.iter().map(|(handle, _)| *handle).collect();
    action_window(
        cx.active_window(),
        windows.last_active,
        &handles,
        windows.settings,
    )
}

/// The root view of the window `handle`, when it is registered.
fn root_of(handle: AnyWindowHandle, cx: &App) -> Option<WindowRoot> {
    cx.try_global::<Windows>().and_then(|windows| {
        windows
            .entries
            .iter()
            .find(|(entry, _)| *entry == handle)
            .map(|(_, root)| root.clone())
    })
}

/// Runs `handler` on the Shell of the window `handle`. Dispatch runs while GPUI has
/// borrowed the window, so the update is deferred until that borrow is released instead of
/// losing the action.
pub(crate) fn defer_on_shell(
    handle: AnyWindowHandle,
    handler: fn(&mut Shell, &mut Window, &mut Context<Shell>),
    cx: &mut App,
) {
    let Some(WindowRoot::Shell(shell)) = root_of(handle, cx) else {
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
    let Some(WindowRoot::Shell(shell)) = root_of(handle, cx) else {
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

/// Runs `handler` on the target window's Shell, deferred until GPUI releases the window.
pub(crate) fn on_shell<A: Action>(
    cx: &mut App,
    handler: fn(&mut Shell, &mut Window, &mut Context<Shell>),
) {
    cx.on_action(move |_: &A, cx| {
        if let Target::Root(handle) = action_target(cx) {
            defer_on_shell(handle, handler, cx);
        }
    });
}

/// Runs `handler` on the Workspace that the target window shows in its Code view, deferred
/// until GPUI releases the window.
pub(crate) fn on_workspace<A: Action>(
    cx: &mut App,
    handler: fn(&mut Workspace, &mut Window, &mut Context<Workspace>),
) {
    cx.on_action(move |_: &A, cx| {
        if let Target::Root(handle) = action_target(cx) {
            defer_on_workspace(handle, handler, cx);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{Target, action_window};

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
    fn a_last_active_window_that_was_unregistered_is_not_used() {
        assert_eq!(action_window(None, Some(3), &[1, 2], None), Target::Nothing);
        assert_eq!(action_window(None, Some(3), &[1], None), Target::Root(1));
    }
}
