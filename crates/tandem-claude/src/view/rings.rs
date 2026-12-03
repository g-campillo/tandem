//! The usage rings under the composer: which rings show, how full and in what colour, and
//! what each one's hover card says. The figures and their wording follow the user's Claude
//! Code status line.

use super::{
    CacheView, ClockStyle, LimitLevel, cache_status, format_clock_in, format_countdown,
    format_tokens, limit_color_level, selected_model, up_to_second,
};
use crate::state::{
    ChatState, ContextCategories, ContextCategory, ContextCategoryKind, ContextUsage, LimitWindow,
    UsageState,
};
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
    /// The whole context window as one bar (see `StackBar`).
    Stack(StackBar),
    /// One part of the context window, with a small bar of its own.
    Part(PartLine),
}

/// The context window as one bar: the parts in use side by side from the left, the free
/// rest as the empty track, the compaction buffer at the right end, and a dashed line
/// where auto-compact runs.
#[derive(Clone, Debug, PartialEq)]
pub struct StackBar {
    /// Each part in use, in order: its colour and its share of the window (0–100). They
    /// add up to 100 at most; a part that would run past the end is cut.
    pub used: Vec<(PartTone, f32)>,
    /// The compaction buffer's share of the window at the right end, cut so it never
    /// covers a part in use; 0 without a buffer.
    pub buffer: f32,
    /// Where auto-compact runs, as a share of the window (0–100); `None` while it is
    /// off or unknown.
    pub marker: Option<f32>,
}

/// One row of the context card: a part's colour, name, figure and share of the window.
#[derive(Clone, Debug, PartialEq)]
pub struct PartLine {
    pub tone: PartTone,
    /// Such as "System prompt".
    pub name: String,
    /// Its tokens and share of the window, such as "3.1k · 2%".
    pub figure: String,
    /// Its share of the window (0–100), for its own bar.
    pub pct: f32,
}

/// The colour a part of the context window is drawn in: one per category Claude Code
/// names. The drawing code picks the actual colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartTone {
    SystemPrompt,
    SystemTools,
    McpTools,
    McpInstructions,
    CustomAgents,
    MemoryFiles,
    Skills,
    Messages,
    /// A category Tandem does not know yet.
    Other,
    /// The free rest of the window.
    Free,
    /// The room Claude Code keeps for compacting.
    Buffer,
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
    /// Secondary text at the right of the title, such as "84.2k / 200k (42%)".
    pub aside: Option<String>,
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
        .map(|context| context_ring(context, usage.context_categories.as_ref(), model, effort))
        .into_iter()
        .chain(limits)
        .chain(cache_ring(usage, now_ms, zone))
        .collect()
}

/// The context ring and its card: the tokens used of the window beside the title, then
/// what fills the window once Claude Code has counted it (else one bar), then the model.
fn context_ring(
    context: &ContextUsage,
    categories: Option<&ContextCategories>,
    model: &str,
    effort: Option<&str>,
) -> RingView {
    let used = whole_percent(context.percent);
    let model_line = match effort {
        Some(effort) => format!("{model} · {effort}"),
        None => model.to_owned(),
    };
    let mut lines = context_breakdown(context, categories).unwrap_or_else(|| {
        vec![
            CardLine::Figure(format!("{used}% used · {}% left", 100 - used)),
            CardLine::Bar(f32::from(used)),
        ]
    });
    lines.push(CardLine::Note(model_line));
    RingView {
        kind: RingKind::Context,
        fill: f32::from(used),
        level: Some(limit_color_level(context.percent)),
        caption: "Context".into(),
        label: format!("Context: {used}% used"),
        title: "Context window".into(),
        aside: Some(format!(
            "{} / {} ({used}%)",
            format_tokens(context.used),
            format_tokens(context.max)
        )),
        lines,
    }
}

