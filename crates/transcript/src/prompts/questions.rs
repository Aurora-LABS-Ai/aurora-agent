//! The `ask_question` card: tick boxes for the options and, always under them,
//! a box for the person's own words.

use aurora_chat_model::{Prompt, Question};
use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui::{self as ui, Disableable as _, Name};
use gpui_kit::component::input::Escape;
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{Draft, PromptDock};

pub(super) fn placeholder(ticked: bool) -> &'static str {
    if ticked {
        "Add a note (optional)"
    } else {
        "Or type your own answer"
    }
}

impl PromptDock {
    pub(super) fn questions(&self, id: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let item = self.waiting.iter().find(|item| item.id() == id)?;
        let Prompt::Questions { title, questions, .. } = &item.prompt else { return None };
        let title = title.trim();
        let title: SharedString = if title.is_empty() { "Questions" } else { title }.to_string().into();
        let answered = item
            .form
            .drafts
            .iter()
            .filter(|draft| !draft.selected.is_empty() || !draft.text(cx).is_empty())
            .count();
        let count = SharedString::from(format!("{answered} of {}", questions.len()));
        let (sent, collapsed) = (item.sent, item.form.collapsed);
        let error = item.error.clone();

        let body = (!collapsed).then(|| {
            let t = theme::get(cx);
            let (space, line) = (t.space, t.color.border);
            let blocks: Vec<AnyElement> = questions
                .iter()
                .zip(&item.form.drafts)
                .enumerate()
                .map(|(at, (question, draft))| {
                    let block = self.question(id, at, question, draft, sent, true, None, cx);
                    div()
                        .py(space.s2h)
                        .when(at > 0, |d| d.border_t(theme::stroke::HAIRLINE).border_color(line))
                        .child(block)
                        .into_any_element()
                })
                .collect();
            let t = theme::get(cx);
            let rows = div()
                .id("questions-body")
                .debug_selector(|| "questions-body".into())
                .max_h(theme::PROMPT_BODY_MAX_HEIGHT)
                .overflow_y_scroll()
                .track_scroll(&item.form.scroll)
                .px(t.space.s3)
                .children(blocks);
            // The bar says there is more below the cut.
            div().relative().child(rows).child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right_0()
                    .w(theme::SCROLLBAR_WIDTH)
                    .child(Scrollbar::vertical(&item.form.scroll)),
            )
        });

        let t = theme::get(cx);
        let color = t.color;
        let small = t.control.sm;
        let skip_id = id.to_string();
        let skip = ui::icon_button("questions-skip", Name::Close, "Skip (Esc)", small, cx)
            .disabled(sent)
            .on_click(cx.listener(move |dock, _, _, cx| dock.skip(&skip_id, cx)));
        let go_id = id.to_string();
        let go = ui::icon_button("questions-go", Name::Check, "Continue (Ctrl+Enter)", small, cx)
            .disabled(sent)
            .text_color(color.accent)
            .on_click(cx.listener(move |dock, _, _, cx| dock.carry_on(&go_id, cx)));
        let fold_id = id.to_string();
        let chevron = ui::icon(Name::ChevronDown);
        let fold = ui::icon_button_of(
            "questions-fold",
            if collapsed {
                chevron.rotate(radians(std::f32::consts::PI))
            } else {
                chevron
            },
            if collapsed { "Expand" } else { "Collapse" },
            small,
            cx,
        )
        .on_click(cx.listener(move |dock, _, _, cx| dock.fold(&fold_id, cx)));

