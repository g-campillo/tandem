//! The Settings window: the Settings view in a window of its own, beside the other windows.
//! The app has one. It draws the view of the Workspace that the Shell gives it as the
//! settings source (`Shell::settings_source`), so a change made in it reaches the editor at
//! once and a change made elsewhere shows in it; the Shell gives it another source when its
//! selection or view changes (`open_or_retarget`). Its traffic lights close it, and so does
//! ⌘W (handled with the other app-wide shortcuts in `install_actions`).
use super::fonts::FaceStyle;
use super::*;
use crate::appearance::{palette, ui_fonts};
use gpui_kit::component::{ActiveTheme as _, StyledExt as _};

/// The root of the Settings window.
pub(super) struct SettingsWindow {
    workspace: WeakEntity<Workspace>,
    _workspace_changed: Subscription,
}

/// Shows the settings of `workspace` in the Settings window: opens the window when it is
/// closed, and makes the open one draw `workspace` otherwise. It runs once the current
/// update is over, because the window draws from `workspace`.
pub(crate) fn open_or_retarget(workspace: Entity<Workspace>, cx: &mut App) {
    cx.defer(move |cx| {
        if let Some(handle) = routing::settings_window(cx)
            .filter(|handle| cx.windows().contains(handle))
            .and_then(|handle| handle.downcast::<SettingsWindow>())
        {
            let weak = workspace.downgrade();
            let _ = handle.update(cx, |settings, _, cx| settings.retarget(weak, cx));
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
    let (handle, _) = gpui_kit::open_window(options, cx, move |window, cx| {
        let handle = window.window_handle();
        cx.new(|cx| SettingsWindow::new(workspace, handle, cx))
    })?;
    routing::set_settings_window(Some(handle), cx);
    Ok(())
}

impl SettingsWindow {
    fn new(workspace: Entity<Workspace>, handle: AnyWindowHandle, cx: &mut Context<Self>) -> Self {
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
