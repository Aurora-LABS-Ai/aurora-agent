//! The chat list and home under the mouse, in a headless window.

use std::time::Instant;

use gpui_kit::component::Root;
use gpui_kit::{
    point, px, size, AppContext as _, Entity, Modifiers, ScrollDelta, ScrollEvent,
    TestAppContext, VisualTestContext,
};

use crate::{command, options::Options, shell::Shell};

fn open(cx: &mut TestAppContext, width: f32, height: f32) -> (Entity<Shell>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        command::bind_keys(cx);
        aurora_editor::init(cx);
        aurora_theme::init(cx, aurora_theme::Appearance::Dark);
    });
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let options = Options {
            sample: true,
            ..Options::default()
        };
        let shell = cx.new(|cx| Shell::new(options, Instant::now(), window, cx));
        made = Some(shell.clone());
        Root::new(shell, window, cx)
    });
    cx.simulate_resize(size(px(width), px(height)));
    cx.run_until_parked();
    (made.expect("made"), cx)
}

fn point_at(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx.debug_bounds(selector).expect(selector);
    cx.simulate_mouse_move(bounds.center(), None, Modifiers::default());
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_rows_button_is_there_only_under_the_pointer(cx: &mut TestAppContext) {
    let (_, cx) = open(cx, 1280.0, 800.0);
    assert!(cx.debug_bounds("new-here-0").is_none(), "no button, no room taken");
    point_at(cx, "rail-row-0");
    let button = cx.debug_bounds("new-here-0").expect("the button shows");
    let row = cx.debug_bounds("rail-row-0").expect("the row");
    assert!(button.right() <= row.right());
    cx.simulate_mouse_move(point(px(800.), px(400.)), None, Modifiers::default());
    cx.run_until_parked();
    assert!(cx.debug_bounds("new-here-0").is_none(), "and goes again");
}

#[gpui_kit::test]
fn a_chats_name_takes_the_whole_row_until_the_pointer_is_on_it(cx: &mut TestAppContext) {
    let (_, cx) = open(cx, 1280.0, 800.0);
    let at = (0..20)
        .find(|ix| {
            let name: &'static str = Box::leak(format!("title-{ix}").into_boxed_str());
            cx.debug_bounds(name).is_some()
        })
        .expect("a chat row");
    let title: &'static str = Box::leak(format!("title-{at}").into_boxed_str());
    let row: &'static str = Box::leak(format!("rail-row-{at}").into_boxed_str());
    let wide = cx.debug_bounds(title).expect("title").size.width;
    point_at(cx, row);
    assert!(cx.debug_bounds(title).expect("title").size.width < wide, "the pin shows");
}

#[gpui_kit::test]
fn idle_chat_has_an_icon_before_its_title(cx: &mut TestAppContext) {
    let (_, cx) = open(cx, 1280.0, 800.0);
    let (icon, title) = (0..20).find_map(|ix| {
        let icon = cx.debug_bounds(Box::leak(format!("chat-icon-{ix}").into_boxed_str()))?;
        let title = cx.debug_bounds(Box::leak(format!("title-{ix}").into_boxed_str()))?;
        Some((icon, title))
    }).expect("an idle chat with an icon");
    assert!(icon.size.width > px(0.) && icon.right() < title.left());
}

#[gpui_kit::test]
fn on_a_low_window_the_big_word_gives_way_first(cx: &mut TestAppContext) {
    let (_, cx) = open(cx, 1280.0, 800.0);
    cx.simulate_keystrokes("ctrl-n");
    cx.run_until_parked();
    let tall = cx.debug_bounds("wordmark").expect("shown on a tall window").size.height;
    cx.simulate_resize(size(px(1280.), px(640.)));
    cx.run_until_parked();
    let lower = cx.debug_bounds("wordmark").map_or(px(0.), |b| b.size.height);
    assert!(lower < tall, "{lower:?} < {tall:?}");
    let last = cx.debug_bounds("starter-3").expect("the last starter row");
    assert!(last.bottom() <= px(640.), "in view: {last:?}");
    let first = cx.debug_bounds("starter-0").expect("the first starter row");
    assert!(first.top() > px(0.));
}

#[gpui_kit::test]
fn the_search_box_reaches_as_far_as_the_rows(cx: &mut TestAppContext) {
    // 1900 wide: the list is well over the field's default width.
    let (_, cx) = open(cx, 1900.0, 800.0);
    let search = cx.debug_bounds("ui-search").expect("the search box");
    let row = cx.debug_bounds("rail-row-0").expect("a row");
    assert!((search.right() - row.right()).abs() <= px(4.), "{search:?} {row:?}");
    assert!((search.left() - row.left()).abs() <= px(4.), "{search:?} {row:?}");
}

#[gpui_kit::test]
fn wheel_notches_move_immediately_even_when_the_pointer_drifts(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx, 1280., 240.);
    let origin = cx.debug_bounds("rail-row-1").unwrap().center();
    let offset = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, _| shell.chat_scroll.0.borrow().base_handle.offset().y)
    };
    let mut notch = |dx: f32, lines: f32| {
        cx.simulate_event(ScrollEvent {
            position: origin + point(px(dx), px(0.)),
            delta: ScrollDelta::Lines(point(0., lines)),
            ..Default::default()
        });
        cx.update(|window, cx| gpui_kit::test::TestWindowExt::render_frame(window, cx));
        offset(cx)
    };
    let first = notch(0., -1.);
    assert!(first < px(0.), "first wheel step was swallowed: {first:?}");
    let second = notch(1., -1.);
    assert!((second - first * 2.).abs() <= px(1.), "{first:?} then {second:?}");
    let back = notch(2., 1.);
    assert!((back - first).abs() <= px(1.), "reversing should move back one line: {back:?}");
}

#[gpui_kit::test]
fn the_wheel_moves_the_chat_list(cx: &mut TestAppContext) {
    let (_, cx) = open(cx, 1280.0, 240.0);
    let before = cx.debug_bounds("rail-row-1").expect("a row");
    point_at(cx, "rail-row-1");
    cx.simulate_event(ScrollEvent {
        position: before.center(),
        delta: ScrollDelta::Pixels(point(px(0.), -before.size.height)),
        ..Default::default()
    });
    cx.run_until_parked();
    let after = cx.debug_bounds("rail-row-1").map(|b| b.top());
    assert!(after.map_or(true, |top| top < before.top()), "{after:?}");
}