/// The context card's breakdown: the whole window as one bar, a row per part that holds
/// tokens (the parts in use in Claude Code's order, then the free rest, then the compaction
/// buffer), and where auto-compact runs. The messages are what `context.used` leaves after
/// the other parts in use, so a live figure from a running turn moves the messages and the
/// free rest while the other parts keep their last count. `None` without categories, or
/// when they were measured against another window.
fn context_breakdown(
    context: &ContextUsage,
    categories: Option<&ContextCategories>,
) -> Option<Vec<CardLine>> {
    let categories = categories.filter(|c| c.max == context.max && context.max > 0)?;
    let max = context.max;
    let of_kind =
        |kind: ContextCategoryKind| categories.rows.iter().filter(move |row| row.kind == kind);
    let is_messages = |row: &ContextCategory| row.id.as_deref() == Some("messages");
    let fixed = of_kind(ContextCategoryKind::Used)
        .filter(|row| !is_messages(row))
        .fold(0_u64, |sum, row| sum.saturating_add(row.tokens));
    let messages = context.used.saturating_sub(fixed);

    let mut used: Vec<(PartTone, String, u64)> = Vec::new();
    let mut messages_placed = false;
    for row in of_kind(ContextCategoryKind::Used) {
        let tokens = if is_messages(row) {
            if messages_placed {
                continue;
            }
            messages_placed = true;
            messages
        } else {
            row.tokens
        };
        let (tone, name) = part_identity(row);
        used.push((tone, name, tokens));
    }
    if !messages_placed {
        used.push((PartTone::Messages, "Messages".into(), messages));
    }
    used.retain(|(_, _, tokens)| *tokens > 0);

    let buffer =
        of_kind(ContextCategoryKind::Buffer).fold(0_u64, |sum, row| sum.saturating_add(row.tokens));
    let buffer_part = of_kind(ContextCategoryKind::Buffer)
        .next()
        .map(part_identity);
    let free = max
        .saturating_sub(fixed.saturating_add(messages))
        .saturating_sub(buffer);
    let compact_at = categories.auto_compact_at.filter(|at| *at > 0 && *at < max);

    let mut room = 100.0_f32;
    let stack = StackBar {
        used: used
            .iter()
            .filter_map(|(tone, _, tokens)| {
                let width = share(*tokens, max).min(room);
                room -= width;
                (width > 0.0).then_some((*tone, width))
            })
            .collect(),
        buffer: share(buffer, max).min(room).max(0.0),
        marker: compact_at.map(|at| share(at, max)),
    };

    let mut lines = vec![CardLine::Stack(stack)];
    lines.extend(
        used.into_iter()
            .map(|(tone, name, tokens)| CardLine::Part(part_line(tone, name, tokens, max))),
    );
    if free > 0 {
        lines.push(CardLine::Part(part_line(
            PartTone::Free,
            "Free space".into(),
            free,
            max,
        )));
    }
    if let Some((tone, name)) = buffer_part.filter(|_| buffer > 0) {
        lines.push(CardLine::Part(part_line(tone, name, buffer, max)));
    }
    if let Some(at) = compact_at {
        lines.push(CardLine::Note(format!(
            "Auto-compact at {} ({}%)",
            format_tokens(at),
            whole_percent(at as f64 * 100.0 / max as f64)
        )));
    }
    Some(lines)
}

/// The colour and name of a category in the context card: Tandem's own for the ids it
/// knows, else Claude Code's name in neutral grey.
fn part_identity(row: &ContextCategory) -> (PartTone, String) {
    let known = match row.id.as_deref() {
        Some("system_prompt") => Some((PartTone::SystemPrompt, "System prompt")),
        Some("system_tools") => Some((PartTone::SystemTools, "System tools")),
        Some("mcp_tools") => Some((PartTone::McpTools, "MCP tools")),
        Some("mcp_instructions") => Some((PartTone::McpInstructions, "MCP instructions")),
        Some("custom_agents") => Some((PartTone::CustomAgents, "Custom agents")),
        Some("memory_files") => Some((PartTone::MemoryFiles, "Memory files")),
        Some("skills") => Some((PartTone::Skills, "Skills")),
        Some("messages") => Some((PartTone::Messages, "Messages")),
        Some("autocompact_buffer") => Some((PartTone::Buffer, "Autocompact buffer")),
        Some("compact_buffer") => Some((PartTone::Buffer, "Compact buffer")),
        _ => None,
    };
    match known {
        Some((tone, name)) => (tone, name.to_owned()),
        None if row.kind == ContextCategoryKind::Buffer => (PartTone::Buffer, row.name.clone()),
        None => (PartTone::Other, row.name.clone()),
    }
}

/// One row of the context card: a part's tokens and its share of the window.
fn part_line(tone: PartTone, name: String, tokens: u64, max: u64) -> PartLine {
    PartLine {
        tone,
        name,
        figure: format!("{} · {}", format_tokens(tokens), share_text(tokens, max)),
        pct: share(tokens, max).min(100.0),
    }
}

