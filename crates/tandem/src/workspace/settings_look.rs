//! Settings → Appearance and Settings → Fonts: the window's opacity and blur, which side
//! the panes and the Agents view's sidebar are on, how wide the Agents view's conversation
//! is, the text and code default fonts, and each area's own font, size and ligatures.
//! Everything applies at once; a slider's value is saved when it is let go, the sidebar side
//! and the chat width when they are picked, the rest by the next `persist_look`.
use super::fonts::{FontArea, FontChoice, followed_family};
use super::look::{
    AreaFieldChange, BlurBackend, FieldChange, FontChange, area_family_entry, area_family_of_entry,
    area_ligature_choices, area_size_choices, blur_label, default_entry, default_size_choices,
    opacity_label,
};
use super::settings::{
    Choice, choice_field, menu_field, notice_row, settings_page, switch_field, wide_item,
};
use super::*;
use crate::appearance::palette;
use crate::shell::{ChatWidthGlobal, SidebarSideGlobal};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::select::{SearchableVec, Select, SelectEvent, SelectState};
use gpui_kit::component::setting::{RenderOptions, SettingGroup, SettingItem, SettingPage};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState, SliderValue};
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use tandem_core::appearance::{
    AppearancePrefs, BLUR_MAX, FontPrefs, family_of_label, font_choices, font_label,
};
use tandem_core::windows::{ChatWidth, SidebarSide};

const DEFAULTS_NOTE: &str = "Fonts apply to every project. Every area below follows one of these until you change it there.";
const LIGATURES_NOTE: &str = "Draws pairs such as -> and != as one sign in fonts that have them.";
const OPACITY_NOTE: &str = "Fades the window’s backgrounds so you can see what is behind it. Text stays opaque. It stops at 30%.";
const BLUR_NOTE: &str = "Softens what shows through the window. 0 turns it off.";
const BLUR_SWITCH_NOTE: &str = "This Mac turns the macOS blur on or off; it can’t set a strength.";
const REDUCE_TRANSPARENCY_NOTE: &str = "Reduce transparency is on in System Settings → Accessibility → Display, so the window is opaque and has no blur. Your opacity and blur come back when you turn it off.";
const SIDEBAR_NOTE: &str = "The side of the Agents view’s list of projects and conversations.";
const CHAT_WIDTH_NOTE: &str = "How wide the Agents view’s conversation is. Narrow, Medium and Wide stop at 640, 760 and 1000 points; Full uses the whole middle of the window.";
const LAYOUT_NOTE: &str = "View → Swap File Tree and Chat does the same. Drag a divider to resize a pane, and double-click it for the default width.";

/// The button under an area's card that makes its font, size and ligatures follow the
/// defaults again (`FontChange::ResetArea`).
const RESET_AREA: &str = "Reset font, size and ligatures";

/// The width of a font list or a slider in a row beside its title.
const WIDE_CONTROL: f32 = 260.;

/// What a search for a font setting matches, besides its title.
const FONT_KEYWORDS: &[&str] = &["font", "typeface", "family"];
const SIZE_KEYWORDS: &[&str] = &["font size", "text size", "zoom"];
const LIGATURE_KEYWORDS: &[&str] = &["ligatures", "calt", "liga"];

/// A searchable list of font families, by the names Settings shows.
type FontList = SelectState<SearchableVec<SharedString>>;

