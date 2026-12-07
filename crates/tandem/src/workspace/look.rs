//! How the window looks: the saved appearance, and applying its opacity to the palette
//! and its blur to the native window, as the macOS display settings allow.
use super::fonts::{FontArea, Fonts};
use super::*;
use crate::appearance::{self, PaletteLook};
use crate::native_window::{self, DisplayAccessibility};
use tandem_core::appearance::{
    AppearancePrefs, AreaFont, BLUR_MAX, FONT_SIZE, FontPrefs, OPACITY, blur_radius,
    family_of_label, font_label, window_alpha, zoomed,
};

/// How the blur behind the window is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BlurBackend {
    /// The window server's blur, at the radius the user chose.
    WindowServer,
    /// GPUI's built-in blur, which has one strength: this system has no call for the radius.
    BuiltIn,
}

pub(super) struct LookUi {
    /// The appearance on screen.
    pub prefs: AppearancePrefs,
    /// The appearance the store holds, so only a change is written.
    saved: AppearancePrefs,
    /// The appearance whose save failed last: the next change tries again, not every tick.
    failed: Option<AppearancePrefs>,
    pub blur: BlurBackend,
    /// The window background last asked of GPUI, so it is only set when it changes.
    background: Option<WindowBackgroundAppearance>,
    /// The installed font families.
    pub installed: Vec<String>,
    /// The fonts on screen.
    pub fonts: Fonts,
}

/// The appearance every Workspace shows: the last one a Workspace changed. A Workspace
/// publishes its change here, and the others adopt it.
pub(crate) struct SharedLook(pub AppearancePrefs);

impl Global for SharedLook {}

/// The macOS display settings as last read; every window applies them.
pub(crate) struct DisplayGlobal(pub DisplayAccessibility);

impl Global for DisplayGlobal {}

/// Reads the display settings, and publishes them when they changed.
pub(crate) fn refresh_display(cx: &mut App) {
    let read = native_window::display_accessibility();
    if cx.try_global::<DisplayGlobal>().map(|shown| shown.0) != Some(read) {
        cx.set_global(DisplayGlobal(read));
    }
}

/// Pure: the palette look and the blur strength a window shows for `prefs` under
/// `display`. Reduce transparency means opaque and no blur, whatever `prefs` say.
pub(crate) fn shown_look(
    prefs: &AppearancePrefs,
    display: DisplayAccessibility,
) -> (PaletteLook, u8) {
    let (alpha, blur) = if display.reduce_transparency {
        (1., 0)
    } else {
        (window_alpha(prefs.opacity), prefs.blur)
    };
    let look = PaletteLook {
        window_alpha: alpha,
        reduce_transparency: display.reduce_transparency,
        increase_contrast: display.increase_contrast,
    };
    (look, blur)
}

/// The appearance a Workspace showing `current` takes on when `shared` is published:
/// `None` when they are equal, so nothing changes.
fn adopted(current: &AppearancePrefs, shared: &AppearancePrefs) -> Option<AppearancePrefs> {
    (current != shared).then(|| shared.clone())
}

/// Whether the appearance on screen (`prefs`) is written to the store: when it differs from
/// what the store holds (`saved`) and its save has not just failed (`failed`).
fn look_needs_save(
    prefs: &AppearancePrefs,
    saved: &AppearancePrefs,
    failed: Option<&AppearancePrefs>,
) -> bool {
    prefs != saved && failed != Some(prefs)
}

impl LookUi {
    /// The saved appearance, or the default one when none was saved or it cannot be read,
    /// with its fonts resolved against the `installed` families.
    pub fn load(store: &Store, installed: Vec<String>) -> Self {
        let prefs = store.appearance_prefs().unwrap_or_default();
        Self {
            fonts: Fonts::resolve(&prefs.fonts, &installed),
            saved: prefs.clone(),
            failed: None,
            prefs,
            blur: BlurBackend::WindowServer,
            background: None,
            installed,
        }
    }
}

/// The background GPUI draws the window with. The window server's blur shows through a
/// plain transparent window; without it, GPUI's own blur stands in whenever blur is on.
pub(super) fn window_background(backend: BlurBackend, blur: u8) -> WindowBackgroundAppearance {
    match backend {
        BlurBackend::BuiltIn if blur > 0 => WindowBackgroundAppearance::Blurred,
        _ => WindowBackgroundAppearance::Transparent,
    }
}