/// A share of the window as a percentage, not clamped. `max` is above 0.
fn share(tokens: u64, max: u64) -> f32 {
    (tokens as f64 * 100.0 / max as f64) as f32
}

/// A share of the window as a row prints it: "<1%" for a sliver, else whole percent.
fn share_text(tokens: u64, max: u64) -> String {
    let pct = tokens as f64 * 100.0 / max as f64;
    if tokens > 0 && pct < 0.5 {
        "<1%".into()
    } else {
        format!("{}%", pct.round() as u64)
    }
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

/// Whether a window's reset time has passed, which takes its ring away.
fn reset_passed(window: &LimitWindow, now_ms: i64) -> bool {
    reset_ms(window).is_some_and(|resets| resets < now_ms)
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
    if reset_passed(window, now_ms) {
        return None;
    }
    let resets_ms = reset_ms(window);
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
        aside: None,
        lines,
    })
}

/// The prompt cache's ring: full when the last response wrote the cache, emptying as its TTL
/// runs out, yellow once half of the TTL has gone and red at 80 %; empty and grey once cold,
/// and left out before any response reported cache tokens.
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
                100 - pct_elapsed,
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
        aside: None,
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

/// Milliseconds until the rings must be drawn again, or `None` while no ring shows. While
/// any ring shows they are drawn again just after every whole second, so countdowns, the
/// cache ring and a limit passing its reset move on in step with the clock.
pub fn rings_refresh_in(usage: &UsageState, now_ms: i64) -> Option<u64> {
    // A few milliseconds past the second, so the countdowns have moved on when the timer fires.
    const PAST_SECOND_MS: i64 = 5;
    if !any_ring_shows(usage, now_ms) {
        return None;
    }
    Some((up_to_second(now_ms + 1) - now_ms + PAST_SECOND_MS).unsigned_abs())
}

