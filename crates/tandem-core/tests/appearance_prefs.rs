use rusqlite::Connection;
use tandem_core::appearance::{AppearancePrefs, AreaFont, DefaultFont, FontPrefs, SYSTEM_FONT};
use tandem_core::{Store, WorkspaceState};

fn write_setting(directory: &std::path::Path, value: &str) {
    let connection = Connection::open(directory.join("workspace.sqlite")).unwrap();
    connection
        .execute(
            "INSERT INTO settings(key,value) VALUES('appearance',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            [value],
        )
        .unwrap();
}

#[test]
fn a_new_profile_has_the_default_appearance() {
    let directory = tempfile::tempdir().unwrap();
    let store = Store::open(directory.path()).unwrap();
    assert_eq!(
        store.appearance_prefs().unwrap(),
        AppearancePrefs::default()
    );
}

#[test]
fn the_appearance_survives_reopening_the_store() {
    let directory = tempfile::tempdir().unwrap();
    let mut prefs = AppearancePrefs {
        opacity: 70,
        blur: 20,
        ..AppearancePrefs::default()
    };
    prefs.fonts.text = DefaultFont {
        family: "Helvetica Neue".into(),
        size: 14.,
        ligatures: false,
    };
    prefs.fonts.code.family = "Menlo".into();
    prefs.fonts.editor = AreaFont {
        family: Some("FiraCode Nerd Font".into()),
        size: Some(16.),
        ligatures: Some(false),
    };
    prefs.fonts.terminal.size = Some(12.);
    prefs.fonts.chat_code.ligatures = Some(true);
    prefs.fonts.explorer.family = Some(SYSTEM_FONT.into());
    {
        let mut store = Store::open(directory.path()).unwrap();
        store.save_appearance_prefs(&prefs).unwrap();
        assert_eq!(store.appearance_prefs().unwrap(), prefs);
    }
    let store = Store::open(directory.path()).unwrap();
    assert_eq!(store.appearance_prefs().unwrap(), prefs);
}

#[test]
fn saving_and_loading_keep_values_inside_their_limits() {
    let directory = tempfile::tempdir().unwrap();
    let mut store = Store::open(directory.path()).unwrap();
    let mut prefs = AppearancePrefs {
        opacity: 1,
        blur: 255,
        ..AppearancePrefs::default()
    };
    prefs.fonts.editor.size = Some(400.);
    prefs.fonts.code.size = 1.;
    store.save_appearance_prefs(&prefs).unwrap();
    let loaded = store.appearance_prefs().unwrap();
    assert_eq!((loaded.opacity, loaded.blur), (30, 100));
    assert_eq!(loaded.fonts.editor.size, Some(30.));
    assert_eq!(loaded.fonts.code.size, 10.);
    drop(store);

    // A row written by hand, or by a later version, is brought inside the limits too.
    write_setting(
        directory.path(),
        r#"{"opacity":0,"blur":7,"fonts":{"code":{"size":3},"terminal":{"family":" "}}}"#,
    );
    let loaded = Store::open(directory.path())
        .unwrap()
        .appearance_prefs()
        .unwrap();
    assert_eq!((loaded.opacity, loaded.blur), (30, 7));
    assert_eq!(loaded.fonts.code.size, 10.);
    assert_eq!(loaded.fonts.code.family, "FiraCode Nerd Font");
    assert_eq!(loaded.fonts.terminal, AreaFont::default());
}

#[test]
fn a_row_saved_by_an_earlier_build_is_read_and_saved_again_in_the_current_format() {
    let directory = tempfile::tempdir().unwrap();
    drop(Store::open(directory.path()).unwrap());
    write_setting(
        directory.path(),
        r#"{"opacity":75,"blur":40,"fonts":{"editor":{"family":"FiraCode Nerd Font","size":13.0,"ligatures":true},"terminal":{"family":"FiraCode Nerd Font Mono","size":13.0,"ligatures":true},"chat":{"family":"FiraCode Nerd Font","code_family":"FiraCode Nerd Font","size":13.0,"code_ligatures":true},"explorer":{"family":"FiraCode Nerd Font","size":13.0}}}"#,
    );
    let mut store = Store::open(directory.path()).unwrap();
    let loaded = store.appearance_prefs().unwrap();
    let mut expected = AppearancePrefs {
        opacity: 75,
        blur: 40,
        fonts: FontPrefs::default(),
    };
    expected.fonts.chat.family = Some("FiraCode Nerd Font".into());
    expected.fonts.explorer.family = Some("FiraCode Nerd Font".into());
    assert_eq!(loaded, expected);

    store.save_appearance_prefs(&loaded).unwrap();
    let row: String = Connection::open(directory.path().join("workspace.sqlite"))
        .unwrap()
        .query_row(
            "SELECT value FROM settings WHERE key='appearance'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let row: serde_json::Value = serde_json::from_str(&row).unwrap();
    assert_eq!(row["fonts"]["code"]["family"], "FiraCode Nerd Font");
    assert_eq!(row["fonts"]["editor"], serde_json::json!({}));
    assert_eq!(store.appearance_prefs().unwrap(), expected);
}

#[test]
fn a_damaged_row_is_an_error_and_other_settings_are_untouched() {
    let directory = tempfile::tempdir().unwrap();
    {
        let mut store = Store::open(directory.path()).unwrap();
        let layout = tandem_core::layout::PaneLayout {
            swapped: true,
            ..Default::default()
        };
        store.save_pane_layout(&layout).unwrap();
    }
    write_setting(directory.path(), "{not json");
    let mut store = Store::open(directory.path()).unwrap();
    let error = store.appearance_prefs().unwrap_err();
    assert!(format!("{error:#}").contains("The saved appearance settings are damaged"));
    assert!(store.pane_layout().unwrap().swapped);
    // Saving replaces the damaged row.
    store
        .save_appearance_prefs(&AppearancePrefs::default())
        .unwrap();
    assert_eq!(
        store.appearance_prefs().unwrap(),
        AppearancePrefs::default()
    );
}

#[test]
fn workspace_rows_load_with_and_without_a_font_size() {
    let old: WorkspaceState = serde_json::from_str(
        r#"{"root":"/p","tabs":["a.rs"],"active":"a.rs","font_size":18.0,"sequence":3}"#,
    )
    .unwrap();
    assert_eq!(old.font_size, 18.);
    let without: WorkspaceState =
        serde_json::from_str(r#"{"root":"/p","tabs":[],"active":null}"#).unwrap();
    assert_eq!(without.font_size, 14.);
}
