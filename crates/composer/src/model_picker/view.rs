//! Drawing the picker: the header band, the list, the strip of logos, the
//! reasoning list beside them, and the button.

use aurora_models::picker::PickerModel;
use aurora_models::{names, reasoning};
use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::component::input::{Escape, MoveDown, MoveLeft, MoveRight, MoveUp};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    canvas, deferred, div, relative, AnyElement, App, Context, Div, InteractiveElement as _,
    IntoElement, MouseButton, ParentElement as _, Render, Stateful,
    StatefulInteractiveElement as _, Styled as _, Window,
};

use super::listing::{Door, Line, Listing, View};
use super::ModelPicker;

/// How much of a model's name the button in the message box's row shows.
const BUTTON_NAME: usize = 36;

fn avatar(id: &str, name: &str, size: ui::brand::AvatarSize, cx: &Context<ModelPicker>) -> Div {
    ui::brand::avatar(ui::brand::Who { id, name, nickname: "", base_url: "" }, size, cx)
}

/// A row of the list: one highlight for the pointer and the arrows.
fn row(index: usize, selected: bool, cx: &mut Context<ModelPicker>) -> Stateful<Div> {
    let t = theme::get(cx);
    let (color, space, radius) = (t.color, t.space, t.radius);
    div()
        .id(("model-row", index))
        .debug_selector(move || format!("model-row-{index}"))
        .flex()
        .items_center()
        .gap(space.s2)
        .px(space.s2)
        .py(space.s1h)
        .rounded(radius.sm)
        .cursor_pointer()
        .bg(if selected { color.hover } else { color.transparent })
        // Movement, not entry: scrolling under a resting pointer must not take
        // the highlight from the arrows.
        .on_mouse_move(cx.listener(move |this, _, _, cx| this.point(index, cx)))
        .on_click(cx.listener(move |this, _, window, cx| this.activate(index, window, cx)))
}