/// The controls of Settings → Appearance and Settings → Fonts that keep state of their
/// own: the sliders and the font lists.
pub(super) struct LookControls {
    opacity: Entity<SliderState>,
    blur: Entity<SliderState>,
    /// The font lists of the text and the code default.
    default_families: [Entity<FontList>; 2],
    /// Each area's font list, in the order of `FontArea::ALL`: its "Default (…)" entry,
    /// then the installed families.
    area_families: [Entity<FontList>; 6],
    /// The "Default (…)" entry each area's font list starts with.
    area_defaults: [SharedString; 6],
    /// The installed families, by the names Settings shows.
    choices: Vec<SharedString>,
    _subscriptions: Vec<Subscription>,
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

/// What an area's font list does to its selection to show the area's family.
#[derive(Clone, Debug, PartialEq)]
enum ListSelection {
    /// Nothing: it already shows it.
    Keep,
    /// It selects this entry.
    Select(SharedString),
    /// It selects nothing: the area's own family is not installed, so it is not listed.
    Clear,
}

/// How an area's font list changes to show the area's family.
#[derive(Clone, Debug, PartialEq)]
struct AreaListSync {
    /// The list's new "Default (…)" entry, when following the default now gives another
    /// family than the one its entry is named after.
    entry: Option<SharedString>,
    selection: ListSelection,
}

/// How the font list of `area` changes to show its family in `fonts`, given the `installed`
/// families, the list's `choices` (the installed families as Settings names them), its
/// "Default (…)" `entry` and the entry it has `selected`. A list selects its "Default (…)"
/// entry while the area follows its default, else its own family when that is installed,
/// else nothing.
fn area_list_sync(
    fonts: &FontPrefs,
    installed: &[String],
    area: FontArea,
    choices: &[SharedString],
    entry: &SharedString,
    selected: Option<&SharedString>,
) -> AreaListSync {
    let followed = SharedString::from(default_entry(&followed_family(fonts, installed, area)));
    let shown = SharedString::from(area_family_entry(fonts, area, &followed));
    let listed = shown == followed || choices.contains(&shown);
    let selection = match (listed, selected) {
        (true, Some(selected)) if *selected == shown => ListSelection::Keep,
        (true, _) => ListSelection::Select(shown),
        (false, Some(_)) => ListSelection::Clear,
        (false, None) => ListSelection::Keep,
    };
    AreaListSync {
        entry: (followed != *entry).then_some(followed),
        selection,
    }
}

/// What an area's card says it covers and which default it follows.
fn area_note(area: FontArea) -> &'static str {
    match area {
        FontArea::Interface => {
            "Buttons, menus, panels, dialogs, the title and status bars, and Settings. Follows the Text font."
        }
        FontArea::Editor => "Follows the Code font. ⌘= and ⌘− change the editor size.",
        FontArea::Terminal => {
            "Follows the Code font. With a Nerd Font it uses the font’s Mono variant, so icons fit one cell."
        }
        FontArea::Chat => "Messages and cards in the chat. Follows the Text font.",
        FontArea::ChatCode => {
            "Code blocks, commands and tool output in the chat. Follows the Code font."
        }
        FontArea::Explorer => {
            "The file tree, the outline and the file search. Follows the Text font."
        }
    }
}

/// Pure: the visible label and the accessible name of an area's reset button. The name
/// starts with the label, so speech commands that say the label find it.
fn reset_area_label(area_title: &str) -> (&'static str, String) {
    (RESET_AREA, format!("{RESET_AREA} for {area_title}"))
}

/// The slider `slider`, named `name`, with `value` shown after it.
fn slider_control(
    name: &'static str,
    slider: &Entity<SliderState>,
    value: &str,
    options: &RenderOptions,
    cx: &App,
) -> AnyElement {
    let p = palette(cx.theme().mode);
    h_flex()
        .gap_3()
        .items_center()
        .map(|row| {
            if options.layout().is_horizontal() {
                row.w(px(WIDE_CONTROL))
            } else {
                row.w_full()
            }
        })
        .child(
            div().flex_1().min_w_0().child(
                Slider::new(slider)
                    .accessibility_label(name)
                    .disabled(options.is_disabled()),
            ),
        )
        .child(
            div()
                .w(px(40.))
                .flex_none()
                .text_right()
                .text_sm()
                .text_color(p.secondary_foreground)
                .child(value.to_owned()),
        )
        .into_any_element()
}

/// Applies `change` to the fonts of the workspace `weak`.
fn change_font(
    weak: &WeakEntity<Workspace>,
    change: FontChange,
    window: &mut Window,
    cx: &mut App,
) {
    let _ = weak.update(cx, |view, cx| view.change_font(change, window, cx));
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

        let default_families = [&fonts.text, &fonts.code].map(|font| {
            // A saved family that is not installed is not in the list: nothing is selected.
            let row = row_of(&choices, font_label(&font.family)).map(IndexPath::new);
            let items = SearchableVec::new(choices.clone());
            cx.new(|cx| SelectState::new(items, row, window, cx).searchable(true))
        });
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

        Self {
            opacity,
            blur,
            default_families,
            area_families,
            area_defaults,
            choices,
            _subscriptions: subscriptions,
        }
    }

    /// Moves each area's font list to its family, with its "Default (…)" entry named after
    /// the family following gives. A list that already shows its family is left alone.
    /// The size and ligature menus read the settings each time they are drawn.
    pub fn sync(
        &mut self,
        prefs: &AppearancePrefs,
        installed: &[String],
        window: &mut Window,
        cx: &mut App,
    ) {
        for (index, area) in FontArea::ALL.into_iter().enumerate() {
            let state = &self.area_families[index];
            let selected = state.read(cx).selected_value().cloned();
            let sync = area_list_sync(
                &prefs.fonts,
                installed,
                area,
                &self.choices,
                &self.area_defaults[index],
                selected.as_ref(),
            );
            if let Some(entry) = sync.entry {
                let items = area_list(&entry, &self.choices);
                state.update(cx, |state, cx| state.set_items(items, window, cx));
                self.area_defaults[index] = entry;
            }
            match sync.selection {
                ListSelection::Keep => {}
                ListSelection::Select(shown) => {
                    state.update(cx, |state, cx| state.set_selected_value(&shown, window, cx))
                }
                ListSelection::Clear => {
                    state.update(cx, |state, cx| state.set_selected_index(None, window, cx))
                }
            }
        }
    }
}

