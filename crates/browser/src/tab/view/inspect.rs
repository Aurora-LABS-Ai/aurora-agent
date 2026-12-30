//! "Inspect element": the toolbar's button and everything that turns it off.
use super::BrowserTab;
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::component::{Disableable as _, Selectable as _};
use gpui_kit::*;

impl BrowserTab {
    pub fn inspecting(&self) -> bool {
        self.inspecting
    }

    pub(super) fn set_inspecting(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.inspecting == on {
            return;
        }
        self.inspecting = on;
        let t = theme::get(cx);
        let (accent, on_accent) = (t.color.accent, t.color.on_accent);
        self.web.inspect(on, accent, on_accent, cx);
        cx.notify();
    }

    /// For the window: a tab nobody sees must not be left picking, with no
    /// button on screen to say so.
    pub fn stop_inspecting(&mut self, cx: &mut Context<Self>) {
        self.set_inspecting(false, cx);
    }

    pub(super) fn inspect_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let size = theme::get(cx).control.md;
        let words = if self.inspecting { "Stop inspecting" } else { "Inspect element" };
        div().debug_selector(|| "inspect".into()).child(
            ui::icon_button("inspect", ui::Name::Inspect, words, size, cx)
                .selected(self.inspecting)
                .disabled(self.at_start())
                .on_click(cx.listener(|tab, _, _, cx| tab.set_inspecting(!tab.inspecting, cx))),
        )
    }
}
