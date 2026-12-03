//! The Agents view: the projects and their conversations in a sidebar, beside the
//! conversation shown in the middle of the window.

use super::{Shell, SidebarSideGlobal, view_switch};
use crate::appearance::{
    PANEL_INSET, compact_button, glass_panel, interface_text, navigation_button, palette,
    panel_metadata, path_button, row_height, ui_fonts,
};
use crate::conversations::{ConversationActivity, ConversationEvent, Conversations, conversations};
use crate::scrolling::VerticalOnly as _;
use crate::workspace::commands::shortcut;
use crate::workspace::tooltip;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::path::{Path, PathBuf};
use tandem_core::chat::TaskSummary;
use tandem_core::sidebar::{SidebarProject, sidebar_groups};
use tandem_core::windows::{SidebarSide, ViewKind};

/// A project lists at most this many of its conversations until its list is expanded.
const COLLAPSED_CONVERSATIONS: usize = 8;

/// The width of the Agents view's sidebar.
const SIDEBAR_WIDTH: f32 = 260.;

/// How far a conversation's row is indented under its project.
const CONVERSATION_INDENT: f32 = 20.;

/// The size of the dot beside a conversation where Claude works or waits.
const DOT_SIZE: f32 = 6.;

/// The hover group of a project's row, whose + shows only under the pointer.
const PROJECT_ROW: &str = "sidebar-project";

/// What the Agents view shows with no conversation selected.
const NO_CONVERSATION: &str = "Open a folder to start a conversation with Claude.";

/// Whether the project folder at `root` is gone. Its conversations still show.
pub(super) fn folder_missing(root: &str) -> bool {
    !Path::new(root).is_dir()
}

/// The dot beside a conversation in the sidebar: what Claude does there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Dot {
    /// A turn runs.
    Running,
    /// A permission card waits for the user.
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

/// Whether the sidebar comes before the conversation in the Agents view's row: on the left.
fn sidebar_first(side: SidebarSide) -> bool {
    side == SidebarSide::Left
}

