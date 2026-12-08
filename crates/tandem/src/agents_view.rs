//! The Agents view: the projects and their conversations in a sidebar, beside the
//! conversation shown in the middle of the window.

use super::agents_terminal::TerminalResize;
use super::terminal_pane::{Panel, pane_width, panel_order};
use super::{Shell, SidebarSideGlobal, TerminalWidthGlobal, view_switch};
use crate::appearance::{
    PANEL_INSET, TextRole, compact_button, glass_panel, interface_text, navigation_button, palette,
    panel_metadata, path_button, row_height, ui_fonts,
};
use crate::conversations::{ConversationActivity, ConversationEvent, Conversations, conversations};
use crate::failures;
use crate::routing;
use crate::scrolling::vertical_scroll;
use crate::workspace::commands::shortcut;
use crate::workspace::fonts::FaceStyle as _;
use crate::workspace::tooltip;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use tandem_core::chat::TaskSummary;
use tandem_core::sidebar::{SidebarProject, sidebar_groups};
use tandem_core::windows::{ViewKind, WindowKind};

/// A project lists at most this many of its conversations until its list is expanded.
const COLLAPSED_CONVERSATIONS: usize = 8;

/// The width of the Agents view's sidebar in rems, so it grows with the interface size:
/// 260 pixels at the default 16 pixel rem.
const SIDEBAR_REMS: f32 = 16.25;

/// How far a conversation's row is indented under its project, in rems: 20 pixels at the
/// default 16 pixel rem.
const INDENT_REMS: f32 = 1.25;

/// The size of the dot beside a conversation that waits for the user.
const DOT_SIZE: f32 = 6.;

/// The size of the slot after a conversation's title that holds its spinner or its dot,
/// so both sit in the same place and every title ends at the same point.
const INDICATOR_SLOT: f32 = 14.;

/// What the Agents view shows with no conversation selected.
const NO_CONVERSATION: &str = "Open a folder to start a conversation with Claude.";

/// The tooltip of the mark of a project that has a window of its own.
const OWN_WINDOW: &str = "Opened in its own window";

/// The tooltip of the button that opens a project in a window of its own.
const OPEN_IN_NEW_WINDOW: &str = "Open in new window";

/// The sidebar's width in pixels for a window whose rem is `rem` pixels.
pub(super) fn sidebar_width(rem: f32) -> f32 {
    SIDEBAR_REMS * rem
}

/// The accessible name of the + that starts a new conversation in project `name`.
fn new_conversation_label(name: &str) -> String {
    format!("New conversation in {name}")
}

/// The accessible name of the button that opens project `name` in a window of its own.
fn open_in_window_label(name: &str) -> String {
    format!("Open {name} in a new window")
}

/// Pure: the tooltip of Open folder…, which in a project's own window opens the folder in
/// the main window.
fn open_folder_tip(main: bool) -> &'static str {
    if main {
        "Open folder…"
    } else {
        "Open a folder in the main window…"
    }
}

/// What Tandem says about a project whose folder is gone, with where it looked.
pub(super) fn missing_folder_text(root: &str) -> String {
    format!("Can’t find {root}. It may have been moved or deleted.")
}

/// What a conversation needs before it can start.
pub(super) fn prerequisites() -> String {
    format!(
        "Needs Node.js {} or later and a Claude subscription sign-in.",
        tandem_claude::MIN_NODE.0
    )
}

/// Whether the project folder at `root` is gone. Its conversations still show.
pub(super) fn folder_missing(root: &str) -> bool {
    !Path::new(root).is_dir()
}

/// What shows beside a conversation in the sidebar: a spinner while Claude works there, a
/// dot while it waits for the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Dot {
    /// Claude works: a spinner.
    Running,
    /// A permission card or Claude's questions wait for the user: a dot in the warning colour.
    Waiting,
}

/// The dot of a conversation with `activity`; none while it is idle. Waiting wins, because
/// it needs the user.
fn dot(activity: ConversationActivity) -> Option<Dot> {
    if activity.waiting {
        Some(Dot::Waiting)
    } else if activity.running {
        Some(Dot::Running)
    } else {
        None
    }
}