/// Applies the window opacity of `prefs` and the display settings last read
/// (`DisplayGlobal`) to the palette, which every window draws its backgrounds with, and the
/// blur they leave to `window`; returns the blur backend used. `background` remembers the
/// last background set, so it is set only on change.
pub(crate) fn apply_look_to_window(
    prefs: &AppearancePrefs,
    window: &mut Window,
    background: &mut Option<WindowBackgroundAppearance>,
    cx: &mut App,
) -> BlurBackend {
    let display = cx
        .try_global::<DisplayGlobal>()
        .map(|display| display.0)
        .unwrap_or_default();
    let (look, blur) = shown_look(prefs, display);
    appearance::set_palette_look(look, cx);
    let backend = if native_window::set_blur_radius(window, blur_radius(blur)) {
        BlurBackend::WindowServer
    } else {
        BlurBackend::BuiltIn
    };
    let next = window_background(backend, blur);
    if *background != Some(next) {
        window.set_background_appearance(next);
        *background = Some(next);
    }
    backend
}

/// The terminal area of `fonts` as the terminal view takes it: its family, size and
/// ligature features.
pub(crate) fn terminal_font(fonts: &Fonts) -> tandem_terminal::TerminalFont {
    let face = &fonts.terminal;
    tandem_terminal::TerminalFont {
        family: face.family.clone(),
        size: face.size,
        features: face.features.clone(),
    }
}

/// A change to one value of a default font, made in Settings.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum FieldChange {
    /// A blank family is the default's own.
    Family(String),
    Size(f32),
    Ligatures(bool),
}

/// A change to one of an area's own values, made in Settings or with ⌘= and ⌘−. `None`
/// makes the area follow its default for that value again.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum AreaFieldChange {
    /// A blank family follows the default.
    Family(Option<String>),
    Size(Option<f32>),
    Ligatures(Option<bool>),
}

/// A change to the fonts.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum FontChange {
    /// A change to the code default when `code`, else to the text default.
    Default { code: bool, field: FieldChange },
    Area {
        area: FontArea,
        field: AreaFieldChange,
    },
    /// `area` follows its default in everything again.
    ResetArea(FontArea),
}

/// `prefs` after `change`, normalized.
pub(super) fn with_font_change(prefs: &AppearancePrefs, change: FontChange) -> AppearancePrefs {
    let mut changed = prefs.clone();
    let fonts = &mut changed.fonts;
    match change {
        FontChange::Default { code, field } => {
            let font = fonts.default_mut(code);
            match field {
                FieldChange::Family(family) => font.family = family,
                FieldChange::Size(size) => font.size = size,
                FieldChange::Ligatures(ligatures) => font.ligatures = ligatures,
            }
        }
        FontChange::Area { area, field } => {
            let font = fonts.area_mut(area);
            match field {
                AreaFieldChange::Family(family) => font.family = family,
                AreaFieldChange::Size(size) => font.size = size,
                AreaFieldChange::Ligatures(ligatures) => font.ligatures = ligatures,
            }
        }
        FontChange::ResetArea(area) => *fonts.area_mut(area) = AreaFont::default(),
    }
    changed.normalized()
}

/// The change ⌘= (`delta` 1) or ⌘− (`delta` -1) makes to the editor's size in `fonts`: one
/// pixel more or less than it is now, as the editor's own size, unless that is the code
/// default's size, which the editor then follows again.
pub(super) fn zoom_change(fonts: &FontPrefs, delta: f32) -> FontChange {
    let area = FontArea::Editor;
    let size = zoomed(fonts.effective(area).size, delta);
    let own = (size != fonts.default_for(area).size).then_some(size);
    FontChange::Area {
        area,
        field: AreaFieldChange::Size(own),
    }
}

/// The first entry of an area's font list, which makes it follow its default: "Default
/// (FiraCode Nerd Font)", named after the family following draws it in.
pub(super) fn default_entry(followed: &str) -> String {
    format!("Default ({})", font_label(followed))
}

/// The family an entry of an area's font list stands for: `None` for the "Default (…)"
/// entry, which follows the default.
pub(super) fn area_family_of_entry(entry: &str) -> Option<String> {
    if entry.starts_with("Default (") && entry.ends_with(')') {
        None
    } else {
        Some(family_of_label(entry).to_owned())
    }
}

