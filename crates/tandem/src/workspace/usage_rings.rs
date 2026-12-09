//! The usage rings under the composer: the session's context, the plan limits and the
//! prompt cache, each a small ring that opens a card of details when clicked, or pressed
//! with Space. The rings are their own view with their own timer, which redraws them just
//! after every whole second while any ring shows. Each redraw draws the window again, the
//! workspace included, but only while the window shows the rings: with the chat panel
//! hidden, or the window hidden, nothing is drawn. Where the row is narrow, the rings show
//! without captions.

use crate::appearance::{
    Palette, RADIUS_CARD, RADIUS_CONTROL, TextRole, interface_text, palette, popup_surface,
    role_size, ui_fonts,
};
use gpui_kit::component::ThemeMode;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::progress::ProgressCircle;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::sync::Arc;
use std::time::Duration;
use tandem_claude::view::{self, CardLine, LimitLevel, RingView};
use tandem_claude::view::{PartLine, PartTone, StackBar};
use tandem_claude::{ChatState, UsageState};
use tandem_core::now_ms;

/// The card's narrowest and widest: it fits its longest line in between.
const CARD_MIN_WIDTH: f32 = 200.;
const CARD_MAX_WIDTH: f32 = 340.;
/// The narrowest a card with the context breakdown is; it grows with the interface font.
const BREAKDOWN_MIN_WIDTH: f32 = 360.;
/// The stacked bar's height and corner radius.
const STACK_HEIGHT: f32 = 8.;
const STACK_RADIUS: f32 = 3.;
/// The auto-compact marker's dashes: 2 px each with 1 px gaps, over the bar's 8 px and
/// 3 px past it at the top and the bottom.
const MARKER_DASHES: usize = 5;

pub(super) struct UsageRings {
    usage: UsageState,
    /// The session's model and effort, as the context card names them.
    model: String,
    effort: Option<String>,
    /// A task is open. Without one the rings are hidden.
    shown: bool,
    /// Whether the rings show their captions; the conversation view turns them off where the
    /// row under the message box is narrow (`FooterFit`).
    captions_shown: bool,
    /// Redraws the rings every second while any shows (`view::rings_refresh_in`).
    refresh: Option<Task<()>>,
}

impl UsageRings {
    pub fn new() -> Self {
        Self {
            usage: UsageState::default(),
            model: String::new(),
            effort: None,
            shown: false,
            captions_shown: true,
            refresh: None,
        }
    }

    /// Takes the figures from the chat's latest state.
    pub fn set_state(&mut self, state: &ChatState, cx: &mut Context<Self>) {
        let shown = state.task.is_some();
        let model = view::session_model_label(state);
        let effort = view::session_effort(state);
        if shown == self.shown
            && state.usage == self.usage
            && model == self.model
            && effort == self.effort
        {
            return;
        }
        self.shown = shown;
        self.usage = state.usage.clone();
        self.model = model;
        self.effort = effort;
        self.schedule(cx);
        cx.notify();
    }

    /// The captions of the rings that show now, for measuring the row they are in.
    pub fn caption_texts(&self) -> Vec<String> {
        self.shown_rings()
            .into_iter()
            .map(|ring| ring.caption)
            .collect()
    }

    /// Shows the rings' captions, or the rings alone. The conversation view sets it while it
    /// draws the row under the message box, before the rings are drawn in the same frame, so
    /// it asks for no other frame.
    pub fn show_captions(&mut self, shown: bool) {
        self.captions_shown = shown;
    }

