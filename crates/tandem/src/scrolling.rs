//! Scroll areas that keep the two scroll directions apart. A horizontal wheel or swipe
//! scrolls only what scrolls sideways, and a vertical one only what scrolls up and down;
//! neither is turned into the other. GPUI and the toolkit both do turn them by default:
//! an area that scrolls one way takes the other axis' delta as its own, so a vertical
//! wheel over a wide code block scrolled it sideways while the chat around it scrolled
//! down.
//!
//! The keyboard reaches them too: an area whose content overflows is a Tab stop with the
//! focus ring (and stays one while it has the focus), and while it has the focus the
//! arrows, Page Up/Down, Home and End scroll it.
use gpui_kit::component::scroll::{ScrollableMask, Scrollbar, ScrollbarMode};
use gpui_kit::component::{StyledExt as _, ThemeStyled as _};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, Axis, Div, ElementId, FocusHandle, InteractiveElement, IntoElement,
    ParentElement, Pixels, Point, RenderOnce, Role, ScrollHandle, SharedString, Size, Stateful,
    StatefulInteractiveElement, StyleRefinement, Styled, Window, canvas, div, point, px,
};

/// How far one arrow press scrolls, in pixels.
const LINE: f32 = 40.;

/// Pure: where a scroll area moves for `key` (GPUI's name: "up", "down", "pageup",
/// "pagedown", "home", "end", "left", "right") along `axis`. `at` is the distance from
/// the start now, `max` the furthest it can go, `page` the area's length on that axis.
/// `None` for a key that does not scroll that axis. The result stays in `0..=max`.
pub fn scroll_for_key(axis: Axis, key: &str, at: f32, max: f32, page: f32) -> Option<f32> {
    let step = (page - LINE).max(LINE);
    let next = match (axis, key) {
        (Axis::Vertical, "up") | (Axis::Horizontal, "left") => at - LINE,
        (Axis::Vertical, "down") | (Axis::Horizontal, "right") => at + LINE,
        (Axis::Vertical, "pageup") => at - step,
        (Axis::Vertical, "pagedown") => at + step,
        (_, "home") => 0.,
        (_, "end") => max,
        _ => return None,
    };
    Some(next.clamp(0., max.max(0.)))
}

/// Pure: the scroll offset a scroll area at `offset` moves to for `key`, along the first
/// of `axes` that the key scrolls (see [`scroll_for_key`]); the other axis keeps its
/// offset. `max` is the area's [`ScrollHandle::max_offset`] and `page` its size. GPUI
/// offsets are negative: the distance from the start is `-offset`. `None` when no axis
/// takes the key.
fn offset_for_key(
    axes: &[Axis],
    key: &str,
    offset: Point<Pixels>,
    max: Point<Pixels>,
    page: Size<Pixels>,
) -> Option<Point<Pixels>> {
    axes.iter().find_map(|&axis| {
        let (at, max, page) = match axis {
            Axis::Vertical => (-offset.y, max.y, page.height),
            Axis::Horizontal => (-offset.x, max.x, page.width),
        };
        let at = px(-scroll_for_key(
            axis,
            key,
            f32::from(at),
            f32::from(max),
            f32::from(page),
        )?);
        Some(match axis {
            Axis::Vertical => point(offset.x, at),
            Axis::Horizontal => point(at, offset.y),
        })
    })
}

/// Pure: the child to scroll into view now: `now` when it is not the one revealed last.
pub fn reveal_needed(last: Option<usize>, now: Option<usize>) -> Option<usize> {
    now.filter(|now| Some(*now) != last)
}

/// Pure: the axes a box whose content overflows as `overflow` says (taller, wider)
/// scrolls along from the keyboard, up and down first.
fn scroll_axes(overflow: (bool, bool)) -> Vec<Axis> {
    let (tall, wide) = overflow;
    [(tall, Axis::Vertical), (wide, Axis::Horizontal)]
        .into_iter()
        .filter_map(|(overflows, axis)| overflows.then_some(axis))
        .collect()
}

/// Pure: whether a scroll area is a Tab stop: when its keyboard use is on (`keyboard`)
/// and its content overflows (`overflows`), or while it has the focus (`focused`), so
/// the focus never drops out of an area whose content shrank under it.
fn keyboard_stop(keyboard: bool, overflows: bool, focused: bool) -> bool {
    keyboard && (overflows || focused)
}

