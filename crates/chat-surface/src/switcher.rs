//! The product switcher at the top of the chat list
//! (`components/shell/SurfaceSwitcher.tsx`): two rows, each with its line.

use aurora_theme::{self as theme, Role, TextRole};
use aurora_ui as ui;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    deferred, div, relative, Context, EventEmitter, FocusHandle, InteractiveElement as _,
    IntoElement, KeyDownEvent, MouseButton, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled as _, Window,
};

use crate::Surface;

/// The person chose the other product.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Switch(pub Surface);

const ROWS: [Surface; 2] = [Surface::Chat, Surface::Build];

fn glyph(surface: Surface) -> ui::Name {
    match surface {
        Surface::Chat => ui::Name::Chat,
        Surface::Build => ui::Name::Layers,
    }
}

pub struct SurfaceSwitcher {
    shown: Surface,
    /// The highlighted row while the menu is open.
    active: Option<usize>,
    focus: FocusHandle,
}

impl EventEmitter<Switch> for SurfaceSwitcher {}

impl SurfaceSwitcher {
    pub fn new(shown: Surface, cx: &mut Context<Self>) -> Self {
        Self { shown, active: None, focus: cx.focus_handle() }
    }

    pub fn set_surface(&mut self, shown: Surface, cx: &mut Context<Self>) {
        if self.shown != shown {
            self.shown = shown;
            cx.notify();
        }
    }

    fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // On the product you are in, so the first arrow moves from there.
        self.active = ROWS.iter().position(|s| *s == self.shown);
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.active = None;
        cx.notify();
    }

    fn choose(&mut self, at: usize, cx: &mut Context<Self>) {
        self.close(cx);
        if ROWS[at] != self.shown {
            self.shown = ROWS[at];
            cx.emit(Switch(ROWS[at]));
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let Some(active) = self.active else {
            if matches!(key, "up" | "down" | "enter" | "space") {
                cx.stop_propagation();
                self.open(window, cx);
            }
            return;
        };
        cx.stop_propagation();
        match key {
            "up" | "down" => self.active = Some((active + 1) % ROWS.len()),
            "home" => self.active = Some(0),
            "end" => self.active = Some(ROWS.len() - 1),
            "enter" | "space" => return self.choose(active, cx),
            "escape" => return self.close(cx),
            _ => return,
        }
        cx.notify();
    }
}

impl Render for SurfaceSwitcher {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        let (color, space, radius) = (t.color, t.space, t.radius);
        let shadow = t.shadow.pop.clone();
        // The name's line: the two marks sit beside it, not between the lines.
        let name_line = {
            let name = t.roles.get(Role::Name);
            name.size * name.line
        };
        let mark = move || div().flex().flex_none().items_center().h(name_line);
        let button = ui::button("surface-button", self.shown.name(), ui::ButtonKind::Ghost, cx)
            .icon(ui::icon(glyph(self.shown)))
            .child(ui::icon(ui::Name::ChevronDown).size(theme::icon::SM))
            .on_click(cx.listener(|this, _, window, cx| match this.active {
                Some(_) => this.close(cx),
                None => this.open(window, cx),
            }));
        let menu = self.active.map(|active| {
            let mut panel = div()
                .debug_selector(|| "surface-menu".to_string())
                .occlude()
                .flex()
                .flex_col()
                // As wide as its longest line: a width from the spacing scale
                // shrinks on "compact" while the words keep their size.
                .min_w(theme::MENU_WIDTH)
                .whitespace_nowrap()
                .p(space.s1)
                .rounded(radius.lg)
                .border(theme::stroke::HAIRLINE)
                .border_color(color.outline)
                .bg(color.popover)
                .shadow(shadow);
            for (at, surface) in ROWS.into_iter().enumerate() {
                panel = panel.child(
                    div()
                        .id(("surface-row", at))
                        .debug_selector(move || format!("surface-row-{at}"))
                        .flex()
                        .items_start()
                        .gap(space.s2)
                        .px(space.s2)
                        .py(space.s1h)
                        .rounded(radius.md)
                        .when(at == active, |row| row.bg(color.hover))
                        .active(move |row| row.bg(color.press))
                        .on_mouse_move(cx.listener(move |this, _, _, cx| {
                            if this.active != Some(at) {
                                this.active = Some(at);
                                cx.notify();
                            }
                        }))
                        .on_click(cx.listener(move |this, _, _, cx| this.choose(at, cx)))
                        .child(mark().child(ui::icon(glyph(surface)).text_color(color.text_subtle)))
                        .child(
                            div()
                                .flex_1()
                                .child(
                                    div()
                                        .debug_selector(move || format!("surface-name-{at}"))
                                        .text_role(Role::Name, cx)
                                        .text_color(color.text)
                                        .child(surface.name()),
                                )
                                .child(
                                    div()
                                        .debug_selector(move || format!("surface-tagline-{at}"))
                                        // A sentence one reads: 14, not the quiet 12.
                                        .text_role(Role::Help, cx)
                                        .text_color(color.text_subtle)
                                        .child(surface.tagline()),
                                ),
                        )
                        .child(mark().w(theme::icon::LG).when(surface == self.shown, |d| {
                            d.child(ui::icon(ui::Name::Check).size(theme::icon::LG))
                        })),
                );
            }
            panel
        });
        let weak = cx.weak_entity();
        // Only as tall as its button, wherever it is placed: the menu hangs
        // from its foot.
        let anchor = div()
            .relative()
            .debug_selector(|| "surface-button".to_string())
            .child(ui::floating_part("surface-switcher", button))
            .when_some(menu, |this, menu| {
                let weak = weak.clone();
                this.child(deferred(
                    ui::floating("surface-switcher", move |_, cx| {
                        let _ = weak.update(cx, |this, cx| this.close(cx));
                    })
                    .absolute()
                    .top(relative(1.))
                    .left_0()
                    .pt(space.s1)
                    .child(menu),
                ))
            });
        div()
            .flex()
            .flex_none()
            .items_start()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            // The press that opens it must not count as a press outside it.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(anchor)
    }
}
