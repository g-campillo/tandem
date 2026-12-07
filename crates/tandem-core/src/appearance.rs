//! How Tandem looks: the window's opacity and blur, and its fonts. One preference for
//! every project, saved in `settings` under `appearance`.
//!
//! The fonts are two defaults, one for text and one for code, and an area for each part of
//! the window. An area follows the default of its kind unless the user set its own family,
//! size or ligatures. Earlier builds saved one font per pane; `AppearancePrefs::from_saved`
//! turns such a value into this form, and saving writes this form. An earlier build that
//! reads it ignores the fields it does not know and shows its own default fonts.
use crate::Store;
use anyhow::{Context, Result};
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};

/// The family name GPUI resolves to the system's interface font.
pub const SYSTEM_FONT: &str = ".SystemUIFont";
/// The monospace family used when a saved code font is not installed.
pub const MONO_FALLBACK: &str = "Menlo";
pub const DEFAULT_CODE_FONT: &str = "FiraCode Nerd Font";
/// The size of both default fonts, in pixels.
pub const DEFAULT_FONT_SIZE: f32 = 13.;
/// The lowest and highest window opacity, in percent.
pub const OPACITY: (u8, u8) = (30, 100);
/// The highest blur strength; the lowest is 0, which is no blur.
pub const BLUR_MAX: u8 = 100;
/// The window server's blur radius at blur strength `BLUR_MAX`.
pub const BLUR_RADIUS_MAX: i32 = 64;
/// The smallest and largest size of any font, in pixels.
pub const FONT_SIZE: (f32, f32) = (10., 30.);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearancePrefs {
    /// Window opacity in percent, `OPACITY.0..=OPACITY.1`. It fades the window's backgrounds;
    /// text stays opaque.
    pub opacity: u8,
    /// Blur strength of what is behind the window, `0..=BLUR_MAX`.
    pub blur: u8,
    pub fonts: FontPrefs,
}

impl Default for AppearancePrefs {
    fn default() -> Self {
        Self {
            opacity: 100,
            blur: 50,
            fonts: FontPrefs::default(),
        }
    }
}

/// Every font Tandem draws with: the text and code defaults, and each area's own values.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FontPrefs {
    /// The font the text areas follow.
    pub text: DefaultFont,
    /// The font the code areas follow.
    pub code: DefaultFont,
    pub interface: AreaFont,
    pub editor: AreaFont,
    pub terminal: AreaFont,
    pub chat: AreaFont,
    pub chat_code: AreaFont,
    pub explorer: AreaFont,
}

impl Default for FontPrefs {
    fn default() -> Self {
        Self {
            text: DefaultFont::text(),
            code: DefaultFont::code(),
            interface: AreaFont::default(),
            editor: AreaFont::default(),
            terminal: AreaFont::default(),
            chat: AreaFont::default(),
            chat_code: AreaFont::default(),
            explorer: AreaFont::default(),
        }
    }
}

/// A default font: the family, size and ligatures every area of its kind follows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DefaultFont {
    /// A missing family is read as blank, which `FontPrefs::normalized` makes the default's own.
    #[serde(default)]
    pub family: String,
    #[serde(default = "default_font_size")]
    pub size: f32,
    #[serde(default = "default_ligatures")]
    pub ligatures: bool,
}

fn default_font_size() -> f32 {
    DEFAULT_FONT_SIZE
}

fn default_ligatures() -> bool {
    true
}

impl DefaultFont {
    /// The text default: the system font at 13 px, ligatures on.
    pub fn text() -> Self {
        Self {
            family: SYSTEM_FONT.into(),
            size: DEFAULT_FONT_SIZE,
            ligatures: true,
        }
    }

    /// The code default: FiraCode Nerd Font at 13 px, ligatures on.
    pub fn code() -> Self {
        Self {
            family: DEFAULT_CODE_FONT.into(),
            size: DEFAULT_FONT_SIZE,
            ligatures: true,
        }
    }

    /// The same font with its family trimmed and its size inside `FONT_SIZE`; a blank
    /// family or a size that is not a number takes `default`'s.
    fn normalized(&self, default: &DefaultFont) -> Self {
        Self {
            family: family(&self.family, &default.family),
            size: font_size(self.size, default.size),
            ligatures: self.ligatures,
        }
    }
}

