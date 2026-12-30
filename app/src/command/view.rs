//! The command center's box over the window: a search line and the commands in
//! blocks. Arrows move, Enter runs, Escape or a click outside closes. It holds
//! the list it was opened with; the window runs what is chosen.

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::{
    div, prelude::FluentBuilder as _, AppContext as _, Context, Entity, EventEmitter, Focusable as _,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, ParentElement as _, Render,
    ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window,
};

use super::{search, Entry, Run};

pub enum PaletteEvent {
    /// Run this; the box closes.
    Chosen(Run, String),
    Closed,
}

pub struct Palette {
    entries: Vec<Entry>,
    shown: Vec<usize>,
    at: usize,
    input: Entity<ui::InputState>,
    scroll: ScrollHandle,
    _subscription: Subscription,
}

impl EventEmitter<PaletteEvent> for Palette {}

impl Palette {
    pub fn new(entries: Vec<Entry>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            ui::InputState::new(window, cx)
                .placeholder("Search commands, projects, chats, settings…")
        });
        let subscription = cx.subscribe(&input, |this, input, event: &ui::InputEvent, cx| match event {
            ui::InputEvent::Change => {
                let typed = input.read(cx).value().to_string();
                this.shown = search::find(&this.entries, &typed);
                this.at = 0;
                this.scroll.set_offset(Default::default());
                cx.notify();
            }
            ui::InputEvent::PressEnter { .. } => this.choose(this.at, cx),
            _ => {}
        });
        input.focus_handle(cx).focus(window, cx);
        let shown = search::find(&entries, "");
        Self {
            entries,
            shown,
            at: 0,
            input,
            scroll: ScrollHandle::new(),
            _subscription: subscription,
        }
    }

    fn choose(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(entry) = self.shown.get(at).map(|index| &self.entries[*index]) else {
            return;
        };
        let typed = self.input.read(cx).value().to_string();
        cx.emit(PaletteEvent::Chosen(entry.run.clone(), typed));
    }

    fn key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let count = self.shown.len();
        match event.keystroke.key.as_str() {
            "escape" => cx.emit(PaletteEvent::Closed),
            "down" if count > 0 => self.at = (self.at + 1) % count,
            "up" if count > 0 => self.at = (self.at + count - 1) % count,
            _ => return,
        }
        cx.stop_propagation();
        // Headings are rows of the list too.
        let row = self.row_of(self.at);
        self.scroll.scroll_to_item(row);
        cx.notify();
    }

    /// Where the `at`th command sits among headings and rows.
    fn row_of(&self, at: usize) -> usize {
        let mut headings = 0;
        let mut last = "";
        for index in self.shown.iter().take(at + 1) {
            let block = self.entries[*index].block;
            if block != last {
                headings += 1;
                last = block;
            }
        }
        at + headings
    }
}

impl Render for Palette {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        let (color, space, radius, control) = (t.color, t.space, t.radius, t.control);

        let mut list = div()
            .id("command-list")
            .flex()
            .flex_col()
            .min_h_0()
            .max_h(theme::MENU_WIDTH * 1.5)
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .p(space.s1);
        let mut last = "";
        for (at, index) in self.shown.iter().enumerate() {
            let entry = &self.entries[*index];
            if entry.block != last {
                last = entry.block;
                list = list.child(
                    div()
                        .flex_none()
                        .px(space.s2)
                        .pt(space.s2)
                        .pb(space.s1)
                        .text_role(Role::Label, cx)
                        .text_color(color.text_subtle)
                        .child(entry.block),
                );
            }
            let chosen = at == self.at;
            let subtitle = entry.subtitle.clone();
            list = list.child(
                div()
                    .id(SharedString::from(format!("command-{at}")))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(space.s2)
                    .h(control.lg.height)
                    .pl(space.s2)
                    // Room for the scrollbar, which lies over the list.
                    .pr(space.s3)
                    .rounded(radius.md)
                    .when(chosen, |row| row.bg(color.selected))
                    .on_mouse_move(cx.listener(move |this, _, _, cx| {
                        if this.at != at {
                            this.at = at;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| this.choose(at, cx)))
                    .tooltip(ui::tooltip(if subtitle.is_empty() {
                        entry.title.clone()
                    } else {
                        format!("{} · {subtitle}", entry.title).into()
                    }))
                    .child(ui::icon(entry.icon).size(theme::icon::MD))
                    .child(div().flex_none().max_w(theme::MENU_WIDTH * 1.4).truncate().child(entry.title.clone()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_right()
                            .text_color(color.text_subtle)
                            .text_role(Role::Quiet, cx)
                            .child(subtitle),
                    ),
            );
        }
        if self.shown.is_empty() {
            list = list.child(
                div()
                    .p(space.s3)
                    .text_color(color.text_muted)
                    .child("No command, project or chat matches."),
            );
        }

        div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .flex_col()
            .items_center()
            .pt(theme::TITLEBAR_HEIGHT * 3.)
            .bg(color.overlay)
            .capture_key_down(cx.listener(|this, event, _, cx| this.key(event, cx)))
            .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(PaletteEvent::Closed)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w(theme::MENU_WIDTH * 2.5)
                    .rounded(radius.lg)
                    .border(theme::stroke::HAIRLINE)
                    .border_color(color.border_strong)
                    .bg(color.popover)
                    .shadow(t.shadow.menu.clone())
                    .text_role(Role::Name, cx)
                    // A click in the box is not a click outside it.
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(div().p(space.s2).child(ui::search(&self.input).full()))
                    .child(ui::with_scroll_bars("command-bar", list, &self.scroll)),
            )
    }
}