/// Whether `ring_views` shows any ring at `now_ms`.
fn any_ring_shows(usage: &UsageState, now_ms: i64) -> bool {
    usage.context.is_some()
        || usage.cache.is_some()
        || [usage.five_hour.as_ref(), usage.seven_day.as_ref()]
            .into_iter()
            .flatten()
            .chain(usage.scoped.iter().map(|(_, window)| window))
            .any(|window| !reset_passed(window, now_ms))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::ModelChoice;
    use crate::state::CacheState;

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

    fn category(
        id: Option<&str>,
        name: &str,
        tokens: u64,
        kind: ContextCategoryKind,
    ) -> ContextCategory {
        ContextCategory {
            id: id.map(str::to_owned),
            name: name.into(),
            tokens,
            kind,
        }
    }

    /// A share of a 200k window, as the card works it out.
    fn pct(tokens: u64) -> f32 {
        (tokens as f64 * 100.0 / 200_000.0) as f32
    }

    /// What the mock SDK's context answer says fills a 200k window at 84,210 tokens.
    fn mock_categories() -> ContextCategories {
        use ContextCategoryKind::{Buffer, Free, Used};
        ContextCategories {
            max: 200_000,
            rows: vec![
                category(Some("system_prompt"), "System prompt", 3100, Used),
                category(Some("system_tools"), "System tools", 14_200, Used),
                category(Some("mcp_tools"), "MCP tools", 1300, Used),
                category(Some("memory_files"), "Memory files", 2400, Used),
                category(Some("skills"), "Skills", 900, Used),
                category(Some("messages"), "Messages", 62_310, Used),
                category(
                    Some("autocompact_buffer"),
                    "Autocompact buffer",
                    33_000,
                    Buffer,
                ),
                category(Some("free_space"), "Free space", 82_790, Free),
            ],
            auto_compact_at: Some(167_000),
        }
    }

    fn part(tone: PartTone, name: &str, figure: &str, tokens: u64) -> CardLine {
        CardLine::Part(PartLine {
            tone,
            name: name.into(),
            figure: figure.into(),
            pct: pct(tokens),
        })
    }

    /// The context card of `used` tokens of `max` with `categories`, and no effort.
    fn context_card(used: u64, max: u64, percent: f64, categories: ContextCategories) -> RingView {
        let usage = UsageState {
            context: context(used, max, percent),
            context_categories: Some(categories),
            ..UsageState::default()
        };
        views(&usage, None).remove(0)
    }

    /// The card's part rows by name and figure.
    fn part_figures(ring: &RingView) -> Vec<(String, String)> {
        ring.lines
            .iter()
            .filter_map(|line| match line {
                CardLine::Part(part) => Some((part.name.clone(), part.figure.clone())),
                _ => None,
            })
            .collect()
    }

    fn stack(ring: &RingView) -> &StackBar {
        ring.lines
            .iter()
            .find_map(|line| match line {
                CardLine::Stack(bar) => Some(bar),
                _ => None,
            })
            .expect("a stacked bar")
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
            context_categories: None,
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
                title: "Context window".into(),
                aside: Some("84.2k / 200k (42%)".into()),
                lines: vec![
                    CardLine::Figure("42% used · 58% left".into()),
                    CardLine::Bar(42.0),
                    CardLine::Note("Opus 5.5 · xhigh".into()),
                ],
            }]
        );
    }

    #[test]
    fn the_context_card_shows_what_fills_the_window() {
        let usage = UsageState {
            context: context(84_210, 200_000, 42.1),
            context_categories: Some(mock_categories()),
            ..UsageState::default()
        };
        assert_eq!(
            views(&usage, Some("xhigh")),
            vec![RingView {
                kind: RingKind::Context,
                fill: 42.0,
                level: Some(LimitLevel::Ok),
                caption: "Context".into(),
                label: "Context: 42% used".into(),
                title: "Context window".into(),
                aside: Some("84.2k / 200k (42%)".into()),
                lines: vec![
                    CardLine::Stack(StackBar {
                        used: vec![
                            (PartTone::SystemPrompt, pct(3100)),
                            (PartTone::SystemTools, pct(14_200)),
                            (PartTone::McpTools, pct(1300)),
                            (PartTone::MemoryFiles, pct(2400)),
                            (PartTone::Skills, pct(900)),
                            (PartTone::Messages, pct(62_310)),
                        ],
                        buffer: pct(33_000),
                        marker: Some(pct(167_000)),
                    }),
                    part(PartTone::SystemPrompt, "System prompt", "3.1k · 2%", 3100),
                    part(PartTone::SystemTools, "System tools", "14.2k · 7%", 14_200),
                    part(PartTone::McpTools, "MCP tools", "1.3k · 1%", 1300),
                    part(PartTone::MemoryFiles, "Memory files", "2.4k · 1%", 2400),
                    part(PartTone::Skills, "Skills", "900 · <1%", 900),
                    part(PartTone::Messages, "Messages", "62.3k · 31%", 62_310),
                    part(PartTone::Free, "Free space", "82.8k · 41%", 82_790),
                    part(PartTone::Buffer, "Autocompact buffer", "33k · 17%", 33_000),
                    CardLine::Note("Auto-compact at 167k (84%)".into()),
                    CardLine::Note("Opus 5.5 · xhigh".into()),
                ],
            }]
        );
    }

    #[test]
    fn a_live_figure_moves_the_messages_and_the_free_space() {
        let before = context_card(84_210, 200_000, 42.1, mock_categories());
        let ring = context_card(90_000, 200_000, 45.0, mock_categories());
        assert_eq!(ring.aside.as_deref(), Some("90k / 200k (45%)"));
        assert!(
            ring.lines
                .contains(&part(PartTone::Messages, "Messages", "68.1k · 34%", 68_100))
        );
        assert!(
            ring.lines
                .contains(&part(PartTone::Free, "Free space", "77k · 39%", 77_000))
        );
        assert_eq!(stack(&ring).used[5], (PartTone::Messages, pct(68_100)));
        let moved = ["Messages", "Free space"];
        let unchanged = |ring: &RingView| -> Vec<(String, String)> {
            part_figures(ring)
                .into_iter()
                .filter(|(name, _)| !moved.contains(&name.as_str()))
                .collect()
        };
        assert_eq!(unchanged(&ring), unchanged(&before));
        assert_eq!(unchanged(&ring).len(), 6);
    }

    #[test]
    fn a_context_past_the_auto_compact_point_cuts_the_buffer() {
        let ring = context_card(190_000, 200_000, 95.0, mock_categories());
        let figures = part_figures(&ring);
        assert!(figures.contains(&("Messages".into(), "168.1k · 84%".into())));
        assert!(
            !figures.iter().any(|(name, _)| name == "Free space"),
            "no free space left"
        );
        assert!(figures.contains(&("Autocompact buffer".into(), "33k · 17%".into())));
        let bar = stack(&ring);
        assert!((bar.buffer - 5.0).abs() < 0.01, "buffer {}", bar.buffer);
        let used: f32 = bar.used.iter().map(|(_, width)| width).sum();
        assert!(used <= 100.01, "used {used}");
    }

    #[test]
    fn a_figure_below_the_fixed_parts_shows_no_messages() {
        let ring = context_card(10_000, 200_000, 5.0, mock_categories());
        let figures = part_figures(&ring);
        assert!(!figures.iter().any(|(name, _)| name == "Messages"));
        assert!(
            !stack(&ring)
                .used
                .iter()
                .any(|(tone, _)| *tone == PartTone::Messages)
        );
        assert!(figures.contains(&("Free space".into(), "145.1k · 73%".into())));
    }

    #[test]
    fn unknown_and_empty_categories() {
        use ContextCategoryKind::{Buffer, Used};
        let categories = ContextCategories {
            max: 200_000,
            rows: vec![
                category(Some("system_prompt"), "System prompt", 3000, Used),
                category(None, "Plugins", 500, Used),
                category(Some("brand_new"), "Brand new", 700, Used),
                category(Some("mcp_instructions"), "MCP server instructions", 0, Used),
                category(Some("compact_buffer"), "Compact buffer", 3000, Buffer),
            ],
            auto_compact_at: None,
        };
        let ring = context_card(10_000, 200_000, 5.0, categories);
        let parts: Vec<&CardLine> = ring
            .lines
            .iter()
            .filter(|line| matches!(line, CardLine::Part(_)))
            .collect();
        assert_eq!(
            parts,
            vec![
                &part(PartTone::SystemPrompt, "System prompt", "3k · 2%", 3000),
                &part(PartTone::Other, "Plugins", "500 · <1%", 500),
                &part(PartTone::Other, "Brand new", "700 · <1%", 700),
                &part(PartTone::Messages, "Messages", "5.8k · 3%", 5800),
                &part(PartTone::Free, "Free space", "187k · 94%", 187_000),
                &part(PartTone::Buffer, "Compact buffer", "3k · 2%", 3000),
            ]
        );
        let bar = stack(&ring);
        assert_eq!(bar.marker, None);
        assert_eq!(bar.buffer, pct(3000));
        assert!(
            !ring.lines.iter().any(
                |line| matches!(line, CardLine::Note(note) if note.starts_with("Auto-compact"))
            )
        );
        assert_eq!(ring.lines.last(), Some(&CardLine::Note("Opus 5.5".into())));
    }

    #[test]
    fn categories_of_another_window_give_the_plain_card() {
        let ring = context_card(84_210, 1_000_000, 8.4, mock_categories());
        assert_eq!(ring.aside.as_deref(), Some("84.2k / 1M (8%)"));
        assert_eq!(
            ring.lines,
            vec![
                CardLine::Figure("8% used · 92% left".into()),
                CardLine::Bar(8.0),
                CardLine::Note("Opus 5.5".into()),
            ]
        );
    }

    #[test]
    fn no_marker_when_auto_compact_runs_at_the_end_of_the_window() {
        let categories = ContextCategories {
            auto_compact_at: Some(200_000),
            ..mock_categories()
        };
        let ring = context_card(84_210, 200_000, 42.1, categories);
        assert_eq!(stack(&ring).marker, None);
        assert!(
            !ring.lines.iter().any(
                |line| matches!(line, CardLine::Note(note) if note.starts_with("Auto-compact"))
            )
        );
    }

    #[test]
    fn the_context_card_names_only_the_model_when_effort_is_the_default() {
        let usage = UsageState {
            context: context(10, 1_000_000, 0.0),
            ..UsageState::default()
        };
        let rings = views(&usage, None);
        assert_eq!(rings[0].aside.as_deref(), Some("10 / 1M (0%)"));
        assert_eq!(
            rings[0].lines.last(),
            Some(&CardLine::Note("Opus 5.5".into()))
        );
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
            ring.lines[0],
            CardLine::Figure("100% used · 0% left".into())
        );
        assert_eq!(ring.aside.as_deref(), Some("250k / 200k (100%)"));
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
                aside: None,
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
    fn a_warm_cache_shows_the_share_of_its_ttl_left_and_when_it_goes_cold() {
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
                fill: 64.0,
                level: Some(LimitLevel::Ok),
                caption: "Cache".into(),
                label: "Prompt cache: warm, cold in 3:12".into(),
                title: "Prompt cache".into(),
                aside: None,
                lines: vec![
                    CardLine::Figure("Warm · cold in 3:12 · at 1:29:12 PM".into()),
                    CardLine::Note("5-minute cache".into()),
                ],
            }]
        );
    }

    #[test]
    fn the_cache_ring_starts_full_and_empties_as_its_ttl_runs_out() {
        let look = |gone_ms: i64| {
            let ring = &views(&cache(now() - gone_ms, 300), None)[0];
            (ring.fill, ring.level)
        };
        assert_eq!(look(0), (100.0, Some(LimitLevel::Ok)));
        assert_eq!(look(60_000), (80.0, Some(LimitLevel::Ok)));
        assert_eq!(look(150_000), (50.0, Some(LimitLevel::Warn)));
        assert_eq!(look(240_000), (20.0, Some(LimitLevel::Crit)));
        assert_eq!(
            look(299_500),
            (0.0, Some(LimitLevel::Crit)),
            "still warm with one second left"
        );
        assert_eq!(look(300_000), (0.0, None), "cold");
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
                    aside: None,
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

    #[test]
    fn without_a_ring_the_rings_are_not_redrawn() {
        assert_eq!(rings_refresh_in(&UsageState::default(), now()), None);
        let expired = UsageState {
            five_hour: Some(window(10.0, Some(now() - 1000))),
            scoped: vec![("Fable".into(), window(5.0, Some(now() - 1000)))],
            ..UsageState::default()
        };
        assert_eq!(rings_refresh_in(&expired, now()), None);
    }

    #[test]
    fn shown_rings_are_redrawn_just_after_each_whole_second() {
        let only_context = UsageState {
            context: context(1000, 200_000, 0.5),
            ..UsageState::default()
        };
        assert_eq!(rings_refresh_in(&only_context, now()), Some(1005));
        assert_eq!(rings_refresh_in(&only_context, now() + 250), Some(755));
        assert_eq!(rings_refresh_in(&only_context, now() + 999), Some(6));
        assert_eq!(
            rings_refresh_in(&cache(now() - 300_000, 300), now()),
            Some(1005),
            "a cold cache still shows a grey ring"
        );
        assert_eq!(rings_refresh_in(&cache(now(), 3600), now() + 1), Some(1004));
        let no_reset = UsageState {
            five_hour: Some(window(12.0, None)),
            ..UsageState::default()
        };
        assert_eq!(rings_refresh_in(&no_reset, now()), Some(1005));
    }

    #[test]
    fn a_limit_ring_is_redrawn_until_its_reset_passes() {
        let usage = UsageState {
            five_hour: Some(window(10.0, Some(now() + 2000))),
            ..UsageState::default()
        };
        assert_eq!(rings_refresh_in(&usage, now()), Some(1005));
        assert_eq!(
            rings_refresh_in(&usage, now() + 2000),
            Some(1005),
            "still shown at the reset itself"
        );
        assert_eq!(rings_refresh_in(&usage, now() + 2001), None);
    }

    #[test]
    fn the_redraw_follows_whether_any_ring_shows() {
        let passed = Some(now() - 1000);
        let cases = [
            UsageState::default(),
            UsageState {
                context: context(1000, 200_000, 0.5),
                ..UsageState::default()
            },
            cache(now() - 108_000, 300),
            cache(now() - 300_000, 300),
            UsageState {
                five_hour: Some(window(10.0, passed)),
                seven_day: Some(window(20.0, passed)),
                scoped: vec![("Fable".into(), window(5.0, passed))],
                ..UsageState::default()
            },
            UsageState {
                five_hour: Some(window(10.0, passed)),
                seven_day: Some(window(20.0, Some(now() + 86_400_000))),
                ..UsageState::default()
            },
            UsageState {
                scoped: vec![("Fable".into(), window(5.0, Some(now() + 3000)))],
                ..UsageState::default()
            },
        ];
        for usage in &cases {
            for at in [now(), now() + 5_000] {
                assert_eq!(
                    rings_refresh_in(usage, at).is_some(),
                    !ring_views_in(usage, "Opus 5.5", None, at, &chrono::Utc).is_empty(),
                    "{usage:?} at {at}"
                );
            }
        }
    }
}
