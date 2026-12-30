//! Back, forward, reload, the address bar, the agent's sign and the tools button.
use super::{body, BrowserTab};
use aurora_theme::{self as theme, TextRole as _};
use aurora_ui as ui;
use gpui_kit::component::Disableable as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

impl BrowserTab {
    pub(super) fn toolbar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        let (size, color) = (t.control.md, t.color);
        let driving = self.driving_label();
        let button = |id: &'static str, name, words: &'static str, cx: &App| ui::icon_button(id, name, words, size, cx);
        let list = self.suggestions(cx);
        let suggestions = (!list.is_empty()).then(|| body::suggestions(list, self.suggest_at, cx).into_any_element());
        let t = theme::get(cx);
        div()
            .flex()
            .items_center()
            .gap(t.space.s1)
            .p(t.space.s2)
            .border_b(theme::stroke::HAIRLINE)
            // The seam under the toolbar lights while the agent drives.
            .border_color(if driving.is_some() { color.accent } else { color.border })
            .child(button("back", ui::Name::ChevronLeft, "Back", cx).disabled(!self.can_back).on_click(cx.listener(|tab, _, _, _| tab.web.back())))
            .child(button("forward", ui::Name::ChevronRight, "Forward", cx).disabled(!self.can_forward).on_click(cx.listener(|tab, _, _, _| tab.web.forward())))
            .child(if self.loading {
                button("stop", ui::Name::Close, "Stop loading", cx).on_click(cx.listener(|tab, _, _, _| tab.web.stop()))
            } else {
                button("reload", ui::Name::Retry, "Reload", cx).disabled(self.at_start()).on_click(cx.listener(|tab, _, _, cx| {
                    tab.failed = None;
                    tab.web.reload();
                    cx.notify();
                }))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .debug_selector(|| "address".into())
                    .capture_key_down(cx.listener(Self::address_key))
                    .child(ui::field(&self.address).full())
                    .children(suggestions),
            )
            .when_some(driving, |bar, words| {
                bar.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space.s2)
                        .px(t.space.s2)
                        .text_size(t.roles.get(theme::Role::Quiet).size)
                        .text_color(color.accent)
                        .child(div().size(t.space.s2).rounded(t.radius.pill).bg(color.accent))
                        .child(words),
                )
            })
            // An emulated size is otherwise invisible: the page just looks
            // narrow, and it survives into later turns.
            .when_some(self.sized, |bar, (width, height)| {
                bar.child(
                    div()
                        .id("frame-size")
                        .debug_selector(|| "frame-size".into())
                        .flex_shrink_0()
                        .px(t.space.s2)
                        .rounded(t.radius.pill)
                        .border(theme::stroke::HAIRLINE)
                        .border_color(color.border)
                        .text_role(theme::Role::Quiet, cx)
                        .text_color(color.text_muted)
                        .tooltip(ui::tooltip("Emulated screen size. Load a URL, or ask the agent to reset the viewport, to go back to the full panel."))
                        .child(format!("{width}×{height}")),
                )
            })
            .child(self.inspect_button(cx))
            .child(
                button("tools", ui::Name::Sliders, "Browser tools: device, zoom, find, screenshot", cx)
                    .on_click(cx.listener(|tab, _, window, cx| {
                        tab.tools_open = !tab.tools_open;
                        if !tab.tools_open {
                            tab.set_find(false, window, cx);
                        }
                        cx.notify();
                    })),
            )
    }
}