    /// Forgets everything, as before a project's chat starts.
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        *self = Self::new();
        cx.notify();
    }

    /// The rings to draw now: none while no task is open.
    fn shown_rings(&self) -> Vec<RingView> {
        if self.shown {
            view::ring_views(&self.usage, &self.model, self.effort.as_deref(), now_ms())
        } else {
            Vec::new()
        }
    }

    fn refresh_in(&self) -> Option<Duration> {
        if !self.shown {
            return None;
        }
        view::rings_refresh_in(&self.usage, now_ms()).map(Duration::from_millis)
    }

    /// Restarts the timer: it redraws the rings whenever what they show changes with
    /// time, and stops once nothing does.
    fn schedule(&mut self, cx: &mut Context<Self>) {
        self.refresh = Some(cx.spawn(async move |rings, cx| {
            while let Ok(Some(delay)) = rings.update(cx, |rings, _| rings.refresh_in()) {
                smol::Timer::after(delay).await;
                if rings.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        }));
    }

    fn ring(&self, ring: RingView, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx.theme().mode);
        let face = &ui_fonts(cx).interface;
        let color = ring_color(ring.level, p);
        let key = ring.kind.key();
        let caption = self.captions_shown.then(|| {
            interface_text(TextRole::Caption, cx)
                .text_color(p.secondary_foreground)
                .child(ring.caption.clone())
        });
        // The button carries the ring's name, so the circle has none of its own and is not
        // read twice.
        let trigger = Button::new(SharedString::from(format!("usage-ring-trigger-{key}")))
            .ghost()
            .h(px((face.size + 15.).max(28.)))
            .px(px(5.))
            .rounded(px(RADIUS_CONTROL))
            .accessibility_label(ring.label.clone())
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap(px(4.))
                    .child(
                        ProgressCircle::new(SharedString::from(format!("usage-ring-{key}")))
                            .value(ring.fill)
                            .color(color)
                            .size(px(face.size + 1.)),
                    )
                    .children(caption),
            );
        // A click, or Space with the ring focused, opens the card; Escape or a click outside
        // closes it.
        Popover::new(SharedString::from(format!("usage-ring-card-{key}")))
            .anchor(Anchor::BottomCenter)
            .appearance(false)
            .trigger(trigger)
            .content(move |_, _, cx| ring_card(&ring, cx))
            .into_any_element()
    }
}

impl Render for UsageRings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rings = self.shown_rings();
        div()
            .h_flex()
            .items_center()
            .when(!rings.is_empty(), |row| row.mr_1())
            .children(rings.into_iter().map(|ring| self.ring(ring, cx)))
    }
}

/// The ring's colour: green, yellow or red by how much is used, or grey for none.
fn ring_color(level: Option<LimitLevel>, p: Palette) -> Hsla {
    match level {
        Some(LimitLevel::Ok) => p.success,
        Some(LimitLevel::Warn) => p.warning,
        Some(LimitLevel::Crit) => p.error,
        None => p.secondary_foreground,
    }
}

/// The width of a card with the context breakdown for an interface font of `size` px:
/// room for a category's name, its bar and its figure.
fn breakdown_width(size: f32) -> f32 {
    (size * 28.).round().max(BREAKDOWN_MIN_WIDTH)
}

/// The colour of a part of the context window. Each category has its own muted colour,
/// like Claude Code's /context, so each row is the legend of its segment in the bar. This
/// card is the one place outside status where Tandem uses colour.
fn part_color(tone: PartTone, mode: ThemeMode) -> Hsla {
    let p = palette(mode);
    let (dark, light) = match tone {
        // Clay.
        PartTone::SystemPrompt => (0xD98E62, 0xB4612F),
        // Ochre.
        PartTone::SystemTools => (0xC7A464, 0x8C6A1F),
        // Teal.
        PartTone::McpTools => (0x5FB0B7, 0x2B7A82),
        // Sage.
        PartTone::McpInstructions => (0x83B48C, 0x3F7A4B),
        // Slate blue.
        PartTone::CustomAgents => (0x7C9CD8, 0x3B5FA5),
        // Rose.
        PartTone::MemoryFiles => (0xCF8AA8, 0xA0486F),
        // Olive.
        PartTone::Skills => (0xB5B26A, 0x76722A),
        // Lavender.
        PartTone::Messages => (0xA391D9, 0x6851AD),
        PartTone::Other => return p.secondary_foreground.opacity(0.7),
        PartTone::Buffer => return p.secondary_foreground.opacity(0.45),
        // The bar's empty track.
        PartTone::Free => return p.foreground.opacity(0.14),
    };
    rgb(if mode.is_dark() { dark } else { light }).into()
}