impl Workspace {
    /// Settings → Appearance: the window's opacity and background blur (a switch where this
    /// Mac cannot set its strength), under a note while macOS Reduce transparency overrides
    /// them, which side the Agents view's sidebar is on and how wide its conversation is, and
    /// which side the Code view's file tree and chat are on.
    pub(super) fn appearance_page(&self, cx: &mut Context<Self>) -> SettingPage {
        let controls = &self.look_controls;
        let (opacity, opacity_value) = (
            controls.opacity.clone(),
            opacity_label(self.look.prefs.opacity),
        );
        const BLUR: &str = "Background blur";
        const BLUR_KEYWORDS: [&str; 4] = ["vibrancy", "glass", "frosted", "transparency"];
        let weak = cx.entity().downgrade();
        let blur = if self.look.blur == BlurBackend::BuiltIn {
            // The system blur has one strength, so the setting is on or off.
            let blur_weak = weak.clone();
            SettingItem::new(
                BLUR,
                switch_field(BLUR, self.look.prefs.blur > 0, move |on, window, cx| {
                    let strength = if on { f32::from(BLUR_MAX) } else { 0. };
                    let _ = blur_weak.update(cx, |view, cx| view.set_blur(strength, window, cx));
                }),
            )
            .description(BLUR_SWITCH_NOTE)
            .keywords(BLUR_KEYWORDS)
        } else {
            let (blur, blur_value) = (controls.blur.clone(), blur_label(self.look.prefs.blur));
            wide_item(
                BLUR,
                Some(BLUR_NOTE),
                &BLUR_KEYWORDS,
                move |options, _, cx| {
                    slider_control("Background blur strength", &blur, &blur_value, options, cx)
                },
            )
        };
        // macOS Reduce transparency overrides both sliders, which stay usable and saved.
        let transparency_note = cx
            .try_global::<DisplayGlobal>()
            .is_some_and(|display| display.0.reduce_transparency)
            .then(|| {
                notice_row(
                    REDUCE_TRANSPARENCY_NOTE,
                    false,
                    &["transparency", "opacity", "blur", "accessibility"],
                )
            });
        let window_items = [
            wide_item(
                "Opacity",
                Some(OPACITY_NOTE),
                &["transparency", "transparent", "alpha", "see-through"],
                move |options, _, cx| {
                    slider_control("Window opacity", &opacity, &opacity_value, options, cx)
                },
            ),
            blur,
        ];
        let sidebar_weak = weak.clone();
        let width_weak = weak.clone();
        let layout = SettingItem::new(
            "Chat on the left, file tree on the right",
            switch_field(
                "Chat on the left, file tree on the right",
                self.panes.layout.swapped,
                move |swapped, _, cx| {
                    let _ = weak.update(cx, |view, cx| {
                        if view.panes.layout.swapped != swapped {
                            view.swap_panes(cx);
                        }
                    });
                },
            ),
        )
        .description(LAYOUT_NOTE)
        .keywords(["swap", "panes", "side", "file tree", "chat", "layout"]);
        let sidebar = SettingItem::new(
            "Agents sidebar",
            choice_field(
                "Agents sidebar",
                vec![
                    Choice::new(SidebarSide::Left, "Left"),
                    Choice::new(SidebarSide::Right, "Right"),
                ],
                cx.global::<SidebarSideGlobal>().0,
                false,
                move |side, _, cx| {
                    let _ = sidebar_weak.update(cx, |view, cx| view.set_sidebar_side(side, cx));
                },
            ),
        )
        .description(SIDEBAR_NOTE)
        .keywords([
            "agents",
            "sidebar",
            "projects",
            "conversations",
            "side",
            "left",
            "right",
            "layout",
        ]);
        let chat_width = SettingItem::new(
            "Chat width",
            choice_field(
                "Chat width",
                ChatWidth::ALL
                    .into_iter()
                    .map(|width| Choice::new(width, width.label()))
                    .collect(),
                cx.global::<ChatWidthGlobal>().0,
                false,
                move |width, _, cx| {
                    let _ = width_weak.update(cx, |view, cx| view.set_chat_width(width, cx));
                },
            ),
        )
        .description(CHAT_WIDTH_NOTE)
        .keywords([
            "agents",
            "chat",
            "conversation",
            "width",
            "wide",
            "narrow",
            "full",
            "column",
            "layout",
        ]);
        settings_page("Appearance", Lucide::Palette).groups([
            SettingGroup::new()
                .title("Window")
                .description("Applies to every project.")
                .items(transparency_note.into_iter().chain(window_items)),
            SettingGroup::new()
                .title("Agents view")
                .item(sidebar)
                .item(chat_width),
            SettingGroup::new().title("Code view").item(layout),
        ])
    }

