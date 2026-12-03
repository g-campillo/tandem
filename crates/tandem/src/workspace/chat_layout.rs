//! Pure decisions behind the conversation's layout, kept free of GPUI so they are tested
//! directly: how a wheel beside the Step tab's card scrolls the card.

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

#[cfg(test)]
mod tests {
    use super::*;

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
}
