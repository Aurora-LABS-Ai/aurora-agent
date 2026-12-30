//! Agent (today's `AgentSettings.tsx`): tabs General and Code index.

mod behavior;
mod bridge;
mod claude_code;
mod code_index;
mod folder_tree;
mod instructions;
mod phone;
mod sets;

use gpui_kit::*;

use crate::block::Block;
use crate::store::Store;

pub(crate) const TABS: &[(&str, &str)] = &[("general", "General"), ("code-index", "Code index")];

pub(crate) struct Agent {
    store: Entity<Store>,
    instructions: instructions::Editor,
    behavior: behavior::Behavior,
    phone: phone::Phone,
    bridge: bridge::Bridge,
    claude: claude_code::ClaudeCode,
    index: code_index::CodeIndex,
}

impl Agent {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let page = Self {
            instructions: instructions::Editor::new(&store, window, cx),
            behavior: behavior::Behavior::new(&store, window, cx),
            phone: phone::Phone::new(window, cx),
            bridge: bridge::Bridge::default(),
            claude: claude_code::ClaudeCode::default(),
            index: code_index::CodeIndex::new(window, cx),
            store,
        };
        cx.observe_in(&page.store, window, |this, store, window, cx| {
            this.instructions.sync(&store, window, cx);
            this.behavior.sync(&store, window, cx);
            cx.notify();
        })
        .detach();
        // What a read brings back is put into its fields here, where there is
        // a window.
        let own = cx.entity();
        cx.observe_in(&own, window, |this, _, window, cx| {
            this.phone.sync(window, cx);
            this.index.sync(window, cx);
        })
        .detach();
        page
    }

    /// The project whose index the Code index tab is about.
    pub fn set_workspace(&mut self, root: Option<String>, cx: &mut Context<Self>) {
        self.index.set_workspace(root, cx);
    }

    pub fn blocks(&mut self, cx: &mut Context<Self>) -> Vec<Block> {
        let store = self.store.clone();
        let mut blocks = Vec::new();
        if store.read(cx).loaded() {
            blocks.push(self.instructions.block(&store, cx));
            blocks.extend(self.behavior.blocks(&store, cx));
            blocks.push(self.phone.block(&store, cx));
            blocks.extend(self.behavior.delegation_blocks(&store, cx));
            let mut bridge = self.bridge.block(&store, cx);
            if store.read(cx).flag(&bridge::BRIDGE, false) {
                bridge = self.claude.add(bridge, cx);
            }
            blocks.push(bridge);
        }
        blocks.extend(self.index.blocks(&store, cx));
        blocks
    }
}
