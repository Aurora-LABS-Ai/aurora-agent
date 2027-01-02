//! Where a sent message goes, read from every frame GPUI drew (Alvan,
//! 2026-12-29: his follow-up landed at the bottom, over an answer still filling
//! the view, and each line of the reply then pushed the page).

use std::sync::Arc;
use std::time::Duration;

use aurora_chat_model::{ChatEvent, EventKind, Item, ToolCall, ToolStatus, Transcript};
use aurora_transcript::{Options, TextPace, TranscriptView};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    point, px, size, AppContext as _, Entity, Modifiers, ScrollDelta, ScrollEvent, TestAppContext,
    VisualTestContext,
};

const CHAT: &str = "test";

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
            view.set_options(Options { text_pace: TextPace::Instant, smooth_tools: true, ..Options::default() }, cx);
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
        let frame = Duration::from_millis(16); // theme-exempt: a test frame
        std::thread::sleep(frame);
        // The Kit's animations go by the test's own clock.
        self.cx.executor().advance_clock(frame);
        self.cx.update(|window, cx| window.render_frame(cx));
        self.cx.run_until_parked();
    }

    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.frame();
        }
    }

    fn with(&mut self, change: impl FnOnce(&mut TranscriptView, &mut gpui_kit::Context<TranscriptView>)) {
        let view = self.view.clone();
        self.cx.update(|_, cx| view.update(cx, change));
    }

    fn show(&mut self, items: Vec<Item>) {
        self.with(|view, cx| {
            view.show(Transcript { chat_id: CHAT.into(), title: "Test".into(), items }, cx)
        });
        self.frames(40);
    }

    fn send(&mut self, events: Vec<ChatEvent>) {
        self.with(|view, cx| events.iter().for_each(|event| view.apply(event, cx)));
    }

    fn ask(&mut self, text: &str) {
        let text = text.to_string();
        self.with(|view, cx| view.ask(CHAT, text, Vec::new(), Vec::new(), cx));
    }

    fn y(&mut self, selector: &str) -> Option<f32> {
        self.cx.debug_bounds(leak(selector.to_string())).map(|at| f32::from(at.top()))
    }

    fn end(&mut self, selector: &str) -> f32 {
        let at = self.cx.debug_bounds(leak(selector.to_string()));
        f32::from(at.unwrap_or_else(|| panic!("{selector} is not drawn")).bottom())
    }

    fn end_of(&mut self, selector: &str) -> Option<f32> {
        self.cx.debug_bounds(leak(selector.to_string())).map(|at| f32::from(at.bottom()))
    }

    fn view(&mut self) -> (f32, f32) {
        let at = self.cx.debug_bounds("chat-list").expect("the list");
        (f32::from(at.top()), f32::from(at.bottom()))
    }

    fn pinned(&mut self) -> bool {
        let view = self.view.clone();
        self.cx.update(|_, cx| view.read(cx).pin_showing())
    }

    /// Positive reads toward the newest.
    fn wheel(&mut self, by: f32) {
        let at = point(px(400.), px(300.));
        self.cx.simulate_mouse_move(at, None, Modifiers::default());
        self.cx.simulate_event(ScrollEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.), px(-by))),
            ..Default::default()
        });
    }

    /// Where a message is in each of the next frames.
    fn watch(&mut self, selector: &str, frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|frame| {
                self.frame();
                self.y(selector).unwrap_or_else(|| panic!("frame {frame}: {selector} is not drawn"))
            })
            .collect()
    }
}

fn user(id: &str, text: &str, ended: bool) -> Item {
    Item::User {
        id: id.into(),
        text: text.into(),
        started_at: Some(1),
        ended_at: ended.then_some(2_000),
        pictures: Vec::new(),
    }
}

fn reply(id: &str, paragraphs: usize) -> Item {
    Item::Assistant {
        id: id.into(),
        markdown: (0..paragraphs).map(|n| format!("Paragraph {n} of the answer.")).collect::<Vec<_>>().join("\n\n"),
    }
}

fn step(n: usize) -> Item {
    Item::Tool {
        id: format!("s{n}"),
        name: "file_read".into(),
        summary: String::new(),
        status: ToolStatus::Done,
        call: Arc::new(ToolCall {
            tool: "file_read".into(),
            args: format!("{{\"path\": \"src/s{n}.rs\"}}").into(),
            args_complete: true,
            result: Some("one line".into()),
            ..ToolCall::default()
        }),
    }
}