        let head = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(t.space.s2h)
            .px(t.space.s3)
            .py(t.space.s2)
            .when(!collapsed, |d| d.border_b(theme::stroke::HAIRLINE).border_color(color.border))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(t.space.s2)
                    .text_role(Role::Name, cx)
                    .font_weight(t.roles.get(Role::Section).weight)
                    .child(ui::icon(Name::Help).size(theme::icon::LG).text_color(color.text_muted))
                    .child(div().min_w_0().truncate().child(title)),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(t.space.s1)
                    .child(div().text_role(Role::Quiet, cx).text_color(color.text_subtle).child(count))
                    .child(div().debug_selector(|| "questions-skip".into()).child(skip))
                    .child(div().debug_selector(|| "questions-go".into()).child(go))
                    .child(div().w(theme::stroke::HAIRLINE).h(t.space.s4).bg(color.border))
                    .child(div().debug_selector(|| "questions-fold".into()).child(fold)),
            );

        let card = div()
            .rounded(t.radius.lg)
            .border(theme::stroke::HAIRLINE)
            .border_color(color.outline_strong)
            // The same raised step as the message box it sits on.
            .bg(color.composer)
            .overflow_hidden()
            .child(head)
            .children(body)
            .children(error.map(|reason| div().px(t.space.s3).pb(t.space.s2).child(ui::inline_error(reason, cx))));

        let key_id = id.to_string();
        let escape_id = id.to_string();
        Some(
            div()
                .id("questions")
                .debug_selector(|| "questions".into())
                .track_focus(&self.question_focus)
                // In a text box Escape is the box's own action first.
                .capture_action(cx.listener(move |dock, _: &Escape, _, cx| {
                    dock.skip(&escape_id, cx);
                    cx.stop_propagation();
                }))
                .on_key_down(cx.listener(move |dock, event: &KeyDownEvent, _, cx| {
                    let modifiers = event.keystroke.modifiers;
                    match event.keystroke.key.as_str() {
                        "escape" => dock.skip(&key_id, cx),
                        "enter" if modifiers.control || modifiers.platform => {
                            dock.carry_on(&key_id, cx)
                        }
                        _ => return,
                    }
                    cx.stop_propagation();
                }))
                .w_full()
                .max_w(theme::PROMPT_MAX_WIDTH)
                .px(t.space.s6)
                .pb(t.space.s2)
                .child(card)
                .into_any_element(),
        )
    }

    /// One question with its options and text box. `go` goes at the right end of
    /// the text box, inside it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn question(
        &self,
        id: &str,
        at: usize,
        question: &Question,
        draft: &Draft,
        sent: bool,
        numbered: bool,
        go: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> Div {
        let options: Vec<AnyElement> = question
            .options
            .iter()
            .enumerate()
            .map(|(number, option)| {
                let on = draft.selected.contains(&option.id);
                let (prompt, choice) = (id.to_string(), option.id.clone());
                let dock = cx.entity().downgrade();
                let row = ui::tick_box(
                    SharedString::from(format!("option:{at}:{number}")),
                    on,
                    option.label.clone(),
                )
                .row()
                .disabled(sent)
                .on_change(move |_, window, cx| {
                    dock.update(cx, |dock, cx| dock.pick(&prompt, at, &choice, window, cx))
                        .ok();
                });
                div()
                    .debug_selector(move || format!("option-{at}-{number}"))
                    .child(row)
                    .into_any_element()
            })
            .collect();

        let t = theme::get(cx);
        let color = t.color;
        div()
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(t.space.s1h)
                    .mb(t.space.s1h)
                    .text_role(Role::Name, cx)
                    .font_weight(t.roles.get(Role::Section).weight)
                    .line_height(relative(theme::LINE_TABLE))
                    .when(numbered, |head| {
                        head.child(
                            div()
                                .flex_none()
                                .text_color(color.text_subtle)
                                .child(SharedString::from(format!("{}.", at + 1))),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_wrap()
                            .items_baseline()
                            .gap_x(t.space.s2)
                            .child(
                                div()
                                    .min_w_0()
                                    .child(SharedString::from(question.prompt.clone())),
                            )
                            .when(question.allow_multiple, |d| {
                                d.child(
                                    div()
                                        .flex_none()
                                        .text_role(Role::Quiet, cx)
                                        .text_color(color.text_subtle)
                                        .child("Choose any"),
                                )
                            }),
                    ),
            )
            // The rows reach past the text edge so their hover fill has room.
            .child(div().flex().flex_col().mx(-t.space.s2).children(options))
            .children(draft.words.as_ref().map(|words| {
                // In line with the options' words: the box and its gap.
                div()
                    .debug_selector(move || format!("answer-{at}"))
                    .mt(t.space.s1h)
                    .when(!self.compact, |line| line.pl(theme::icon::LG + t.space.s2h))
                    .child(match go {
                        Some(go) => ui::send_box(words, sent, go, cx).into_any_element(),
                        None => ui::text_area(words).full().disabled(sent).into_any_element(),
                    })
            }))
    }
}
