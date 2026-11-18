//! The usage rings under the composer: which rings show, how full and in what colour, and
//! what each one's hover card says. The figures and their wording follow the user's Claude
//! Code status line.

use super::{
    CacheView, ClockStyle, LimitLevel, cache_status, format_clock_in, format_countdown,
    format_tokens, limit_color_level, pct_elapsed, selected_model, up_to_second,
};
use crate::state::{ChatState, LimitWindow, UsageState};
use chrono::TimeZone;
use tandem_core::chat::DEFAULT_MODEL;

/// What a ring stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RingKind {
    Context,
    FiveHour,
    Weekly,
    /// One model's weekly limit, by the model's name (such as "Fable").
    Scoped(String),
    Cache,
}

impl RingKind {
    /// A name for the ring that stays the same while its figures change, for element ids.
    pub fn key(&self) -> String {
        match self {
            RingKind::Context => "context".into(),
            RingKind::FiveHour => "five-hour".into(),
            RingKind::Weekly => "weekly".into(),
            RingKind::Scoped(name) => format!("scoped-{name}"),
            RingKind::Cache => "cache".into(),
        }
    }
}

/// One line of a ring's hover card.
#[derive(Clone, Debug, PartialEq)]
pub enum CardLine {
    /// The card's main figure, in the ring's colour.
    Figure(String),
    /// Plain text.
    Text(String),
    /// Secondary text.
    Note(String),
    /// A thin bar filled to this percentage (0–100), in the ring's colour.
    Bar(f32),
}

/// One ring under the composer and its hover card.
#[derive(Clone, Debug, PartialEq)]
pub struct RingView {
    pub kind: RingKind,
    /// How much of the ring is filled, 0–100.
    pub fill: f32,
    /// The ring's colour; `None` for an empty grey ring.
    pub level: Option<LimitLevel>,
    /// The short name beside the ring, such as "5h".
    pub caption: String,
    /// What a screen reader says for the ring, such as "Context: 42% used".
    pub label: String,
    /// The hover card's title, such as "5-hour limit".
    pub title: String,
    pub lines: Vec<CardLine>,
}

/// The rings to show at `now_ms`, in order: Context, 5h, Weekly, each model's weekly
/// limit, Cache. A ring without data is left out, and so is a limit whose reset time has
/// passed. `model` and `effort` name what the session runs on, for the context card.
pub fn ring_views(
    usage: &UsageState,
    model: &str,
    effort: Option<&str>,
    now_ms: i64,
) -> Vec<RingView> {
    ring_views_in(usage, model, effort, now_ms, &chrono::Local)
}

/// `ring_views` with clock times in time zone `zone`.
pub fn ring_views_in<Z: TimeZone>(
    usage: &UsageState,
    model: &str,
    effort: Option<&str>,
    now_ms: i64,
    zone: &Z,
) -> Vec<RingView>
where
    Z::Offset: std::fmt::Display,
{
    let limits = [
        (RingKind::FiveHour, usage.five_hour.as_ref()),
        (RingKind::Weekly, usage.seven_day.as_ref()),
    ]
    .into_iter()
    .filter_map(|(kind, window)| Some((kind, window?)))
    .chain(
        usage
            .scoped
            .iter()
            .map(|(name, window)| (RingKind::Scoped(name.clone()), window)),
    )
    .filter_map(|(kind, window)| limit_ring(kind, window, now_ms, zone));
    usage
        .context
        .as_ref()
        .map(|context| {
            let used = whole_percent(context.percent);
            let level = limit_color_level(context.percent);
            let model_line = match effort {
                Some(effort) => format!("{model} · {effort}"),
                None => model.to_owned(),
            };
            RingView {
                kind: RingKind::Context,
                fill: f32::from(used),
                level: Some(level),
                caption: "Context".into(),
                label: format!("Context: {used}% used"),
                title: "Context".into(),
                lines: vec![
                    CardLine::Text(format!(
                        "{} / {} tokens",
                        format_tokens(context.used),
                        format_tokens(context.max)
                    )),
                    CardLine::Figure(format!("{used}% used · {}% left", 100 - used)),
                    CardLine::Bar(f32::from(used)),
                    CardLine::Note(model_line),
                ],
            }
        })
        .into_iter()
        .chain(limits)
        .chain(cache_ring(usage, now_ms, zone))
        .collect()
}

