//! The mouse wheel on the chat page, read from every frame GPUI drew. A notch
//! lands softly, as inside a work card; the list took it in one jump, so one
//! wheel felt two ways (Alvan's recording, 2026-12-31: 90, 90, 270, 0, 180
//! pixels a frame on the page, 40, 27, 27, 6, 2, 1 in a card).

use std::sync::Arc;
use std::time::Duration;

use aurora_chat_model::{ChatEvent, Item, ToolCall, ToolStatus, Transcript};
use aurora_transcript::{Options, TextPace, TranscriptView};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    point, px, size, AppContext as _, Entity, Modifiers, Pixels, Point, ScrollDelta, ScrollEvent,
    TestAppContext, VisualTestContext,
};

const CHAT: &str = "test";
/// One notch of a mouse wheel on Windows: three lines of twenty pixels.
const NOTCH: f32 = 60.0;

struct Rig<'a> {
    cx: &'a mut VisualTestContext,
    view: Entity<TranscriptView>,
}

fn rig(cx: &mut TestAppContext) -> Rig<'_> {
    cx.update(|cx| {
        gpui_kit::init(cx);
        aurora_theme::init(cx, aurora_theme::Appearance::Dark);
    });
    let mut view = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let transcript = cx.new(|cx| {
            let mut view = TranscriptView::new(window, cx);
            view.set_options(Options { text_pace: TextPace::Instant, ..Options::default() }, cx);
            view
        });
        view = Some(transcript.clone());
        Root::new(transcript, window, cx)
    });
    cx.simulate_resize(size(px(820.), px(860.)));
    let mut rig = Rig { cx, view: view.expect("a view") };
    rig.frames(2);
    rig
}

fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

impl Rig<'_> {
    fn frame(&mut self) {
        let frame = Duration::from_millis(16);
        std::thread::sleep(frame);
        self.cx.executor().advance_clock(frame);
        self.cx.update(|window, cx| window.render_frame(cx));
        self.cx.run_until_parked();
    }

    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.frame();
        }
    }

    fn show(&mut self, items: Vec<Item>) {
        let view = self.view.clone();
        self.cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.show(Transcript { chat_id: CHAT.into(), title: "Test".into(), items }, cx)
            })
        });
        self.frames(40);
    }

    fn send(&mut self, events: Vec<ChatEvent>) {
        let view = self.view.clone();
        self.cx.update(|_, cx| view.update(cx, |view, cx| events.iter().for_each(|event| view.apply(event, cx))));
    }

    fn y(&mut self, selector: &str) -> f32 {
        let at = self.cx.debug_bounds(leak(selector.to_string()));
        f32::from(at.unwrap_or_else(|| panic!("{selector} is not drawn")).top())
    }

    fn end(&mut self, selector: &str) -> f32 {
        let at = self.cx.debug_bounds(leak(selector.to_string()));
        f32::from(at.unwrap_or_else(|| panic!("{selector} is not drawn")).bottom())
    }

    fn is_drawn(&mut self, selector: &str) -> bool {
        self.cx.debug_bounds(leak(selector.to_string())).is_some()
    }

    /// The wheel of a mouse, in notches: up reads back, toward the older.
    fn notch(&mut self, at: Point<Pixels>, up: f32) {
        self.cx.simulate_mouse_move(at, None, Modifiers::default());
        self.cx.simulate_event(ScrollEvent {
            position: at,
            delta: ScrollDelta::Lines(point(0., up * 3.)),
            ..Default::default()
        });
    }

    /// A touchpad: its own small moves, in pixels.
    fn touchpad(&mut self, at: Point<Pixels>, up: f32) {
        self.cx.simulate_mouse_move(at, None, Modifiers::default());
        self.cx.simulate_event(ScrollEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.), px(up))),
            ..Default::default()
        });
    }

    /// Where a row is in each of the next frames.
    fn watch(&mut self, selector: &str, frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|_| {
                self.frame();
                self.y(selector)
            })
            .collect()
    }
}

fn user(id: &str) -> Item {
    Item::User {
        id: id.into(),
        text: "A question".into(),
        started_at: Some(1),
        ended_at: Some(2_000),
        pictures: Vec::new(),
    }
}

fn reply(id: &str, paragraphs: usize) -> Item {
    Item::Assistant {
        id: id.into(),
        markdown: (0..paragraphs).map(|n| format!("Paragraph {n} of the answer.")).collect::<Vec<_>>().join("\n\n"),
    }
}

