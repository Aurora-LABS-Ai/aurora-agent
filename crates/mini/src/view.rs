//! What the small window draws.

use std::time::Duration;

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_transcript::LastReply;
use aurora_ui::{self as ui, Name};
use gpui_kit::component::input::Escape;
use gpui_kit::*;

use super::{Mini, MiniEvent, Stage};

/// How far the pointer moves before a press is a drag and no click.
const DRAG_FROM: f32 = 4.; // theme-exempt: a pointer rule

/// `over` as it looks on `under`, for Windows, which takes no opacity.
fn flat(over: Hsla, under: Hsla) -> Rgba {
    let (over, under) = (Rgba::from(over), Rgba::from(under));
    let mix = |a: f32, b: f32| a * over.a + b * (1. - over.a);
    Rgba { r: mix(over.r, under.r), g: mix(over.g, under.g), b: mix(over.b, under.b), a: 1. }
}

impl Mini {
    /// The window follows the pointer when this part is pulled.
    fn grip(&self, part: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        part.on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, event: &MouseDownEvent, _, _| {
                this.held = Some(event.position);
                this.carried = false;
            }),
        )
        .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, _| {
            let Some(from) = this.held.filter(|_| event.dragging()) else { return };
            let way = event.position - from;
            if f32::from(way.x).hypot(f32::from(way.y)) < DRAG_FROM {
                return;
            }
            this.held = None;
            this.carried = true;
            #[cfg(target_os = "windows")]
            if let Some(hand) = crate::place::Hand::of(window) {
                hand.carry();
            }
            #[cfg(not(target_os = "windows"))]
            window.start_window_move();
        }))
        .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| this.held = None))
    }

    /// The working dots, the dot that says it needs an answer, or nothing.
    fn mark(&self, cx: &App) -> Option<AnyElement> {
        let t = theme::get(cx);
        let mark = match self.stage {
            Stage::Working => ui::dots(
                "mini-matrix",
                t.color.accent,
                t.reduce_motion,
                t.space.s1 * 0.75,
                t.space.half,
                t.radius.pill,
            ),
            Stage::Asking => div()
                .debug_selector(|| "mini-needs-you".into())
                .size(t.space.s2)
                .rounded(t.radius.pill)
                .bg(t.color.warning)
                .into_any_element(),
            Stage::Rest => return None,
        };
        Some(div().flex_none().child(mark).into_any_element())
    }

    fn clock(&self, cx: &App) -> Option<Div> {
        let clock = self.now.clock.clone().filter(|_| self.stage == Stage::Working)?;
        let t = theme::get(cx);
        Some(
            div()
                .flex_none()
                .text_role(Role::Quiet, cx)
                .text_color(t.color.text_subtle)
                .child(clock),
        )
    }

    /// `named`: with a tooltip. On the one line there is no room to show one.
    fn buttons(&self, named: bool, cx: &mut Context<Self>) -> Div {
        let small = theme::get(cx).control.sm;
        let button = |id: &'static str, icon: Name, says: &'static str, cx: &App| {
            use gpui_kit::component::button::Button;
            let button: Button = ui::icon_button(id, icon, if named { says } else { "" }, small, cx);
            button.accessibility_label(says)
        };
        let expand = button("mini-expand", Name::Expand, "Open in the full window", cx)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(MiniEvent::Expand)));
        let close = button("mini-close", Name::Close, "Close", cx)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(MiniEvent::Close)));
        div()
            .flex()
            .flex_none()
            .child(div().debug_selector(|| "mini-expand".into()).child(expand))
            .child(div().debug_selector(|| "mini-close".into()).child(close))
    }

    fn doing(&self) -> SharedString {
        self.now.doing.clone().unwrap_or_else(|| "Starting\u{2026}".into())
    }

    /// All of it as one line; a click opens it.
    fn line(&self, cx: &mut Context<Self>) -> AnyElement {
        let words = match self.stage {
            Stage::Working => self.doing(),
            Stage::Asking => "Aurora has a question".into(),
            Stage::Rest => {
                let view = self.transcript.read(cx);
                match view.last_reply() {
                    LastReply::Words(id) => view.reply_line(&id).unwrap_or_else(|| self.now.title.clone()),
                    LastReply::Failed(error) => error,
                    LastReply::Nothing | LastReply::NoTurn => self.now.title.clone(),
                }
            }
        };
        let (mark, clock, buttons) = (self.mark(cx), self.clock(cx), self.buttons(false, cx));
        let t = theme::get(cx);
        let (space, color) = (t.space, t.color);
        let words = div()
            .id("mini-line")
            .debug_selector(|| "mini-line".into())
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .gap(space.s2)
            .pl(space.s3)
            .text_color(color.text_muted)
            .hover(move |s| s.text_color(color.text))
            .children(mark)
            .child(div().flex_1().min_w_0().truncate().text_role(Role::Name, cx).child(words))
            .children(clock)
            .on_click(cx.listener(|this, _, _, cx| {
                // Let go after a pull, it was moved and not clicked.
                if !std::mem::take(&mut this.carried) {
                    this.fold(false, cx);
                }
            }));
        div()
            .flex()
            .items_center()
            .h(t.control.md.height)
            .pr(space.s1)
            .child(self.grip(words, cx))
            .child(buttons)
            .into_any_element()
    }

    fn head(&self, cx: &mut Context<Self>) -> AnyElement {
        let (mark, clock, buttons) = (self.mark(cx), self.clock(cx), self.buttons(true, cx));
        let small = theme::get(cx).control.sm;
        let fold = ui::icon_button_of(
            "mini-fold",
            ui::icon(Name::ChevronDown).rotate(radians(std::f32::consts::PI)),
            "Fold to one line",
            small,
            cx,
        )
        .on_click(cx.listener(|this, _, _, cx| this.fold(true, cx)));
        let t = theme::get(cx);
        let title = div()
            .id("mini-title")
            .debug_selector(|| "mini-title".into())
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .gap(t.space.s2)
            .pl(t.space.s3)
            .children(mark)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_role(Role::Strong, cx)
                    .child(self.now.title.clone()),
            )
            .children(clock);
        div()
            .flex()
            .items_center()
            .h(t.control.md.height)
            .pr(t.space.s1)
            .child(self.grip(title, cx))
            .child(div().flex_none().debug_selector(|| "mini-fold".into()).child(fold))
            .child(buttons)
            .into_any_element()
    }

    /// What was asked from here, and what the turn is doing about it.
    fn working(&self, cx: &App) -> Div {
        let asked = self.transcript.read(cx).last_asked().filter(|words| !words.trim().is_empty());
        let t = theme::get(cx);
        div()
            .px(t.space.s3)
            .pt(t.space.half)
            .pb(t.space.s3)
            .flex()
            .flex_col()
            .gap(t.space.s2)
            .children(asked.map(|words| {
                div()
                    .debug_selector(|| "mini-asked".into())
                    .px(t.space.s2h)
                    .py(t.space.s1h)
                    .rounded(t.radius.md)
                    .bg(t.color.bubble_user)
                    .text_role(Role::Own, cx)
                    .child(div().line_clamp(2).text_ellipsis().child(words))
            }))
            .child(
                div()
                    .debug_selector(|| "mini-doing".into())
                    .truncate()
                    .text_role(Role::Name, cx)
                    .text_color(t.color.text_muted)
                    .child(self.doing()),
            )
    }

    /// The reply, coming into light from its first line down when it has just
    /// come.
    fn reply(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        let last = self.transcript.read(cx).last_reply();
        let t = theme::get(cx);
        let (space, color, still) = (t.space, t.color, t.reduce_motion);
        let width = theme::MINI_WIDTH - space.s3 * 2.;
        let muted = |words: SharedString| {
            div().text_role(Role::Name, cx).text_color(color.text_muted).child(words).into_any_element()
        };
        let (words, length) = match last {
            LastReply::Words(id) => {
                let view = self.transcript.clone();
                let length = view.read(cx).shown_text(&id).unwrap_or_default();
                let words = view.update(cx, |view, cx| view.reply_alone(&id, width, window, cx))?;
                (words, length)
            }
            LastReply::Failed(error) => (ui::inline_error(error, cx).into_any_element(), 0),
            LastReply::Nothing => (muted("It ended without a reply.".into()), 0),
            LastReply::NoTurn => return None,
        };
        let light = (self.arrived && !still && length > 0).then(|| {
            let ground = color.conversation;
            // Long enough to be seen on two words, never slow on a page.
            let time = Duration::from_millis((450 + length as u64 * 3 / 2).min(1100)); // theme-exempt: by the reply's length
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .flex()
                .flex_col()
                .child(div().flex_none().h(theme::EDGE_FADE).bg(linear_gradient(
                    180.,
                    linear_color_stop(ground.opacity(0.), 0.),
                    linear_color_stop(ground, 1.),
                )))
                .child(div().flex_1().bg(ground))
                .with_animation(
                    ("mini-light", self.turn),
                    Animation::new(time).with_easing(|t| theme::motion::OUT.at(t)),
                    |cover, t| cover.top(relative(t)),
                )
        });
        let list = div()
            .id("mini-words")
            .debug_selector(|| "mini-words".into())
            .max_h(theme::MINI_BODY_MAX_HEIGHT)
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px(space.s3)
            .pt(space.half)
            .pb(space.s3)
            .child(words);
        Some(
            div()
                .relative()
                .overflow_hidden()
                .child(ui::with_scroll_bars("mini-bar", list, &self.scroll))
                .children(light),
        )
    }

    /// "Reply", or the message box it opens.
    fn foot(&mut self, alone: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::get(cx);
        let (space, color) = (t.space, t.color);
        if !self.writing && !alone {
            return div()
                .id("mini-reply")
                .debug_selector(|| "mini-reply".into())
                .tab_index(0)
                .flex()
                .items_center()
                .gap(space.s2)
                .h(t.control.md.height)
                .px(space.s3)
                .border_t(theme::stroke::HAIRLINE)
                .border_color(color.border)
                .text_role(Role::Name, cx)
                .text_color(color.text_muted)
                .cursor_pointer()
                .hover(move |s| s.bg(color.hover).text_color(color.text))
                .focus_visible(move |s| s.bg(color.hover).text_color(color.text))
                .active(move |s| s.bg(color.press))
                .child(ui::icon(Name::Reply).size(theme::icon::LG))
                .child("Reply")
                .on_click(cx.listener(|this, _, window, cx| this.write(window, cx)))
                .into_any_element();
        }
        let ready = self.can_send(cx);
        let send = ui::send_button("mini-send", "Send message", ready, t.control.sm.height, cx)
            .debug_selector(|| "mini-send".into())
            .on_click(cx.listener(|this, _, window, cx| this.send(window, cx)));
        div()
            .debug_selector(|| "mini-box".into())
            .px(space.s2)
            .pb(space.s2)
            .capture_action(cx.listener(|this, _: &Escape, _, cx| {
                // The words stay for the next time it is opened.
                this.writing = false;
                cx.stop_propagation();
                cx.notify();
            }))
            .child(ui::send_box(&self.words, false, send, cx))
            .into_any_element()
    }

    fn open_body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        match self.stage {
            Stage::Working => self.working(cx),
            Stage::Asking => div().pt(theme::get(cx).space.half).child(self.prompts.clone()),
            Stage::Rest => {
                let reply = self.reply(window, cx);
                let alone = reply.is_none();
                let problem = self.now.problem.clone();
                let foot = self.foot(alone, cx);
                let space = theme::get(cx).space;
                div()
                    .children(reply)
                    .children(problem.map(|why| {
                        div()
                            .debug_selector(|| "mini-problem".into())
                            .px(space.s3)
                            .pb(space.s2)
                            .child(ui::inline_error(why, cx))
                    }))
                    .child(foot)
            }
        }
    }
}

