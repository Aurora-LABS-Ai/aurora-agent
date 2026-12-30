//! The approval and the question in a small window: the same options, text
//! boxes and answers as over the message box, without the card around them.

use aurora_chat_model::Prompt;
use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui::{self as ui, ButtonKind, Disableable as _, Tone};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::words::{high_risk, preview};
use super::PromptDock;

impl PromptDock {
    /// An approval goes before a question, as over the message box.
    pub(super) fn compact_card(
        &mut self,
        approval: Option<String>,
        question: Option<String>,
        cx: &mut Context<Self>,
    ) -> Div {
        let card = match (approval, question) {
            (Some(id), _) => self.compact_approval(&id, cx),
            (None, Some(id)) => self.compact_questions(&id, cx),
            (None, None) => None,
        };
        let t = theme::get(cx);
        div().w_full().font_family(t.ui_font.clone()).text_color(t.color.text).children(card)
    }

    fn compact_questions(&self, id: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let item = self.waiting.iter().find(|item| item.id() == id)?;
        let Prompt::Questions { questions, .. } = &item.prompt else { return None };
        let (sent, error, count) = (item.sent, item.error.clone(), questions.len());
        let ready = !sent && self.answered(id, cx);
        let blocks: Vec<AnyElement> = questions
            .iter()
            .zip(&item.form.drafts)
            .enumerate()
            .map(|(at, (question, draft))| {
                let go = (at + 1 == count).then(|| {
                    let go_id = id.to_string();
                    let size = theme::get(cx).control.sm.height;
                    ui::send_button("questions-go", "Send the answer", ready, size, cx)
                        .debug_selector(|| "questions-go".into())
                        .when(ready, |disc| {
                            disc.on_click(cx.listener(move |dock, _, _, cx| dock.carry_on(&go_id, cx)))
                        })
                        .into_any_element()
                });
                self.question(id, at, question, draft, sent, count > 1, go, cx).into_any_element()
            })
            .collect();
        let t = theme::get(cx);
        let rows = div()
            .id("questions-body")
            .debug_selector(|| "questions-body".into())
            .flex()
            .flex_col()
            .gap(t.space.s4)
            .max_h(theme::PROMPT_BODY_MAX_HEIGHT)
            .overflow_y_scroll()
            .track_scroll(&item.form.scroll)
            .px(t.space.s3)
            .children(blocks);
        Some(
            div()
                .id("questions")
                .debug_selector(|| "questions".into())
                .track_focus(&self.question_focus)
                .pb(t.space.s3)
                .child(ui::with_scroll_bars("questions-bar", rows, &item.form.scroll))
                .children(error.map(|reason| {
                    div().px(t.space.s3).pt(t.space.s2).child(ui::inline_error(reason, cx))
                }))
                .into_any_element(),
        )
    }

    fn compact_approval(&self, id: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let item = self.waiting.iter().find(|item| item.id() == id)?;
        let Prompt::Approval { tool, input, .. } = &item.prompt else { return None };
        let name = self.transcript.as_ref().and_then(|view| view.read(cx).tool_name(id));
        let risky = high_risk(name.as_deref(), tool);
        let line = SharedString::from(preview(input));
        let named = crate::tool_title(name.as_deref().unwrap_or_default(), tool);
        let (sent, error) = (item.sent, item.error.clone());
        let reject_id = id.to_string();
        let reject = ui::button("approval-reject", "Reject", ButtonKind::Secondary, cx)
            .disabled(sent)
            .on_click(cx.listener(move |dock, _, _, cx| dock.reject(&reject_id, cx)));
        let approve_id = id.to_string();
        let approve = ui::button("approval-approve", "Approve", ButtonKind::Primary, cx)
            .disabled(sent)
            .on_click(cx.listener(move |dock, _, _, cx| dock.approve(&approve_id, cx)));
        let t = theme::get(cx);
        Some(
            div()
                .id("approval")
                .debug_selector(|| "approval".into())
                .track_focus(&self.approval_focus)
                .px(t.space.s3)
                .pb(t.space.s3)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space.s2)
                        .text_role(Role::Name, cx)
                        .font_weight(t.roles.get(Role::Section).weight)
                        .child(div().min_w_0().truncate().child(SharedString::from(format!("Allow {named}?"))))
                        .when(risky, |row| row.child(ui::badge("High risk", Tone::Warning, cx))),
                )
                .when(!line.is_empty(), |card| {
                    // Whole up to three lines: this is what is being allowed.
                    card.child(
                        div()
                            .id("approval-preview")
                            .debug_selector(|| "approval-preview".into())
                            .mt(t.space.s1)
                            .text_role(Role::Quiet, cx)
                            .font_family(t.code_font.clone())
                            .text_color(t.color.text_muted)
                            .line_clamp(3)
                            .text_ellipsis()
                            .child(line),
                    )
                })
                .children(error.map(|reason| ui::inline_error(reason, cx)))
                .child(
                    div()
                        .mt(t.space.s3)
                        .flex()
                        .justify_end()
                        .gap(t.space.s1h)
                        .child(div().debug_selector(|| "approval-reject".into()).child(reject))
                        .child(div().debug_selector(|| "approval-approve".into()).child(approve)),
                )
                .into_any_element(),
        )
    }
}
