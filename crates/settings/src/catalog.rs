//! What settings pages exist, what each is called and what is inside it
//! (today's `settings-catalog.ts`), and the page-level half of
//! `settings-search.ts`. The Settings search and the command center read the
//! same list, so they cannot disagree.

use aurora_ui as ui;

use crate::search;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageId {
    Profile,
    Providers,
    Tools,
    Agent,
    Mcp,
    Skills,
    Preferences,
    /// Replaces today's Appearance page.
    Look,
    Lights,
    Diagnostics,
    /// Ours: today's window says its version nowhere.
    About,
}

impl PageId {
    /// A stable name, for remembering the page.
    pub fn key(self) -> &'static str {
        match self {
            PageId::Profile => "profile",
            PageId::Providers => "providers",
            PageId::Tools => "tools",
            PageId::Agent => "agent",
            PageId::Mcp => "mcp",
            PageId::Skills => "skills",
            PageId::Preferences => "preferences",
            PageId::Look => "look",
            PageId::Lights => "lights",
            PageId::Diagnostics => "diagnostics",
            PageId::About => "about",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        CATALOG.iter().map(|e| e.id).find(|id| id.key() == key)
    }
}

pub struct Entry {
    pub id: PageId,
    pub nav_label: &'static str,
    pub icon: ui::Name,
    pub group: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    /// Names of controls on the page, as a person would ask for them.
    pub terms: &'static [&'static str],
}

pub const CATALOG: &[Entry] = &[
    Entry {
        id: PageId::Profile,
        nav_label: "Profile",
        icon: ui::Name::Users,
        group: "Personal",
        title: "Profile",
        description: "Your local usage stats — tokens, streaks, longest task, most-used tools.",
        terms: &[
            "token activity", "daily", "weekly", "cumulative", "requests by provider",
            "most used models", "streak", "export as image", "copy as image", "share",
            "cost", "cache reads", "billed tokens", "when you work",
        ],
    },
    Entry {
        id: PageId::Providers,
        nav_label: "Providers",
        icon: ui::Name::Providers,
        group: "Models",
        title: "Providers & Models",
        description: "Connect providers and configure models with models.dev auto-fill.",
        terms: &[
            "api key", "base url", "model", "reasoning", "temperature", "context window",
            "connection test", "image provider", "image model", "generate image",
            "discover models",
        ],
    },
    Entry {
        id: PageId::Tools,
        nav_label: "Tools",
        icon: ui::Name::Shield,
        group: "Agent",
        title: "Tools & Approvals",
        description: "What the agent may run on its own, what it may reach on disk, and what needs your sign-off.",
        terms: &[
            "approval", "auto approve", "auto accept", "syntax validation", "shell", "browser",
            "file changes", "project file map", "file access", "read outside workspace",
            "full access", "outside the project", "absolute path",
            // Rows of the page: it is offered as a place, not row by row.
            "shells", "bash", "git bash", "powershell", "command prompt", "zsh",
            "scan for shells", "add by path",
        ],
    },
    Entry {
        id: PageId::Agent,
        nav_label: "Agent",
        icon: ui::Name::Sliders,
        group: "Agent",
        title: "Agent",
        description: "Agent behavior and per-project code indexing.",
        terms: &[
            "global instructions", "persona", "instruction set", "execution mode", "plan mode",
            "context compaction", "compact at", "summary detail", "compaction model",
            "code index", "saved project indexes", "index storage", "delete index",
            "automatic indexing", "maximum results", "source output limit", "rebuild index",
            "browser control", "browser tools", "tool loading", "optional tools", "on demand",
            "other agents", "let other agents send work", "mcp server", "expose aurora",
        ],
    },
    Entry {
        id: PageId::Mcp,
        nav_label: "MCP",
        icon: ui::Name::Plug,
        group: "Agent",
        title: "MCP Servers",
        description: "Connect Model Context Protocol servers for external tools and resources.",
        terms: &[
            "model context protocol", "server", "stdio", "streamable http", "sse", "tools",
            "resources", "environment variables",
        ],
    },
    Entry {
        id: PageId::Skills,
        nav_label: "Skills",
        icon: ui::Name::Book,
        group: "Agent",
        title: "Skills",
        description: "Reusable coding playbooks the agent loads into context — enable per workspace.",
        terms: &[
            "workspace loadout", "equip", "catalog", "built-in", "global", "project skills",
            "trigger",
        ],
    },
    Entry {
        id: PageId::Preferences,
        nav_label: "Preferences",
        icon: ui::Name::Sliders,
        group: "Window",
        title: "Preferences",
        description: "Personal window preferences — status cues, notifications, and other how-it-feels-for-me toggles.",
        terms: &[
            "startup", "open on launch", "aurora command", "path", "terminal", "right-click menu", "composer", "model selector position", "command center",
            "keyboard shortcut", "typing assistance", "autocorrect", "word completion",
            "prompt refine", "dictation", "quick replies", "starter rows", "chat titles",
            "voice input", "speech", "read aloud", "text to speech", "kokoro", "live status",
            "lights", "led", "notification", "work finished", "asks you something", "sound",
            "volume", "taskbar glow", "header flash", "transcript", "timeline spine",
            "keep the question on screen", "sticky user message", "reasoning", "thinking",
            "keep tool runs open", "message actions", "reply times", "timestamps",
            "smooth tool arrival", "one live line", "tool calls", "work cards", "fold work",
            "work card scrolling", "glide", "glide length", "smooth scrolling", "reply layout",
            "facts", "flow", "note", "page parts", "bars", "key value", "comparison",
            "checklist", "timeline", "hierarchy", "interactive report", "chart", "data table",
            "filter", "metrics", "tree", "text streaming", "turn summary", "chapters",
        ],
    },
    Entry {
        id: PageId::Look,
        nav_label: "Look",
        icon: ui::Name::Palette,
        group: "Window",
        title: "Look",
        description: "Colours, fonts, sizes, corners, spacing and motion of this window.",
        terms: &[
            "appearance", "theme", "color", "accent", "contrast", "corner radius", "motion",
            "reduce motion", "animation", "font", "text size", "typography",
            "message text size", "code block text size", "reset appearance",
        ],
    },
    Entry {
        id: PageId::Lights,
        nav_label: "Lights",
        icon: ui::Name::Bulb,
        group: "Window",
        title: "Lights",
        description: "Your Bluetooth light strips react to what Aurora is doing.",
        terms: &[
            "led", "rgb", "strip", "bluetooth", "ceiling", "needs you", "working", "done",
            "error", "command finished", "recording", "quiet hours", "breathe with the reply",
            "background work", "context gauge", "find strips", "identify",
        ],
    },
    Entry {
        id: PageId::Diagnostics,
        nav_label: "Diagnostics",
        icon: ui::Name::Diagnostics,
        group: "Window",
        title: "Diagnostics",
        description: "What has failed, and where the log lives — so a crash is still readable after the window is gone.",
        terms: &[
            "log", "logs", "log file", "aurora.log", "error", "errors", "crash", "panic",
            "stack trace", "recent problems", "clear the log", "send to agent", "troubleshoot",
            "report a bug",
        ],
    },
    Entry {
        id: PageId::About,
        nav_label: "About",
        icon: ui::Name::Info,
        group: "Window",
        title: "About",
        description: "Which version this is, and who makes Aurora.",
        terms: &[
            "version", "build date", "aurora labs", "made by", "contributors", "credits", "license",
            "github", "copy details",
        ],
    },
];

