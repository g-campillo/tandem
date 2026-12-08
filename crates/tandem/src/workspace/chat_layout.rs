//! Pure decisions behind the conversation's layout, kept free of GPUI so they are tested
//! directly: how a wheel beside the Step tab's card scrolls the card, and how the row under
//! the message box shortens so its pickers and usage rings stay on one line.

use crate::appearance::row_height;
use tandem_claude::{ChatState, view};

/// Where a scroll area goes when a wheel or swipe of `delta` pixels lands beside it:
/// `offset` is how far it is scrolled (GPUI's y offset: 0 at the top, more negative
/// further down), `max` the furthest it can scroll, from its last layout, and `delta`
/// GPUI's vertical delta (negative scrolls down). It stops at the top and at the bottom.
/// `None` when it does not move.
pub fn wheel_offset(offset: f32, max: f32, delta: f32) -> Option<f32> {
    if delta == 0. {
        return None;
    }
    let next = (offset + delta).clamp(-max.max(0.), 0.);
    (next != offset).then_some(next)
}

/// How much the row under the message box shortens to keep its pickers and usage rings
/// on one line, from the roomiest to the tightest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum FooterFit {
    /// Every picker with its name ("Permissions: Ask"), every ring with its caption.
    #[default]
    Full,
    /// Permissions shows its value only, as Who builds always does ("Ask", "I build").
    Short,
    /// As `Short`, and the rings show no captions.
    NoCaptions,
    /// Only the Model picker keeps its text; the others show their icon alone.
    ModelText,
    /// Every picker shows its icon alone.
    Icons,
}

impl FooterFit {
    /// The fits, from the roomiest to the tightest.
    pub const ALL: [FooterFit; 5] = [
        FooterFit::Full,
        FooterFit::Short,
        FooterFit::NoCaptions,
        FooterFit::ModelText,
        FooterFit::Icons,
    ];

    /// Whether the rings show their captions.
    pub fn shows_captions(self) -> bool {
        self < FooterFit::NoCaptions
    }
}

/// What a picker under the message box says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PickerText {
    /// Its accessible name, and its tooltip when it shows its icon alone: "Model: Default".
    pub name: String,
    /// Its text while there is room: "Permissions: Ask".
    pub full: String,
    /// Its text from `FooterFit::Short` on: "Ask"; the same as `full` for a picker that
    /// keeps it.
    pub short: String,
    /// From this fit on it shows its icon alone.
    pub icon_from: FooterFit,
}

impl PickerText {
    /// Its text at `fit`; none when it shows its icon alone.
    pub fn at(&self, fit: FooterFit) -> Option<&str> {
        if fit >= self.icon_from {
            None
        } else if fit >= FooterFit::Short {
            Some(&self.short)
        } else {
            Some(&self.full)
        }
    }
}

/// The pickers under the message box, in the order they show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PickerTexts {
    /// The Model picker.
    pub model: PickerText,
    /// The Effort picker: only when the selected model has effort levels.
    pub effort: Option<PickerText>,
    /// The Permissions picker.
    pub permissions: PickerText,
    /// The Who builds picker.
    pub builder: PickerText,
}

impl PickerTexts {
    /// Model, Effort (when shown), Permissions, Who builds.
    pub fn iter(&self) -> impl Iterator<Item = &PickerText> {
        [
            Some(&self.model),
            self.effort.as_ref(),
            Some(&self.permissions),
            Some(&self.builder),
        ]
        .into_iter()
        .flatten()
    }
}

/// The pickers' texts for `state`; `efforts` says whether the Effort picker shows.
pub fn picker_texts(state: &ChatState, efforts: bool) -> PickerTexts {
    let model = view::model_label(state);
    // Effort keeps its name, so it never reads as a bare "Default" beside the model's.
    let effort = efforts.then(|| {
        let text = format!(
            "Effort: {}",
            state.prefs.effort.as_deref().unwrap_or("Default")
        );
        PickerText {
            name: text.clone(),
            full: text.clone(),
            short: text,
            icon_from: FooterFit::ModelText,
        }
    });
    let mode = state.prefs.permission_mode.label();
    let builder = state
        .task
        .as_ref()
        .map_or(state.prefs.last_builder, |task| task.builder)
        .label();
    PickerTexts {
        model: PickerText {
            name: format!("Model: {model}"),
            full: model.clone(),
            short: model,
            icon_from: FooterFit::Icons,
        },
        effort,
        permissions: shortening(format!("Permissions: {mode}"), mode),
        // The value says who builds, so the picker shows it alone; its name keeps the
        // question.
        builder: PickerText {
            name: format!("Who builds: {builder}"),
            full: builder.to_owned(),
            short: builder.to_owned(),
            icon_from: FooterFit::ModelText,
        },
    }
}

/// A picker named `name` that shows its name while there is room, then `short`, then its
/// icon alone from `FooterFit::ModelText` on.
fn shortening(name: String, short: &str) -> PickerText {
    PickerText {
        full: name.clone(),
        name,
        short: short.to_owned(),
        icon_from: FooterFit::ModelText,
    }
}

