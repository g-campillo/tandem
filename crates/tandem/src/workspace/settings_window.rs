//! The Settings window: the Settings view in a window of its own, beside the other windows.
//! The app has one. It draws the view of the Workspace that a Shell gives it as the settings
//! source (`Shell::settings_source`), so a change made in it reaches the editor at once and
//! a change made elsewhere shows in it. Its traffic lights close it, and so does ⌘W (handled
//! with the other app-wide shortcuts in `install_actions`).
//!
//! Settings follows the window in front. It shows the settings source of the Shell window
//! that was in front last, else of the first Shell window (`routing::settings_shell`). That
//! Shell gives it its source again (`open_or_retarget`) when it comes to the front, and when
//! its selection or view changes. When that window closes, the next one gives its source, and
//! Settings closes with the last window.
//! - The **Claude** page shows the selected conversation of the window that was last in
//!   front. Its preferences (Use my Claude Code setup, Permissions, help levels) are saved for
//!   all projects and apply in every window.
//! - **Appearance**, **Fonts** and **Editor** are app-wide.
//! - **Language tools** shows the tools of that window's selected project once its Code view
//!   was shown. Otherwise it says to show the Code view of a project.
use super::fonts::FaceStyle;
use super::*;
use crate::appearance::{palette, ui_fonts};
use gpui_kit::component::{ActiveTheme as _, StyledExt as _};

/// The root of the Settings window.
pub(super) struct SettingsWindow {
    workspace: WeakEntity<Workspace>,
    _workspace_changed: Subscription,
    /// Shows the menus for Settings when it comes to the front.
    _activation: Subscription,
}

/// The view of the Settings window, recorded when the window opens. The window's own root
/// is the toolkit's `Root`, which wraps this view, so the window handle cannot be downcast
/// to it.
struct SettingsView(WeakEntity<SettingsWindow>);

impl Global for SettingsView {}

/// Shows the settings of `workspace` in the Settings window: opens the window when it is
/// closed, and makes the open one draw `workspace` otherwise. It runs once the current
/// update is over, because the window draws from `workspace`.
pub(crate) fn open_or_retarget(workspace: Entity<Workspace>, cx: &mut App) {
    cx.defer(move |cx| {
        if let Some(settings) = open_view(cx) {
            let weak = workspace.downgrade();
            settings.update(cx, |settings, cx| settings.retarget(weak, cx));
        } else {
            match open(workspace.clone(), cx) {
                // The activity bar shows whether Settings is open.
                Ok(()) => workspace.update(cx, |_, cx| cx.notify()),
                Err(error) => workspace.update(cx, |view, cx| {
                    view.message(format!("Could not open Settings: {error:#}"), true, cx)
                }),
            }
        }
    });
}

/// The view of the Settings window while the window is open.
fn open_view(cx: &App) -> Option<Entity<SettingsWindow>> {
    let view = cx
        .try_global::<SettingsView>()
        .and_then(|view| view.0.upgrade());
    view_to_retarget(routing::settings_window(cx), &cx.windows(), view)
}

/// `view`, the view of the Settings window `window`, while `open_windows` still has that
/// window. `window` is `None` once the window was closed with ⌘W, and `view` is `None`
/// once the view was released.
fn view_to_retarget<W: PartialEq, V>(
    window: Option<W>,
    open_windows: &[W],
    view: Option<V>,
) -> Option<V> {
    window
        .filter(|window| open_windows.contains(window))
        .and(view)
}

/// Opens the Settings window of `workspace`, and records it as the app's Settings window.
fn open(workspace: Entity<Workspace>, cx: &mut App) -> Result<()> {
    let options = WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some("Settings".into()),
            ..Default::default()
        }),
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(860.), px(640.)),
            cx,
        ))),
        window_min_size: Some(size(px(560.), px(420.))),
        ..Default::default()
    };
    let (handle, view) = gpui_kit::open_window(options, cx, move |window, cx| {
        let handle = window.window_handle();
        cx.new(|cx| SettingsWindow::new(workspace, handle, window, cx))
    })?;
    routing::set_settings_window(Some(handle), cx);
    cx.set_global(SettingsView(view.downgrade()));
    Ok(())
}

impl SettingsWindow {
    fn new(
        workspace: Entity<Workspace>,
        handle: AnyWindowHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.on_release(move |this, cx| {
            if routing::settings_window(cx) == Some(handle) {
                routing::set_settings_window(None, cx);
            }
            // The activity bar shows whether Settings is open.
            let _ = this.workspace.update(cx, |_, cx| cx.notify());
        })
        .detach();
        Self {
            workspace: workspace.downgrade(),
            _workspace_changed: cx.observe(&workspace, |_, _, cx| cx.notify()),
            _activation: cx.observe_window_activation(window, |_, window, cx| {
                if window.is_window_active() {
                    commands::sync_settings_menus(cx);
                }
            }),
        }
    }

    /// Draws the settings of `workspace` from now on, in place of the Workspace drawn so far.
    fn retarget(&mut self, workspace: WeakEntity<Workspace>, cx: &mut Context<Self>) {
        let Some(entity) = workspace.upgrade() else {
            return;
        };
        if self.workspace.entity_id() == entity.entity_id() {
            return;
        }
        self._workspace_changed = cx.observe(&entity, |_, _, cx| cx.notify());
        self.workspace = workspace;
        cx.notify();
    }
}

impl Render for SettingsWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx.theme().mode);
        let content = self
            .workspace
            .update(cx, |view, cx| view.settings_view(cx))
            .ok();
        // The view fills the window and follows its size: the sidebar stays within its
        // width range, the page takes the rest and scrolls on its own.
        div()
            .id("settings-window")
            .v_flex()
            .size_full()
            .bg(p.surface)
            .text_color(p.foreground)
            .face(&ui_fonts(cx).interface)
            .line_height(relative(1.43))
            .children(content)
    }
}

#[cfg(test)]
mod tests {
    use super::view_to_retarget;

    #[test]
    fn the_recorded_view_is_retargeted_while_its_window_is_open() {
        assert_eq!(
            view_to_retarget(Some(1), &[3, 1], Some("view")),
            Some("view")
        );
    }

    #[test]
    fn nothing_is_retargeted_once_the_settings_window_is_closed() {
        // ⌘W forgets the window at once.
        assert_eq!(view_to_retarget(None, &[3], Some("view")), None);
        // The traffic lights close it before its view is released.
        assert_eq!(view_to_retarget(Some(1), &[3], Some("view")), None);
        // Its view was released.
        assert_eq!(view_to_retarget::<u32, &str>(Some(1), &[3, 1], None), None);
    }
}
