//! Commands of the language features of the code editor, in the View, Go and Code menus.
use super::*;
use crate::workspace::ide::CallDirection;
use gpui_kit::component::input::ToggleCodeActions;

actions!(
    tandem,
    [
        InsertSnippet,
        TriggerParameterHints,
        ShowHover,
        RenameSymbol,
        OrganizeImports,
        ShowOutline,
        GoToSymbolInWorkspace,
        GoToTypeDefinition,
        GoToImplementation,
        ShowCallHierarchy,
        ShowOutgoingCalls
    ]
);

/// The language commands of the View menu, listed after the others there.
pub(super) fn view_specs() -> Vec<CommandSpec> {
    vec![spec::<ShowOutline>(
        "Show Outline",
        MenuId::View,
        "",
        &[],
        KeyScope::Global,
    )]
}

/// The language commands of the Go menu, listed after the others there.
pub(super) fn go_specs() -> Vec<CommandSpec> {
    use KeyScope::{Editor, Global};
    use MenuId::Go;
    vec![
        spec::<GoToSymbolInWorkspace>("Go to Symbol in Workspace…", Go, "⌘T", &["cmd-t"], Global),
        spec::<GoToTypeDefinition>("Go to Type Definition", Go, "", &[], Editor),
        spec::<GoToImplementation>("Go to Implementation", Go, "⌘F12", &["cmd-f12"], Editor),
        spec::<ShowCallHierarchy>("Show Call Hierarchy", Go, "⇧⌥H", &["shift-alt-h"], Editor),
        spec::<ShowOutgoingCalls>("Show Outgoing Calls", Go, "", &[], Editor),
    ]
}

/// The language commands of the Code menu, listed after the others there.
pub(super) fn code_specs() -> Vec<CommandSpec> {
    use KeyScope::Editor;
    use MenuId::Code;
    vec![
        spec::<InsertSnippet>("Insert Snippet…", Code, "", &[], Editor),
        spec::<TriggerParameterHints>(
            "Trigger Parameter Hints",
            Code,
            "⇧⌘Space",
            &["cmd-shift-space"],
            Editor,
        ),
        spec::<ShowHover>("Show Hover", Code, "⌘K ⌘I", &["cmd-k cmd-i"], Editor),
        spec::<RenameSymbol>("Rename Symbol", Code, "F2", &["f2"], Editor),
        // The toolkit editor handles this action: it opens its code-action menu, which
        // asks the tab's code-action source.
        spec::<ToggleCodeActions>("Quick Fix…", Code, "⌥↵", &["alt-enter"], Editor),
        spec::<OrganizeImports>("Organize Imports", Code, "⇧⌥O", &["shift-alt-o"], Editor),
    ]
}

/// Routes the language commands to the workspace.
pub(super) fn install(cx: &mut App) {
    routing::on_workspace::<InsertSnippet>(cx, |v, w, c| v.insert_snippet(w, c));
    routing::on_workspace::<TriggerParameterHints>(cx, |v, w, c| v.trigger_signature_help(w, c));
    routing::on_workspace::<ShowHover>(cx, |v, w, c| v.show_hover(w, c));
    routing::on_workspace::<RenameSymbol>(cx, |v, w, c| v.rename_symbol(w, c));
    routing::on_workspace::<OrganizeImports>(cx, |v, w, c| v.organize_imports(w, c));
    routing::on_workspace::<ShowOutline>(cx, |v, w, c| v.show_outline(w, c));
    routing::on_workspace::<GoToSymbolInWorkspace>(cx, |v, w, c| v.open_center("#", w, c));
    routing::on_workspace::<GoToTypeDefinition>(cx, |v, w, c| {
        v.go_to_locations(
            "textDocument/typeDefinition",
            "typeDefinitionProvider",
            "type definition",
            w,
            c,
        )
    });
    routing::on_workspace::<GoToImplementation>(cx, |v, w, c| {
        v.go_to_locations(
            "textDocument/implementation",
            "implementationProvider",
            "implementation",
            w,
            c,
        )
    });
    routing::on_workspace::<ShowCallHierarchy>(cx, |v, w, c| {
        v.show_call_hierarchy(CallDirection::Incoming, w, c)
    });
    routing::on_workspace::<ShowOutgoingCalls>(cx, |v, w, c| {
        v.show_call_hierarchy(CallDirection::Outgoing, w, c)
    });
}