/// A picker's button around its text, in rems: the toolkit's small button has 0.5 rem of
/// padding on each side and a 0.875 rem icon 0.25 rem from the text.
const PICKER_CHROME: f32 = 2.125;
/// The space between two pickers (`gap_1`) and the rings' right margin (`mr_1`), in rems.
const SMALL_GAP: f32 = 0.25;
/// A ring's trigger: 5 px on each side of the ring.
const RING_PADDING: f32 = 10.;
/// The space between a ring and its caption, in pixels.
const CAPTION_GAP: f32 = 4.;
/// The space between the pickers and the rings, in pixels. The row keeps it even without
/// rings.
pub const GROUPS_GAP: f32 = 8.;
/// Room for what the measurement leaves out, such as the border of the Bypass button.
const SLACK: f32 = 8.;

/// A picker's text, measured in pixels at full length and short.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PickerWidths {
    /// The width of its full text.
    pub full: f32,
    /// The width of its short text.
    pub short: f32,
    /// From this fit on it shows its icon alone.
    pub icon_from: FooterFit,
}

/// The measured parts of the row under the message box.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FooterParts {
    /// The window's rem in pixels: the toolkit's paddings, gaps and icons follow it.
    pub rem: f32,
    /// The interface text size in pixels: a ring is one pixel larger, and an icon-only
    /// picker is as wide as a picker is tall (`row_height(28., text_size)`).
    pub text_size: f32,
    /// Each picker's text, in order.
    pub pickers: Vec<PickerWidths>,
    /// Each ring's caption, in pixels, in order.
    pub captions: Vec<f32>,
}

/// The width the row needs at `fit`.
pub fn footer_needs(parts: &FooterParts, fit: FooterFit) -> f32 {
    let gap = SMALL_GAP * parts.rem;
    let pickers: f32 = parts
        .pickers
        .iter()
        .map(|picker| {
            if fit >= picker.icon_from {
                row_height(28., parts.text_size)
            } else if fit >= FooterFit::Short {
                PICKER_CHROME * parts.rem + picker.short
            } else {
                PICKER_CHROME * parts.rem + picker.full
            }
        })
        .sum::<f32>()
        + gap * parts.pickers.len().saturating_sub(1) as f32;
    let rings: f32 = parts
        .captions
        .iter()
        .map(|caption| {
            let caption = if fit.shows_captions() {
                CAPTION_GAP + caption
            } else {
                0.
            };
            RING_PADDING + (parts.text_size + 1.) + caption
        })
        .sum::<f32>()
        + if parts.captions.is_empty() { 0. } else { gap };
    pickers + rings + GROUPS_GAP + SLACK
}

