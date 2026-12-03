//! The windows open at quit and the side of the Agents view's sidebar. Both are app-wide
//! preferences, saved in `settings` under `open_windows` and `sidebar_side`.
use crate::Store;
use anyhow::{Context, Result};
use rusqlite::OptionalExtension;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// The view a window shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewKind {
    /// Projects and their conversations in a sidebar, the conversation in the centre.
    #[default]
    Agents,
    /// The editor.
    Code,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WindowKind {
    /// The window that shows any project without a window of its own.
    Main,
    /// The window of one project.
    Project { root: String },
}

/// A window open at quit, restored at the next launch.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenWindow {
    #[serde(flatten)]
    pub kind: WindowKind,
    #[serde(default)]
    pub view: ViewKind,
    /// The project and conversation shown.
    #[serde(default)]
    pub selected: Option<Selected>,
}

/// A conversation (a chat task) and its project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Selected {
    pub project: String,
    pub task: String,
}

/// The side of the Agents view the sidebar sits on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SidebarSide {
    #[default]
    Left,
    Right,
}

impl Store {
    /// The windows saved at the last quit, or none when none were saved.
    pub fn open_windows(&self) -> Result<Vec<OpenWindow>> {
        setting(self, "open_windows", "The saved windows are damaged")
    }

    pub fn save_open_windows(&mut self, windows: &[OpenWindow]) -> Result<()> {
        save_setting(self, "open_windows", windows)
    }

    /// The saved sidebar side, or Left when none was saved.
    pub fn sidebar_side(&self) -> Result<SidebarSide> {
        setting(self, "sidebar_side", "The saved sidebar side is damaged")
    }

    pub fn save_sidebar_side(&mut self, side: SidebarSide) -> Result<()> {
        save_setting(self, "sidebar_side", &side)
    }
}

/// The JSON value saved under `key`, or the default when none was saved.
fn setting<T: DeserializeOwned + Default>(
    store: &Store,
    key: &str,
    damaged: &'static str,
) -> Result<T> {
    let value: Option<String> = store
        .connection
        .query_row("SELECT value FROM settings WHERE key=?1", [key], |r| {
            r.get(0)
        })
        .optional()?;
    value
        .map(|value| serde_json::from_str(&value).context(damaged))
        .transpose()
        .map(Option::unwrap_or_default)
}

fn save_setting<T: Serialize + ?Sized>(store: &mut Store, key: &str, value: &T) -> Result<()> {
    store.connection.execute(
        "INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        [key, &serde_json::to_string(value)?],
    )?;
    Ok(())
}