/// The accessible name of a conversation's row: its title and what Claude does there.
fn row_label(title: &str, activity: ConversationActivity) -> String {
    match dot(activity) {
        Some(Dot::Waiting) => format!("{title}, waiting for you"),
        Some(Dot::Running) => format!("{title}, working"),
        None => title.to_owned(),
    }
}

/// The project the main window shows once `root` goes to a window of its own: the next one
/// in the sidebar, else the one before it. It is never `root` or a project in `elsewhere`.
pub(super) fn next_project(
    sidebar: &[SidebarProject],
    root: &str,
    elsewhere: &HashSet<String>,
) -> Option<String> {
    let at = sidebar
        .iter()
        .position(|project| project.root == root)
        .unwrap_or(0);
    let free =
        |project: &&SidebarProject| project.root != root && !elsewhere.contains(&project.root);
    sidebar[at..]
        .iter()
        .find(free)
        .or_else(|| sidebar[..at].iter().rev().find(free))
        .map(|project| project.root.clone())
}

/// The conversations a project lists, newest first, and how many it hides. Collapsed, a
/// project lists its newest `COLLAPSED_CONVERSATIONS`, then each older one that `always`
/// holds for, in its place; expanded, it lists them all.
fn visible_conversations<'a>(
    conversations: &'a [TaskSummary],
    expanded: bool,
    always: &dyn Fn(&str) -> bool,
) -> (Vec<&'a TaskSummary>, usize) {
    let shown: Vec<&TaskSummary> = conversations
        .iter()
        .enumerate()
        .filter(|(index, task)| expanded || *index < COLLAPSED_CONVERSATIONS || always(&task.id))
        .map(|(_, task)| task)
        .collect();
    let hidden = conversations.len() - shown.len();
    (shown, hidden)
}

impl Shell {
    /// Reads the projects and their conversations again for the sidebar, and the recent
    /// projects for the empty state. After a failure the sidebar keeps what it lists.
    pub(super) fn load_sidebar(&mut self, cx: &mut Context<Self>) {
        let loaded = self.store.lock().ok().and_then(|store| {
            let groups = sidebar_groups(
                &store.project_activity().ok()?,
                &store.all_chat_tasks().ok()?,
            );
            Some((groups, store.recent().unwrap_or_default()))
        });
        if let Some((mut groups, recent)) = loaded {
            // A project window lists only its project.
            if let WindowKind::Project { root } = &self.kind {
                groups.retain(|group| &group.root == root);
            }
            self.sidebar = groups;
            self.recent = recent;
            cx.notify();
        }
    }

