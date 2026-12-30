//! The command center (Ctrl+K) and the window's keys. What it lists is today's
//! list (`AgentCommandCenter.tsx`) cut to what this window can do; `search.rs`
//! ranks it, `view.rs` draws it, `run.rs` runs the choice.

mod run;
mod search;
mod shortcut;
mod view;

pub use shortcut::use_shortcut;
pub use view::{Palette, PaletteEvent};

use aurora_ui as ui;
use gpui_kit::{actions, App, KeyBinding, SharedString};

actions!(aurora_window, [CommandCenter, NewChat, NewPanelTab, Dismiss]);

/// Once, at start. Escape is bound last-resort: a text field that has
/// something to do with it (a picker open, a search to clear) takes it first.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-k", CommandCenter, None),
        KeyBinding::new("ctrl-n", NewChat, None),
        KeyBinding::new("ctrl-t", NewPanelTab, None),
        KeyBinding::new("escape", Dismiss, None),
    ]);
}

/// What choosing a command does.
#[derive(Clone, Debug, PartialEq)]
pub enum Run {
    NewChat,
    OpenFolder,
    Home,
    Images,
    Library,
    Providers,
    Plugins,
    Settings,
    /// Settings with what was typed already searched.
    SearchSettings,
    Panel(aurora_panels::Kind),
    TogglePanel,
    ToggleChats,
    TogglePlan,
    /// The open chat in the small window that stays on top.
    Mini,
    Project(String),
    Chat(String),
}

pub struct Entry {
    /// The heading it sits under.
    pub block: &'static str,
    pub title: SharedString,
    pub subtitle: SharedString,
    /// Extra words the search matches on.
    pub keywords: SharedString,
    pub icon: ui::Name,
    /// Listed whatever is typed, after everything else.
    pub always: bool,
    pub run: Run,
}

impl Entry {
    pub fn new(block: &'static str, title: impl Into<SharedString>, run: Run) -> Self {
        Self {
            block,
            title: title.into(),
            subtitle: SharedString::default(),
            keywords: SharedString::default(),
            icon: ui::Name::ChevronRight,
            always: false,
            run,
        }
    }

    pub fn icon(mut self, icon: ui::Name) -> Self {
        self.icon = icon;
        self
    }

    pub fn subtitle(mut self, words: impl Into<SharedString>) -> Self {
        self.subtitle = words.into();
        self
    }

    pub fn keywords(mut self, words: impl Into<SharedString>) -> Self {
        self.keywords = words.into();
        self
    }
}
