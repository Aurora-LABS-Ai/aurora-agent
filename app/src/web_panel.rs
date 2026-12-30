//! The right panel: a real web page (WebView2) with a small header.
//!
//! The page is a native child window. It draws over everything GPUI draws in
//! its rectangle, so the panel hides it while its menu is open, as today's
//! window does.

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::popover::Popover;
use gpui_kit::{
    div, prelude::FluentBuilder as _, AppContext as _, Context, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window,
};
use gpui_webview::WebView;

use crate::native_view::{self, Parent};

/// Built into the program, so opening the panel sends nothing anywhere. It is
/// painted in the theme's colours: an unstyled page is see-through here.
fn start_page(cx: &gpui_kit::App) -> String {
    let t = theme::get(cx);
    let palette = theme::derive_palette(&t.inputs, t.appearance);
    format!(
        "<!doctype html><meta charset=utf-8><title>Aurora web panel</title>\
<style>body{{background:{};color:{}}}a{{color:{}}}</style>\
<h2>A web page inside the native window</h2>\
<p>This is WebView2. Type an address above and press Enter.</p>\
<p>This line, this <a href='#'>link</a> and the box below belong to the page.</p>\
<p><input placeholder='type here'> <button>A page button</button></p>",
        palette.conversation.to_css(),
        palette.text.to_css(),
        palette.accent.to_css()
    )
}

enum Page {
    /// WebView2 is being made, outside any borrow of the app.
    Starting,
    Ready(Entity<WebView>),
    /// Why WebView2 could not start.
    Failed(String),
}

pub struct WebPanel {
    address: Entity<InputState>,
    page: Page,
    /// An address entered before the page was ready.
    wanted: Option<String>,
    menu_open: bool,
    /// Leave the page showing under the menu (`--raw-menu`).
    raw_menu: bool,
    shown: bool,
    _subscription: Subscription,
}

impl WebPanel {
    pub fn new(raw_menu: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let address = cx.new(|cx| InputState::new(window, cx).placeholder("Address"));
        let subscription = cx.subscribe(&address, |this: &mut Self, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                if let Some(url) = with_scheme(input.read(cx).value().trim()) {
                    this.load(url, cx);
                }
            }
        });
        Self::start(window, cx);
        Self {
            address,
            page: Page::Starting,
            wanted: None,
            menu_open: false,
            raw_menu,
            shown: true,
            _subscription: subscription,
        }
    }

    /// Make the page in a task of its own: see `native_view`. The task's body
    /// borrows nothing while WebView2 starts; `update_in` comes after.
    fn start(window: &mut Window, cx: &mut Context<Self>) {
        let parent = Parent::of(window);
        let html = start_page(cx);
        cx.spawn_in(window, async move |this, cx| {
            let built = match parent {
                Some(parent) => native_view::build_child(parent, html)
                    .map_err(|error| format!("The web page could not start: {error:#}")),
                None => Err("The web page could not start: no window to put it in".to_string()),
            };
            // Fails only when the panel or the window is gone; the page is
            // then dropped here, again outside any borrow.
            let _ = this.update_in(cx, |this, window, cx| this.arrived(built, window, cx));
        })
        .detach();
    }

    fn arrived(
        &mut self,
        built: Result<wry::WebView, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.page = match built {
            Ok(view) => {
                let view = WebView::new(view, window, cx);
                Page::Ready(cx.new(|_| view))
            }
            Err(why) => Page::Failed(why),
        };
        self.sync_page(cx);
        if let Some(url) = self.wanted.take() {
            self.load(url, cx);
        }
        cx.notify();
    }

    fn load(&mut self, url: String, cx: &mut Context<Self>) {
        match &self.page {
            Page::Ready(page) => page.update(cx, |page, _| page.load_url(&url)),
            Page::Starting => self.wanted = Some(url),
            Page::Failed(_) => {}
        }
    }

    /// Whether WebView2 has answered, with a page or with a reason.
    pub fn settled(&self) -> bool {
        !matches!(self.page, Page::Starting)
    }

    pub fn failure(&self) -> Option<&str> {
        match &self.page {
            Page::Failed(why) => Some(why),
            _ => None,
        }
    }

    /// Give the page up before the panel is dropped. Closing WebView2 sends
    /// messages too, so the last handle goes in a task, not here.
    pub fn release(&mut self, cx: &mut Context<Self>) {
        let Page::Ready(page) = std::mem::replace(&mut self.page, Page::Starting) else {
            return;
        };
        let handle = page.read(cx).handle();
        page.update(cx, |page, _| page.hide());
        drop(page);
        cx.spawn(async move |_, _| drop(handle)).detach();
    }

    /// Hide the page when the panel is closed; a native view stays on screen
    /// otherwise.
    pub fn set_shown(&mut self, shown: bool, cx: &mut Context<Self>) {
        self.shown = shown;
        self.sync_page(cx);
        cx.notify();
    }

    fn set_menu_open(&mut self, open: bool, cx: &mut Context<Self>) {
        self.menu_open = open;
        self.sync_page(cx);
        cx.notify();
    }

    fn sync_page(&mut self, cx: &mut Context<Self>) {
        let visible = self.shown && (self.raw_menu || !self.menu_open);
        if let Page::Ready(page) = &self.page {
            page.update(cx, |page, _| if visible { page.show() } else { page.hide() });
        }
    }
}

