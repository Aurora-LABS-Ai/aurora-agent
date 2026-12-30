//! The shared bar is there when there is more, and dragging it moves the list.

use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    div, point, px, size, AppContext as _, Context, InteractiveElement as _, IntoElement, Modifiers,
    MouseButton, ParentElement as _, Render, ScrollHandle, StatefulInteractiveElement as _,
    Styled as _, TestAppContext, VisualTestContext, Window,
};

struct Page {
    rows: usize,
    scroll: ScrollHandle,
    clicked: usize,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .relative()
            .w(px(300.))
            .h(px(400.))
            .child(
                div()
                    .id("list")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .children((0..self.rows).map(|n| {
                        div()
                            .id(("row", n))
                            .w_full()
                            .h(px(20.))
                            .flex_none()
                            .on_click(cx.listener(|page, _, _, _| page.clicked += 1))
                    }))
                    .flex()
                    .flex_col(),
            )
            .child(ui::scroll_bars("bar", &self.scroll))
    }
}

fn open(cx: &mut TestAppContext, rows: usize) -> (gpui_kit::Entity<Page>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        theme::init(cx, theme::Appearance::Dark);
    });
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let page = cx.new(|_| Page { rows, scroll: ScrollHandle::new(), clicked: 0 });
        made = Some(page.clone());
        Root::new(page, window, cx)
    });
    cx.simulate_resize(size(px(600.), px(500.)));
    frames(cx);
    (made.expect("a page"), cx)
}

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.update(|window, cx| window.render_frame(cx));
        cx.run_until_parked();
    }
}

fn drag_at_right_edge(cx: &mut VisualTestContext) {
    let from = point(px(295.), px(20.));
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(from + point(px(0.), px(100.)), MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(from + point(px(0.), px(100.)), MouseButton::Left, Modifiers::default());
    frames(cx);
}

#[gpui_kit::test]
fn dragging_the_bar_moves_the_list_and_presses_no_row(cx: &mut TestAppContext) {
    let (page, cx) = open(cx, 100);
    drag_at_right_edge(cx);
    cx.update(|_, cx| {
        let page = page.read(cx);
        assert!(page.scroll.offset().y < px(-200.), "{:?}", page.scroll.offset());
        assert_eq!(page.clicked, 0);
    });
}

#[gpui_kit::test]
fn a_list_that_fits_has_no_bar_to_catch_the_press(cx: &mut TestAppContext) {
    let (page, cx) = open(cx, 5);
    cx.simulate_click(point(px(295.), px(30.)), Modifiers::default());
    frames(cx);
    cx.update(|_, cx| assert_eq!(page.read(cx).clicked, 1));
}
