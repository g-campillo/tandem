//! The icon at the start of each tool call in the chat: the Model Context Protocol logo
//! for MCP tools, a Lucide icon for each of Claude Code's own tools, and a wrench for any
//! other tool.
use gpui_kit::SharedString;
use gpui_kit::assets::{IconName, IconNamed};
use tandem_core::chat::ActivityKind;

/// The icon of a tool call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ToolIcon {
    /// One of GPUI Kit's Lucide icons.
    Lucide(IconName),
    /// The Model Context Protocol logo, one of Tandem's own icons.
    Mcp,
}

impl IconNamed for ToolIcon {
    fn path(self) -> SharedString {
        match self {
            ToolIcon::Lucide(name) => name.path(),
            ToolIcon::Mcp => crate::assets::MCP_ICON.into(),
        }
    }
}

/// The icon of the tool named `tool`, such as `Bash` or `mcp__brain__brain_search`.
/// A name Tandem does not know gets the wrench.
pub(super) fn tool_icon(tool: &str) -> ToolIcon {
    if tool.starts_with("mcp__") {
        return ToolIcon::Mcp;
    }
    let name = match tool {
        "ListMcpResourcesTool"
        | "ReadMcpResourceTool"
        | "ReadMcpResourceDirTool"
        | "WaitForMcpServers" => return ToolIcon::Mcp,
        "Bash" | "PowerShell" | "BashOutput" | "KillShell" => IconName::Terminal,
        "Monitor" => IconName::Activity,
        "Read" => IconName::FileText,
        "Write" => IconName::FilePlus,
        "Edit" | "MultiEdit" => IconName::FilePen,
        "NotebookEdit" => IconName::NotebookPen,
        "Grep" | "Glob" => IconName::Search,
        "WebSearch" | "WebFetch" => IconName::Globe,
        "TodoWrite" | "TaskCreate" | "TaskGet" | "TaskList" | "TaskUpdate" | "TaskStop" => {
            IconName::ListChecks
        }
        "Agent" | "Task" => IconName::Bot,
        "Skill" => IconName::BookOpen,
        "Workflow" => IconName::Workflow,
        "LSP" => IconName::Code,
        "AskUserQuestion" => IconName::MessageCircleQuestionMark,
        "EnterPlanMode" | "ExitPlanMode" => IconName::ClipboardList,
        "EnterWorktree" | "ExitWorktree" => IconName::GitBranch,
        "CronCreate" | "CronDelete" | "CronList" | "ScheduleWakeup" => IconName::CalendarClock,
        "SendMessage" => IconName::Send,
        _ => IconName::Wrench,
    };
    ToolIcon::Lucide(name)
}

/// The icon of a tool call to `tool` of `kind`. A call saved before calls carried a tool
/// name (`None` or empty) gets the icon of its kind.
pub(super) fn call_icon(tool: Option<&str>, kind: ActivityKind) -> ToolIcon {
    if let Some(tool) = tool.filter(|tool| !tool.is_empty()) {
        return tool_icon(tool);
    }
    ToolIcon::Lucide(match kind {
        ActivityKind::Read => IconName::FileText,
        ActivityKind::Search => IconName::Search,
        ActivityKind::WebSearch | ActivityKind::WebFetch => IconName::Globe,
        ActivityKind::Command => IconName::Terminal,
        ActivityKind::Edit => IconName::FilePen,
        ActivityKind::Tool => IconName::Wrench,
    })
}

#[cfg(test)]
mod tests {
    use super::{ToolIcon, call_icon, tool_icon};
    use gpui_kit::AssetSource;
    use gpui_kit::assets::{IconName, IconNamed};
    use tandem_core::chat::ActivityKind;