fn tool(id: &str) -> Item {
    Item::Tool {
        id: id.into(),
        name: "file_read".into(),
        summary: String::new(),
        status: ToolStatus::Done,
        call: Arc::new(ToolCall {
            tool: "file_read".into(),
            args: format!("{{\"path\": \"src/{id}.rs\"}}").into(),
            args_complete: true,
            result: Some("one line".into()),
            ..ToolCall::default()
        }),
    }
}

/// A chat of many turns, read to its end.
fn long() -> Vec<Item> {
    (0..30).flat_map(|n| [user(&format!("q{n}")), reply(&format!("r{n}"), 12)]).collect()
}

const OVER: Point<Pixels> = point(px(400.), px(300.));
/// The last answer of `long`, which is in view at the end and a notch above it.
const LAST: &str = "prose-r29";

/// One way, softly: never back, the first of it at once, no jump, and the whole
/// of it on the screen's own pixels.
#[track_caller]
fn one_soft_way(from: f32, way: &[f32], by: f32, scale: f32) {
    let towards = by.signum();
    let mut before = from;
    for (frame, now) in way.iter().enumerate() {
        assert!((now - before) * towards >= -0.01, "frame {frame}: it went back, {before} -> {now}: {way:?}");
        let device = now * scale;
        assert!((device - device.round()).abs() < 0.05, "frame {frame}: {now} is between two pixels at {scale}");
        before = *now;
    }
    let there = way[way.len() - 1];
    assert!((there - from - by).abs() < 0.7, "it went {} and not {by}: {way:?}", there - from);
    assert!((way[0] - from) * towards > 0.5, "nothing moved in the first frame: {way:?}");
    let mut steps: Vec<f32> = std::iter::once(from).chain(way.iter().copied()).collect::<Vec<_>>().windows(2).map(|two| (two[1] - two[0]).abs()).collect();
    let moving = steps.iter().filter(|step| **step > 0.01).count();
    assert!(moving >= 5, "it arrived in {moving} frames, a jump: {way:?}");
    steps.sort_by(f32::total_cmp);
    let most = steps[steps.len() - 1];
    assert!(most < by.abs() * 0.5, "a step of {most} on a way of {by}: {way:?}");
}

#[gpui_kit::test]
fn a_notch_of_the_wheel_lands_softly_at_each_scale(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    for scale in [1.0_f32, 1.25, 1.5] {
        rig.cx.simulate_scale_factor_change(scale);
        rig.show(long());
        let from = rig.y(LAST);
        rig.notch(OVER, 1.0);
        let way = rig.watch(LAST, 40);
        one_soft_way(from, &way, NOTCH, scale);
        // And back to the end, the same way.
        rig.notch(OVER, -1.0);
        let back = rig.watch(LAST, 40);
        one_soft_way(way[way.len() - 1], &back, -NOTCH, scale);
        assert!((back[back.len() - 1] - from).abs() < 0.7, "{scale}: it ended at {}, not where it began, {from}", back[back.len() - 1]);
    }
}

#[gpui_kit::test]
fn notches_add_up_and_a_turn_the_other_way_drops_the_rest(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.show(long());
    let from = rig.y(LAST);
    // Three notches in three frames.
    for _ in 0..3 {
        rig.notch(OVER, 1.0);
        rig.frame();
    }
    let way = rig.watch(LAST, 50);
    assert!(way.windows(2).all(|two| two[1] >= two[0] - 0.01), "it went back: {way:?}");
    assert!((way[way.len() - 1] - from - NOTCH * 3.0).abs() < 0.7, "three notches went {}", way[way.len() - 1] - from);

    // Half way through a notch, one the other way: from where the page is, a
    // notch back, and never above where the turn began.
    let from = rig.y(LAST);
    rig.notch(OVER, 1.0);
    rig.frames(3);
    let turned = rig.y(LAST);
    assert!(turned > from + 1.0 && turned < from + NOTCH - 1.0, "it was not half way: {from} -> {turned}");
    rig.notch(OVER, -1.0);
    let back = rig.watch(LAST, 50);
    assert!(back.iter().all(|y| *y <= turned + 0.01), "it went on the old way after the turn: {back:?}");
    // A notch back from where the page was. The frame that was drawn next had
    // its step of the old way already, so that much is still in it.
    let short = back[back.len() - 1] - (turned - NOTCH);
    assert!((-0.7..12.0).contains(&short), "it ended at {}, a notch back from {turned}", back[back.len() - 1]);
}