/// The focus handle, kept between frames, of the scroll area with `id`: a Tab stop.
fn area_focus(id: &ElementId, window: &mut Window, cx: &mut App) -> FocusHandle {
    window
        .use_keyed_state(SharedString::from(format!("{id}-focus")), cx, |_, cx| {
            cx.focus_handle().tab_stop(true)
        })
        .read(cx)
        .clone()
}

/// Makes `area`, the scroll area of `handle`, a scroll view the keyboard reaches through
/// `focus`: while the area itself has the focus, an arrow, Page Up/Down, Home or End with
/// no modifier moves it along the first of `axes` that the key scrolls. The caller draws
/// the focus ring on a box around the area: on the area, the ring would be clipped by it
/// and add to how far it scrolls.
fn keyboard_scroll(
    area: Stateful<Div>,
    handle: &ScrollHandle,
    focus: &FocusHandle,
    axes: Vec<Axis>,
) -> Stateful<Div> {
    let (handle, own) = (handle.clone(), focus.clone());
    area.track_focus(focus)
        .role(Role::ScrollView)
        .on_key_down(move |event, window, cx| {
            if !own.is_focused(window) || event.keystroke.modifiers.modified() {
                return;
            }
            let Some(offset) = offset_for_key(
                &axes,
                &event.keystroke.key,
                handle.offset(),
                handle.max_offset(),
                handle.bounds().size,
            ) else {
                return;
            };
            handle.set_offset(offset);
            window.refresh();
            cx.stop_propagation();
        })
}

/// Pure: the room a scroll area keeps along an edge for its scroll bar, so that no row
/// lies under the bar's track, which takes every press inside it while the bar shows:
/// the track's whole width while the content overflows across that edge (`overflows`),
/// none otherwise. The theme gives the track no width of its own.
fn bar_room(overflows: bool) -> Pixels {
    if overflows {
        Scrollbar::width()
    } else {
        px(0.)
    }
}

/// Pure: the room a [`ScrollBlock`] keeps at the right and at the bottom of its content,
/// for the bars of content that overflows as `overflow` says (taller, wider).
fn block_room(overflow: (bool, bool)) -> (Pixels, Pixels) {
    (bar_room(overflow.0), bar_room(overflow.1))
}

/// Content that scrolls up and down only, with a scroll bar whenever it is taller than the
/// area, which the keyboard reaches: Tab stops on it while it overflows, with the focus
/// ring, and the arrows, Page Up/Down, Home and End scroll it. Style it like the div it
/// replaces: the styles apply to the outer box, and the children stack in a column with
/// the outer box's gap.
#[derive(IntoElement)]
pub struct VerticalScroll {
    id: ElementId,
    style: StyleRefinement,
    children: Vec<AnyElement>,
    /// Make the area a Tab stop that scrolls from the keyboard.
    keyboard: bool,
    /// The area's accessible name.
    label: Option<SharedString>,
    /// The caller's scroll handle, used instead of the one keyed by `id`.
    handle: Option<ScrollHandle>,
}

/// A [`VerticalScroll`] with `id`, which keeps its scroll position between frames.
pub fn vertical_scroll(id: impl Into<ElementId>) -> VerticalScroll {
    VerticalScroll {
        id: id.into(),
        style: StyleRefinement::default(),
        children: Vec::new(),
        keyboard: true,
        label: None,
        handle: None,
    }
}

impl VerticalScroll {
    /// Scrolls with `handle` instead of a handle kept under the area's id, for an area whose
    /// view reads or moves its offset, like the chat step card's wheel routing.
    pub fn track_scroll(mut self, handle: &ScrollHandle) -> Self {
        self.handle = Some(handle.clone());
        self
    }

    /// Whether the area is a Tab stop that scrolls from the keyboard; on unless turned off,
    /// as for a popup whose owner keeps the focus.
    pub fn keyboard(mut self, on: bool) -> Self {
        self.keyboard = on;
        self
    }

    /// Names the area for assistive technology.
    pub fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }
}

