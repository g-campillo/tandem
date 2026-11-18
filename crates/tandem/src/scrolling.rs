//! Scroll areas that keep the two scroll directions apart. A horizontal wheel or swipe
//! scrolls only what scrolls sideways, and a vertical one only what scrolls up and down;
//! neither is turned into the other. GPUI and the toolkit both do turn them by default:
//! an area that scrolls one way takes the other axis' delta as its own, so a vertical
//! wheel over a wide code block scrolled it sideways while the chat around it scrolled
//! down.
use gpui_kit::component::StyledExt as _;
use gpui_kit::component::scroll::{ScrollableMask, Scrollbar, ScrollbarMode};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, Axis, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    RenderOnce, ScrollHandle, StatefulInteractiveElement, StyleRefinement, Styled, Window, canvas,
    div, px,
};

/// Content that scrolls sideways only, with a scroll bar along its bottom edge whenever
/// the content is wider than the area. Style it like the `div` it replaces: the styles
/// apply to the area's outer box, and the children are laid out in a row that grows with
/// them.
#[derive(IntoElement)]
pub struct SideScroll {
    id: ElementId,
    style: StyleRefinement,
    children: Vec<AnyElement>,
    /// Keep a strip under wide content for the bar, instead of drawing it over the content.
    strip: bool,
}

/// A [`SideScroll`] with `id`, which keeps its scroll position between frames.
pub fn side_scroll(id: impl Into<ElementId>) -> SideScroll {
    SideScroll {
        id: id.into(),
        style: StyleRefinement::default(),
        children: Vec::new(),
        strip: true,
    }
}

impl SideScroll {
    /// Draws the bar over the bottom of the content, for a row that has no room to grow,
    /// like the tab bar.
    pub fn bar_over_content(mut self) -> Self {
        self.strip = false;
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

/// The strip kept under wide content for the scroll bar's thumb, so the thumb does not
/// cover the last line: the toolkit draws it 4 px from the edge, up to 8 px thick.
const BAR_SPACE: f32 = 12.;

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
        let area = div()
            .id(self.id.clone())
            .track_scroll(&handle)
            .flex()
            .flex_row()
            .flex_1()
            .min_w_0()
            .overflow_x_scroll()
            .restrict_scroll_to_axis()
            .when(wide && self.strip, |area| area.pb(px(BAR_SPACE)))
            .children(self.children);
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
        div().flex().min_w_0().refine_style(&self.style).child(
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
/// Style it like the `div` it replaces: the styles apply to the box, and the children are
/// stacked inside it at their own width.
#[derive(IntoElement)]
pub struct ScrollBlock {
    id: ElementId,
    max_height: Pixels,
    style: StyleRefinement,
    children: Vec<AnyElement>,
}

/// A [`ScrollBlock`] with `id`, which keeps its scroll position between frames, at most
/// `max_height` tall.
pub fn scroll_block(id: impl Into<ElementId>, max_height: Pixels) -> ScrollBlock {
    ScrollBlock {
        id: id.into(),
        max_height,
        style: StyleRefinement::default(),
        children: Vec::new(),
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
        let (tall, wide) = drawn;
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
                    .when(tall, |content| content.pr(px(BAR_SPACE)))
                    .when(wide, |content| content.pb(px(BAR_SPACE)))
                    .children(self.children),
            );
        let bar = overflow_bars(&handle, drawn);
        div()
            .relative()
            .flex()
            .flex_col()
            .min_w_0()
            .refine_style(&self.style)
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

/// Keeps a vertical scroll area from taking a horizontal wheel or swipe as its own.
pub trait VerticalOnly: StatefulInteractiveElement + Sized {
    fn vertical_only(self) -> Self {
        self.overflow_y_scroll().restrict_scroll_to_axis()
    }
}

impl<E: StatefulInteractiveElement + Sized> VerticalOnly for E {}