/// The roomiest fit whose row is at most `room` pixels wide; `Icons` when none is.
pub fn footer_fit(room: f32, parts: &FooterParts) -> FooterFit {
    FooterFit::ALL
        .into_iter()
        .find(|fit| footer_needs(parts, *fit) <= room)
        .unwrap_or(FooterFit::Icons)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tandem_core::chat::{Builder, ChatTask, PermissionMode};

    #[test]
    fn a_wheel_beside_the_card_scrolls_it_down_and_up() {
        assert_eq!(wheel_offset(0., 500., -40.), Some(-40.));
        assert_eq!(wheel_offset(-100., 500., 40.), Some(-60.));
    }

    #[test]
    fn it_stops_at_the_bottom() {
        assert_eq!(wheel_offset(-480., 500., -40.), Some(-500.));
        assert_eq!(wheel_offset(-500., 500., -40.), None);
    }

    #[test]
    fn it_stops_at_the_top() {
        assert_eq!(wheel_offset(-20., 500., 40.), Some(0.));
        assert_eq!(wheel_offset(0., 500., 40.), None);
    }

    #[test]
    fn a_card_that_fits_does_not_move() {
        assert_eq!(wheel_offset(0., 0., -40.), None);
    }

    #[test]
    fn an_offset_past_the_end_comes_back_to_it() {
        assert_eq!(wheel_offset(-520., 500., -10.), Some(-500.));
    }

    #[test]
    fn a_sideways_swipe_does_not_move_it() {
        assert_eq!(wheel_offset(-20., 500., 0.), None);
    }

    /// The row the width tests measure: Model, Effort, Permissions and Who builds, and four
    /// rings, at the default 13 px text.
    fn parts() -> FooterParts {
        FooterParts {
            rem: 16.,
            text_size: 13.,
            pickers: [
                (45., 45., FooterFit::Icons),
                (85., 85., FooterFit::ModelText),
                (100., 22., FooterFit::ModelText),
                (90., 18., FooterFit::ModelText),
            ]
            .into_iter()
            .map(|(full, short, icon_from)| PickerWidths {
                full,
                short,
                icon_from,
            })
            .collect(),
            captions: vec![40., 14., 38., 30.],
        }
    }

    #[test]
    fn the_row_needs_less_room_at_each_tighter_fit() {
        let needs = FooterFit::ALL.map(|fit| footer_needs(&parts(), fit));
        assert_eq!(needs, [722., 572., 434., 291., 240.]);
    }

    #[test]
    fn the_row_takes_the_roomiest_fit_that_fits() {
        let parts = parts();
        for (room, fit) in [
            (722., FooterFit::Full),
            (721.5, FooterFit::Short),
            (572., FooterFit::Short),
            (571., FooterFit::NoCaptions),
            (434., FooterFit::NoCaptions),
            (433., FooterFit::ModelText),
            (291., FooterFit::ModelText),
            (290., FooterFit::Icons),
            (0., FooterFit::Icons),
        ] {
            assert_eq!(footer_fit(room, &parts), fit, "at {room} px");
        }
    }

    #[test]
    fn without_rings_the_row_still_keeps_the_gap() {
        let parts = FooterParts {
            captions: Vec::new(),
            ..parts()
        };
        assert_eq!(footer_needs(&parts, FooterFit::Full), 484.);
    }

    #[test]
    fn a_larger_interface_font_needs_more_room() {
        let small = parts();
        let large = FooterParts {
            rem: 16. * 15. / 13.,
            text_size: 15.,
            ..parts()
        };
        for fit in FooterFit::ALL {
            assert!(
                footer_needs(&large, fit) > footer_needs(&small, fit),
                "at {fit:?}"
            );
        }
        // Each of the four icon-only pickers is 30 px wide instead of 28.
        assert!(
            footer_needs(&large, FooterFit::Icons)
                >= footer_needs(&small, FooterFit::Icons) + 4. * 2.
        );
    }

    #[test]
    fn only_tighter_fits_drop_the_captions() {
        assert_eq!(
            FooterFit::ALL.map(FooterFit::shows_captions),
            [true, true, false, false, false]
        );
    }

    #[test]
    fn a_picker_shows_its_full_text_then_its_short_text_then_its_icon() {
        let text = PickerText {
            name: "Permissions: Ask".into(),
            full: "Permissions: Ask".into(),
            short: "Ask".into(),
            icon_from: FooterFit::ModelText,
        };
        assert_eq!(text.at(FooterFit::Full), Some("Permissions: Ask"));
        assert_eq!(text.at(FooterFit::Short), Some("Ask"));
        assert_eq!(text.at(FooterFit::NoCaptions), Some("Ask"));
        assert_eq!(text.at(FooterFit::ModelText), None);
        assert_eq!(text.at(FooterFit::Icons), None);
    }

    /// A picker's text that is the same at every length.
    fn same(text: &str, icon_from: FooterFit) -> PickerText {
        PickerText {
            name: text.into(),
            full: text.into(),
            short: text.into(),
            icon_from,
        }
    }

    /// A picker's text named `name` that shortens to `short`.
    fn shortened(name: &str, short: &str) -> PickerText {
        PickerText {
            name: name.into(),
            full: name.into(),
            short: short.into(),
            icon_from: FooterFit::ModelText,
        }
    }

    /// The Who builds picker's text: it shows its value `value` at every length, and its
    /// name keeps the question.
    fn who_builds(value: &str) -> PickerText {
        PickerText {
            name: format!("Who builds: {value}"),
            full: value.into(),
            short: value.into(),
            icon_from: FooterFit::ModelText,
        }
    }

    #[test]
    fn picker_texts_name_each_picker_and_shorten_permissions() {
        let texts = picker_texts(&ChatState::starting(), true);
        let model = PickerText {
            name: "Model: Default".into(),
            full: "Default".into(),
            short: "Default".into(),
            icon_from: FooterFit::Icons,
        };
        let effort = same("Effort: Default", FooterFit::ModelText);
        let permissions = shortened("Permissions: Ask", "Ask");
        let builder = who_builds("I build");
        assert_eq!(texts.model, model);
        assert_eq!(texts.effort, Some(effort.clone()));
        assert_eq!(texts.permissions, permissions);
        assert_eq!(texts.builder, builder);
        assert_eq!(
            texts.iter().cloned().collect::<Vec<_>>(),
            [model, effort, permissions, builder]
        );
    }

    #[test]
    fn picker_texts_follow_the_saved_choices_and_the_tasks_builder() {
        let mut state = ChatState::starting();
        state.prefs.effort = Some("high".into());
        state.prefs.permission_mode = PermissionMode::Bypass;
        state.prefs.last_builder = Builder::Me;
        let mut task = ChatTask::new("/project");
        task.builder = Builder::Claude;
        state.task = Some(task);
        let texts = picker_texts(&state, true);
        assert_eq!(
            texts.effort,
            Some(same("Effort: high", FooterFit::ModelText))
        );
        assert_eq!(
            texts.permissions,
            shortened("Permissions: Bypass", "Bypass")
        );
        assert_eq!(texts.builder, who_builds("Claude builds"));
    }

    #[test]
    fn without_effort_levels_there_is_no_effort_picker() {
        let texts = picker_texts(&ChatState::starting(), false);
        assert_eq!(texts.effort, None);
        assert_eq!(texts.iter().count(), 3);
    }
}