impl Styled for VerticalScroll {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for VerticalScroll {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for VerticalScroll {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let handle = match self.handle {
            Some(handle) => handle,
            None => window
                .use_keyed_state(self.id.clone(), cx, |_, _| ScrollHandle::default())
                .read(cx)
                .clone(),
        };
        // The bar follows whether the content was taller than the area when last laid out.
        // The watch compares both ways, so content wider than the area does not ask for
        // a frame after every frame.
        let drawn = overflow(&handle);
        let mut area = div()
            .id(self.id.clone())
            .track_scroll(&handle)
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .restrict_scroll_to_axis()
            .pr(bar_room(drawn.0))
            .children(self.children);
        area.style().gap = self.style.gap.clone();
        let focus = self.keyboard.then(|| area_focus(&self.id, window, cx));
        let focused = focus.as_ref().is_some_and(|focus| focus.is_focused(window));
        let stop = focus.filter(|_| keyboard_stop(self.keyboard, drawn.0, focused));
        let ring = stop.is_some() && focused;
        let area = match &stop {
            Some(focus) => keyboard_scroll(area, &handle, focus, vec![Axis::Vertical])
                .when_some(self.label, |area, label| area.aria_label(label)),
            // Nothing to scroll: no Tab stop, but the area keeps its name.
            None => area.when_some(self.label, |area, label| {
                area.role(Role::Group).aria_label(label)
            }),
        };
        // The box the area fills carries the focus ring and the bar, inside the outer box's
        // padding, so the bar lies along the rows' right edge, in the room they leave it
        // (`bar_room`).
        let frame = div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .when(ring, |frame| frame.focus_ring_style(window, cx))
            .child(area)
            .children(overflow_bars(&handle, (drawn.0, false)));
        div()
            .relative()
            .flex()
            .flex_col()
            .min_h_0()
            .min_w_0()
            .refine_style(&self.style)
            .child(frame)
            .child(overflow_watch(handle, drawn))
    }
}

/// Content that scrolls sideways only, with a scroll bar along its bottom edge whenever
/// the content is wider than the area, which the keyboard reaches: Tab stops on it while
/// it overflows, with the focus ring, and the left and right arrows, Home and End scroll
/// it. Style it like the `div` it replaces: the styles apply to the area's outer box, and
/// the children are laid out in a row that grows with them.
#[derive(IntoElement)]
pub struct SideScroll {
    id: ElementId,
    style: StyleRefinement,
    children: Vec<AnyElement>,
    /// Keep a strip under wide content for the bar, instead of drawing it over the content.
    strip: bool,
    /// Make the area a Tab stop that scrolls from the keyboard.
    keyboard: bool,
    /// The child to scroll into view when it is not the one revealed last.
    reveal: Option<usize>,
    /// Centre the children on the row's cross axis.
    center: bool,
}

/// A [`SideScroll`] with `id`, which keeps its scroll position between frames.
pub fn side_scroll(id: impl Into<ElementId>) -> SideScroll {
    SideScroll {
        id: id.into(),
        style: StyleRefinement::default(),
        children: Vec::new(),
        strip: true,
        keyboard: true,
        reveal: None,
        center: false,
    }
}

impl SideScroll {
    /// Draws the bar over the bottom of the content, for a row that has no room to grow,
    /// like the tab bar.
    pub fn bar_over_content(mut self) -> Self {
        self.strip = false;
        self
    }

    /// Whether the area is a Tab stop that scrolls from the keyboard; on unless turned off,
    /// as for a row of controls that are Tab stops themselves.
    pub fn keyboard(mut self, on: bool) -> Self {
        self.keyboard = on;
        self
    }

    /// Scrolls the child at this index into view when it differs from the one revealed
    /// last, as for the active tab of a tab bar. Only the area's own children count, so
    /// add the items directly, without a wrapper.
    pub fn reveal(mut self, index: Option<usize>) -> Self {
        self.reveal = index;
        self
    }

