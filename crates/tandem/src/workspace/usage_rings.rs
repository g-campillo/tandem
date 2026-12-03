//! The usage rings under the composer: the session's context, the plan limits and the
//! prompt cache, each a small ring with a card of details on hover. The rings are their
//! own view with their own timer, which redraws them just after every whole second while
//! any ring shows. Each redraw draws the window again, the workspace included, but only
//! while the window shows the rings: with the chat panel hidden, or the window hidden,
//! nothing is drawn. Where the row is narrow, the rings show without captions.

use crate::appearance::{Palette, RADIUS_CARD, RADIUS_CONTROL, interface_text, palette, ui_fonts};
use gpui_kit::component::hover_card::HoverCard;
use gpui_kit::component::progress::ProgressCircle;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::sync::Arc;
use std::time::Duration;
use tandem_claude::view::{self, CardLine, LimitLevel, RingView};
use tandem_claude::{ChatState, UsageState};
use tandem_core::now_ms;

/// The hover card's narrowest and widest: it fits its longest line in between.
const CARD_MIN_WIDTH: f32 = 200.;
const CARD_MAX_WIDTH: f32 = 340.;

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
            interface_text(-2., cx)
                .text_color(p.secondary_foreground)
                .child(ring.caption.clone())
        });
        let trigger = div()
            .id(SharedString::from(format!("usage-ring-trigger-{key}")))
            .h_flex()
            .items_center()
            .gap(px(4.))
            .h(px((face.size + 15.).max(28.)))
            .px(px(5.))
            .rounded(px(RADIUS_CONTROL))
            .hover(|style| style.bg(p.hover()))
            .child(
                ProgressCircle::new(SharedString::from(format!("usage-ring-{key}")))
                    .value(ring.fill)
                    .color(color)
                    .size(px(face.size + 1.))
                    .accessibility_label(ring.label.clone()),
            )
            .children(caption);
        HoverCard::new(SharedString::from(format!("usage-ring-card-{key}")))
            .anchor(Anchor::BottomCenter)
            .appearance(false)
            .open_delay(Duration::from_millis(250))
            .close_delay(Duration::from_millis(150))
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

/// The card shown over a ring: its title, then its lines in the interface face.
fn ring_card(ring: &RingView, cx: &App) -> Stateful<Div> {
    let p = palette(cx.theme().mode);
    let face = &ui_fonts(cx).interface;
    let color = ring_color(ring.level, p);
    let lines = ring.lines.iter().map(|line| match line {
        CardLine::Figure(text) => div()
            .text_color(color)
            .font_weight(FontWeight::MEDIUM)
            .child(text.clone()),
        CardLine::Text(text) => div().child(text.clone()),
        CardLine::Note(text) => div()
            .text_size(px(face.size - 1.))
            .text_color(p.secondary_foreground)
            .child(text.clone()),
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
    });
    interface_text(0., cx)
        .font_features(tabular_figures(&face.features))
        .id(SharedString::from(format!(
            "usage-card-{}",
            ring.kind.key()
        )))
        .v_flex()
        .gap(px(4.))
        .min_w(px(CARD_MIN_WIDTH))
        .max_w(px(CARD_MAX_WIDTH))
        .p(px(12.))
        .line_height(px((face.size * 1.4).round()))
        .whitespace_normal()
        .rounded(px(RADIUS_CARD))
        .border_1()
        .border_color(p.glass_border)
        .bg(p.surface)
        .shadow(vec![BoxShadow {
            color: p.glass_shadow,
            offset: point(px(0.), px(4.)),
            blur_radius: px(16.),
            spread_radius: px(0.),
            inset: false,
        }])
        .text_color(p.foreground)
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(ring.title.clone()),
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
    use super::tabular_figures;
    use gpui_kit::FontFeatures;
    use std::sync::Arc;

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
}