/// A percentage as the status line prints it: rounded and kept within 0–100.
fn whole_percent(pct: f64) -> u8 {
    if pct.is_nan() {
        0
    } else {
        pct.round().clamp(0.0, 100.0) as u8
    }
}

/// When a window resets, in epoch milliseconds.
fn reset_ms(window: &LimitWindow) -> Option<i64> {
    window.resets_at_s.map(|secs| secs.saturating_mul(1000))
}

/// The ring of one plan limit, or `None` once its reset time has passed.
fn limit_ring<Z: TimeZone>(
    kind: RingKind,
    window: &LimitWindow,
    now_ms: i64,
    zone: &Z,
) -> Option<RingView>
where
    Z::Offset: std::fmt::Display,
{
    let resets_ms = reset_ms(window);
    if resets_ms.is_some_and(|resets| resets < now_ms) {
        return None;
    }
    let (caption, title, weekly) = match &kind {
        RingKind::FiveHour => ("5h".to_owned(), "5-hour limit".to_owned(), false),
        RingKind::Scoped(name) => (name.clone(), format!("{name} weekly limit"), true),
        _ => ("Weekly".to_owned(), "Weekly limit".to_owned(), true),
    };
    let used = whole_percent(window.pct);
    let mut lines = vec![
        CardLine::Figure(format!("{used}% used")),
        CardLine::Bar(f32::from(used)),
    ];
    if let Some(resets) = resets_ms {
        let countdown = format_countdown((resets - now_ms).div_euclid(1000), weekly);
        let style = if weekly {
            ClockStyle::Weekday
        } else {
            ClockStyle::Minutes
        };
        let clock = format_clock_in(resets, style, zone);
        lines.push(CardLine::Note(if clock.is_empty() {
            format!("Resets in {countdown}")
        } else {
            format!("Resets in {countdown} · {clock}")
        }));
    }
    Some(RingView {
        kind,
        fill: f32::from(used),
        level: Some(limit_color_level(window.pct)),
        caption,
        label: format!("{title}: {used}% used"),
        title,
        lines,
    })
}

/// The prompt cache's ring: filled by the share of its TTL gone while warm, empty and grey
/// once cold, and left out before any response reported cache tokens.
fn cache_ring<Z: TimeZone>(usage: &UsageState, now_ms: i64, zone: &Z) -> Option<RingView>
where
    Z::Offset: std::fmt::Display,
{
    let (fill, level, label, lines) = match cache_status(usage.cache.as_ref(), now_ms) {
        CacheView::Unknown => return None,
        CacheView::Cold => (
            0,
            None,
            "Prompt cache: cold".to_owned(),
            vec![
                CardLine::Figure("Cold".into()),
                CardLine::Note("The next message re-sends the whole context".into()),
            ],
        ),
        CacheView::Warm {
            left_s,
            expires_at_ms,
            pct_elapsed,
            ttl_secs,
        } => {
            let left = format!("{}:{:02}", left_s / 60, left_s % 60);
            let at = format_clock_in(expires_at_ms, ClockStyle::Seconds, zone);
            (
                pct_elapsed,
                Some(limit_color_level(f64::from(pct_elapsed))),
                format!("Prompt cache: warm, cold in {left}"),
                vec![
                    CardLine::Figure(format!("Warm · cold in {left} · at {at}")),
                    CardLine::Note(format!("{} cache", ttl_name(ttl_secs))),
                ],
            )
        }
    };
    Some(RingView {
        kind: RingKind::Cache,
        fill: f32::from(fill),
        level,
        caption: "Cache".into(),
        label,
        title: "Prompt cache".into(),
        lines,
    })
}

