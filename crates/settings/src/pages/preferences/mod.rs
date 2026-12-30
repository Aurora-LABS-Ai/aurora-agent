//! Preferences (today's `PreferencesSettings.tsx`): tabs General, Composer,
//! Chat, Notifications.

mod chat;
mod composer;
mod general;
mod notifications;
mod shortcut;
mod system;

use gpui_kit::*;

use crate::block::Block;
use crate::store::Store;

pub(crate) const TABS: &[(&str, &str)] = &[
    ("general", "General"),
    ("composer", "Composer"),
    ("chat", "Chat"),
    ("notifications", "Notifications"),
];

/// "Play" on a notification tone. The window makes the sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PlayTone {
    pub tone: &'static str,
    pub volume: u8,
}

impl EventEmitter<PlayTone> for Preferences {}

pub(crate) struct Preferences {
    store: Entity<Store>,
    general: general::General,
    composer: composer::Composer,
    chat: chat::Chat,
    notifications: notifications::Notifications,
}

impl Preferences {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let page = Self {
            general: general::General::new(cx),
            composer: composer::Composer::new(&store, window, cx),
            chat: chat::Chat::new(&store, window, cx),
            notifications: notifications::Notifications::new(&store, window, cx),
            store,
        };
        cx.observe_in(&page.store, window, |this, store, window, cx| {
            this.composer.sync(&store, window, cx);
            this.chat.sync(&store, window, cx);
            this.notifications.sync(&store, window, cx);
            cx.notify();
        })
        .detach();
        page
    }

    #[cfg(test)]
    pub(crate) fn focus_model_id(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.chat
            .model_id
            .state
            .update(cx, |state, cx| state.focus(window, cx));
    }

    pub fn blocks(&mut self, cx: &mut Context<Self>) -> Vec<Block> {
        let store = self.store.clone();
        let mut blocks = self.general.blocks(&store, cx);
        blocks.extend(self.composer.blocks(&store, cx));
        blocks.extend(self.chat.blocks(&store, cx));
        blocks.extend(self.notifications.blocks(&store, cx));
        blocks
    }
}