/// An area's own font values. Each one that is `None` follows the area's default.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AreaFont {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ligatures: Option<bool>,
}

impl AreaFont {
    /// Whether the area follows its default in everything.
    pub fn follows(&self) -> bool {
        *self == Self::default()
    }

    /// The same values with the family trimmed and the size inside `FONT_SIZE`. A blank
    /// family and a size that is not a number follow the default.
    fn normalized(&self) -> Self {
        Self {
            family: self
                .family
                .as_deref()
                .map(str::trim)
                .filter(|family| !family.is_empty())
                .map(str::to_owned),
            size: self
                .size
                .filter(|size| size.is_finite())
                .map(|size| font_size(size, DEFAULT_FONT_SIZE)),
            ligatures: self.ligatures,
        }
    }
}

/// A part of the window with a font of its own. Every text Tandem draws is in one of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FontArea {
    /// Buttons, menus, panels, dialogs, the title and status bars, and Settings.
    Interface,
    Editor,
    Terminal,
    /// Messages and cards in the chat.
    Chat,
    /// Code blocks, inline code, commands and tool output in the chat.
    ChatCode,
    /// The file tree, the outline and the file search.
    Explorer,
}

impl FontArea {
    pub const ALL: [FontArea; 6] = [
        FontArea::Interface,
        FontArea::Editor,
        FontArea::Terminal,
        FontArea::Chat,
        FontArea::ChatCode,
        FontArea::Explorer,
    ];

    /// Whether the area shows code, and so follows the code default rather than the text one.
    pub fn code(self) -> bool {
        matches!(
            self,
            FontArea::Editor | FontArea::Terminal | FontArea::ChatCode
        )
    }

    /// The area as Settings' notes name it: "the editor".
    pub fn name(self) -> &'static str {
        match self {
            FontArea::Interface => "the interface",
            FontArea::Editor => "the editor",
            FontArea::Terminal => "the terminal",
            FontArea::Chat => "chat text",
            FontArea::ChatCode => "chat code",
            FontArea::Explorer => "the file explorer",
        }
    }

    /// The area as Settings titles it: "Editor".
    pub fn title(self) -> &'static str {
        match self {
            FontArea::Interface => "Interface",
            FontArea::Editor => "Editor",
            FontArea::Terminal => "Terminal",
            FontArea::Chat => "Chat",
            FontArea::ChatCode => "Chat code",
            FontArea::Explorer => "File explorer",
        }
    }
}

impl FontPrefs {
    /// The own values of `area`.
    pub fn area(&self, area: FontArea) -> &AreaFont {
        match area {
            FontArea::Interface => &self.interface,
            FontArea::Editor => &self.editor,
            FontArea::Terminal => &self.terminal,
            FontArea::Chat => &self.chat,
            FontArea::ChatCode => &self.chat_code,
            FontArea::Explorer => &self.explorer,
        }
    }

    pub fn area_mut(&mut self, area: FontArea) -> &mut AreaFont {
        match area {
            FontArea::Interface => &mut self.interface,
            FontArea::Editor => &mut self.editor,
            FontArea::Terminal => &mut self.terminal,
            FontArea::Chat => &mut self.chat,
            FontArea::ChatCode => &mut self.chat_code,
            FontArea::Explorer => &mut self.explorer,
        }
    }

    /// The default `area` follows: the code default for code areas, else the text default.
    pub fn default_for(&self, area: FontArea) -> &DefaultFont {
        if area.code() { &self.code } else { &self.text }
    }

    /// The code default when `code`, else the text default.
    pub fn default_mut(&mut self, code: bool) -> &mut DefaultFont {
        if code { &mut self.code } else { &mut self.text }
    }

    /// The family, size and ligatures `area` is set to: its own values, and its default's
    /// for the rest. The family is the saved one, which may not be installed.
    pub fn effective(&self, area: FontArea) -> DefaultFont {
        let own = self.area(area);
        let default = self.default_for(area);
        DefaultFont {
            family: own.family.clone().unwrap_or_else(|| default.family.clone()),
            size: own.size.unwrap_or(default.size),
            ligatures: own.ligatures.unwrap_or(default.ligatures),
        }
    }

