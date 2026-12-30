//! What the window keeps across its tabs, one tab for each page: the chats'
//! own pages and the ones the person opened.
use super::address::History;
use super::BrowserTab;
use gpui_kit::{App, Entity};
use std::collections::HashMap;

/// One list of recent addresses for every tab. Each kept its own, and
/// whichever saved last dropped what the others had opened.
pub fn share_history<'a>(
    addresses: &[String],
    from: &Entity<BrowserTab>,
    tabs: impl IntoIterator<Item = &'a Entity<BrowserTab>>,
    cx: &mut App,
) {
    for tab in tabs.into_iter().filter(|tab| *tab != from) {
        tab.update(cx, |tab, _| tab.history = History(addresses.to_vec()));
    }
}

/// Inspect goes off with a tab out of sight: no page is left picking with no
/// button on screen to show it. `seen` is the page on screen.
pub fn stop_unseen<'a>(
    seen: Option<&str>,
    tabs: impl IntoIterator<Item = (&'a String, &'a Entity<BrowserTab>)>,
    cx: &mut App,
) {
    for (page, tab) in tabs {
        if Some(page.as_str()) != seen && tab.read(cx).inspecting() {
            tab.update(cx, |tab, cx| tab.stop_inspecting(cx));
        }
    }
}

/// What the agent asked of the person, for pages nobody has looked at yet.
#[derive(Default)]
pub struct Handoffs(HashMap<String, String>);

impl Handoffs {
    /// Band it on the page's tab, or keep it until there is one.
    pub fn hand(&mut self, page: &str, words: String, tab: Option<&Entity<BrowserTab>>, cx: &mut App) {
        match tab {
            Some(tab) => tab.update(cx, |tab, cx| tab.hand_over(words, cx)),
            None => {
                self.0.insert(page.to_owned(), words);
            }
        }
    }

    /// The page's tab has just been made.
    pub fn deliver(&mut self, page: &str, tab: &Entity<BrowserTab>, cx: &mut App) {
        if let Some(words) = self.0.remove(page) {
            tab.update(cx, |tab, cx| tab.hand_over(words, cx));
        }
    }

    pub fn forget(&mut self, page: &str) {
        self.0.remove(page);
    }
}
