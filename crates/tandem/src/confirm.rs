//! A question before an action that cannot be undone, in a toolkit dialog. Enter and
//! Escape keep things as they are; the destructive answer takes a click, or Tab and Space.

use crate::appearance::ui_fonts;
use crate::workspace::fonts::FaceStyle as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{WindowExt as _, h_flex};
use gpui_kit::*;
use std::rc::Rc;

/// The words of the question.
pub struct Confirm {
    /// The decision, such as "Stop the running command?".
    pub title: SharedString,
    /// The consequence, in one sentence.
    pub detail: SharedString,
    /// The safe answer, which Enter and Escape choose.
    pub keep: SharedString,
    /// The destructive answer.
    pub act: SharedString,
}

impl Confirm {
    /// The question before a terminal that runs a command stops.
    pub fn stop_terminal() -> Self {
        Self {
            title: "Stop the running command?".into(),
            detail: "The terminal ends, and so does the command running in it.".into(),
            keep: "Keep running".into(),
            act: "Stop terminal".into(),
        }
    }
}

/// Opens `confirm` in `window`; `on_act` runs when the destructive answer is chosen.
pub fn open_confirm(
    confirm: Confirm,
    on_act: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let on_act = Rc::new(on_act);
    // Dialogs are drawn outside the window's views, so they do not inherit their font.
    let face = ui_fonts(cx).interface.clone();
    window.open_dialog(cx, move |dialog, _, _| {
        let on_act = on_act.clone();
        let footer = h_flex()
            .justify_end()
            .gap_2()
            .child(
                Button::new("confirm-act")
                    .label(confirm.act.clone())
                    .outline()
                    .on_click(move |_, window, cx| {
                        // The dialog gives the focus back first, so `on_act` can move it.
                        window.close_dialog(cx);
                        on_act(window, cx);
                    }),
            )
            .child(
                Button::new("confirm-keep")
                    .label(confirm.keep.clone())
                    .primary()
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            );
        // Enter reaches the dialog's Confirm binding, which calls `on_ok`, and Escape its
        // Cancel binding: both close it and change nothing.
        dialog
            .title(confirm.title.clone())
            .face_family(&face)
            .w(px(400.))
            .child(div().child(confirm.detail.clone()))
            .footer(footer)
            .on_ok(|_, _, _| true)
            .on_cancel(|_, _, _| true)
    });
}
