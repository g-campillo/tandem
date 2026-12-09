//! The Settings view, shown in a window of its own (see `settings_window`): the toolkit's
//! settings layout, with a sidebar that searches the settings and lists the pages (Claude,
//! Appearance, Fonts, Editor, Language tools, About), and each page a column of cards with
//! one setting per row. The helpers here build the rows and controls the pages share.
use super::chat_logic::help_languages;
use super::chat_timeline::CopyKey;
use super::chat_view::{CopiedSide, copy_control};
use super::panels::{code_note, note};
use super::*;
use crate::appearance::{palette, panel_error, panel_warning, rem_px};
use crate::scrolling::side_scroll;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::Button;
use gpui_kit::component::group_box::GroupBoxVariant;
use gpui_kit::component::label::Label;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::radio::{Radio, RadioGroup};
use gpui_kit::component::setting::{
    RenderOptions, SelectIndex, SettingField, SettingGroup, SettingItem, SettingPage, Settings,
};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use std::rc::Rc;
use tandem_claude::{Connection, HelperInstall, view};
use tandem_core::chat::{ChatPrefs, HelpLevel, PermissionMode, WhileWorking};

const SUBSCRIPTION_NOTE: &str = "Tandem uses your Claude subscription through Claude Code. It never asks for or stores an API key.";
const USE_MY_SETUP_NOTE: &str = "Loads your Claude Code settings, CLAUDE.md files, MCP servers, skills, plugins and this project’s .claude folder, as running claude here would. It applies to every project, so turn it off before you open a project you don’t trust.";
const PERMISSIONS_NOTE: &str = "Ask asks before commands Tandem does not allow, Auto asks only about risky ones, and Bypass never asks and lets Claude edit files outside a takeover. Undo cannot reverse what runs outside a takeover. Switching to or from Bypass reopens the session and waits until Claude is idle.";
const WHILE_WORKING_NOTE: &str = "What Send does while Claude works. Steer gives Claude your message at its next step, in the same turn; Queue sends it as the next turn once Claude finishes. Guided steps, checks, takeovers and messages that start with / always queue.";
const HELP_LEVEL_NOTE: &str = "Every level explains why. Beginner shows the full code, Intermediate pseudocode, and Expert a short description.";
const LIMITS_NOTE: &str = "A local ad hoc macOS build: not notarized, and untested on other Macs and on Windows. It opens UTF-8 files up to 2 MiB in at most 32 tabs, and undo lasts one session.";

/// Which `Settings` element the Settings window shows, so About Tandem can open it on About.
/// The element keeps its selected page in keyed state, which its start page seeds only when
/// the state is created: About Tandem counts up, and the element with the new key starts on
/// About. The page picked afterwards stays picked, whichever window Settings shows.
#[derive(Default)]
pub(crate) struct SettingsPageKey(pub usize);

impl Global for SettingsPageKey {}

/// A page of Settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Claude,
    Appearance,
    Fonts,
    Editor,
    LanguageTools,
    About,
}

/// The sidebar's pages, top to bottom.
const PAGES: [Page; 6] = [
    Page::Claude,
    Page::Appearance,
    Page::Fonts,
    Page::Editor,
    Page::LanguageTools,
    Page::About,
];

/// Pure: where `page` is in the sidebar, for `SelectIndex`.
fn page_index(page: Page) -> usize {
    PAGES.iter().position(|listed| *listed == page).unwrap_or(0)
}

/// The titles of Behaviour's settings.
const USE_MY_SETUP: &str = "Use my Claude Code setup";
const PERMISSIONS: &str = "Permissions";
const WHILE_WORKING: &str = "While Claude works";

/// What a search for Use my Claude Code setup matches, besides its title and description.
const USE_MY_SETUP_KEYWORDS: &[&str] = &["claude.md", "mcp", "skills", "plugins", "trust"];
/// What a search for Permissions matches, besides its title and description.
const PERMISSIONS_KEYWORDS: &[&str] = &["ask", "auto", "bypass", "approve", "mode"];
/// What a search for While Claude works matches, besides its title and description.
const WHILE_WORKING_KEYWORDS: &[&str] = &["steer", "queue", "send", "busy", "message"];
/// What a search for the help levels matches.
const HELP_LEVEL_KEYWORDS: &[&str] = &[
    "help level",
    "beginner",
    "intermediate",
    "expert",
    "guidance",
];
/// What a search for the Claude connection matches.
const ACCOUNT_KEYWORDS: &[&str] = &["account", "sign in", "login", "subscription", "connection"];
/// What a search for the Node.js and helper paths matches.
const RUNTIME_KEYWORDS: &[&str] = &["runtime", "node", "helper", "path"];
/// What a search for the version and recovery rows matches.
const ABOUT_KEYWORDS: &[&str] = &["about", "version", "release", "helper", "node"];
/// What About and the Claude page show while the setup is first checked.
const CHECKING_HELPER: &str = "Checking the Claude helper…";

#[derive(Default)]
pub(super) struct SettingsUi {
    pub busy: bool,
    pub setup: SetupLines,
    /// The saved Claude preferences, read when Settings opens or shows another window;
    /// none when the store could not be read.
    pub prefs: Option<ChatPrefs>,
}

/// What About and the Claude page show about this Mac's setup.
#[derive(Default)]
pub(super) struct SetupLines {
    /// "Tandem <version> · macOS Apple Silicon", then the runtime line and the release.
    pub lines: Vec<String>,
    /// Why the helper or Node.js cannot run, when they cannot.
    pub failure: Option<String>,
    /// The app bundle's `Contents/Resources` folder when the helper is bundled.
    pub resources: Option<PathBuf>,
    /// The command that signs Claude Code in (`tandem_claude::sign_in_hint`).
    pub sign_in: String,
}

/// What `tandem --runtime-status` prints: the Claude helper and the Node.js that would run it.
pub fn runtime_status() -> Result<String> {
    runtime_line(&tandem_claude::discover_helper()?)
}

fn runtime_line(helper: &HelperInstall) -> Result<String> {
    let home = std::env::home_dir().unwrap_or_default();
    let node = tandem_claude::discover_node(std::env::var_os("PATH").as_deref(), &home)?;
    Ok(format!(
        "Claude helper {} · {} · Node {} · {}",
        if helper.bundled {
            "bundled"
        } else {
            "development"
        },
        helper.entry.display(),
        node.version,
        node.path.display()
    ))
}

/// This Mac's setup, as About and the Claude page show it. Blocks on the disk and on
/// running Node.js, so it runs in the background.
fn settings_lines() -> SetupLines {
    setup_lines(tandem_claude::discover_helper(), runtime_line)
}