fn upsert(item: Item) -> ChatEvent {
    ChatEvent::ItemUpsert { chat_id: CHAT.into(), item }
}

fn started() -> ChatEvent {
    ChatEvent::TurnStarted { chat_id: CHAT.into(), turn_id: "t".into(), started_at: 1 }
}

fn finished() -> ChatEvent {
    ChatEvent::TurnFinished { chat_id: CHAT.into(), turn_id: "t".into() }
}

/// A chat whose last answer fills the view.
fn earlier() -> Vec<Item> {
    vec![user("a", "First question", true), reply("ra", 10), user("b", "Second question", true), reply("rb", 40)]
}

/// Up only, softly at both ends, and never far in one frame.
#[track_caller]
fn one_move(way: &[f32]) {
    assert!(way.windows(2).all(|two| two[1] <= two[0] + 0.7), "it turned round: {way:?}");
    let steps: Vec<f32> = way.windows(2).map(|two| two[0] - two[1]).collect();
    let far = way[0] - way[way.len() - 1];
    let most = steps.iter().cloned().fold(0.0, f32::max);
    assert!(most < far * 0.3, "a jump of {most} on a way of {far}: {way:?}");
}

#[gpui_kit::test]
fn a_follow_up_is_shown_at_once_and_carried_to_the_top_in_one_move(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.show(earlier());
    let (top, bottom) = rig.view();
    rig.ask("And now?");
    rig.frame();
    let first = rig.y("user-sending").expect("it is in the chat before the engine answers");
    assert!(first > bottom - 200.0, "it starts at the message box, not at {first}");
    let way = rig.watch("user-sending", 70);
    one_move(&way);
    let there = way[way.len() - 1];
    assert!(there - top < 60.0, "it stands at {there}, the view begins at {top}");
    assert!(rig.y("prose-rb").is_none(), "the answer before it is out of view");
    assert!(rig.y("latest-jump").is_none(), "the room under it is nothing to go to");

    // The engine takes it: the same row, in the same place.
    rig.send(vec![started(), upsert(user("c", "And now?", false))]);
    assert_eq!(rig.watch("user-c", 5), vec![there; 5]);
    assert!(rig.y("user-sending").is_none());

    // The reply is written into the room under it, and nothing moves.
    for paragraphs in 1..=12 {
        rig.send(vec![upsert(reply("rc", paragraphs))]);
        let now = rig.watch("user-c", 3);
        assert!(now.iter().all(|y| (y - there).abs() < 0.7), "paragraph {paragraphs}: {now:?}, not {there}");
    }
    rig.send(vec![finished()]);
    let after = rig.watch("user-c", 30);
    assert!(after.iter().all(|y| (y - there).abs() < 0.7), "the end moved it: {after:?}");
}

/// Seen on a film of the real window: the pinned copy of the question before it
/// lay over the new one as it arrived. With work cards and without.
#[gpui_kit::test]
fn the_question_before_leaves_as_the_new_one_sets_off(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    for cards in [false, true] {
        rig.with(|view, cx| {
            let options = Options {
                text_pace: TextPace::Instant,
                work_cards: cards,
                sticky_user: true,
                ..Options::default()
            };
            view.set_options(options, cx);
        });
        rig.show(vec![user("x", "Another", true), reply("rx", 1)]);
        rig.with(|view, cx| {
            view.show(Transcript { chat_id: "between".into(), title: "B".into(), items: Vec::new() }, cx)
        });
        rig.show(earlier());
        // Up a little and it is pinned.
        rig.wheel(-60.0);
        rig.frames(25);
        let pinned = rig.y("pinned-question");
        assert!(pinned.is_some_and(|y| y > -2.0), "cards {cards}: nothing is pinned ({pinned:?})");
        rig.ask("And now?");
        rig.frames(24);
        // Slid out over the edge, or not drawn at all.
        let old = rig.end_of("pinned-question");
        assert!(old.is_none_or(|end| end < 6.0), "cards {cards}: the old question still ends at {old:?}");
        rig.frames(50);
        let new = rig.y("user-sending").expect("the new question");
        assert!(rig.end_of("pinned-question").is_none_or(|end| end <= new), "cards {cards}: it is covered");
        rig.with(|view, cx| view.unask(cx));
    }
}