impl Render for Mini {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        let (ground, still) = (t.color.conversation, t.reduce_motion);
        let edge = flat(t.color.outline_strong, ground);
        if self.dressed != Some(edge) {
            self.dressed = Some(edge);
            #[cfg(target_os = "windows")]
            if let Some(hand) = crate::place::Hand::of(window) {
                hand.dress(edge);
            }
        }
        let inside = if self.folded {
            self.line(cx)
        } else {
            let head = self.head(cx);
            let body = self.open_body(window, cx);
            let body = if still || self.stage == Stage::Rest {
                body.into_any_element()
            } else {
                body.with_animation(
                    ("mini-body", self.turn),
                    Animation::new(theme::motion::SLOW),
                    |body, t| body.opacity(t),
                )
                .into_any_element()
            };
            div().child(head).child(body).into_any_element()
        };
        let me = cx.weak_entity();
        let t = theme::get(cx);
        // As tall as what it shows, whatever the window's height is meanwhile:
        // that is the height the window goes to.
        ui::quiet_after_press(div())
            .debug_selector(|| "mini".into())
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(ground)
            .font_family(t.ui_font.clone())
            .text_color(t.color.text)
            .child(
                div().absolute().top_0().left_0().w_full().child(inside).child(
                    canvas(
                        move |bounds, window, cx| {
                            // Fails only once the window is gone.
                            let _ = me.update(cx, |this, cx| this.measured(bounds.size.height, window, cx));
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                ),
            )
    }
}
