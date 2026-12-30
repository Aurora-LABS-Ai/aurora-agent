//! What makes Aurora Chat differ from Build in the window: which product is
//! shown, the chat list by day, the four home rows, and the switcher. The
//! window keeps its own rows and lays these out (`FEATURES.md`).

mod list;
mod switcher;

pub use list::{lines, ChatRow, Line};
pub use switcher::{Switch, SurfaceSwitcher};

use chrono::{DateTime, Utc};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Surface {
    #[default]
    Build,
    Chat,
}

impl Surface {
    /// The saved `auroraSurface` setting; anything but "chat" is Build.
    pub fn saved(value: &str) -> Self {
        if value.trim_matches('"').eq_ignore_ascii_case("chat") {
            Surface::Chat
        } else {
            Surface::Build
        }
    }

    pub fn as_saved(self) -> &'static str {
        match self {
            Surface::Build => "build",
            Surface::Chat => "chat",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Surface::Build => "Aurora Build",
            Surface::Chat => "Aurora Chat",
        }
    }

    pub fn tagline(self) -> &'static str {
        match self {
            Surface::Build => "Build end-to-end full stack applications",
            Surface::Chat => "Ask, research, and think",
        }
    }
}

/// Whether the chat a side was left on is still what the person came back for:
/// touched within two hours. Otherwise the side opens at home.
pub fn still_recent(updated_at: &str, now: DateTime<Utc>) -> bool {
    DateTime::parse_from_rfc3339(updated_at)
        .is_ok_and(|then| (now - then.with_timezone(&Utc)).num_minutes() <= 120)
}

/// One of Chat's four opening rows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Starter {
    pub title: &'static str,
    /// What lands in the box, the caret at its end.
    pub prompt: &'static str,
    pub icon: aurora_ui::Name,
}

/// Today's fixed four: there is no project to word them from.
pub const STARTERS: [Starter; 4] = [
    Starter {
        title: "Research a question and show the sources",
        prompt: "Research this and give me the sources you used, so I can check them: ",
        icon: aurora_ui::Name::Search,
    },
    Starter {
        title: "Explain something in plain language",
        prompt: "Explain this in plain language, and tell me what people usually get wrong about it: ",
        icon: aurora_ui::Name::Book,
    },
    Starter {
        title: "Compare two options and pick one",
        prompt: "Compare these options, then tell me which one you would pick and why: ",
        icon: aurora_ui::Name::Diff,
    },
    Starter {
        title: "Find what we said in an earlier chat",
        prompt: "Look through our earlier chats and tell me what we said about: ",
        icon: aurora_ui::Name::Database,
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_saved_product_and_the_two_hour_rule() {
        assert_eq!(Surface::saved("\"chat\""), Surface::Chat);
        assert_eq!(Surface::saved("anything"), Surface::Build);
        let now: DateTime<Utc> = "2026-12-23T12:00:00Z".parse().unwrap();
        assert!(still_recent("2026-12-23T10:00:00Z", now));
        assert!(!still_recent("2026-12-23T09:59:00Z", now));
        assert!(still_recent("2026-12-23T13:00:00Z", now), "a clock ahead is not old");
        assert!(!still_recent("", now));
    }
}