#[gpui_kit::test]
fn once_the_reply_fills_the_view_its_end_is_followed_without_a_step(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.show(earlier());
    rig.ask("And now?");
    rig.frames(70);
    rig.send(vec![started(), upsert(user("c", "And now?", false))]);
    let (_, bottom) = rig.view();
    let mut last: Option<f32> = None;
    for paragraphs in 1..=60 {
        rig.send(vec![upsert(reply("rc", paragraphs))]);
        for _ in 0..4 {
            rig.frame();
            let now = rig.y("prose-rc").expect("the reply is in view");
            if let Some(last) = last {
                assert!(now <= last + 0.7, "paragraph {paragraphs}: it went back, {last} -> {now}");
                assert!(last - now < 16.0, "paragraph {paragraphs}: a step of {}", last - now);
            }
            last = Some(now);
        }
    }
    rig.frames(40);
    let end = rig.end("prose-rc");
    assert!(end <= bottom && bottom - end < 60.0, "its end is at {end}, the view's at {bottom}");
}

#[gpui_kit::test]
fn a_refused_message_leaves_the_chat_as_it_was(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.show(earlier());
    let was = rig.end("prose-rb");
    rig.ask("And now?");
    rig.frames(10);
    rig.with(|view, cx| view.unask(cx));
    rig.frames(5);
    assert!(rig.y("user-sending").is_none());
    assert_eq!(rig.end("prose-rb"), was);
    // And the next one goes as any other.
    rig.ask("Again");
    rig.frame();
    one_move(&rig.watch("user-sending", 70));
}

#[gpui_kit::test]
fn a_failed_reply_keeps_its_error_above_the_next_message(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.show(vec![user("a", "First question", true)]);
    rig.send(vec![started(), upsert(user("b", "Second", false)), upsert(user("b", "Second", true))]);
    rig.send(vec![ChatEvent::TurnFailed { chat_id: CHAT.into(), turn_id: "t".into(), error: "no answer".into() }]);
    rig.frames(3);
    assert!(rig.y("turn-error").is_some() || rig.y("user-b").is_some());
    rig.ask("Try once more");
    rig.with(|view, cx| view.unask(cx));
    rig.frames(3);
    rig.ask("Try once more");
    rig.frames(60);
    rig.send(vec![started(), upsert(user("c", "Try once more", false)), upsert(reply("rc", 2))]);
    rig.frames(30);
    let rows: Vec<String> = {
        let view = rig.view.clone();
        rig.cx.update(|_, cx| view.read(cx).row_keys())
    };
    let at = |id: &str| rows.iter().position(|row| row == id).unwrap_or_else(|| panic!("no {id} in {rows:?}"));
    let failed: Vec<usize> = rows.iter().enumerate().filter(|(_, row)| row.starts_with("r:failed")).map(|(at, _)| at).collect();
    assert_eq!(failed.len(), 1, "{rows:?}");
    assert!(at("u:b") < failed[0] && failed[0] < at("u:c"), "{rows:?}");
}

/// Aurora was closed in the middle of the last turn: it has no end. The next
/// message is a question of its own, not one more line in that turn.
#[gpui_kit::test]
fn after_a_turn_that_broke_off_a_message_opens_its_own(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.show(vec![user("a", "First question", true), reply("ra", 2), user("b", "Second", false), reply("rb", 30)]);
    rig.ask("And now?");
    rig.frames(70);
    let (top, _) = rig.view();
    let there = rig.y("user-sending").expect("the question");
    assert!(there - top < 60.0, "{there} from {top}");
    let view = rig.view.clone();
    let rows = rig.cx.update(|_, cx| view.read(cx).row_keys());
    assert!(rows.contains(&"u:sending".to_string()), "{rows:?}");
}

/// The page is thrown to the end by nothing but the person's own message.
#[gpui_kit::test]
fn a_turn_something_else_starts_leaves_the_reader_where_they_are(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.show(earlier());
    rig.wheel(-900.0);
    rig.frames(30);
    let was = rig.y("prose-rb").expect("reading the last answer");
    let ending = Item::Event {
        id: "e".into(),
        kind: EventKind::BackgroundEnded,
        title: "Finished pnpm build".into(),
        text: "Finished pnpm build".into(),
    };
    let pins = {
        let view = rig.view.clone();
        rig.cx.update(|_, cx| view.read(cx).pin_changes())
    };
    rig.send(vec![started(), upsert(ending), upsert(reply("re", 6))]);
    assert_eq!(rig.watch("prose-rb", 20), vec![was; 20]);
    rig.send(vec![finished()]);
    assert_eq!(rig.watch("prose-rb", 20), vec![was; 20]);
    let view = rig.view.clone();
    assert_eq!(rig.cx.update(|_, cx| view.read(cx).pin_changes()), pins, "the old question came or went");
}

