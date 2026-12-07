//! Application-owned semantic colors and fonts, reapplied after the toolkit loads a mode.
use crate::workspace::fonts::{Face, FaceStyle, Fonts};
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants};
use gpui_kit::component::highlighter::ThemeStyle;
use gpui_kit::component::{
    Icon, Selectable, Sizable, StyledExt, TITLE_BAR_HEIGHT, Theme, ThemeMode, ThemeStyled,
    ThemeTokens,
};
use gpui_kit::{
    App, BoxShadow, Div, Global, Hsla, IntoElement, ParentElement, SharedString, Subscription,
    Window, div, point, rgb,
};
use gpui_kit::{FontWeight, Styled, px};
use std::cell::Cell;
use std::sync::{Arc, LazyLock};

/// Pane widths include their separators. Keep the editor and terminal on the
/// same available-width calculation as the visible navigation panes.
#[derive(Clone, Copy, Debug)]
pub struct WorkspaceGeometry {
    pub sidebar: f32,
    pub utility: f32,
    pub content: f32,
}

impl WorkspaceGeometry {
    pub fn for_width(width: f32, utility_visible: bool) -> Self {
        let width = width.max(0.);
        let progress = ((width - 900.) / (1280. - 900.)).clamp(0., 1.);
        let sidebar = 210. + 40. * progress;
        let utility = if utility_visible {
            320. + 70. * progress
        } else {
            0.
        };
        Self {
            sidebar,
            utility,
            content: (width - sidebar - utility).max(0.),
        }
    }

    pub fn terminal_available_width(self) -> f32 {
        // The panel spans the editor column, which is inset only on a side with no pane
        // beside it (a shown pane's own inset already separates them). The panel has a 1 px
        // border; TerminalView keeps its own 8 px of padding on either side.
        let open_sides = [self.sidebar, self.utility]
            .into_iter()
            .filter(|width| *width <= 0.)
            .count();
        (self.content - open_sides as f32 * PANEL_INSET - 2. - 16.).max(0.)
    }
}

/// The smallest text Tandem draws, whatever the interface size.
pub const MIN_TEXT_SIZE: f32 = 10.;

/// The interface's text sizes, named by role and relative to the interface size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextRole {
    /// Captions and counts under a control: 2 px smaller.
    Caption,
    /// Secondary lines and metadata: 1 px smaller.
    Small,
    /// Body text.
    Body,
    /// A prominent line, such as an empty state's sentence: 1 px larger.
    Emphasis,
    /// A view's heading: 3 px larger.
    Title,
}

impl TextRole {
    /// How many pixels larger than the interface size this role's text is (smaller when
    /// negative).
    pub fn delta(self) -> f32 {
        match self {
            TextRole::Caption => -2.,
            TextRole::Small => -1.,
            TextRole::Body => 0.,
            TextRole::Emphasis => 1.,
            TextRole::Title => 3.,
        }
    }
}

/// Pure: the pixel size of `role` text for an interface size of `size`, never under
/// `MIN_TEXT_SIZE`.
pub fn role_size(role: TextRole, size: f32) -> f32 {
    (size + role.delta()).max(MIN_TEXT_SIZE)
}

/// Pure: the height of a file tree or outline row for text of `size` pixels: 1.7 lines,
/// and never under 24 px.
pub fn tree_row_height(size: f32) -> f32 {
    (size * 1.7).round().max(24.)
}

/// Text in the interface face at `role`'s size.
pub fn interface_text(role: TextRole, cx: &App) -> Div {
    let face = &ui_fonts(cx).interface;
    div().face_sized(face, role_size(role, face.size))
}

/// The height of a row that is `base` pixels high with the default 13 px text and grows
/// pixel for pixel with text of `size` pixels, so larger text never overflows it.
pub fn row_height(base: f32, size: f32) -> f32 {
    (base + size - 13.).max(base)
}

