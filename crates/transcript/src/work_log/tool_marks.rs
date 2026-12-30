//! Which mark a tool's row wears, one for each act, so rows can be told apart
//! without reading them. How a mark is drawn is the person's choice (Appearance,
//! Tool icons: `aurora_ui::tool_mark`).

use aurora_ui::Name;

pub(crate) fn tool_icon(tool: &str) -> Name {
    match tool {
        "file_read" | "multi_file_read" => Name::FileRead,
        "file_write" | "file_create" => Name::FileWrite,
        "file_edit" | "file_patch" | "search_replace" | "multi_search_replace" => Name::FileEdit,
        "move_path" | "folder_move" => Name::FileMove,
        "delete_path" | "file_delete" | "folder_delete" => Name::FileDelete,
        "glob" | "folder_create" | "editor_open_file" => Name::Files,
        "grep" | "auroro_websearch" | "auroro_web_search" => Name::Search,
        "workspace_tree" => Name::WorkspaceTree,
        "code" => Name::CodeIndex,

        "shell_kill" => Name::ProcessStop,
        "shell_list_processes" => Name::ProcessList,
        "shell_read_output" => Name::ShellOutput,
        "shell_notify" => Name::Bell,
        _ if tool.starts_with("shell") => Name::Terminal,
        "terminal" => Name::TerminalWatch,

        "TaskCreate" | "TaskUpdate" | "TaskList" => Name::Checklist,
        "plan_read" => Name::TaskList,
        "aurora_skill_load" => Name::Book,
        "aurora_skill_search" => Name::SkillSearch,
        "tool_search" => Name::ToolSearch,
        "read_artifact" | "present_artifact" => Name::PanelRight,
        "generate_image" | "generate_video" => Name::Image,
        "ask_question" => Name::Help,
        "recall" | "remember" => Name::Database,
        "report_aurora_issue" => Name::Alert,
        "design_guidelines" | "canvas_guidelines" | "browser_guidelines" | "phone_guidelines" => {
            Name::DesignGuidelines
        }

        "spawn_agent" => Name::AgentStart,
        "send_message" => Name::AgentMessage,
        "get_task_output" => Name::AgentCheck,
        "stop_agent" => Name::AgentStop,
        "list_models" => Name::Cpu,
        "message_parent" => Name::ParentMessage,
        "submit_report" => Name::ReportSubmit,

        "browser_click" | "phone_touch" => Name::BrowserClick,
        "browser_screenshot" | "canvas_screenshot" | "phone_screen" => Name::BrowserScreenshot,
        "browser_press_key" | "phone_keys" => Name::BrowserKey,
        "browser_navigate" => Name::BrowserNavigate,
        "browser_fill" => Name::BrowserFill,
        "browser_scroll" => Name::BrowserScroll,
        "browser_set_viewport" => Name::BrowserViewport,
        "browser_page_outline" | "browser_a11y_tree" => Name::BrowserOutline,
        "browser_inspect_element" => Name::Inspect,
        "browser_view" => Name::Eye,
        "browser_emulate_media" => Name::Contrast,
        "browser_get_console_logs" => Name::Terminal,
        _ if tool.starts_with("browser") => Name::Browser,
        _ if tool.starts_with("phone") => Name::Phone,

        _ if tool.starts_with("mcp_") => Name::Mcp,
        _ => Name::Wrench,
    }
}

#[cfg(test)]
mod tests {
    use super::tool_icon;
    use aurora_ui::Name;

    #[test]
    fn acts_on_a_command_do_not_look_like_running_one() {
        let run = tool_icon("shell_execute");
        for other in ["shell_kill", "shell_list_processes", "shell_read_output", "shell_notify", "terminal"] {
            assert_ne!(tool_icon(other), run, "{other}");
        }
        assert_eq!(tool_icon("shell_spawn"), run);
    }

    #[test]
    fn a_tool_nobody_drew_a_mark_for_still_has_its_family_s() {
        assert_eq!(tool_icon("browser_something_new"), Name::Browser);
        assert_eq!(tool_icon("phone_something_new"), Name::Phone);
        assert_eq!(tool_icon("mcp_server_tool"), Name::Mcp);
        assert_eq!(tool_icon("something_else"), Name::Wrench);
    }
}