/// The setup lines for `helper` (or why none was found), with `runtime` giving the runtime
/// line of a helper that was.
fn setup_lines(
    helper: Result<HelperInstall>,
    runtime: impl FnOnce(&HelperInstall) -> Result<String>,
) -> SetupLines {
    let mut lines = vec![format!(
        "Tandem {} · macOS Apple Silicon",
        env!("CARGO_PKG_VERSION")
    )];
    let sign_in = tandem_claude::sign_in_hint(helper.as_ref().ok());
    let (status, resources) = match helper {
        Ok(helper) => (runtime(&helper), helper.resources),
        Err(error) => (Err(error), None),
    };
    let failure = match status {
        Ok(line) => {
            lines.push(line);
            None
        }
        Err(error) => Some(format!("{error:#}")),
    };
    if let Some(line) = resources.as_deref().and_then(release_line) {
        lines.push(line);
    }
    SetupLines {
        lines,
        failure,
        resources,
        sign_in,
    }
}

/// Connection's description while no conversation is open: that none is, then the helper
/// and Node.js found or why they cannot run, or that they are being checked.
fn no_conversation_note(setup: &SetupLines, checking: bool) -> String {
    const NONE_OPEN: &str = "No conversation is open.";
    let runtime = setup
        .failure
        .as_deref()
        .or(setup.lines.get(1).map(String::as_str));
    match runtime {
        Some(runtime) => format!("{NONE_OPEN} {runtime}"),
        None if checking => format!("{NONE_OPEN} {CHECKING_HELPER}"),
        None => NONE_OPEN.to_owned(),
    }
}

/// A row's description while Claude works, when its control waits for Claude.
pub(super) fn busy_note(note: &str, busy: bool) -> String {
    if busy {
        format!("Available when Claude finishes. {note}")
    } else {
        note.to_owned()
    }
}

/// The saved Claude preferences, for the Claude page while no conversation is open.
pub(super) fn saved_prefs_lines(prefs: &ChatPrefs) -> Vec<String> {
    vec![
        format!(
            "{USE_MY_SETUP}: {}",
            if prefs.use_my_setup { "On" } else { "Off" }
        ),
        format!("{PERMISSIONS}: {}", prefs.permission_mode.label()),
        format!(
            "{WHILE_WORKING}: {}",
            match prefs.while_working {
                WhileWorking::Steer => "Steer",
                WhileWorking::Queue => "Queue",
            }
        ),
    ]
}

/// The largest release manifest Settings reads; it matches `MANIFEST_LIMIT` in
/// `scripts/macos_release.py`. Listing the bundled helper's files makes it about 1.5 MB.
const RELEASE_MANIFEST_LIMIT: usize = 8 * 1024 * 1024;

/// "Release: <id>" from the bundle's release manifest, when there is one.
fn release_line(resources: &std::path::Path) -> Option<String> {
    let bytes = std::fs::read(resources.join("release-manifest.json")).ok()?;
    if bytes.len() > RELEASE_MANIFEST_LIMIT {
        return None;
    }
    let value = serde_json::from_slice::<serde_json::Value>(&bytes).ok()?;
    Some(format!(
        "Release: {}",
        value["release_id"].as_str().unwrap_or("development")
    ))
}

/// The state of the Claude connection in one line: "Connected · Max · Claude Code
/// 2.1.325", or the title of what the chat shows instead of the composer, then its
/// explanation and, in parentheses, its technical detail.
fn connection_status(connection: &Connection) -> String {
    if let Connection::Ready {
        subscription,
        claude_code,
    } = connection
    {
        return format!("Connected · {subscription} · Claude Code {claude_code}");
    }
    let Some(notice) = view::connection_notice(connection) else {
        return String::new();
    };
    let mut status = notice.title;
    if !notice.body.is_empty() {
        status = format!("{status}. {}", notice.body);
    }
    if let Some(detail) = notice.detail {
        status = format!("{status} ({detail})");
    }
    status
}

/// Pure: whether Settings offers Reconnect for `connection`: in every state but two. While
/// Claude is connected it restarts the session (for example after editing CLAUDE.md). It is
/// not offered while Claude starts, nor when only a restart or a reinstall helps.
fn offers_reconnect(connection: &Connection) -> bool {
    !matches!(
        connection,
        Connection::Starting
            | Connection::Unavailable {
                can_retry: false,
                ..
            }
    )
}

/// A page of Settings with its sidebar icon and a heading larger than its rows.
pub(super) fn settings_page(title: &'static str, icon: Lucide) -> SettingPage {
    SettingPage::new(title).icon(Icon::new(icon)).header_style(
        &StyleRefinement::default()
            .text_lg()
            .font_weight(FontWeight::SEMIBOLD),
    )
}

/// One entry of a settings menu or a set of radio buttons.
pub(super) struct Choice<T> {
    value: T,
    label: SharedString,
    enabled: bool,
    /// Whether choosing this entry is risky, which its radio button's label says.
    warning: bool,
}

impl<T> Choice<T> {
    pub fn new(value: T, label: impl Into<SharedString>) -> Self {
        Self {
            value,
            label: label.into(),
            enabled: true,
            warning: false,
        }
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn warning(mut self, warning: bool) -> Self {
        self.warning = warning;
        self
    }
}

/// What picking an entry of a settings menu does with its value.
type Pick<T> = Rc<dyn Fn(T, &mut Window, &mut App)>;

/// A button that shows the entry of `choices` equal to `current` and opens a menu of all
/// of them, the current one checked; picking one calls `pick` with its value. `name` is
/// the setting's name, which the button's accessible name starts with.
fn menu_button<T: Clone + PartialEq + 'static>(
    id: ElementId,
    name: &SharedString,
    choices: &Rc<Vec<Choice<T>>>,
    current: &T,
    options: &RenderOptions,
    pick: &Pick<T>,
) -> impl IntoElement + use<T> {
    let shown = choices
        .iter()
        .find(|choice| choice.value == *current)
        .map(|choice| choice.label.clone())
        .unwrap_or_default();
    let (choices, current, pick) = (choices.clone(), current.clone(), pick.clone());
    Button::new(id)
        .label(shown.clone())
        .dropdown_caret(true)
        .outline()
        .with_size(options.size())
        .disabled(options.is_disabled())
        .when(options.layout().is_vertical(), |button| button.w_full())
        .accessibility_label(format!("{name}: {shown}"))
        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
            choices
                .iter()
                .fold(menu, |menu, choice| {
                    let (value, pick) = (choice.value.clone(), pick.clone());
                    menu.item(
                        PopupMenuItem::new(choice.label.clone())
                            .checked(choice.value == current)
                            .disabled(!choice.enabled)
                            .on_click(move |_, window, cx| pick(value.clone(), window, cx)),
                    )
                })
                .scrollable(true)
        })
}

