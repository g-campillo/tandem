//! The editor settings (one set for every project, kept in the store) and Settings →
//! Editor, which also points to the folder of the user's own snippets.
use super::*;
use crate::workspace::settings::{action_field, settings_page, switch_field};
use gpui_kit::assets::IconName;
use gpui_kit::component::setting::{SettingGroup, SettingItem, SettingPage};

const WORD_WRAP_NOTE: &str =
    "Off: long lines scroll sideways. ⌥Z turns it on or off from the editor.";
const FORMAT_ON_SAVE_NOTE: &str =
    "⌘S formats the file with its language server first. Save All does not format.";
const SNIPPETS_NOTE: &str = "VS Code's format: one file per language id, such as rust.json, or all.json for every language.";

/// Counts the saved changes to the editor settings. Each Workspace observes it and reads
/// the settings from the store again, so a change made in one project holds in all of them.
pub(crate) struct EditorPrefsVersion(pub u64);

impl Global for EditorPrefsVersion {}

impl Workspace {
    /// The editor settings, read from the store the first time they are needed; damaged
    /// or unreadable settings give the defaults.
    pub(in crate::workspace) fn editor_prefs(&self) -> EditorPrefs {
        *self.ide.prefs.get_or_init(|| {
            self.store
                .lock()
                .unwrap()
                .editor_prefs()
                .unwrap_or_default()
        })
    }

    /// Forgets the editor settings read so far, so their next use reads them from the
    /// store again: a Workspace changed them.
    pub(in crate::workspace) fn forget_editor_prefs(&mut self) {
        self.ide.prefs = OnceCell::new();
    }

    /// Changes the editor settings with `change` and saves them, then tells every
    /// Workspace to read them again. The change applies to the settings the store holds
    /// now, so a change made in another Workspace is not lost. It holds for this session
    /// even when it could not be saved, which the status bar then says.
    fn change_editor_prefs(
        &mut self,
        change: impl FnOnce(&mut EditorPrefs),
        cx: &mut Context<Self>,
    ) {
        let stored = self
            .store
            .lock()
            .ok()
            .and_then(|store| store.editor_prefs().ok());
        let mut prefs = stored.unwrap_or_else(|| self.editor_prefs());
        change(&mut prefs);
        self.ide.prefs = OnceCell::from(prefs);
        let saved = self
            .store
            .lock()
            .map_err(|_| anyhow!("Recovery store unavailable"))
            .and_then(|mut store| store.save_editor_prefs(&prefs));
        match saved {
            // Only saved settings can be read again, so a failure keeps them in this
            // Workspace alone.
            Ok(()) => {
                let version = cx
                    .try_global::<EditorPrefsVersion>()
                    .map_or(0, |version| version.0);
                cx.set_global(EditorPrefsVersion(version.wrapping_add(1)));
            }
            Err(error) => self.message(
                format!("Could not save the editor settings: {error:#}"),
                true,
                cx,
            ),
        }
        cx.notify();
    }

    /// Wraps long lines in every open code editor, or stops wrapping them, and saves the
    /// choice for the editors opened later.
    pub(in crate::workspace) fn set_word_wrap(
        &mut self,
        wrap: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_editor_prefs(|prefs| prefs.word_wrap = wrap, cx);
        for tab in &self.tabs {
            tab.editor
                .update(cx, |editor, cx| editor.set_soft_wrap(wrap, window, cx));
        }
    }

    /// Shows the folder of the user's snippets in Finder, creating it first.
    fn reveal_snippets_folder(&mut self, cx: &mut Context<Self>) {
        let folder = self.store.lock().unwrap().directory.join("snippets");
        if let Err(error) = std::fs::create_dir_all(&folder) {
            self.message(
                format!("Could not create the snippets folder: {error}"),
                true,
                cx,
            );
            return;
        }
        if let Err(error) = std::process::Command::new("/usr/bin/open")
            .arg(folder)
            .spawn()
        {
            self.message(format!("Could not open location: {error}"), true, cx);
        }
    }

    /// Settings → Editor: wrapping long lines, Format on save, the hints at the end of the
    /// lines, and where the user's snippets go.
    pub(in crate::workspace) fn editor_page(&self, cx: &mut Context<Self>) -> SettingPage {
        let prefs = self.editor_prefs();
        let weak = cx.entity().downgrade();
        let switch = |title: &'static str, checked: bool, set: fn(&mut EditorPrefs, bool)| {
            let weak = weak.clone();
            SettingItem::new(
                title,
                switch_field(title, checked, move |on, _, cx| {
                    let _ = weak.update(cx, |view, cx| {
                        view.change_editor_prefs(|prefs| set(prefs, on), cx)
                    });
                }),
            )
        };
        let wrap_weak = weak.clone();
        let editing = SettingGroup::new().title("Editing").items([
            SettingItem::new(
                "Wrap long lines",
                switch_field("Wrap long lines", prefs.word_wrap, move |on, window, cx| {
                    let _ = wrap_weak.update(cx, |view, cx| view.set_word_wrap(on, window, cx));
                }),
            )
            .description(WORD_WRAP_NOTE)
            .keywords(["word wrap", "soft wrap"]),
            switch("Format on save", prefs.format_on_save, |prefs, on| {
                prefs.format_on_save = on
            })
            .description(FORMAT_ON_SAVE_NOTE)
            .keywords(["formatter", "format", "save"]),
        ]);
        let hints = SettingGroup::new()
            .title("Hints at the end of lines")
            .items([
                switch("Type hints", prefs.type_hints, |prefs, on| {
                    prefs.type_hints = on
                })
                .description("The types the language server works out, such as total: f64.")
                .keywords(["inlay hints", "types"]),
                switch("Parameter names", prefs.parameter_hints, |prefs, on| {
                    prefs.parameter_hints = on
                })
                .description("The names of the parameters the line's arguments go to.")
                .keywords(["inlay hints", "parameter hints", "arguments"]),
            ]);
        let snippets = SettingGroup::new().title("Snippets").item(
            SettingItem::new(
                "Your snippets",
                action_field(
                    "Reveal Snippets Folder",
                    Some(IconName::FolderOpen),
                    &weak,
                    |view, _, cx| view.reveal_snippets_folder(cx),
                ),
            )
            .description(SNIPPETS_NOTE)
            .keywords(["snippets", "templates", "completion"]),
        );
        settings_page("Editor", IconName::SquareCode).groups([editing, hints, snippets])
    }
}
