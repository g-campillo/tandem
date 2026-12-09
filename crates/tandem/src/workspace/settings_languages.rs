//! Settings → Language tools: a card for Rust, one for Python, and one for each tool group
//! in tandem_core::SERVER_KINDS that the project uses, each with what was found, what is
//! missing, and trusting the project.
use super::settings::{
    action_button, action_field, busy_action_field, code_row, custom_row, no_field, notice_row,
    searchable_row, settings_page, text_row,
};
use super::*;
use crate::appearance::palette;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::input::Input;
use gpui_kit::component::setting::{SettingGroup, SettingItem, SettingPage};
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use std::collections::BTreeSet;
use tandem_core::languages::{language_id_for_path, tool_kind};

const LANGUAGE_TOOLS_NOTE: &str = "Tandem uses the language servers already on your Mac and never installs them. They run with your user permissions, so enable them only for projects you trust.";
/// Why the Python tools cannot start while Pyright is missing, and what to do.
const PYRIGHT_MISSING: &str = "Pyright isn’t installed, so Python tools can’t start. Install it, then choose Recheck installed tools.";
/// What the Python interpreter field does when it is left empty.
const INTERPRETER_NOTE: &str = "Leave it empty to use the project’s .venv or pyenv interpreter.";

/// What a search for the installed tools matches.
const TOOLS_KEYWORDS: &[&str] = &["language server", "lsp", "tools", "recheck", "install"];

/// What a search for the tools of `kind` matches.
fn kind_keywords(kind: ToolKind) -> Vec<&'static str> {
    vec![kind.label(), kind.key(), "language server", "lsp", "trust"]
}

/// The page's one row while the Workspace has no project: the window's selected project
/// has no editor until its Code view shows. A search for the tools of any language finds it.
fn no_project_row() -> SettingItem {
    let keywords: Vec<&'static str> = TOOLS_KEYWORDS
        .iter()
        .copied()
        .chain(ToolKind::ALL.iter().copied().flat_map(kind_keywords))
        .collect();
    text_row(
        "Show the Code view of a project to choose its language tools.",
        &keywords,
    )
}

/// What enabling the tools of `kind` runs, shown until the project trusts them.
pub(super) fn trust_notice(kind: ToolKind) -> &'static str {
    match kind {
        ToolKind::Rust => {
            "Enabling runs rust-analyzer and Cargo with your local user permissions, including the build scripts and proc macros of the project and its dependencies, as cargo build would. Open only projects you trust. Automatic Cargo checks and auto-installation stay off."
        }
        ToolKind::Python => {
            "Pyright, Node and the selected interpreter run with your local user permissions. Enable them only for a trusted project/environment."
        }
        ToolKind::Java => {
            "Enabling runs jdtls on the Java runtime shown above, with your local user permissions. It imports Maven and Gradle builds offline, which runs their build logic, and keeps its workspace in Tandem’s state folder, not in the project. Enable it only for projects you trust."
        }
        ToolKind::Swift => {
            "Enabling runs SourceKit-LSP with your local user permissions. To index a package it builds it in Tandem’s state folder, which runs package plugins and macros and resolves package dependencies as swift build would. In an Xcode project it runs xcode-build-server, which reads Xcode’s build logs for the compiler flags. Enable it only for projects you trust."
        }
        ToolKind::TypeScript => {
            "Enabling runs the TypeScript language server with your local user permissions. It uses the project’s own TypeScript in node_modules when there is one, which runs code installed by the project. It never installs type packages. Enable it only for projects you trust."
        }
        ToolKind::Vue => {
            "Enabling runs the Vue language server and typescript-language-server with the project’s TypeScript and Vue’s TypeScript plugin, with your local user permissions. In a Nuxt project it also runs the project’s nuxt prepare, which loads nuxt.config and its modules (project code), whenever the server starts or a file is added or removed in an auto-import folder. Enable it only for projects you trust."
        }
        ToolKind::Svelte => {
            "Enabling runs svelte-language-server with your local user permissions. It loads the project’s svelte.config.js, which runs project code, and in a SvelteKit project it runs the project’s svelte-kit sync whenever the server starts or a route file is added or removed, so route types stay current. Enable it only for projects you trust."
        }
        ToolKind::Web => {
            "Enabling runs the HTML, CSS and JSON language servers from vscode-langservers-extracted with your local user permissions. They do not download JSON schemas. Enable them only for projects you trust."
        }
    }
}

