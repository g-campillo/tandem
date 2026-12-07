use rusqlite::{Connection, params};
use std::path::Path;
use std::time::Duration;
use tandem_core::windows::{
    ChatWidth, OpenWindow, Selected, SidebarSide, TerminalPaneWidth, ViewKind, WindowKind,
};
use tandem_core::{Store, WorkspaceState, now_ms};

/// Lets `now_ms()` move on so update-time ordering is observable.
fn tick() {
    std::thread::sleep(Duration::from_millis(3));
}

fn connection(directory: &Path) -> Connection {
    Connection::open(directory.join("workspace.sqlite")).unwrap()
}

fn workspace(root: &str, sequence: u64) -> WorkspaceState {
    WorkspaceState {
        root: root.into(),
        tabs: Vec::new(),
        active: None,
        font_size: 14.0,
        sequence,
    }
}

fn windows() -> Vec<OpenWindow> {
    vec![
        OpenWindow {
            kind: WindowKind::Main,
            view: ViewKind::Code,
            selected: Some(Selected {
                project: "/code/a".into(),
                task: "task-1".into(),
            }),
        },
        OpenWindow {
            kind: WindowKind::Project {
                root: "/code/b".into(),
            },
            view: ViewKind::Agents,
            selected: None,
        },
    ]
}

#[test]
fn open_windows_default_to_none_and_survive_a_reopen() {
    let directory = tempfile::tempdir().unwrap();
    {
        let store = Store::open(directory.path()).unwrap();
        assert_eq!(store.open_windows().unwrap(), Vec::new());
    }
    Store::open(directory.path())
        .unwrap()
        .save_open_windows(&windows())
        .unwrap();
    let mut store = Store::open(directory.path()).unwrap();
    assert_eq!(store.open_windows().unwrap(), windows());
    store.save_open_windows(&[]).unwrap();
    assert_eq!(store.open_windows().unwrap(), Vec::new());
}

#[test]
fn the_sidebar_side_defaults_to_left_and_survives_a_reopen() {
    let directory = tempfile::tempdir().unwrap();
    {
        let store = Store::open(directory.path()).unwrap();
        assert_eq!(store.sidebar_side().unwrap(), SidebarSide::Left);
    }
    Store::open(directory.path())
        .unwrap()
        .save_sidebar_side(SidebarSide::Right)
        .unwrap();
    let mut store = Store::open(directory.path()).unwrap();
    assert_eq!(store.sidebar_side().unwrap(), SidebarSide::Right);
    store.save_sidebar_side(SidebarSide::Left).unwrap();
    assert_eq!(store.sidebar_side().unwrap(), SidebarSide::Left);
}

#[test]
fn the_chat_width_defaults_to_medium_and_survives_a_reopen() {
    let directory = tempfile::tempdir().unwrap();
    {
        let store = Store::open(directory.path()).unwrap();
        assert_eq!(store.chat_width().unwrap(), ChatWidth::Medium);
    }
    Store::open(directory.path())
        .unwrap()
        .save_chat_width(ChatWidth::Full)
        .unwrap();
    let mut store = Store::open(directory.path()).unwrap();
    assert_eq!(store.chat_width().unwrap(), ChatWidth::Full);
    store.save_chat_width(ChatWidth::Narrow).unwrap();
    assert_eq!(store.chat_width().unwrap(), ChatWidth::Narrow);
}

#[test]
fn a_damaged_chat_width_is_an_error() {
    let directory = tempfile::tempdir().unwrap();
    let store = Store::open(directory.path()).unwrap();
    connection(directory.path())
        .execute(
            "INSERT INTO settings(key,value) VALUES('chat_width','\"huge\"')",
            [],
        )
        .unwrap();
    assert_eq!(
        store.chat_width().unwrap_err().to_string(),
        "The saved chat width is damaged"
    );
}

#[test]
fn the_terminal_pane_width_defaults_to_480_and_survives_a_reopen() {
    let directory = tempfile::tempdir().unwrap();
    {
        let store = Store::open(directory.path()).unwrap();
        assert_eq!(
            store.terminal_pane_width().unwrap(),
            TerminalPaneWidth(480.)
        );
    }
    Store::open(directory.path())
        .unwrap()
        .save_terminal_pane_width(TerminalPaneWidth(612.))
        .unwrap();
    let store = Store::open(directory.path()).unwrap();
    assert_eq!(
        store.terminal_pane_width().unwrap(),
        TerminalPaneWidth(612.)
    );
}

#[test]
fn a_damaged_terminal_pane_width_is_an_error() {
    let directory = tempfile::tempdir().unwrap();
    let store = Store::open(directory.path()).unwrap();
    connection(directory.path())
        .execute(
            "INSERT INTO settings(key,value) VALUES('terminal_pane_width','\"wide\"')",
            [],
        )
        .unwrap();
    assert_eq!(
        store.terminal_pane_width().unwrap_err().to_string(),
        "The saved terminal width is damaged"
    );
}

#[test]
fn chat_widths_stop_at_640_760_and_1000_and_full_has_no_limit() {
    assert_eq!(
        ChatWidth::ALL.map(ChatWidth::max_width),
        [Some(640.), Some(760.), Some(1000.), None]
    );
    assert_eq!(
        ChatWidth::ALL.map(ChatWidth::label),
        ["Narrow", "Medium", "Wide", "Full"]
    );
    assert_eq!(serde_json::to_string(&ChatWidth::Full).unwrap(), "\"full\"");
    assert_eq!(
        serde_json::from_str::<ChatWidth>("\"wide\"").unwrap(),
        ChatWidth::Wide
    );
}