    /// Moves the Agents view's sidebar to `side` in every window, and saves it. A failed
    /// save shows the error.
    fn set_sidebar_side(&mut self, side: SidebarSide, cx: &mut Context<Self>) {
        if cx.global::<SidebarSideGlobal>().0 == side {
            return;
        }
        cx.set_global(SidebarSideGlobal(side));
        let result = self
            .store
            .lock()
            .map_err(|_| anyhow!("Recovery store unavailable"))
            .and_then(|mut store| store.save_sidebar_side(side));
        if let Err(error) = result {
            self.fail(failures::SAVE_SIDEBAR_SIDE, error, cx);
        }
        // The Settings window draws this Workspace's settings, so its radio buttons show the
        // new side.
        cx.notify();
    }

    /// Sets how wide the Agents view's conversation is in every window, and saves it. A
    /// failed save shows the error.
    fn set_chat_width(&mut self, width: ChatWidth, cx: &mut Context<Self>) {
        if cx.global::<ChatWidthGlobal>().0 == width {
            return;
        }
        cx.set_global(ChatWidthGlobal(width));
        let result = self
            .store
            .lock()
            .map_err(|_| anyhow!("Recovery store unavailable"))
            .and_then(|mut store| store.save_chat_width(width));
        if let Err(error) = result {
            self.fail(failures::SAVE_CHAT_WIDTH, error, cx);
        }
        // The Settings window draws this Workspace's settings, so its radio buttons show the
        // new width.
        cx.notify();
    }

