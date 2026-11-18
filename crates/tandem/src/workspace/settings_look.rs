//! Settings → Appearance and Settings → Fonts: the window opacity and blur sliders, the
//! text and code default fonts, and each area's own font, size and ligatures. Everything
//! applies at once; a slider's value is saved when it is let go, the rest by the next
//! `persist_look`.
use super::fonts::{FontArea, FontChoice, followed_family};
use super::look::{
    AreaFieldChange, BlurBackend, FieldChange, FontChange, area_family_entry, area_family_of_entry,
    blur_label, default_entry, font_size_label, opacity_label,
};
use super::panels::note;
use super::*;
use crate::appearance::{
    compact_button, interface_text, palette, panel_body, panel_heading, panel_metadata,
    panel_warning,
};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::select::{SearchableVec, Select, SelectEvent, SelectState};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState, SliderValue};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use tandem_core::appearance::{
    AppearancePrefs, FONT_SIZE, family_of_label, font_choices, font_label,
};

const APPEARANCE_NOTE: &str = "Opacity fades the whole window, text included, so you can see what is behind it. It stops at 30% so the window cannot disappear. Blur softens what shows through; 0 turns it off. Both apply to every project.";
const BLUR_FALLBACK_NOTE: &str = "This Mac does not let Tandem set the blur strength, so Tandem uses the standard macOS blur: any strength above 0 turns it on.";
const FONTS_NOTE: &str = "Fonts apply to every project. Each area follows the text or code default until you change it. ⌘= and ⌘− change the editor's size. A font that is no longer installed is replaced by Menlo for code and by the system font for text.";

/// A searchable list of font families, by the names Settings shows.
type FontList = SelectState<SearchableVec<SharedString>>;

/// The controls of Settings → Appearance and Settings → Fonts.
pub(super) struct LookControls {
    opacity: Entity<SliderState>,
    blur: Entity<SliderState>,
    /// The font lists of the text and the code default.
    default_families: [Entity<FontList>; 2],
    /// The size sliders of the text and the code default.
    default_sizes: [Entity<SliderState>; 2],
    /// Each area's font list, in the order of `FontArea::ALL`: its "Default (…)" entry,
    /// then the installed families.
    area_families: [Entity<FontList>; 6],
    /// The "Default (…)" entry each area's font list starts with.
    area_defaults: [SharedString; 6],
    /// Each area's size slider, in the order of `FontArea::ALL`.
    area_sizes: [Entity<SliderState>; 6],
    /// The installed families, by the names Settings shows.
    choices: Vec<SharedString>,
    _subscriptions: Vec<Subscription>,
}

/// A slider of font sizes set to `size`.
fn size_slider(size: f32, cx: &mut Context<Workspace>) -> Entity<SliderState> {
    cx.new(|_| {
        SliderState::new()
            .min(FONT_SIZE.0)
            .max(FONT_SIZE.1)
            .step(1.)
            .default_value(size)
    })
}

/// An area's font list: its "Default (…)" entry, then the installed families.
fn area_list(entry: &SharedString, choices: &[SharedString]) -> SearchableVec<SharedString> {
    SearchableVec::new(
        std::iter::once(entry.clone())
            .chain(choices.iter().cloned())
            .collect::<Vec<_>>(),
    )
}

/// The row of the family labelled `label` in a list of the installed families, if it is
/// there.
fn row_of(choices: &[SharedString], label: &str) -> Option<usize> {
    choices.iter().position(|choice| choice.as_ref() == label)
}

/// A ligatures switch that applies `change` with the new state when flipped.
fn ligature_switch(
    id: impl Into<ElementId>,
    checked: bool,
    weak: WeakEntity<Workspace>,
    change: impl Fn(bool) -> FontChange + 'static,
) -> Switch {
    Switch::new(id)
        .label("Ligatures")
        .checked(checked)
        .on_click(move |checked, window, cx| {
            let change = change(*checked);
            let _ = weak.update(cx, |view, cx| view.change_font(change, window, cx));
        })
}