/// The height of the command center in the title bar and the size of its text, for
/// interface text of `size` pixels: 24 px with 12 px text at 13 px, both growing pixel for
/// pixel with the interface until the command center is 4 px shorter than the toolkit's
/// fixed title bar. Past that both stay put, so the text keeps 6 px above and below it.
pub fn command_center_size(size: f32) -> (f32, f32) {
    let height = row_height(24., size).min(f32::from(TITLE_BAR_HEIGHT) - 4.);
    (height, (size - 1.).min(height - 12.))
}

/// The size of code in a card over the editor (completion details, signature help, the
/// hover card): one pixel smaller than the `editor`'s text, and never under 10 px.
pub fn popup_code_size(editor: &Face) -> f32 {
    (editor.size - 1.).max(10.)
}

/// The line height of prose of `size` pixels in a card over the editor: 19 px at 13 px.
pub fn card_line_height(size: f32) -> f32 {
    (size * 19. / 13.).round()
}

/// Pure: `rems` at a rem of `rem` pixels, in pixels, for a toolkit setting that takes
/// pixels but should grow with the interface: 13.75 rem is 220 px at the default 16 px rem.
pub fn rem_px(rems: f32, rem: f32) -> f32 {
    rems * rem
}

/// Toolkit buttons retain their keyboard/accessibility behavior; a child label
/// in the interface face keeps chrome type independent of the toolkit's spacing basis.
pub fn compact_button(button: Button, label: impl Into<SharedString>, cx: &App) -> Button {
    compact_button_in(button, label, &ui_fonts(cx).interface)
}

/// A `compact_button` with its label in `face`, for a pane drawn in an area's own font.
pub fn compact_button_in(button: Button, label: impl Into<SharedString>, face: &Face) -> Button {
    let label = label.into();
    button
        .small()
        .h(px(row_height(28., face.size)))
        .rounded(px(RADIUS_CONTROL))
        .accessibility_label(label.clone())
        .child(div().face(face).child(label))
}

/// Long paths stay visible and retain their complete accessible name.
pub fn path_button(button: Button, label: impl Into<SharedString>, cx: &App) -> Button {
    path_button_in(button, label, &ui_fonts(cx).interface)
}

/// A `path_button` with its label in `face`, for a pane drawn in an area's own font.
pub fn path_button_in(button: Button, label: impl Into<SharedString>, face: &Face) -> Button {
    let label = label.into();
    button
        .small()
        .h_auto()
        .min_h(px(28.))
        .py_1()
        .w_full()
        .min_w_0()
        .justify_start()
        .rounded(px(RADIUS_CONTROL))
        .accessibility_label(label.clone())
        .child(
            div()
                .face(face)
                .w_full()
                .min_w_0()
                .whitespace_normal()
                .child(label),
        )
}

/// One row of the file tree: a single line that is cut off with an ellipsis, in the
/// explorer's `face`, behind its icons.
pub fn tree_button(
    button: Button,
    icons: Vec<Icon>,
    label: impl Into<SharedString>,
    face: &Face,
) -> Button {
    let label = label.into();
    button
        .small()
        .h(px(tree_row_height(face.size)))
        .w_full()
        .min_w_0()
        .justify_start()
        .rounded(px(RADIUS_CONTROL))
        .accessibility_label(label.clone())
        .child(
            div()
                .h_flex()
                .items_center()
                .gap_1()
                .w_full()
                .min_w_0()
                .children(icons.into_iter().map(|icon| icon.xsmall()))
                .child(div().min_w_0().truncate().face(face).child(label)),
        )
}

/// Content-sized actions keep their label on one line: a label wider than the space it
/// has ends in "…".
pub fn truncating_button(button: Button, label: impl Into<SharedString>, cx: &App) -> Button {
    let label = label.into();
    button
        .small()
        .h_auto()
        .min_h(px(28.))
        .max_w_full()
        .min_w_0()
        .py_1()
        .rounded(px(RADIUS_CONTROL))
        .accessibility_label(label.clone())
        .child(
            interface_text(TextRole::Body, cx)
                .min_w_0()
                .truncate()
                .child(label),
        )
}