#[cfg(test)]
mod tests {
    // Explicit imports: `super::*` would bring in GPUI's `test` macro through `gpui_kit::*`
    // and shadow Rust's `#[test]`.
    use super::super::{CommandSpec, KeyScope, MenuId, commands};
    use gpui_kit::component::input::ToggleCodeActions;

    fn command(title: &str) -> CommandSpec {
        commands()
            .into_iter()
            .find(|spec| spec.title == title)
            .unwrap_or_else(|| panic!("{title} is a registry command"))
    }

    #[test]
    fn quick_fix_is_option_enter_in_the_editor_and_opens_the_toolkit_menu() {
        let spec = command("Quick Fix…");
        assert_eq!(spec.menu, MenuId::Code);
        assert!(spec.in_menu);
        assert_eq!(spec.shortcut, "⌥↵");
        assert_eq!(spec.keys, ["alt-enter"]);
        assert_eq!(spec.scope, KeyScope::Editor);
        assert!(spec.action().partial_eq(&ToggleCodeActions));
    }

    #[test]
    fn show_outline_is_a_view_command_without_a_key() {
        let spec = command("Show Outline");
        assert_eq!(spec.menu, MenuId::View);
        assert!(spec.in_menu);
        assert_eq!(spec.shortcut, "");
        assert!(spec.keys.is_empty());
        assert_eq!(spec.scope, KeyScope::Global);
    }

    #[test]
    fn go_to_symbol_in_workspace_is_command_t_everywhere_in_the_go_menu() {
        let spec = command("Go to Symbol in Workspace…");
        assert_eq!(spec.menu, MenuId::Go);
        assert!(spec.in_menu);
        assert_eq!(spec.shortcut, "⌘T");
        assert_eq!(spec.keys, ["cmd-t"]);
        assert_eq!(spec.scope, KeyScope::Global);
    }

    #[test]
    fn go_to_type_definition_is_an_editor_command_without_a_key_in_the_go_menu() {
        let spec = command("Go to Type Definition");
        assert_eq!(spec.menu, MenuId::Go);
        assert!(spec.in_menu);
        assert_eq!(spec.shortcut, "");
        assert!(spec.keys.is_empty());
        assert_eq!(spec.scope, KeyScope::Editor);
    }

    #[test]
    fn go_to_implementation_is_command_f12_in_the_editor() {
        let spec = command("Go to Implementation");
        assert_eq!(spec.menu, MenuId::Go);
        assert!(spec.in_menu);
        assert_eq!(spec.shortcut, "⌘F12");
        assert_eq!(spec.keys, ["cmd-f12"]);
        assert_eq!(spec.scope, KeyScope::Editor);
    }

    #[test]
    fn show_call_hierarchy_is_shift_option_h_in_the_editor() {
        let spec = command("Show Call Hierarchy");
        assert_eq!(spec.menu, MenuId::Go);
        assert!(spec.in_menu);
        assert_eq!(spec.shortcut, "⇧⌥H");
        assert_eq!(spec.keys, ["shift-alt-h"]);
        assert_eq!(spec.scope, KeyScope::Editor);
    }

    #[test]
    fn show_outgoing_calls_is_an_editor_command_without_a_key_in_the_go_menu() {
        let spec = command("Show Outgoing Calls");
        assert_eq!(spec.menu, MenuId::Go);
        assert!(spec.in_menu);
        assert_eq!(spec.shortcut, "");
        assert!(spec.keys.is_empty());
        assert_eq!(spec.scope, KeyScope::Editor);
    }

    #[test]
    fn show_hover_is_command_k_command_i_in_the_editor() {
        let spec = command("Show Hover");
        assert_eq!(spec.menu, MenuId::Code);
        assert!(spec.in_menu);
        assert_eq!(spec.shortcut, "⌘K ⌘I");
        assert_eq!(spec.keys, ["cmd-k cmd-i"]);
        assert_eq!(spec.scope, KeyScope::Editor);
    }

    #[test]
    fn organize_imports_is_shift_option_o_in_the_editor() {
        let spec = command("Organize Imports");
        assert_eq!(spec.menu, MenuId::Code);
        assert!(spec.in_menu);
        assert_eq!(spec.shortcut, "⇧⌥O");
        assert_eq!(spec.keys, ["shift-alt-o"]);
        assert_eq!(spec.scope, KeyScope::Editor);
    }
}
