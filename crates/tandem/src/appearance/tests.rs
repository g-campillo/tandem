use super::{
    PANEL_CORNER_INSET, PaletteLook, RADIUS_PANEL_INNER, TextRole, WorkspaceGeometry,
    card_line_height, command_center_size, palette, palette_with, popup_code_size, project,
    project_fonts, recolor, rem_px, rem_size, role_size, row_height, selected_text,
    tree_row_height,
};
use crate::workspace::fonts::{Face, Fonts, features};
use gpui_kit::component::highlighter::{HighlightTheme, SyntaxColors, ThemeStyle};
use gpui_kit::component::{Theme, ThemeConfig, ThemeMode};
use gpui_kit::{FontStyle, FontWeight, HighlightStyle, Hsla, Rgba, WindowAppearance, px, rgb};
use std::rc::Rc;

#[test]
fn appearance_workspace_geometry_interpolates_and_clamps_panes() {
    for (width, sidebar, utility) in [
        (900., 210., 320.),
        (1090., 230., 355.),
        (1280., 250., 390.),
        (1600., 250., 390.),
    ] {
        let shown = WorkspaceGeometry::for_width(width, true);
        assert_eq!(shown.sidebar, sidebar);
        assert_eq!(shown.utility, utility);
        assert_eq!(shown.content, width - sidebar - utility);
        assert!(
            shown.content >= 360.,
            "the minimum window keeps a useful editor"
        );

        let hidden = WorkspaceGeometry::for_width(width, false);
        assert_eq!(hidden.sidebar, sidebar);
        assert_eq!(hidden.utility, 0.);
        assert_eq!(hidden.content, shown.content + utility);
    }
}

#[test]
fn appearance_corner_inset_keeps_square_content_inside_the_panels_curve() {
    let needed = RADIUS_PANEL_INNER * (1. - std::f32::consts::FRAC_1_SQRT_2);
    assert!(
        PANEL_CORNER_INSET >= needed,
        "{PANEL_CORNER_INSET} < {needed}"
    );
}

#[test]
fn appearance_workspace_geometry_keeps_terminal_width_inside_content() {
    for width in [-10., 0., 400., 900., 1090., 1280., 1600.] {
        for visible in [false, true] {
            let geometry = WorkspaceGeometry::for_width(width, visible);
            assert!(geometry.content >= 0.);
            assert!(geometry.terminal_available_width() >= 0.);
            assert!(geometry.terminal_available_width() <= geometry.content);
            // The editor column is inset beside the window's edge where the chat is hidden;
            // the shown file tree's own inset separates it on the other side.
            let inset = if visible { 0. } else { 6. };
            assert_eq!(
                geometry.terminal_available_width(),
                (geometry.content - inset - 18.).max(0.),
                "terminal columns exclude the column's inset, the panel's border and the 8px padding on each side"
            );
        }
    }
    let narrow = WorkspaceGeometry::for_width(900., true);
    let wide = WorkspaceGeometry::for_width(1280., true);
    assert_eq!(
        (narrow.terminal_available_width() / 7.3).max(40.) as u16,
        48
    );
    assert_eq!((wide.terminal_available_width() / 7.3).max(40.) as u16, 85);
}

fn assert_projection(theme: &Theme, mode: ThemeMode) {
    let p = palette(mode);
    assert_eq!(theme.mode, mode);
    assert_eq!(theme.background, p.content);
    assert_eq!(theme.foreground, p.foreground);
    assert_eq!(theme.muted_foreground, p.secondary_foreground);
    assert_eq!(theme.primary, p.accent);
    assert_eq!(theme.primary_foreground, p.accent_foreground);
    assert_eq!(theme.radius, px(8.));
    assert_eq!(theme.radius_lg, px(12.));
    assert_eq!(theme.selection, p.selection);
    assert_eq!(theme.input, p.control_edge);
    assert_eq!(theme.switch, p.control_edge);
    assert_eq!(theme.scrollbar_thumb, p.control_edge);
    assert_eq!(theme.scrollbar_thumb_hover, p.secondary_foreground);
    assert_eq!(theme.tokens.background.color, theme.background);
    assert_eq!(theme.tokens.background.background, p.content.into());
    assert_eq!(theme.tokens.button_primary.color, p.accent);
    assert_eq!(theme.tokens.popover.color, p.surface);
    let semantic = theme.semantic_tokens();
    assert_eq!(semantic.colors.background, p.content);
    assert_eq!(semantic.colors.surface, p.surface);
    assert_eq!(semantic.colors.ring, p.focus);
    assert_eq!(semantic.radius.md, theme.radius);
    for color in [
        theme.background,
        theme.popover,
        theme.highlight_theme.style.editor_background.unwrap(),
        theme
            .highlight_theme
            .style
            .editor_gutter_background
            .unwrap(),
    ] {
        assert_eq!(color.a, 1., "text-heavy surfaces must stay opaque");
    }
}

