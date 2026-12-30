//! The approval bar: what wants to run, and yes or no.

use aurora_chat_model::Prompt;
use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui::{self as ui, ButtonKind, Disableable as _, Name, Tone};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::words::{high_risk, preview};
use super::{PromptAnswer, PromptDock};

/// A button that a test can find.
fn marked(name: &'static str, button: impl IntoElement) -> Div {
    div().debug_selector(move || name.to_string()).child(button)
}

impl PromptDock {
    pub(super) fn approval(&self, id: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let waiting = self.waiting.iter().find(|item| item.id() == id);
        let leaving = waiting.is_none();
        let item = waiting.or_else(|| self.leaving.as_ref().filter(|item| item.id() == id))?;
        let Prompt::Approval { tool, input, .. } = &item.prompt else { return None };
        let name = self
            .transcript
            .as_ref()
            .and_then(|transcript| transcript.read(cx).tool_name(id));
        let risky = high_risk(name.as_deref(), tool);
        let line = SharedString::from(preview(input));
        let sent = item.sent;
        let error = item.error.clone();
        let tool: SharedString = tool.clone().into();

        let t = theme::get(cx);
        let color = t.color;
        // Today's bar shows the raw name (`delete_path`); this says it as the rows do.
        let named = crate::tool_title(name.as_deref().unwrap_or_default(), &tool);
        let title = div().child(SharedString::from(format!("Allow {named}?")));
        let reject_id = id.to_string();
        let reject = ui::button("approval-reject", "Reject", ButtonKind::Secondary, cx)
            .disabled(sent)
            .on_click(cx.listener(move |dock, _, _, cx| dock.reject(&reject_id, cx)));
        let always = name.filter(|_| self.always).map(|tool_name| {
            let id = id.to_string();
            let button = ui::button("approval-always", "Always", ButtonKind::Secondary, cx)
                .disabled(sent)
                .on_click(cx.listener(move |dock, _, _, cx| {
                    let answer = PromptAnswer::AlwaysApprove {
                        tool_use_id: id.clone(),
                        tool_name: tool_name.clone(),
                    };
                    let id = id.clone();
                    dock.answer(&id, answer, cx);
                }));
            marked("approval-always", button)
        });
        let approve_id = id.to_string();
        let approve = ui::button("approval-approve", "Approve", ButtonKind::Primary, cx)
            .disabled(sent)
            .on_click(cx.listener(move |dock, _, _, cx| dock.approve(&approve_id, cx)));

        let bar = div()
            .flex()
            .items_center()
            .gap(t.space.s3)
            .px(t.space.s3)
            .py(t.space.s2h)
            .rounded(t.radius.lg)
            .border(theme::stroke::HAIRLINE)
            .border_color(if risky { color.warning_line } else { color.outline_strong })
            .bg(color.composer)
            .shadow(t.shadow.card.clone())
            .child(
                ui::icon(if risky { Name::Alert } else { Name::Review })
                    .size(theme::icon::LG)
                    .text_color(if risky { color.warning } else { color.text_muted }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.space.s2)
                            .text_role(Role::Name, cx)
                            .font_weight(t.roles.get(Role::Section).weight)
                            .child(title)
                            .when(risky, |row| row.child(ui::badge("High risk", Tone::Warning, cx))),
                    )
                    .when(!line.is_empty(), |copy| {
                        copy.child(
                            div()
                                .id("approval-preview")
                                .debug_selector(|| "approval-preview".into())
                                .mt(t.space.half)
                                .w_full()
                                .text_role(Role::Quiet, cx)
                                .font_family(t.code_font.clone())
                                .text_color(color.text_muted)
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .text_ellipsis()
                                .tooltip(ui::tooltip(line.clone()))
                                .child(line),
                        )
                    })
                    .children(error.map(|reason| ui::inline_error(reason, cx))),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(t.space.s1h)
                    .child(marked("approval-reject", reject))
                    .children(always)
                    .child(marked("approval-approve", approve)),
            );

        let key_id = id.to_string();
        let focus = self.approval_focus.clone();
        Some(
            div()
                .id(if leaving { "approval-leaving" } else { "approval" })
                .debug_selector(move || {
                    if leaving { "approval-leaving" } else { "approval" }.into()
                })
                .when(!leaving, |this| this.track_focus(&self.approval_focus))
                .on_key_down(cx.listener(move |dock, event: &KeyDownEvent, window, cx| {
                    let plain = !event.keystroke.modifiers.modified();
                    match event.keystroke.key.as_str() {
                        "escape" => dock.reject(&key_id, cx),
                        // With the keyboard on a button, Enter is that button's.
                        "enter" if plain && focus.is_focused(window) => dock.approve(&key_id, cx),
                        _ => return,
                    }
                    cx.stop_propagation();
                }))
                .w_full()
                .max_w(theme::COLUMN_WIDTH)
                .pb(t.space.s2)
                .child(bar)
                .into_any_element(),
        )
    }
}
