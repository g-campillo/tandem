//! The Agents view's terminal pane: the Shell's shell of each project, the title bar button
//! that shows or hides the pane, the pane's drawing and the drag of its edge.

use super::terminal_pane::{
    TOGGLE_TERMINAL, TOGGLE_TERMINAL_LABEL, dragged_width, pane_width, terminal_unavailable,
};
use super::{Shell, SidebarSideGlobal, TerminalWidthGlobal, agents_view};
use crate::appearance::{glass_panel, palette, ui_fonts};
use crate::confirm::{Confirm, open_confirm};
use crate::failures;
use crate::workspace::commands::shortcut;
use crate::workspace::fonts::FaceStyle as _;
use crate::workspace::{terminal_font, tooltip};
use anyhow::anyhow;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::resizable::HandleEdge;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::*;
use gpui_kit::*;
use std::path::Path;
use std::rc::Rc;
use tandem_core::windows::{TerminalPaneWidth, ViewKind};
use tandem_terminal::{Terminal, TerminalView};

/// The pane's name in its header.
const TERMINAL: &str = "Terminal";
/// The header button that ends the shell.
const STOP_TERMINAL: &str = "Stop terminal";
/// The header button that hides the pane.
const HIDE_TERMINAL: &str = "Hide terminal";

/// The drag of the terminal pane's left edge.
#[derive(Clone)]
pub(super) struct TerminalResize;

impl Render for TerminalResize {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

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
            return self.inform(reason, cx);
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
                self.fail(failures::START_TERMINAL, error, cx);
                None
            }
        }
    }

    /// Stop: ends the selected project's shell and hides the pane. While the shell runs a
    /// command, it asks first.
    fn stop_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self
            .selected
            .as_ref()
            .map(|selected| selected.project.clone())
        else {
            return self.hide_terminal_pane(window, cx);
        };
        let busy = self
            .terminals
            .get(&project)
            .is_some_and(|terminal| terminal.read(cx).is_busy());
        if !busy {
            return self.end_terminal(&project, window, cx);
        }
        let shell = cx.entity().downgrade();
        open_confirm(
            Confirm::stop_terminal(),
            move |window, cx| {
                let _ = shell.update(cx, |shell, cx| shell.end_terminal(&project, window, cx));
            },
            window,
            cx,
        );
    }

    /// Ends the shell of `project`, and hides the pane when it shows that project.
    fn end_terminal(&mut self, project: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.terminals.remove(project);
        if self
            .selected
            .as_ref()
            .is_some_and(|selected| selected.project == project)
        {
            self.hide_terminal_pane(window, cx);
        }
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
            .toggled(self.terminal_open)
            .disabled(unavailable.is_some())
            .accessibility_label(TOGGLE_TERMINAL_LABEL)
            .on_click(cx.listener(|this, _, window, cx| this.toggle_terminal_pane(window, cx)));
        let wrapper = div()
            .id("agents-terminal-button")
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        match unavailable {
            None => wrapper
                .child(button.tooltip(tooltip(TOGGLE_TERMINAL_LABEL, shortcut(TOGGLE_TERMINAL))))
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

    /// Follows a drag of the pane's left edge: the edge moves with the pointer, inside the
    /// pane's limits. Saved when the drag ends (`save_terminal_width`).
    pub(super) fn resize_terminal_pane(
        &mut self,
        event: &DragMoveEvent<TerminalResize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let side = cx.global::<SidebarSideGlobal>().0;
        let sidebar = agents_view::sidebar_width(f32::from(window.rem_size()));
        let wanted = dragged_width(
            f32::from(event.event.position.x),
            f32::from(event.bounds.right()),
            side,
            sidebar,
        );
        let width = pane_width(wanted, f32::from(window.viewport_size().width), sidebar);
        if width != cx.global::<TerminalWidthGlobal>().0.0 {
            cx.set_global(TerminalWidthGlobal(TerminalPaneWidth(width)));
            cx.notify();
        }
    }

    /// Saves the pane's width for every window. A failed save shows the error.
    pub(super) fn save_terminal_width(&mut self, cx: &mut Context<Self>) {
        let width = cx.global::<TerminalWidthGlobal>().0;
        let result = self
            .store
            .lock()
            .map_err(|_| anyhow!("Recovery store unavailable"))
            .and_then(|mut store| store.save_terminal_pane_width(width));
        if let Err(error) = result {
            self.fail(failures::SAVE_TERMINAL_WIDTH, error, cx);
        }
    }

    /// A double click on the pane's edge: back to 480 points, saved.
    fn reset_terminal_width(&mut self, cx: &mut Context<Self>) {
        cx.set_global(TerminalWidthGlobal(TerminalPaneWidth::default()));
        self.save_terminal_width(cx);
        cx.notify();
    }

    /// The terminal pane, `width` wide: a header with its name, Stop and Hide over the
    /// selected project's shell, and the handle on its left edge that resizes it. A double
    /// click on the handle returns the pane to its default width. `None` while the pane is
    /// hidden or has no shell.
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
            div()
                .relative()
                .h_flex()
                .items_stretch()
                .min_h_0()
                .flex_shrink_0()
                .w(px(width))
                .child(
                    glass_panel(cx)
                        .flex_1()
                        .child(header)
                        .child(div().flex_1().min_h_0().child(terminal)),
                )
                .child(
                    resize_handle("agents-terminal-divider", Axis::Horizontal)
                        .inside(HandleEdge::Leading)
                        .with_appearance(Rc::new(|_, _, _| Some(Empty.into_any_element())))
                        .on_drag(TerminalResize, |drag, _, _, cx| cx.new(|_| drag.clone()))
                        .on_double_click(
                            cx.listener(|this, _, _, cx| this.reset_terminal_width(cx)),
                        ),
                )
                .into_any_element(),
        )
    }
}