/// The colour a syntax token draws in, if it sets one.
fn syntax_color(style: Option<ThemeStyle>) -> Option<Hsla> {
    style
        .map(HighlightStyle::from)
        .and_then(|style| style.color)
}

/// A token Tandem recolours (the comment) has Tandem's colour, and one it leaves alone (the
/// keyword) keeps the toolkit's.
fn assert_syntax_projection(projected: &SyntaxColors, toolkit: &SyntaxColors, mode: ThemeMode) {
    let comment = if mode.is_dark() { 0xA8A8A8 } else { 0x0059B2 };
    assert_eq!(
        syntax_color(projected.comment),
        Some(Hsla::from(rgb(comment))),
        "{mode:?} comment"
    );
    assert_eq!(projected.keyword, toolkit.keyword, "{mode:?} keyword");
}

fn reload(theme: &mut Theme, mode: ThemeMode) {
    let config: ThemeConfig = serde_json::from_value(serde_json::json!({
        "name": "Simulated system mode",
        "mode": mode,
        "radius": 2,
        "radius_lg": 4,
    }))
    .unwrap();
    theme.apply_config(&Rc::new(config));
    theme.highlight_theme = if mode.is_dark() {
        HighlightTheme::default_dark()
    } else {
        HighlightTheme::default_light()
    };
}

#[test]
fn appearance_dark_projection_before_first_frame() {
    let mut theme = Theme::default();
    reload(&mut theme, ThemeMode::Dark);
    let syntax = theme.highlight_theme.style.syntax.clone();
    project(&mut theme);
    assert_projection(&theme, ThemeMode::Dark);
    assert_syntax_projection(
        &theme.highlight_theme.style.syntax,
        &syntax,
        ThemeMode::Dark,
    );
}

#[test]
fn appearance_reapplies_after_each_toolkit_mode_reload() {
    // This exercises the pure projection after public toolkit config reloads.
    // Pinned test-support cannot resolve without changing runtime dependencies;
    // it does not establish observer liveness or native OS event delivery.
    let mut theme = Theme::default();
    for appearance in [
        WindowAppearance::Light,
        WindowAppearance::Dark,
        WindowAppearance::VibrantLight,
        WindowAppearance::VibrantDark,
        WindowAppearance::Light,
        WindowAppearance::Dark,
    ] {
        let mode = ThemeMode::from(appearance);
        reload(&mut theme, mode);
        let syntax = theme.highlight_theme.style.syntax.clone();
        project(&mut theme);
        assert_projection(&theme, mode);
        assert_syntax_projection(&theme.highlight_theme.style.syntax, &syntax, mode);
        let tokens = theme.tokens;
        project(&mut theme);
        assert_eq!(theme.tokens, tokens, "reapplying is idempotent");
    }
}

#[test]
fn appearance_default_fonts_keep_the_toolkits_16_px_rem_and_draw_code_in_fira_code() {
    let mut theme = Theme::default();
    reload(&mut theme, ThemeMode::Dark);
    project(&mut theme);
    project_fonts(&mut theme, &Fonts::default());
    assert_eq!(
        theme.font_size,
        px(16.),
        "spacing keeps the toolkit rem basis"
    );
    assert_eq!(theme.font_family.as_ref(), ".SystemUIFont");
    assert_eq!(theme.mono_font_family.as_ref(), "FiraCode Nerd Font");
    assert_eq!(theme.mono_font_size, px(13.));
}