    /// Settings → Fonts: the text and code defaults, then a card for each area with its
    /// font, size and ligatures, and a warning under a font that is not installed.
    pub(super) fn fonts_page(&self, cx: &mut Context<Self>) -> SettingPage {
        let fonts = &self.look.prefs.fonts;
        let controls = &self.look_controls;
        let weak = cx.entity().downgrade();

        let mut defaults = Vec::new();
        for code in [false, true] {
            let (title, font, choice) = if code {
                ("Code", &fonts.code, FontChoice::Code)
            } else {
                ("Text", &fonts.text, FontChoice::Text)
            };
            defaults.push(self.font_item(
                format!("{title} font"),
                Some(if code {
                    "Followed by the editor, the terminal and chat code."
                } else {
                    "Followed by the interface, chat text and the file explorer."
                }),
                format!("{title} font"),
                &controls.default_families[usize::from(code)],
                choice,
                FONT_KEYWORDS,
            ));
            defaults.extend(self.substitution_item(choice));
            let sizes = default_size_choices()
                .into_iter()
                .map(|(size, label)| Choice::new(size, label))
                .collect();
            let size_weak = weak.clone();
            defaults.push(
                SettingItem::new(
                    format!("{title} size"),
                    menu_field(
                        format!("{title} size"),
                        sizes,
                        font.size,
                        move |size, window, cx| {
                            let field = FieldChange::Size(size);
                            change_font(&size_weak, FontChange::Default { code, field }, window, cx)
                        },
                    ),
                )
                .keywords(SIZE_KEYWORDS.iter().copied()),
            );
            let ligatures_weak = weak.clone();
            defaults.push(
                SettingItem::new(
                    format!("{title} ligatures"),
                    switch_field(
                        format!("{title} ligatures"),
                        font.ligatures,
                        move |on, window, cx| {
                            let field = FieldChange::Ligatures(on);
                            change_font(
                                &ligatures_weak,
                                FontChange::Default { code, field },
                                window,
                                cx,
                            )
                        },
                    ),
                )
                .description(LIGATURES_NOTE)
                .keywords(LIGATURE_KEYWORDS.iter().copied()),
            );
        }

        let areas = FontArea::ALL.into_iter().enumerate().map(|(index, area)| {
            let title = area.title();
            let own = fonts.area(area);
            let default = fonts.default_for(area);
            let keywords = |extra: &[&'static str]| -> Vec<&'static str> {
                extra.iter().copied().chain([title]).collect()
            };
            let mut items = vec![self.font_item(
                "Font",
                None,
                format!("{title} font"),
                &controls.area_families[index],
                FontChoice::Area(area),
                &keywords(FONT_KEYWORDS),
            )];
            items.extend(self.substitution_item(FontChoice::Area(area)));
            let sizes = area_size_choices(default.size)
                .into_iter()
                .map(|(size, label)| Choice::new(size, label))
                .collect();
            let size_weak = weak.clone();
            items.push(
                SettingItem::new(
                    "Size",
                    menu_field(
                        format!("{title} size"),
                        sizes,
                        own.size,
                        move |size, window, cx| {
                            let field = AreaFieldChange::Size(size);
                            change_font(&size_weak, FontChange::Area { area, field }, window, cx)
                        },
                    ),
                )
                .keywords(keywords(SIZE_KEYWORDS)),
            );
            let ligatures = area_ligature_choices(default.ligatures)
                .into_iter()
                .map(|(on, label)| Choice::new(on, label))
                .collect();
            let ligatures_weak = weak.clone();
            items.push(
                SettingItem::new(
                    "Ligatures",
                    menu_field(
                        format!("{title} ligatures"),
                        ligatures,
                        own.ligatures,
                        move |on, window, cx| {
                            let field = AreaFieldChange::Ligatures(on);
                            change_font(
                                &ligatures_weak,
                                FontChange::Area { area, field },
                                window,
                                cx,
                            )
                        },
                    ),
                )
                .keywords(keywords(LIGATURE_KEYWORDS)),
            );
            let group = SettingGroup::new()
                .title(title)
                .description(area_note(area))
                .items(items);
            if own.follows() {
                return group;
            }
            let weak = weak.clone();
            let (label, name) = reset_area_label(title);
            group.footer(move |_, _| {
                let weak = weak.clone();
                h_flex().justify_end().child(
                    Button::new("reset-area")
                        .label(label)
                        .icon(Icon::new(Lucide::RotateCcw))
                        .ghost()
                        .small()
                        .accessibility_label(name.clone())
                        .on_click(move |_, window, cx| {
                            change_font(&weak, FontChange::ResetArea(area), window, cx)
                        }),
                )
            })
        });

        settings_page("Fonts", Lucide::Type)
            .group(
                SettingGroup::new()
                    .title("Defaults")
                    .description(DEFAULTS_NOTE)
                    .items(defaults),
            )
            .groups(areas.collect::<Vec<_>>())
    }

    /// A row titled `title` with the searchable font list `list`, which shows the saved
    /// family of `choice` as not installed when it is missing. `name` is the list's
    /// accessible name.
    fn font_item(
        &self,
        title: impl Into<SharedString>,
        description: Option<&'static str>,
        name: String,
        list: &Entity<FontList>,
        choice: FontChoice,
        keywords: &[&'static str],
    ) -> SettingItem {
        let missing =
            self.look.fonts.substitution(choice).map(|substitution| {
                format!("{} (not installed)", font_label(&substitution.missing))
            });
        let list = list.clone();
        wide_item(title, description, keywords, move |options, _, _| {
            Select::new(&list)
                .with_size(options.size())
                .search_placeholder("Search fonts")
                .accessibility_label(name.clone())
                .disabled(options.is_disabled())
                .when_some(missing.clone(), |select, missing| {
                    select.placeholder(missing)
                })
                .map(|select| {
                    if options.layout().is_horizontal() {
                        select.w(px(WIDE_CONTROL))
                    } else {
                        select.w_full()
                    }
                })
                .into_any_element()
        })
    }

    /// The warning under the font of `choice` when that font is not installed.
    fn substitution_item(&self, choice: FontChoice) -> Option<SettingItem> {
        self.look
            .fonts
            .substitution(choice)
            .map(|substitution| notice_row(substitution.note(), false, FONT_KEYWORDS))
    }
}

#[cfg(test)]
mod tests {
    use super::{AreaListSync, ListSelection, area_list_sync, reset_area_label};
    use crate::workspace::fonts::FontArea;
    use gpui_kit::SharedString;
    use tandem_core::appearance::{FontPrefs, SYSTEM_FONT};

    fn installed() -> Vec<String> {
        vec!["FiraCode Nerd Font".into(), "Menlo".into()]
    }

    /// The installed families as the font lists show them.
    fn choices() -> Vec<SharedString> {
        ["System Font", "FiraCode Nerd Font", "Menlo"]
            .map(SharedString::from)
            .to_vec()
    }

    fn sync(
        fonts: &FontPrefs,
        area: FontArea,
        entry: &str,
        selected: Option<&str>,
    ) -> AreaListSync {
        let selected = selected.map(SharedString::from);
        area_list_sync(
            fonts,
            &installed(),
            area,
            &choices(),
            &entry.into(),
            selected.as_ref(),
        )
    }

    fn keep() -> AreaListSync {
        AreaListSync {
            entry: None,
            selection: ListSelection::Keep,
        }
    }

    fn select(entry: &str) -> AreaListSync {
        AreaListSync {
            entry: None,
            selection: ListSelection::Select(entry.into()),
        }
    }

    const EDITOR_DEFAULT: &str = "Default (FiraCode Nerd Font)";

    #[test]
    fn a_list_that_shows_the_areas_family_is_left_alone() {
        let mut fonts = FontPrefs::default();
        assert_eq!(
            sync(
                &fonts,
                FontArea::Editor,
                EDITOR_DEFAULT,
                Some(EDITOR_DEFAULT)
            ),
            keep()
        );
        fonts.editor.family = Some("Menlo".into());
        assert_eq!(
            sync(&fonts, FontArea::Editor, EDITOR_DEFAULT, Some("Menlo")),
            keep()
        );
    }

    #[test]
    fn a_list_moves_to_the_areas_own_family_or_back_to_its_default_entry() {
        let mut fonts = FontPrefs::default();
        assert_eq!(
            sync(&fonts, FontArea::Editor, EDITOR_DEFAULT, Some("Menlo")),
            select(EDITOR_DEFAULT)
        );
        assert_eq!(
            sync(&fonts, FontArea::Editor, EDITOR_DEFAULT, None),
            select(EDITOR_DEFAULT)
        );
        fonts.editor.family = Some("Menlo".into());
        assert_eq!(
            sync(
                &fonts,
                FontArea::Editor,
                EDITOR_DEFAULT,
                Some(EDITOR_DEFAULT)
            ),
            select("Menlo")
        );
        fonts.chat.family = Some(SYSTEM_FONT.into());
        assert_eq!(
            sync(&fonts, FontArea::Chat, "Default (System Font)", None),
            select("System Font")
        );
    }

    #[test]
    fn a_new_default_family_renames_the_default_entry_and_a_following_list_selects_it() {
        let mut fonts = FontPrefs::default();
        fonts.code.family = "Menlo".into();
        assert_eq!(
            sync(
                &fonts,
                FontArea::Editor,
                EDITOR_DEFAULT,
                Some(EDITOR_DEFAULT)
            ),
            AreaListSync {
                entry: Some("Default (Menlo)".into()),
                selection: ListSelection::Select("Default (Menlo)".into()),
            }
        );
        fonts.editor.family = Some("FiraCode Nerd Font".into());
        assert_eq!(
            sync(
                &fonts,
                FontArea::Editor,
                EDITOR_DEFAULT,
                Some("FiraCode Nerd Font")
            ),
            AreaListSync {
                entry: Some("Default (Menlo)".into()),
                selection: ListSelection::Keep,
            }
        );
    }

    #[test]
    fn a_list_selects_nothing_while_the_areas_own_family_is_not_installed() {
        let mut fonts = FontPrefs::default();
        fonts.editor.family = Some("Comic Code".into());
        assert_eq!(
            sync(
                &fonts,
                FontArea::Editor,
                EDITOR_DEFAULT,
                Some(EDITOR_DEFAULT)
            ),
            AreaListSync {
                entry: None,
                selection: ListSelection::Clear,
            }
        );
        assert_eq!(sync(&fonts, FontArea::Editor, EDITOR_DEFAULT, None), keep());
    }

    #[test]
    fn reset_area_label_starts_with_what_it_shows() {
        let (label, name) = reset_area_label("Editor");
        assert_eq!(
            (label, name.clone()),
            (
                "Reset font, size and ligatures",
                "Reset font, size and ligatures for Editor".to_owned()
            )
        );
        assert!(name.starts_with(label));
    }
}
