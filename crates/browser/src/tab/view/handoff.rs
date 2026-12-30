//! The banner when the agent hands the page to the person: what they are
//! asked to do, over the page, until they dismiss it or the agent drives again.
use super::BrowserTab;
use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

impl BrowserTab {
    /// The agent asked for a step that is the person's (`browser_handoff`).
    pub fn hand_over(&mut self, reason: String, cx: &mut Context<Self>) {
        self.handoff = Some(reason);
        cx.notify();
    }

    pub fn handed_over(&self) -> Option<&str> {
        self.handoff.as_deref()
    }

    pub(super) fn handoff_banner(&self, cx: &mut Context<Self>) -> Option<Div> {
        let reason = self.handoff.clone()?;
        let done = ui::button("handoff-dismiss", "Dismiss", ui::ButtonKind::Secondary, cx)
            .on_click(cx.listener(|tab, _, _, cx| {
                tab.handoff = None;
                cx.notify();
            }));
        let t = theme::get(cx);
        Some(
            div()
                .debug_selector(|| "handoff".into())
                .flex()
                .items_center()
                .gap(t.space.s3)
                .px(t.space.s3)
                .py(t.space.s2)
                .border_b(theme::stroke::HAIRLINE)
                .border_color(t.color.border)
                .child(div().flex_shrink_0().size(t.space.s2).rounded(t.radius.pill).bg(t.color.accent))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().text_role(Role::Name, cx).child("Your turn on this page"))
                        .when(!reason.is_empty(), |words| {
                            words.child(div().text_role(Role::Help, cx).text_color(t.color.text_muted).child(reason))
                        }),
                )
                .child(div().debug_selector(|| "handoff-dismiss".into()).child(done)),
        )
    }
}
