//! The queue above the message box: the messages sent while Claude works, each with its
//! chips and a button beside it that takes it out. A click, Enter or Space on one puts it
//! back in the message box.
use super::composer_attach::attachment_chip;
use super::composer_logic::{add_attachments, merge_draft};
use super::conversation::{ConversationRequest, ConversationView};
use super::*;
use crate::appearance::{RADIUS_CONTROL, TextRole, interface_text, palette};
use crate::pressable::pressable;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, IconName, Sizable as _, StyledExt as _};
use tandem_claude::ChatState;
use tandem_claude::view;

impl ConversationView {
    /// The queued messages, oldest first, under a heading that says when they go, or `None`
    /// while nothing waits. Send now shows while Claude is idle.
    pub(super) fn queue_panel(
        &self,
        state: &ChatState,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if state.queued.is_empty() {
            return None;
        }
        let p = palette(cx.theme().mode);
        let send_now = (state.turn.is_none() && !state.preparing_takeover).then(|| {
            Button::new("chat-queue-send")
                .label("Send now")
                .ghost()
                .xsmall()
                .on_click(cx.listener(|this, _, _, _| this.send(Command::ResumeQueue)))
        });
        let header = div()
            .h_flex()
            .items_center()
            .justify_between()
            .gap_1()
            .min_w_0()
            .child(
                interface_text(TextRole::Small, cx)
                    .min_w_0()
                    .truncate()
                    .text_color(p.secondary_foreground)
                    .child(view::queue_heading(state)),
            )
            .children(send_now);
        let rows: Vec<AnyElement> = state
            .queued
            .iter()
            .map(|queued| {
                let id = queued.id;
                let chips: Vec<AnyElement> = queued
                    .message
                    .attachments
                    .iter()
                    .enumerate()
                    .map(|(index, attachment)| {
                        attachment_chip(("chip", index), attachment, None, cx)
                    })
                    .collect();
                let remove = Button::new(("chat-queued-remove", id as usize))
                    .icon(IconName::Close)
                    .ghost()
                    .xsmall()
                    .accessibility_label(format!(
                        "Remove from the queue: {}",
                        view::queued_preview(&queued.message)
                    ))
                    .on_click(
                        cx.listener(move |this, _, _, _| this.send(Command::UnqueueMessage(id))),
                    );
                let weak = cx.entity().downgrade();
                let message = pressable(
                    div()
                        .id(("chat-queued", id as usize))
                        .flex_1()
                        .h_flex()
                        .items_center()
                        .gap_1()
                        .min_w_0()
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .child(view::queued_preview(&queued.message)),
                        )
                        .children(chips),
                    format!("chat-queued-{id}"),
                    "Edit the queued message",
                    move |window, cx| {
                        let _ = weak.update(cx, |this, cx| this.edit_queued(id, window, cx));
                    },
                );
                // The Remove button sits beside the message, never inside it.
                div()
                    .h_flex()
                    .items_center()
                    .gap_1()
                    .min_w_0()
                    .child(message)
                    .child(div().flex_none().child(remove))
                    .into_any_element()
            })
            .collect();
        Some(
            div()
                .v_flex()
                .gap_1()
                .p(px(6.))
                .rounded(px(RADIUS_CONTROL))
                .border_1()
                .border_color(p.border)
                .bg(p.surface)
                .child(header)
                .children(rows)
                .into_any_element(),
        )
    }

    /// Puts the queued message `id` back in the message box, above the draft there and with
    /// its files before the draft's, and takes it out of the queue.
    fn edit_queued(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.state() else {
            return;
        };
        let Some(queued) = state.queued.iter().find(|queued| queued.id == id) else {
            return;
        };
        let text = merge_draft(&queued.message.text, &self.composer.read(cx).value());
        let end = text.len();
        self.composer.update(cx, |composer, cx| {
            composer.set_value(text, window, cx);
            composer.set_selected_range(end..end, cx);
        });
        self.complete.close();
        let draft = self.draft_attachments.iter().cloned().map(Ok).collect();
        let (attachments, problems) = add_attachments(&queued.message.attachments, draft);
        self.draft_attachments = attachments;
        if !problems.is_empty() {
            cx.emit(ConversationRequest::Refused(problems.join(" ")));
        }
        self.send(Command::UnqueueMessage(id));
        self.focus_composer(window, cx);
        cx.notify();
    }
}