    /// Centres the children vertically in the area.
    pub fn center_children(mut self) -> Self {
        self.center = true;
        self
    }
}

impl Styled for SideScroll {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for SideScroll {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for SideScroll {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let handle = window
            .use_keyed_state(self.id.clone(), cx, |_, _| ScrollHandle::default())
            .read(cx)
            .clone();
        // Whether the content was wider than the area when last laid out. The bar and its
        // strip follow it (the toolkit's always-shown bar shows even when nothing
        // overflows); the canvas below asks for another frame when it changes.
        let wide = handle.max_offset().x > px(0.);
        // The handle scrolls to the child at the next layout, once it knows where it is.
        let revealed = window.use_keyed_state(
            SharedString::from(format!("{}-revealed", self.id)),
            cx,
            |_, _| None::<usize>,
        );
        if let Some(index) = reveal_needed(*revealed.read(cx), self.reveal) {
            handle.scroll_to_item(index);
            revealed.update(cx, |last, _| *last = Some(index));
        }
        let area = div()
            .id(self.id.clone())
            .track_scroll(&handle)
            .flex()
            .flex_row()
            .flex_1()
            .min_w_0()
            .when(self.center, |area| area.items_center())
            .overflow_x_scroll()
            .restrict_scroll_to_axis()
            .when(self.strip, |area| area.pb(bar_room(wide)))
            .children(self.children);
        let focus = self.keyboard.then(|| area_focus(&self.id, window, cx));
        let focused = focus.as_ref().is_some_and(|focus| focus.is_focused(window));
        let stop = focus.filter(|_| keyboard_stop(self.keyboard, wide, focused));
        let ring = stop.is_some() && focused;
        let area = match &stop {
            Some(focus) => keyboard_scroll(area, &handle, focus, vec![Axis::Horizontal]),
            // Nothing to scroll: no Tab stop.
            None => area,
        };
        let watched = handle.clone();
        let watch = canvas(
            move |_, window, _| {
                if (watched.max_offset().x > px(0.)) != wide {
                    window.refresh();
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_0();
        // The outer box, the one its caller styles, carries the focus ring.
        div()
            .flex()
            .min_w_0()
            .refine_style(&self.style)
            .when(ring, |outer| outer.focus_ring_style(window, cx))
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(area)
                    .child(watch)
                    .when(wide, |wrapper| {
                        wrapper.child(Scrollbar::horizontal(&handle).mode(ScrollbarMode::Always))
                    }),
            )
    }
}

/// A box of code or output at most `max_height` tall, which scrolls up and down inside
/// itself when its content is taller and sideways when it is wider. A vertical wheel or
/// swipe scrolls the box until it reaches its top or bottom, then the area around it (GPUI
/// would scroll both at once). A scroll bar shows along each edge the content overflows.
/// The keyboard reaches it: Tab stops on it while it overflows, with the focus ring, the
/// up and down arrows, Page Up/Down, Home and End scroll it up and down while it is
/// taller, and the left and right arrows sideways while it is wider. Style it like the
/// `div` it replaces: the styles apply to the box, and the children are stacked inside it
/// at their own width.
#[derive(IntoElement)]
pub struct ScrollBlock {
    id: ElementId,
    max_height: Pixels,
    style: StyleRefinement,
    children: Vec<AnyElement>,
    /// Make the area a Tab stop that scrolls from the keyboard.
    keyboard: bool,
}

/// A [`ScrollBlock`] with `id`, which keeps its scroll position between frames, at most
/// `max_height` tall.
pub fn scroll_block(id: impl Into<ElementId>, max_height: Pixels) -> ScrollBlock {
    ScrollBlock {
        id: id.into(),
        max_height,
        style: StyleRefinement::default(),
        children: Vec::new(),
        keyboard: true,
    }
}

impl ScrollBlock {
    /// Whether the box is a Tab stop that scrolls from the keyboard; on unless turned off.
    #[expect(dead_code, reason = "no box turns the keyboard off yet")]
    pub fn keyboard(mut self, on: bool) -> Self {
        self.keyboard = on;
        self
    }
}

impl Styled for ScrollBlock {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for ScrollBlock {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for ScrollBlock {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let handle = window
            .use_keyed_state(self.id.clone(), cx, |_, _| ScrollHandle::default())
            .read(cx)
            .clone();
        // The bars and the strips kept for them follow which ways the content overflowed
        // when last laid out.
        let drawn = overflow(&handle);
        let (right, bottom) = block_room(drawn);
        let area = div()
            .id(self.id.clone())
            .track_scroll(&handle)
            .flex()
            .flex_row()
            .items_start()
            .w_full()
            .min_w_0()
            .max_h(self.max_height)
            .overflow_scroll()
            .restrict_scroll_to_axis()
            .child(
                div()
                    .flex_none()
                    .min_w_full()
                    .pr(right)
                    .pb(bottom)
                    .children(self.children),
            );
        let focus = self.keyboard.then(|| area_focus(&self.id, window, cx));
        let focused = focus.as_ref().is_some_and(|focus| focus.is_focused(window));
        let (tall, wide) = drawn;
        let stop = focus.filter(|_| keyboard_stop(self.keyboard, tall || wide, focused));
        let ring = stop.is_some() && focused;
        let area = match &stop {
            Some(focus) => keyboard_scroll(area, &handle, focus, scroll_axes(drawn)),
            // Nothing to scroll: no Tab stop.
            None => area,
        };
        let bar = overflow_bars(&handle, drawn);
        // The box, the one its caller styles, carries the focus ring.
        div()
            .relative()
            .flex()
            .flex_col()
            .min_w_0()
            .refine_style(&self.style)
            .when(ring, |block| block.focus_ring_style(window, cx))
            .child(area)
            // Takes a vertical wheel or swipe while the box can still move that way, and
            // leaves it to the area around the box once it cannot.
            .child(ScrollableMask::new(Axis::Vertical, &handle).id(self.id))
            .child(overflow_watch(handle, drawn))
            .children(bar)
    }
}

/// Which ways the content of the scroll area that `handle` tracks overflowed when it was
/// last laid out: whether it was taller, and whether it was wider, than the area.
pub fn overflow(handle: &ScrollHandle) -> (bool, bool) {
    let max = handle.max_offset();
    (max.y > px(0.), max.x > px(0.))
}

/// The scroll bars, always shown, for the scroll area of `handle` whose content overflows
/// as `overflow` says (taller, wider): one along each edge it overflows.
pub fn overflow_bars(handle: &ScrollHandle, overflow: (bool, bool)) -> Option<Scrollbar> {
    let bar = match overflow {
        (true, true) => Scrollbar::new(handle),
        (true, false) => Scrollbar::vertical(handle),
        (false, true) => Scrollbar::horizontal(handle),
        (false, false) => return None,
    };
    Some(bar.mode(ScrollbarMode::Always))
}

/// An empty element that asks for another frame once the overflow of the scroll area of
/// `handle` (see [`overflow`]) is no longer the `drawn` one, so bars drawn from it follow
/// the content. Put it after the area.
pub fn overflow_watch(handle: ScrollHandle, drawn: (bool, bool)) -> impl IntoElement {
    canvas(
        move |_, window, _| {
            if overflow(&handle) != drawn {
                window.refresh();
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_0()
}

#[cfg(test)]
mod tests {
    use super::{
        bar_room, block_room, keyboard_stop, offset_for_key, reveal_needed, scroll_axes,
        scroll_for_key,
    };
    use gpui_kit::component::scroll::Scrollbar;
    use gpui_kit::{Axis, point, px, size};

    #[test]
    fn arrows_scroll_a_line_and_stop_at_the_start() {
        assert_eq!(
            scroll_for_key(Axis::Vertical, "down", 0., 1000., 300.),
            Some(40.)
        );
        assert_eq!(
            scroll_for_key(Axis::Vertical, "up", 0., 1000., 300.),
            Some(0.)
        );
    }

    #[test]
    fn page_keys_scroll_a_page_less_a_line() {
        assert_eq!(
            scroll_for_key(Axis::Vertical, "pagedown", 0., 1000., 300.),
            Some(260.)
        );
        assert_eq!(
            scroll_for_key(Axis::Vertical, "pageup", 100., 1000., 300.),
            Some(0.)
        );
    }

    #[test]
    fn home_and_end_go_to_the_start_and_the_end() {
        assert_eq!(
            scroll_for_key(Axis::Vertical, "end", 0., 1000., 300.),
            Some(1000.)
        );
        assert_eq!(
            scroll_for_key(Axis::Vertical, "home", 500., 1000., 300.),
            Some(0.)
        );
    }

    #[test]
    fn scrolling_stops_at_the_end() {
        assert_eq!(
            scroll_for_key(Axis::Vertical, "down", 990., 1000., 300.),
            Some(1000.)
        );
    }

    #[test]
    fn an_area_that_does_not_overflow_stays_at_the_start() {
        for key in ["up", "down", "pageup", "pagedown", "home", "end"] {
            assert_eq!(
                scroll_for_key(Axis::Vertical, key, 0., 0., 300.),
                Some(0.),
                "{key}"
            );
        }
    }

    #[test]
    fn left_right_home_and_end_scroll_sideways() {
        assert_eq!(
            scroll_for_key(Axis::Horizontal, "right", 0., 500., 200.),
            Some(40.)
        );
        assert_eq!(
            scroll_for_key(Axis::Horizontal, "left", 0., 500., 200.),
            Some(0.)
        );
        assert_eq!(
            scroll_for_key(Axis::Horizontal, "end", 0., 500., 200.),
            Some(500.)
        );
    }

    #[test]
    fn keys_that_do_not_scroll_an_axis_give_none() {
        assert_eq!(scroll_for_key(Axis::Horizontal, "up", 0., 500., 200.), None);
        assert_eq!(scroll_for_key(Axis::Vertical, "left", 0., 500., 200.), None);
        assert_eq!(
            scroll_for_key(Axis::Horizontal, "pagedown", 0., 500., 200.),
            None
        );
        assert_eq!(scroll_for_key(Axis::Vertical, "a", 0., 500., 200.), None);
        assert_eq!(scroll_for_key(Axis::Horizontal, "a", 0., 500., 200.), None);
    }

    #[test]
    fn a_key_moves_the_offset_on_its_axis_and_keeps_the_other() {
        let max = point(px(500.), px(1000.));
        let page = size(px(200.), px(300.));
        assert_eq!(
            offset_for_key(
                &[Axis::Vertical],
                "down",
                point(px(-20.), px(-100.)),
                max,
                page
            ),
            Some(point(px(-20.), px(-140.)))
        );
        assert_eq!(
            offset_for_key(
                &[Axis::Horizontal],
                "right",
                point(px(-10.), px(-5.)),
                max,
                page
            ),
            Some(point(px(-50.), px(-5.)))
        );
    }

    #[test]
    fn a_key_moves_the_first_axis_that_takes_it() {
        let max = point(px(500.), px(1000.));
        let page = size(px(200.), px(300.));
        let offset = point(px(-100.), px(-100.));
        let both = [Axis::Vertical, Axis::Horizontal];
        assert_eq!(
            offset_for_key(&both, "left", offset, max, page),
            Some(point(px(-60.), px(-100.)))
        );
        assert_eq!(
            offset_for_key(&both, "home", offset, max, page),
            Some(point(px(-100.), px(0.)))
        );
        assert_eq!(
            offset_for_key(&[Axis::Horizontal], "home", offset, max, page),
            Some(point(px(0.), px(-100.)))
        );
        assert_eq!(
            offset_for_key(&[Axis::Horizontal], "down", offset, max, page),
            None
        );
        assert_eq!(offset_for_key(&[], "down", offset, max, page), None);
    }

    #[test]
    fn reveal_only_a_new_index() {
        assert_eq!(reveal_needed(None, Some(2)), Some(2));
        assert_eq!(reveal_needed(Some(2), Some(2)), None);
        assert_eq!(reveal_needed(Some(2), None), None);
    }

    #[test]
    fn rows_keep_clear_of_the_whole_bar_track_only_while_the_bar_shows() {
        assert_eq!(bar_room(true), Scrollbar::width());
        assert_eq!(bar_room(false), px(0.));
    }

    #[test]
    fn a_block_keeps_room_for_each_bar_it_shows() {
        assert_eq!(block_room((true, false)), (Scrollbar::width(), px(0.)));
        assert_eq!(block_room((false, true)), (px(0.), Scrollbar::width()));
        assert_eq!(
            block_room((true, true)),
            (Scrollbar::width(), Scrollbar::width())
        );
        assert_eq!(block_room((false, false)), (px(0.), px(0.)));
    }

    #[test]
    fn only_an_area_with_something_to_scroll_is_a_tab_stop() {
        assert!(keyboard_stop(true, true, false));
        assert!(!keyboard_stop(true, false, false));
        assert!(keyboard_stop(true, false, true));
        assert!(!keyboard_stop(false, true, true));
    }

    #[test]
    fn a_box_scrolls_along_the_ways_it_overflows_up_and_down_first() {
        assert_eq!(
            scroll_axes((true, true)),
            vec![Axis::Vertical, Axis::Horizontal]
        );
        assert_eq!(scroll_axes((true, false)), vec![Axis::Vertical]);
        assert_eq!(scroll_axes((false, true)), vec![Axis::Horizontal]);
        assert_eq!(scroll_axes((false, false)), Vec::<Axis>::new());
    }
}
