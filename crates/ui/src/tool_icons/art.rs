//! Which drawing file is which mark, per set. The names are the web set's mark
//! names; a test holds these lists to the web files.

use crate::Name;

macro_rules! set {
    ($name:ident, $folder:literal, $($mark:ident => $file:literal,)*) => {
        pub(super) const $name: &[(Name, &str)] = &[
            $((
                Name::$mark,
                include_str!(concat!("../../assets/tool-icons/", $folder, "/", $file, ".svg")),
            )),*
        ];
    };
}

set! { ISOMETRIC, "isometric",
    FileRead => "file-read",
    FileEdit => "file-edit",
    FileWrite => "file-write",
    FileDelete => "file-delete",
    Search => "search",
    Terminal => "terminal",
    Browser => "browser",
    Layers => "layers",
    Checklist => "checklist",
}

set! { VERNIER, "vernier",
    FileRead => "file-read",
    FileWrite => "file-write",
    FileEdit => "file-edit",
    FileDelete => "file-delete",
    FileMove => "file-move",
    Files => "files",
    WorkspaceTree => "workspace-tree",
    Search => "search",
    CodeIndex => "code-index",
    Diff => "diff",
    Terminal => "terminal",
    TerminalWatch => "terminal-watch",
    ShellOutput => "shell-output",
    ProcessStop => "process-stop",
    ProcessList => "process-list",
    Bell => "bell",
    Alert => "alert",
    Checklist => "checklist",
    TaskList => "task-list",
    Database => "database",
    DesignGuidelines => "design-guidelines",
    Book => "book",
    SkillSearch => "skill-search",
    ToolSearch => "tool-search",
    Layers => "layers",
    PanelRight => "panel-right",
    Image => "image",
    Help => "help",
    Cpu => "cpu",
    AgentStart => "agent-start",
    AgentMessage => "agent-message",
    AgentCheck => "agent-check",
    AgentStop => "agent-stop",
    ParentMessage => "parent-message",
    ReportSubmit => "report-submit",
    Browser => "browser",
    BrowserNavigate => "browser-navigate",
    BrowserClick => "browser-click",
    BrowserFill => "browser-fill",
    BrowserKey => "browser-key",
    BrowserScroll => "browser-scroll",
    BrowserScreenshot => "browser-screenshot",
    BrowserViewport => "browser-viewport",
    BrowserOutline => "browser-outline",
    Inspect => "inspect",
    Eye => "eye",
    Contrast => "contrast",
}