/// The entry of `area`'s font list that shows its family: `default_entry` while it follows
/// its default, else the label of its own family.
pub(super) fn area_family_entry(prefs: &FontPrefs, area: FontArea, default_entry: &str) -> String {
    match &prefs.area(area).family {
        Some(family) => font_label(family).to_owned(),
        None => default_entry.to_owned(),
    }
}

/// A font size as Settings shows it: `14 px`.
pub(super) fn font_size_label(size: f32) -> String {
    format!("{size:.0} px")
}

/// The sizes a font can have: every whole pixel from 10 to 30.
fn font_sizes() -> impl Iterator<Item = f32> {
    (FONT_SIZE.0 as u8..=FONT_SIZE.1 as u8).map(f32::from)
}

/// The entries of a default font's size menu: every size, as (size, label).
pub(super) fn default_size_choices() -> Vec<(f32, String)> {
    font_sizes()
        .map(|size| (size, font_size_label(size)))
        .collect()
}

/// The entries of an area's size menu, as (own size, label): "Default (13 px)", which
/// follows the default of `default` pixels, then every size.
pub(super) fn area_size_choices(default: f32) -> Vec<(Option<f32>, String)> {
    std::iter::once((None, format!("Default ({})", font_size_label(default))))
        .chain(font_sizes().map(|size| (Some(size), font_size_label(size))))
        .collect()
}

/// "On" or "Off".
fn on_off(on: bool) -> &'static str {
    if on { "On" } else { "Off" }
}

/// The entries of an area's ligatures menu, as (own setting, label): "Default (On)",
/// which follows the default's `default` setting, then On and Off.
pub(super) fn area_ligature_choices(default: bool) -> [(Option<bool>, String); 3] {
    [
        (None, format!("Default ({})", on_off(default))),
        (Some(true), on_off(true).to_owned()),
        (Some(false), on_off(false).to_owned()),
    ]
}

/// The opacity as Settings shows it: `80%`.
pub(super) fn opacity_label(opacity: u8) -> String {
    format!("{opacity}%")
}

/// The blur strength as Settings shows it: `Off` for 0, else the number.
pub(super) fn blur_label(blur: u8) -> String {
    if blur == 0 {
        "Off".to_owned()
    } else {
        blur.to_string()
    }
}

impl Workspace {
    /// Sets the window opacity to the slider's `percent`, applies it and publishes it to the
    /// other Workspaces. Saving is left to `persist_look`.
    pub(super) fn set_opacity(
        &mut self,
        percent: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let opacity = (percent.round() as u8).clamp(OPACITY.0, OPACITY.1);
        if opacity == self.look.prefs.opacity {
            return;
        }
        self.look.prefs.opacity = opacity;
        self.apply_window_look(window, cx);
        cx.notify();
        cx.set_global(SharedLook(self.look.prefs.clone()));
    }

    /// Sets the blur strength to the slider's `strength`, applies it and publishes it to the
    /// other Workspaces. Saving is left to `persist_look`.
    pub(super) fn set_blur(&mut self, strength: f32, window: &mut Window, cx: &mut Context<Self>) {
        let blur = (strength.round() as u8).min(BLUR_MAX);
        if blur == self.look.prefs.blur {
            return;
        }
        self.look.prefs.blur = blur;
        self.apply_window_look(window, cx);
        cx.notify();
        cx.set_global(SharedLook(self.look.prefs.clone()));
    }

    /// Applies the opacity of `self.look.prefs` to the palette and its blur to the window.
    pub(super) fn apply_window_look(&mut self, window: &mut Window, cx: &mut App) {
        self.look.blur =
            apply_look_to_window(&self.look.prefs, window, &mut self.look.background, cx);
    }

