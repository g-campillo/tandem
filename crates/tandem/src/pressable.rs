//! Rows that act like a Button for the keyboard, where a Button cannot lay out the content:
//! text that wraps, or a row that holds a button of its own.
use gpui_kit::component::ThemeStyled as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Div, ElementId, InteractiveElement as _, IntoElement, MouseButton, RenderOnce, Role,
    SharedString, Stateful, StatefulInteractiveElement as _, Window,
};
use std::rc::Rc;

/// Pure: whether `key`, pressed without modifiers, presses a focused row: Enter or Space,
/// as for a Button.
pub fn presses(key: &str, modified: bool) -> bool {
    !modified && matches!(key, "enter" | "space")
}

/// What pressing a row runs, shared by its click and key handlers.
type OnPress = Rc<dyn Fn(&mut Window, &mut App)>;

/// A row that acts like a Button for the keyboard; see [`pressable`].
#[derive(IntoElement)]
pub struct Pressable {
    row: Stateful<Div>,
    key: SharedString,
    label: SharedString,
    on_press: OnPress,
}

/// Makes `row` a tab stop that shows the focus ring while focused and runs `on_press`
/// on a click, Enter or Space. Its focus handle is keyed by `key`, so it survives
/// re-renders. The handle is made when the row is drawn, so the caller needs no window.
pub fn pressable(
    row: Stateful<Div>,
    key: impl Into<SharedString>,
    label: impl Into<SharedString>,
    on_press: impl Fn(&mut Window, &mut App) + 'static,
) -> Pressable {
    Pressable {
        row,
        key: key.into(),
        label: label.into(),
        on_press: Rc::new(on_press),
    }
}

impl RenderOnce for Pressable {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = window
            .use_keyed_state(
                ElementId::Name(format!("{}-focus", self.key).into()),
                cx,
                |_, cx| cx.focus_handle().tab_stop(true),
            )
            .read(cx)
            .clone();
        let focused = focus.is_focused(window);
        let (clicked, on_press) = (self.on_press.clone(), self.on_press);
        self.row
            .track_focus(&focus)
            .role(Role::Button)
            .aria_label(self.label)
            .when(focused, |row| row.focus_ring_style(window, cx))
            // As with a Button, a click leaves the focus where it was, such as in the
            // message box.
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            // GPUI turns Enter and Space on a focused element into a click as the key comes
            // up; the key down below has pressed the row by then, so that click is let go.
            .on_click(move |event, window, cx| {
                if !event.is_keyboard() {
                    clicked(window, cx);
                }
            })
            .on_key_down(move |event, window, cx| {
                let keystroke = &event.keystroke;
                if !focus.is_focused(window)
                    || !presses(&keystroke.key, keystroke.modifiers.modified())
                {
                    return;
                }
                cx.stop_propagation();
                // A held key presses once.
                if !event.is_held {
                    on_press(window, cx);
                }
            })
    }
}

#[cfg(test)]
mod tests {
    use super::presses;

    #[test]
    fn presses_enter_and_space_only() {
        assert!(presses("enter", false));
        assert!(presses("space", false));
        // Command-Return and the like belong to other commands.
        assert!(!presses("enter", true));
        assert!(!presses("a", false));
        assert!(!presses("tab", false));
    }
}