#[gpui_kit::test]
fn back_at_the_end_the_chat_is_followed_again_and_no_arrow_shows(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.show(long());
    let from = rig.y(LAST);
    rig.notch(OVER, 2.0);
    rig.frames(40);
    assert!(rig.is_drawn("latest-jump"), "two notches up: no arrow to the newest");
    rig.notch(OVER, -2.0);
    for frame in 0..40 {
        rig.frame();
        // From the frame the page is back at the end, no arrow.
        if (rig.y(LAST) - from).abs() < 0.7 {
            assert!(!rig.is_drawn("latest-jump"), "frame {frame}: the arrow, with the page at the end of the chat");
        }
    }
    assert!((rig.y(LAST) - from).abs() < 0.7, "it did not come back to the end");
    // Further on there is nothing: no move, no arrow.
    rig.notch(OVER, -3.0);
    let still = rig.watch(LAST, 20);
    assert!(still.iter().all(|y| (y - from).abs() < 0.7), "it moved past the end: {still:?}");
    assert!(!rig.is_drawn("latest-jump"));
    // What is written now is followed.
    rig.send(vec![
        ChatEvent::TurnStarted { chat_id: CHAT.into(), turn_id: "t".into(), started_at: 1 },
        ChatEvent::ItemUpsert { chat_id: CHAT.into(), item: user("new") },
        ChatEvent::ItemUpsert { chat_id: CHAT.into(), item: reply("newer", 30) },
        ChatEvent::TurnFinished { chat_id: CHAT.into(), turn_id: "t".into() },
    ]);
    rig.frames(120);
    assert!(!rig.is_drawn("latest-jump"), "the new answer was not followed: the arrow shows");
}

#[gpui_kit::test]
fn a_touchpad_moves_the_page_at_once(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.show(long());
    let from = rig.y(LAST);
    rig.touchpad(OVER, NOTCH);
    rig.frame();
    assert!((rig.y(LAST) - from - NOTCH).abs() < 0.7, "the first frame is at {}, not a whole {NOTCH} from {from}", rig.y(LAST));
    // And it ends a notch of the wheel that was under way.
    rig.notch(OVER, 1.0);
    rig.frames(2);
    rig.touchpad(OVER, -10.0);
    rig.frame();
    let stopped = rig.y(LAST);
    let after = rig.watch(LAST, 20);
    assert!(after.iter().all(|y| (y - stopped).abs() < 0.01), "the wheel's way went on under the touchpad: {after:?}");
}

/// Inside a card the wheel is the card's while its rows can move; the page takes
/// it from the card's first row on.
#[gpui_kit::test]
fn a_card_takes_the_wheel_before_the_page(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    let mut items = long();
    items.push(user("u"));
    items.extend((0..30).map(|n| tool(&format!("s{n}"))));
    items.push(reply("end", 1));
    rig.show(items);
    let head = rig.cx.debug_bounds("card-head-tools-s0").expect("the card").center();
    rig.cx.simulate_click(head, Modifiers::default());
    rig.frames(60);
    let body = rig.cx.debug_bounds("card-body-tools-s0").expect("the open card");
    // The part of the open card that is in the window.
    let inside = body.origin + point(px(6.), px(20.));
    assert!(f32::from(inside.y) < rig.end("chat-list"), "the card is below the window");
    let (page, row) = (rig.y("card-head-tools-s0"), rig.y("step-s20"));
    // On through the card's rows: the page stands.
    rig.notch(inside, -2.0);
    rig.frames(40);
    assert!(rig.y("step-s20") < row - 1.0, "the card's rows did not move");
    assert_eq!(rig.y("card-head-tools-s0"), page, "the page moved with the card's rows");
    // Back past the card's first row: now it is the page's, softly.
    rig.notch(inside, 2.0);
    rig.frames(40);
    assert_eq!(rig.y("card-head-tools-s0"), page, "the page moved before the card was at its start");
    let from = rig.y("card-head-tools-s0");
    rig.notch(inside, 1.0);
    let way = rig.watch("card-head-tools-s0", 40);
    // (A page held by a click may stand between two pixels, so only its way is
    // asked about here.)
    assert!(way.windows(2).all(|two| two[1] >= two[0] - 0.01), "the page went back: {way:?}");
    assert!((way[way.len() - 1] - from - NOTCH).abs() < 0.7, "the page went {}, not a notch", way[way.len() - 1] - from);
    let moving = way.windows(2).filter(|two| two[1] - two[0] > 0.01).count();
    assert!(moving >= 4, "the page took the notch in {moving} frames, a jump: {way:?}");
}
