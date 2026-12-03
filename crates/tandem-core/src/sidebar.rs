//! The Agents view's sidebar: the projects and their conversations.
use crate::chat::TaskSummary;
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::path::Path;

/// One project in the Agents view's sidebar and its conversations, newest first.
#[derive(Clone, Debug, PartialEq)]
pub struct SidebarProject {
    pub root: String,
    pub name: String,
    pub last_activity_ms: i64,
    pub conversations: Vec<TaskSummary>,
}

impl SidebarProject {
    fn new(root: &str) -> Self {
        Self {
            root: root.into(),
            name: Path::new(root)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or(root)
                .into(),
            // Every project has a time of its own or at least one conversation, which replaces this.
            last_activity_ms: i64::MIN,
            conversations: Vec::new(),
        }
    }
}

/// Groups conversations under their projects. Projects are ordered by their latest activity
/// (opened in the editor or a conversation updated), newest first, ties by root; a project
/// listed only through its conversations is included.
pub fn sidebar_groups(
    projects: &[(String, i64)],
    tasks: &[(String, TaskSummary)],
) -> Vec<SidebarProject> {
    let mut groups = BTreeMap::<&str, SidebarProject>::new();
    for (root, at) in projects {
        let group = groups
            .entry(root)
            .or_insert_with(|| SidebarProject::new(root));
        group.last_activity_ms = group.last_activity_ms.max(*at);
    }
    for (root, task) in tasks {
        let group = groups
            .entry(root)
            .or_insert_with(|| SidebarProject::new(root));
        group.last_activity_ms = group.last_activity_ms.max(task.updated_at_ms);
        group.conversations.push(task.clone());
    }
    let mut groups: Vec<_> = groups.into_values().collect();
    for group in &mut groups {
        // A stable sort keeps the given order of conversations updated at the same time.
        group
            .conversations
            .sort_by_key(|task| Reverse(task.updated_at_ms));
    }
    // The map gives the roots in order, so a stable sort breaks a tie by root.
    groups.sort_by_key(|group| Reverse(group.last_activity_ms));
    groups
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::Phase;

    fn task(id: &str, updated_at_ms: i64) -> TaskSummary {
        TaskSummary {
            id: id.into(),
            title: format!("Task {id}"),
            phase: Phase::Discuss,
            updated_at_ms,
            closed: false,
        }
    }

    fn roots(groups: &[SidebarProject]) -> Vec<&str> {
        groups.iter().map(|group| group.root.as_str()).collect()
    }

    #[test]
    fn projects_are_ordered_by_their_latest_activity_newest_first() {
        let projects = [
            ("/code/a".to_string(), 10),
            ("/code/b".to_string(), 30),
            ("/code/c".to_string(), 20),
        ];
        // A conversation updated after the project was opened makes the project newer.
        let tasks = [("/code/a".to_string(), task("t1", 40))];
        let groups = sidebar_groups(&projects, &tasks);
        assert_eq!(roots(&groups), ["/code/a", "/code/b", "/code/c"]);
        assert_eq!(
            groups
                .iter()
                .map(|group| group.last_activity_ms)
                .collect::<Vec<_>>(),
            [40, 30, 20]
        );
        assert_eq!(groups[0].name, "a");
        assert!(groups[1].conversations.is_empty());
    }

    #[test]
    fn an_opened_project_newer_than_its_conversations_keeps_its_own_time() {
        let projects = [("/code/a".to_string(), 50)];
        let tasks = [("/code/a".to_string(), task("t1", 40))];
        let groups = sidebar_groups(&projects, &tasks);
        assert_eq!(groups[0].last_activity_ms, 50);
        assert_eq!(groups[0].conversations, [task("t1", 40)]);
    }

    #[test]
    fn a_project_known_only_from_its_conversations_is_listed() {
        let projects = [("/code/a".to_string(), 10)];
        let tasks = [("/code/b".to_string(), task("t1", 5))];
        let groups = sidebar_groups(&projects, &tasks);
        assert_eq!(
            groups,
            [
                SidebarProject {
                    root: "/code/a".into(),
                    name: "a".into(),
                    last_activity_ms: 10,
                    conversations: Vec::new(),
                },
                SidebarProject {
                    root: "/code/b".into(),
                    name: "b".into(),
                    last_activity_ms: 5,
                    conversations: vec![task("t1", 5)],
                },
            ]
        );
    }

    #[test]
    fn conversations_are_newest_first_and_only_under_their_own_root() {
        let projects = [("/code/a".to_string(), 1), ("/code/b".to_string(), 1)];
        let tasks = [
            ("/code/a".to_string(), task("a1", 10)),
            ("/code/b".to_string(), task("b1", 30)),
            ("/code/a".to_string(), task("a2", 20)),
            ("/code/b".to_string(), task("b2", 5)),
        ];
        let groups = sidebar_groups(&projects, &tasks);
        assert_eq!(roots(&groups), ["/code/b", "/code/a"]);
        assert_eq!(groups[0].conversations, [task("b1", 30), task("b2", 5)]);
        assert_eq!(groups[1].conversations, [task("a2", 20), task("a1", 10)]);
    }

    #[test]
    fn a_tie_in_activity_is_broken_by_root() {
        let projects = [("/code/b".to_string(), 10), ("/code/a".to_string(), 10)];
        let tasks = [("/code/c".to_string(), task("t1", 10))];
        let groups = sidebar_groups(&projects, &tasks);
        assert_eq!(roots(&groups), ["/code/a", "/code/b", "/code/c"]);
    }

    #[test]
    fn the_name_is_the_last_path_component_or_the_root_itself() {
        let projects = [("/code/tandem/".to_string(), 2), ("/".to_string(), 1)];
        let groups = sidebar_groups(&projects, &[]);
        assert_eq!(groups[0].name, "tandem");
        assert_eq!(groups[1].name, "/");
    }

    #[test]
    fn an_empty_input_gives_an_empty_list() {
        assert!(sidebar_groups(&[], &[]).is_empty());
    }
}