impl LookControls {
    /// Controls set to `prefs`, with font lists of the `installed` families. Each change
    /// applies to the window at once; a slider saves the appearance when released.
    pub fn new(
        prefs: &AppearancePrefs,
        installed: &[String],
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Self {
        let opacity = cx.new(|_| {
            SliderState::new()
                .min(30.)
                .max(100.)
                .step(1.)
                .default_value(f32::from(prefs.opacity))
        });
        let blur = cx.new(|_| {
            SliderState::new()
                .min(0.)
                .max(100.)
                .step(1.)
                .default_value(f32::from(prefs.blur))
        });
        let mut subscriptions =
            vec![
                cx.subscribe_in(
                    &opacity,
                    window,
                    |this, _, event: &SliderEvent, window, cx| match event {
                        SliderEvent::Change(SliderValue::Single(value)) => {
                            this.set_opacity(*value, window, cx)
                        }
                        SliderEvent::Release(_) => this.persist_look(cx),
                        SliderEvent::Change(SliderValue::Range(..)) => {}
                    },
                ),
                cx.subscribe_in(&blur, window, |this, _, event: &SliderEvent, window, cx| {
                    match event {
                        SliderEvent::Change(SliderValue::Single(value)) => {
                            this.set_blur(*value, window, cx)
                        }
                        SliderEvent::Release(_) => this.persist_look(cx),
                        SliderEvent::Change(SliderValue::Range(..)) => {}
                    }
                }),
            ];
        let fonts = &prefs.fonts;
        let choices: Vec<SharedString> = font_choices(installed)
            .iter()
            .map(|family| SharedString::from(font_label(family).to_owned()))
            .collect();

        let defaults = [&fonts.text, &fonts.code];
        let default_families = defaults.map(|font| {
            // A saved family that is not installed is not in the list: nothing is selected.
            let row = row_of(&choices, font_label(&font.family)).map(IndexPath::new);
            let items = SearchableVec::new(choices.clone());
            cx.new(|cx| SelectState::new(items, row, window, cx).searchable(true))
        });
        let default_sizes = defaults.map(|font| size_slider(font.size, cx));
        for (code, state) in [false, true].into_iter().zip(&default_families) {
            subscriptions.push(cx.subscribe_in(
                state,
                window,
                move |this, _, event: &SelectEvent<SearchableVec<SharedString>>, window, cx| {
                    if let SelectEvent::Confirm(Some(label)) = event {
                        let field = FieldChange::Family(family_of_label(label).to_owned());
                        this.change_font(FontChange::Default { code, field }, window, cx);
                    }
                },
            ));
        }
        for (code, state) in [false, true].into_iter().zip(&default_sizes) {
            subscriptions.push(cx.subscribe_in(
                state,
                window,
                move |this, _, event: &SliderEvent, window, cx| match event {
                    SliderEvent::Change(SliderValue::Single(value)) => this.change_font(
                        FontChange::Default {
                            code,
                            field: FieldChange::Size(*value),
                        },
                        window,
                        cx,
                    ),
                    SliderEvent::Release(_) => this.persist_look(cx),
                    SliderEvent::Change(SliderValue::Range(..)) => {}
                },
            ));
        }

        let area_defaults = FontArea::ALL.map(|area| {
            SharedString::from(default_entry(&followed_family(fonts, installed, area)))
        });
        let area_families = std::array::from_fn(|index| {
            let (area, entry) = (FontArea::ALL[index], &area_defaults[index]);
            let shown = area_family_entry(fonts, area, entry);
            // The "Default (…)" entry is row 0; the families follow it.
            let row = if shown == entry.as_ref() {
                Some(0)
            } else {
                row_of(&choices, &shown).map(|row| row + 1)
            };
            let items = area_list(entry, &choices);
            cx.new(|cx| {
                SelectState::new(items, row.map(IndexPath::new), window, cx).searchable(true)
            })
        });
        for (area, state) in FontArea::ALL.into_iter().zip(&area_families) {
            subscriptions.push(cx.subscribe_in(
                state,
                window,
                move |this, _, event: &SelectEvent<SearchableVec<SharedString>>, window, cx| {
                    if let SelectEvent::Confirm(Some(entry)) = event {
                        let field = AreaFieldChange::Family(area_family_of_entry(entry));
                        this.change_font(FontChange::Area { area, field }, window, cx);
                    }
                },
            ));
        }
        let area_sizes = FontArea::ALL.map(|area| size_slider(fonts.effective(area).size, cx));
        for (area, state) in FontArea::ALL.into_iter().zip(&area_sizes) {
            subscriptions.push(cx.subscribe_in(
                state,
                window,
                move |this, _, event: &SliderEvent, window, cx| match event {
                    SliderEvent::Change(SliderValue::Single(value)) => this.change_font(
                        FontChange::Area {
                            area,
                            field: AreaFieldChange::Size(Some(*value)),
                        },
                        window,
                        cx,
                    ),
                    SliderEvent::Release(_) => this.persist_look(cx),
                    SliderEvent::Change(SliderValue::Range(..)) => {}
                },
            ));
        }

        Self {
            opacity,
            blur,
            default_families,
            default_sizes,
            area_families,
            area_defaults,
            area_sizes,
            choices,
            _subscriptions: subscriptions,
        }
    }

    /// Moves the controls to `prefs`: each size slider to its size, so that ⌘= and ⌘− move
    /// the editor's and a default's moves the areas that follow it, and each area's font
    /// list to its family, with its "Default (…)" entry named after the family following
    /// gives. A control that already shows its value is left alone, so a drag never fights
    /// itself.
    pub fn sync(
        &mut self,
        prefs: &AppearancePrefs,
        installed: &[String],
        window: &mut Window,
        cx: &mut App,
    ) {
        let fonts = &prefs.fonts;
        let sizes = [fonts.text.size, fonts.code.size]
            .into_iter()
            .zip(&self.default_sizes)
            .chain(
                FontArea::ALL
                    .iter()
                    .map(|area| fonts.effective(*area).size)
                    .zip(&self.area_sizes),
            );
        for (size, state) in sizes {
            if state.read(cx).value() != SliderValue::Single(size) {
                state.update(cx, |state, cx| state.set_value(size, window, cx));
            }
        }
        for (index, area) in FontArea::ALL.into_iter().enumerate() {
            let state = &self.area_families[index];
            let entry = SharedString::from(default_entry(&followed_family(fonts, installed, area)));
            if entry != self.area_defaults[index] {
                let items = area_list(&entry, &self.choices);
                state.update(cx, |state, cx| state.set_items(items, window, cx));
                self.area_defaults[index] = entry.clone();
            }
            let shown = SharedString::from(area_family_entry(fonts, area, &entry));
            let listed = shown == entry || self.choices.contains(&shown);
            let selected = state.read(cx).selected_value().cloned();
            if listed && selected.as_ref() != Some(&shown) {
                state.update(cx, |state, cx| state.set_selected_value(&shown, window, cx));
            } else if !listed && selected.is_some() {
                state.update(cx, |state, cx| state.set_selected_index(None, window, cx));
            }
        }
    }
}

impl Workspace {
    /// The Appearance section of Settings: window opacity and background blur.
    pub(super) fn appearance_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx.theme().mode);
        let row = |id: &'static str, label: &'static str, slider: Slider, value: String| {
            div()
                .id(id)
                .h_flex()
                .items_center()
                .gap_3()
                .min_w_0()
                .child(div().w(px(150.)).flex_none().child(label))
                .child(div().flex_1().min_w_0().child(slider))
                .child(
                    div()
                        .w(px(44.))
                        .flex_none()
                        .text_right()
                        .text_color(p.secondary_foreground)
                        .child(value),
                )
        };
        panel_body(cx)
            .mt_3()
            .pt_3()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(panel_heading(note("Appearance"), cx))
            .child(row(
                "settings-opacity",
                "Window opacity",
                Slider::new(&self.look_controls.opacity).accessibility_label("Window opacity"),
                opacity_label(self.look.prefs.opacity),
            ))
            .child(row(
                "settings-blur",
                "Background blur",
                Slider::new(&self.look_controls.blur)
                    .accessibility_label("Background blur strength"),
                blur_label(self.look.prefs.blur),
            ))
            .when(self.look.blur == BlurBackend::BuiltIn, |d| {
                d.child(panel_warning(note(BLUR_FALLBACK_NOTE), cx))
            })
            .child(panel_metadata(note(APPEARANCE_NOTE), cx))
            .into_any_element()
    }

    /// The Fonts section of Settings: the text and code defaults, then the font, size and
    /// ligatures of each area, and which saved fonts are not installed.
    pub(super) fn font_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx.theme().mode);
        let fonts = &self.look.prefs.fonts;
        let controls = &self.look_controls;
        let weak = cx.entity().downgrade();
        let row = |id: SharedString, label: &'static str, control: AnyElement| {
            div()
                .id(id)
                .h_flex()
                .items_center()
                .gap_3()
                .min_w_0()
                .child(div().w(px(150.)).flex_none().child(label))
                .child(div().flex_1().min_w_0().child(control))
        };
        let font_row = |id: SharedString,
                        label: &'static str,
                        list: &Entity<FontList>,
                        choice: FontChoice,
                        name: String| {
            let missing = self.look.fonts.substitution(choice).map(|substitution| {
                format!("{} (not installed)", font_label(&substitution.missing))
            });
            let select = Select::new(list)
                .small()
                .search_placeholder("Search fonts")
                .accessibility_label(name)
                .when_some(missing, |select, missing| select.placeholder(missing));
            row(id, label, select.into_any_element())
        };
        let size_row = |id: SharedString, slider: &Entity<SliderState>, size: f32, name: String| {
            row(
                id,
                "Size",
                Slider::new(slider)
                    .accessibility_label(name)
                    .into_any_element(),
            )
            .child(
                div()
                    .w(px(44.))
                    .flex_none()
                    .text_right()
                    .text_color(p.secondary_foreground)
                    .child(font_size_label(size)),
            )
        };
        let block = |title: &'static str| {
            div()
                .flex()
                .flex_col()
                .gap_2()
                .min_w_0()
                .child(interface_text(0., cx).font_semibold().child(title))
        };
        let defaults = [(false, "Text"), (true, "Code")]
            .into_iter()
            .map(|(code, title)| {
                let font = if code { &fonts.code } else { &fonts.text };
                let key = title.to_lowercase();
                let index = usize::from(code);
                block(if code { "Code default" } else { "Text default" })
                    .child(font_row(
                        format!("settings-font-{key}").into(),
                        "Font",
                        &controls.default_families[index],
                        if code {
                            FontChoice::Code
                        } else {
                            FontChoice::Text
                        },
                        format!("{title} font"),
                    ))
                    .child(size_row(
                        format!("settings-font-{key}-size").into(),
                        &controls.default_sizes[index],
                        font.size,
                        format!("{title} font size"),
                    ))
                    .child(ligature_switch(
                        SharedString::from(format!("font-{key}-ligatures")),
                        font.ligatures,
                        weak.clone(),
                        move |on| FontChange::Default {
                            code,
                            field: FieldChange::Ligatures(on),
                        },
                    ))
            });
        let areas = FontArea::ALL.into_iter().enumerate().map(|(index, area)| {
            let title = area.title();
            let key = title.to_lowercase().replace(' ', "-");
            let effective = fonts.effective(area);
            let weak = weak.clone();
            block(title)
                .child(font_row(
                    format!("settings-font-{key}").into(),
                    "Font",
                    &controls.area_families[index],
                    FontChoice::Area(area),
                    format!("{title} font"),
                ))
                .child(size_row(
                    format!("settings-font-{key}-size").into(),
                    &controls.area_sizes[index],
                    effective.size,
                    format!("{title} font size"),
                ))
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap_3()
                        .child(ligature_switch(
                            SharedString::from(format!("font-{key}-ligatures")),
                            effective.ligatures,
                            weak.clone(),
                            move |on| FontChange::Area {
                                area,
                                field: AreaFieldChange::Ligatures(Some(on)),
                            },
                        ))
                        .child(
                            compact_button(
                                Button::new(SharedString::from(format!("font-{key}-reset"))),
                                "Use Defaults",
                                cx,
                            )
                            .ghost()
                            .disabled(fonts.area(area).follows())
                            .accessibility_label(format!("{title}: use the default font"))
                            .on_click(move |_, window, cx| {
                                let _ = weak.update(cx, |view, cx| {
                                    view.change_font(FontChange::ResetArea(area), window, cx)
                                });
                            }),
                        ),
                )
        });
        panel_body(cx)
            .mt_3()
            .pt_3()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(panel_heading(note("Fonts"), cx))
            .children(defaults)
            .children(areas)
            .children(self.look.fonts.substitutions.iter().enumerate().map(
                |(index, substitution)| {
                    let text = SharedString::from(substitution.note());
                    panel_warning(
                        div()
                            .id(("font-substitution", index))
                            .role(Role::Label)
                            .aria_label(text.clone())
                            .child(text),
                        cx,
                    )
                },
            ))
            .child(panel_metadata(note(FONTS_NOTE), cx))
            .into_any_element()
    }
}
