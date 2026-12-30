//! Aurora Chat's deep research (`ModelSelector.tsx`, the head of the list). It
//! is chosen for a new chat and fixed once the chat exists: an open chat only
//! says which kind it is.

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::{
    div, AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _,
};
use serde_json::json;

use super::ModelPicker;

/// The saved choice for the next new chat.
pub(super) const SETTING: &str = "deepResearchNext";

impl ModelPicker {
    /// What the open chat was born as; `None` for a chat not written yet,
    /// which takes the switch.
    pub fn set_deep_here(&mut self, here: Option<bool>, cx: &mut Context<Self>) {
        if self.deep_here != here {
            self.deep_here = here;
            cx.notify();
        }
    }

    /// Whether the chat on screen is (or will be born) deep research.
    pub fn deep_research(&self) -> bool {
        self.chat_surface && self.deep_here.unwrap_or(self.deep_next)
    }

    pub(crate) fn set_deep_next(&mut self, on: bool, cx: &mut Context<Self>) {
        self.deep_next = on;
        let host = self.host.clone();
        cx.spawn(async move |this, cx| {
            let saved = host
                .call("save_app_settings_entries", json!({ "entries": [[SETTING, on]] }))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.problem = saved.err();
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The line in the head of the list: the switch on a new chat, the chat's
    /// own kind afterwards.
    pub(super) fn deep_line(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::get(cx);
        let (color, space) = (t.color, t.space);
        let (words, help) = match self.deep_here {
            Some(true) => (
                "Deep research chat",
                "Started in deep research. That cannot be changed: start a new chat for a quick answer.",
            ),
            Some(false) => (
                "Normal chat",
                "Deep research is chosen when a chat starts. Start a new chat to use it.",
            ),
            None => (
                "Deep research",
                "For this new chat: slower and thorough, reads widely and cites what it finds.",
            ),
        };
        let line = div()
            .id("deep-research")
            .debug_selector(|| "deep-research".to_string())
            .flex()
            .items_center()
            .gap(space.s2)
            .px(space.s1)
            .tooltip(ui::tooltip(help))
            .child(ui::icon(ui::Name::BookOpen).size(theme::icon::MD))
            .child(div().flex_1().min_w_0().truncate().text_role(Role::Name, cx).child(words));
        match self.deep_here {
            Some(_) => line.text_color(color.text_subtle).into_any_element(),
            None => {
                let picker = cx.entity();
                line.child(
                    div().debug_selector(|| "deep-research-switch".to_string()).child(
                        ui::switch("deep-research-switch", self.deep_next, "Deep research")
                            .on_change(move |on, _, cx| {
                                picker.update(cx, |this, cx| this.set_deep_next(on, cx));
                            }),
                    ),
                )
                .into_any_element()
            }
        }
    }
}
