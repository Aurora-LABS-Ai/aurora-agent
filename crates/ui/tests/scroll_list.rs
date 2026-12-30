//! `scroll_list` and `with_scroll_bars`: two rows leave nothing to scroll, many
//! rows scroll, and no row's words lie under the bar.

use aurora_theme::{self as theme, Density};
use aurora_ui as ui;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    div, point, px, size, AppContext as _, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, ScrollDelta, ScrollEvent, ScrollHandle,
    StatefulInteractiveElement as _, Styled as _, TestAppContext, VisualTestContext, Window,
};

struct Page {
    rows: usize,
    /// Through `scroll_list`, or the same list by hand with `with_scroll_bars`.
    own: bool,
    scroll: ScrollHandle,
}

fn row(at: usize) -> impl IntoElement {
    div()
        .debug_selector(move || format!("row-{at}"))
        .flex_none()
        .w_full()
        .h(px(30.))
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let list = div()
            .flex()
            .flex_col()
            .max_h(px(300.))
            .children((0..self.rows).map(row));
        let held = div()
            .debug_selector(|| "held".into())
            .w(px(280.))
            .flex()
            .flex_col();
        if self.own {
            return held.child(ui::scroll_list("list", list));
        }
        let list = list
            .id("list")
            .pr(ui::scroll_gutter(cx))
            .overflow_y_scroll()
            .track_scroll(&self.scroll);
        held.child(ui::with_scroll_bars("bar", list, &self.scroll))
    }
}

fn open(
    cx: &mut TestAppContext,
    rows: usize,
    own: bool,
    spacing: Density,
) -> (ScrollHandle, &mut VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| {
        theme::init(cx, theme::Appearance::Dark);
        let mut settings = theme::get(cx).settings.clone();
        settings.spacing = spacing;
        theme::apply(cx, &settings);
    });
    let scroll = ScrollHandle::new();
    let kept = scroll.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let page = cx.new(|_| Page { rows, own, scroll: kept });
        Root::new(page, window, cx)
    });
    cx.simulate_resize(size(px(600.), px(600.)));
    frames(cx);
    (scroll, cx)
}

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.update(|window, cx| window.render_frame(cx));
        cx.run_until_parked();
    }
}

/// Where the first row is after the wheel has gone down over it.
fn wheeled(cx: &mut VisualTestContext) -> (gpui_kit::Pixels, gpui_kit::Pixels) {
    let before = cx.debug_bounds("row-0").expect("a row");
    cx.simulate_event(ScrollEvent {
        position: before.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-90.))),
        ..Default::default()
    });
    frames(cx);
    let after = cx.debug_bounds("row-0").map_or(px(-1000.), |row| row.top());
    (before.top(), after)
}

fn clear_of_the_bar(cx: &mut VisualTestContext, what: &str) {
    // The thumb and its two edges.
    let strip = cx.update(|_, cx| {
        let space = theme::get(cx).space;
        space.s1h + space.half * 2.0
    });
    let held = cx.debug_bounds("held").expect("the list");
    let row = cx.debug_bounds("row-1").expect("a row");
    assert!(row.right() <= held.right() - strip, "{what}: {row:?} {held:?}");
}

#[gpui_kit::test]
fn two_rows_do_not_scroll_and_many_do(cx: &mut TestAppContext) {
    for spacing in [Density::Normal, Density::Compact] {
        for own in [true, false] {
            let what = format!("{spacing:?}, own {own}");
            let mut app = cx.clone();
            let (handle, window) = open(&mut app, 2, own, spacing);
            let (before, after) = wheeled(window);
            assert_eq!(before, after, "nothing to scroll, {what}");
            assert_eq!(handle.max_offset().y, px(0.), "{what}");
            clear_of_the_bar(window, &what);

            let mut app = cx.clone();
            let (_, window) = open(&mut app, 40, own, spacing);
            clear_of_the_bar(window, &what);
            let (before, after) = wheeled(window);
            assert!(after < before, "forty rows scroll, {what}");
        }
    }
}
