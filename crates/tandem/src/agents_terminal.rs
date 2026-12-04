//! The Agents view's terminal pane: the Shell's shell of each project, the title bar button
//! that shows or hides the pane, and the pane's drawing.

use super::terminal_pane::{TOGGLE_TERMINAL, terminal_unavailable};
use super::{Shell, agents_view};
use crate::appearance::{glass_panel, palette, ui_fonts};
use crate::workspace::commands::shortcut;
use crate::workspace::fonts::FaceStyle as _;
use crate::workspace::{terminal_font, tooltip};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::*;
use gpui_kit::*;
use std::path::Path;
use tandem_core::windows::ViewKind;
use tandem_terminal::{Terminal, TerminalView};

/// The pane's name in its header.
const TERMINAL: &str = "Terminal";
/// The header button that ends the shell.
const STOP_TERMINAL: &str = "Stop Terminal";
/// The header button that hides the pane.
const HIDE_TERMINAL: &str = "Hide Terminal";

impl Shell {
    /// ⌃`: the Code view's terminal in the Code view, the terminal pane in the Agents view.
    pub(super) fn toggle_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.view {
            ViewKind::Code => {
                if let Some(workspace) = self.code_workspace(window, cx) {
                    workspace.update(cx, |workspace, cx| workspace.toggle_terminal(window, cx));
                }
            }
            ViewKind::Agents => self.toggle_terminal_pane(window, cx),
        }
    }

    /// ⌘J: the Code view's bottom panel, or the Agents view's terminal pane.
    pub(super) fn toggle_bottom_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.view {
            ViewKind::Code => {
                if let Some(workspace) = self.code_workspace(window, cx) {
                    workspace.update(cx, |workspace, cx| {
                        workspace.toggle_bottom_panel(window, cx)
                    });
                }
            }
            ViewKind::Agents => self.toggle_terminal_pane(window, cx),
        }
    }

    fn toggle_terminal_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.terminal_open {
            self.hide_terminal_pane(window, cx);
        } else {
            self.show_terminal_pane(window, cx);
        }
    }

    /// Shows the pane with the selected project's shell, started when it has none, and puts
    /// the keyboard focus in it. Says why when the pane cannot show.
    fn show_terminal_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let project = self
            .selected
            .as_ref()
            .map(|selected| selected.project.clone());
        if let Some(reason) = terminal_unavailable(project.as_deref(), agents_view::folder_missing)
        {
            return self.notice(reason, cx);
        }
        let Some(terminal) = project.and_then(|project| self.project_terminal(&project, cx)) else {
            return;
        };
        self.terminal_open = true;
        window.focus(&terminal.focus_handle(cx), cx);
        cx.notify();
    }

    /// Hides the pane and puts the keyboard focus in the message box. The shell goes on.
    fn hide_terminal_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.terminal_open = false;
        self.conversation.update(cx, |conversation, cx| {
            conversation.focus_composer(window, cx)
        });
        cx.notify();
    }

    /// The Agents view's shell of `project`, started in its folder when it has none; `None`,
    /// after a notice, when it cannot start.
    fn project_terminal(
        &mut self,
        project: &str,
        cx: &mut Context<Self>,
    ) -> Option<Entity<TerminalView>> {
        if let Some(terminal) = self.terminals.get(project) {
            return Some(terminal.clone());
        }
        match Terminal::new(Path::new(project)) {
            Ok(terminal) => {
                let font = terminal_font(ui_fonts(cx));
                let view = cx.new(|cx| {
                    let mut view = TerminalView::new(terminal, cx).filling();
                    view.set_font(font, cx);
                    view
                });
                self.terminals.insert(project.to_owned(), view.clone());
                Some(view)
            }
            Err(error) => {
                self.notice(format!("Could not start a terminal: {error:#}"), cx);
                None
            }
        }
    }

    /// Stop: ends the selected project's shell and hides the pane.
    fn stop_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(selected) = &self.selected {
            self.terminals.remove(&selected.project);
        }
        self.hide_terminal_pane(window, cx);
    }

    /// After a conversation is selected, an open pane shows that project's shell, started
    /// when needed. It closes when the project's folder is gone. The keyboard focus stays.
    pub(super) fn follow_terminal_pane(&mut self, cx: &mut Context<Self>) {
        if !self.terminal_open {
            return;
        }
        let project = self
            .selected
            .as_ref()
            .map(|selected| selected.project.clone());
        self.terminal_open = match project {
            Some(project)
                if terminal_unavailable(Some(&project), agents_view::folder_missing).is_none() =>
            {
                self.project_terminal(&project, cx).is_some()
            }
            _ => false,
        };
    }

    /// The title bar's terminal button. It shows or hides the pane, and is disabled with the
    /// reason in its tooltip when the pane cannot show. A press on it does not move the window.
    pub(super) fn terminal_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let selected = self
            .selected
            .as_ref()
            .map(|selected| selected.project.as_str());
        let unavailable = terminal_unavailable(selected, agents_view::folder_missing);
        let button = Button::new("agents-terminal")
            .icon(Lucide::SquareTerminal)
            .ghost()
            .xsmall()
            .selected(self.terminal_open)
            .disabled(unavailable.is_some())
            .accessibility_label(TOGGLE_TERMINAL)
            .on_click(cx.listener(|this, _, window, cx| this.toggle_terminal_pane(window, cx)));
        let wrapper = div()
            .id("agents-terminal-button")
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        match unavailable {
            None => wrapper
                .child(button.tooltip(tooltip(TOGGLE_TERMINAL, shortcut(TOGGLE_TERMINAL))))
                .into_any_element(),
            // A disabled button shows no tooltip, so the wrapper shows the reason.
            Some(reason) => {
                let face = ui_fonts(cx).interface.clone();
                wrapper
                    .tooltip(move |window, cx| {
                        Tooltip::new(reason).face_family(&face).build(window, cx)
                    })
                    .child(button)
                    .into_any_element()
            }
        }
    }

    /// The terminal pane, `width` wide: a header with its name, Stop and Hide over the
    /// selected project's shell. `None` while the pane is hidden or has no shell.
    pub(super) fn terminal_panel(&self, width: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.terminal_open {
            return None;
        }
        let terminal = self
            .terminals
            .get(&self.selected.as_ref()?.project)?
            .clone();
        let p = palette(cx.theme().mode);
        let header = div()
            .h_flex()
            .items_center()
            .justify_between()
            .flex_shrink_0()
            .px_2()
            .py_1()
            .border_b_1()
            .border_color(p.border)
            .child(div().text_color(p.secondary_foreground).child(TERMINAL))
            .child(
                div()
                    .h_flex()
                    .gap_1()
                    .child(
                        Button::new("agents-terminal-stop")
                            .icon(Lucide::Trash)
                            .ghost()
                            .xsmall()
                            .accessibility_label(STOP_TERMINAL)
                            .tooltip(STOP_TERMINAL)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.stop_terminal(window, cx)),
                            ),
                    )
                    .child(
                        Button::new("agents-terminal-hide")
                            .icon(Lucide::X)
                            .ghost()
                            .xsmall()
                            .accessibility_label(HIDE_TERMINAL)
                            .tooltip(tooltip(HIDE_TERMINAL, shortcut(TOGGLE_TERMINAL)))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.hide_terminal_pane(window, cx)
                            })),
                    ),
            );
        Some(
            glass_panel(cx)
                .w(px(width))
                .flex_shrink_0()
                .child(header)
                .child(div().flex_1().min_h_0().child(terminal))
                .into_any_element(),
        )
    }
}