/// The whole context window as one bar: the parts in use from the left over the free
/// track, the buffer at the right end, and a dashed line where auto-compact runs.
fn stack_bar(bar: &StackBar, mode: ThemeMode) -> Div {
    let p = palette(mode);
    let used_width: f32 = bar.used.iter().map(|(_, width)| width).sum();
    let last = bar.used.len().saturating_sub(1);
    let segments = bar.used.iter().enumerate().map(|(i, (tone, pct))| {
        div()
            .h_full()
            .flex_shrink_0()
            .w(relative(pct / 100.))
            .min_w(px(2.))
            .bg(part_color(*tone, mode))
            // The track clips to a rectangle, not its rounded corners.
            .when(i == 0, |segment| segment.rounded_l(px(STACK_RADIUS)))
            .when(
                i == last && bar.buffer <= 0. && used_width >= 99.5,
                |segment| segment.rounded_r(px(STACK_RADIUS)),
            )
    });
    let track = div()
        .h_flex()
        .size_full()
        .rounded(px(STACK_RADIUS))
        .overflow_hidden()
        .bg(part_color(PartTone::Free, mode))
        .children(segments)
        .child(div().flex_1())
        .when(bar.buffer > 0., |track| {
            track.child(
                div()
                    .h_full()
                    .flex_shrink_0()
                    .w(relative(bar.buffer / 100.))
                    .rounded_r(px(STACK_RADIUS))
                    .bg(part_color(PartTone::Buffer, mode)),
            )
        });
    div()
        .relative()
        .my(px(4.))
        .h(px(STACK_HEIGHT))
        .w_full()
        .child(track)
        .when_some(bar.marker, |stack, marker| {
            // A column of small boxes: GPUI draws no border on a box one pixel wide, so a
            // dashed border would not show.
            let dash = || div().w_full().h(px(2.)).bg(p.foreground.opacity(0.75));
            stack.child(
                div()
                    .absolute()
                    .top(px(-3.))
                    .bottom(px(-3.))
                    .left(relative(marker / 100.))
                    .w(px(1.))
                    .v_flex()
                    .justify_between()
                    .children((0..MARKER_DASHES).map(|_| dash())),
            )
        })
}

/// One row of the context card: the part's swatch, name, a small bar of its share and its
/// figure, in columns that line up from row to row.
fn part_row(part: &PartLine, mode: ThemeMode, size: f32) -> Div {
    let p = palette(mode);
    let color = part_color(part.tone, mode);
    div()
        .h_flex()
        .items_center()
        .gap(px(8.))
        .child(
            div()
                .flex_shrink_0()
                .size(px(8.))
                .rounded(px(2.))
                .bg(color)
                // The free space is the faint track colour, so it gets an outline.
                .when(part.tone == PartTone::Free, |swatch| {
                    swatch.border_1().border_color(p.border)
                }),
        )
        .child(
            div()
                .flex_shrink_0()
                .w(px((size * 10.).round()))
                .truncate()
                .child(part.name.clone()),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(24.))
                .h(px(4.))
                .rounded_full()
                .bg(p.foreground.opacity(0.06))
                .child(
                    div()
                        .h_full()
                        .w(relative(part.pct / 100.))
                        .rounded_full()
                        .bg(color)
                        .when(part.pct > 0., |fill| fill.min_w(px(2.))),
                ),
        )
        .child(
            div()
                .flex_shrink_0()
                .w(px((size * 7.).round()))
                .text_right()
                .text_color(p.secondary_foreground)
                .child(part.figure.clone()),
        )
}

/// A card's note: secondary text at the small size for an interface size of `size`.
fn note_line(text: String, size: f32, p: Palette) -> Div {
    div()
        .text_size(px(role_size(TextRole::Small, size)))
        .text_color(p.secondary_foreground)
        .child(text)
}