/// The tool groups that serve at least one of `files`.
pub(super) fn project_kinds<'a>(files: impl IntoIterator<Item = &'a str>) -> BTreeSet<ToolKind> {
    files
        .into_iter()
        .filter_map(|file| tool_kind(language_id_for_path(file)))
        .collect()
}

impl Workspace {
    /// Settings → Language tools: rechecking the installed tools, then a card for Rust, one
    /// for Python, and one for each other tool group the project trusts, has files for or
    /// has open in a tab. Without a project, one row says how to get them.
    pub(super) fn language_page(&self, cx: &mut Context<Self>) -> SettingPage {
        let page = settings_page("Language tools", Lucide::Wrench);
        if self.project.is_none() {
            return page.groups([SettingGroup::new()
                .title("Tools")
                .description(LANGUAGE_TOOLS_NOTE)
                .item(no_project_row())]);
        }
        let weak = cx.entity().downgrade();
        let mut groups = vec![
            self.installed_tools_group(&weak),
            self.rust_group(&weak),
            self.python_group(&weak),
        ];
        groups.extend(
            self.shown_kinds()
                .0
                .into_iter()
                .map(|kind| self.kind_group(kind, &weak)),
        );
        page.groups(groups)
    }

    /// The registry kinds Settings shows a card for (trusted, with files in the project or
    /// open in a tab) and the labels of the others; none without a project.
    fn shown_kinds(&self) -> (Vec<ToolKind>, Vec<&'static str>) {
        if self.project.is_none() {
            return (Vec::new(), Vec::new());
        }
        let used = project_kinds(self.index.files.iter().map(String::as_str));
        let open: BTreeSet<ToolKind> = self
            .tabs
            .iter()
            .filter_map(|tab| tool_kind(tab.document.language()))
            .collect();
        let (shown, hidden): (Vec<ToolKind>, Vec<ToolKind>) = SERVER_KINDS
            .iter()
            .map(|(kind, _)| *kind)
            .partition(|kind| {
                self.dev.settings.trust(*kind).is_some()
                    || used.contains(kind)
                    || open.contains(kind)
            });
        (shown, hidden.into_iter().map(ToolKind::label).collect())
    }

    /// The card that checks for installed tools again, with what the last check found
    /// wrong and the languages the project has no files of.
    fn installed_tools_group(&self, weak: &WeakEntity<Self>) -> SettingGroup {
        let mut items = vec![
            SettingItem::new(
                "Installed tools",
                action_field(
                    "Recheck installed tools",
                    Some(Lucide::RefreshCw),
                    weak,
                    |view, _, cx| view.discover_tools(cx),
                ),
            )
            .description(if self.dev.discovering {
                "Inspecting installed tools…"
            } else {
                "Looks for language servers and toolchains again."
            })
            .disabled(self.dev.discovering)
            .keywords(TOOLS_KEYWORDS.iter().copied()),
        ];
        if !self.dev.tool_error.is_empty() {
            items.push(notice_row(
                self.dev.tool_error.clone(),
                true,
                TOOLS_KEYWORDS,
            ));
        }
        let hidden = self.shown_kinds().1;
        if !hidden.is_empty() {
            items.push(text_row(
                format!("No {} files in this project.", hidden.join(", ")),
                TOOLS_KEYWORDS,
            ));
        }
        SettingGroup::new()
            .title("Tools")
            .description(LANGUAGE_TOOLS_NOTE)
            .items(items)
    }

