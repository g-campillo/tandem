//! The font each area of the window is drawn in: the saved font preferences resolved
//! against the families this Mac has. Kept free of windows and views so it is tested
//! directly.
use gpui_kit::{FontFeatures, SharedString, Styled, px};
use std::sync::Arc;
pub use tandem_core::appearance::FontArea;
use tandem_core::appearance::{
    DEFAULT_CODE_FONT, FontPrefs, MONO_FALLBACK, SYSTEM_FONT, font_label, ligature_features,
    mono_variant, resolve_family,
};

/// A font as GPUI takes it.
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub family: SharedString,
    /// The size in pixels.
    pub size: f32,
    pub features: FontFeatures,
}

impl Face {
    /// The height of a line of code or terminal output in this font: one and a half times
    /// its size, as a whole number of pixels.
    pub fn line_height(&self) -> f32 {
        (self.size * 1.5).round()
    }
}

/// Drawing an element's text in a `Face`.
pub trait FaceStyle: Styled + Sized {
    /// Draws the element's text in `face`: its family, size and OpenType features.
    fn face(self, face: &Face) -> Self {
        self.face_sized(face, face.size)
    }

    /// Draws the element's text in `face`'s family and features at `size` pixels, or at
    /// `MIN_TEXT_SIZE` when `size` is smaller.
    fn face_sized(self, face: &Face, size: f32) -> Self {
        self.face_family(face)
            .text_size(px(size.max(crate::appearance::MIN_TEXT_SIZE)))
    }

    /// Draws the element's text in `face`'s family and features, leaving its size to the
    /// toolkit: for toolkit parts whose sizes follow the rem, like dialogs and tooltips.
    fn face_family(self, face: &Face) -> Self {
        self.font_family(face.family.clone())
            .font_features(face.features.clone())
    }
}

impl<T: Styled> FaceStyle for T {}

/// A font the user picks: one of the two defaults, or an area's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontChoice {
    Text,
    Code,
    Area(FontArea),
}

impl FontChoice {
    /// The choice as Settings' notes name it.
    pub fn name(self) -> &'static str {
        match self {
            FontChoice::Text => "text",
            FontChoice::Code => "code",
            FontChoice::Area(area) => area.name(),
        }
    }
}

/// A saved family that is not installed, and the family drawn in its place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Substitution {
    pub choice: FontChoice,
    pub missing: String,
    pub used: String,
}

impl Substitution {
    /// What Settings says about it.
    pub fn note(&self) -> String {
        format!(
            "{} is not installed, so {} uses {}.",
            font_label(&self.missing),
            self.choice.name(),
            font_label(&self.used)
        )
    }
}

/// The fonts Tandem draws with.
#[derive(Clone, Debug, PartialEq)]
pub struct Fonts {
    /// The text default as drawn.
    pub text: Face,
    /// The code default as drawn: the toolkit's own code font, and code in interface panels.
    pub code: Face,
    pub interface: Face,
    pub editor: Face,
    pub terminal: Face,
    /// Messages and cards in the chat.
    pub chat: Face,
    /// Code blocks, inline code, commands and tool output in the chat.
    pub chat_code: Face,
    pub explorer: Face,
    /// The saved families that are not installed: the defaults' and the areas' own. An area
    /// that follows a missing default has no note of its own.
    pub substitutions: Vec<Substitution>,
}