impl ModelPicker {
    fn head(&self, listing: &Listing, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        let (color, space) = (t.color, t.space);
        let width = theme::RAIL_MAX_WIDTH - space.s2 - space.s2 - space.s1;
        let has_pictures = self.chat_surface
            && self.models.read(|s| s.picker_models(true).iter().any(|r| r.image));
        let picker = cx.entity();
        let tabs = |id, label, options: [(&'static str, &'static str); 2], chosen: &'static str| {
            ui::segmented(id, label, options, chosen)
        };
        div()
            .flex()
            .flex_col()
            .gap(space.s2)
            .p(space.s2)
            .border_b(theme::stroke::HAIRLINE)
            .border_color(color.border)
            .when(!self.chat_surface, |this| {
                let picker = picker.clone();
                let chosen = if self.plan { "plan" } else { "agent" };
                let mode = tabs("model-mode", "Agent execution mode", [("agent", "Agent"), ("plan", "Plan")], chosen)
                    .disabled(self.running)
                    .on_change(move |mode, _, cx| {
                        picker.update(cx, |this, cx| this.set_plan(mode.as_ref() == "plan", cx));
                    });
                this.child(div().debug_selector(|| "model-mode".to_string()).child(mode))
            })
            .when(self.chat_surface, |this| this.child(self.deep_line(cx)))
            .child(ui::search(&self.search).width(width))
            .when(has_pictures, |this| {
                let picker = picker.clone();
                let chosen = if self.pictures { "image" } else { "text" };
                let kind = tabs("model-kind", "Kind of model", [("text", "Text"), ("image", "Image")], chosen)
                    .on_change(move |kind, window, cx| {
                        picker.update(cx, |this, cx| {
                            this.pictures = kind.as_ref() == "image";
                            this.show(View::Frequent, window, cx);
                        });
                    });
                this.child(div().debug_selector(|| "model-kind".to_string()).child(kind))
            })
            .when(listing.total == 0, |this| {
                this.child(
                    div().text_role(Role::Help, cx).text_color(color.text_subtle).child("No models configured."),
                )
            })
    }

    fn model_row(
        &self,
        index: usize,
        model: &PickerModel,
        show_provider: bool,
        detail: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let chosen = model.selection() == self.selection();
        let (choices, fast) = self.settings_of(model);
        let has_settings = !choices.is_empty() || fast.is_some();
        let run = self.as_run(model, false).0;
        let effort = reasoning::summary(run.reasoning.as_ref(), run.max_output_tokens);
        let provider_mark = avatar(&model.provider_id, &model.provider_name, ui::brand::AvatarSize::Inline, cx);
        let t = theme::get(cx);
        let (color, space) = (t.color, t.space);
        let mark = |name| ui::icon(name).size(theme::icon::SM).text_color(color.text_subtle);

        let words = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(div().min_w_0().truncate().text_role(Role::Name, cx).child(model.label.clone()))
            .when(show_provider, |this| {
                this.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(space.s1)
                        .min_w_0()
                        .text_role(Role::Quiet, cx)
                        .text_color(color.text_subtle)
                        .child(provider_mark)
                        .child(div().min_w_0().truncate().child(model.provider_name.clone())),
                )
            })
            .when(detail, |this| {
                this.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(space.s1)
                        .text_role(Role::Quiet, cx)
                        .text_color(color.text_subtle)
                        .child(mark(ui::Name::Type))
                        .when(model.vision, |this| this.child(mark(ui::Name::Eye)))
                        .child(div().truncate().child(facts(model))),
                )
            });

        row(index, index == self.selected, cx)
            .child(words)
            .when(model.image, |this| this.child(mark(ui::Name::Image)))
            .when(model.can_edit, |this| this.child(mark(ui::Name::Pencil)))
            .when(model.vision && !detail && !model.image, |this| this.child(mark(ui::Name::Eye)))
            .when(fast == Some(true), |this| this.child(mark(ui::Name::Bolt)))
            .child(
                div()
                    .id(("model-more", index))
                    .debug_selector(move || format!("model-more-{index}"))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(space.s1)
                    .text_role(Role::Quiet, cx)
                    .text_color(color.text_muted)
                    .children(effort.map(|word| level_word(word, cx)))
                    .when(has_settings, |this| {
                        this.child(mark(ui::Name::ChevronRight)).on_click(cx.listener(
                            move |this, _, _, cx| {
                                cx.stop_propagation();
                                if this.fly.take().is_none_or(|fly| fly.row != index) {
                                    this.selected = index;
                                    this.open_fly(index, cx);
                                }
                                cx.notify();
                            },
                        ))
                    }),
            )
            .child(
                div()
                    .flex_none()
                    .w(theme::icon::LG)
                    .when(chosen, |this| this.child(ui::icon(ui::Name::Check).size(theme::icon::LG))),
            )
            .into_any_element()
    }

    fn name_line(&self, door: &Door, cx: &mut Context<Self>) -> (Div, Div) {
        let mark = avatar(&door.id, &door.name, ui::brand::AvatarSize::Small, cx);
        let t = theme::get(cx);
        let count = div()
            .flex_none()
            .text_role(Role::Quiet, cx)
            .text_color(t.color.text_subtle)
            .child(door.count.to_string());
        (div().flex().items_center().gap(t.space.s2).child(mark), count)
    }

    fn line(&self, index: &mut usize, line: &Line, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::get(cx);
        let (color, space) = (t.color, t.space);
        let title = |name: &str, cx: &App| {
            div().flex_1().min_w_0().truncate().text_role(Role::Name, cx).child(name.to_string())
        };
        let at = *index;
        if line.is_row() {
            *index += 1;
        }
        match line {
            Line::Model { row, show_provider, detail } => {
                self.model_row(at, row, *show_provider, *detail, cx)
            }
            Line::Provider(door) => {
                let (lead, count) = self.name_line(door, cx);
                row(at, at == self.selected, cx)
                    .child(lead)
                    .child(title(&door.name, cx))
                    .child(count)
                    .child(ui::icon(ui::Name::ChevronRight).size(theme::icon::SM))
                    .into_any_element()
            }
            Line::Heading(door) => {
                let (lead, count) = self.name_line(door, cx);
                lead.px(space.s2).pt(space.s2).pb(space.s1).child(title(&door.name, cx)).child(count).into_any_element()
            }
            Line::PageHead(door) => {
                let back = ui::icon_button("model-back", ui::Name::ArrowLeft, "Back", t.control.sm, cx)
                    .on_click(cx.listener(|this, _, window, cx| this.leave_provider(window, cx)));
                let (lead, _) = self.name_line(door, cx);
                let count = if door.count == 1 { "1 model".to_string() } else { format!("{} models", door.count) };
                div()
                    .flex()
                    .items_center()
                    .gap(space.s2)
                    .px(space.s1)
                    .pb(space.s1)
                    .child(div().debug_selector(|| "model-back".to_string()).child(back))
                    .child(lead)
                    .child(title(&door.name, cx))
                    .child(div().text_role(Role::Quiet, cx).text_color(color.text_subtle).child(count))
                    .into_any_element()
            }
        }
    }

    fn foot(&self, listing: &Listing, searching: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        let (color, space, radius, size) = (t.color, t.space, t.radius, t.control.md);
        let cell = |id: String, lit: bool| {
            let name = id.clone();
            div()
                .id(gpui_kit::SharedString::from(id))
                .debug_selector(move || name)
                .flex()
                .items_center()
                .justify_center()
                .size(size.height)
                .rounded(radius.sm)
                .cursor_pointer()
                .bg(if lit { color.selected } else { color.transparent })
                .hover(move |s| s.bg(color.hover))
        };
        let shown = |view: &View| !searching && listing.view == *view;
        let mut strip = div()
            .flex()
            .items_center()
            .gap(space.s1)
            .p(space.s1h)
            .border_t(theme::stroke::HAIRLINE)
            .border_color(color.border)
            .child(
                cell("model-foot-star".into(), shown(&View::Frequent))
                    .child(ui::icon(ui::Name::Star).size(theme::icon::LG))
                    .on_click(cx.listener(|this, _, window, cx| this.show(View::Frequent, window, cx))),
            )
            .child(
                cell("model-foot-all".into(), shown(&View::All))
                    .child(ui::icon(ui::Name::Layers).size(theme::icon::LG))
                    .on_click(cx.listener(|this, _, window, cx| this.show(View::All, window, cx))),
            )
            .child(div().w(theme::stroke::HAIRLINE).h(theme::icon::LG).bg(color.border));
        for door in &listing.foot {
            let lit = !searching && matches!(&listing.view, View::Provider { id, .. } if *id == door.id);
            let id = door.id.clone();
            let mark = avatar(&door.id, &door.name, ui::brand::AvatarSize::Inline, cx);
            strip = strip.child(
                cell(format!("model-foot-{}", door.id), lit)
                    .child(mark)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_provider(id.clone(), window, cx)
                    })),
            );
        }
        strip.child(div().flex_1()).child(
            div().pr(space.s1).text_role(Role::Quiet, cx).text_color(color.text_subtle).child(listing.total.to_string()),
        )
    }

    /// The reasoning list, and the Fast switch under it.
    fn fly(&self, listing: &Listing, cx: &mut Context<Self>) -> Option<AnyElement> {
        let fly = self.fly.as_ref()?;
        let mut rows = 0;
        let (child, model) = listing.lines.iter().enumerate().find_map(|(child, line)| {
            if !line.is_row() {
                return None;
            }
            rows += 1;
            match line {
                Line::Model { row, .. } if rows - 1 == fly.row && row.selection() == fly.model => {
                    Some((child, row.clone()))
                }
                _ => None,
            }
        })?;
        let (choices, fast) = self.settings_of(&model);
        let t = theme::get(cx);
        let (color, space, radius) = (t.color, t.space, t.radius);
        let shadow = t.shadow.menu.clone();
        // Level with its row's foot and growing upward: the menu opens above a
        // box that sits low, so there is room above and little below.
        let frame = self.frame.get();
        let from_bottom = self.scroll.bounds_for_item(child).map_or(space.s4 - space.s4, |row| {
            frame.bottom() - (row.bottom() + self.scroll.offset().y)
        });
        let index = fly.index;
        let line = |at: usize, cx: &mut Context<Self>| {
            div()
                .id(("model-fly", at))
                .debug_selector(move || format!("model-fly-{at}"))
                .flex()
                .items_center()
                .justify_between()
                .gap(space.s2)
                .px(space.s2)
                .py(space.s1h)
                .rounded(radius.sm)
                .cursor_pointer()
                .text_role(Role::Name, cx)
                .bg(if at == index { color.hover } else { color.transparent })
                .on_mouse_move(cx.listener(move |this, _, _, cx| {
                    this.rest = None;
                    if let Some(fly) = &mut this.fly {
                        fly.index = at;
                    }
                    cx.notify();
                }))
        };
        let mut panel = div()
            .id("model-fly-panel")
            .debug_selector(|| "model-fly-panel".to_string())
            .occlude()
            .w(theme::MENU_WIDTH)
            .flex()
            .flex_col()
            .p(space.s1)
            .rounded(radius.md)
            .border(theme::stroke::HAIRLINE)
            .border_color(color.outline_strong)
            .bg(color.popover)
            .shadow(shadow)
            .child({
                let frame = self.fly_frame.clone();
                canvas(move |bounds, _, _| frame.set(bounds), |_, (), _, _| {})
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
            })
            .child(
                div().px(space.s2).py(space.s1).text_role(Role::Label, cx).text_color(color.text_subtle).child("Reasoning"),
            );
        for (at, choice) in choices.iter().enumerate() {
            panel = panel.child(
                line(at, cx)
                    .child(level_word(choice.label.clone(), cx))
                    .when(choice.current, |this| this.child(ui::icon(ui::Name::Check).size(theme::icon::LG)))
                    .on_click(cx.listener(move |this, _, _, cx| this.choose(at, cx))),
            );
        }
        if let (Some(on), Some(row_id)) = (fast, model.row_id.clone()) {
            let picker = cx.entity();
            panel = panel.child(line(choices.len(), cx).child("Fast").child(
                ui::switch("model-fast", on, "Fast").on_change(move |on, _, cx| {
                    let row_id = row_id.clone();
                    picker.update(cx, |this, cx| this.set_fast(row_id, on, cx));
                }),
            ));
        }
        let weak = cx.weak_entity();
        Some(
            ui::floating("model-fly", move |_, cx| {
                let _ = weak.update(cx, |this, cx| {
                    if this.fly.take().is_some() {
                        cx.notify();
                    }
                });
            })
            .inside("model-picker")
            .absolute()
            .bottom(from_bottom)
            .right(theme::RAIL_MAX_WIDTH + space.s1)
            .child(panel)
            .into_any_element(),
        )
    }

    fn menu(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let listing = self.listing(cx);
        let searching = !self.search.read(cx).value().trim().is_empty();
        let fly = self.fly(&listing, cx);
        let t = theme::get(cx);
        let (color, space, radius) = (t.color, t.space, t.radius);
        let shadow = t.shadow.menu.clone();

        let mut list = div()
            .id("model-list")
            .debug_selector(|| "model-list".to_string())
            .flex()
            .flex_col()
            .max_h(theme::BLOCK_MAX_HEIGHT)
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .on_scroll(cx.listener(|this, _, _, cx| {
                // The reasoning list would point at the wrong row.
                if this.fly.take().is_some() {
                    cx.notify();
                }
            }))
            .p(space.s1);
        let mut index = 0;
        for line in &listing.lines {
            list = list.child(self.line(&mut index, line, cx));
        }

        let frame = self.frame.clone();
        let body = div()
            .id("model-panel")
            .debug_selector(|| "model-panel".to_string())
            .occlude()
            .w(theme::RAIL_MAX_WIDTH)
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(radius.md)
            .border(theme::stroke::HAIRLINE)
            .border_color(color.outline_strong)
            .bg(color.popover)
            .child(self.head(&listing, cx))
            .child(list)
            .when(listing.lines.is_empty() && searching, |this| {
                this.child(
                    div().px(space.s3).py(space.s2).text_role(Role::Help, cx).text_color(color.text_subtle).child("No models match."),
                )
            })
            .child(self.foot(&listing, searching, cx));

        let weak = cx.weak_entity();
        ui::floating("model-picker", move |window, cx| {
            let _ = weak.update(cx, |this, cx| this.dismiss(window, cx));
        })
        .child(
            div()
                .relative()
                .text_color(color.text)
                .rounded(radius.md)
                .shadow(shadow)
                .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                    cx.stop_propagation();
                    this.step(false, cx);
                }))
                .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                    cx.stop_propagation();
                    this.step(true, cx);
                }))
                .capture_action(cx.listener(|this, _: &MoveRight, window, cx| {
                    if this.right(window, cx) {
                        cx.stop_propagation();
                    }
                }))
                .capture_action(cx.listener(|this, _: &MoveLeft, window, cx| {
                    if this.left(window, cx) {
                        cx.stop_propagation();
                    }
                }))
                .capture_action(cx.listener(|this, _: &Escape, _, cx| {
                    cx.stop_propagation();
                    this.escape(cx);
                }))
                .child(body)
                .child(
                    canvas(move |bounds, _, _| frame.set(bounds), |_, (), _, _| {})
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                )
                .children(fly),
        )
    }
}