/// The accessible name of a conversation's row: its title and what Claude does there.
fn row_label(title: &str, activity: ConversationActivity) -> String {
    match dot(activity) {
        Some(Dot::Waiting) => format!("{title}, waiting for you"),
        Some(Dot::Running) => format!("{title}, working"),
        None => title.to_owned(),
    }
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
        if let Some((groups, recent)) = loaded {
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
    /// newest, else a new one.
    fn select_project(&mut self, root: String, window: &mut Window, cx: &mut Context<Self>) {
        match conversations(cx).read(cx).initial_task(Path::new(&root)) {
            Ok(task) => self.show_from_sidebar(root, task, window, cx),
            Err(error) => self.notice(
                format!("Could not open the project's conversation: {error:#}"),
                cx,
            ),
        }
    }

    /// Shows conversation `task` of `project`, unless it shows already: showing it again
    /// would move its transcript to the latest message.
    fn show_from_sidebar(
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

    /// The Agents view: the title bar with the view switch and the selected project's name,
    /// then the sidebar beside the conversation, on the side the settings give. With no
    /// conversation selected, the middle offers to open a folder.
    pub(super) fn agents_view(&self, cx: &mut Context<Self>) -> AnyElement {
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
            .child(div().flex_1().min_w_0());
        // The conversation view centres its own column (`ConversationLayout::Centered`).
        let middle = match self.selected {
            Some(_) => self.conversation.clone().into_any_element(),
            None => self.empty_state(cx),
        };
        let middle = glass_panel(cx).flex_1().child(middle).into_any_element();
        let sidebar = self.sidebar(cx);
        let panels = if sidebar_first(cx.global::<SidebarSideGlobal>().0) {
            [sidebar, middle]
        } else {
            [middle, sidebar]
        };
        div()
            .v_flex()
            .size_full()
            .bg(p.chrome())
            .text_color(p.foreground)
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
                    .children(panels),
            )
            .into_any_element()
    }

    /// The middle of the Agents view with no conversation selected: what to do, the
    /// **Open Folder…** button and the recent projects.
    fn empty_state(&self, cx: &mut Context<Self>) -> AnyElement {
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
        div()
            .id("agents-empty")
            .v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_3()
            .p_4()
            .vertical_only()
            .child(interface_text(1., cx).child(NO_CONVERSATION))
            .child(
                compact_button(Button::new("agents-open-folder"), "Open Folder…", cx)
                    .icon(Lucide::FolderOpen)
                    .primary()
                    .tooltip(tooltip("Open Folder…", shortcut("Open Folder…")))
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
            })
            .into_any_element()
    }

    /// The sidebar: "Projects" and **Open Folder…**, then each project with its
    /// conversations under it, newest first.
    fn sidebar(&self, cx: &mut Context<Self>) -> AnyElement {
        let size = ui_fonts(cx).interface.size;
        let header = div()
            .h_flex()
            .items_center()
            .gap_1()
            .flex_shrink_0()
            .h(px(row_height(32., size)))
            .pl_3()
            .pr_1()
            .child(
                interface_text(0., cx)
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
                    .accessibility_label("Open Folder…")
                    .tooltip(tooltip("Open Folder…", shortcut("Open Folder…")))
                    .on_click(cx.listener(|this, _, window, cx| this.choose_folder(window, cx))),
            );
        let mut rows = Vec::new();
        for (index, project) in self.sidebar.iter().enumerate() {
            rows.push(self.project_row(index, project, cx));
            rows.extend(self.conversation_rows(index, project, cx));
        }
        glass_panel(cx)
            .w(px(SIDEBAR_WIDTH))
            .flex_shrink_0()
            .child(header)
            .child(
                div()
                    .id("agents-sidebar-list")
                    .v_flex()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .vertical_only()
                    .px_1()
                    .pb_1()
                    .gap(px(2.))
                    .children(rows),
            )
            .into_any_element()
    }

    /// A project's row: its folder icon and name, which show its conversation, and a + that
    /// starts a new one while the pointer is on the row. A missing folder says so.
    fn project_row(
        &self,
        index: usize,
        project: &SidebarProject,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let size = ui_fonts(cx).interface.size;
        let missing = folder_missing(&project.root);
        let (icon, label) = if missing {
            (
                Lucide::FolderX,
                format!("{}, folder not found", project.name),
            )
        } else {
            (Lucide::Folder, project.name.clone())
        };
        let root = project.root.clone();
        let open = navigation_button(Button::new(("sidebar-project", index)), false, cx)
            .small()
            .h_auto()
            .min_h(px(row_height(28., size)))
            .py_1()
            .flex_1()
            .min_w_0()
            .accessibility_label(label)
            .tooltip(project.root.clone())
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
                    ),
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
            .accessibility_label("New conversation")
            .tooltip("New conversation")
            .on_click(cx.listener(move |this, _, window, cx| {
                this.new_conversation(root.clone(), window, cx)
            }));
        // Two buttons side by side rather than a button in a button: a click on the
        // toolkit's button also reaches what is under it.
        div()
            .id(("sidebar-project-row", index))
            .group(PROJECT_ROW)
            .h_flex()
            .items_center()
            .gap_1()
            .min_w_0()
            .child(open)
            .child(
                div()
                    .flex_none()
                    .pr_1()
                    .invisible()
                    .group_hover(PROJECT_ROW, |style| style.visible())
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
                .accessibility_label(row_label(&task.title, activity))
                .child(div().min_w_0().truncate().child(task.title.clone()))
                .child(div().flex_1())
                .children(dot(activity).map(|dot| {
                    div()
                        .flex_none()
                        .ml_2()
                        .size(px(DOT_SIZE))
                        .rounded_full()
                        .bg(match dot {
                            Dot::Running => p.accent,
                            Dot::Waiting => p.warning,
                        })
                }))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.show_from_sidebar(root.clone(), id.clone(), window, cx)
                }));
                div()
                    .pl(px(CONVERSATION_INDENT))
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
                    .pl(px(CONVERSATION_INDENT))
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
    /// bar, and the missing path in the middle.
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
                        interface_text(1., cx)
                            .min_w_0()
                            .text_color(p.secondary_foreground)
                            .child(format!("Folder not found: {root}")),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: it brings GPUI's `test` attribute in place of the standard one.
    use super::{Dot, dot, row_label, sidebar_first, visible_conversations};
    use crate::conversations::ConversationActivity;
    use tandem_core::chat::{Phase, TaskSummary};
    use tandem_core::windows::SidebarSide;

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
    fn the_sidebar_comes_first_on_the_left_and_last_on_the_right() {
        assert!(sidebar_first(SidebarSide::Left));
        assert!(!sidebar_first(SidebarSide::Right));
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