/// A setting's menu (see `menu_button`).
pub(super) fn menu_field<T: Clone + PartialEq + 'static>(
    name: impl Into<SharedString>,
    choices: Vec<Choice<T>>,
    current: T,
    pick: impl Fn(T, &mut Window, &mut App) + 'static,
) -> SettingField<SharedString> {
    let name = name.into();
    let choices = Rc::new(choices);
    let pick: Pick<T> = Rc::new(pick);
    SettingField::render(move |options, _, _| {
        menu_button("menu".into(), &name, &choices, &current, options, &pick)
    })
}

/// Pure: the index of `current` among `choices`.
pub(super) fn choice_index<T: PartialEq>(choices: &[Choice<T>], current: &T) -> Option<usize> {
    choices.iter().position(|choice| choice.value == *current)
}

/// Pure: what a choice's radio button says: its label, and that it is risky when it is.
fn radio_label<T>(choice: &Choice<T>) -> SharedString {
    if choice.warning {
        format!("{} (risky)", choice.label).into()
    } else {
        choice.label.clone()
    }
}

/// Pure: where an arrow `key` (GPUI's name) moves the focus and the choice from the radio
/// button at `at`: down and right to the next button that can be picked, up and left to
/// the one before it, round to the other end past the last or the first. `enabled` says
/// which buttons can be picked; only those are Tab stops. The result is the button's
/// index and how many Tab stops away it is, backwards when negative. `None` for any other
/// key, from a button that cannot be picked, or with no other button to go to.
fn radio_arrow(enabled: &[bool], at: usize, key: &str) -> Option<(usize, isize)> {
    let forward = match key {
        "down" | "right" => true,
        "up" | "left" => false,
        _ => return None,
    };
    let stops: Vec<usize> = (0..enabled.len()).filter(|&index| enabled[index]).collect();
    let from = stops.iter().position(|&index| index == at)?;
    if stops.len() < 2 {
        return None;
    }
    let to = if forward {
        (from + 1) % stops.len()
    } else {
        (from + stops.len() - 1) % stops.len()
    };
    Some((stops[to], to as isize - from as isize))
}

/// A setting with two to four choices, all in view: radio buttons whose labels carry
/// the explanation, stacked when `vertical`. A choice that is not enabled is drawn off.
/// Picking one calls `pick` with its value; each button's accessible name starts with
/// `name`, the setting's name. Each button that can be picked is a Tab stop, as the
/// toolkit makes it, and the arrows move the focus and the choice between them
/// ([`radio_arrow`]); the toolkit's group has no arrow keys of its own.
pub(super) fn choice_field<T: Clone + PartialEq + 'static>(
    name: impl Into<SharedString>,
    choices: Vec<Choice<T>>,
    current: T,
    vertical: bool,
    pick: impl Fn(T, &mut Window, &mut App) + 'static,
) -> SettingField<SharedString> {
    let name = name.into();
    let choices = Rc::new(choices);
    let pick: Pick<T> = Rc::new(pick);
    SettingField::render(move |options, _, _| {
        let group = if vertical {
            RadioGroup::vertical("choices")
        } else {
            RadioGroup::horizontal("choices")
        };
        let enabled: Rc<[bool]> = choices
            .iter()
            .map(|choice| choice.enabled && !options.is_disabled())
            .collect();
        let radios = choices.iter().enumerate().map(|(index, choice)| {
            let label = radio_label(choice);
            let (enabled, choices, pick) = (enabled.clone(), choices.clone(), pick.clone());
            Radio::new(("choice", index))
                .label(label.clone())
                .accessibility_label(format!("{name}: {label}"))
                .with_size(options.size())
                .disabled(!choice.enabled)
                .on_key_down(move |event, window, cx| {
                    if event.keystroke.modifiers.modified() {
                        return;
                    }
                    let Some((to, stops)) = radio_arrow(&enabled, index, &event.keystroke.key)
                    else {
                        return;
                    };
                    cx.stop_propagation();
                    // The buttons between are Tab stops in order, so stepping through the
                    // Tab order lands on button `to`.
                    for _ in 0..stops.unsigned_abs() {
                        if stops > 0 {
                            window.focus_next(cx);
                        } else {
                            window.focus_prev(cx);
                        }
                    }
                    pick(choices[to].value.clone(), window, cx);
                })
        });
        let (picked, pick) = (choices.clone(), pick.clone());
        group
            .selected_index(choice_index(&choices, &current))
            .disabled(options.is_disabled())
            .children(radios)
            .on_click(move |index, window, cx| {
                if let Some(choice) = picked.get(*index) {
                    pick(choice.value.clone(), window, cx);
                }
            })
    })
}