/// Shared utility-panel typography and spacing: prose one pixel larger than the
/// interface's. Content stays opaque beneath the independently tinted navigation header.
pub fn panel_body(cx: &App) -> Div {
    let p = palette(Theme::global(cx).mode);
    let size = ui_fonts(cx).interface.size + 1.;
    interface_text(TextRole::Emphasis, cx)
        .flex()
        .flex_col()
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .gap_3()
        .line_height(px((size * 1.43).round()))
        .text_color(p.foreground)
        .whitespace_normal()
}

/// A panel's heading: three pixels larger than the interface's text.
pub fn panel_heading(content: impl IntoElement, cx: &App) -> Div {
    interface_text(TextRole::Title, cx)
        .min_w_0()
        .font_weight(FontWeight::SEMIBOLD)
        .child(content)
}

/// Secondary text of a panel: one pixel smaller than the interface's.
pub fn panel_metadata(content: impl IntoElement, cx: &App) -> Div {
    interface_text(TextRole::Small, cx)
        .min_w_0()
        .text_color(palette(Theme::global(cx).mode).secondary_foreground)
        .child(content)
}

pub fn panel_warning(content: impl IntoElement, cx: &App) -> Div {
    let p = palette(Theme::global(cx).mode);
    solid_section(div(), cx)
        .min_w_0()
        .p_3()
        .bg(p.warning_surface)
        .text_color(p.warning)
        .child(content)
}

pub fn panel_error(content: impl IntoElement, cx: &App) -> Div {
    let p = palette(Theme::global(cx).mode);
    solid_section(div(), cx)
        .min_w_0()
        .p_3()
        .bg(p.error_surface)
        .text_color(p.error)
        .child(content)
}

/// Code and paths retain their exact text and can be scrolled horizontally. They are in
/// the code default's family and features, one pixel smaller than the interface's text.
pub fn panel_code<T: Styled>(element: T, cx: &App) -> T {
    let fonts = ui_fonts(cx);
    let size = fonts.interface.size - 1.;
    solid_section(element, cx)
        .bg(palette(Theme::global(cx).mode).content)
        .min_w_0()
        .p_3()
        .face_sized(&fonts.code, size)
        .line_height(px((size * 1.5).round()))
        .text_color(palette(Theme::global(cx).mode).foreground)
}

/// A floating glass panel: a rounded, softly lit card over the window's chrome tint.
/// Clipping is rectangular, so its children must not paint a background of their own
/// in its corners.
pub fn glass_panel(cx: &App) -> Div {
    let p = palette(Theme::global(cx).mode);
    div()
        .v_flex()
        .min_w_0()
        .min_h_0()
        .overflow_hidden()
        .rounded(px(RADIUS_PANEL))
        .border_1()
        .border_color(p.glass_border)
        .bg(p.glass)
        .shadow(vec![BoxShadow {
            color: p.glass_shadow,
            offset: point(px(0.), px(4.)),
            blur_radius: px(16.),
            spread_radius: px(0.),
            inset: false,
        }])
}

/// The surface of a card anchored over other content (completion list and its details,
/// rename box, signature help, hover card, code-part explanation, usage-ring card): the
/// toolkit's popover fill, ring edge and shadow (`ThemeStyled::popover_style`), with
/// corners of `radius` pixels.
pub fn popup_surface<E: Styled>(element: E, radius: f32, cx: &App) -> E {
    element.popover_style(cx).rounded(px(radius))
}