impl Fonts {
    /// The fonts to draw with for `prefs` on a Mac that has the families `installed`. Code
    /// fonts that are not installed fall back to Menlo, text fonts to the system font.
    pub fn resolve(prefs: &FontPrefs, installed: &[String]) -> Self {
        let mut substitutions = Vec::new();
        let mut family = |choice: FontChoice, saved: &str, code: bool| -> SharedString {
            let resolved = resolve_family(saved, installed, fallback(code));
            if let Some(missing) = resolved.missing {
                substitutions.push(Substitution {
                    choice,
                    missing,
                    used: resolved.family.clone(),
                });
            }
            resolved.family.into()
        };
        let text = Face {
            family: family(FontChoice::Text, &prefs.text.family, false),
            size: prefs.text.size,
            features: features(prefs.text.ligatures),
        };
        let code = Face {
            family: family(FontChoice::Code, &prefs.code.family, true),
            size: prefs.code.size,
            features: features(prefs.code.ligatures),
        };
        let mut area = |area: FontArea| -> Face {
            let effective = prefs.effective(area);
            let family = match &prefs.area(area).family {
                Some(own) => family(FontChoice::Area(area), own, area.code()),
                None => terminal_mono(prefs, installed, area)
                    .map(SharedString::from)
                    .unwrap_or_else(|| if area.code() { &code } else { &text }.family.clone()),
            };
            Face {
                family,
                size: effective.size,
                features: features(effective.ligatures),
            }
        };
        Self {
            interface: area(FontArea::Interface),
            editor: area(FontArea::Editor),
            terminal: area(FontArea::Terminal),
            chat: area(FontArea::Chat),
            chat_code: area(FontArea::ChatCode),
            explorer: area(FontArea::Explorer),
            text,
            code,
            substitutions,
        }
    }

    /// The note about `choice`'s family when it is not installed.
    pub fn substitution(&self, choice: FontChoice) -> Option<&Substitution> {
        self.substitutions
            .iter()
            .find(|substitution| substitution.choice == choice)
    }
}

impl Default for Fonts {
    /// The default fonts, taking FiraCode Nerd Font and its Mono variant as installed: what
    /// is drawn before the installed families are known.
    fn default() -> Self {
        let installed = [DEFAULT_CODE_FONT.to_owned()]
            .into_iter()
            .chain(mono_variant(DEFAULT_CODE_FONT))
            .collect::<Vec<_>>();
        Self::resolve(&FontPrefs::default(), &installed)
    }
}

/// The family a missing font of a code or text area is replaced by.
fn fallback(code: bool) -> &'static str {
    if code { MONO_FALLBACK } else { SYSTEM_FONT }
}

/// The Mono variant the terminal uses when it follows a Nerd Font code default whose
/// variant is installed, so the font's icons fit one cell.
fn terminal_mono(prefs: &FontPrefs, installed: &[String], area: FontArea) -> Option<String> {
    (area == FontArea::Terminal)
        .then(|| mono_variant(&prefs.code.family))
        .flatten()
        .filter(|mono| installed.contains(mono))
}

/// The family `area` is drawn in when it follows its default, whether or not it does now:
/// what Settings names its "Default" entry after.
pub fn followed_family(prefs: &FontPrefs, installed: &[String], area: FontArea) -> String {
    terminal_mono(prefs, installed, area).unwrap_or_else(|| {
        resolve_family(
            &prefs.default_for(area).family,
            installed,
            fallback(area.code()),
        )
        .family
    })
}