#[test]
fn appearance_toolkit_text_follows_the_interface_font_and_code_the_code_default() {
    let mut fonts = Fonts::default();
    fonts.interface.family = "Helvetica".into();
    fonts.interface.size = 15.;
    fonts.editor.family = "Courier".into();
    fonts.code.family = "Menlo".into();
    fonts.code.size = 12.;
    let mut theme = Theme::default();
    reload(&mut theme, ThemeMode::Light);
    project(&mut theme);
    project_fonts(&mut theme, &fonts);
    assert_eq!(theme.font_family.as_ref(), "Helvetica");
    assert_eq!(theme.font_size, px(15. * 16. / 13.));
    assert_eq!(
        theme.mono_font_family.as_ref(),
        "Menlo",
        "the toolkit's code is the code default, not one area's font"
    );
    assert_eq!(theme.mono_font_size, px(12.));
}

#[test]
fn appearance_rem_scales_with_the_interface_size() {
    assert_eq!(rem_size(13.), 16.);
    assert_eq!(rem_size(26.), 32.);
    assert!(rem_size(10.) < rem_size(13.));
    assert!(rem_size(14.) > 16.);
}

#[test]
fn appearance_rem_lanes() {
    assert_eq!(rem_px(13.75, 16.), 220.);
    assert_eq!(rem_px(13.75, 20.), 275.);
}

#[test]
fn appearance_popup_code_is_a_pixel_smaller_than_the_editor_and_never_under_10_px() {
    let editor = |size| Face {
        family: "Menlo".into(),
        size,
        features: features(true),
    };
    assert_eq!(popup_code_size(&editor(13.)), 12.);
    assert_eq!(popup_code_size(&editor(20.)), 19.);
    assert_eq!(popup_code_size(&editor(10.)), 10.);
}

#[test]
fn appearance_card_prose_lines_are_19_px_at_13_px_and_grow_with_the_text() {
    assert_eq!(card_line_height(13.), 19.);
    assert_eq!(card_line_height(26.), 38.);
    assert!(card_line_height(10.) < 19.);
}

#[test]
fn appearance_rows_keep_their_height_at_13_px_and_grow_pixel_for_pixel_with_larger_text() {
    assert_eq!(row_height(24., 13.), 24.);
    assert_eq!(row_height(24., 10.), 24., "smaller text keeps the row");
    assert_eq!(row_height(24., 20.), 31.);
    assert_eq!(row_height(22., 30.), 39.);
}

#[test]
fn appearance_text_roles_keep_a_10px_floor() {
    assert_eq!(role_size(TextRole::Caption, 13.), 11.);
    assert_eq!(role_size(TextRole::Title, 13.), 16.);
    assert_eq!(
        role_size(TextRole::Caption, 10.),
        10.,
        "captions stop at the floor"
    );
    assert_eq!(role_size(TextRole::Small, 10.), 10.);
    assert_eq!(role_size(TextRole::Body, 30.), 30.);
}

#[test]
fn appearance_tree_rows_are_at_least_24px() {
    assert_eq!(tree_row_height(10.), 24.);
    assert_eq!(tree_row_height(13.), 24.);
    assert_eq!(tree_row_height(20.), 34.);
}

#[test]
fn appearance_the_command_center_grows_with_the_interface_until_it_fills_the_title_bar() {
    assert_eq!(command_center_size(13.), (24., 12.), "unchanged at 13 px");
    assert_eq!(command_center_size(10.), (24., 9.));
    assert_eq!(command_center_size(17.), (28., 16.));
    assert_eq!(command_center_size(19.), (30., 18.));
    assert_eq!(
        command_center_size(30.),
        (30., 18.),
        "the text stops growing too"
    );
    let title_bar = f32::from(gpui_kit::component::TITLE_BAR_HEIGHT);
    for size in 10..=30 {
        let (height, text) = command_center_size(f32::from(size as u8));
        assert!(height < title_bar, "{size} px");
        assert!(
            text <= height - 12.,
            "{size} px: 6 px of room above and below the text"
        );
    }
}