/// A TTL as an adjective: "1-hour", "5-minute", "90-second".
fn ttl_name(secs: u32) -> String {
    if secs.is_multiple_of(3600) {
        format!("{}-hour", secs / 3600)
    } else if secs.is_multiple_of(60) {
        format!("{}-minute", secs / 60)
    } else {
        format!("{secs}-second")
    }
}

/// A model id as people say it: `claude-opus-5-5` as "Opus 5.5", with any date and
/// context suffix dropped. An id that does not start with `claude-` stays as it is.
pub fn model_display_name(id: &str) -> String {
    let Some(rest) = id.strip_prefix("claude-") else {
        return id.to_owned();
    };
    let rest = rest.split('[').next().unwrap_or(rest);
    let mut words = Vec::new();
    let mut version = Vec::new();
    for part in rest.split('-').filter(|part| !part.is_empty()) {
        if part.chars().all(|c| c.is_ascii_digit()) {
            // An eight-digit part is the release date, such as 20250929.
            if part.len() < 8 {
                version.push(part);
            }
        } else {
            let mut chars = part.chars();
            let first = chars.next().map(|c| c.to_uppercase().collect::<String>());
            words.push(first.unwrap_or_default() + chars.as_str());
        }
    }
    if words.is_empty() {
        return id.to_owned();
    }
    let name = words.join(" ");
    if version.is_empty() {
        name
    } else {
        format!("{name} {}", version.join("."))
    }
}

/// The model the context card names: the one the session reported, else the picker's
/// choice.
pub fn session_model_label(state: &ChatState) -> String {
    if let Some(id) = state.usage.model.as_deref().filter(|id| !id.is_empty()) {
        return model_display_name(id);
    }
    match selected_model(state) {
        Some(model) if model.value != DEFAULT_MODEL => model.name.clone(),
        _ => "Default model".into(),
    }
}

/// The effort the context card names: the saved one, when the selected model offers it.
pub fn session_effort(state: &ChatState) -> Option<String> {
    let effort = state.prefs.effort.as_ref()?;
    selected_model(state)
        .filter(|model| model.efforts.contains(effort))
        .map(|_| effort.clone())
}

/// Milliseconds until the rings must be drawn again for what they show to stay right, or
/// `None` when nothing they show changes with time. While a hover card is open its
/// countdown moves every second, so that is just after the next whole second. Otherwise
/// it is the first of: the warm cache ring's fill moving on by a percent (about every
/// hundredth of its TTL), the cache going cold, and a limit's reset time passing (its
/// ring goes away).
pub fn rings_refresh_in(usage: &UsageState, card_open: bool, now_ms: i64) -> Option<u64> {
    // A few milliseconds past the change, so it has happened when the timer fires.
    const PAST_CHANGE_MS: i64 = 5;
    let next = if card_open {
        up_to_second(now_ms + 1)
    } else {
        // A limit's ring shows until its reset time and goes the millisecond after.
        let resets = [usage.five_hour.as_ref(), usage.seven_day.as_ref()]
            .into_iter()
            .flatten()
            .chain(usage.scoped.iter().map(|(_, window)| window))
            .filter_map(reset_ms)
            .filter(|resets| *resets >= now_ms)
            .map(|resets| resets + 1);
        cache_ring_changes_at(usage, now_ms)
            .into_iter()
            .chain(resets)
            .min()?
    };
    Some((next - now_ms + PAST_CHANGE_MS).unsigned_abs())
}

