//! Pure decisions of the Agents view's terminal pane: where it sits in the row of panels,
//! whether it can show, and how wide it is.
use crate::appearance::PANEL_INSET;
use tandem_core::windows::{SidebarSide, TerminalPaneWidth};

/// The registry title of ⌃`, whose shortcut the title bar button's tooltip shows.
pub(super) const TOGGLE_TERMINAL: &str = "Toggle Terminal";
/// The title bar button's accessible name and tooltip label.
pub(super) const TOGGLE_TERMINAL_LABEL: &str = "Toggle terminal";
/// Why the pane cannot show with no conversation selected.
pub(super) const NO_PROJECT: &str = "Open a folder to use the terminal";
/// Why the pane cannot show for a project whose folder is gone.
pub(super) const FOLDER_MISSING: &str = "Can’t find this project’s folder.";
/// The narrowest the pane gets.
pub(super) const TERMINAL_MIN: f32 = 320.;
/// What the pane leaves the conversation when the window allows it.
pub(super) const CONVERSATION_MIN: f32 = 360.;

/// A panel of the Agents view's row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Panel {
    Sidebar,
    /// The conversation, or what shows with none selected.
    Middle,
    Terminal,
}

/// The panels from left to right. The sidebar is first on the left and last on the right.
/// The terminal, when it shows, comes right after the conversation.
pub(super) fn panel_order(side: SidebarSide, terminal: bool) -> Vec<Panel> {
    let mut order = vec![Panel::Middle];
    if terminal {
        order.push(Panel::Terminal);
    }
    match side {
        SidebarSide::Left => order.insert(0, Panel::Sidebar),
        SidebarSide::Right => order.push(Panel::Sidebar),
    }
    order
}

/// Why the pane cannot show for the selected `project` (its key), or `None` when it can.
/// `missing` tells whether a project folder is gone.
pub(super) fn terminal_unavailable(
    project: Option<&str>,
    missing: impl Fn(&str) -> bool,
) -> Option<&'static str> {
    match project {
        None => Some(NO_PROJECT),
        Some(project) if missing(project) => Some(FOLDER_MISSING),
        Some(_) => None,
    }
}

/// The pane's width for a wanted `width` in a window `window_width` wide, beside a sidebar
/// `sidebar` wide. It is at least `TERMINAL_MIN` and at most half the window. It also
/// leaves the conversation `CONVERSATION_MIN` when the window is wide enough for both
/// minimums; otherwise the pane's own minimum wins. A width that is not finite is the
/// default.
pub(super) fn pane_width(width: f32, window_width: f32, sidebar: f32) -> f32 {
    // The sidebar, the row's padding on both sides and the gaps between three panels.
    let taken = sidebar + 4. * PANEL_INSET;
    let most = (window_width / 2.)
        .min(window_width - taken - CONVERSATION_MIN)
        .max(TERMINAL_MIN);
    let width = if width.is_finite() {
        width
    } else {
        TerminalPaneWidth::DEFAULT
    };
    width.clamp(TERMINAL_MIN, most)
}

/// The pane's width while its left edge is dragged to `pointer_x`, in a row of panels
/// whose right edge is at `row_right`. The pane ends at the row's padding, or at the gap
/// before the sidebar, `sidebar` wide, when the sidebar is on the right.
pub(super) fn dragged_width(
    pointer_x: f32,
    row_right: f32,
    side: SidebarSide,
    sidebar: f32,
) -> f32 {
    let right = match side {
        SidebarSide::Left => row_right - PANEL_INSET,
        SidebarSide::Right => row_right - PANEL_INSET - sidebar - PANEL_INSET,
    };
    right - pointer_x
}

#[cfg(test)]
mod tests {
    // Not `super::*`: it brings GPUI's `test` attribute in place of the standard one.
    use super::{
        FOLDER_MISSING, NO_PROJECT, Panel, dragged_width, pane_width, panel_order,
        terminal_unavailable,
    };
    use crate::appearance::PANEL_INSET;
    use tandem_core::windows::SidebarSide;

    #[test]
    fn the_sidebar_comes_first_on_the_left_and_last_on_the_right() {
        assert_eq!(
            panel_order(SidebarSide::Left, false),
            [Panel::Sidebar, Panel::Middle]
        );
        assert_eq!(
            panel_order(SidebarSide::Right, false),
            [Panel::Middle, Panel::Sidebar]
        );
    }

    #[test]
    fn the_terminal_comes_right_after_the_conversation_on_either_side() {
        assert_eq!(
            panel_order(SidebarSide::Left, true),
            [Panel::Sidebar, Panel::Middle, Panel::Terminal]
        );
        assert_eq!(
            panel_order(SidebarSide::Right, true),
            [Panel::Middle, Panel::Terminal, Panel::Sidebar]
        );
    }

    #[test]
    fn the_terminal_needs_a_selected_project_whose_folder_exists() {
        assert_eq!(terminal_unavailable(None, |_| false), Some(NO_PROJECT));
        assert_eq!(
            terminal_unavailable(Some("/gone"), |root| root == "/gone"),
            Some(FOLDER_MISSING)
        );
        assert_eq!(terminal_unavailable(Some("/here"), |_| false), None);
    }

    #[test]
    fn the_pane_keeps_a_width_inside_its_limits() {
        assert_eq!(pane_width(480., 1600., 260.), 480.);
    }

    #[test]
    fn the_pane_is_never_narrower_than_320() {
        assert_eq!(pane_width(100., 1600., 260.), 320.);
    }

    #[test]
    fn the_pane_is_at_most_half_the_window() {
        assert_eq!(pane_width(1200., 1600., 260.), 800.);
    }

    #[test]
    fn the_conversation_keeps_360_when_the_window_allows_it() {
        // 1100 less the sidebar and padding (284) and the conversation's 360.
        assert_eq!(pane_width(600., 1100., 260.), 456.);
    }

    #[test]
    fn the_pane_keeps_its_minimum_in_a_window_too_narrow_for_both() {
        // 900 is the window's minimum width.
        assert_eq!(pane_width(480., 900., 260.), 320.);
    }

    #[test]
    fn a_width_that_is_not_finite_is_the_default() {
        assert_eq!(pane_width(f32::NAN, 1600., 260.), 480.);
    }

    #[test]
    fn dragging_the_edge_measures_from_the_row_padding_with_the_sidebar_on_the_left() {
        // 1600 less the row's padding (6) and the pointer at 1000.
        assert_eq!(dragged_width(1000., 1600., SidebarSide::Left, 260.), 594.);
    }

    #[test]
    fn dragging_the_edge_measures_from_the_sidebar_gap_with_the_sidebar_on_the_right() {
        // 1600 less the padding, the sidebar and the gap before it (272), and the pointer at 700.
        assert_eq!(dragged_width(700., 1600., SidebarSide::Right, 260.), 628.);
    }

    #[test]
    fn dragging_the_edge_leaves_room_for_a_sidebar_scaled_with_the_interface() {
        assert_eq!(
            dragged_width(1000., 1400., SidebarSide::Right, 325.),
            1400. - PANEL_INSET - 325. - PANEL_INSET - 1000.
        );
    }
}