#[test]
fn appearance_selected_text_stands_out_from_the_content_and_stays_readable() {
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        let p = palette(mode);
        let selection = contrast(p.selection, p.content);
        assert!(
            selection >= 1.4,
            "{mode:?} selection on content: {selection:.2}:1"
        );
        assert!(
            selection > contrast(p.selected, p.content) + 0.2,
            "{mode:?} selection is stronger than a selected row"
        );
        assert!(
            contrast(p.selection, p.hover()) >= 1.25,
            "{mode:?} on the active line"
        );
        assert_contrast(p.foreground, p.selection, 4.5, "selected text");
    }
}

fn composite(foreground: Hsla, background: Hsla) -> Hsla {
    Rgba::from(background).blend(foreground.into()).into()
}

fn luminance(color: Hsla) -> f32 {
    let color = Rgba::from(color);
    let linear = |value: f32| {
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
}

fn contrast(foreground: Hsla, background: Hsla) -> f32 {
    let foreground = luminance(composite(foreground, background));
    let background = luminance(background);
    (foreground.max(background) + 0.05) / (foreground.min(background) + 0.05)
}

fn assert_contrast(foreground: Hsla, background: Hsla, minimum: f32, role: &str) {
    let ratio = contrast(foreground, background);
    assert!(
        ratio >= minimum,
        "{role}: {ratio:.2}:1 is below {minimum}:1"
    );
}

#[test]
fn appearance_recolor_keeps_the_font_style() {
    let mut style: Option<ThemeStyle> = Some(
        serde_json::from_value(serde_json::json!({"color": "#000000", "font_style": "italic"}))
            .unwrap(),
    );
    recolor(&mut style, 0x123456);
    let style = HighlightStyle::from(style.unwrap());
    assert_eq!(style.color, Some(Hsla::from(rgb(0x123456))));
    assert_eq!(style.font_style, Some(FontStyle::Italic));
}

#[test]
fn appearance_syntax_tokens_read_on_every_editor_fill() {
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        let mut theme = Theme::default();
        reload(&mut theme, mode);
        project(&mut theme);
        let p = palette(mode);
        let s = &theme.highlight_theme.style.syntax;
        for (token, style) in [
            ("attribute", s.attribute),
            ("boolean", s.boolean),
            ("comment", s.comment),
            ("comment.doc", s.comment_doc),
            ("constant", s.constant),
            ("constructor", s.constructor),
            ("embedded", s.embedded),
            ("emphasis", s.emphasis),
            ("emphasis.strong", s.emphasis_strong),
            ("function", s.function),
            ("keyword", s.keyword),
            ("link_text", s.link_text),
            ("link_uri", s.link_uri),
            ("number", s.number),
            ("string", s.string),
            ("string.escape", s.string_escape),
            ("string.regex", s.string_regex),
            ("string.special", s.string_special),
            ("string.special.symbol", s.string_special_symbol),
            ("tag", s.tag),
            ("text.literal", s.text_literal),
            ("text.code.span", s.text_code_span),
            ("title", s.title),
            ("type", s.type_),
            ("property", s.property),
            ("variable.special", s.variable_special),
        ] {
            let Some(color) = syntax_color(style) else {
                continue;
            };
            for (fill, background) in [
                ("content", p.content),
                ("surface", p.surface),
                ("selection", p.selection),
                ("active line", p.hover()),
            ] {
                assert_contrast(
                    color,
                    background,
                    4.5,
                    &format!("{mode:?} {token} on {fill}"),
                );
            }
        }
    }
}

