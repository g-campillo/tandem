//! The window's chrome around the panes: the title bar with its command center, the
//! activity bar on the window's edge beside the file tree and the status bar.
use super::chrome_logic::{
    Activity, FileIcon, Shown, activity_selected, count_text, problems_label, shown_counts, tooltip,
};
use super::commands::shortcut;
use super::fonts::FaceStyle as _;
use super::pane_logic::ACTIVITY_BAR;
use super::*;
use crate::appearance::{
    RADIUS_CONTROL, RADIUS_SMALL, command_center_size, palette, row_height, selected_text,
};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants};
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use tandem_core::layout::{Pane, PaneSide};
use tandem_core::windows::ViewKind;

impl Workspace {
    /// The title bar: the traffic lights' space and the Agents | Code switch, the command
    /// center in the middle and, on the right, the takeover notice and the switches for the
    /// explorer, the panel below the editor and the chat.
    pub(super) fn title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx.theme().mode);
        let face = self.look.fonts.interface.clone();
        let (height, text) = command_center_size(face.size);
        let name = self
            .project
            .as_ref()
            .and_then(|project| project.root.file_name())
            .map_or_else(
                || "Tandem".to_owned(),
                |name| name.to_string_lossy().into_owned(),
            );
        let hint = format!(
            "{}  ·  {}",
            tooltip("Search files", shortcut("Quick Open…")),
            tooltip("Commands", shortcut("Command Palette…"))
        );
        // The toolkit paints a custom button's fill at rest at a fifth of its colour, and its
        // border on hover and press in that colour. So the colour is the border's, and the
        // fill at rest is the button's own.
        let center = Button::new("command-center")
            .custom(
                ButtonCustomVariant::new(cx)
                    .color(p.border)
                    .hover(p.surface)
                    .active(p.hover())
                    .foreground(p.secondary_foreground),
            )
            .h(px(height))
            .w(px(420.))
            // In a narrow window it narrows, so the title bar's sides keep their room.
            .flex_shrink_1()
            .min_w_0()
            .px_2()
            .rounded(px(RADIUS_CONTROL))
            .border_1()
            .border_color(p.border)
            .bg(p.surface.alpha(0.6))
            .child(Icon::new(IconName::Search).xsmall())
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .face_sized(&face, text)
                    .child(name.clone()),
            )
            .accessibility_label(format!(
                "Search files in {name}. Type a greater-than sign for commands."
            ))
            .tooltip(hint)
            .on_click(cx.listener(|this, _, window, cx| this.open_center("", window, cx)));
        // A press here must not start a window drag.
        let center = div()
            .id("command-center-slot")
            .flex()
            .min_w_0()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(center);
        let (files_icon, chat_icon) = match self.panes.layout.side(Pane::Files) {
            PaneSide::Left => (IconName::PanelLeft, IconName::PanelRight),
            PaneSide::Right => (IconName::PanelRight, IconName::PanelLeft),
        };
        // Beside the toolkit's selected fill, the icon's colour says whether the switch is on.
        let switch_icon =
            |icon: IconName, on: bool| Icon::new(icon).text_color(selected_text(on, &p).0);
        let (explorer, panel, chat) = (
            self.commands.explorer_visible,
            self.bottom.is_some(),
            self.chat.visible,
        );
        let switches = div()
            .h_flex()
            .items_center()
            .gap_1()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                Button::new("title-toggle-explorer")
                    .icon(switch_icon(files_icon, explorer))
                    .ghost()
                    .xsmall()
                    .selected(explorer)
                    .toggled(explorer)
                    .accessibility_label("Toggle file explorer")
                    .tooltip(tooltip(
                        "Toggle file explorer",
                        shortcut("Toggle File Explorer"),
                    ))
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_explorer(window, cx))),
            )
            .child(
                Button::new("title-toggle-panel")
                    .icon(switch_icon(IconName::PanelBottom, panel))
                    .ghost()
                    .xsmall()
                    .selected(panel)
                    .toggled(panel)
                    .accessibility_label("Toggle panel")
                    .tooltip(tooltip("Toggle panel", shortcut("Toggle Panel")))
                    .on_click(
                        cx.listener(|this, _, window, cx| this.toggle_bottom_panel(window, cx)),
                    ),
            )
            .child(
                Button::new("title-toggle-chat")
                    .icon(switch_icon(chat_icon, chat))
                    .ghost()
                    .xsmall()
                    .selected(chat)
                    .toggled(chat)
                    .accessibility_label("Toggle chat")
                    .tooltip(tooltip("Toggle chat", shortcut("Toggle Chat")))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.chat.visible = !this.chat.visible;
                        cx.notify();
                    })),
            );
        TitleBar::new()
            .bg(Hsla::transparent_black())
            .border_color(Hsla::transparent_black())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_flex()
                    .items_center()
                    .child(crate::shell::view_switch(ViewKind::Code)),
            )
            .child(center)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_flex()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .pr_2()
                    .when(self.takeover_running(), |d| {
                        d.child(
                            div()
                                .id("mode")
                                .role(Role::Label)
                                .aria_label(
                                    "Claude is editing files. The editor is read-only; Command-period stops Claude.",
                                )
                                .face_sized(&face, text)
                                .text_color(p.warning)
                                .child("Claude is editing files · ⌘. stops"),
                        )
                    })
                    .child(switches),
            )
    }

    /// What the window shows, as far as the activity bar cares.
    fn shown(&self, cx: &App) -> Shown {
        Shown {
            explorer: self.commands.explorer_visible,
            searching: self.sidebar == Sidebar::Search,
            chat: self.chat.visible,
            bottom: self.bottom,
            settings: routing::settings_window(cx).is_some(),
        }
    }

    /// Runs the activity bar's button for `activity`. Explorer and Search hide the pane when
    /// it already shows their view; Chat, Problems, Terminal and Settings toggle.
    fn activity_click(&mut self, activity: Activity, window: &mut Window, cx: &mut Context<Self>) {
        match activity {
            Activity::Explorer => {
                if activity_selected(Activity::Explorer, self.shown(cx)) {
                    self.toggle_explorer(window, cx);
                } else {
                    self.set_sidebar(Sidebar::Files, window, cx);
                }
            }
            Activity::Search => {
                if activity_selected(Activity::Search, self.shown(cx)) {
                    self.toggle_explorer(window, cx);
                } else {
                    self.set_sidebar(Sidebar::Search, window, cx);
                }
            }
            Activity::Chat => {
                self.chat.visible = !self.chat.visible;
                cx.notify();
            }
            Activity::Problems => {
                self.bottom = next_bottom(self.bottom, BottomTab::Problems);
                cx.notify();
            }
            Activity::Terminal => self.toggle_terminal(window, cx),
            Activity::Settings => self.open_settings(cx),
        }
    }

    /// The activity bar: Explorer, Search, Chat, Problems and Terminal at the top and
    /// Settings at the bottom, each drawn as active while what it opens is on screen.
    pub(super) fn activity_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx.theme().mode);
        let shown = self.shown(cx);
        let mut button = |activity: Activity| {
            let (id, icon) = match activity {
                Activity::Explorer => ("activity-explorer", Icon::new(Lucide::Files)),
                Activity::Search => ("activity-search", Icon::new(IconName::Search)),
                Activity::Chat => ("activity-chat", Icon::new(Lucide::MessageSquare)),
                Activity::Problems => ("activity-problems", Icon::new(IconName::TriangleAlert)),
                Activity::Terminal => ("activity-terminal", Icon::new(IconName::SquareTerminal)),
                Activity::Settings => ("activity-settings", Icon::new(IconName::Settings)),
            };
            let selected = activity_selected(activity, shown);
            Button::new(id)
                // Beside the toolkit's selected fill, the icon's colour says what is shown.
                .icon(icon.size_5().text_color(selected_text(selected, &p).0))
                .ghost()
                .selected(selected)
                .toggled(selected)
                .accessibility_label(activity.label())
                .tooltip(tooltip(activity.label(), shortcut(activity.command())))
                .on_click(
                    cx.listener(move |this, _, window, cx| {
                        this.activity_click(activity, window, cx)
                    }),
                )
        };
        div()
            .id("activity-bar")
            .v_flex()
            .items_center()
            .w(px(ACTIVITY_BAR))
            .flex_shrink_0()
            .min_h_0()
            .py_1()
            .gap_1()
            .children(Activity::TOP.map(&mut button))
            .child(div().flex_1())
            .child(button(Activity::Settings))
            .into_any_element()
    }

    /// The status bar: the open file's errors and warnings, then the git branch.
    pub(super) fn status_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx.theme().mode);
        let face = self.look.fonts.interface.clone();
        let small = face.size - 1.;
        let active_path = self
            .active
            .and_then(|i| self.tabs.get(i))
            .map(|tab| tab.document.path.as_str());
        let tools = self.language_manager().is_some();
        // Counts left by a tool that no longer runs for the file are not shown.
        let counts = shown_counts(self.dev.checked.as_ref(), active_path).filter(|_| tools);
        let problems = self.project.is_some().then(|| {
            Button::new("status-problems")
                .ghost()
                .xsmall()
                .h(px(row_height(20., face.size)))
                .px_1()
                .rounded(px(RADIUS_SMALL))
                .accessibility_label(problems_label(counts, tools))
                .tooltip(tooltip("Problems", shortcut("Show Problems")))
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap_1()
                        .face_sized(&face, small)
                        .child(Icon::new(IconName::CircleX).xsmall())
                        .child(count_text(counts.map(|c| c.errors)))
                        .child(Icon::new(IconName::TriangleAlert).xsmall())
                        .child(count_text(counts.map(|c| c.warnings))),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.bottom = Some(BottomTab::Problems);
                    cx.notify();
                }))
        });
        let branch = self.branch.as_ref().map(|name| {
            div()
                .id("status-branch")
                .role(Role::Label)
                .aria_label(format!("Git branch {name}"))
                .h_flex()
                .items_center()
                .gap_1()
                .flex_none()
                .child(Icon::new(Lucide::GitBranch).xsmall())
                .child(name.clone())
        });
        div()
            .id("status-bar")
            .h_flex()
            .items_center()
            .h(px(row_height(24., face.size)))
            .flex_shrink_0()
            .min_w_0()
            .px_2()
            .gap_2()
            .border_t_1()
            .border_color(p.border)
            .face_sized(&face, small)
            .text_color(p.secondary_foreground)
            .children(problems)
            .children(branch)
            .into_any_element()
    }
}

/// The Lucide icon drawn for a file of kind `icon` in the file tree.
pub(super) fn file_icon_image(icon: FileIcon) -> Lucide {
    match icon {
        FileIcon::Code => Lucide::FileCode,
        FileIcon::Data => Lucide::FileBraces,
        FileIcon::Config => Lucide::FileCog,
        FileIcon::Text => Lucide::FileText,
        FileIcon::Script => Lucide::FileTerminal,
        FileIcon::Lock => Lucide::FileLock,
        FileIcon::Image => Lucide::FileImage,
        FileIcon::Plain => Lucide::File,
    }
}
