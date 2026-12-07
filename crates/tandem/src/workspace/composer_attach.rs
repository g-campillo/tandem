//! The message box's attachments: the + button and the dropped files that add them, the
//! chips that show them above the message, and the chips of a sent message.
use super::composer_logic::{add_attachments, chip_label};
use super::conversation::{ConversationRequest, ConversationView};
use super::fonts::FaceStyle as _;
use super::*;
use crate::appearance::{RADIUS_CONTROL, palette, ui_fonts};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _};
use tandem_core::chat::{Attachment, AttachmentKind};

impl ConversationView {
    /// Attaches the files at `paths` to the draft. Why a file cannot be attached, and a
    /// file past the limit, show as an error.
    pub(super) fn attach_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let checked = paths
            .iter()
            .map(|path| tandem_core::attachment::check(path))
            .collect();
        let (attachments, problems) = add_attachments(&self.draft_attachments, checked);
        self.draft_attachments = attachments;
        if !problems.is_empty() {
            cx.emit(ConversationRequest::Refused(problems.join(" ")));
        }
        cx.notify();
    }

    /// Asks for files to attach with the system's file picker.
    fn pick_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Attach".into()),
        });
        let weak = cx.entity().downgrade();
        window
            .spawn(cx, async move |cx| {
                let result = selected.await;
                let _ = weak.update_in(cx, |view, _, cx| match result {
                    Ok(Ok(Some(paths))) => view.attach_paths(paths, cx),
                    Ok(Ok(None)) => {}
                    _ => cx.emit(ConversationRequest::Refused(
                        "Could not open the file picker.".to_owned(),
                    )),
                });
            })
            .detach();
    }

    /// Takes the draft's attachment at `index` off.
    pub(super) fn remove_attachment(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.draft_attachments.len() {
            self.draft_attachments.remove(index);
            cx.notify();
        }
    }

    /// The + at the left of the message box: it opens the file picker.
    pub(super) fn attach_button(&self, cx: &mut Context<Self>) -> AnyElement {
        Button::new("chat-attach")
            .icon(Lucide::Plus)
            .ghost()
            .small()
            .accessibility_label("Attach files")
            .tooltip("Attach files")
            .on_click(cx.listener(|this, _, window, cx| this.pick_files(window, cx)))
            .into_any_element()
    }

    /// The draft's attachments above the message, each with a button that takes it off.
    pub(super) fn draft_chips(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.draft_attachments.is_empty() {
            return None;
        }
        let chips: Vec<AnyElement> = self
            .draft_attachments
            .iter()
            .enumerate()
            .map(|(index, attachment)| {
                let name = chip_label(&attachment.path);
                let remove = Button::new(("chat-chip-remove", index))
                    .icon(IconName::Close)
                    .ghost()
                    .xsmall()
                    .accessibility_label(format!("Remove {name}"))
                    .on_click(cx.listener(move |this, _, _, cx| this.remove_attachment(index, cx)));
                attachment_chip(("chat-draft-chip", index), attachment, Some(remove), cx)
            })
            .collect();
        Some(
            div()
                .h_flex()
                .flex_wrap()
                .gap_1()
                .px(px(6.))
                .pt(px(6.))
                .children(chips)
                .into_any_element(),
        )
    }
}

/// A file attached to a message: its icon and name, then `remove` when it can be taken
/// off. The tooltip shows its whole path. Assistive tech reads the chip as a group named
/// after the file, with the whole path as its description.
pub(super) fn attachment_chip(
    id: impl Into<ElementId>,
    attachment: &Attachment,
    remove: Option<Button>,
    cx: &App,
) -> AnyElement {
    let p = palette(cx.theme().mode);
    let face = ui_fonts(cx).interface.clone();
    let icon = match attachment.kind {
        AttachmentKind::Text => Lucide::FileText,
        AttachmentKind::Image => Lucide::FileImage,
        AttachmentKind::Pdf => Lucide::File,
    };
    let path = SharedString::from(attachment.path.clone());
    let name = chip_label(&attachment.path);
    div()
        .id(id)
        // A div without a role is left out of the accessibility tree, and its description
        // with it.
        .role(Role::Group)
        .aria_label(name.clone())
        .h(px(24.))
        .flex()
        .items_center()
        .gap(px(4.))
        .px(px(6.))
        .rounded(px(RADIUS_CONTROL))
        .border_1()
        .border_color(p.border)
        .bg(p.surface)
        .aria_description(path.clone())
        .tooltip(move |window, cx| {
            Tooltip::new(path.clone())
                .face_family(&face)
                .build(window, cx)
        })
        .child(
            Icon::new(icon)
                .size(px(14.))
                .text_color(p.secondary_foreground),
        )
        .child(div().min_w_0().max_w(px(180.)).truncate().child(name))
        .children(remove)
        .into_any_element()
}