    /// Follows the registry: a new task, title or phase reloads the sidebar, and a
    /// conversation whose dot changes is drawn again.
    pub(super) fn on_conversation_event(
        &mut self,
        _: Entity<Conversations>,
        event: &ConversationEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            ConversationEvent::TasksChanged { .. } => self.load_sidebar(cx),
            ConversationEvent::Changed { task, .. } => {
                let shown = dot(conversations(cx).read(cx).activity(task));
                if self.dots.insert(task.clone(), shown).unwrap_or_default() != shown {
                    cx.notify();
                }
            }
            ConversationEvent::FilesChanged { .. } => {}
        }
    }

    /// Shows the conversation that the project `root` opens on: its selected one, else its
    /// newest, else a new one. A project with a window of its own comes to the front there.
    pub(super) fn select_project(
        &mut self,
        root: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.shows(&root, cx) {
            routing::show_elsewhere(root, None, cx);
            return;
        }
        match conversations(cx).read(cx).initial_task(Path::new(&root)) {
            Ok(task) => self.show_from_sidebar(root, task, window, cx),
            Err(error) => self.fail(failures::OPEN_CONVERSATIONS, error, cx),
        }
    }

    /// Shows conversation `task` of `project`, unless it shows already: showing it again
    /// would move its transcript to the latest message.
    pub(super) fn show_from_sidebar(
        &mut self,
        project: String,
        task: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shown = self
            .selected
            .as_ref()
            .is_some_and(|selected| selected.project == project && selected.task == task);
        if !shown {
            self.select(project, task, window, cx);
        }
    }

    /// The Agents view: the title bar with the view switch, the selected project's name and
    /// the terminal button, then the sidebar beside the conversation, on the side the
    /// settings give, and the terminal pane right after the conversation while it shows.
    /// With no conversation selected, the middle offers to open a folder.
    pub(super) fn agents_view(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx.theme().mode);
        let project = self
            .selected
            .as_ref()
            .map(|selected| super::project_name(&selected.project));
        let title_bar = TitleBar::new()
            .bg(Hsla::transparent_black())
            .border_color(Hsla::transparent_black())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_flex()
                    .items_center()
                    .child(view_switch(ViewKind::Agents)),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(p.secondary_foreground)
                    .children(project),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_flex()
                    .items_center()
                    .justify_end()
                    .pr_2()
                    .child(self.terminal_button(cx)),
            );
        // The conversation view centres its own column (`ConversationLayout::Centered`).
        let middle = match self.selected {
            Some(_) => self.conversation.clone().into_any_element(),
            None => self.empty_state(cx),
        };
        let middle = glass_panel(cx).flex_1().child(middle).into_any_element();
        let sidebar = self.sidebar(cx);
        let width = pane_width(
            cx.global::<TerminalWidthGlobal>().0.0,
            f32::from(window.viewport_size().width),
            sidebar_width(f32::from(window.rem_size())),
        );
        let mut terminal = self.terminal_panel(width, cx);
        let order = panel_order(cx.global::<SidebarSideGlobal>().0, terminal.is_some());
        let (mut sidebar, mut middle) = (Some(sidebar), Some(middle));
        let panels: Vec<AnyElement> = order
            .into_iter()
            .filter_map(|panel| match panel {
                Panel::Sidebar => sidebar.take(),
                Panel::Middle => middle.take(),
                Panel::Terminal => terminal.take(),
            })
            .collect();
        div()
            .v_flex()
            .size_full()
            .bg(p.chrome())
            .text_color(p.foreground)
            .on_drop(cx.listener(|this, _: &TerminalResize, _, cx| this.save_terminal_width(cx)))
            .child(title_bar)
            .child(
                div()
                    .h_flex()
                    .items_stretch()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .gap(px(PANEL_INSET))
                    .px(px(PANEL_INSET))
                    .pb(px(PANEL_INSET))
                    .on_drag_move(cx.listener(Self::resize_terminal_pane))
                    .children(panels),
            )
            .into_any_element()
    }

    /// The middle of the Agents view with no conversation selected: what to do and what a
    /// conversation needs, the **Open folder…** button and the recent projects.
    fn empty_state(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx.theme().mode);
        let recent = self
            .recent
            .iter()
            .take(8)
            .enumerate()
            .map(|(index, root)| {
                let path = PathBuf::from(root);
                navigation_button(
                    path_button(Button::new(("agents-recent", index)), root.clone(), cx),
                    false,
                    cx,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_folder(path.clone(), window, cx)
                }))
            })
            .collect::<Vec<_>>();
        // The scroll area stacks its rows from the top, so the content sits in a box at least
        // as tall as the area, which centres it while it fits.
        let content = div()
            .v_flex()
            .w_full()
            .min_h(relative(1.0))
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .gap_3()
            .child(
                div()
                    .v_flex()
                    .items_center()
                    .gap_1()
                    .child(interface_text(TextRole::Emphasis, cx).child(NO_CONVERSATION))
                    .child(
                        interface_text(TextRole::Small, cx)
                            .text_color(p.secondary_foreground)
                            .child(prerequisites()),
                    ),
            )
            .child(
                compact_button(Button::new("agents-open-folder"), "Open folder…", cx)
                    .icon(Lucide::FolderOpen)
                    .primary()
                    .tooltip(tooltip(
                        open_folder_tip(self.kind == WindowKind::Main),
                        shortcut("Open Folder…"),
                    ))
                    .on_click(cx.listener(|this, _, window, cx| this.choose_folder(window, cx))),
            )
            .when(!recent.is_empty(), |d| {
                d.child(
                    div()
                        .v_flex()
                        .w(px(360.))
                        .max_w_full()
                        .min_w_0()
                        .gap_1()
                        .child(panel_metadata("Recent projects", cx))
                        .children(recent),
                )
            });
        vertical_scroll("agents-empty")
            .aria_label("Getting started")
            .v_flex()
            .size_full()
            .p_4()
            .child(content)
            .into_any_element()
    }

    /// The sidebar: "Projects" and **Open folder…**, then each project with its
    /// conversations under it, newest first.
    fn sidebar(&self, cx: &mut Context<Self>) -> AnyElement {
        let size = ui_fonts(cx).interface.size;
        let open_tip = open_folder_tip(self.kind == WindowKind::Main);
        let header = div()
            .h_flex()
            .items_center()
            .gap_1()
            .flex_shrink_0()
            .h(px(row_height(32., size)))
            .pl_3()
            .pr_1()
            .child(
                interface_text(TextRole::Body, cx)
                    .flex_1()
                    .min_w_0()
                    .font_semibold()
                    .child("Projects"),
            )
            .child(
                Button::new("sidebar-open-folder")
                    .icon(Lucide::FolderPlus)
                    .ghost()
                    .xsmall()
                    .accessibility_label(open_tip)
                    .tooltip(tooltip(open_tip, shortcut("Open Folder…")))
                    .on_click(cx.listener(|this, _, window, cx| this.choose_folder(window, cx))),
            );
        // Only the main window marks the projects that have a window of their own.
        let own_windows = match self.kind {
            WindowKind::Main => routing::own_window_projects(&routing::window_kinds(cx)),
            WindowKind::Project { .. } => HashSet::new(),
        };
        let mut rows = Vec::new();
        for (index, project) in self.sidebar.iter().enumerate() {
            let own_window = own_windows.contains(&project.root);
            rows.push(self.project_row(index, project, own_window, cx));
            rows.extend(self.conversation_rows(index, project, cx));
        }
        glass_panel(cx)
            .w(rems(SIDEBAR_REMS))
            .flex_shrink_0()
            .child(header)
            .child(
                vertical_scroll("agents-sidebar-list")
                    .aria_label("Projects and conversations")
                    .v_flex()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .px_1()
                    .pb_1()
                    .gap(px(2.))
                    .children(rows),
            )
            .into_any_element()
    }

    /// A project's row: its folder icon and name, which show its conversation, and a + that
    /// starts a new one. A missing folder says so. In the main window the row also opens the
    /// project in a new window, and a project with a window of its own (`own_window`) is
    /// marked. The row's buttons always show, in a muted colour until the pointer is on them.
    fn project_row(
        &self,
        index: usize,
        project: &SidebarProject,
        own_window: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx.theme().mode);
        let face = ui_fonts(cx).interface.clone();
        let size = face.size;
        let missing = folder_missing(&project.root);
        let path_tooltip = if missing {
            missing_folder_text(&project.root)
        } else {
            project.root.clone()
        };
        let (icon, label) = if missing {
            (
                Lucide::FolderX,
                format!("{}, folder not found", project.name),
            )
        } else {
            (Lucide::Folder, project.name.clone())
        };
        let label = if own_window {
            format!("{label}, open in its own window")
        } else {
            label
        };
        let own_window_mark = own_window.then(|| {
            div()
                .id(("sidebar-own-window", index))
                .flex_none()
                .tooltip(move |window, cx| {
                    Tooltip::new(OWN_WINDOW)
                        .face_family(&face)
                        .build(window, cx)
                })
                .child(Icon::new(Lucide::AppWindow).small())
        });
        let root = project.root.clone();
        let open = navigation_button(Button::new(("sidebar-project", index)), false, cx)
            .small()
            .h_auto()
            .min_h(px(row_height(28., size)))
            .py_1()
            .flex_1()
            .min_w_0()
            .accessibility_label(label)
            .tooltip(path_tooltip)
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .child(Icon::new(icon).small())
                    .child(
                        div()
                            .v_flex()
                            .min_w_0()
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_semibold()
                                    .child(project.name.clone()),
                            )
                            .when(missing, |d| d.child(panel_metadata("Folder not found", cx))),
                    )
                    .children(own_window_mark),
            )
            // The toolkit centres a button's content, so the rest of the row goes after it.
            .child(div().flex_1())
            .on_click(cx.listener(move |this, _, window, cx| {
                this.select_project(root.clone(), window, cx)
            }));
        let root = project.root.clone();
        let add = Button::new(("sidebar-new-conversation", index))
            .icon(Lucide::Plus)
            .ghost()
            .xsmall()
            .text_color(p.secondary_foreground)
            .accessibility_label(new_conversation_label(&project.name))
            .tooltip("New conversation")
            .on_click(cx.listener(move |this, _, window, cx| {
                this.new_conversation(root.clone(), window, cx)
            }));
        let open_in_new_window = (self.kind == WindowKind::Main).then(|| {
            let root = project.root.clone();
            Button::new(("sidebar-open-in-new-window", index))
                .icon(Lucide::SquareArrowOutUpRight)
                .ghost()
                .xsmall()
                .text_color(p.secondary_foreground)
                .accessibility_label(open_in_window_label(&project.name))
                .tooltip(OPEN_IN_NEW_WINDOW)
                .on_click(move |_, _, cx| routing::open_project_window(root.clone(), None, cx))
        });
        // Buttons side by side rather than a button in a button: a click on the toolkit's
        // button also reaches what is under it.
        div()
            .id(("sidebar-project-row", index))
            .h_flex()
            .items_center()
            .gap_1()
            .min_w_0()
            .child(open)
            .child(
                div()
                    .flex_none()
                    .h_flex()
                    .items_center()
                    .pr_1()
                    .children(open_in_new_window)
                    .child(add),
            )
            .into_any_element()
    }

    /// The rows of a project's conversations, indented under it: the newest eight, the
    /// selected one and any where Claude works or waits, then "Show all (<n>)"; or every
    /// one, then "Show fewer", once expanded.
    fn conversation_rows(
        &self,
        index: usize,
        project: &SidebarProject,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let p = palette(cx.theme().mode);
        let height = row_height(28., ui_fonts(cx).interface.size);
        let registry = conversations(cx);
        let selected = self
            .selected
            .as_ref()
            .filter(|selected| selected.project == project.root)
            .map(|selected| selected.task.as_str());
        let always =
            |id: &str| selected == Some(id) || dot(registry.read(cx).activity(id)).is_some();
        let expanded = self.expanded.contains(&project.root);
        let (shown, hidden) = visible_conversations(&project.conversations, expanded, &always);
        let mut rows: Vec<AnyElement> = shown
            .into_iter()
            .map(|task| {
                let activity = registry.read(cx).activity(&task.id);
                let label = row_label(&task.title, activity);
                let (root, id) = (project.root.clone(), task.id.clone());
                let button = navigation_button(
                    Button::new(SharedString::from(format!("sidebar-task:{}", task.id))),
                    selected == Some(task.id.as_str()),
                    cx,
                )
                .small()
                .h(px(height))
                .w_full()
                .min_w_0()
                .accessibility_label(label.clone())
                // The tooltip shows the whole title, which the row may truncate.
                .tooltip(label)
                .child(div().min_w_0().truncate().child(task.title.clone()))
                .child(div().flex_1())
                .child(
                    div()
                        .flex_none()
                        .ml_2()
                        .size(px(INDICATOR_SLOT))
                        .flex()
                        .items_center()
                        .justify_center()
                        .children(dot(activity).map(|dot| {
                            match dot {
                                Dot::Running => Spinner::new()
                                    .icon(Icon::new(Lucide::LoaderCircle))
                                    .color(p.accent)
                                    .xsmall()
                                    .ease(linear)
                                    .into_any_element(),
                                Dot::Waiting => div()
                                    .size(px(DOT_SIZE))
                                    .rounded_full()
                                    .bg(p.warning)
                                    .into_any_element(),
                            }
                        })),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.show_from_sidebar(root.clone(), id.clone(), window, cx)
                }));
                div()
                    .pl(rems(INDENT_REMS))
                    .min_w_0()
                    .child(button)
                    .into_any_element()
            })
            .collect();
        let toggle = if hidden > 0 {
            Some(format!("Show all ({})", project.conversations.len()))
        } else if expanded && project.conversations.len() > COLLAPSED_CONVERSATIONS {
            Some("Show fewer".to_owned())
        } else {
            None
        };
        if let Some(label) = toggle {
            let root = project.root.clone();
            rows.push(
                div()
                    .pl(rems(INDENT_REMS))
                    .min_w_0()
                    .child(
                        Button::new(("sidebar-show-all", index))
                            .ghost()
                            .small()
                            .h(px(height))
                            .w_full()
                            .min_w_0()
                            .accessibility_label(label.clone())
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(p.secondary_foreground)
                                    .child(label),
                            )
                            .child(div().flex_1())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !this.expanded.remove(&root) {
                                    this.expanded.insert(root.clone());
                                }
                                cx.notify();
                            })),
                    )
                    .into_any_element(),
            );
        }
        rows
    }

    /// The Code view of a project whose folder is gone: the view switch in a plain title
    /// bar, and in the middle where Tandem looked, over **Open folder…**.
    pub(super) fn missing_folder_view(&self, root: &str, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx.theme().mode);
        div()
            .v_flex()
            .size_full()
            .bg(p.chrome())
            .text_color(p.foreground)
            .child(
                TitleBar::new().child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_flex()
                        .items_center()
                        .child(view_switch(ViewKind::Code)),
                ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .h_flex()
                    .items_center()
                    .justify_center()
                    .p_4()
                    .child(
                        div()
                            .v_flex()
                            .gap_3()
                            .items_center()
                            .min_w_0()
                            .child(
                                interface_text(TextRole::Emphasis, cx)
                                    .min_w_0()
                                    .max_w(rems(30.))
                                    .text_center()
                                    .text_color(p.secondary_foreground)
                                    .child(missing_folder_text(root)),
                            )
                            .child(
                                compact_button(
                                    Button::new("missing-open-folder"),
                                    "Open folder…",
                                    cx,
                                )
                                .icon(Lucide::FolderOpen)
                                .primary()
                                .on_click(
                                    cx.listener(|this, _, window, cx| {
                                        this.choose_folder(window, cx)
                                    }),
                                ),
                            ),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: it brings GPUI's `test` attribute in place of the standard one.
    use super::{
        Dot, dot, missing_folder_text, new_conversation_label, next_project, open_folder_tip,
        open_in_window_label, prerequisites, row_label, sidebar_width, visible_conversations,
    };
    use crate::conversations::ConversationActivity;
    use std::collections::HashSet;
    use tandem_core::chat::{Phase, TaskSummary};
    use tandem_core::sidebar::SidebarProject;

    fn projects(roots: &[&str]) -> Vec<SidebarProject> {
        roots
            .iter()
            .map(|root| SidebarProject {
                root: (*root).to_owned(),
                name: (*root).to_owned(),
                last_activity_ms: 0,
                conversations: Vec::new(),
            })
            .collect()
    }

    #[test]
    fn the_next_project_follows_the_one_that_leaves() {
        let sidebar = projects(&["/a", "/b", "/c"]);
        let none = HashSet::new();
        assert_eq!(next_project(&sidebar, "/a", &none), Some("/b".to_owned()));
        assert_eq!(next_project(&sidebar, "/b", &none), Some("/c".to_owned()));
    }

    #[test]
    fn the_last_project_leaving_gives_the_one_before_it() {
        let sidebar = projects(&["/a", "/b", "/c"]);
        assert_eq!(
            next_project(&sidebar, "/c", &HashSet::new()),
            Some("/b".to_owned())
        );
    }

    #[test]
    fn projects_with_a_window_of_their_own_are_skipped() {
        let sidebar = projects(&["/a", "/b", "/c", "/d"]);
        let elsewhere = HashSet::from(["/c".to_owned(), "/d".to_owned()]);
        assert_eq!(
            next_project(&sidebar, "/b", &elsewhere),
            Some("/a".to_owned())
        );
        let elsewhere = HashSet::from(["/a".to_owned(), "/c".to_owned(), "/d".to_owned()]);
        assert_eq!(next_project(&sidebar, "/b", &elsewhere), None);
    }

    #[test]
    fn a_project_that_the_sidebar_does_not_list_gives_the_first_free_one() {
        let sidebar = projects(&["/a", "/b"]);
        let elsewhere = HashSet::from(["/a".to_owned()]);
        assert_eq!(
            next_project(&sidebar, "/z", &elsewhere),
            Some("/b".to_owned())
        );
        assert_eq!(next_project(&[], "/z", &HashSet::new()), None);
    }

    const IDLE: ConversationActivity = ConversationActivity {
        running: false,
        waiting: false,
    };
    const WORKING: ConversationActivity = ConversationActivity {
        running: true,
        waiting: false,
    };
    const WAITING: ConversationActivity = ConversationActivity {
        running: false,
        waiting: true,
    };
    const BOTH: ConversationActivity = ConversationActivity {
        running: true,
        waiting: true,
    };

    #[test]
    fn a_row_says_what_claude_does_in_its_conversation() {
        assert_eq!(row_label("Fix the build", IDLE), "Fix the build");
        assert_eq!(
            row_label("Fix the build", WORKING),
            "Fix the build, working"
        );
        assert_eq!(
            row_label("Fix the build", WAITING),
            "Fix the build, waiting for you"
        );
        assert_eq!(
            row_label("Fix the build", BOTH),
            "Fix the build, waiting for you"
        );
    }

    #[test]
    fn a_missing_folder_says_where_tandem_looked() {
        assert_eq!(
            missing_folder_text("/Users/a/gone"),
            "Can’t find /Users/a/gone. It may have been moved or deleted."
        );
    }

    #[test]
    fn the_project_actions_name_their_project() {
        assert_eq!(
            new_conversation_label("tandem"),
            "New conversation in tandem"
        );
        assert_eq!(
            open_in_window_label("tandem"),
            "Open tandem in a new window"
        );
    }

    #[test]
    fn open_folder_tip_says_where_the_folder_opens() {
        assert_eq!(open_folder_tip(true), "Open folder…");
        assert_eq!(open_folder_tip(false), "Open a folder in the main window…");
    }

    #[test]
    fn the_empty_state_names_the_node_version_a_conversation_needs() {
        assert!(
            prerequisites().contains("Node.js 20"),
            "{}",
            prerequisites()
        );
    }

    #[test]
    fn the_sidebar_grows_with_the_interface_size() {
        assert_eq!(sidebar_width(16.), 260.);
        assert_eq!(sidebar_width(20.), 325.);
    }

    #[test]
    fn the_dot_shows_a_running_or_waiting_conversation_and_waiting_wins() {
        assert_eq!(dot(IDLE), None);
        assert_eq!(dot(WORKING), Some(Dot::Running));
        assert_eq!(dot(WAITING), Some(Dot::Waiting));
        assert_eq!(dot(BOTH), Some(Dot::Waiting));
    }

    /// `count` conversations, newest first: `t0` is the newest.
    fn conversations(count: usize) -> Vec<TaskSummary> {
        (0..count)
            .map(|index| TaskSummary {
                id: format!("t{index}"),
                title: format!("Task {index}"),
                phase: Phase::Discuss,
                updated_at_ms: (count - index) as i64,
                closed: false,
            })
            .collect()
    }

    fn ids(shown: &[&TaskSummary]) -> Vec<String> {
        shown.iter().map(|task| task.id.clone()).collect()
    }

    fn none(_: &str) -> bool {
        false
    }

    #[test]
    fn eight_conversations_or_fewer_all_show() {
        for count in [0, 1, 8] {
            let all = conversations(count);
            let (shown, hidden) = visible_conversations(&all, false, &none);
            assert_eq!(ids(&shown), ids(&all.iter().collect::<Vec<_>>()));
            assert_eq!(hidden, 0, "{count} conversations");
        }
    }

    #[test]
    fn a_collapsed_project_shows_its_newest_eight_and_hides_the_rest() {
        let all = conversations(12);
        let (shown, hidden) = visible_conversations(&all, false, &none);
        assert_eq!(
            ids(&shown),
            ["t0", "t1", "t2", "t3", "t4", "t5", "t6", "t7"]
        );
        assert_eq!(hidden, 4);
    }

    #[test]
    fn an_expanded_project_shows_every_conversation() {
        let all = conversations(12);
        let (shown, hidden) = visible_conversations(&all, true, &none);
        assert_eq!(shown.len(), 12);
        assert_eq!(hidden, 0);
    }

    #[test]
    fn an_older_selected_or_running_conversation_shows_after_the_newest_eight() {
        let all = conversations(12);
        let selected = |id: &str| id == "t11";
        let (shown, hidden) = visible_conversations(&all, false, &selected);
        assert_eq!(
            ids(&shown),
            ["t0", "t1", "t2", "t3", "t4", "t5", "t6", "t7", "t11"]
        );
        assert_eq!(hidden, 3);
        let running = |id: &str| id == "t10";
        let (shown, hidden) = visible_conversations(&all, false, &running);
        assert_eq!(shown.last().map(|task| task.id.as_str()), Some("t10"));
        assert_eq!(shown.len(), 9);
        assert_eq!(hidden, 3);
    }
}