    /// Takes on the appearance another Workspace published: the window, the fonts and the
    /// font lists of Settings follow it. The Workspace that made the change saves it, so
    /// this one does not save it again.
    pub(super) fn adopt_look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(prefs) = adopted(&self.look.prefs, &cx.global::<SharedLook>().0) else {
            return;
        };
        self.look.saved = prefs.clone();
        self.look.prefs = prefs;
        self.apply_window_look(window, cx);
        self.apply_fonts(cx);
        self.look_controls
            .sync(&self.look.prefs, &self.look.installed, window, cx);
    }

    /// Resolves the saved fonts against the installed families and puts them on screen.
    /// The panes read `self.look.fonts` when they are drawn and everything else
    /// `appearance::ui_fonts`; the toolkit draws its own text in the interface font and its
    /// own code in the code default. The editor, the diff view and the cards over the
    /// editor (completion, signature help, hover, rename) set the editor's font themselves.
    pub(super) fn apply_fonts(&mut self, cx: &mut Context<Self>) {
        self.look.fonts = Fonts::resolve(&self.look.prefs.fonts, &self.look.installed);
        crate::appearance::set_fonts(cx, &self.look.fonts);
        if let Some(terminal) = self.terminal.clone() {
            let font = self.terminal_font();
            terminal.update(cx, |terminal, cx| terminal.set_font(font, cx));
        }
        cx.notify();
    }

    /// Applies a font change made in Settings or with ⌘= and ⌘−, moves Settings' controls
    /// to it and publishes it to the other Workspaces. Saving is left to `persist_look`.
    pub(super) fn change_font(
        &mut self,
        change: FontChange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prefs = with_font_change(&self.look.prefs, change);
        if prefs == self.look.prefs {
            return;
        }
        self.look.prefs = prefs;
        self.apply_fonts(cx);
        self.look_controls
            .sync(&self.look.prefs, &self.look.installed, window, cx);
        cx.set_global(SharedLook(self.look.prefs.clone()));
    }

    /// The terminal's font as the terminal view takes it.
    pub(super) fn terminal_font(&self) -> tandem_terminal::TerminalFont {
        terminal_font(&self.look.fonts)
    }

    /// Writes the appearance to the store when it differs from what the store holds. A
    /// failure shows an error and the next change tries again.
    pub(super) fn persist_look(&mut self, cx: &mut Context<Self>) {
        if self.look.prefs == self.look.saved {
            // Back at what the store holds, so picking the failed look again tries again.
            self.look.failed = None;
        }
        if !look_needs_save(
            &self.look.prefs,
            &self.look.saved,
            self.look.failed.as_ref(),
        ) {
            return;
        }
        let result = self
            .store
            .lock()
            .map_err(|_| anyhow!("Recovery store unavailable"))
            .and_then(|mut store| store.save_appearance_prefs(&self.look.prefs));
        match result {
            Ok(()) => {
                self.look.saved = self.look.prefs.clone();
                self.look.failed = None;
            }
            Err(error) => {
                self.look.failed = Some(self.look.prefs.clone());
                self.message(
                    format!("Could not save the appearance: {error:#}"),
                    true,
                    cx,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AreaFieldChange, BlurBackend, FieldChange, FontChange, adopted, area_family_entry,
        area_family_of_entry, area_ligature_choices, area_size_choices, blur_label, default_entry,
        default_size_choices, font_size_label, look_needs_save, opacity_label, shown_look,
        terminal_font, window_background, with_font_change, zoom_change,
    };
    use crate::appearance::PaletteLook;
    use crate::native_window::DisplayAccessibility;
    use crate::workspace::fonts::{FontArea, Fonts, features};
    use gpui_kit::WindowBackgroundAppearance;
    use tandem_core::appearance::{AppearancePrefs, AreaFont, DefaultFont, SYSTEM_FONT};

    fn area(area: FontArea, field: AreaFieldChange) -> FontChange {
        FontChange::Area { area, field }
    }

    #[test]
    fn a_failed_appearance_save_waits_for_the_next_change() {
        let saved = AppearancePrefs::default();
        let changed = AppearancePrefs {
            opacity: 80,
            ..saved.clone()
        };
        let next = AppearancePrefs {
            opacity: 70,
            ..saved.clone()
        };
        assert!(!look_needs_save(&saved, &saved, None));
        assert!(look_needs_save(&changed, &saved, None));
        // The save of `changed` failed: the ticks that follow do not try it again.
        assert!(!look_needs_save(&changed, &saved, Some(&changed)));
        assert!(look_needs_save(&next, &saved, Some(&changed)));
        // Going back to what the store holds needs no save.
        assert!(!look_needs_save(&saved, &saved, Some(&changed)));
    }

    #[test]
    fn the_terminal_takes_its_areas_family_size_and_ligature_setting() {
        let installed = ["FiraCode Nerd Font".to_owned(), "Menlo".to_owned()];
        let prefs = with_font_change(
            &AppearancePrefs::default(),
            area(FontArea::Terminal, AreaFieldChange::Ligatures(Some(false))),
        );
        let prefs = with_font_change(
            &prefs,
            area(FontArea::Terminal, AreaFieldChange::Size(Some(15.))),
        );
        let font = terminal_font(&Fonts::resolve(&prefs.fonts, &installed));
        assert_eq!(font.family.as_ref(), "FiraCode Nerd Font");
        assert_eq!(font.size, 15.);
        assert_eq!(font.features, features(false));
        let font = terminal_font(&Fonts::resolve(
            &AppearancePrefs::default().fonts,
            &installed,
        ));
        assert_eq!(font.features, features(true));
    }

    #[test]
    fn a_default_change_sets_one_value_of_the_text_or_the_code_default() {
        let prefs = AppearancePrefs::default();
        let changed = with_font_change(
            &prefs,
            FontChange::Default {
                code: true,
                field: FieldChange::Family("Menlo".into()),
            },
        );
        let mut expected = prefs.clone();
        expected.fonts.code.family = "Menlo".into();
        assert_eq!(changed, expected);

        let changed = with_font_change(
            &prefs,
            FontChange::Default {
                code: false,
                field: FieldChange::Size(15.),
            },
        );
        let mut expected = prefs.clone();
        expected.fonts.text.size = 15.;
        assert_eq!(changed, expected);

        let changed = with_font_change(
            &prefs,
            FontChange::Default {
                code: false,
                field: FieldChange::Ligatures(false),
            },
        );
        let mut expected = prefs.clone();
        expected.fonts.text.ligatures = false;
        assert_eq!(changed, expected);
    }

    #[test]
    fn a_default_keeps_its_own_family_when_given_a_blank_one_and_its_size_inside_the_limits() {
        let mut prefs = AppearancePrefs::default();
        prefs.fonts.text.family = "Helvetica".into();
        prefs.fonts.code.family = "Menlo".into();
        let blank = |code| FontChange::Default {
            code,
            field: FieldChange::Family(" ".into()),
        };
        assert_eq!(
            with_font_change(&prefs, blank(true)).fonts.code,
            DefaultFont::code()
        );
        assert_eq!(
            with_font_change(&prefs, blank(false)).fonts.text,
            DefaultFont {
                family: SYSTEM_FONT.into(),
                ..DefaultFont::text()
            }
        );
        let size = |size| FontChange::Default {
            code: true,
            field: FieldChange::Size(size),
        };
        assert_eq!(with_font_change(&prefs, size(99.)).fonts.code.size, 30.);
        assert_eq!(with_font_change(&prefs, size(13.6)).fonts.code.size, 14.);
    }

    #[test]
    fn an_area_change_sets_or_clears_one_value_of_exactly_that_area() {
        let prefs = AppearancePrefs::default();
        for target in FontArea::ALL {
            let changed = with_font_change(
                &prefs,
                area(target, AreaFieldChange::Family(Some("Menlo".into()))),
            );
            let changed =
                with_font_change(&changed, area(target, AreaFieldChange::Size(Some(99.))));
            let changed = with_font_change(
                &changed,
                area(target, AreaFieldChange::Ligatures(Some(false))),
            );
            for other in FontArea::ALL {
                let expected = if other == target {
                    AreaFont {
                        family: Some("Menlo".into()),
                        size: Some(30.),
                        ligatures: Some(false),
                    }
                } else {
                    AreaFont::default()
                };
                assert_eq!(*changed.fonts.area(other), expected, "{target:?} {other:?}");
            }
            assert_eq!(changed.fonts.text, prefs.fonts.text);
            assert_eq!(changed.fonts.code, prefs.fonts.code);

            let cleared = with_font_change(&changed, area(target, AreaFieldChange::Size(None)));
            assert_eq!(cleared.fonts.area(target).size, None);
            assert_eq!(cleared.fonts.area(target).family.as_deref(), Some("Menlo"));
        }
    }

    #[test]
    fn a_blank_area_family_follows_the_default() {
        let mut prefs = AppearancePrefs::default();
        prefs.fonts.chat.family = Some("Menlo".into());
        let changed = with_font_change(
            &prefs,
            area(FontArea::Chat, AreaFieldChange::Family(Some("  ".into()))),
        );
        assert_eq!(changed.fonts.chat.family, None);
    }

    #[test]
    fn resetting_an_area_makes_it_follow_its_default_in_everything() {
        let mut prefs = AppearancePrefs::default();
        prefs.fonts.editor = AreaFont {
            family: Some("Menlo".into()),
            size: Some(16.),
            ligatures: Some(false),
        };
        prefs.fonts.terminal.size = Some(12.);
        let changed = with_font_change(&prefs, FontChange::ResetArea(FontArea::Editor));
        assert_eq!(changed.fonts.editor, AreaFont::default());
        assert_eq!(changed.fonts.terminal.size, Some(12.));
    }

    #[test]
    fn a_change_to_the_current_value_changes_nothing() {
        let mut prefs = AppearancePrefs::default();
        prefs.fonts.explorer.family = Some("Helvetica".into());
        prefs.fonts.terminal.size = Some(15.);
        for change in [
            area(
                FontArea::Explorer,
                AreaFieldChange::Family(Some("Helvetica".into())),
            ),
            area(FontArea::Terminal, AreaFieldChange::Size(Some(15.))),
            area(FontArea::Chat, AreaFieldChange::Ligatures(None)),
            FontChange::ResetArea(FontArea::Interface),
            FontChange::Default {
                code: true,
                field: FieldChange::Ligatures(true),
            },
        ] {
            assert_eq!(with_font_change(&prefs, change), prefs);
        }
    }

    #[test]
    fn zooming_back_to_the_code_defaults_size_makes_the_editor_follow_it_again() {
        let prefs = AppearancePrefs::default();
        let bigger = with_font_change(&prefs, zoom_change(&prefs.fonts, 1.));
        assert_eq!(bigger.fonts.editor.size, Some(14.));
        let back = with_font_change(&bigger, zoom_change(&bigger.fonts, -1.));
        assert_eq!(back.fonts.editor.size, None);
        assert_eq!(back, prefs);
    }

    #[test]
    fn zooming_moves_the_editor_one_pixel_from_the_size_it_has_now() {
        let mut prefs = AppearancePrefs::default();
        prefs.fonts.code.size = 15.;
        let smaller = with_font_change(&prefs, zoom_change(&prefs.fonts, -1.));
        assert_eq!(smaller.fonts.editor.size, Some(14.));

        prefs.fonts.editor.size = Some(16.);
        let smaller = with_font_change(&prefs, zoom_change(&prefs.fonts, -1.));
        assert_eq!(smaller.fonts.editor.size, None, "15 px is the code default");

        prefs.fonts.editor.size = Some(30.);
        assert_eq!(
            with_font_change(&prefs, zoom_change(&prefs.fonts, 1.)),
            prefs,
            "30 px is the largest size"
        );
    }

    #[test]
    fn an_areas_font_list_starts_with_a_default_entry_named_after_the_followed_family() {
        assert_eq!(
            default_entry("FiraCode Nerd Font"),
            "Default (FiraCode Nerd Font)"
        );
        assert_eq!(default_entry(SYSTEM_FONT), "Default (System Font)");
        assert_eq!(area_family_of_entry("Default (System Font)"), None);
        assert_eq!(area_family_of_entry("Menlo").as_deref(), Some("Menlo"));
        assert_eq!(
            area_family_of_entry("System Font").as_deref(),
            Some(SYSTEM_FONT)
        );

        let mut prefs = AppearancePrefs::default().fonts;
        prefs.chat.family = Some(SYSTEM_FONT.into());
        let entry = default_entry("FiraCode Nerd Font");
        assert_eq!(area_family_entry(&prefs, FontArea::Editor, &entry), entry);
        assert_eq!(
            area_family_entry(&prefs, FontArea::Chat, &entry),
            "System Font"
        );
    }

    #[test]
    fn a_font_size_shows_in_whole_pixels() {
        assert_eq!(font_size_label(14.), "14 px");
        assert_eq!(font_size_label(10.), "10 px");
        assert_eq!(font_size_label(30.), "30 px");
    }

    #[test]
    fn an_areas_size_menu_starts_with_its_default_then_lists_every_whole_size() {
        let choices = area_size_choices(14.);
        assert_eq!(choices.len(), 22);
        assert_eq!(choices[0], (None, "Default (14 px)".to_owned()));
        assert_eq!(choices[1], (Some(10.), "10 px".to_owned()));
        assert_eq!(choices[4], (Some(13.), "13 px".to_owned()));
        assert_eq!(choices[21], (Some(30.), "30 px".to_owned()));
    }

    #[test]
    fn a_defaults_size_menu_lists_every_whole_size() {
        let choices = default_size_choices();
        assert_eq!(choices.len(), 21);
        assert_eq!(choices[0], (10., "10 px".to_owned()));
        assert_eq!(choices[20], (30., "30 px".to_owned()));
    }

    #[test]
    fn an_areas_ligatures_menu_offers_its_default_then_on_and_off() {
        assert_eq!(
            area_ligature_choices(true),
            [
                (None, "Default (On)".to_owned()),
                (Some(true), "On".to_owned()),
                (Some(false), "Off".to_owned()),
            ]
        );
        assert_eq!(area_ligature_choices(false)[0].1, "Default (Off)");
    }

    #[test]
    fn opacity_shows_as_a_percentage() {
        assert_eq!(opacity_label(30), "30%");
        assert_eq!(opacity_label(100), "100%");
    }

    #[test]
    fn blur_shows_off_at_zero_and_the_strength_otherwise() {
        assert_eq!(blur_label(0), "Off");
        assert_eq!(blur_label(1), "1");
        assert_eq!(blur_label(100), "100");
    }

    #[test]
    fn the_window_servers_blur_always_uses_a_transparent_window() {
        for blur in [0, 1, 50, 100] {
            assert_eq!(
                window_background(BlurBackend::WindowServer, blur),
                WindowBackgroundAppearance::Transparent
            );
        }
    }

    #[test]
    fn a_shared_look_equal_to_the_one_on_screen_is_not_adopted() {
        let mut prefs = AppearancePrefs {
            opacity: 70,
            ..AppearancePrefs::default()
        };
        prefs.fonts.editor.size = Some(15.);
        assert_eq!(adopted(&prefs, &prefs.clone()), None);
    }

    #[test]
    fn a_shared_look_that_differs_is_adopted_whole() {
        let current = AppearancePrefs::default();
        let mut shared = current.clone();
        shared.opacity = 60;
        shared.blur = 0;
        shared.fonts.terminal.size = Some(16.);
        assert_eq!(adopted(&current, &shared), Some(shared.clone()));
        assert_eq!(adopted(&shared, &current), Some(current));
    }

    #[test]
    fn shown_look_follows_the_display_settings() {
        let prefs = AppearancePrefs {
            opacity: 40,
            blur: 80,
            ..AppearancePrefs::default()
        };
        assert_eq!(
            shown_look(&prefs, DisplayAccessibility::default()),
            (
                PaletteLook {
                    window_alpha: 0.4,
                    reduce_transparency: false,
                    increase_contrast: false,
                },
                80
            )
        );

        let (look, blur) = shown_look(
            &prefs,
            DisplayAccessibility {
                reduce_transparency: true,
                increase_contrast: false,
            },
        );
        assert_eq!(look.window_alpha, 1., "Reduce transparency: opaque");
        assert!(look.reduce_transparency);
        assert!(!look.increase_contrast);
        assert_eq!(blur, 0, "Reduce transparency: no blur");

        let (look, blur) = shown_look(
            &prefs,
            DisplayAccessibility {
                reduce_transparency: false,
                increase_contrast: true,
            },
        );
        assert_eq!(
            look.window_alpha, 0.4,
            "Increase contrast keeps the opacity"
        );
        assert!(look.increase_contrast);
        assert!(!look.reduce_transparency);
        assert_eq!(blur, 80, "Increase contrast keeps the blur");
    }

    #[test]
    fn the_built_in_blur_is_on_exactly_when_blur_is_on() {
        assert_eq!(
            window_background(BlurBackend::BuiltIn, 0),
            WindowBackgroundAppearance::Transparent
        );
        for blur in [1, 50, 100] {
            assert_eq!(
                window_background(BlurBackend::BuiltIn, blur),
                WindowBackgroundAppearance::Blurred
            );
        }
    }
}