/// The corners of chips and of rows inside a card or popup.
pub const RADIUS_SMALL: f32 = 4.;
/// The corner radius of controls: buttons, inputs, tooltips and menu rows.
pub const RADIUS_CONTROL: f32 = 8.;
/// The corner radius of cards: chat cards, dialogs, the command center's list and menus.
pub const RADIUS_CARD: f32 = 12.;
/// The corner radius of the floating glass panels: the file tree, the chat, the editor and
/// the panel below the editor.
pub const RADIUS_PANEL: f32 = 14.;
/// The corner radius of what fills a glass panel's corner and paints its own background,
/// like the code editor: the panel's radius less its 1 px border, so the curves stay
/// parallel.
pub const RADIUS_PANEL_INNER: f32 = RADIUS_PANEL - 1.;
/// How far square-cornered content must stay from a glass panel's inner edges to clear
/// the corner's curve, like the code editor's line-number gutter: at least
/// `RADIUS_PANEL_INNER × (1 − 1/√2)`.
pub const PANEL_CORNER_INSET: f32 = 4.;
/// The gap between a glass panel and the window's edge or the next panel.
pub const PANEL_INSET: f32 = 6.;

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub content: Hsla,
    pub surface: Hsla,
    pub chrome: Hsla,
    /// The fill of a floating glass panel. It is always painted over `chrome`.
    pub glass: Hsla,
    /// The hairline that catches the light around a glass panel.
    pub glass_border: Hsla,
    /// The colour of the soft shadow under a glass panel.
    pub glass_shadow: Hsla,
    pub foreground: Hsla,
    pub secondary_foreground: Hsla,
    pub border: Hsla,
    /// The edge of a control the user operates (text fields, switch tracks, scroll bar
    /// thumbs): 3:1 or more against content, surface, the selected fill and the glass
    /// panels. `border` stays for hairlines between areas.
    pub control_edge: Hsla,
    pub accent: Hsla,
    pub focus: Hsla,
    pub accent_foreground: Hsla,
    pub selected: Hsla,
    pub selected_foreground: Hsla,
    /// The background of selected text: stronger than `selected` so it shows on `content`.
    pub selection: Hsla,
    pub error: Hsla,
    pub error_surface: Hsla,
    pub warning: Hsla,
    pub warning_surface: Hsla,
    pub success: Hsla,
    pub success_surface: Hsla,
}

/// How the palette is shown on screen. The default is the palette as designed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaletteLook {
    /// The window opacity as an alpha, 0.3 to 1.0 (`tandem_core::appearance::window_alpha`).
    /// Backgrounds take it; text, icons and borders do not.
    pub window_alpha: f32,
    /// macOS Reduce transparency is on: every background is opaque, whatever `window_alpha`.
    pub reduce_transparency: bool,
    /// macOS Increase contrast is on: borders and secondary text are a step stronger.
    pub increase_contrast: bool,
}

impl Default for PaletteLook {
    fn default() -> Self {
        Self {
            window_alpha: 1.,
            reduce_transparency: false,
            increase_contrast: false,
        }
    }
}

thread_local! {
    /// The look on screen. GPUI draws on the main thread only, so every `palette` call
    /// reads the look `set_palette_look` last set there.
    static PALETTE_LOOK: Cell<PaletteLook> = Cell::new(PaletteLook::default());
}

/// The palette on screen: the designed palette for `mode`, shown with the look
/// `set_palette_look` last set.
pub fn palette(mode: ThemeMode) -> Palette {
    palette_with(mode, PALETTE_LOOK.with(Cell::get))
}

/// Pure: the designed palette for `mode` shown with `look`. The window opacity fades the
/// backgrounds (`content`, `surface`, `chrome` and `glass`, and so `hover()` and
/// `pressed()`, which keep `surface`'s alpha); text, icons, borders and the fills drawn
/// on the backgrounds stay as designed.
///
/// Increase contrast gives the hairlines between areas the control edge, makes secondary
/// text reach 7:1 and the glass panels' border stronger. Reduce transparency makes every
/// background opaque instead of fading it: the chrome loses its tint's alpha and the glass
/// is the glass composited over it.
pub fn palette_with(mode: ThemeMode, look: PaletteLook) -> Palette {
    let mut p = designed(mode);
    if look.increase_contrast {
        p.border = p.control_edge;
        p.secondary_foreground = if mode.is_dark() {
            rgb(0xC2C2C2)
        } else {
            rgb(0x3D3D3D)
        }
        .into();
        p.glass_border = p.glass_border.alpha(0.30);
    }
    if look.reduce_transparency {
        p.chrome = p.chrome.alpha(1.);
        p.glass = p.chrome.blend(p.glass);
    } else {
        let alpha = look.window_alpha.clamp(0., 1.);
        for background in [&mut p.content, &mut p.surface, &mut p.chrome, &mut p.glass] {
            background.a *= alpha;
        }
    }
    p
}