#[test]
fn damaged_windows_and_sidebar_side_are_errors_and_are_left_in_place() {
    let directory = tempfile::tempdir().unwrap();
    let store = Store::open(directory.path()).unwrap();
    let connection = connection(directory.path());
    connection
        .execute(
            "INSERT INTO settings(key,value) VALUES('open_windows','not json'),('sidebar_side','\"up\"')",
            [],
        )
        .unwrap();
    assert_eq!(
        store.open_windows().unwrap_err().to_string(),
        "The saved windows are damaged"
    );
    assert_eq!(
        store.sidebar_side().unwrap_err().to_string(),
        "The saved sidebar side is damaged"
    );
    let value: String = connection
        .query_row(
            "SELECT value FROM settings WHERE key='open_windows'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(value, "not json");
}

#[test]
fn a_saved_project_window_reads_with_its_view_and_a_main_window_with_the_defaults() {
    let project: OpenWindow =
        serde_json::from_str(r#"{"kind":"project","root":"/a","view":"code"}"#).unwrap();
    assert_eq!(
        project,
        OpenWindow {
            kind: WindowKind::Project { root: "/a".into() },
            view: ViewKind::Code,
            selected: None,
        }
    );
    let main: OpenWindow = serde_json::from_str(r#"{"kind":"main"}"#).unwrap();
    assert_eq!(
        main,
        OpenWindow {
            kind: WindowKind::Main,
            view: ViewKind::Agents,
            selected: None,
        }
    );
    let selected: OpenWindow = serde_json::from_str(
        r#"{"kind":"main","view":"agents","selected":{"project":"/a","task":"t1"}}"#,
    )
    .unwrap();
    assert_eq!(
        selected.selected,
        Some(Selected {
            project: "/a".into(),
            task: "t1".into(),
        })
    );
}

#[test]
fn project_activity_takes_the_newer_of_a_workspace_row_and_a_task_update() {
    let directory = tempfile::tempdir().unwrap();
    let mut store = Store::open(directory.path()).unwrap();
    let before = now_ms();
    store.checkpoint(&workspace("/code/a", 1), &[]).unwrap();
    store.create_chat_task("/code/a").unwrap();
    let after = now_ms();
    // Both columns hold milliseconds, so they compare with each other and with `now_ms`.
    let activity = store.project_activity().unwrap();
    assert_eq!(activity.len(), 1);
    assert!((before..=after).contains(&activity[0].1));

    store.checkpoint(&workspace("/code/b", 2), &[]).unwrap();
    store.checkpoint(&workspace("/code/d", 3), &[]).unwrap();
    store.create_chat_task("/code/b").unwrap();
    store.create_chat_task("/code/c").unwrap();
    let connection = connection(directory.path());
    let set_opened = |root: &str, at: i64| {
        connection
            .execute(
                "UPDATE workspace SET opened=?2 WHERE root=?1",
                params![root, at],
            )
            .unwrap();
    };
    set_opened("/code/a", 100);
    set_opened("/code/b", 300);
    set_opened("/code/d", 50);
    let set_updated = |root: &str, at: i64| {
        connection
            .execute(
                "UPDATE chat_task SET updated=?2 WHERE root=?1",
                params![root, at],
            )
            .unwrap();
    };
    set_updated("/code/a", 200);
    set_updated("/code/b", 150);
    set_updated("/code/c", 50);
    assert_eq!(
        store.project_activity().unwrap(),
        [
            ("/code/b".to_string(), 300),
            ("/code/a".to_string(), 200),
            ("/code/c".to_string(), 50),
            ("/code/d".to_string(), 50),
        ]
    );
}

#[test]
fn all_chat_tasks_lists_every_projects_tasks_newest_first() {
    let directory = tempfile::tempdir().unwrap();
    let mut store = Store::open(directory.path()).unwrap();
    assert!(store.all_chat_tasks().unwrap().is_empty());
    let first = store.create_chat_task("/code/a").unwrap();
    tick();
    let second = store.create_chat_task("/code/b").unwrap();
    tick();
    let third = store.create_chat_task("/code/a").unwrap();
    let all = store.all_chat_tasks().unwrap();
    assert_eq!(
        all.iter()
            .map(|(root, task)| (root.as_str(), task.id.as_str()))
            .collect::<Vec<_>>(),
        [
            ("/code/a", third.id.as_str()),
            ("/code/b", second.id.as_str()),
            ("/code/a", first.id.as_str()),
        ]
    );
    for root in ["/code/a", "/code/b"] {
        let listed: Vec<_> = all
            .iter()
            .filter(|(task_root, _)| task_root == root)
            .map(|(_, task)| task.clone())
            .collect();
        assert_eq!(listed, store.chat_tasks(root).unwrap());
    }
}

#[test]
fn the_conversation_index_exists_and_the_schema_version_is_still_6() {
    let directory = tempfile::tempdir().unwrap();
    let _store = Store::open(directory.path()).unwrap();
    let connection = connection(directory.path());
    let index: String = connection
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type='index' AND name='chat_task_root_updated'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(index.contains("chat_task(root, updated)"), "{index}");
    let version: i64 = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(version, 6);
}
