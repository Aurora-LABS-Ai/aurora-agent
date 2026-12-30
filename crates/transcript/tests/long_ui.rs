//! A chat of 400 turns, from the first line to the last and back: by the wheel,
//! by the bar and by the keys, with nothing blank on the way and the place kept.

use std::time::Duration;

use aurora_chat_model::{Item, Transcript};
use aurora_transcript::TranscriptView;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    point, px, size, AppContext as _, Bounds, Entity, Modifiers, MouseButton, Pixels, ScrollDelta,
    ScrollEvent, TestAppContext, VisualTestContext,
};

struct Rig<'a> {
    cx: &'a mut VisualTestContext,
    view: Entity<TranscriptView>,
}

fn turns(timed: bool) -> Vec<Item> {
    (0..400)
        .flat_map(|n: i64| {
            [
                Item::User {
                    id: format!("t{n}-user"),
                    text: format!("Question {n}"),
                    started_at: timed.then_some(n * 1000),
                    ended_at: timed.then_some(n * 1000 + 500),
                    pictures: Vec::new(),
                },
                Item::Assistant {
                    id: format!("t{n}-1"),
                    markdown: format!("Answer {n}.\n\n- one point of it\n- another point of it"),
                },
            ]
        })
        .collect()
}

fn rig(cx: &mut TestAppContext) -> Rig<'_> {
    cx.update(|cx| {
        gpui_kit::init(cx);
        aurora_theme::init(cx, aurora_theme::Appearance::Dark);
    });
    let mut view = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let transcript = cx.new(|cx| TranscriptView::new(window, cx));
        view = Some(transcript.clone());
        Root::new(transcript, window, cx)
    });
    cx.simulate_resize(size(px(820.), px(900.)));
    let mut rig = Rig {
        cx,
        view: view.expect("a view"),
    };
    rig.show("long", turns(true));
    rig
}

impl Rig<'_> {
    fn frames(&mut self, many: usize) {
        for _ in 0..many {
            self.cx.update(|window, cx| window.render_frame(cx));
            self.cx.run_until_parked();
        }
    }

    fn show(&mut self, chat: &str, items: Vec<Item>) {
        let view = self.view.clone();
        let chat = chat.to_string();
        self.cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.show(
                    Transcript {
                        chat_id: chat,
                        title: "Long".into(),
                        items,
                    },
                    cx,
                )
            })
        });
        std::thread::sleep(Duration::from_millis(16)); // theme-exempt: a test frame
        self.frames(4);
    }

    /// The turns whose answer is on screen, and that something is drawn down to
    /// the bottom of the view and from its top.
    #[track_caller]
    fn on_screen(&mut self, what: &str) -> Vec<usize> {
        let list = self.cx.debug_bounds("chat-list").expect("the list");
        let found: Vec<(usize, Bounds<Pixels>)> = self
            .view
            .read_with(self.cx, |view, _| view.row_tops())
            .into_iter()
            .filter_map(|(key, _)| {
                let turn: usize = key.strip_prefix("r:t")?.strip_suffix("-1")?.parse().ok()?;
                let name: &'static str = Box::leak(format!("prose-t{turn}-1").into_boxed_str());
                Some((turn, self.cx.debug_bounds(name)?))
            })
            .filter(|(_, at)| at.bottom() > list.top() && at.top() < list.bottom())
            .collect();
        assert!(!found.is_empty(), "{what}: nothing on screen");
        let top = found.iter().map(|(_, at)| at.top()).fold(list.bottom(), Pixels::min);
        let bottom = found.iter().map(|(_, at)| at.bottom()).fold(list.top(), Pixels::max);
        // One turn is under 200 tall: more room than that is a blank.
        assert!(
            top - list.top() < px(200.) && list.bottom() - bottom < px(200.),
            "{what}: blank from {:?} to {top:?} or from {bottom:?} to {:?}",
            list.top(),
            list.bottom()
        );
        found.into_iter().map(|(turn, _)| turn).collect()
    }

    fn wheel(&mut self, by: f32) {
        let at = point(px(400.), px(400.));
        self.cx.simulate_mouse_move(at, None, Modifiers::default());
        self.cx.simulate_event(ScrollEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.), px(-by))),
            ..Default::default()
        });
        self.frames(2);
    }

    /// Wheel until turn `to` shows, checking every step on the way: never a
    /// blank, never a jump past a turn or back.
    fn wheel_to(&mut self, to: usize, by: f32) {
        let mut last = self.on_screen("before the wheel");
        for step in 0..600 {
            if last.contains(&to) {
                return;
            }
            self.wheel(by);
            let now = self.on_screen(&format!("wheel step {step} by {by}"));
            let (was, is) = (last.iter().min().unwrap(), now.iter().min().unwrap());
            let went = *is as i64 - *was as i64;
            assert!(
                went.signum() != -(by.signum() as i64) && went.abs() <= 8,
                "step {step} by {by}: from turn {was} to {is}"
            );
            last = now;
        }
        panic!("turn {to} never came, at {last:?}");
    }

    /// Press the bar's track `y` down the view: the chat goes to that share of
    /// its length. (The test window does not give the thumb to a drag; that is
    /// looked at in a real one.)
    fn press_bar(&mut self, y: f32) {
        let list = self.cx.debug_bounds("chat-list").expect("the list");
        let at = point(list.right() - px(4.), px(y));
        self.cx.simulate_mouse_move(at, None, Modifiers::default());
        self.frames(2);
        self.cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
        self.cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
        self.frames(4);
    }

    fn click_in_chat(&mut self) {
        let at = point(px(8.), px(450.));
        self.cx.simulate_click(at, Modifiers::default());
        self.frames(2);
    }

    fn press(&mut self, key: &str) {
        self.cx.simulate_keystrokes(key);
        self.frames(3);
    }
}