/// Shows the palette with `look` in every window: the toolkit's theme takes it, and the
/// windows are drawn again. Nothing happens when `look` is already on screen.
pub fn set_palette_look(look: PaletteLook, cx: &mut App) {
    if PALETTE_LOOK.with(|cell| cell.replace(look)) != look {
        apply_palette(cx);
        cx.refresh_windows();
    }
}

/// The palette as designed, at full opacity.
fn designed(mode: ThemeMode) -> Palette {
    if mode.is_dark() {
        Palette {
            content: rgb(0x161616).into(),
            surface: rgb(0x1E1E1E).into(),
            chrome: Hsla::from(rgb(0x121212)).alpha(0.88),
            glass: Hsla::from(rgb(0x1E1E1E)).alpha(0.60),
            glass_border: Hsla::white().alpha(0.10),
            glass_shadow: Hsla::black().alpha(0.40),
            foreground: rgb(0xEDEDED).into(),
            // 4.6:1 even as a placeholder on a text field over the brightest glass: the
            // toolkit's dark field fill is `control_edge` at 30%.
            secondary_foreground: rgb(0xABABAB).into(),
            border: rgb(0x343434).into(),
            control_edge: rgb(0x7A7A7A).into(),
            accent: rgb(0xE6E6E6).into(),
            focus: rgb(0xFFFFFF).into(),
            accent_foreground: rgb(0x111111).into(),
            selected: rgb(0x2E2E2E).into(),
            selected_foreground: rgb(0xFFFFFF).into(),
            selection: rgb(0x3D3D3D).into(),
            error: rgb(0xFF9AA7).into(),
            error_surface: rgb(0x3B262C).into(),
            warning: rgb(0xF1C36B).into(),
            warning_surface: rgb(0x3C3323).into(),
            success: rgb(0x8CD6AF).into(),
            success_surface: rgb(0x253A30).into(),
        }
    } else {
        Palette {
            content: rgb(0xFAFAFA).into(),
            surface: rgb(0xFFFFFF).into(),
            chrome: Hsla::from(rgb(0xF2F2F2)).alpha(0.86),
            glass: Hsla::from(rgb(0xFFFFFF)).alpha(0.60),
            glass_border: Hsla::black().alpha(0.10),
            glass_shadow: Hsla::black().alpha(0.12),
            foreground: rgb(0x1A1A1A).into(),
            // 4.7:1 even over the darkest composited light chrome.
            secondary_foreground: rgb(0x575757).into(),
            border: rgb(0xDADADA).into(),
            control_edge: rgb(0x808080).into(),
            accent: rgb(0x1A1A1A).into(),
            // The toolkit paints its outside focus band at 50% opacity.
            focus: rgb(0x000000).into(),
            accent_foreground: rgb(0xFFFFFF).into(),
            selected: rgb(0xE8E8E8).into(),
            selected_foreground: rgb(0x111111).into(),
            selection: rgb(0xD4D4D4).into(),
            error: rgb(0xB42332).into(),
            error_surface: rgb(0xFBECEF).into(),
            warning: rgb(0x805400).into(),
            warning_surface: rgb(0xFFF4D6).into(),
            success: rgb(0x246542).into(),
            success_surface: rgb(0xE8F5ED).into(),
        }
    }
}

pub fn apply(window: &mut Window, cx: &mut App) {
    Theme::sync_system_appearance(Some(window), cx);
    apply_palette(cx);
}

pub fn install(window: &mut Window, cx: &mut App) -> Subscription {
    apply(window, cx);
    window.observe_window_appearance(apply)
}

/// The fonts on screen, for everything that draws text.
struct UiFonts(Fonts);

impl Global for UiFonts {}

