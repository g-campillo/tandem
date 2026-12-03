//! The Settings window: the Settings view in a window of its own, beside the editor. The
//! window draws the workspace's view, so a change made in it reaches the editor at once
//! and a change made elsewhere shows in it. Its traffic lights close it, and so does ⌘W
//! (handled with the other app-wide shortcuts in `install_actions`).
use super::fonts::FaceStyle;
use super::*;
use crate::appearance::{palette, ui_fonts};
use gpui_kit::component::{ActiveTheme as _, StyledExt as _};

/// The root of the Settings window.
pub(super) struct SettingsWindow {
    workspace: WeakEntity<Workspace>,
    _workspace_changed: Subscription,
}

/// Opens the Settings window of `workspace`, and records it as the app's Settings window.
pub(super) fn open(workspace: Entity<Workspace>, cx: &mut App) -> Result<()> {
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
        let changed = cx.observe(&workspace, |_, _, cx| cx.notify());
        let weak = workspace.downgrade();
        cx.on_release(move |_, cx| {
            if routing::settings_window(cx) == Some(handle) {
                routing::set_settings_window(None, cx);
            }
            // The activity bar shows whether Settings is open.
            let _ = weak.update(cx, |_, cx| cx.notify());
        })
        .detach();
        Self {
            workspace: workspace.downgrade(),
            _workspace_changed: changed,
        }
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