/// The first moment (epoch ms) after `now_ms` at which the warm cache's ring looks
/// different: its fill has moved on by a percent, or the cache is cold. `None` unless the
/// cache is warm.
fn cache_ring_changes_at(usage: &UsageState, now_ms: i64) -> Option<i64> {
    let CacheView::Warm {
        left_s,
        expires_at_ms,
        pct_elapsed: fill,
        ttl_secs,
    } = cache_status(usage.cache.as_ref(), now_ms)
    else {
        return None;
    };
    // The fill only grows as the seconds left run down, so the seconds left at which it
    // first differs are the most seconds below `left_s` with a different fill.
    let moved = |left: u64| pct_elapsed(left, ttl_secs) != fill;
    if left_s == 0 || !moved(0) {
        return Some(expires_at_ms);
    }
    // `moved(low)` holds and `moved(high)` does not.
    let (mut low, mut high) = (0, left_s);
    while high - low > 1 {
        let middle = low + (high - low) / 2;
        if moved(middle) {
            low = middle;
        } else {
            high = middle;
        }
    }
    // The seconds left fall to `low` once fewer than `low + 1` whole seconds remain to
    // the expiry rounded up; `low` is below `left_s`, which came from an i64.
    let fill_moves = up_to_second(expires_at_ms) - (low as i64 + 1) * 1000 + 1;
    Some(fill_moves.min(expires_at_ms))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::ModelChoice;
    use crate::state::{CacheState, ContextUsage};

    /// Monday 2026-11-16 at `hour:minute:second` UTC, in epoch milliseconds.
    fn at(hour: i64, minute: i64, second: i64) -> i64 {
        1_794_787_200_000 + ((hour * 60 + minute) * 60 + second) * 1000
    }

    /// The time the tests look at the rings: Monday 1:26 PM UTC.
    fn now() -> i64 {
        at(13, 26, 0)
    }

    fn views(usage: &UsageState, effort: Option<&str>) -> Vec<RingView> {
        ring_views_in(usage, "Opus 5.5", effort, now(), &chrono::Utc)
    }

    fn window(pct: f64, resets_at_ms: Option<i64>) -> LimitWindow {
        LimitWindow {
            pct,
            resets_at_s: resets_at_ms.map(|ms| ms / 1000),
        }
    }

    fn context(used: u64, max: u64, percent: f64) -> Option<ContextUsage> {
        Some(ContextUsage { used, max, percent })
    }

    fn kinds(views: &[RingView]) -> Vec<RingKind> {
        views.iter().map(|view| view.kind.clone()).collect()
    }

    #[test]
    fn no_ring_shows_without_data() {
        assert_eq!(views(&UsageState::default(), Some("high")), Vec::new());
    }

    #[test]
    fn rings_come_in_the_order_context_limits_model_limits_cache() {
        let in_a_day = Some(at(13, 26, 0) + 86_400_000);
        let usage = UsageState {
            context: context(1000, 200_000, 0.5),
            model: None,
            cache: Some(CacheState {
                at_ms: now(),
                ttl_secs: Some(300),
            }),
            five_hour: Some(window(10.0, in_a_day)),
            seven_day: Some(window(20.0, in_a_day)),
            scoped: vec![
                ("Fable".into(), window(3.0, in_a_day)),
                ("Opus".into(), window(4.0, in_a_day)),
            ],
        };
        assert_eq!(
            kinds(&views(&usage, None)),
            vec![
                RingKind::Context,
                RingKind::FiveHour,
                RingKind::Weekly,
                RingKind::Scoped("Fable".into()),
                RingKind::Scoped("Opus".into()),
                RingKind::Cache,
            ]
        );
    }

    #[test]
    fn the_context_card_reads_like_the_status_line() {
        let usage = UsageState {
            context: context(84_210, 200_000, 42.1),
            ..UsageState::default()
        };
        let rings = views(&usage, Some("xhigh"));
        assert_eq!(
            rings,
            vec![RingView {
                kind: RingKind::Context,
                fill: 42.0,
                level: Some(LimitLevel::Ok),
                caption: "Context".into(),
                label: "Context: 42% used".into(),
                title: "Context".into(),
                lines: vec![
                    CardLine::Text("84.2k / 200k tokens".into()),
                    CardLine::Figure("42% used · 58% left".into()),
                    CardLine::Bar(42.0),
                    CardLine::Note("Opus 5.5 · xhigh".into()),
                ],
            }]
        );
    }

    #[test]
    fn the_context_card_names_only_the_model_when_effort_is_the_default() {
        let usage = UsageState {
            context: context(10, 1_000_000, 0.0),
            ..UsageState::default()
        };
        let rings = views(&usage, None);
        assert_eq!(rings[0].lines[0], CardLine::Text("10 / 1M tokens".into()));
        assert_eq!(rings[0].lines[3], CardLine::Note("Opus 5.5".into()));
    }

    #[test]
    fn the_context_ring_turns_yellow_at_half_and_red_past_eighty_percent() {
        let level = |percent: f64| {
            let usage = UsageState {
                context: context(1, 100, percent),
                ..UsageState::default()
            };
            views(&usage, None)[0].level
        };
        assert_eq!(level(49.0), Some(LimitLevel::Ok));
        assert_eq!(level(50.0), Some(LimitLevel::Warn));
        assert_eq!(level(80.0), Some(LimitLevel::Crit));
    }

    #[test]
    fn a_context_past_its_window_shows_as_full() {
        let usage = UsageState {
            context: context(250_000, 200_000, 125.0),
            ..UsageState::default()
        };
        let ring = &views(&usage, None)[0];
        assert_eq!(ring.fill, 100.0);
        assert_eq!(
            ring.lines[1],
            CardLine::Figure("100% used · 0% left".into())
        );
    }

    #[test]
    fn the_five_hour_card_counts_down_to_its_reset() {
        let usage = UsageState {
            five_hour: Some(window(37.4, Some(at(15, 40, 6)))),
            ..UsageState::default()
        };
        assert_eq!(
            views(&usage, None),
            vec![RingView {
                kind: RingKind::FiveHour,
                fill: 37.0,
                level: Some(LimitLevel::Ok),
                caption: "5h".into(),
                label: "5-hour limit: 37% used".into(),
                title: "5-hour limit".into(),
                lines: vec![
                    CardLine::Figure("37% used".into()),
                    CardLine::Bar(37.0),
                    CardLine::Note("Resets in 2h 14m 06s · 3:40 PM".into()),
                ],
            }]
        );
    }

    #[test]
    fn weekly_cards_count_down_in_days_and_name_the_weekday() {
        let reset = now() + ((3 * 24 + 4) * 3600 + 5 * 60 + 6) * 1000;
        let usage = UsageState {
            seven_day: Some(window(64.0, Some(reset))),
            scoped: vec![("Fable".into(), window(91.0, Some(reset)))],
            ..UsageState::default()
        };
        let rings = views(&usage, None);
        assert_eq!(rings[0].caption, "Weekly");
        assert_eq!(rings[0].title, "Weekly limit");
        assert_eq!(rings[0].level, Some(LimitLevel::Warn));
        assert_eq!(
            rings[0].lines[2],
            CardLine::Note("Resets in 3d 04h 05m 06s · Thu 5:31 PM".into())
        );
        assert_eq!(rings[1].kind, RingKind::Scoped("Fable".into()));
        assert_eq!(rings[1].caption, "Fable");
        assert_eq!(rings[1].title, "Fable weekly limit");
        assert_eq!(rings[1].label, "Fable weekly limit: 91% used");
        assert_eq!(rings[1].level, Some(LimitLevel::Crit));
        assert_eq!(rings[1].lines[2], rings[0].lines[2]);
    }

    #[test]
    fn a_limit_whose_reset_time_has_passed_is_hidden() {
        let usage = UsageState {
            five_hour: Some(window(90.0, Some(now() - 1000))),
            seven_day: Some(window(20.0, Some(now()))),
            scoped: vec![("Fable".into(), window(5.0, Some(now() - 60_000)))],
            ..UsageState::default()
        };
        assert_eq!(kinds(&views(&usage, None)), vec![RingKind::Weekly]);
    }

    #[test]
    fn a_limit_without_a_reset_time_leaves_out_the_reset_line() {
        let usage = UsageState {
            five_hour: Some(window(12.0, None)),
            ..UsageState::default()
        };
        assert_eq!(
            views(&usage, None)[0].lines,
            vec![CardLine::Figure("12% used".into()), CardLine::Bar(12.0)]
        );
    }

    #[test]
    fn a_limit_past_100_percent_shows_as_full() {
        let usage = UsageState {
            five_hour: Some(window(130.0, None)),
            ..UsageState::default()
        };
        let ring = &views(&usage, None)[0];
        assert_eq!(ring.fill, 100.0);
        assert_eq!(ring.lines[0], CardLine::Figure("100% used".into()));
        assert_eq!(ring.level, Some(LimitLevel::Crit));
    }

    #[test]
    fn a_warm_cache_shows_the_share_of_its_ttl_gone_and_when_it_goes_cold() {
        // Written 108 s ago with a 5-minute TTL: 3:12 left, cold at 1:29:12 PM.
        let usage = UsageState {
            cache: Some(CacheState {
                at_ms: now() - 108_000,
                ttl_secs: Some(300),
            }),
            ..UsageState::default()
        };
        assert_eq!(
            views(&usage, None),
            vec![RingView {
                kind: RingKind::Cache,
                fill: 36.0,
                level: Some(LimitLevel::Ok),
                caption: "Cache".into(),
                label: "Prompt cache: warm, cold in 3:12".into(),
                title: "Prompt cache".into(),
                lines: vec![
                    CardLine::Figure("Warm · cold in 3:12 · at 1:29:12 PM".into()),
                    CardLine::Note("5-minute cache".into()),
                ],
            }]
        );
    }

    #[test]
    fn a_one_hour_cache_counts_down_in_minutes_and_seconds() {
        let usage = UsageState {
            cache: Some(CacheState {
                at_ms: now() - 1000,
                ttl_secs: Some(3600),
            }),
            ..UsageState::default()
        };
        let ring = &views(&usage, None)[0];
        assert_eq!(
            ring.lines,
            vec![
                CardLine::Figure("Warm · cold in 59:59 · at 2:25:59 PM".into()),
                CardLine::Note("1-hour cache".into()),
            ]
        );
        assert_eq!(ring.level, Some(LimitLevel::Ok));
    }

    #[test]
    fn the_cache_ring_turns_yellow_and_red_as_its_ttl_runs_out() {
        let level = |elapsed_s: i64| {
            let usage = UsageState {
                cache: Some(CacheState {
                    at_ms: now() - elapsed_s * 1000,
                    ttl_secs: Some(300),
                }),
                ..UsageState::default()
            };
            views(&usage, None)[0].level
        };
        assert_eq!(level(148), Some(LimitLevel::Ok));
        assert_eq!(level(150), Some(LimitLevel::Warn));
        assert_eq!(level(240), Some(LimitLevel::Crit));
    }

    #[test]
    fn a_cold_cache_is_an_empty_grey_ring() {
        for cache in [
            CacheState {
                at_ms: now() - 300_000,
                ttl_secs: Some(300),
            },
            CacheState {
                at_ms: now(),
                ttl_secs: None,
            },
        ] {
            let usage = UsageState {
                cache: Some(cache),
                ..UsageState::default()
            };
            assert_eq!(
                views(&usage, None),
                vec![RingView {
                    kind: RingKind::Cache,
                    fill: 0.0,
                    level: None,
                    caption: "Cache".into(),
                    label: "Prompt cache: cold".into(),
                    title: "Prompt cache".into(),
                    lines: vec![
                        CardLine::Figure("Cold".into()),
                        CardLine::Note("The next message re-sends the whole context".into()),
                    ],
                }]
            );
        }
    }

    #[test]
    fn ttls_other_than_five_minutes_and_an_hour_are_named_too() {
        let note = |ttl_secs: u32| {
            let usage = UsageState {
                cache: Some(CacheState {
                    at_ms: now(),
                    ttl_secs: Some(ttl_secs),
                }),
                ..UsageState::default()
            };
            views(&usage, None)[0].lines[1].clone()
        };
        assert_eq!(note(7200), CardLine::Note("2-hour cache".into()));
        assert_eq!(note(600), CardLine::Note("10-minute cache".into()));
        assert_eq!(note(90), CardLine::Note("90-second cache".into()));
    }

    #[test]
    fn ring_keys_stay_apart() {
        let keys: Vec<String> = [
            RingKind::Context,
            RingKind::FiveHour,
            RingKind::Weekly,
            RingKind::Scoped("Fable".into()),
            RingKind::Scoped("Opus".into()),
            RingKind::Cache,
        ]
        .iter()
        .map(RingKind::key)
        .collect();
        let mut unique = keys.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), keys.len());
    }

    #[test]
    fn model_ids_read_as_names_and_versions() {
        for (id, name) in [
            ("claude-opus-5-5", "Opus 5.5"),
            ("claude-sonnet-4-5-20250929", "Sonnet 4.5"),
            ("claude-3-5-haiku-20241022", "Haiku 3.5"),
            ("claude-opus-4-1[1m]", "Opus 4.1"),
            ("claude-fable", "Fable"),
            ("claude-", "claude-"),
            ("gpt-5", "gpt-5"),
            ("opus", "opus"),
        ] {
            assert_eq!(model_display_name(id), name, "{id}");
        }
    }

    fn chat(model: &str, reported: Option<&str>) -> ChatState {
        let mut state = ChatState::starting();
        state.models = vec![ModelChoice {
            value: "opus".into(),
            name: "Opus".into(),
            description: String::new(),
            efforts: Vec::new(),
        }];
        state.prefs.model = model.into();
        state.usage.model = reported.map(str::to_owned);
        state
    }

    #[test]
    fn the_context_card_names_the_model_the_session_reported() {
        assert_eq!(
            session_model_label(&chat("opus", Some("claude-opus-5-5"))),
            "Opus 5.5"
        );
        assert_eq!(session_model_label(&chat("opus", None)), "Opus");
        assert_eq!(
            session_model_label(&chat(DEFAULT_MODEL, None)),
            "Default model"
        );
    }

    #[test]
    fn the_context_card_names_the_effort_only_when_the_model_offers_it() {
        let mut state = chat("opus", None);
        state.models[0].efforts = vec!["high".into(), "xhigh".into()];
        state.prefs.effort = Some("xhigh".into());
        assert_eq!(session_effort(&state).as_deref(), Some("xhigh"));
        state.prefs.effort = Some("max".into());
        assert_eq!(session_effort(&state), None);
        state.prefs.effort = None;
        assert_eq!(session_effort(&state), None);
        state.prefs.model = "haiku".into();
        state.prefs.effort = Some("high".into());
        assert_eq!(
            session_effort(&state),
            None,
            "a model Claude Code did not list"
        );
    }

    fn cache(at_ms: i64, ttl_secs: u32) -> UsageState {
        UsageState {
            cache: Some(CacheState {
                at_ms,
                ttl_secs: Some(ttl_secs),
            }),
            ..UsageState::default()
        }
    }

    /// The cache ring's fill and colour at `now_ms`.
    fn cache_look(usage: &UsageState, now_ms: i64) -> Option<(f32, Option<LimitLevel>)> {
        ring_views_in(usage, "Opus 5.5", None, now_ms, &chrono::Utc)
            .into_iter()
            .find(|ring| ring.kind == RingKind::Cache)
            .map(|ring| (ring.fill, ring.level))
    }

    #[test]
    fn nothing_that_changes_with_time_needs_no_refresh() {
        assert_eq!(rings_refresh_in(&UsageState::default(), false, now()), None);
        let cold = UsageState {
            context: context(1000, 200_000, 0.5),
            cache: Some(CacheState {
                at_ms: now() - 300_000,
                ttl_secs: Some(300),
            }),
            five_hour: Some(window(10.0, None)),
            seven_day: Some(window(10.0, Some(now() - 1000))),
            ..UsageState::default()
        };
        assert_eq!(rings_refresh_in(&cold, false, now()), None);
    }

    #[test]
    fn an_open_card_counts_down_just_after_each_whole_second() {
        assert_eq!(
            rings_refresh_in(&UsageState::default(), true, now()),
            Some(1005)
        );
        assert_eq!(
            rings_refresh_in(&cache(now(), 3600), true, now() + 250),
            Some(755)
        );
    }

    #[test]
    fn a_warm_cache_wakes_the_rings_when_its_fill_moves_on_a_percent() {
        // A 1-hour cache: its fill reaches 1% once 18 s are gone, then moves every 36 s.
        let hour = cache(now(), 3600);
        assert_eq!(rings_refresh_in(&hour, false, now()), Some(17_006));
        assert_eq!(rings_refresh_in(&hour, false, now() + 17_006), Some(36_000));
        assert_eq!(
            cache_look(&hour, now() + 17_006).map(|look| look.0),
            Some(1.0)
        );
        // A 5-minute cache moves every 3 s.
        let five = cache(now() - 108_000, 300);
        assert_eq!(rings_refresh_in(&five, false, now() + 1_006), Some(3_000));
    }

    #[test]
    fn the_cache_ring_looks_the_same_until_the_refresh_and_different_at_it() {
        for (usage, from) in [
            (cache(now(), 3600), now()),
            (cache(now() - 1_234_567, 3600), now()),
            (cache(now() - 108_000, 300), now() + 250),
            (cache(now() - 149_400, 300), now()),
            (cache(now(), 90), now() + 999),
        ] {
            let mut at = from;
            for _ in 0..5 {
                let wait = rings_refresh_in(&usage, false, at).unwrap() as i64;
                let before = cache_look(&usage, at);
                assert_eq!(
                    cache_look(&usage, at + wait - 6),
                    before,
                    "{usage:?} at {at}"
                );
                assert_ne!(cache_look(&usage, at + wait), before, "{usage:?} at {at}");
                at += wait;
            }
        }
    }

    #[test]
    fn a_full_cache_ring_wakes_the_rings_when_it_goes_cold() {
        let usage = cache(now() - 299_500, 300);
        assert_eq!(
            cache_look(&usage, now()),
            Some((100.0, Some(LimitLevel::Crit)))
        );
        assert_eq!(rings_refresh_in(&usage, false, now()), Some(505));
        assert_eq!(cache_look(&usage, now() + 505), Some((0.0, None)));
        assert_eq!(rings_refresh_in(&usage, false, now() + 505), None);
    }

    #[test]
    fn a_limit_wakes_the_rings_when_its_reset_passes() {
        let usage = UsageState {
            five_hour: Some(window(10.0, Some(now() + 3 * 3_600_000))),
            seven_day: Some(window(10.0, Some(now() + 2 * 3_600_000))),
            scoped: vec![("Fable".into(), window(5.0, Some(now() + 5 * 3_600_000)))],
            ..UsageState::default()
        };
        assert_eq!(rings_refresh_in(&usage, false, now()), Some(7_200_006));
        assert_eq!(
            kinds(&ring_views_in(
                &usage,
                "Opus 5.5",
                None,
                now() + 7_200_006,
                &chrono::Utc
            )),
            vec![RingKind::FiveHour, RingKind::Scoped("Fable".into())]
        );
        let soon = UsageState {
            five_hour: Some(window(10.0, Some(now() + 600_000))),
            ..UsageState::default()
        };
        assert_eq!(
            rings_refresh_in(&soon, false, now()),
            Some(600_006),
            "a reset within the hour does not tick every second"
        );
    }

    #[test]
    fn the_rings_wake_for_whichever_change_comes_first() {
        let usage = UsageState {
            five_hour: Some(window(10.0, Some(now() + 10_000))),
            ..cache(now(), 3600)
        };
        assert_eq!(rings_refresh_in(&usage, false, now()), Some(10_006));
    }
}