pub fn entry(id: PageId) -> &'static Entry {
    CATALOG
        .iter()
        .find(|e| e.id == id)
        .unwrap_or(&CATALOG[0])
}

impl Entry {
    /// Everything this page can be found by.
    pub fn text(&self) -> String {
        format!(
            "{} {} {} {}",
            self.nav_label,
            self.title,
            self.description,
            self.terms.join(" ")
        )
    }

    fn name(&self) -> String {
        format!("{} {}", self.nav_label, self.title)
    }

    pub fn matches(&self, query: &str) -> bool {
        search::matches(&self.text(), query.trim())
    }

    /// The indexed control this query hit, when it is not the page's own name:
    /// what the command center shows and hands over as the query.
    pub fn matched_term(&self, query: &str) -> Option<&'static str> {
        let query = search::normalize(query);
        if query.is_empty() || search::matches(&self.name(), &query) {
            return None;
        }
        self.terms
            .iter()
            .find(|term| search::matches(term, &query))
            .or_else(|| {
                // A misspelt query still names the control it was after.
                self.terms
                    .iter()
                    .find(|term| search::matches_nearly(term, &query))
            })
            .copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(query: &str) -> Vec<PageId> {
        CATALOG
            .iter()
            .filter(|e| e.matches(query))
            .map(|e| e.id)
            .collect()
    }

    #[test]
    fn finds_the_page_that_owns_a_control() {
        assert!(found("tool loading").contains(&PageId::Agent));
        assert_eq!(found("chapter"), [PageId::Preferences]);
        assert!(found("APPEARANCE").contains(&PageId::Look));
    }

    #[test]
    fn does_not_match_inside_another_word() {
        assert_eq!(found("log"), [PageId::Diagnostics]);
    }

    #[test]
    fn names_the_control_that_was_hit() {
        let preferences = entry(PageId::Preferences);
        assert_eq!(preferences.matched_term("chapter"), Some("chapters"));
        assert_eq!(preferences.matched_term("TIMELINE"), Some("timeline spine"));
        assert_eq!(preferences.matched_term("preferences"), None);
        assert_eq!(preferences.matched_term("c"), None);
        assert_eq!(preferences.matched_term("provider"), None);
        assert_eq!(preferences.matched_term("chaptr"), Some("chapters"));
        assert_eq!(
            entry(PageId::Agent).matched_term("compact"),
            Some("context compaction")
        );
    }

    #[test]
    fn every_page_is_listed_once_with_something_to_find_it_by() {
        for (at, one) in CATALOG.iter().enumerate() {
            assert!(!one.terms.is_empty(), "{:?}", one.id);
            assert!(CATALOG[at + 1..].iter().all(|other| other.id != one.id));
            assert_eq!(PageId::from_key(one.id.key()), Some(one.id));
        }
    }
}