/// "1M in · 128K out · $4 / $20 per 1M", only what the row holds.
fn facts(row: &PickerModel) -> String {
    let mut parts = Vec::new();
    if let Some(tokens) = row.context_window.filter(|t| *t > 0) {
        parts.push(format!("{} in", names::token_size(tokens)));
    }
    if let Some(tokens) = row.max_output_tokens.filter(|t| *t > 0) {
        parts.push(format!("{} out", names::token_size(tokens)));
    }
    let price = names::price_line(row.price_in_per_mtok, row.price_out_per_mtok, row.price_currency.as_deref());
    if !price.is_empty() {
        parts.push(price);
    }
    parts.join(" · ")
}

/// A reasoning word, coloured and bold by its level wherever it appears.
/// "Off" and a budget size stay as the text around them.
fn level_word(word: String, cx: &App) -> Div {
    let t = theme::get(cx);
    let step = reasoning::effort_step(&word);
    div()
        .when_some(step, |this, step| {
            this.text_color(t.color.effort[usize::from(step)])
                .font_weight(t.roles.get(Role::Section).weight)
        })
        .child(word)
}

impl Render for ModelPicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let current = self.selection();
        let (name, effort, fast) = self.models.read(|s| {
            let row = s.picker_models(self.chat_surface).into_iter().find(|r| r.selection() == current);
            row.map_or(("Select model".to_string(), None, false), |row| {
                let (row, fast) = self.as_run(&row, s.fast_on(&row));
                let effort = reasoning::summary(row.reasoning.as_ref(), row.max_output_tokens);
                (row.label, effort, fast)
            })
        });
        let effort = effort.map(|word| level_word(word, cx));
        // The button stays in its row whatever the model is called.
        let whole = name.clone();
        let name = match name.char_indices().nth(BUTTON_NAME) {
            Some((end, _)) => format!("{}…", &name[..end]),
            None => name,
        };
        let book = self.deep_research() || (self.plan && !self.chat_surface);
        let glyph = if book { ui::Name::BookOpen } else { ui::Name::Facet };
        let button = ui::button("model-button", name, ui::ButtonKind::Ghost, cx)
            .when(whole.chars().count() > BUTTON_NAME, |this| this.tooltip(whole))
            .icon(ui::icon(glyph))
            .children(effort)
            .when(fast, |this| this.child(ui::icon(ui::Name::Bolt).size(theme::icon::SM)))
            .child(ui::icon(ui::Name::ChevronDown).size(theme::icon::SM))
            .on_click(cx.listener(|this, _, window, cx| {
                if this.open {
                    this.close(cx);
                } else {
                    this.open(window, cx);
                }
            }));
        let menu = self.open.then(|| self.menu(cx));
        let t = theme::get(cx);
        let (color, space) = (t.color, t.space);
        div()
            .relative()
            .flex()
            .flex_col()
            .items_end()
            // A press here must not send the caret back to the message.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when_some(menu, |this, menu| {
                // Over the button, not beside it: the button must not move.
                this.child(deferred(
                    div().absolute().bottom(relative(1.)).right_0().pb(space.s2).child(menu),
                ))
            })
            .child({
                let frame = self.button_frame.clone();
                ui::floating_part(
                    "model-picker",
                    div()
                        .on_children_prepainted(move |bounds, _, _| {
                            if let Some(at) = bounds.first() {
                                frame.set(*at);
                            }
                        })
                        .child(div().debug_selector(|| "model-button".to_string()).child(button)),
                )
            })
            .when_some(self.problem.clone(), |this, problem| {
                this.child(div().text_role(Role::Help, cx).text_color(color.warning).child(problem))
            })
    }
}
