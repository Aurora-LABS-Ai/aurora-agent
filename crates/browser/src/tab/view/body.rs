//! Under the toolbar: the start page, a page (bare or in a device), or why it
//! could not be loaded. And the address bar's suggestions.
use super::BrowserTab;
use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

fn row(id: impl Into<ElementId>, main: String, side: Option<String>, lit: bool, cx: &mut Context<BrowserTab>) -> Stateful<Div> {
    let t = theme::get(cx);
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(t.space.s3)
        .h(t.control.md.height)
        .px(t.space.s3)
        .rounded(t.radius.sm)
        .cursor_pointer()
        .hover(|row| row.bg(t.color.hover))
        .when(lit, |row| row.bg(t.color.hover))
        .child(div().flex_1().min_w_0().truncate().child(main))
        .children(side.map(|side| div().flex_shrink_0().text_role(Role::Quiet, cx).text_color(t.color.text_muted).child(side)))
}

pub(super) fn suggestions(list: Vec<String>, lit: Option<usize>, cx: &mut Context<BrowserTab>) -> impl IntoElement {
    let rows: Vec<_> = list
        .into_iter()
        .enumerate()
        .map(|(at, url)| {
            let choose = url.clone();
            // Pressed, not clicked: the field loses the keyboard (and the list
            // closes) before a click would arrive.
            row(("suggestion", at), url, None, lit == Some(at), cx).on_mouse_down(
                MouseButton::Left,
                cx.listener(move |tab, _, window, cx| {
                    cx.stop_propagation();
                    tab.choose(&choose, window, cx);
                }),
            )
        })
        .collect();
    let t = theme::get(cx);
    deferred(
        anchored().snap_to_window().child(
            div()
                .occlude()
                .mt(t.space.s1)
                .w(theme::COLUMN_WIDTH / 2.)
                .p(t.space.s1)
                .rounded(t.radius.md)
                .bg(t.color.popover)
                .border(theme::stroke::HAIRLINE)
                .border_color(t.color.border_strong)
                .shadow(t.shadow.control.clone())
                .child(div().px(t.space.s3).py(t.space.s1).text_role(Role::Quiet, cx).text_color(t.color.text_muted).child("Recent"))
                .children(rows),
        ),
    )
    .with_priority(1)
}

impl BrowserTab {
    fn start_page(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.servers.is_empty() && self.history.0.is_empty() {
            return ui::empty_state("Nothing opened yet", "Type an address or a search above.", None, cx).into_any_element();
        }
        let servers: Vec<_> = self
            .servers
            .iter()
            .enumerate()
            .map(|(at, server)| {
                let url = server.url.clone();
                row(("server", at), server.name.clone(), Some(server.url.clone()), false, cx)
                    .on_click(cx.listener(move |tab, _, window, cx| tab.choose(&url, window, cx)))
            })
            .collect();
        let recent: Vec<_> = self
            .history
            .matching("")
            .into_iter()
            .enumerate()
            .map(|(at, url)| {
                let go = url.clone();
                row(("recent", at), url, None, false, cx)
                    .on_click(cx.listener(move |tab, _, window, cx| tab.choose(&go, window, cx)))
            })
            .collect();
        let t = theme::get(cx);
        let section = |title: &'static str, rows: Vec<Stateful<Div>>, cx: &App| {
            (!rows.is_empty()).then(|| {
                div()
                    .flex()
                    .flex_col()
                    .gap(t.space.half)
                    .child(div().px(t.space.s3).pb(t.space.s1).text_role(Role::Quiet, cx).text_color(t.color.text_muted).child(title))
                    .children(rows)
            })
        };
        div()
            .id("start")
            .size_full()
            .overflow_y_scroll()
            .p(t.space.s4)
            .flex()
            .flex_col()
            .gap(t.space.s4)
            .children(section("Running", servers, cx))
            .children(section("Recent", recent, cx))
            .into_any_element()
    }

    /// The device's frame, the page on its screen, its island drawn over it.
    fn framed(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(device) = self.device else { return self.web.view().into_any_element(); };
        let layout = device.layout(f32::from(self.area.size.width), f32::from(self.area.size.height));
        // Under a status bar the screen's corners are drawn over the page, which
        // stays square.
        let corner = if device.status > 0. { 0. } else { device.corner * layout.scale };
        self.web.show_as(Some(device), px(corner), cx);
        if device.status > 0. {
            return self.tablet(device, &layout);
        }
        let at = |b: super::super::devices::Box2| div().absolute().left(px(b.x)).top(px(b.y)).w(px(b.width)).h(px(b.height));
        let picture = |file: &str| img(self.skins.join(file)).size_full();
        div()
            .size_full()
            .relative()
            .overflow_hidden()
            .children(device.skin.map(|(frame, _)| at(layout.frame).child(picture(frame))))
            .child(at(layout.page).child(self.web.view()))
            .children(device.skin.map(|(_, mask)| at(layout.page).child(picture(mask))))
            .into_any_element()
    }

    pub(super) fn body(&mut self, cx: &mut Context<Self>) -> Div {
        let content = if let Some((url, reason)) = self.failed.clone() {
            let again = url.clone();
            let retry = ui::button("retry", "Try again", ui::ButtonKind::Secondary, cx)
                .on_click(cx.listener(move |tab, _, window, cx| tab.open(&again, window, cx)))
                .into_any_element();
            ui::empty_state("This page did not load", format!("{url}\n{reason}"), Some(retry), cx).into_any_element()
        } else if self.at_start() {
            self.start_page(cx)
        } else {
            self.framed(cx)
        };
        let previous = self.area;
        let tab = cx.weak_entity();
        let web = self.web.clone();
        let measure = canvas(
            move |bounds, window, cx| {
                web.room(f32::from(bounds.size.width) as i32, f32::from(bounds.size.height) as i32, window.scale_factor());
                if bounds != previous {
                    cx.defer(move |cx| {
                        let _ = tab.update(cx, |tab, cx| {
                            tab.area = bounds;
                            cx.notify();
                        });
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        let stop = (self.hand && !self.at_start()).then(|| self.stop_pill(cx));
        div().flex_1().min_h_0().relative().child(measure).child(content).children(stop)
    }

    /// Stop, on the page itself: that is where the person is looking when the
    /// agent does something they do not want.
    fn stop_pill(&self, cx: &mut Context<Self>) -> Div {
        let t = theme::get(cx);
        let (color, space) = (t.color, t.space);
        div().absolute().left_0().right_0().bottom(space.s4).flex().justify_center().child(
            div()
                .id("agent-stop")
                .debug_selector(|| "agent-stop".into())
                .occlude()
                .flex()
                .items_center()
                .gap(space.s2)
                .h(t.control.md.height)
                .px(space.s3)
                .rounded(t.radius.pill)
                .bg(color.popover)
                .border(theme::stroke::HAIRLINE)
                .border_color(color.border_strong)
                .shadow(t.shadow.control.clone())
                .text_role(Role::Quiet, cx)
                .text_color(color.text)
                .cursor_pointer()
                .hover(move |pill| pill.border_color(color.removed))
                .tooltip(ui::tooltip("Stop the agent"))
                .on_click(cx.listener(|_, _, _, cx| {
                    cx.stop_propagation();
                    cx.emit(super::TabEvent::Stop);
                }))
                .child(div().size(theme::icon::SM).rounded(t.radius.xxs).bg(color.removed))
                .child("Stop"),
        )
    }
}