#[test]
fn appearance_text_and_focus_contrast() {
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        let p = palette(mode);
        for background in [p.content, p.surface, p.selected, p.hover(), p.pressed()] {
            assert_contrast(p.foreground, background, 4.5, "primary text");
            assert_contrast(p.secondary_foreground, background, 4.5, "secondary text");
            assert_contrast(p.focus.alpha(0.5), background, 3., "toolkit focus band");
        }
        for (foreground, background, role) in [
            (p.selected_foreground, p.selected, "selected navigation"),
            (p.accent_foreground, p.accent, "accent action"),
            (p.accent_foreground, p.accent_hover(), "accent action hover"),
            (
                p.accent_foreground,
                p.accent_pressed(),
                "accent action pressed",
            ),
            (p.error, p.error_surface, "error notice"),
            (
                p.secondary_foreground,
                p.error_surface,
                "error notice detail",
            ),
            (p.warning, p.warning_surface, "warning notice"),
            (
                p.secondary_foreground,
                p.warning_surface,
                "warning notice detail",
            ),
            (p.success, p.success_surface, "success notice"),
        ] {
            assert_contrast(foreground, background, 4.5, role);
        }
        for endpoint in [rgb(0x000000).into(), rgb(0xFFFFFF).into()] {
            let chrome = composite(p.chrome, endpoint);
            assert_contrast(p.foreground, chrome, 4.5, "chrome primary text");
            assert_contrast(p.secondary_foreground, chrome, 4.5, "chrome secondary text");
            assert_contrast(p.focus.alpha(0.5), chrome, 3., "chrome toolkit focus band");
        }
    }
}

#[test]
fn appearance_selected_text_differs_by_more_than_colour() {
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        let p = palette(mode);
        let (selected, selected_weight) = selected_text(true, &p);
        let (other, other_weight) = selected_text(false, &p);
        assert_eq!(
            selected_weight,
            FontWeight::SEMIBOLD,
            "{mode:?} selected weight"
        );
        assert_eq!(other_weight, FontWeight::NORMAL, "{mode:?} other weight");
        assert_contrast(
            selected,
            p.selection,
            4.5,
            &format!("{mode:?} selected text"),
        );
        assert_contrast(other, p.content, 4.5, &format!("{mode:?} other text"));
    }
}

#[test]
fn appearance_glass_panel_contrast() {
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        let p = palette(mode);
        assert!(p.glass.a < 1., "a glass panel lets the window show through");
        for backdrop in [rgb(0x000000).into(), rgb(0xFFFFFF).into()] {
            // A glass panel is always painted over the window's chrome tint.
            let glass = composite(p.glass, composite(p.chrome, backdrop));
            assert_contrast(p.foreground, glass, 4.5, "glass primary text");
            assert_contrast(p.secondary_foreground, glass, 4.5, "glass secondary text");
            assert_contrast(p.focus.alpha(0.5), glass, 3., "glass toolkit focus band");
        }
    }
}

#[test]
fn appearance_controls_have_a_visible_edge() {
    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        let p = palette(mode);
        let mut backgrounds = vec![
            (p.content, "content"),
            (p.surface, "surface"),
            (p.selected, "the selected fill"),
        ];
        for (backdrop, role) in [
            (rgb(0x000000).into(), "glass over black"),
            (rgb(0xFFFFFF).into(), "glass over white"),
        ] {
            // A glass panel is always painted over the window's chrome tint.
            backgrounds.push((composite(p.glass, composite(p.chrome, backdrop)), role));
        }
        for (background, role) in backgrounds {
            assert_contrast(
                p.control_edge,
                background,
                3.,
                &format!("{mode:?} control edge on {role}"),
            );
        }
    }
}

#[test]
fn appearance_text_field_text_and_placeholders_are_readable_on_the_field_fill() {
    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        let mut theme = Theme::default();
        reload(&mut theme, mode);
        project(&mut theme);
        let p = palette(mode);
        // Text fields and the composer sit on these. The toolkit derives the fill from
        // `theme.input`, the control edge, so a brighter edge brightens the fill too.
        let mut backdrops = vec![(p.content, "content"), (p.surface, "surface")];
        for (backdrop, role) in [
            (rgb(0x000000).into(), "glass over black"),
            (rgb(0xFFFFFF).into(), "glass over white"),
        ] {
            // A glass panel is always painted over the window's chrome tint.
            backdrops.push((composite(p.glass, composite(p.chrome, backdrop)), role));
        }
        for (backdrop, role) in backdrops {
            let fill = composite(theme.input_background(), backdrop);
            assert_contrast(
                theme.foreground,
                fill,
                4.5,
                &format!("{mode:?} field text on {role}"),
            );
            assert_contrast(
                theme.muted_foreground,
                fill,
                4.5,
                &format!("{mode:?} field placeholder on {role}"),
            );
        }
    }
}