    /// The Rust card: rust-analyzer's state, the toolchain found, and trusting the project.
    fn rust_group(&self, weak: &WeakEntity<Self>) -> SettingGroup {
        let enabled = self.dev.language.is_some();
        let keywords = kind_keywords(ToolKind::Rust);
        let mut items = Vec::new();
        let status = SettingItem::new(
            "Rust tools",
            match &self.dev.rust {
                Some(_) => action_field(
                    if enabled {
                        "Disable Rust tools"
                    } else {
                        "Trust project and enable Rust"
                    },
                    None,
                    weak,
                    move |view, _, cx| {
                        if enabled {
                            view.disable_language(cx)
                        } else {
                            view.authorize_language(cx)
                        }
                    },
                ),
                None => no_field(),
            },
        )
        .description(self.dev.health.clone())
        .disabled(self.loading || self.dev.discovering)
        .keywords(keywords.iter().copied());
        items.push(status);
        if let Some(tools) = &self.dev.rust {
            items.push(code_row(
                "rust-toolchain",
                "Toolchain",
                format!("{} · {}", tools.label, tools.cargo.display()),
                &keywords,
            ));
            if !enabled {
                items.push(notice_row(trust_notice(ToolKind::Rust), false, &keywords));
            }
        }
        if enabled {
            items.push(
                SettingItem::new(
                    "Language server",
                    action_field(
                        "Restart language server",
                        Some(Lucide::RotateCw),
                        weak,
                        |view, _, cx| {
                            if let Some(manager) = &view.dev.language {
                                manager.restart();
                            }
                            view.invalidate_language(cx);
                            cx.notify();
                        },
                    ),
                )
                .keywords(keywords.iter().copied()),
            );
        }
        SettingGroup::new()
            .title("Rust")
            .description(
                "Completion and navigation from rust-analyzer, and formatting with rustfmt.",
            )
            .items(items)
    }

    /// The Python card: Pyright's state, the interpreter found, trusting the project, and
    /// choosing the interpreter.
    fn python_group(&self, weak: &WeakEntity<Self>) -> SettingGroup {
        let enabled = self.dev.python_language.is_some();
        let keywords = kind_keywords(ToolKind::Python);
        let pyright_missing = self
            .dev
            .python
            .as_ref()
            .is_some_and(|tools| tools.server.is_none());
        let mut items = vec![
            SettingItem::new(
                "Python tools",
                match &self.dev.python {
                    Some(_) => busy_action_field(
                        if enabled {
                            "Disable Python tools"
                        } else {
                            "Trust project and enable Python"
                        },
                        None,
                        weak,
                        self.dev.discovering || pyright_missing,
                        |view, _, cx| view.authorize_python(cx),
                    ),
                    None => no_field(),
                },
            )
            .description(self.dev.python_health.clone())
            .keywords(keywords.iter().copied()),
        ];
        if pyright_missing {
            items.push(notice_row(PYRIGHT_MISSING, false, &keywords));
            items.push(code_row(
                "install-python",
                "Install with",
                "npm install -g pyright",
                &keywords,
            ));
        }
        if !self.dev.python_error.is_empty() {
            items.push(notice_row(self.dev.python_error.clone(), true, &keywords));
        }
        if let Some(tools) = &self.dev.python {
            items.push(code_row(
                "python-interpreter",
                tools.label.clone(),
                tools.interpreter.display().to_string(),
                &keywords,
            ));
            if !enabled {
                items.push(notice_row(trust_notice(ToolKind::Python), false, &keywords));
            }
        }
        let (input, discovering, weak) = (
            self.dev.python_path.clone(),
            self.dev.discovering,
            weak.clone(),
        );
        const INTERPRETER: &str = "Interpreter";
        items.push(searchable_row(
            [INTERPRETER.into(), INTERPRETER_NOTE.into()],
            &["venv", "virtualenv", "python"],
            move |options, _, cx| {
                let horizontal = options.layout().is_horizontal();
                let p = palette(cx.theme().mode);
                custom_row(
                    options,
                    INTERPRETER,
                    Some(
                        div()
                            .text_sm()
                            .text_color(p.secondary_foreground)
                            .child(INTERPRETER_NOTE)
                            .into_any_element(),
                    ),
                    Some(
                        div()
                            .flex()
                            .gap_2()
                            .map(|controls| {
                                if horizontal {
                                    controls.items_center()
                                } else {
                                    controls.flex_col()
                                }
                            })
                            .child(
                                Input::new(&input)
                                    .aria_label("Python interpreter path")
                                    .with_size(options.size())
                                    .map(|input| {
                                        if horizontal {
                                            input.w(rems(13.75))
                                        } else {
                                            input.w_full()
                                        }
                                    }),
                            )
                            .child(action_button(
                                "select-python",
                                "Select interpreter",
                                None,
                                &options.with_disabled(discovering),
                                &weak,
                                |view, _, cx| view.select_python(cx),
                            ))
                            .into_any_element(),
                    ),
                )
            },
        ));
        SettingGroup::new()
            .title("Python")
            .description("Completion and navigation from Pyright, with the interpreter below. Pyright does not format Python.")
            .items(items)
    }

