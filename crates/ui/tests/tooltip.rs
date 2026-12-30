//! A tooltip with a long text stays a box inside the window. It was one line
//! across the whole window, cut off at its edge (a background process' command).

use std::time::Duration;

use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    div, point, px, size, AppContext as _, Bounds, Context, InteractiveElement as _, IntoElement, Modifiers,
    ParentElement as _, Pixels, Render, SharedString, StatefulInteractiveElement as _, Styled as _, TestAppContext,
    Window,
};

const COMMAND: &str = "set -o pipefail; export CARGO_TARGET_DIR='C:\\Users\\Someone\\AppData\\Local\\native-build\\areas-slim' \
    CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 RUST_MIN_STACK=67108864; bash C:/Users/Someone/AppData/Local/Temp/slot.sh \
    worker-1 cargo test --offline --lib --tests";

struct Page {
    text: SharedString,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // At the right edge, where his was.
        div().size_full().flex().justify_end().child(
            div().id("row").w(px(120.)).h(px(24.)).tooltip(ui::tooltip(self.text.clone())),
        )
    }
}

fn shown(cx: &mut TestAppContext, text: impl Into<SharedString>) -> Bounds<Pixels> {
    let text = text.into();
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let page = cx.new(|_| Page { text });
        Root::new(page, window, cx)
    });
    cx.simulate_resize(size(px(1000.), px(600.)));
    cx.update(|window, cx| window.render_frame(cx));
    cx.simulate_mouse_move(point(px(940.), px(12.)), None, Modifiers::default());
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    cx.debug_bounds("tooltip-text").expect("the tooltip")
}

#[gpui_kit::test]
fn a_long_command_wraps_and_stays_in_the_window(cx: &mut TestAppContext) {
    let line = shown(&mut cx.clone(), "Copy").size.height;
    let box_ = shown(&mut cx.clone(), COMMAND);
    assert!(box_.size.width <= theme::TOOLTIP_WIDTH, "{box_:?}");
    assert!(box_.left() >= px(0.) && box_.right() <= px(1000.), "{box_:?}");
    assert!(box_.size.height >= line * 4., "it wraps: {box_:?}, a line is {line:?}");
}

#[gpui_kit::test]
fn a_text_without_a_space_wraps_too(cx: &mut TestAppContext) {
    let line = shown(&mut cx.clone(), "Copy").size.height;
    let box_ = shown(&mut cx.clone(), "folder/".repeat(30));
    assert!(box_.size.width <= theme::TOOLTIP_WIDTH, "{box_:?}");
    assert!(box_.size.height >= line * 3., "{box_:?}, a line is {line:?}");
}

#[gpui_kit::test]
fn a_very_long_text_ends(cx: &mut TestAppContext) {
    let line = shown(&mut cx.clone(), "Copy").size.height;
    let box_ = shown(&mut cx.clone(), COMMAND.repeat(20));
    assert!(box_.size.height <= line * 10. + px(1.), "{box_:?}, a line is {line:?}");
}

#[gpui_kit::test]
fn a_short_text_is_as_wide_as_its_words(cx: &mut TestAppContext) {
    let box_ = shown(cx, "Copy");
    assert!(box_.size.width < px(60.), "{box_:?}");
}

#[test]
fn a_buttons_sentence_breaks_between_words() {
    let lines = ui::tooltip_lines("Reads the Verda CLI's saved sign-ins. The CLI's file is never changed.");
    assert_eq!(lines.as_ref(), "Reads the Verda CLI's saved sign-ins.\nThe CLI's file is never changed.");
    assert_eq!(ui::tooltip_lines("Pin chat").as_ref(), "Pin chat");
    let path = ui::tooltip_lines(&format!("Dismiss {}", "folder/".repeat(20)));
    assert!(path.lines().count() >= 4 && path.lines().all(|line| line.chars().count() <= 40), "{path}");
}

struct Pressable;

impl Render for Pressable {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        ui::quiet_after_press(div())
            .size_full()
            .child(div().id("cell").w(px(40.)).h(px(40.)).tooltip(ui::tooltip("Library")).on_click(|_, _, _| {}))
    }
}

#[gpui_kit::test]
fn a_press_closes_it_until_the_pointer_comes_back(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let (_, cx) = cx.add_window_view(|window, cx| {
        let page = cx.new(|_| Pressable);
        Root::new(page, window, cx)
    });
    cx.simulate_resize(size(px(1000.), px(600.)));
    cx.update(|window, cx| window.render_frame(cx));
    let mut rest = |x: f32| {
        cx.simulate_mouse_move(point(px(x), px(20.)), None, Modifiers::default());
        cx.executor().advance_clock(Duration::from_secs(2));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        cx.debug_bounds("tooltip-text").is_some()
    };
    assert!(rest(20.), "it shows on a rest");
    assert!(!rest(500.));
    assert!(rest(20.));
    cx.simulate_click(point(px(20.), px(20.)), Modifiers::default());
    let mut rest = |x: f32| {
        cx.simulate_mouse_move(point(px(x), px(20.)), None, Modifiers::default());
        cx.executor().advance_clock(Duration::from_secs(2));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        cx.debug_bounds("tooltip-text").is_some()
    };
    assert!(!rest(21.), "a hair's move does not bring it back");
    assert!(!rest(500.));
    assert!(rest(20.), "coming back does");
}