/// The fonts before `set_fonts` is first called.
static DEFAULT_FONTS: LazyLock<Fonts> = LazyLock::new(Fonts::default);

/// The fonts on screen: what `set_fonts` last set, or the default fonts before that.
pub fn ui_fonts(cx: &App) -> &Fonts {
    cx.try_global::<UiFonts>()
        .map_or(&*DEFAULT_FONTS, |fonts| &fonts.0)
}

/// Makes `fonts` the fonts of everything Tandem and the toolkit draw.
pub fn set_fonts(cx: &mut App, fonts: &Fonts) {
    cx.set_global(UiFonts(fonts.clone()));
    apply_palette(cx);
}

fn apply_palette(cx: &mut App) {
    let fonts = ui_fonts(cx).clone();
    Theme::update(cx, |theme| {
        project(theme);
        project_fonts(theme, &fonts);
    });
}

/// The toolkit's base size (its rem) for an interface font of `size` pixels: 16 at the
/// default 13, so the toolkit's own text (menus, tooltips, lists, dialogs) and spacing
/// scale with the interface font.
fn rem_size(size: f32) -> f32 {
    size * 16. / 13.
}

/// Pure: the toolkit draws its text in the interface font and its code in the code default.
///
/// The theme has no font features, so the interface's ligature setting reaches toolkit
/// text only by inheritance: menus and popovers inherit it from where they are declared.
/// Toolkit limits: the tooltips of toolkit controls (`Button::tooltip`) are drawn at the
/// window's root and cannot be styled, so they keep the family's own features; the
/// editor's find panel is in the interface family but inherits the editor's features.
/// Tooltips Tandem builds itself (`Tooltip::new`) and its dialogs, which are drawn outside
/// the workspace, set the interface's features explicitly.
fn project_fonts(theme: &mut Theme, fonts: &Fonts) {
    theme.font_family = fonts.interface.family.clone();
    theme.font_size = px(rem_size(fonts.interface.size));
    theme.mono_font_family = fonts.code.family.clone();
    theme.mono_font_size = px(fonts.code.size);
}

impl Palette {
    pub fn hover(self) -> Hsla {
        self.surface.blend(self.selected.alpha(0.45))
    }

    pub fn pressed(self) -> Hsla {
        self.surface.blend(self.selected.alpha(0.75))
    }

    /// The hover step of a primary action: the fill moves toward its label colour, so the
    /// step shows on both looks.
    pub fn accent_hover(self) -> Hsla {
        self.accent.blend(self.accent_foreground.alpha(0.12))
    }

    /// The pressed step of a primary action: a step further toward its label colour than
    /// `accent_hover`, so it shows on both looks.
    pub fn accent_pressed(self) -> Hsla {
        self.accent.blend(self.accent_foreground.alpha(0.22))
    }

    /// Keep a solid fallback on backends without the native macOS material.
    pub fn chrome(self) -> Hsla {
        if cfg!(target_os = "macos") {
            self.chrome
        } else {
            self.surface
        }
    }
}