    /// The same fonts with every value inside its limits.
    pub fn normalized(&self) -> Self {
        let mut fonts = Self {
            text: self.text.normalized(&DefaultFont::text()),
            code: self.code.normalized(&DefaultFont::code()),
            ..Self::default()
        };
        for area in FontArea::ALL {
            *fonts.area_mut(area) = self.area(area).normalized();
        }
        fonts
    }

    /// Drops each value of an area that is what following its default gives anyway. The
    /// terminal follows the code default when it has that family's Mono variant too.
    fn without_followed_values(mut self) -> Self {
        for area in FontArea::ALL {
            let default = self.default_for(area).clone();
            let mono = (area == FontArea::Terminal)
                .then(|| mono_variant(&default.family))
                .flatten();
            let own = self.area_mut(area);
            own.family = own
                .family
                .take()
                .filter(|family| *family != default.family && Some(family) != mono.as_ref());
            own.size = own.size.filter(|size| *size != default.size);
            own.ligatures = own
                .ligatures
                .filter(|ligatures| *ligatures != default.ligatures);
        }
        self
    }
}

/// The Mono variant of a Nerd Font, whose icons fit one terminal cell: "FiraCode Nerd Font
/// Mono" for "FiraCode Nerd Font". Other families have none.
pub fn mono_variant(family: &str) -> Option<String> {
    family
        .ends_with("Nerd Font")
        .then(|| format!("{family} Mono"))
}