#[gpui_kit::test]
fn the_end_of_a_long_chat_is_on_screen(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    for (chat, timed) in [("timed", true), ("untimed", false)] {
        rig.show(chat, turns(timed));
        assert!(rig.on_screen(chat).contains(&399));
    }
}

#[gpui_kit::test]
fn the_wheel_reaches_the_first_line_and_comes_back(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.wheel_to(0, -600.);
    rig.wheel(-5000.);
    assert!(rig.on_screen("at the top").contains(&0));
    let question = rig.cx.debug_bounds("user-t0-user").expect("the first question");
    assert!(question.top() >= rig.cx.debug_bounds("chat-list").unwrap().top());
    rig.wheel_to(399, 600.);
}

#[gpui_kit::test]
fn the_bar_reaches_both_ends_and_the_place_is_kept(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    // Near the top of the track is near the first turn, however much of the
    // chat has been drawn; the middle is the middle.
    rig.press_bar(20.);
    let first = rig.on_screen("top of the bar");
    assert!(first.iter().all(|turn| *turn < 40), "{first:?}");
    rig.press_bar(450.);
    let middle = rig.on_screen("middle of the bar");
    assert!(middle.iter().all(|turn| (150..250).contains(turn)), "{middle:?}");
    rig.press_bar(897.);
    assert!(rig.on_screen("end of the bar").contains(&399), "{:?}", rig.on_screen("down"));

    // Somewhere in the middle, another chat and back.
    for _ in 0..12 {
        rig.wheel(-600.);
    }
    let before = rig.on_screen("in the middle");
    rig.show("other", vec![Item::Assistant { id: "o-1".into(), markdown: "Another chat.".into() }]);
    rig.show("long", turns(true));
    assert_eq!(rig.on_screen("back again"), before, "the place was lost");
}

#[gpui_kit::test]
fn the_keys_move_the_chat_only_when_it_has_the_keyboard(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    let at_end = rig.on_screen("opened");
    rig.press("pageup");
    assert_eq!(rig.on_screen("no focus"), at_end, "keys pressed elsewhere moved the chat");

    rig.click_in_chat();
    rig.press("pageup");
    let up = rig.on_screen("page up");
    assert!(up.iter().max() < at_end.iter().max(), "{up:?} after {at_end:?}");
    // Up by a page is the reader going up: the question comes back.
    let shown = rig.view.read_with(rig.cx, |view, _| view.pin_showing());
    let question_in_view = up.iter().any(|turn| {
        let name: &'static str = Box::leak(format!("user-t{turn}-user").into_boxed_str());
        rig.cx.debug_bounds(name).is_some()
    });
    assert!(shown || question_in_view);
    rig.press("pagedown");
    assert_eq!(rig.on_screen("page down"), at_end);

    rig.press("home");
    assert!(rig.on_screen("home").contains(&0));
    rig.press("end");
    assert!(rig.on_screen("end").contains(&399));

    // Page by page to the top, nothing blank and nothing skipped.
    let mut last = rig.on_screen("paging");
    for step in 0..400 {
        if last.contains(&0) {
            return;
        }
        rig.press("pageup");
        let now = rig.on_screen(&format!("page {step}"));
        let (was, is) = (*last.iter().min().unwrap(), *now.iter().min().unwrap());
        assert!(is < was && was - is <= 9, "page {step}: from turn {was} to {is}");
        last = now;
    }
    panic!("never reached the top");
}