#[test]
fn appearance_primary_hover_and_pressed_are_visible_steps() {
    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        let p = palette(mode);
        let (hover, pressed) = (p.accent_hover(), p.accent_pressed());
        for (foreground, background, minimum, role) in [
            (hover, p.accent, 1.2, "hover step"),
            (pressed, hover, 1.2, "pressed step"),
            (p.accent_foreground, hover, 4.5, "hover label"),
            (p.accent_foreground, pressed, 4.5, "pressed label"),
        ] {
            assert_contrast(
                foreground,
                background,
                minimum,
                &format!("{mode:?} primary {role}"),
            );
        }
    }
}

#[test]
fn appearance_component_state_contrast() {
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        let mut theme = Theme::default();
        reload(&mut theme, mode);
        project(&mut theme);
        for (foreground, backgrounds) in [
            (
                theme.button_foreground,
                [theme.button, theme.button_hover, theme.button_active],
            ),
            (
                theme.button_primary_foreground,
                [
                    theme.button_primary,
                    theme.button_primary_hover,
                    theme.button_primary_active,
                ],
            ),
            (
                theme.button_secondary_foreground,
                [
                    theme.button_secondary,
                    theme.button_secondary_hover,
                    theme.button_secondary_active,
                ],
            ),
            (
                theme.button_danger_foreground,
                [
                    theme.button_danger,
                    theme.button_danger_hover,
                    theme.button_danger_active,
                ],
            ),
            (
                theme.button_warning_foreground,
                [
                    theme.button_warning,
                    theme.button_warning_hover,
                    theme.button_warning_active,
                ],
            ),
            (
                theme.button_success_foreground,
                [
                    theme.button_success,
                    theme.button_success_hover,
                    theme.button_success_active,
                ],
            ),
            (
                theme.button_info_foreground,
                [
                    theme.button_info,
                    theme.button_info_hover,
                    theme.button_info_active,
                ],
            ),
        ] {
            for background in backgrounds {
                assert_contrast(foreground, background, 4.5, "component control state");
            }
        }
        // If outside rings are disabled, primary buttons use an inset 60% line.
        for background in [
            theme.button_primary,
            theme.button_primary_hover,
            theme.button_primary_active,
        ] {
            assert_contrast(
                theme.button_primary_foreground.alpha(0.6),
                background,
                3.,
                "filled action focus line",
            );
        }
    }
}

#[test]
fn appearance_palette_is_grey_apart_from_the_status_colours() {
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        let p = palette(mode);
        for (color, role) in [
            (p.content, "content"),
            (p.surface, "surface"),
            (p.chrome, "chrome"),
            (p.glass, "glass"),
            (p.glass_border, "glass border"),
            (p.glass_shadow, "glass shadow"),
            (p.foreground, "foreground"),
            (p.secondary_foreground, "secondary foreground"),
            (p.border, "border"),
            (p.control_edge, "control edge"),
            (p.accent, "accent"),
            (p.focus, "focus"),
            (p.accent_foreground, "accent foreground"),
            (p.selected, "selected"),
            (p.selected_foreground, "selected foreground"),
            (p.selection, "selection"),
            (p.hover(), "hover"),
            (p.pressed(), "pressed"),
            (p.accent_hover(), "accent hover"),
            (p.accent_pressed(), "accent pressed"),
        ] {
            assert!(
                color.s < 0.05,
                "{mode:?} {role} has saturation {:.2}",
                color.s
            );
        }
    }
}