/// The font preferences as earlier builds saved them: one font per pane. Every field is
/// optional so a value written by hand reads too.
#[derive(Default, Deserialize)]
#[serde(default)]
struct PaneFontsV1 {
    editor: PaneFontV1,
    terminal: PaneFontV1,
    chat: ChatFontV1,
    explorer: PaneFontV1,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct PaneFontV1 {
    family: Option<String>,
    size: Option<f32>,
    ligatures: Option<bool>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct ChatFontV1 {
    family: Option<String>,
    code_family: Option<String>,
    size: Option<f32>,
    code_ligatures: Option<bool>,
}

impl PaneFontsV1 {
    /// The same fonts as the default fonts and, for each area, the values that differ from
    /// them. Chat code used to be one pixel smaller than chat text; it now follows the code
    /// size.
    fn migrated(self) -> FontPrefs {
        let pane = |font: PaneFontV1| AreaFont {
            family: font.family,
            size: font.size,
            ligatures: font.ligatures,
        };
        FontPrefs {
            editor: pane(self.editor),
            terminal: pane(self.terminal),
            chat: AreaFont {
                family: self.chat.family,
                size: self.chat.size,
                ligatures: None,
            },
            chat_code: AreaFont {
                family: self.chat.code_family,
                size: None,
                ligatures: self.chat.code_ligatures,
            },
            explorer: AreaFont {
                ligatures: None,
                ..pane(self.explorer)
            },
            ..FontPrefs::default()
        }
        .normalized()
        .without_followed_values()
    }
}

/// Whether saved `fonts` are in the format of earlier builds: without the defaults and the
/// areas they did not have.
fn is_v1(fonts: &serde_json::Value) -> bool {
    fonts.as_object().is_some_and(|fonts| {
        ["text", "code", "interface", "chat_code"]
            .iter()
            .all(|key| !fonts.contains_key(*key))
    })
}

/// `size` as a whole number of pixels within `FONT_SIZE`; `default` when it is not a number.
pub fn font_size(size: f32, default: f32) -> f32 {
    if size.is_finite() {
        size.round().clamp(FONT_SIZE.0, FONT_SIZE.1)
    } else {
        default
    }
}

/// `family` trimmed, or `default` when nothing is left.
fn family(family: &str, default: &str) -> String {
    let family = family.trim();
    if family.is_empty() { default } else { family }.to_owned()
}

impl AppearancePrefs {
    /// The preferences in the saved JSON `value`, in either format. Fonts saved by earlier
    /// builds are brought to the current format; nothing is normalized.
    pub fn from_saved(value: &str) -> serde_json::Result<Self> {
        let mut value: serde_json::Value = serde_json::from_str(value)?;
        if let Some(fonts) = value.get_mut("fonts")
            && is_v1(fonts)
        {
            let old: PaneFontsV1 = serde_json::from_value(fonts.take())?;
            *fonts = serde_json::to_value(old.migrated())?;
        }
        serde_json::from_value(value)
    }

    /// The same preferences with every value inside its limits: what Tandem applies and saves.
    pub fn normalized(&self) -> Self {
        Self {
            opacity: self.opacity.clamp(OPACITY.0, OPACITY.1),
            blur: self.blur.min(BLUR_MAX),
            fonts: self.fonts.normalized(),
        }
    }
}

/// The alpha of the window's backgrounds for an opacity in percent: 0.3 to 1.0.
pub fn window_alpha(opacity: u8) -> f32 {
    f32::from(opacity.clamp(OPACITY.0, OPACITY.1)) / 100.
}

/// The window server's blur radius for a blur strength: 0 (no blur) to `BLUR_RADIUS_MAX`.
pub fn blur_radius(blur: u8) -> i32 {
    (f32::from(blur.min(BLUR_MAX)) * BLUR_RADIUS_MAX as f32 / f32::from(BLUR_MAX)).round() as i32
}

/// The family a pane is drawn in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedFamily {
    pub family: String,
    /// The saved family when it is not installed and `family` stands in for it.
    pub missing: Option<String>,
}

/// The family to draw `saved` in. The system font is always available; any other family
/// must be in `installed`. A family that is not installed is replaced by `fallback`, or by
/// the system font when `fallback` is not installed either.
pub fn resolve_family(saved: &str, installed: &[String], fallback: &str) -> ResolvedFamily {
    let available = |family: &str| family == SYSTEM_FONT || installed.iter().any(|f| f == family);
    if available(saved) {
        return ResolvedFamily {
            family: saved.to_owned(),
            missing: None,
        };
    }
    ResolvedFamily {
        family: if available(fallback) {
            fallback
        } else {
            SYSTEM_FONT
        }
        .to_owned(),
        missing: Some(saved.to_owned()),
    }
}

/// The families a font picker lists: the system font first, then the installed families
/// in alphabetical order. Hidden families (their names start with a dot) are left out.
pub fn font_choices(installed: &[String]) -> Vec<String> {
    let mut families: Vec<String> = installed
        .iter()
        .filter(|family| !family.starts_with('.') && !family.trim().is_empty())
        .cloned()
        .collect();
    families.sort_by_key(|family| family.to_lowercase());
    families.dedup();
    families.insert(0, SYSTEM_FONT.to_owned());
    families
}

/// The name a font picker shows for `family`.
pub fn font_label(family: &str) -> &str {
    if family == SYSTEM_FONT {
        "System Font"
    } else {
        family
    }
}

/// The family a font picker's `label` stands for: the inverse of `font_label`.
pub fn family_of_label(label: &str) -> &str {
    if label == "System Font" {
        SYSTEM_FONT
    } else {
        label
    }
}

/// The OpenType features that turn a code font's ligatures on or off, as VS Code's
/// `editor.fontLigatures` does: contextual alternates and standard ligatures.
pub fn ligature_features(enabled: bool) -> [(&'static str, u32); 2] {
    let value = u32::from(enabled);
    [("calt", value), ("liga", value)]
}

/// The editor font size after ⌘= (`delta` 1) or ⌘− (`delta` -1).
pub fn zoomed(size: f32, delta: f32) -> f32 {
    font_size(size + delta, DEFAULT_FONT_SIZE)
}

impl Store {
    /// The saved appearance, normalized, or the defaults when none was saved. A value saved
    /// by an earlier build is read in its format; the next save writes the current one.
    pub fn appearance_prefs(&self) -> Result<AppearancePrefs> {
        let value: Option<String> = self
            .connection
            .query_row(
                "SELECT value FROM settings WHERE key='appearance'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        let prefs: Option<AppearancePrefs> = value
            .map(|value| {
                AppearancePrefs::from_saved(&value)
                    .context("The saved appearance settings are damaged")
            })
            .transpose()?;
        Ok(prefs.unwrap_or_default().normalized())
    }

    pub fn save_appearance_prefs(&mut self, prefs: &AppearancePrefs) -> Result<()> {
        self.connection.execute(
            "INSERT INTO settings(key,value) VALUES('appearance',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            [serde_json::to_string(&prefs.normalized())?],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn installed(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    fn area(family: Option<&str>, size: Option<f32>, ligatures: Option<bool>) -> AreaFont {
        AreaFont {
            family: family.map(str::to_owned),
            size,
            ligatures,
        }
    }

    /// The appearance the user had saved before the text and code defaults.
    const USERS_SAVED_VALUE: &str = r#"{"opacity":75,"blur":40,"fonts":{"editor":{"family":"FiraCode Nerd Font","size":13.0,"ligatures":true},"terminal":{"family":"FiraCode Nerd Font Mono","size":13.0,"ligatures":true},"chat":{"family":"FiraCode Nerd Font","code_family":"FiraCode Nerd Font","size":13.0,"code_ligatures":true},"explorer":{"family":"FiraCode Nerd Font","size":13.0}}}"#;

    #[test]
    fn the_defaults_are_the_system_font_for_text_and_fira_code_for_code_at_13_px() {
        let prefs = AppearancePrefs::default();
        assert_eq!((prefs.opacity, prefs.blur), (100, 50));
        let fonts = &prefs.fonts;
        assert_eq!(
            fonts.text,
            DefaultFont {
                family: SYSTEM_FONT.into(),
                size: 13.,
                ligatures: true
            }
        );
        assert_eq!(
            fonts.code,
            DefaultFont {
                family: "FiraCode Nerd Font".into(),
                size: 13.,
                ligatures: true
            }
        );
        for area in FontArea::ALL {
            assert_eq!(*fonts.area(area), AreaFont::default(), "{area:?}");
        }
        assert_eq!(prefs.normalized(), prefs);
    }

    #[test]
    fn code_areas_follow_the_code_default_and_text_areas_the_text_default() {
        let code: Vec<FontArea> = FontArea::ALL
            .into_iter()
            .filter(|area| area.code())
            .collect();
        assert_eq!(
            code,
            [FontArea::Editor, FontArea::Terminal, FontArea::ChatCode]
        );
        let fonts = FontPrefs {
            text: DefaultFont {
                family: "Helvetica".into(),
                size: 15.,
                ligatures: false,
            },
            ..FontPrefs::default()
        };
        for area in FontArea::ALL {
            let expected = if area.code() {
                &fonts.code
            } else {
                &fonts.text
            };
            assert_eq!(fonts.default_for(area), expected, "{area:?}");
            assert_eq!(fonts.effective(area), *expected, "{area:?}");
        }
    }

    #[test]
    fn an_areas_own_values_replace_its_defaults_one_by_one() {
        let mut fonts = FontPrefs::default();
        fonts.editor.size = Some(16.);
        fonts.chat.family = Some("Menlo".into());
        fonts.explorer.ligatures = Some(false);
        assert_eq!(
            fonts.effective(FontArea::Editor),
            DefaultFont {
                family: "FiraCode Nerd Font".into(),
                size: 16.,
                ligatures: true
            }
        );
        assert_eq!(
            fonts.effective(FontArea::Chat),
            DefaultFont {
                family: "Menlo".into(),
                size: 13.,
                ligatures: true
            }
        );
        assert!(!fonts.effective(FontArea::Explorer).ligatures);
        assert_eq!(fonts.area(FontArea::Editor).size, Some(16.));
        assert!(!fonts.editor.follows());
        assert!(fonts.terminal.follows());
        fonts.area_mut(FontArea::ChatCode).size = Some(11.);
        assert_eq!(fonts.chat_code.size, Some(11.));
        fonts.default_mut(true).size = 18.;
        assert_eq!(fonts.code.size, 18.);
        fonts.default_mut(false).size = 12.;
        assert_eq!(fonts.text.size, 12.);
    }

    #[test]
    fn each_area_has_a_name_for_notes_and_a_title() {
        let names: Vec<(&str, &str)> = FontArea::ALL
            .into_iter()
            .map(|area| (area.name(), area.title()))
            .collect();
        assert_eq!(
            names,
            [
                ("the interface", "Interface"),
                ("the editor", "Editor"),
                ("the terminal", "Terminal"),
                ("chat text", "Chat"),
                ("chat code", "Chat code"),
                ("the file explorer", "File explorer"),
            ]
        );
    }

    #[test]
    fn missing_fields_take_their_defaults_and_unknown_fields_are_ignored() {
        let prefs = AppearancePrefs::from_saved(
            r#"{"opacity":80,"later":1,"fonts":{"code":{"size":15},"text":{},"terminal":{"ligatures":false},"later":{}}}"#,
        )
        .unwrap()
        .normalized();
        assert_eq!((prefs.opacity, prefs.blur), (80, 50));
        assert_eq!(
            prefs.fonts.code,
            DefaultFont {
                family: "FiraCode Nerd Font".into(),
                size: 15.,
                ligatures: true
            }
        );
        assert_eq!(prefs.fonts.text, FontPrefs::default().text);
        assert_eq!(prefs.fonts.terminal, area(None, None, Some(false)));
        assert_eq!(prefs.fonts.editor, AreaFont::default());
    }

    #[test]
    fn an_area_saves_only_the_values_it_sets() {
        let mut fonts = FontPrefs::default();
        fonts.chat.family = Some("Menlo".into());
        let json = serde_json::to_value(&fonts).unwrap();
        assert_eq!(json["editor"], serde_json::json!({}));
        assert_eq!(json["chat"], serde_json::json!({"family": "Menlo"}));
        assert_eq!(
            json["code"],
            serde_json::json!({"family": "FiraCode Nerd Font", "size": 13.0, "ligatures": true})
        );
        let back: FontPrefs = serde_json::from_value(json).unwrap();
        assert_eq!(back, fonts);
    }

    #[test]
    fn normalized_keeps_every_value_inside_its_limits() {
        let mut prefs = AppearancePrefs {
            opacity: 5,
            blur: 250,
            ..AppearancePrefs::default()
        };
        let fonts = &mut prefs.fonts;
        fonts.text = DefaultFont {
            family: "  ".into(),
            size: f32::NAN,
            ligatures: false,
        };
        fonts.code = DefaultFont {
            family: " JetBrains Mono ".into(),
            size: 2.,
            ligatures: true,
        };
        fonts.editor = area(Some(" "), Some(99.), None);
        fonts.terminal = area(Some(" Menlo "), Some(13.4), Some(true));
        fonts.chat = area(None, Some(f32::NAN), None);
        fonts.explorer = area(Some(""), Some(f32::INFINITY), Some(false));
        let normalized = prefs.normalized();
        assert_eq!((normalized.opacity, normalized.blur), (30, 100));
        let fonts = &normalized.fonts;
        assert_eq!(
            fonts.text,
            DefaultFont {
                family: SYSTEM_FONT.into(),
                size: 13.,
                ligatures: false
            }
        );
        assert_eq!(
            fonts.code,
            DefaultFont {
                family: "JetBrains Mono".into(),
                size: 10.,
                ligatures: true
            }
        );
        assert_eq!(fonts.editor, area(None, Some(30.), None));
        assert_eq!(fonts.terminal, area(Some("Menlo"), Some(13.), Some(true)));
        assert_eq!(fonts.chat, AreaFont::default());
        assert_eq!(fonts.explorer, area(None, None, Some(false)));
        assert_eq!(normalized.normalized(), normalized);
    }

    #[test]
    fn the_users_saved_value_becomes_the_defaults_with_fira_code_for_chat_and_the_explorer() {
        let prefs = AppearancePrefs::from_saved(USERS_SAVED_VALUE)
            .unwrap()
            .normalized();
        assert_eq!((prefs.opacity, prefs.blur), (75, 40));
        let fonts = &prefs.fonts;
        let defaults = FontPrefs::default();
        assert_eq!((&fonts.text, &fonts.code), (&defaults.text, &defaults.code));
        assert_eq!(fonts.interface, AreaFont::default());
        assert_eq!(fonts.editor, AreaFont::default());
        assert_eq!(fonts.terminal, AreaFont::default());
        assert_eq!(fonts.chat_code, AreaFont::default());
        assert_eq!(fonts.chat, area(Some("FiraCode Nerd Font"), None, None));
        assert_eq!(fonts.explorer, area(Some("FiraCode Nerd Font"), None, None));
    }

    #[test]
    fn a_value_saved_before_the_defaults_keeps_only_what_differs_from_them() {
        // What earlier builds saved for their own defaults: a 14 px editor, a 12 px terminal.
        let prefs = AppearancePrefs::from_saved(
            r#"{"opacity":100,"blur":50,"fonts":{"editor":{"family":"FiraCode Nerd Font","size":14.0,"ligatures":true},"terminal":{"family":"FiraCode Nerd Font Mono","size":12.0,"ligatures":true},"chat":{"family":".SystemUIFont","code_family":"FiraCode Nerd Font","size":13.0,"code_ligatures":true},"explorer":{"family":".SystemUIFont","size":13.0}}}"#,
        )
        .unwrap()
        .normalized();
        let mut expected = AppearancePrefs::default();
        expected.fonts.editor.size = Some(14.);
        expected.fonts.terminal.size = Some(12.);
        assert_eq!(prefs, expected);
    }

    #[test]
    fn a_value_without_fonts_or_with_empty_fonts_gets_the_default_fonts() {
        for saved in [r#"{"opacity":60}"#, r#"{"opacity":60,"fonts":{}}"#] {
            let prefs = AppearancePrefs::from_saved(saved).unwrap().normalized();
            assert_eq!(prefs.opacity, 60, "{saved}");
            assert_eq!(prefs.fonts, FontPrefs::default(), "{saved}");
        }
    }

    #[test]
    fn an_old_editor_size_of_14_becomes_the_editors_own_size() {
        let prefs = AppearancePrefs::from_saved(
            r#"{"fonts":{"editor":{"family":"FiraCode Nerd Font","size":14.0,"ligatures":true}}}"#,
        )
        .unwrap()
        .normalized();
        let mut expected = FontPrefs::default();
        expected.editor.size = Some(14.);
        assert_eq!(prefs.fonts, expected);
    }

    #[test]
    fn old_values_that_differ_from_the_defaults_become_the_areas_own() {
        let prefs = AppearancePrefs::from_saved(
            r#"{"fonts":{"editor":{"family":"Menlo","ligatures":false},"terminal":{"family":"FiraCode Nerd Font","size":15.4},"chat":{"family":".SystemUIFont","code_family":"Menlo","size":16,"code_ligatures":false},"explorer":{"family":"Helvetica","size":12}}}"#,
        )
        .unwrap()
        .normalized();
        let fonts = &prefs.fonts;
        assert_eq!(fonts.editor, area(Some("Menlo"), None, Some(false)));
        // The code default's own family is following it as much as its Mono variant.
        assert_eq!(fonts.terminal, area(None, Some(15.), None));
        assert_eq!(fonts.chat, area(None, Some(16.), None));
        // Chat code used to be one pixel smaller than chat text; it now has the code size.
        assert_eq!(fonts.chat_code, area(Some("Menlo"), None, Some(false)));
        assert_eq!(fonts.explorer, area(Some("Helvetica"), Some(12.), None));
        assert_eq!(fonts.interface, AreaFont::default());
    }

    #[test]
    fn a_value_in_the_new_format_is_read_as_it_is() {
        let saved = r#"{"fonts":{"text":{"family":"Helvetica","size":14,"ligatures":false},"code":{"family":"Menlo","size":12,"ligatures":true},"editor":{"size":13},"terminal":{"family":"Menlo"}}}"#;
        let prefs = AppearancePrefs::from_saved(saved).unwrap().normalized();
        let fonts = &prefs.fonts;
        assert_eq!(fonts.text.family, "Helvetica");
        assert_eq!(fonts.code.size, 12.);
        assert_eq!(fonts.editor, area(None, Some(13.), None));
        assert_eq!(fonts.terminal, area(Some("Menlo"), None, None));
        // A value with only an area that earlier builds did not have is not an old one.
        let prefs = AppearancePrefs::from_saved(r#"{"fonts":{"interface":{"size":15}}}"#)
            .unwrap()
            .normalized();
        assert_eq!(prefs.fonts.interface, area(None, Some(15.), None));
    }

    #[test]
    fn a_damaged_value_is_an_error() {
        assert!(AppearancePrefs::from_saved("{not json").is_err());
        assert!(AppearancePrefs::from_saved(r#"{"fonts":{"editor":{"size":"big"}}}"#).is_err());
    }

    #[test]
    fn only_a_nerd_font_has_a_mono_variant() {
        assert_eq!(
            mono_variant("FiraCode Nerd Font").as_deref(),
            Some("FiraCode Nerd Font Mono")
        );
        assert_eq!(mono_variant("FiraCode Nerd Font Mono"), None);
        assert_eq!(mono_variant("Menlo"), None);
    }

    #[test]
    fn window_alpha_runs_from_the_floor_to_opaque() {
        assert_eq!(window_alpha(100), 1.);
        assert_eq!(window_alpha(65), 0.65);
        assert_eq!(window_alpha(30), 0.3);
        assert_eq!(window_alpha(0), 0.3);
        assert_eq!(window_alpha(255), 1.);
    }

    #[test]
    fn blur_radius_is_zero_without_blur_and_grows_to_the_maximum() {
        assert_eq!(blur_radius(0), 0);
        assert_eq!(blur_radius(1), 1);
        assert_eq!(blur_radius(50), 32);
        assert_eq!(blur_radius(100), 64);
        assert_eq!(blur_radius(200), 64);
        for blur in 1..=100u8 {
            assert!(blur_radius(blur) >= blur_radius(blur - 1));
            assert!(blur_radius(blur) > 0, "blur {blur} must blur");
        }
    }

    #[test]
    fn resolve_family_keeps_an_installed_family_and_the_system_font() {
        let fonts = installed(&["FiraCode Nerd Font", "Menlo"]);
        assert_eq!(
            resolve_family("FiraCode Nerd Font", &fonts, MONO_FALLBACK),
            ResolvedFamily {
                family: "FiraCode Nerd Font".into(),
                missing: None
            }
        );
        assert_eq!(
            resolve_family(SYSTEM_FONT, &[], MONO_FALLBACK),
            ResolvedFamily {
                family: SYSTEM_FONT.into(),
                missing: None
            }
        );
    }

    #[test]
    fn resolve_family_falls_back_and_names_the_missing_family() {
        let fonts = installed(&["Menlo", "Helvetica"]);
        assert_eq!(
            resolve_family("FiraCode Nerd Font", &fonts, MONO_FALLBACK),
            ResolvedFamily {
                family: "Menlo".into(),
                missing: Some("FiraCode Nerd Font".into())
            }
        );
        assert_eq!(
            resolve_family("Gone Sans", &fonts, SYSTEM_FONT),
            ResolvedFamily {
                family: SYSTEM_FONT.into(),
                missing: Some("Gone Sans".into())
            }
        );
        // Family names are matched exactly.
        assert_eq!(
            resolve_family("menlo", &fonts, MONO_FALLBACK)
                .missing
                .as_deref(),
            Some("menlo")
        );
    }

    #[test]
    fn resolve_family_uses_the_system_font_when_the_fallback_is_missing_too() {
        assert_eq!(
            resolve_family(
                "FiraCode Nerd Font",
                &installed(&["Helvetica"]),
                MONO_FALLBACK
            ),
            ResolvedFamily {
                family: SYSTEM_FONT.into(),
                missing: Some("FiraCode Nerd Font".into())
            }
        );
    }

    #[test]
    fn font_choices_start_with_the_system_font_and_are_sorted_without_hidden_families() {
        let fonts = installed(&["menlo", ".SF NS", "Zapfino", "Arial", "Arial", " "]);
        assert_eq!(
            font_choices(&fonts),
            [SYSTEM_FONT, "Arial", "menlo", "Zapfino"]
        );
        assert_eq!(font_choices(&[]), [SYSTEM_FONT]);
        assert_eq!(font_label(SYSTEM_FONT), "System Font");
        assert_eq!(font_label("Menlo"), "Menlo");
        assert_eq!(family_of_label("System Font"), SYSTEM_FONT);
        assert_eq!(family_of_label("Menlo"), "Menlo");
    }

    #[test]
    fn ligature_features_switch_calt_and_liga_together() {
        assert_eq!(ligature_features(true), [("calt", 1), ("liga", 1)]);
        assert_eq!(ligature_features(false), [("calt", 0), ("liga", 0)]);
    }

    #[test]
    fn zoomed_moves_one_pixel_and_stops_at_the_limits() {
        assert_eq!(zoomed(14., 1.), 15.);
        assert_eq!(zoomed(14., -1.), 13.);
        assert_eq!(zoomed(30., 1.), 30.);
        assert_eq!(zoomed(10., -1.), 10.);
    }
}