fn with_scheme(typed: &str) -> Option<String> {
    if typed.is_empty() {
        None
    } else if typed.contains("://") {
        Some(typed.to_string())
    } else {
        Some(format!("https://{typed}"))
    }
}

impl Render for WebPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        let (muted, border) = (t.color.text_muted, t.color.border);
        let (space, radius, control) = (t.space, t.radius, t.control.md);
        let row_height = control.height;
        let panel = cx.entity();
        let menu = Popover::new("web-menu")
            .open(self.menu_open)
            .on_open_change(move |open, _, cx| {
                let open = *open;
                panel.update(cx, |this, cx| this.set_menu_open(open, cx));
            })
            .trigger(ui::icon_button(
                "web-menu-button",
                ui::Name::More,
                "Page menu",
                control,
                cx,
            ))
            .content({
                let panel = cx.entity();
                move |_, _, cx| {
                    let panel = panel.clone();
                    let hover = theme::get(cx).color.hover;
                    div()
                        .w(theme::MENU_WIDTH)
                        .text_role(Role::Name, cx)
                        .child(
                            div()
                                .id("web-reload")
                                .px(space.s2)
                                .h(row_height)
                                .flex()
                                .items_center()
                                .rounded(radius.md)
                                .hover(move |style| style.bg(hover))
                                .on_click(move |_, _, cx| {
                                    panel.update(cx, |this, cx| {
                                        if let Page::Ready(page) = &this.page {
                                            if let Err(error) = page.read(cx).raw().reload() {
                                                eprintln!("aurora-window: reload failed: {error}");
                                            }
                                        }
                                        this.set_menu_open(false, cx);
                                    });
                                })
                                .child("Reload the page"),
                        )
                }
            });

        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(space.s2)
                    .p(space.s2)
                    .border_b(theme::stroke::HAIRLINE)
                    .border_color(border)
                    .child(div().flex_1().min_w_0().child(Input::new(&self.address)))
                    .child(menu),
            )
            .child(match &self.page {
                Page::Ready(page) => div()
                    .flex_1()
                    .min_h_0()
                    .when(self.menu_open && !self.raw_menu, |area| {
                        area.p(space.s3)
                            .text_role(Role::Name, cx)
                            .text_color(muted)
                            .child("The page is hidden while the menu is open.")
                    })
                    .when(self.raw_menu || !self.menu_open, |area| area.child(page.clone())),
                Page::Starting => div().flex_1(),
                Page::Failed(why) => div()
                    .flex_1()
                    .p(space.s3)
                    .text_role(Role::Name, cx)
                    .text_color(muted)
                    .child(why.clone()),
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bare_address_gets_https() {
        assert_eq!(with_scheme("example.com").as_deref(), Some("https://example.com"));
        assert_eq!(with_scheme("http://localhost:1").as_deref(), Some("http://localhost:1"));
        assert_eq!(with_scheme(""), None);
    }
}