/// A setting's switch, named `name` and on when `checked`; flipping it calls `toggle` with
/// its new state.
pub(super) fn switch_field(
    name: impl Into<SharedString>,
    checked: bool,
    toggle: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> SettingField<SharedString> {
    busy_switch_field(name, checked, false, toggle)
}

/// A setting's switch (see `switch_field`) that is off while `busy`. Only the switch is
/// disabled, so the row's title and description stay legible.
pub(super) fn busy_switch_field(
    name: impl Into<SharedString>,
    checked: bool,
    busy: bool,
    toggle: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> SettingField<SharedString> {
    let name = name.into();
    let toggle = Rc::new(toggle);
    SettingField::render(move |options, _, _| {
        let toggle = toggle.clone();
        let options = options.with_disabled(options.is_disabled() || busy);
        Switch::new("switch")
            .accessibility_label(name.clone())
            .checked(checked)
            .disabled(options.is_disabled())
            .with_size(options.size())
            .on_click(move |checked, window, cx| toggle(*checked, window, cx))
    })
}

/// A button that runs `action` on the workspace.
pub(super) fn action_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    icon: Option<Lucide>,
    options: &RenderOptions,
    weak: &WeakEntity<Workspace>,
    action: impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
) -> Button {
    let label = label.into();
    let weak = weak.clone();
    Button::new(id)
        .label(label.clone())
        .accessibility_label(label)
        .when_some(icon, |button, icon| button.icon(Icon::new(icon)))
        .outline()
        .with_size(options.size())
        .disabled(options.is_disabled())
        .when(options.layout().is_vertical(), |button| button.w_full())
        .on_click(move |_, window, cx| {
            let _ = weak.update(cx, |view, cx| action(view, window, cx));
        })
}

/// A setting's button (see `action_button`).
pub(super) fn action_field(
    label: impl Into<SharedString>,
    icon: Option<Lucide>,
    weak: &WeakEntity<Workspace>,
    action: impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
) -> SettingField<SharedString> {
    busy_action_field(label, icon, weak, false, action)
}

/// A setting's button (see `action_button`) that is off while `busy`. Only the button is
/// disabled, so the row's title and description stay legible.
pub(super) fn busy_action_field(
    label: impl Into<SharedString>,
    icon: Option<Lucide>,
    weak: &WeakEntity<Workspace>,
    busy: bool,
    action: impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
) -> SettingField<SharedString> {
    let (label, weak) = (label.into(), weak.clone());
    let action = Rc::new(action);
    SettingField::render(move |options, _, _| {
        let action = action.clone();
        action_button(
            "action",
            label.clone(),
            icon,
            &options.with_disabled(options.is_disabled() || busy),
            &weak,
            move |view, window, cx| action(view, window, cx),
        )
    })
}

/// A setting with nothing to change: its row only shows its title and description.
pub(super) fn no_field() -> SettingField<SharedString> {
    SettingField::render(|_, _, _| div())
}

/// A row laid out like the toolkit's own: `title` and `detail` at the start, `control` at
/// the end, or all stacked when the page is narrow.
pub(super) fn custom_row(
    options: &RenderOptions,
    title: impl Into<SharedString>,
    detail: Option<AnyElement>,
    control: Option<AnyElement>,
) -> Div {
    let horizontal = options.layout().is_horizontal();
    div()
        .w_full()
        .min_w_0()
        .gap_3()
        .map(|row| {
            if horizontal {
                row.h_flex().justify_between().items_center()
            } else {
                row.v_flex()
            }
        })
        .child(
            v_flex()
                .min_w_0()
                .when(horizontal, |column| column.flex_1())
                .child(Label::new(title.into()).text_sm())
                .children(detail),
        )
        .children(control.map(|control| div().flex_none().child(control)))
}

/// A row drawn by `render`, which a search finds by any of `shown` (the text it shows: its
/// title and what is under it) or of `keywords`. The toolkit matches a row it does not draw
/// itself by its keywords alone, so the text it shows goes in with them.
pub(super) fn searchable_row<E: IntoElement>(
    shown: impl IntoIterator<Item = SharedString>,
    keywords: &[&'static str],
    render: impl Fn(&RenderOptions, &mut Window, &mut App) -> E + 'static,
) -> SettingItem {
    let keywords = keywords.iter().map(|keyword| SharedString::from(*keyword));
    SettingItem::render(render).keywords(shown.into_iter().chain(keywords))
}

/// A setting whose control is wider than a switch or a menu, such as a slider or a font
/// list, in a row laid out by `custom_row`. The toolkit's own row keeps a long description
/// at three fifths of the row, which pushes a wide control out of the card; here the
/// description gives way instead. A search finds it by its title, its description or any
/// of `keywords`.
pub(super) fn wide_item(
    title: impl Into<SharedString>,
    description: Option<&'static str>,
    keywords: &[&'static str],
    control: impl Fn(&RenderOptions, &mut Window, &mut App) -> AnyElement + 'static,
) -> SettingItem {
    let title = title.into();
    let shown = std::iter::once(title.clone()).chain(description.map(SharedString::from));
    searchable_row(shown, keywords, move |options, window, cx| {
        let p = palette(cx.theme().mode);
        let detail = description.map(|text| {
            div()
                .text_sm()
                .text_color(p.secondary_foreground)
                .child(text)
                .into_any_element()
        });
        let control = control(options, window, cx);
        custom_row(options, title.clone(), detail, Some(control))
    })
}

/// A row titled `title` that shows `text` (a path or a command) in the code font, scrolled
/// sideways when it is wider than the row. A search finds it by its title, its text or any
/// of `keywords`.
pub(super) fn code_row(
    id: impl Into<SharedString>,
    title: impl Into<SharedString>,
    text: impl Into<SharedString>,
    keywords: &[&'static str],
) -> SettingItem {
    let (id, title, text) = (id.into(), title.into(), text.into());
    let shown = [title.clone(), text.clone()];
    searchable_row(shown, keywords, move |options, _, cx| {
        custom_row(
            options,
            title.clone(),
            Some(
                code_note(id.clone(), text.clone(), cx)
                    .mt_1()
                    .into_any_element(),
            ),
            None,
        )
    })
}

/// Muted text in a row of its own.
pub(super) fn text_row(text: impl Into<SharedString>, keywords: &[&'static str]) -> SettingItem {
    let text = text.into();
    searchable_row([text.clone()], keywords, move |_, _, cx| {
        let p = palette(cx.theme().mode);
        div()
            .min_w_0()
            .text_sm()
            .text_color(p.secondary_foreground)
            .child(note(text.clone()))
    })
}

/// A line of muted text in a row of its own, scrolled sideways when it is wider than the
/// row: for lines with paths in them.
pub(super) fn line_row(
    id: impl Into<SharedString>,
    text: impl Into<SharedString>,
    keywords: &[&'static str],
) -> SettingItem {
    let (id, text) = (id.into(), text.into());
    searchable_row([text.clone()], keywords, move |_, _, cx| {
        let p = palette(cx.theme().mode);
        side_scroll(id.clone()).min_w_0().child(
            div()
                .flex_none()
                .w_auto()
                .min_w_full()
                .text_sm()
                .text_color(p.secondary_foreground)
                .child(note(text.clone())),
        )
    })
}

/// A warning, or an error when `error`, in a row of its own.
pub(super) fn notice_row(
    text: impl Into<SharedString>,
    error: bool,
    keywords: &[&'static str],
) -> SettingItem {
    let text = text.into();
    searchable_row([text.clone()], keywords, move |_, _, cx| {
        let content = div().text_sm().child(note(text.clone()));
        if error {
            panel_error(content, cx)
        } else {
            panel_warning(content, cx)
        }
    })
}

/// The row with the command that signs in to Claude, and a button that copies it and then
/// calls `copied`; it shows that it copied while `confirmed`.
fn sign_in_row(
    command: SharedString,
    confirmed: bool,
    copied: impl Fn(&mut App) + Clone + 'static,
) -> SettingItem {
    const TITLE: &str = "Sign-in command";
    let shown = [TITLE.into(), command.clone()];
    searchable_row(shown, ACCOUNT_KEYWORDS, move |options, _, cx| {
        custom_row(
            options,
            TITLE,
            Some(
                code_note("sign-in", command.clone(), cx)
                    .mt_1()
                    .into_any_element(),
            ),
            Some(
                copy_control(
                    "copy-sign-in",
                    command.to_string(),
                    confirmed,
                    gpui_kit::component::Size::Small,
                    // At the row's end, or at its start when the row is stacked.
                    if options.layout().is_horizontal() {
                        CopiedSide::Left
                    } else {
                        CopiedSide::Right
                    },
                    copied.clone(),
                    cx,
                )
                .into_any_element(),
            ),
        )
    })
}

/// Behaviour's row while no folder is open, which a search for its settings finds.
fn no_folder_behaviour_row() -> SettingItem {
    let keywords: Vec<&'static str> = [USE_MY_SETUP, PERMISSIONS, WHILE_WORKING]
        .into_iter()
        .chain(USE_MY_SETUP_KEYWORDS.iter().copied())
        .chain(PERMISSIONS_KEYWORDS.iter().copied())
        .chain(WHILE_WORKING_KEYWORDS.iter().copied())
        .collect();
    text_row("Open a folder to change how Claude works.", &keywords)
}

/// Help level's row while no folder is open, which a search for help levels finds.
fn no_folder_help_level_row() -> SettingItem {
    text_row(
        "Open a folder to choose a help level for each language.",
        HELP_LEVEL_KEYWORDS,
    )
}

impl Workspace {
    /// Asks the Shell to open the Settings window, or to bring it to the front when it is
    /// open (`Shell::open_settings`).
    pub(super) fn open_settings(&mut self, cx: &mut Context<Self>) {
        cx.emit(WorkspaceEvent::OpenSettings);
    }

    /// Reads the saved Claude preferences again, and checks again the setup that About and
    /// the Claude page show.
    pub(crate) fn refresh_settings(&mut self, cx: &mut Context<Self>) {
        self.settings.prefs = self
            .store
            .lock()
            .ok()
            .and_then(|store| store.chat_prefs().ok());
        cx.notify();
        if self.settings.busy {
            return;
        }
        self.settings.busy = true;
        let operation = cx.background_spawn(async move { settings_lines() });
        cx.spawn(async move |view, cx| {
            let setup = operation.await;
            let _ = view.update(cx, |view, cx| {
                view.settings.busy = false;
                view.settings.setup = setup;
                cx.notify();
            });
        })
        .detach();
    }

    /// The row with the command that signs in to Claude (`sign_in_row`), whose Copy button
    /// shows that it copied.
    fn settings_sign_in_row(&self, command: SharedString, cx: &mut Context<Self>) -> SettingItem {
        let weak = cx.entity().downgrade();
        sign_in_row(
            command,
            self.chat.copied.shows(&CopyKey::SettingsSignIn),
            move |cx| {
                let _ = weak.update(cx, |view, cx| view.show_copied(CopyKey::SettingsSignIn, cx));
            },
        )
    }

    /// Settings → Claude while no conversation is open: the helper and Node.js found, the
    /// sign-in command, the saved preferences and how to change them, and the help level.
    fn claude_page_without_conversation(
        &self,
        page: SettingPage,
        groups: [SettingGroup; 3],
        cx: &mut Context<Self>,
    ) -> SettingPage {
        let [account, behaviour, help] = groups;
        let setup = &self.settings.setup;
        let mut account_items = vec![
            SettingItem::new("Connection", no_field())
                .description(no_conversation_note(setup, self.settings.busy))
                .keywords(ACCOUNT_KEYWORDS.iter().copied()),
        ];
        if !setup.sign_in.is_empty() {
            account_items.push(self.settings_sign_in_row(setup.sign_in.clone().into(), cx));
        }
        let saved = self
            .settings
            .prefs
            .as_ref()
            .map(saved_prefs_lines)
            .unwrap_or_default()
            .into_iter()
            .zip([
                USE_MY_SETUP_KEYWORDS,
                PERMISSIONS_KEYWORDS,
                WHILE_WORKING_KEYWORDS,
            ])
            .map(|(line, keywords)| text_row(line, keywords));
        page.groups([
            account.items(account_items),
            behaviour.items(saved.chain([no_folder_behaviour_row()])),
            help.item(no_folder_help_level_row()),
        ])
    }

    fn show_local_folder(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if let Err(error) = std::process::Command::new("/usr/bin/open")
            .arg(path)
            .spawn()
        {
            self.fail(failures::SHOW_IN_FINDER, error, cx);
        }
    }

    /// The Settings view: a sidebar with the search box and the pages, and the open page.
    /// It is built again each time the window is drawn, so it always shows the settings
    /// as they are.
    pub(super) fn settings_view(&self, cx: &mut Context<Self>) -> AnyElement {
        // The interface's rem (`project_fonts`): the sidebar's lanes grow with the interface.
        let rem = f32::from(cx.theme().font_size);
        let key = cx.try_global::<SettingsPageKey>().map_or(0, |key| key.0);
        Settings::new(("settings", key))
            .when(key > 0, |settings| {
                settings.default_selected_index(SelectIndex {
                    page_ix: page_index(Page::About),
                    group_ix: None,
                })
            })
            .with_group_variant(GroupBoxVariant::Outline)
            .sidebar_width(px(rem_px(13.75, rem)))
            .sidebar_size_range(px(rem_px(10.625, rem))..px(rem_px(20., rem)))
            .pages(PAGES.map(|page| match page {
                Page::Claude => self.claude_page(cx),
                Page::Appearance => self.appearance_page(cx),
                Page::Fonts => self.fonts_page(cx),
                Page::Editor => self.editor_page(cx),
                Page::LanguageTools => self.language_page(cx),
                Page::About => self.about_page(cx),
            }))
            .into_any_element()
    }

    /// Settings → Claude: the account, how Claude works in this project, the help level
    /// of each language, and the Node.js and helper in use.
    fn claude_page(&self, cx: &mut Context<Self>) -> SettingPage {
        let page = settings_page("Claude", Lucide::Sparkles);
        let account = SettingGroup::new()
            .title("Account")
            .description(SUBSCRIPTION_NOTE);
        let behaviour = SettingGroup::new().title("Behavior");
        let help = SettingGroup::new()
            .title("Help level")
            .description(HELP_LEVEL_NOTE);
        let Some(state) = self.chat_state(cx) else {
            return self.claude_page_without_conversation(page, [account, behaviour, help], cx);
        };
        let weak = cx.entity().downgrade();
        let busy = state.turn.is_some();
        let status = connection_status(&state.connection);
        let connection = if offers_reconnect(&state.connection) {
            SettingItem::new(
                "Connection",
                busy_action_field(
                    "Reconnect",
                    Some(Lucide::RefreshCw),
                    &weak,
                    busy,
                    |view, _, cx| {
                        view.chat_command(Command::Reconnect, cx);
                        view.refresh_settings(cx);
                    },
                ),
            )
            .description(busy_note(&status, busy))
        } else {
            SettingItem::new("Connection", no_field()).description(status)
        };
        let mut account_items = vec![connection.keywords(ACCOUNT_KEYWORDS.iter().copied())];
        if let Some(command) = view::connection_notice(&state.connection)
            .and_then(|notice| notice.command)
            .map(SharedString::from)
        {
            account_items.push(self.settings_sign_in_row(command, cx));
        }

        let setup_weak = weak.clone();
        let picker = view::permission_picker(&state);
        let permissions = picker
            .choices
            .iter()
            .map(|choice| {
                Choice::new(choice.mode, choice.label)
                    .enabled(choice.enabled)
                    .warning(choice.mode == PermissionMode::Bypass)
            })
            .collect();
        let permissions_weak = weak.clone();
        let while_working_weak = weak.clone();
        let while_working = vec![
            Choice::new(
                WhileWorking::Steer,
                "Steer: Claude reads it at its next step",
            ),
            Choice::new(WhileWorking::Queue, "Queue: send it when Claude finishes"),
        ];
        let behaviour = behaviour.items([
            SettingItem::new(
                USE_MY_SETUP,
                busy_switch_field(
                    USE_MY_SETUP,
                    state.prefs.use_my_setup,
                    busy,
                    move |on, _, cx| {
                        let _ = setup_weak.update(cx, |view, cx| {
                            view.chat_command(Command::SetUseMySetup(on), cx)
                        });
                    },
                ),
            )
            .description(busy_note(USE_MY_SETUP_NOTE, busy))
            .keywords(USE_MY_SETUP_KEYWORDS.iter().copied()),
            SettingItem::new(
                PERMISSIONS,
                choice_field(
                    PERMISSIONS,
                    permissions,
                    state.prefs.permission_mode,
                    true,
                    move |mode, _, cx| {
                        let _ = permissions_weak.update(cx, |view, cx| {
                            view.chat_command(Command::SetPermissionMode(mode), cx)
                        });
                    },
                ),
            )
            .description(PERMISSIONS_NOTE)
            .layout(Axis::Vertical)
            .keywords(PERMISSIONS_KEYWORDS.iter().copied()),
            SettingItem::new(
                WHILE_WORKING,
                choice_field(
                    WHILE_WORKING,
                    while_working,
                    state.prefs.while_working,
                    true,
                    move |choice, _, cx| {
                        let _ = while_working_weak.update(cx, |view, cx| {
                            view.chat_command(Command::SetWhileWorking(choice), cx)
                        });
                    },
                ),
            )
            .description(WHILE_WORKING_NOTE)
            .layout(Axis::Vertical)
            .keywords(WHILE_WORKING_KEYWORDS.iter().copied()),
        ]);

        let levels = help_languages(state.prefs.help_levels.keys().map(String::as_str))
            .into_iter()
            .map(|(language, label)| {
                let level = view::level_for(&state, &language);
                let weak = weak.clone();
                let choices = HelpLevel::ALL
                    .iter()
                    .map(|level| Choice::new(*level, level.label()))
                    .collect();
                SettingItem::new(
                    label.clone(),
                    menu_field(
                        format!("Help level for {label}"),
                        choices,
                        level,
                        move |level, _, cx| {
                            let language = language.clone();
                            let _ = weak.update(cx, |view, cx| {
                                view.chat_command(Command::SetHelpLevel { language, level }, cx)
                            });
                        },
                    ),
                )
                .keywords(HELP_LEVEL_KEYWORDS.iter().copied())
            });
        let help = help.items(levels);

        let mut groups = vec![account.items(account_items), behaviour, help];
        if let Some(install) = state.install.clone() {
            groups.push(SettingGroup::new().title("Runtime").items([
                code_row(
                    "settings-node",
                    "Node.js",
                    format!("Node {} · {}", install.node_version, install.node_path),
                    RUNTIME_KEYWORDS,
                ),
                code_row(
                    "settings-helper",
                    "Claude helper",
                    format!(
                        "{} · {}",
                        if install.bundled {
                            "Bundled"
                        } else {
                            "Development"
                        },
                        install.helper_dir
                    ),
                    RUNTIME_KEYWORDS,
                ),
            ]));
        }
        page.groups(groups)
    }

    /// Settings → About: the version, the helper and Node.js, the release, the recovery
    /// profile and the third-party notices.
    fn about_page(&self, cx: &mut Context<Self>) -> SettingPage {
        let weak = cx.entity().downgrade();
        let setup = &self.settings.setup;
        let mut lines: Vec<SettingItem> = setup
            .lines
            .iter()
            .enumerate()
            .map(|(index, line)| {
                line_row(
                    format!("settings-line-{index}"),
                    line.clone(),
                    ABOUT_KEYWORDS,
                )
            })
            .collect();
        if let Some(failure) = &setup.failure {
            lines.push(notice_row(
                format!("{failure} Editing, saving and the terminal still work."),
                true,
                ABOUT_KEYWORDS,
            ));
        }
        if self.settings.busy && lines.is_empty() {
            lines.push(text_row(CHECKING_HELPER, ABOUT_KEYWORDS));
        }

        const RECOVERY_PROFILE: &str = "Recovery profile";
        let directory = self.store.lock().unwrap().directory.clone();
        let recovery = SharedString::from(directory.display().to_string());
        let folder_weak = weak.clone();
        let shown = [RECOVERY_PROFILE.into(), recovery.clone()];
        let mut recovery_items = vec![searchable_row(
            shown,
            &["state", "folder", "backup"],
            move |options, _, cx| {
                let directory = directory.clone();
                custom_row(
                    options,
                    RECOVERY_PROFILE,
                    Some(
                        code_note("recovery-profile", recovery.clone(), cx)
                            .mt_1()
                            .into_any_element(),
                    ),
                    Some(
                        action_button(
                            "open-recovery",
                            "Open recovery folder",
                            Some(Lucide::FolderOpen),
                            options,
                            &folder_weak,
                            move |view, _, cx| view.show_local_folder(directory.clone(), cx),
                        )
                        .into_any_element(),
                    ),
                )
            },
        )];
        if let Some(notices) = setup
            .resources
            .as_ref()
            .map(|path| path.join("ThirdPartyNotices"))
            .filter(|path| path.is_dir())
        {
            recovery_items.push(
                SettingItem::new(
                    "Third-party notices",
                    action_field(
                        "Open third-party notices",
                        Some(Lucide::ExternalLink),
                        &weak,
                        move |view, _, cx| view.show_local_folder(notices.clone(), cx),
                    ),
                )
                .description("The licenses of the software that comes with Tandem.")
                .keywords(["licenses", "notices", "open source"]),
            );
        }
        settings_page("About", Lucide::Info).groups([
            SettingGroup::new()
                .title("Tandem")
                .items(lines)
                .footer(|_, _| LIMITS_NOTE),
            SettingGroup::new().title("Recovery").items(recovery_items),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Choice, PAGES, Page, RUNTIME_KEYWORDS, SetupLines, busy_note, choice_index, code_row,
        connection_status, line_row, no_conversation_note, no_folder_behaviour_row,
        no_folder_help_level_row, notice_row, offers_reconnect, page_index, radio_arrow,
        radio_label, release_line, saved_prefs_lines, setup_lines, sign_in_row, text_row,
        wide_item,
    };
    use anyhow::anyhow;
    use gpui_kit::IntoElement;
    use gpui_kit::component::setting::SettingItem;
    use tandem_claude::{Connection, HelperInstall};
    use tandem_core::chat::{ChatPrefs, PermissionMode, WhileWorking};

    /// Whether a search for `query` finds `item`, as the toolkit decides it for a row drawn
    /// by its own code: by its keywords alone, ignoring case.
    fn found(item: &SettingItem, query: &str) -> bool {
        let SettingItem::Element { keywords, .. } = item else {
            panic!("expected a row drawn by its own code");
        };
        let query = query.to_lowercase();
        keywords
            .iter()
            .any(|keyword| keyword.to_lowercase().contains(&query))
    }

    #[test]
    fn a_code_row_is_found_by_its_title_its_text_and_its_keywords() {
        let item = code_row(
            "settings-node",
            "Node.js",
            "Node 22.11.0 · /opt/homebrew/bin/node",
            RUNTIME_KEYWORDS,
        );
        assert!(found(&item, "node.js"));
        assert!(found(&item, "homebrew"));
        assert!(found(&item, "runtime"));
        assert!(!found(&item, "toolchain"));
        let item = code_row("rust-toolchain", "Toolchain", "stable · cargo", &[]);
        assert!(found(&item, "toolchain"));
        let item = code_row("install", "Install with", "brew install jdtls", &[]);
        assert!(found(&item, "install with"));
    }

    #[test]
    fn the_sign_in_command_row_is_found_by_its_title_and_the_command() {
        let item = sign_in_row("claude auth login".into(), false, |_| {});
        assert!(found(&item, "sign-in command"));
        assert!(found(&item, "auth login"));
        assert!(found(&item, "account"));
    }

    #[test]
    fn rows_of_text_are_found_by_the_text_they_show() {
        assert!(found(
            &text_row("Checking the Claude helper…", &[]),
            "claude helper"
        ));
        assert!(found(
            &line_row("line", "Tandem 0.1.0 · macOS Apple Silicon", &[]),
            "apple silicon"
        ));
        assert!(found(
            &notice_row("Menlo is not installed.", false, &["font"]),
            "not installed"
        ));
    }

    #[test]
    fn a_wide_item_is_found_by_its_title_its_description_and_its_keywords() {
        let item = wide_item(
            "Opacity",
            Some("Fades the window."),
            &["alpha"],
            |_, _, _| gpui_kit::div().into_any_element(),
        );
        for query in ["opacity", "fades", "alpha"] {
            assert!(found(&item, query), "{query}");
        }
    }

    #[test]
    fn without_a_folder_behaviour_and_help_level_are_found_by_the_settings_they_hold() {
        let behaviour = no_folder_behaviour_row();
        for query in [
            "permissions",
            "use my claude code setup",
            "bypass",
            "mcp",
            "while claude works",
            "steer",
            "queue",
        ] {
            assert!(found(&behaviour, query), "{query}");
        }
        let help = no_folder_help_level_row();
        for query in ["help level", "expert", "open a folder"] {
            assert!(found(&help, query), "{query}");
        }
    }

    #[test]
    fn choice_index_finds_the_current_choice() {
        let choices = vec![Choice::new(1, "a"), Choice::new(2, "b")];
        assert_eq!(choice_index(&choices, &2), Some(1));
        assert_eq!(choice_index(&choices, &3), None);
    }

    #[test]
    fn an_arrow_moves_to_the_next_radio_button_that_can_be_picked() {
        let all = [true, true, true, true];
        assert_eq!(radio_arrow(&all, 1, "down"), Some((2, 1)));
        assert_eq!(radio_arrow(&all, 1, "right"), Some((2, 1)));
        assert_eq!(radio_arrow(&all, 1, "up"), Some((0, -1)));
        assert_eq!(radio_arrow(&all, 1, "left"), Some((0, -1)));
        // Round the ends: the last button's Tab stop is three before the first's.
        assert_eq!(radio_arrow(&all, 3, "down"), Some((0, -3)));
        assert_eq!(radio_arrow(&all, 0, "up"), Some((3, 3)));
        // Other keys are not the radio buttons'.
        assert_eq!(radio_arrow(&all, 1, "space"), None);
        assert_eq!(radio_arrow(&all, 1, "home"), None);
    }

    #[test]
    fn an_arrow_skips_a_radio_button_that_cannot_be_picked() {
        // A button that cannot be picked is no Tab stop, so it is not counted either.
        let bypass_off = [true, true, false, true];
        assert_eq!(radio_arrow(&bypass_off, 1, "down"), Some((3, 1)));
        assert_eq!(radio_arrow(&bypass_off, 3, "up"), Some((1, -1)));
        assert_eq!(radio_arrow(&bypass_off, 3, "down"), Some((0, -2)));
        // Nowhere to go with one button that can be picked, or from one that cannot.
        assert_eq!(radio_arrow(&[false, true, false], 1, "down"), None);
        assert_eq!(radio_arrow(&bypass_off, 2, "down"), None);
        assert_eq!(radio_arrow(&bypass_off, 9, "down"), None);
    }

    #[test]
    fn a_risky_choice_says_so_in_its_radio_label() {
        let safe = Choice::new(1, "Ask · you approve commands");
        assert_eq!(radio_label(&safe), "Ask · you approve commands");
        let risky = Choice::new(2, "Bypass · never asks, may edit files").warning(true);
        assert_eq!(
            radio_label(&risky),
            "Bypass · never asks, may edit files (risky)"
        );
    }

    #[test]
    fn busy_note_says_when_it_works() {
        assert_eq!(
            busy_note("Loads…", true),
            "Available when Claude finishes. Loads…"
        );
        assert_eq!(busy_note("Loads…", false), "Loads…");
    }

    #[test]
    fn saved_prefs_lines_show_the_saved_choices() {
        assert_eq!(
            saved_prefs_lines(&ChatPrefs::default()),
            [
                "Use my Claude Code setup: On",
                "Permissions: Ask",
                "While Claude works: Steer"
            ]
        );
        let prefs = ChatPrefs {
            use_my_setup: false,
            permission_mode: PermissionMode::Bypass,
            while_working: WhileWorking::Queue,
            ..ChatPrefs::default()
        };
        assert_eq!(
            saved_prefs_lines(&prefs),
            [
                "Use my Claude Code setup: Off",
                "Permissions: Bypass",
                "While Claude works: Queue"
            ]
        );
    }

    /// The first line of About: the version of this build.
    fn version_line() -> String {
        format!("Tandem {} · macOS Apple Silicon", env!("CARGO_PKG_VERSION"))
    }

    #[test]
    fn setup_lines_keep_a_failure_out_of_the_lines() {
        let setup = setup_lines(Err(anyhow!("The Claude helper is not installed.")), |_| {
            unreachable!("there is no helper to run")
        });
        assert_eq!(setup.lines, [version_line()]);
        assert_eq!(
            setup.failure.as_deref(),
            Some("The Claude helper is not installed.")
        );
        assert_eq!(setup.resources, None);
        assert_eq!(setup.sign_in, "claude auth login");

        let helper = HelperInstall {
            dir: "/missing/helper".into(),
            entry: "/missing/helper/main.mjs".into(),
            bundled: false,
            resources: None,
        };
        let setup = setup_lines(Ok(helper.clone()), |_| {
            Err(anyhow!("Node.js 20 or later is not installed."))
        });
        assert_eq!(setup.lines, [version_line()]);
        assert_eq!(
            setup.failure.as_deref(),
            Some("Node.js 20 or later is not installed.")
        );

        let setup = setup_lines(Ok(helper), |_| {
            Ok("Claude helper development · Node 22".into())
        });
        assert_eq!(
            setup.lines,
            [version_line(), "Claude helper development · Node 22".into()]
        );
        assert_eq!(setup.failure, None);
    }

    #[test]
    fn without_a_conversation_connection_shows_the_runtime_or_why_it_cannot_run() {
        let found = SetupLines {
            lines: vec![version_line(), "Claude helper bundled · Node 22".into()],
            ..SetupLines::default()
        };
        assert_eq!(
            no_conversation_note(&found, false),
            "No conversation is open. Claude helper bundled · Node 22"
        );
        let failed = SetupLines {
            lines: vec![version_line()],
            failure: Some("The Claude helper is not installed.".into()),
            ..SetupLines::default()
        };
        assert_eq!(
            no_conversation_note(&failed, false),
            "No conversation is open. The Claude helper is not installed."
        );
        assert_eq!(
            no_conversation_note(&SetupLines::default(), true),
            "No conversation is open. Checking the Claude helper…"
        );
        assert_eq!(
            no_conversation_note(&SetupLines::default(), false),
            "No conversation is open."
        );
    }

    #[test]
    fn a_ready_connection_shows_the_subscription_and_the_claude_code_version() {
        let connection = Connection::Ready {
            subscription: "Max".into(),
            claude_code: "2.1.325".into(),
        };
        assert_eq!(
            connection_status(&connection),
            "Connected · Max · Claude Code 2.1.325"
        );
    }

    #[test]
    fn any_other_connection_shows_its_notice_title_then_its_explanation() {
        assert_eq!(connection_status(&Connection::Starting), "Starting Claude…");
        assert_eq!(
            connection_status(&Connection::Suspended),
            "Starting Claude…"
        );
        assert_eq!(
            connection_status(&Connection::SignedOut {
                hint: "claude auth login".into()
            }),
            "Sign in to Claude. Tandem uses your Claude subscription through Claude Code. Run this command in a terminal, then press Reconnect."
        );
        assert_eq!(
            connection_status(&Connection::Failed {
                message: "Claude stopped unexpectedly. The Claude helper stopped.".into()
            }),
            "Claude stopped. Press Reconnect to start Claude again. (The Claude helper stopped.)"
        );
        assert_eq!(
            connection_status(&Connection::Failed {
                message: "Claude stopped unexpectedly.".into()
            }),
            "Claude stopped. Press Reconnect to start Claude again."
        );
        assert_eq!(
            connection_status(&Connection::Unavailable {
                reason: "Claude is switched off for this run.".into(),
                hint: "Unset TANDEM_CLAUDE_OFFLINE and restart Tandem.".into(),
                can_retry: false,
            }),
            "Claude is unavailable. Claude is switched off for this run. Unset TANDEM_CLAUDE_OFFLINE and restart Tandem."
        );
    }

    #[test]
    fn reconnect_shows_only_where_it_can_help() {
        let unavailable = |can_retry| Connection::Unavailable {
            reason: "r".into(),
            hint: String::new(),
            can_retry,
        };
        for connection in [Connection::Starting, unavailable(false)] {
            assert!(!offers_reconnect(&connection), "{connection:?}");
        }
        for connection in [
            Connection::Ready {
                subscription: "Max".into(),
                claude_code: "2.1.0".into(),
            },
            Connection::Suspended,
            unavailable(true),
            Connection::SignedOut {
                hint: "claude auth login".into(),
            },
            Connection::Refused { reason: "r".into() },
            Connection::Failed {
                message: "m".into(),
            },
        ] {
            assert!(offers_reconnect(&connection), "{connection:?}");
        }
    }

    #[test]
    fn release_line_reads_a_manifest_that_lists_the_bundled_helper() {
        // A release manifest lists every file of the helper's npm tree: about 1.5 MB.
        let resources = tempfile::tempdir().unwrap();
        let files: serde_json::Map<String, serde_json::Value> = (0..9000)
            .map(|i| {
                (
                    format!("Contents/Resources/claude-helper/node_modules/pkg/file-{i}.js"),
                    "0".repeat(64).into(),
                )
            })
            .collect();
        let manifest = serde_json::json!({ "release_id": "redesign-1", "files": files });
        let bytes = serde_json::to_vec_pretty(&manifest).unwrap();
        assert!(bytes.len() > 1024 * 1024);
        std::fs::write(resources.path().join("release-manifest.json"), bytes).unwrap();

        assert_eq!(
            release_line(resources.path()).as_deref(),
            Some("Release: redesign-1")
        );
    }

    #[test]
    fn release_line_is_absent_without_a_manifest() {
        let resources = tempfile::tempdir().unwrap();
        assert_eq!(release_line(resources.path()), None);
    }

    #[test]
    fn each_page_has_its_own_index_and_about_is_last() {
        for (index, page) in PAGES.iter().enumerate() {
            assert_eq!(page_index(*page), index, "{page:?}");
        }
        assert_eq!(page_index(Page::About), PAGES.len() - 1);
    }
}