    /// Each of Claude Code's own tools that has a Lucide icon, with that icon.
    const BUILTIN: &[(&str, IconName)] = &[
        ("Bash", IconName::Terminal),
        ("PowerShell", IconName::Terminal),
        ("BashOutput", IconName::Terminal),
        ("KillShell", IconName::Terminal),
        ("Monitor", IconName::Activity),
        ("Read", IconName::FileText),
        ("Write", IconName::FilePlus),
        ("Edit", IconName::FilePen),
        ("MultiEdit", IconName::FilePen),
        ("NotebookEdit", IconName::NotebookPen),
        ("Grep", IconName::Search),
        ("Glob", IconName::Search),
        ("WebSearch", IconName::Globe),
        ("WebFetch", IconName::Globe),
        ("TodoWrite", IconName::ListChecks),
        ("TaskCreate", IconName::ListChecks),
        ("TaskGet", IconName::ListChecks),
        ("TaskList", IconName::ListChecks),
        ("TaskUpdate", IconName::ListChecks),
        ("TaskStop", IconName::ListChecks),
        ("Agent", IconName::Bot),
        ("Task", IconName::Bot),
        ("Skill", IconName::BookOpen),
        ("Workflow", IconName::Workflow),
        ("LSP", IconName::Code),
        ("AskUserQuestion", IconName::MessageCircleQuestionMark),
        ("EnterPlanMode", IconName::ClipboardList),
        ("ExitPlanMode", IconName::ClipboardList),
        ("EnterWorktree", IconName::GitBranch),
        ("ExitWorktree", IconName::GitBranch),
        ("CronCreate", IconName::CalendarClock),
        ("CronDelete", IconName::CalendarClock),
        ("CronList", IconName::CalendarClock),
        ("ScheduleWakeup", IconName::CalendarClock),
        ("SendMessage", IconName::Send),
    ];

    #[test]
    fn mcp_tools_show_the_mcp_logo() {
        for tool in [
            "mcp__brain__brain_search",
            "mcp__claude-artifacts__publish",
            "mcp__tandem__propose_plan",
            "ListMcpResourcesTool",
            "ReadMcpResourceTool",
            "ReadMcpResourceDirTool",
            "WaitForMcpServers",
        ] {
            assert_eq!(tool_icon(tool), ToolIcon::Mcp, "{tool}");
        }
    }

    #[test]
    fn each_of_claude_codes_tools_has_its_icon() {
        assert_eq!(BUILTIN.len(), 35);
        for &(tool, icon) in BUILTIN {
            assert_eq!(tool_icon(tool), ToolIcon::Lucide(icon), "{tool}");
        }
    }

    #[test]
    fn any_other_tool_gets_the_wrench() {
        for tool in [
            "ToolSearch",
            "RemoteTrigger",
            "SomeNewTool",
            "",
            "bash",
            "mcp_brain_search",
        ] {
            assert_eq!(
                tool_icon(tool),
                ToolIcon::Lucide(IconName::Wrench),
                "{tool:?}"
            );
        }
    }

    #[test]
    fn a_call_without_a_tool_name_gets_the_icon_of_its_kind() {
        for (kind, icon) in [
            (ActivityKind::Read, IconName::FileText),
            (ActivityKind::Search, IconName::Search),
            (ActivityKind::WebSearch, IconName::Globe),
            (ActivityKind::WebFetch, IconName::Globe),
            (ActivityKind::Command, IconName::Terminal),
            (ActivityKind::Edit, IconName::FilePen),
            (ActivityKind::Tool, IconName::Wrench),
        ] {
            assert_eq!(call_icon(None, kind), ToolIcon::Lucide(icon), "{kind:?}");
        }
        assert_eq!(
            call_icon(Some(""), ActivityKind::Command),
            ToolIcon::Lucide(IconName::Terminal)
        );
        // The tool's name wins over the kind.
        assert_eq!(
            call_icon(Some("mcp__brain__brain_get"), ActivityKind::Tool),
            ToolIcon::Mcp
        );
        assert_eq!(
            call_icon(Some("Bash"), ActivityKind::Read),
            ToolIcon::Lucide(IconName::Terminal)
        );
    }

    #[test]
    fn every_icon_loads_from_the_assets() {
        let icons = std::iter::once(ToolIcon::Mcp)
            .chain(BUILTIN.iter().map(|&(tool, _)| tool_icon(tool)))
            .chain(std::iter::once(tool_icon("SomeNewTool")));
        for icon in icons {
            let path = icon.path();
            assert!(
                crate::assets::TandemAssets
                    .load(&path)
                    .is_ok_and(|bytes| bytes.is_some()),
                "{path}"
            );
        }
    }
}