    /// The card of a registry kind: what is missing and how to install it, the tools found
    /// and their notes, trusting the project, and the servers' state.
    fn kind_group(&self, kind: ToolKind, weak: &WeakEntity<Self>) -> SettingGroup {
        let (key, label) = (kind.key(), kind.label());
        let keywords = kind_keywords(kind);
        let group = SettingGroup::new().title(label);
        let Some(slot) = self.dev.servers.get(&kind) else {
            return group.item(text_row("Not checked yet.", &keywords));
        };
        let mut items = Vec::new();
        if let Some(missing) = &slot.missing {
            items.push(notice_row(missing.message.clone(), true, &keywords));
            items.extend(missing.install.iter().enumerate().map(|(index, command)| {
                code_row(
                    format!("install-{key}-{index}"),
                    "Install with",
                    command.clone(),
                    &keywords,
                )
            }));
        }
        let Some(tools) = &slot.tools else {
            return group.items(items);
        };
        let trusted = self.dev.settings.trust(kind) == Some(&tools.fingerprint);
        items.push(
            SettingItem::new(
                format!("{label} tools"),
                action_field(
                    if trusted {
                        format!("Disable {label} tools")
                    } else {
                        format!("Trust project and enable {label}")
                    },
                    None,
                    weak,
                    move |view, _, cx| {
                        if trusted {
                            view.distrust_kind(kind, cx)
                        } else {
                            view.trust_kind(kind, cx)
                        }
                    },
                ),
            )
            .description(tools.label.clone())
            .disabled(self.loading || self.dev.discovering)
            .keywords(keywords.iter().copied()),
        );
        for (index, tool_note) in tools.notes.iter().enumerate() {
            items.push(text_row(tool_note.text.clone(), &keywords));
            if let Some(command) = &tool_note.command {
                items.push(code_row(
                    format!("note-{key}-{index}"),
                    "Command",
                    command.clone(),
                    &keywords,
                ));
            }
        }
        if !trusted {
            items.push(notice_row(trust_notice(kind), false, &keywords));
        } else {
            items.extend(
                slot.health
                    .iter()
                    .map(|line| text_row(line.clone(), &keywords)),
            );
            items.push(
                SettingItem::new(
                    "Language servers",
                    action_field(
                        format!("Restart {label} tools"),
                        Some(Lucide::RotateCw),
                        weak,
                        move |view, _, cx| view.restart_kind(kind, cx),
                    ),
                )
                .keywords(keywords.iter().copied()),
            );
        }
        group.items(items)
    }
}

#[cfg(test)]
mod tests {
    use super::{no_project_row, project_kinds, trust_notice};
    use gpui_kit::component::setting::SettingItem;
    use std::collections::BTreeSet;
    use tandem_core::ToolKind;

    #[test]
    fn project_kinds_come_from_file_names() {
        assert_eq!(
            project_kinds(["a.swift", "b.tsx", "README.md", "c.scss"]),
            BTreeSet::from([ToolKind::Swift, ToolKind::TypeScript, ToolKind::Web])
        );
        assert!(project_kinds([]).is_empty());
    }

    #[test]
    fn without_a_project_editor_the_row_is_found_by_every_language_and_its_text() {
        let SettingItem::Element { keywords, .. } = no_project_row() else {
            panic!("expected a row drawn by its own code");
        };
        let found = |query: &str| {
            keywords
                .iter()
                .any(|keyword| keyword.to_lowercase().contains(&query.to_lowercase()))
        };
        for query in ["language server", "rust", "python", "show the code view"] {
            assert!(found(query), "{query}");
        }
        for kind in ToolKind::ALL {
            assert!(found(kind.label()), "{kind:?}");
        }
    }

    #[test]
    fn every_kind_has_a_trust_notice() {
        for kind in ToolKind::ALL {
            assert!(!trust_notice(kind).is_empty(), "{kind:?}");
        }
    }
}
