use super::chrome_logic::{
    ProblemKind, problem_kind, problems_state, problems_status, problems_summary,
};
use super::*;
use crate::appearance::{
    RADIUS_CONTROL, palette, panel_body, panel_code, panel_heading, panel_metadata, path_button,
};
use crate::scrolling::{SideScroll, side_scroll};
use gpui_kit::component::button::Button;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;

impl Workspace {
    pub(super) fn problems_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx.theme().mode);
        let manager = self.language_manager();
        let current = self
            .dev
            .diagnostic_stamp
            .as_ref()
            .is_some_and(|s| manager.is_some_and(|m| m.is_current(s)));
        let navigation_current = self
            .dev
            .navigation_stamp
            .as_ref()
            .is_some_and(|s| manager.is_some_and(|m| m.is_current(s)));
        let state = problems_state(
            self.dev.diagnostic_busy,
            manager.is_some(),
            current,
            self.dev.problems.len(),
        );
        // The list stays while a recheck runs, so it does not flicker every few seconds.
        let listed = current && !self.dev.problems.is_empty();
        let severities: Vec<_> = self.dev.problems.iter().map(|item| item.severity).collect();
        let summary = problems_summary(&severities, self.dev.problems_total);
        panel_body(cx)
            .child(panel_heading(note("Current file"), cx))
            .child(problems_status(state))
            .child(
                path_button(Button::new("refresh-diagnostics"), "Check now", cx)
                    .icon(IconName::RefreshCw)
                    .disabled(self.dev.diagnostic_busy)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.language_action("textDocument/diagnostic", window, cx)
                    })),
            )
            .when(listed, |d| {
                d.child(panel_metadata(note(summary), cx)).children(
                    self.dev.problems.iter().enumerate().map(|(i, item)| {
                        let item = item.clone();
                        let kind = problem_kind(item.severity);
                        let icon = match kind {
                            ProblemKind::Error => Icon::new(IconName::CircleX).text_color(p.error),
                            ProblemKind::Warning => {
                                Icon::new(IconName::TriangleAlert).text_color(p.warning)
                            }
                            ProblemKind::Note => {
                                Icon::new(IconName::Info).text_color(p.secondary_foreground)
                            }
                        };
                        path_button(Button::new(("problem", i)), item.label.clone(), cx)
                            .icon(icon)
                            .accessibility_label(format!("{}: {}", kind.name(), item.label))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_file(
                                    item.path.clone(),
                                    false,
                                    Some(item.line),
                                    window,
                                    cx,
                                )
                            }))
                    }),
                )
            })
            .when(navigation_current, |d| {
                d.child(
                    panel_heading(note("Navigation results"), cx)
                        .mt_3()
                        .pt_3()
                        .border_t_1()
                        .border_color(cx.theme().border),
                )
                .children(self.dev.navigation.iter().enumerate().map(|(i, item)| {
                    let item = item.clone();
                    path_button(Button::new(("location", i)), item.label, cx).on_click(cx.listener(
                        move |this, _, window, cx| {
                            this.open_file(item.path.clone(), false, Some(item.line), window, cx)
                        },
                    ))
                }))
            })
            .children(self.call_hierarchy_section(cx))
            .into_any_element()
    }
}

#[track_caller]
pub(super) fn note(text: impl Into<SharedString>) -> impl IntoElement {
    let text = text.into();
    let call = std::panic::Location::caller();
    div()
        .id(SharedString::from(format!(
            "note:{}:{}:{text}",
            call.line(),
            call.column()
        )))
        .role(Role::Label)
        .aria_label(text.clone())
        .child(text)
}

/// Full path/argv text remains available even when it contains no wrap points.
pub(super) fn code_note(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    cx: &App,
) -> SideScroll {
    panel_code(side_scroll(id), cx)
        .p_2()
        .rounded(px(RADIUS_CONTROL))
        .child(
            div()
                .flex_none()
                .w_auto()
                .min_w_full()
                .whitespace_nowrap()
                .child(note(text)),
        )
}