#[gpui_kit::test]
fn the_reader_scrolling_takes_the_page_at_once(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.show(earlier());
    rig.ask("And now?");
    rig.frames(8);
    rig.wheel(-120.0);
    rig.frames(2);
    let held = rig.y("prose-rb").expect("the answer before");
    assert_eq!(rig.watch("prose-rb", 20), vec![held; 20], "it went on by itself");
    // Back at the end it is taken up again.
    for _ in 0..12 {
        rig.wheel(200.0);
        rig.frame();
    }
    rig.frames(60);
    let (top, _) = rig.view();
    let there = rig.y("user-sending").expect("the question");
    assert!(there - top < 60.0, "{there} from {top}");
}

/// Nothing is below: the page does not move at all. It went out into the room
/// kept under the question, a whole empty view, and sprang back, each time
/// (Alvan's recording, 2026-12-30).
#[gpui_kit::test]
fn the_wheel_stops_where_the_chat_ends(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.show(earlier());
    rig.ask("And now?");
    rig.send(vec![started(), upsert(user("c", "And now?", false)), upsert(step(1)), upsert(step(2))]);
    rig.frames(80);
    let there = rig.y("user-c").expect("the question");
    for by in [120.0, 900.0, 3000.0] {
        // Several in one frame, as a fast wheel sends them.
        rig.wheel(by);
        rig.wheel(by);
        assert_eq!(rig.watch("user-c", 12), vec![there; 12], "after {by}");
        // A step that arrives then moves nothing either.
        rig.send(vec![upsert(step(3 + by as usize))]);
        assert_eq!(rig.watch("user-c", 12), vec![there; 12], "a step after {by}");
    }

    // Up is the reader's, and back down it stops at the same place.
    rig.wheel(-200.0);
    rig.frames(4);
    assert!(rig.y("user-c").is_none_or(|y| y > there + 150.0));
    let mut lowest = f32::INFINITY;
    for _ in 0..8 {
        rig.wheel(400.0);
        for y in rig.watch("user-c", 6) {
            lowest = lowest.min(y);
        }
    }
    assert!((lowest - there).abs() <= 1.0, "it went to {lowest}, past {there}");
    rig.frames(40);
    assert!((rig.y("user-c").expect("the question") - there).abs() <= 1.0);
}

/// The card folds as the turn ends: what is left is short, and the question
/// that went out above it stays out until the reader scrolls up (Alvan,
/// 2027-01-02: it "shouldn't pop up again unless I scroll up").
#[gpui_kit::test]
fn a_folding_card_leaves_the_question_away_until_the_reader_scrolls_up(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.show(earlier());
    rig.ask("Do it");
    rig.frames(70);
    let mut events = vec![started(), upsert(user("c", "Do it", false))];
    events.extend((0..40).map(|n| upsert(step(n))));
    rig.send(events);
    rig.frames(200);
    rig.send(vec![upsert(reply("rc", 2)), upsert(user("c", "Do it", true)), finished()]);
    let top = rig.view().0;
    let mut seen = Vec::new();
    for _ in 0..70 {
        rig.frame();
        // A slow frame of the fold can bring the page a little past the line: its
        // room shows then, never the question.
        if rig.end_of("away-c").is_none() {
            seen.extend(rig.end_of("user-c").map(|end| end - top).filter(|shows| *shows > 1.0));
        }
        assert!(!rig.pinned(), "its copy came over the reply");
    }
    assert!(seen.is_empty(), "the question came back by itself: {seen:?}");
    assert!(rig.end_of("user-c").is_none_or(|end| end - top <= 1.0), "its room stands there");
    assert!(rig.y("prose-rc").is_some_and(|reply| reply > top), "the reply is in view");

    rig.wheel(-60.0);
    rig.frames(30);
    let shown = rig.pinned() || rig.end_of("user-c").is_some_and(|end| end > top);
    assert!(shown && rig.end_of("away-c").is_none(), "scrolling up brings it back");
}

#[gpui_kit::test]
fn coming_back_to_a_chat_finds_the_question_where_it_was(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.show(earlier());
    rig.ask("And now?");
    rig.send(vec![started(), upsert(user("c", "And now?", false)), upsert(reply("rc", 3)), finished()]);
    rig.frames(80);
    let there = rig.y("user-c").expect("the question");
    rig.with(|view, cx| {
        let items = vec![user("x", "Elsewhere", true), reply("rx", 3)];
        view.show(Transcript { chat_id: "other".into(), title: "Other".into(), items }, cx)
    });
    rig.frames(5);
    let mut items = earlier();
    items.extend([user("c", "And now?", true), reply("rc", 3)]);
    rig.show(items);
    assert_eq!(rig.y("user-c"), Some(there));
}