/// Pure presentation projection; production always invokes it via Theme::update
/// after sync_system_appearance has loaded that mode's toolkit/syntax theme. The fonts
/// are `project_fonts`'.
fn project(theme: &mut Theme) {
    let p = palette(theme.mode);
    theme.radius = px(RADIUS_CONTROL);
    theme.radius_lg = px(RADIUS_CARD);
    theme.focus_ring = true;

    theme.background = p.content;
    theme.foreground = p.foreground;
    theme.border = p.border;
    theme.input = p.control_edge;
    theme.ring = p.focus;
    theme.drag_border = p.accent;
    theme.caret = p.accent;
    theme.popover = p.surface;
    theme.popover_foreground = p.foreground;
    theme.accordion = p.surface;
    theme.group_box = p.surface;
    theme.group_box_foreground = p.foreground;
    theme.muted = p.hover();
    theme.muted_foreground = p.secondary_foreground;
    theme.accent = p.selected;
    theme.accent_foreground = p.selected_foreground;
    theme.selection = p.selection;
    theme.primary = p.accent;
    theme.primary_hover = p.accent_hover();
    theme.primary_active = p.accent_pressed();
    theme.primary_foreground = p.accent_foreground;
    theme.secondary = p.surface;
    theme.secondary_hover = p.hover();
    theme.secondary_active = p.pressed();
    theme.secondary_foreground = p.foreground;
    theme.link = p.accent;
    theme.link_hover = p.accent_hover();
    theme.link_active = p.accent_pressed();

    theme.button = p.surface;
    theme.button_hover = p.hover();
    theme.button_active = p.pressed();
    theme.button_foreground = p.foreground;
    theme.button_primary = p.accent;
    theme.button_primary_hover = p.accent_hover();
    theme.button_primary_active = p.accent_pressed();
    theme.button_primary_foreground = p.accent_foreground;
    theme.button_secondary = p.surface;
    theme.button_secondary_hover = p.hover();
    theme.button_secondary_active = p.pressed();
    theme.button_secondary_foreground = p.foreground;

    theme.danger = p.error_surface;
    theme.danger_foreground = p.error;
    theme.danger_hover = p.error_surface.blend(p.error.alpha(0.08));
    theme.danger_active = p.error_surface.blend(p.error.alpha(0.14));
    theme.button_danger = theme.danger;
    theme.button_danger_hover = theme.danger_hover;
    theme.button_danger_active = theme.danger_active;
    theme.button_danger_foreground = p.error;
    theme.warning = p.warning_surface;
    theme.warning_foreground = p.warning;
    theme.warning_hover = p.warning_surface.blend(p.warning.alpha(0.08));
    theme.warning_active = p.warning_surface.blend(p.warning.alpha(0.14));
    theme.button_warning = theme.warning;
    theme.button_warning_hover = theme.warning_hover;
    theme.button_warning_active = theme.warning_active;
    theme.button_warning_foreground = p.warning;
    theme.success = p.success_surface;
    theme.success_foreground = p.success;
    theme.success_hover = p.success_surface.blend(p.success.alpha(0.08));
    theme.success_active = p.success_surface.blend(p.success.alpha(0.14));
    theme.button_success = theme.success;
    theme.button_success_hover = theme.success_hover;
    theme.button_success_active = theme.success_active;
    theme.button_success_foreground = p.success;
    theme.info = p.selected;
    theme.info_foreground = p.selected_foreground;
    theme.info_hover = p.hover();
    theme.info_active = p.pressed();
    theme.button_info = theme.info;
    theme.button_info_hover = theme.info_hover;
    theme.button_info_active = theme.info_active;
    theme.button_info_foreground = p.selected_foreground;
    theme.red = p.error;
    theme.yellow = p.warning;
    theme.green = p.success;
    theme.blue = p.accent;

    theme.sidebar = p.surface;
    theme.sidebar_foreground = p.foreground;
    theme.sidebar_border = p.border;
    theme.sidebar_accent = p.selected;
    theme.sidebar_accent_foreground = p.selected_foreground;
    theme.sidebar_primary = p.selected;
    theme.sidebar_primary_foreground = p.selected_foreground;
    theme.colors.list = p.surface;
    theme.list_head = p.surface;
    theme.list_even = p.content;
    theme.list_hover = p.hover();
    theme.list_active = p.selected;
    theme.list_active_border = p.accent;
    theme.tab = p.surface;
    theme.tab_foreground = p.secondary_foreground;
    theme.tab_active = p.selected;
    theme.tab_active_foreground = p.selected_foreground;
    theme.tab_bar = p.surface;
    theme.tab_bar_segmented = p.content;
    theme.title_bar = p.chrome();
    theme.title_bar_border = p.border;
    theme.status_bar = p.content;
    theme.status_bar_border = p.border;

    let highlight = Arc::make_mut(&mut theme.highlight_theme);
    highlight.style.editor_background = Some(p.content);
    highlight.style.editor_gutter_background = Some(p.content);
    highlight.style.editor_foreground = Some(p.foreground);
    highlight.style.editor_line_number = Some(p.secondary_foreground);
    highlight.style.editor_active_line_number = Some(p.foreground);
    highlight.style.editor_active_line = Some(p.hover());
    // The toolkit's default themes draw these tokens below 4.5:1 on the content, the
    // surface, a selection or the active line.
    let s = &mut highlight.style.syntax;
    match theme.mode {
        ThemeMode::Light => {
            recolor(&mut s.attribute, 0x6D5824);
            for t in [&mut s.boolean, &mut s.constant, &mut s.variable_special] {
                recolor(t, 0xB9060A);
            }
            for t in [&mut s.comment, &mut s.comment_doc] {
                recolor(t, 0x0059B2);
            }
            recolor(&mut s.link_uri, 0x545A74);
            for t in [&mut s.string_special, &mut s.string_special_symbol] {
                recolor(t, 0xB41B06);
            }
            for t in [&mut s.text_literal, &mut s.text_code_span, &mut s.type_] {
                recolor(t, 0x6C40BC);
            }
        }
        ThemeMode::Dark => {
            for t in [&mut s.boolean, &mut s.constant, &mut s.number, &mut s.title] {
                recolor(t, 0xCEA20A);
            }
            for t in [&mut s.comment, &mut s.comment_doc] {
                recolor(t, 0xA8A8A8);
            }
            for t in [&mut s.link_text, &mut s.tag, &mut s.variable_special] {
                recolor(t, 0x5FACFF);
            }
        }
    }
    theme.switch = p.control_edge;
    theme.scrollbar_thumb = p.control_edge;
    theme.scrollbar_thumb_hover = p.secondary_foreground;
    // Application colors are solid. Set the tokens as well so a same-valued
    // color cannot accidentally retain a gradient from a toolkit reload.
    theme.tokens = ThemeTokens::from(theme.colors);
}