/// The card shown over a ring once it is clicked, or pressed with Space: its title, then
/// its lines in the interface face.
fn ring_card(ring: &RingView, cx: &App) -> Stateful<Div> {
    let mode = cx.theme().mode;
    let p = palette(mode);
    let face = &ui_fonts(cx).interface;
    let color = ring_color(ring.level, p);
    let lines = ring.lines.iter().map(|line| match line {
        CardLine::Figure(text) => div()
            .text_color(color)
            .font_weight(FontWeight::MEDIUM)
            .child(text.clone()),
        CardLine::Text(text) => div().child(text.clone()),
        CardLine::Note(text) => note_line(text.clone(), face.size, p),
        CardLine::Bar(pct) => div()
            .my(px(2.))
            .h(px(4.))
            .w_full()
            .rounded_full()
            .bg(color.opacity(0.2))
            .child(
                div()
                    .h_full()
                    .w(relative(pct / 100.))
                    .rounded_full()
                    .bg(color),
            ),
        CardLine::Stack(bar) => stack_bar(bar, mode),
        CardLine::Part(part) => part_row(part, mode, face.size),
    });
    let wide = ring
        .lines
        .iter()
        .any(|line| matches!(line, CardLine::Part(_)));
    popup_surface(
        interface_text(TextRole::Body, cx)
            .font_features(tabular_figures(&face.features))
            .id(SharedString::from(format!(
                "usage-card-{}",
                ring.kind.key()
            )))
            .v_flex()
            .gap(px(4.))
            .map(|card| {
                if wide {
                    card.w(px(breakdown_width(face.size)))
                } else {
                    card.min_w(px(CARD_MIN_WIDTH)).max_w(px(CARD_MAX_WIDTH))
                }
            })
            .p(px(12.))
            .line_height(px((face.size * 1.4).round()))
            .whitespace_normal(),
        RADIUS_CARD,
        cx,
    )
    .child(
        // A filler rather than `justify_between`, which toolkit rows have not always
        // honoured.
        div()
            .h_flex()
            .items_center()
            .gap(px(12.))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(ring.title.clone()),
            )
            .when_some(ring.aside.clone(), |header, aside| {
                header.child(div().flex_1()).child(
                    div()
                        .flex_shrink_0()
                        .text_color(p.secondary_foreground)
                        .child(aside),
                )
            }),
    )
    .children(lines)
}

/// `features` with tabular figures, so a countdown keeps its width as its digits change.
fn tabular_figures(features: &FontFeatures) -> FontFeatures {
    let mut list: Vec<(String, u32)> = features
        .tag_value_list()
        .iter()
        .filter(|(tag, _)| tag != "tnum")
        .cloned()
        .collect();
    list.push(("tnum".into(), 1));
    FontFeatures(Arc::new(list))
}

#[cfg(test)]
mod tests {
    // Explicit imports: `super::*` would bring in GPUI's `test` macro through `gpui_kit::*`
    // and shadow Rust's `#[test]`.
    use super::{breakdown_width, note_line, palette, part_color, tabular_figures};
    use gpui_kit::component::ThemeMode;
    use gpui_kit::{AbsoluteLength, FontFeatures, Hsla, Styled as _, px};
    use std::sync::Arc;
    use tandem_claude::view::PartTone;

    #[test]
    fn cards_use_tabular_figures_and_keep_the_faces_other_features() {
        let face = FontFeatures(Arc::new(vec![
            ("calt".into(), 0),
            ("liga".into(), 0),
            ("tnum".into(), 0),
        ]));
        assert_eq!(
            tabular_figures(&face).tag_value_list(),
            [
                ("calt".to_owned(), 0),
                ("liga".to_owned(), 0),
                ("tnum".to_owned(), 1)
            ]
        );
    }

    #[test]
    fn a_cards_note_never_draws_under_the_10px_floor() {
        let mut note = note_line(
            "Resets in 2 hours".to_owned(),
            10.,
            palette(ThemeMode::Dark),
        );
        assert_eq!(
            note.style().text.font_size,
            Some(AbsoluteLength::Pixels(px(10.)))
        );
    }

    #[test]
    fn the_breakdown_card_grows_with_the_interface_font() {
        assert_eq!(breakdown_width(13.), 364.);
        assert_eq!(breakdown_width(11.), 360.);
        assert_eq!(breakdown_width(16.), 448.);
    }

    #[test]
    fn each_category_has_its_own_colour_apart_from_the_status_colours() {
        let categories = [
            PartTone::SystemPrompt,
            PartTone::SystemTools,
            PartTone::McpTools,
            PartTone::McpInstructions,
            PartTone::CustomAgents,
            PartTone::MemoryFiles,
            PartTone::Skills,
            PartTone::Messages,
        ];
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let p = palette(mode);
            let colors: Vec<Hsla> = categories
                .iter()
                .map(|tone| part_color(*tone, mode))
                .collect();
            for (i, a) in colors.iter().enumerate() {
                for b in &colors[i + 1..] {
                    assert_ne!(a, b, "{mode:?}: {categories:?}");
                }
                for status in [p.success, p.warning, p.error] {
                    assert_ne!(*a, status, "{mode:?}: {:?}", categories[i]);
                }
            }
            assert_ne!(
                part_color(PartTone::Buffer, mode),
                part_color(PartTone::Free, mode),
                "{mode:?}"
            );
        }
    }
}
