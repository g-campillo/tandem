//! The windows open at quit, the side of the Agents view's sidebar, and the widths of its
//! conversation and its terminal pane. All are app-wide preferences, saved in `settings`
//! under `open_windows`, `sidebar_side`, `chat_width` and `terminal_pane_width`.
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

/// How wide the Agents view's conversation is: a column in the middle of the window, or
/// the whole middle at Full.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatWidth {
    Narrow,
    #[default]
    Medium,
    Wide,
    Full,
}

impl ChatWidth {
    /// The choices, narrowest first, as Settings lists them.
    pub const ALL: [ChatWidth; 4] = [
        ChatWidth::Narrow,
        ChatWidth::Medium,
        ChatWidth::Wide,
        ChatWidth::Full,
    ];

    /// The name Settings shows: "Narrow", "Medium", "Wide" or "Full".
    pub fn label(self) -> &'static str {
        match self {
            ChatWidth::Narrow => "Narrow",
            ChatWidth::Medium => "Medium",
            ChatWidth::Wide => "Wide",
            ChatWidth::Full => "Full",
        }
    }

    /// The widest the conversation's column gets, in points: 640, 760 and 1000; `None` at
    /// Full, where the column fills the middle of the window.
    pub fn max_width(self) -> Option<f32> {
        match self {
            ChatWidth::Narrow => Some(640.),
            ChatWidth::Medium => Some(760.),
            ChatWidth::Wide => Some(1000.),
            ChatWidth::Full => None,
        }
    }
}

/// How wide the Agents view's terminal pane is, in points, in every window. The Agents
/// view keeps it inside its limits for the window it draws in.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TerminalPaneWidth(pub f32);

impl TerminalPaneWidth {
    /// The width before the user drags the pane's edge.
    pub const DEFAULT: f32 = 480.;
}

impl Default for TerminalPaneWidth {
    fn default() -> Self {
        Self(Self::DEFAULT)
    }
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

    /// The saved chat width, or Medium when none was saved.
    pub fn chat_width(&self) -> Result<ChatWidth> {
        setting(self, "chat_width", "The saved chat width is damaged")
    }

    /// Saves the chat width for every window.
    pub fn save_chat_width(&mut self, width: ChatWidth) -> Result<()> {
        save_setting(self, "chat_width", &width)
    }

    /// The saved terminal pane width, or 480 when none was saved.
    pub fn terminal_pane_width(&self) -> Result<TerminalPaneWidth> {
        setting(
            self,
            "terminal_pane_width",
            "The saved terminal width is damaged",
        )
    }

    /// Saves the terminal pane width for every window.
    pub fn save_terminal_pane_width(&mut self, width: TerminalPaneWidth) -> Result<()> {
        save_setting(self, "terminal_pane_width", &width)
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