/// Turn the wheel at the end of the chat: on, on again, and up and back. From
/// the last turn on, the arrow to the newest is in no frame.
#[track_caller]
fn the_wheel_brings_no_arrow(rig: &mut Rig<'_>, what: &str) {
    let ways = [
        ("on", vec![120.0]),
        ("on again", vec![120.0, 120.0]),
        ("up and back", vec![-120.0, 240.0]),
        // One notch of a mouse wheel each way, as in his recording.
        ("a notch up and a notch back", vec![-60.0, 60.0]),
    ];
    for (name, turns) in ways {
        let (last, before) = turns.split_last().expect("a turn");
        for by in before {
            rig.wheel(*by);
            rig.frames(12);
        }
        rig.wheel(*last);
        for frame in 0..30 {
            rig.frame();
            assert!(rig.y("latest-jump").is_none(), "{what}, the wheel {name}: the arrow is there in frame {frame}");
        }
    }
}

/// The arrow to the newest is for something out of view. At the end of what is
/// written it came with a turn of the wheel (Alvan, 2026-12-31).
#[gpui_kit::test]
fn at_the_end_of_the_chat_the_wheel_brings_no_arrow(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    // His screen: sizes are fractions of a pixel there.
    rig.cx.simulate_scale_factor_change(1.5);
    rig.show(earlier());
    the_wheel_brings_no_arrow(&mut rig, "a chat just opened");

    // A long chat: most of its rows are far above and were never laid out.
    let long: Vec<Item> = (0..80)
        .flat_map(|n| [user(&format!("q{n}"), "A question", true), reply(&format!("r{n}"), 12)])
        .collect();
    rig.show(long);
    the_wheel_brings_no_arrow(&mut rig, "a long chat just opened");
    // Up a few views, and back with the arrow.
    for _ in 0..6 {
        rig.wheel(-600.0);
        rig.frames(6);
    }
    let arrow = rig.cx.debug_bounds("latest-jump").expect("the arrow, away from the end").center();
    rig.cx.simulate_click(arrow, Modifiers::default());
    rig.frames(120);
    assert!(rig.y("latest-jump").is_none(), "a long chat: the arrow is there after it brought the page to the end");
    the_wheel_brings_no_arrow(&mut rig, "a long chat, back at the end");
    // The same, and the wheel takes over half way: the hand goes on to the end.
    for _ in 0..6 {
        rig.wheel(-600.0);
        rig.frames(6);
    }
    let arrow = rig.cx.debug_bounds("latest-jump").expect("the arrow, away from the end").center();
    rig.cx.simulate_click(arrow, Modifiers::default());
    rig.frames(3);
    for _ in 0..8 {
        rig.wheel(900.0);
        rig.frames(3);
    }
    rig.frames(30);
    assert!(rig.y("latest-jump").is_none(), "a long chat: the arrow is there at the end, after the wheel took over from it");
    the_wheel_brings_no_arrow(&mut rig, "a long chat, after the wheel took over");

    rig.show(earlier());
    // A short answer: room is kept under the question, and none of it is chat.
    rig.ask("And now?");
    rig.frames(70);
    rig.send(vec![started(), upsert(user("c", "And now?", false)), upsert(reply("rc", 2)), finished()]);
    rig.frames(40);
    the_wheel_brings_no_arrow(&mut rig, "a short last turn");
    // A notch up from there: the whole answer is still in view, with nothing
    // under it to go to.
    rig.wheel(-60.0);
    let (_, bottom) = rig.view();
    for frame in 0..30 {
        rig.frame();
        assert!(rig.end("prose-rc") <= bottom, "the answer left the view");
        assert!(rig.y("latest-jump").is_none(), "a short last turn, a notch up: the arrow is there in frame {frame}, with all of the chat in view");
    }
    rig.wheel(5000.0);
    rig.frames(30);

    // A long one: its end is the end.
    rig.ask("More");
    rig.frames(70);
    rig.send(vec![started(), upsert(user("d", "More", false)), upsert(reply("rd", 60)), finished()]);
    rig.frames(60);
    the_wheel_brings_no_arrow(&mut rig, "a long last turn");
}