#[test]
fn appearance_opacity_fades_backgrounds_only() {
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        let designed = palette(mode);
        let opaque = palette_with(mode, PaletteLook::default());
        for (shown, expected, role) in [
            (opaque.content, designed.content, "content"),
            (opaque.chrome, designed.chrome, "chrome"),
            (opaque.glass, designed.glass, "glass"),
            (opaque.foreground, designed.foreground, "foreground"),
        ] {
            assert_eq!(shown, expected, "{mode:?} {role} at full opacity");
        }

        let half = palette_with(
            mode,
            PaletteLook {
                window_alpha: 0.5,
                ..PaletteLook::default()
            },
        );
        for (shown, expected, role) in [
            (half.content, designed.content, "content"),
            (half.surface, designed.surface, "surface"),
            (half.chrome, designed.chrome, "chrome"),
            (half.glass, designed.glass, "glass"),
        ] {
            assert!(
                (shown.a - expected.a * 0.5).abs() < 1e-6,
                "{mode:?} {role} has alpha {} at half opacity, not {}",
                shown.a,
                expected.a * 0.5
            );
            assert_eq!(
                (shown.h, shown.s, shown.l),
                (expected.h, expected.s, expected.l),
                "{mode:?} {role} keeps its colour"
            );
        }

        let faintest = palette_with(
            mode,
            PaletteLook {
                window_alpha: 0.3,
                ..PaletteLook::default()
            },
        );
        for (color, role) in [
            (faintest.foreground, "foreground"),
            (faintest.secondary_foreground, "secondary foreground"),
            (faintest.accent, "accent"),
            (faintest.accent_foreground, "accent foreground"),
            (faintest.selected_foreground, "selected foreground"),
            (faintest.focus, "focus"),
            (faintest.control_edge, "control edge"),
            (faintest.error, "error"),
            (faintest.warning, "warning"),
            (faintest.success, "success"),
        ] {
            assert_eq!(color.a, 1., "{mode:?} {role} stays opaque at 30%");
        }
    }
}

#[test]
fn appearance_reduce_transparency_makes_backgrounds_opaque() {
    let look = PaletteLook {
        window_alpha: 0.3,
        reduce_transparency: true,
        increase_contrast: false,
    };
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        let p = palette_with(mode, look);
        for (background, role) in [
            (p.content, "content"),
            (p.surface, "surface"),
            (p.chrome, "chrome"),
            (p.glass, "glass"),
        ] {
            assert_eq!(
                background.a, 1.,
                "{mode:?} {role} is opaque under Reduce transparency"
            );
        }
        for (background, role) in [(p.chrome, "chrome"), (p.glass, "glass")] {
            assert_contrast(
                p.foreground,
                background,
                4.5,
                &format!("{mode:?} primary text on opaque {role}"),
            );
            assert_contrast(
                p.secondary_foreground,
                background,
                4.5,
                &format!("{mode:?} secondary text on opaque {role}"),
            );
            assert_contrast(
                p.control_edge,
                background,
                3.,
                &format!("{mode:?} control edge on opaque {role}"),
            );
        }
    }
}

#[test]
fn appearance_increase_contrast_steps_up() {
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        let hi = palette_with(
            mode,
            PaletteLook {
                increase_contrast: true,
                ..PaletteLook::default()
            },
        );
        let base = palette_with(mode, PaletteLook::default());
        assert_eq!(
            hi.border, hi.control_edge,
            "{mode:?} borders between areas take the control edge"
        );
        assert!(
            (hi.glass_border.a - 0.30).abs() < 1e-6,
            "{mode:?} glass border has alpha {}, not 0.30",
            hi.glass_border.a
        );
        let mut backgrounds = vec![
            (hi.content, "content".to_owned()),
            (hi.surface, "surface".to_owned()),
            (hi.selected, "the selected fill".to_owned()),
            (hi.hover(), "the hover fill".to_owned()),
            (hi.pressed(), "the pressed fill".to_owned()),
        ];
        for (backdrop, name) in [
            (rgb(0x000000).into(), "black"),
            (rgb(0xFFFFFF).into(), "white"),
        ] {
            // A glass panel is always painted over the window's chrome tint.
            let chrome = composite(hi.chrome, backdrop);
            backgrounds.push((chrome, format!("chrome over {name}")));
            backgrounds.push((
                composite(hi.glass, chrome),
                format!("glass over chrome over {name}"),
            ));
        }
        for (background, role) in backgrounds {
            assert_contrast(
                hi.secondary_foreground,
                background,
                7.,
                &format!("{mode:?} secondary text on {role} with Increase contrast"),
            );
            let (stronger, designed) = (
                contrast(hi.secondary_foreground, background),
                contrast(base.secondary_foreground, background),
            );
            assert!(
                stronger > designed,
                "{mode:?} secondary text on {role}: {stronger:.2}:1 is not above {designed:.2}:1"
            );
        }
    }
}