/// The OpenType features of a font with ligatures on or off.
pub fn features(ligatures: bool) -> FontFeatures {
    FontFeatures(Arc::new(
        ligature_features(ligatures)
            .into_iter()
            .map(|(tag, value)| (tag.to_owned(), value))
            .collect(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{AbsoluteLength, div};
    use tandem_core::appearance::{AreaFont, DefaultFont};

    fn installed(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    const ALL: &[&str] = &["FiraCode Nerd Font", "FiraCode Nerd Font Mono", "Menlo"];

    fn face(family: &str, size: f32, ligatures: bool) -> Face {
        Face {
            family: family.to_owned().into(),
            size,
            features: features(ligatures),
        }
    }

    #[test]
    fn the_default_fonts_are_used_as_saved_when_they_are_installed() {
        let fonts = Fonts::resolve(&FontPrefs::default(), &installed(ALL));
        let text = face(SYSTEM_FONT, 13., true);
        let code = face("FiraCode Nerd Font", 13., true);
        assert_eq!(fonts.text, text);
        assert_eq!(fonts.code, code);
        assert_eq!(fonts.interface, text);
        assert_eq!(fonts.editor, code);
        assert_eq!(fonts.terminal, face("FiraCode Nerd Font Mono", 13., true));
        assert_eq!(fonts.chat, text);
        assert_eq!(fonts.chat_code, code);
        assert_eq!(fonts.explorer, text);
        assert!(fonts.substitutions.is_empty());
        assert_eq!(Fonts::default(), fonts);
    }

    #[test]
    fn areas_follow_their_default_until_they_set_their_own_values() {
        let mut prefs = FontPrefs {
            text: DefaultFont {
                family: "Menlo".into(),
                size: 15.,
                ligatures: true,
            },
            ..FontPrefs::default()
        };
        prefs.code.size = 12.;
        prefs.editor.size = Some(18.);
        prefs.chat.family = Some("FiraCode Nerd Font".into());
        prefs.explorer = AreaFont {
            family: Some(SYSTEM_FONT.into()),
            size: Some(11.),
            ligatures: None,
        };
        let fonts = Fonts::resolve(&prefs, &installed(ALL));
        assert_eq!(fonts.interface, face("Menlo", 15., true));
        assert_eq!(fonts.editor, face("FiraCode Nerd Font", 18., true));
        assert_eq!(fonts.terminal.size, 12.);
        assert_eq!(fonts.chat, face("FiraCode Nerd Font", 15., true));
        assert_eq!(fonts.chat_code, face("FiraCode Nerd Font", 12., true));
        assert_eq!(fonts.explorer, face(SYSTEM_FONT, 11., true));
    }

    #[test]
    fn ligatures_are_features_of_every_area_text_areas_too() {
        let mut prefs = FontPrefs::default();
        prefs.text.ligatures = false;
        prefs.terminal.ligatures = Some(false);
        prefs.chat.ligatures = Some(true);
        let fonts = Fonts::resolve(&prefs, &installed(ALL));
        assert_eq!(fonts.text.features, features(false));
        assert_eq!(fonts.interface.features, features(false));
        assert_eq!(fonts.explorer.features, features(false));
        assert_eq!(fonts.chat.features, features(true));
        assert_eq!(fonts.code.features, features(true));
        assert_eq!(fonts.editor.features, features(true));
        assert_eq!(fonts.chat_code.features, features(true));
        assert_eq!(fonts.terminal.features, features(false));
        assert_eq!(
            features(false).tag_value_list(),
            [("calt".to_owned(), 0), ("liga".to_owned(), 0)]
        );
        assert_eq!(features(true).is_calt_enabled(), Some(true));
    }

    #[test]
    fn a_missing_code_default_falls_back_to_menlo_with_one_note() {
        let fonts = Fonts::resolve(&FontPrefs::default(), &installed(&["Menlo"]));
        assert_eq!(fonts.code.family.as_ref(), "Menlo");
        assert_eq!(fonts.editor.family.as_ref(), "Menlo");
        assert_eq!(fonts.terminal.family.as_ref(), "Menlo");
        assert_eq!(fonts.chat_code.family.as_ref(), "Menlo");
        let choices: Vec<FontChoice> = fonts.substitutions.iter().map(|s| s.choice).collect();
        assert_eq!(choices, [FontChoice::Code]);
        assert_eq!(
            fonts.substitutions[0].note(),
            "FiraCode Nerd Font is not installed, so code uses Menlo."
        );
    }

    #[test]
    fn missing_families_of_areas_fall_back_by_their_kind_and_are_noted() {
        let mut prefs = FontPrefs::default();
        prefs.text.family = "Gone Sans".into();
        prefs.chat.family = Some("Gone Sans".into());
        prefs.editor.family = Some("Gone Mono".into());
        let fonts = Fonts::resolve(&prefs, &installed(ALL));
        assert_eq!(fonts.interface.family.as_ref(), SYSTEM_FONT);
        assert_eq!(fonts.chat.family.as_ref(), SYSTEM_FONT);
        assert_eq!(fonts.editor.family.as_ref(), "Menlo");
        let choices: Vec<FontChoice> = fonts.substitutions.iter().map(|s| s.choice).collect();
        assert_eq!(
            choices,
            [
                FontChoice::Text,
                FontChoice::Area(FontArea::Editor),
                FontChoice::Area(FontArea::Chat)
            ]
        );
        assert_eq!(
            fonts
                .substitution(FontChoice::Area(FontArea::Chat))
                .unwrap()
                .note(),
            "Gone Sans is not installed, so chat text uses System Font."
        );
        assert_eq!(
            fonts.substitution(FontChoice::Text).unwrap().note(),
            "Gone Sans is not installed, so text uses System Font."
        );
        assert_eq!(fonts.substitution(FontChoice::Code), None);
    }

    #[test]
    fn the_terminal_uses_the_mono_variant_only_while_following_a_nerd_font_that_has_one() {
        let terminal = |prefs: &FontPrefs, names: &[&str]| {
            Fonts::resolve(prefs, &installed(names)).terminal.family
        };
        let mut prefs = FontPrefs::default();
        assert_eq!(terminal(&prefs, ALL).as_ref(), "FiraCode Nerd Font Mono");
        assert_eq!(
            terminal(&prefs, &["FiraCode Nerd Font", "Menlo"]).as_ref(),
            "FiraCode Nerd Font"
        );
        prefs.terminal.family = Some("FiraCode Nerd Font".into());
        assert_eq!(terminal(&prefs, ALL).as_ref(), "FiraCode Nerd Font");
        prefs.terminal.family = None;
        prefs.code.family = "Menlo".into();
        assert_eq!(terminal(&prefs, ALL).as_ref(), "Menlo");
        // Only the terminal: the editor and chat code keep the family itself.
        let fonts = Fonts::resolve(&FontPrefs::default(), &installed(ALL));
        assert_eq!(fonts.editor.family.as_ref(), "FiraCode Nerd Font");
        assert_eq!(fonts.chat_code.family.as_ref(), "FiraCode Nerd Font");
    }

    #[test]
    fn the_followed_family_is_the_defaults_as_drawn_whether_or_not_the_area_follows() {
        let mut prefs = FontPrefs::default();
        prefs.editor.family = Some("Menlo".into());
        prefs.chat.family = Some("Menlo".into());
        let all = installed(ALL);
        assert_eq!(
            followed_family(&prefs, &all, FontArea::Editor),
            "FiraCode Nerd Font"
        );
        assert_eq!(
            followed_family(&prefs, &all, FontArea::Terminal),
            "FiraCode Nerd Font Mono"
        );
        assert_eq!(followed_family(&prefs, &all, FontArea::Chat), SYSTEM_FONT);
        assert_eq!(
            followed_family(&prefs, &installed(&["Menlo"]), FontArea::ChatCode),
            "Menlo"
        );
    }

    #[test]
    fn line_height_is_one_and_a_half_times_the_size() {
        assert_eq!(face("Menlo", 12., true).line_height(), 18.);
        assert_eq!(face("Menlo", 13., true).line_height(), 20.);
        assert_eq!(face("Menlo", 14., true).line_height(), 21.);
    }

    #[test]
    fn a_face_sets_the_family_size_and_features_of_an_elements_text() {
        let code = face("Menlo", 13., false);
        let mut element = div().face(&code);
        let text = &element.style().text;
        assert_eq!(text.font_family, Some(code.family.clone()));
        assert_eq!(text.font_features, Some(features(false)));
        assert_eq!(text.font_size, Some(AbsoluteLength::Pixels(px(13.))));
        let mut element = div().face_sized(&code, 11.);
        assert_eq!(
            element.style().text.font_size,
            Some(AbsoluteLength::Pixels(px(11.)))
        );
    }

    #[test]
    fn a_face_never_draws_text_under_the_10px_floor() {
        let code = face("Menlo", 13., false);
        let mut element = div().face_sized(&code, 8.);
        assert_eq!(
            element.style().text.font_size,
            Some(AbsoluteLength::Pixels(px(10.)))
        );
    }

    #[test]
    fn a_faces_family_sets_the_family_and_features_and_leaves_the_size_to_the_toolkit() {
        let text = face("Helvetica", 15., false);
        let mut element = div().face_family(&text);
        let style = &element.style().text;
        assert_eq!(style.font_family, Some(text.family.clone()));
        assert_eq!(style.font_features, Some(features(false)));
        assert_eq!(style.font_size, None);
    }
}