/// Recolours one syntax token, keeping its font style and weight. The fields of
/// `ThemeStyle` are private, so the style goes through its serde form.
fn recolor(style: &mut Option<ThemeStyle>, hex: u32) {
    let mut value = style
        .as_ref()
        .and_then(|style| serde_json::to_value(style).ok())
        .filter(serde_json::Value::is_object)
        .unwrap_or_else(|| serde_json::json!({}));
    value["color"] = serde_json::json!(format!("#{hex:06X}"));
    if let Ok(recolored) = serde_json::from_value(value) {
        *style = Some(recolored);
    }
}

/// The second cue of a selected row or tab, beside its fill: the text colour and weight.
/// Selected text is the selected foreground in semibold; other rows are secondary.
pub fn selected_text(selected: bool, p: &Palette) -> (Hsla, FontWeight) {
    if selected {
        (p.selected_foreground, FontWeight::SEMIBOLD)
    } else {
        (p.secondary_foreground, FontWeight::NORMAL)
    }
}

/// Style an existing navigation action without changing its label or handler. A selected
/// one has the stronger `selection` fill and the text of `selected_text`.
pub fn navigation_button(button: Button, selected: bool, cx: &App) -> Button {
    let p = palette(Theme::global(cx).mode);
    let (foreground, weight) = selected_text(selected, &p);
    button
        .custom(
            ButtonCustomVariant::new(cx)
                .color(if selected {
                    p.selection
                } else {
                    Hsla::transparent_black()
                })
                .foreground(foreground)
                .hover(if selected { p.selection } else { p.hover() })
                .active(if selected { p.selection } else { p.pressed() }),
        )
        .selected(selected)
        .rounded(px(RADIUS_CONTROL))
        .font_weight(weight)
}

/// Give an existing section a solid, readable surface.
#[allow(dead_code)]
pub fn solid_section<T: Styled>(element: T, cx: &App) -> T {
    let p = palette(Theme::global(cx).mode);
    element
        .bg(p.surface)
        .border_color(p.border)
        .rounded(px(RADIUS_CARD))
}

#[cfg(test)]
mod tests;
