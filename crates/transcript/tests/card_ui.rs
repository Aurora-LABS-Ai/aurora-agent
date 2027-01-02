//! Clicks and wheel on the work card, in a test window of GPUI's own. Each
//! position is read from the frame GPUI drew.

use std::sync::Arc;
use std::time::{Duration, Instant};

use aurora_chat_model::{ChatEvent, Item, ToolCall, ToolStatus, Transcript};
use aurora_transcript::TranscriptView;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    point, px, size, AppContext as _, Bounds, Entity, Modifiers, MouseButton, MouseDownEvent,
    MouseUpEvent, Pixels, PlatformInput, Point, ScrollDelta, ScrollEvent, TestAppContext,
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
        let transcript = cx.new(|cx| TranscriptView::new(window, cx));
        view = Some(transcript.clone());
        Root::new(transcript, window, cx)
    });
    // Tall enough for the rows of `type.md` (36 high, text of 14).
    cx.simulate_resize(size(px(820.), px(860.)));
    let mut rig = Rig {
        cx,
        view: view.expect("a view"),
    };
    rig.frames(2);
    rig
}

fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

impl Rig<'_> {
    /// Draw one frame, as the screen would 16ms later.
    fn frame(&mut self) {
        std::thread::sleep(Duration::from_millis(16)); // theme-exempt: a test frame
        self.cx.update(|window, cx| window.render_frame(cx));
        self.cx.run_until_parked();
    }

    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.frame();
        }
    }

    /// Long enough for every glide and fold to end.
    fn settle(&mut self) {
        self.frames(60);
    }

    fn show(&mut self, items: Vec<Item>) {
        let view = self.view.clone();
        self.cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.show(
                    Transcript {
                        chat_id: CHAT.into(),
                        title: "Test".into(),
                        items,
                    },
                    cx,
                )
            })
        });
        self.settle();
    }

    fn send(&mut self, events: Vec<ChatEvent>) {
        let view = self.view.clone();
        self.cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                for event in &events {
                    view.apply(event, cx);
                }
            })
        });
    }

    fn find(&mut self, selector: &str) -> Option<Bounds<Pixels>> {
        self.cx.debug_bounds(leak(selector.to_string()))
    }

    fn at(&mut self, selector: &str) -> Bounds<Pixels> {
        self.find(selector)
            .unwrap_or_else(|| panic!("{selector} is not drawn"))
    }

    fn y(&mut self, selector: &str) -> f32 {
        f32::from(self.at(selector).origin.y)
    }

    fn click(&mut self, selector: &str) {
        let centre = self.at(selector).center();
        self.cx.simulate_click(centre, Modifiers::default());
    }

    /// Positive `by` reads toward the newest row.
    fn wheel(&mut self, over: Point<Pixels>, by: f32) {
        self.cx
            .simulate_mouse_move(over, None, Modifiers::default());
        self.frame();
        self.cx.simulate_event(ScrollEvent {
            position: over,
            delta: ScrollDelta::Pixels(point(px(0.), px(-by))),
            ..Default::default()
        });
        self.settle();
    }
}

fn upsert(item: Item) -> ChatEvent {
    ChatEvent::ItemUpsert {
        chat_id: CHAT.into(),
        item,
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

fn words(id: &str, text: &str) -> Item {
    Item::Assistant {
        id: id.into(),
        markdown: text.into(),
    }
}

fn tool(id: &str, name: &str, lines: usize) -> Item {
    let result: String = (1..=lines).map(|n| format!("line {n}\n")).collect();
    Item::Tool {
        id: id.into(),
        name: name.into(),
        summary: String::new(),
        status: ToolStatus::Done,
        call: Arc::new(ToolCall {
            tool: name.into(),
            args: format!("{{\"path\": \"src/{id}.rs\"}}").into(),
            args_complete: true,
            result: Some(result.into()),
            ..ToolCall::default()
        }),
    }
}

fn started() -> ChatEvent {
    ChatEvent::TurnStarted {
        chat_id: CHAT.into(),
        turn_id: "t".into(),
        started_at: 1,
    }
}

fn finished() -> ChatEvent {
    ChatEvent::TurnFinished {
        chat_id: CHAT.into(),
        turn_id: "t".into(),
    }
}

/// Earlier turns, so the chat itself can scroll.
fn history() -> Vec<Item> {
    (0..6)
        .flat_map(|n| {
            [
                user(&format!("h{n}"), "Earlier question", true),
                words(
                    &format!("ha{n}"),
                    "An answer with a few lines.\n\nAnd a second paragraph of it.\n\nAnd a third.",
                ),
            ]
        })
        .collect()
}

/// A running turn with `steps` calls, one card.
fn running(rig: &mut Rig<'_>, steps: usize) {
    let mut items = history();
    items.push(user("u", "Go", false));
    rig.show(items);
    let mut events = vec![started()];
    events.extend((0..steps).map(|n| upsert(tool(&format!("s{n}"), "file_read", 60))));
    rig.send(events);
    rig.settle();
}

const CARD: &str = "tools-s0";

/// Every frame of the next half second, the same place for each selector.
#[track_caller]
fn holds_still(rig: &mut Rig<'_>, selectors: &[&str]) {
    let before: Vec<f32> = selectors.iter().map(|s| rig.y(s)).collect();
    for frame in 0..30 {
        rig.frame();
        let now: Vec<f32> = selectors.iter().map(|s| rig.y(s)).collect();
        assert_eq!(now, before, "frame {frame}: {selectors:?} moved");
    }
}

/// Click a step and watch it and the row above it, frame by frame.
#[track_caller]
fn opens_in_place(rig: &mut Rig<'_>, step: &str, above: &str) {
    let title = format!("step-{step}");
    let before = [rig.y(&title), rig.y(above)];
    for open in [true, false] {
        // On its name at the left: the way back to the newest row stands in the
        // middle, over a row at the bottom edge.
        let row = rig.at(&title);
        let name = point(row.left() + px(60.), row.center().y);
        rig.cx.simulate_click(name, Modifiers::default());
        for frame in 0..30 {
            rig.frame();
            let now = [rig.y(&title), rig.y(above)];
            assert_eq!(now, before, "open {open}, frame {frame}: {step} moved");
        }
        assert_eq!(rig.find(&format!("result-{step}")).is_some(), open);
    }
}

#[gpui_kit::test]
fn a_clicked_title_stays_put_in_a_running_card(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    let mut items = history();
    items.push(user("u", "Go", false));
    rig.show(items);
    let mut events = vec![started()];
    // Short results: there is room for them under the clicked row.
    events.extend((0..6).map(|n| upsert(tool(&format!("s{n}"), "file_read", 1))));
    rig.send(events);
    rig.settle();
    rig.click(&format!("card-head-{CARD}"));
    rig.settle();
    opens_in_place(&mut rig, "s1", "step-s0");
    opens_in_place(&mut rig, "s3", "step-s2");
}

/// Alvan's picture, 2027-01-02: an opened "Write" showed the raw request for a
/// minute and never the file that was being written.
#[gpui_kit::test]
fn an_opened_write_grows_with_the_file_and_stays_when_it_is_whole(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    running(&mut rig, 1);
    let write = |args: &str, args_complete: bool| {
        upsert(Item::Tool {
            id: "w".into(),
            name: "Write".into(),
            summary: String::new(),
            status: ToolStatus::Running,
            call: Arc::new(ToolCall {
                tool: "file_write".into(),
                args: args.into(),
                args_complete,
                ..ToolCall::default()
            }),
        })
    };
    let mut args = String::from(r#"{"path":"src/new.rs""#);
    rig.send(vec![write(&args, false)]);
    rig.settle();
    rig.click(&format!("card-head-{CARD}"));
    rig.settle();
    rig.click("step-w");
    rig.settle();
    let waiting = rig.at("result-text-w").size.height;
    let mut heights = vec![waiting];
    for piece in [r#","content":"one\n"#, r"two\nthree\nfour\n", r"five\nsix\nseven\n"] {
        args.push_str(piece);
        rig.send(vec![ChatEvent::ArgsDelta { chat_id: CHAT.into(), item_id: "w".into(), text: piece.into() }]);
        rig.settle();
        heights.push(rig.at("result-text-w").size.height);
    }
    assert!(heights.windows(2).all(|pair| pair[1] > pair[0]), "{heights:?}");
    // One line each: three came with the second piece and three with the third.
    let three = heights[3] - heights[2];
    assert_eq!(three, heights[2] - heights[1], "{heights:?}");
    // Past 600 lines nothing leaves, and the lines far from the view, which are
    // no longer made, keep their room to the pixel.
    for _ in 0..21 {
        let piece = r"x\ny\nz\n".repeat(10);
        args.push_str(&piece);
        rig.send(vec![ChatEvent::ArgsDelta { chat_id: CHAT.into(), item_id: "w".into(), text: piece }]);
        rig.frames(2);
    }
    rig.settle();
    let tall = f32::from(rig.at("result-text-w").size.height);
    let expected = f32::from(heights[3] + three * 210.);
    assert!((tall - expected).abs() < 0.5, "{tall} instead of {expected}");
    args.push_str("\"}");
    rig.send(vec![write(&args, true)]);
    for _ in 0..3 {
        rig.frame();
        let now = f32::from(rig.at("result-text-w").size.height);
        assert!((now - tall).abs() < 0.5, "it moved when the last letter came: {tall} to {now}");
    }
}

/// Alvan's recording, 2026-12-28: the last step of a chat at its end opened under
/// the edge, where nothing of it could be seen, and closing it left the room it
/// had taken empty over the message box.
#[gpui_kit::test]
fn the_last_step_opens_into_view_and_closing_it_leaves_no_empty_room(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    running(&mut rig, 12);
    rig.click(&format!("card-head-{CARD}"));
    rig.settle();
    let view = rig.at("chat-list");
    let row = rig.y("step-s11");
    assert!(view.bottom() - rig.at("step-s11").bottom() < px(60.), "it is not at the end");
    for round in 0..2 {
        rig.click("step-s11");
        let mut last = rig.y("step-s11");
        for _ in 0..30 {
            rig.frame();
            assert!(rig.find("latest-jump").is_none(), "round {round}: the arrow showed on the way");
            let now = rig.y("step-s11");
            assert!(now <= last, "round {round}: the page turned round");
            last = now;
        }
        let result = rig.at("result-s11");
        assert!(result.bottom() <= view.bottom() && last >= f32::from(view.top()), "round {round}: {result:?}");
        rig.click("step-s11");
        rig.settle();
        assert!(rig.find("result-s11").is_none() && rig.find("latest-jump").is_none());
        assert_eq!(rig.y("step-s11"), row, "round {round}: not back where it was");
    }
    // The chat goes on from its end.
    rig.send(vec![upsert(tool("s12", "file_read", 60))]);
    rig.settle();
    assert!(rig.at("step-s12").bottom() <= view.bottom());
}

/// Alvan's picture, 2026-12-29: what he wrote while the turn ran stood in the
/// orange box of Aurora's own warnings, without its pictures.
#[gpui_kit::test]
fn a_message_sent_during_the_turn_is_the_persons_and_no_warning(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    running(&mut rig, 2);
    let mut said = user("said", "Please finish soon", false);
    if let Item::User { pictures, .. } = &mut said {
        pictures.push(aurora_chat_model::Picture {
            media_type: "image/png".into(),
            width: 0,
            height: 0,
            data: Arc::from([]),
        });
    }
    rig.send(vec![upsert(said), upsert(tool("s2", "file_read", 1))]);
    rig.settle();
    assert!(rig.find("notice-said").is_none(), "it is drawn as a warning");
    let (message, words) = (rig.at("user-said"), rig.at("words-said"));
    let (above, below) = (rig.at("step-s1"), rig.at("step-s2"));
    assert!(message.top() >= above.bottom() && message.bottom() <= below.top(), "{message:?}");
    assert!(message.right() <= above.right() + px(0.5), "wider than the steps: {message:?}");
    assert!(words.top() > message.top() + px(30.), "its picture is missing: {words:?} in {message:?}");
}

/// Alvan's recording, 2026-12-29: a command that writes a whole script opened at
/// its full length, and the page went that far too: the chat was empty until the
/// wheel brought it back.
#[gpui_kit::test]
fn a_very_long_command_opens_in_a_box_and_never_empties_the_chat(cx: &mut TestAppContext) {
    opens_a_very_long_command(&mut rig(cx), 860.);
}

/// The opened step is taller than the view here.
#[gpui_kit::test]
fn a_very_long_command_never_empties_a_short_window(cx: &mut TestAppContext) {
    opens_a_very_long_command(&mut rig(cx), 520.);
}

fn opens_a_very_long_command(rig: &mut Rig<'_>, height: f32) {
    let script: String = (1..=120).map(|n| format!("print({n})\\n")).collect();
    let output: String = (1..=60).map(|n| format!("line {n}\\n")).collect();
    let Item::Tool { id, name, summary, status, .. } = tool("long", "shell_execute", 1) else {
        unreachable!()
    };
    let long = Item::Tool {
        id,
        name,
        summary,
        status,
        call: Arc::new(ToolCall {
            tool: "shell_execute".into(),
            args: format!(r#"{{"command":"{script}"}}"#).into(),
            args_complete: true,
            result: Some(format!(r#"{{"command":"{script}","stdout":"{output}","exitCode":0}}"#).into()),
            ..ToolCall::default()
        }),
    };
    rig.cx.simulate_resize(size(px(820.), px(height)));
    running(rig, 5);
    rig.send(vec![upsert(long), upsert(tool("after", "file_read", 1))]);
    rig.settle();
    rig.click(&format!("card-head-{CARD}"));
    rig.settle();
    let view = rig.at("chat-list");
    rig.click("step-long");
    for frame in 0..60 {
        rig.frame();
        let row = rig.at("step-long");
        assert!(
            row.top() >= view.top() && row.bottom() <= view.bottom(),
            "frame {frame}: the clicked row left the chat: {row:?} in {view:?}"
        );
    }
    let (command, result) = (rig.at("result-head-long"), rig.at("result-long"));
    assert!(command.size.height <= px(150.), "the command is not held in its box: {command:?}");
    if height > 800. {
        assert!(result.bottom() <= view.bottom(), "{result:?} is cut off by {view:?}");
    }
    // The rest of it is read inside its box, and nothing around it moves.
    let (row, words) = (rig.y("step-long"), rig.y("result-head-text-long"));
    rig.wheel(command.center(), 80.0);
    assert!(rig.y("result-head-text-long") < words, "the command did not scroll");
    assert_eq!(rig.y("step-long"), row, "something outside scrolled");
    rig.click("step-long");
    rig.settle();
    assert!(rig.find("result-long").is_none() && rig.find("latest-jump").is_none());
}

#[gpui_kit::test]
fn a_clicked_title_stays_put_in_a_full_running_card(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    running(&mut rig, 40);
    rig.click(&format!("card-head-{CARD}"));
    rig.settle();
    back_to_the_first(&mut rig);
    opens_in_place(&mut rig, "s1", "step-s0");
    opens_in_place(&mut rig, "s4", "step-s3");
}

/// Read back inside the open card to its first step.
fn back_to_the_first(rig: &mut Rig<'_>) {
    let body = rig.at(&format!("card-body-{CARD}"));
    rig.wheel(body.origin + point(px(6.), px(200.)), -5000.0);
}

/// Alvan's recording of 2026-12-25, 0:16: a click on "Working" threw the card
/// to its first step. Today's `WorkLog.tsx`: the same box, the same place.
#[gpui_kit::test]
fn opening_a_full_running_card_changes_nothing_on_screen(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    running(&mut rig, 40);
    let head = format!("card-head-{CARD}");
    let body = format!("card-body-{CARD}");
    let closed = (rig.y(&head), rig.at(&body), rig.y("step-s39"));
    for round in 0..2 {
        // Closed, its rows are not controls: a click on one opens the card.
        rig.click("step-s36");
        for frame in 0..30 {
            rig.frame();
            let now = (rig.y(&head), rig.at(&body), rig.y("step-s39"));
            assert_eq!(now, closed, "round {round}, frame {frame}");
        }
        assert!(rig.find("result-s36").is_none(), "round {round}: the step opened too");
        // Open, a click on a step opens the step.
        rig.click("step-s36");
        rig.settle();
        assert!(rig.find("result-s36").is_some(), "round {round}: the card had not opened");
        rig.click("step-s36");
        rig.settle();
        rig.click(&head);
        rig.settle();
        assert_eq!(rig.y("step-s39"), closed.2, "round {round}: not on the newest step again");
    }
}

/// `lib/scroll/reveal.ts`: what opens under the edge glides into view.
#[gpui_kit::test]
fn a_step_opened_at_the_bottom_edge_comes_into_view(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    running(&mut rig, 40);
    let head = format!("card-head-{CARD}");
    rig.click(&head);
    rig.settle();
    let title = rig.y(&head);
    rig.click("step-s39");
    rig.settle();
    let body = rig.at(&format!("card-body-{CARD}"));
    let (step, result) = (rig.at("step-s39"), rig.at("result-s39"));
    assert!(step.top() >= body.top(), "the clicked row left: {step:?} in {body:?}");
    assert!(result.bottom() <= body.bottom() + px(0.5), "still hidden: {result:?} in {body:?}");
    assert_eq!(rig.y(&head), title, "the chat moved");
}

/// The recording, 1:20 and 1:34: the reply wrapped again when it grew long, and
/// jumped to the left when the turn ended.
#[gpui_kit::test]
fn a_reply_keeps_its_left_edge_and_width_from_first_word_to_last(cx: &mut TestAppContext) {
    for open in [false, true] {
        let mut rig = rig(cx);
        running(&mut rig, 30);
        if open {
            rig.click(&format!("card-head-{CARD}"));
            rig.settle();
        }
        let mut text = String::new();
        let mut place = None;
        for n in 0..14 {
            text.push_str("The order is pinned by three tests and each of them passes. ");
            rig.send(vec![upsert(words("end", &text))]);
            rig.frames(3);
            let now = rig.at("prose-end");
            let now = (now.left(), now.size.width);
            assert_eq!(*place.get_or_insert(now), now, "open {open}, part {n}");
        }
        rig.send(vec![upsert(user("u", "Go", true)), finished()]);
        for frame in 0..40 {
            rig.frame();
            let now = rig.at("prose-end");
            assert_eq!(Some((now.left(), now.size.width)), place, "open {open}, frame {frame} after the end");
        }
    }
}

/// The recording, 0:18: the click went through "Jump to latest" to the step
/// under it, which left the chat blank.
#[gpui_kit::test]
fn jump_to_latest_only_jumps(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    let mut items = history();
    items.push(user("u", "Go", true));
    items.extend((0..60).map(|n| tool(&format!("s{n}"), "ask_question", 3)));
    items.push(words("end", "Done."));
    rig.show(items);
    // Up until a step of the chat itself lies under the button.
    rig.wheel(point(px(400.), px(300.)), -900.0);
    let button = rig.at("latest-jump").center();
    let under = (0..60).any(|n| {
        rig.find(&format!("step-s{n}")).is_some_and(|b| b.contains(&button))
    });
    assert!(under, "no step lies under the button");
    rig.click("latest-jump");
    rig.settle();
    for n in 0..60 {
        assert!(rig.find(&format!("result-s{n}")).is_none(), "s{n} opened");
    }
    let list = rig.at("chat-list");
    let end = rig.at("prose-end");
    assert!(end.bottom() <= list.bottom() && end.top() > list.top(), "the end is not in view: {end:?}");
    assert!(rig.find("latest-jump").is_none(), "the button stayed");
}

/// As today: opening the running card leaves the chat following, so the answer
/// written after it is in view.
#[gpui_kit::test]
fn the_chat_goes_on_following_after_a_click_on_the_running_card(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    running(&mut rig, 30);
    rig.click(&format!("card-head-{CARD}"));
    rig.settle();
    let text = "The order is pinned by three tests and each of them passes. ".repeat(30);
    rig.send(vec![upsert(words("end", &text))]);
    rig.settle();
    let (list, end) = (rig.at("chat-list"), rig.at("prose-end"));
    assert!(end.bottom() <= list.bottom(), "the answer ran out of view: {end:?} in {list:?}");
    assert!(rig.find("latest-jump").is_none());
}

#[gpui_kit::test]
fn a_clicked_title_stays_put_in_a_finished_card_and_in_the_chat(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    let mut items = history();
    items.push(user("u", "Go", true));
    items.extend((0..4).map(|n| tool(&format!("s{n}"), "file_read", 60)));
    items.push(words("say", "Which one?"));
    items.push(tool("q", "ask_question", 3));
    items.push(tool("s9", "grep", 3));
    // Room for a whole result under what is clicked.
    items.push(words("end", &"Done.\n\n".repeat(30)));
    rig.show(items);
    let view = rig.view.clone();
    rig.cx.update(|_, cx| view.update(cx, |view, cx| view.scroll_to_row(12, cx)));
    rig.settle();
    // The question is a step in the chat itself.
    opens_in_place(&mut rig, "q", "card-head-tools-s0");
    rig.click("card-head-tools-s0");
    rig.settle();
    opens_in_place(&mut rig, "s2", "step-s1");
}

#[gpui_kit::test]
fn the_wheel_goes_from_a_result_to_the_card_to_the_chat_and_back(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    let mut items = history();
    items.push(user("u", "Go", true));
    items.extend((0..30).map(|n| tool(&format!("s{n}"), "file_read", 60)));
    items.push(words("end", "Done.\n\n1\n\n2\n\n3\n\n4\n\n5\n\n6\n\n7\n\n8\n\n9"));
    rig.show(items);
    rig.click("card-head-tools-s0");
    rig.settle();
    rig.click("step-s0");
    rig.settle();
    let over = rig.at("result-s0").center();
    let read = |rig: &mut Rig<'_>| {
        (
            rig.y("result-text-s0"),
            rig.y("step-s0"),
            rig.y("card-head-tools-s0"),
        )
    };

    // Down: the result scrolls, the card and the chat do not.
    let (text, step, head) = read(&mut rig);
    rig.wheel(over, 100.0);
    let (text_1, step_1, head_1) = read(&mut rig);
    assert!(text_1 < text, "the result did not scroll");
    assert_eq!((step_1, head_1), (step, head), "something outside moved");

    // At its end it hands on to the card: the step moves, the chat does not.
    rig.wheel(over, 5000.0);
    let (text_2, step_2, head_2) = read(&mut rig);
    assert_eq!((step_2, head_2), (step, head), "the end of a result moves nothing more");
    rig.wheel(over, 60.0);
    let (_, step_3, head_3) = read(&mut rig);
    assert!(step_3 < step_2, "the card did not take the wheel at the result's end");
    assert_eq!(head_3, head_2, "the chat moved");

    // Back up, beside the results so no result takes it: the card, then the
    // chat.
    let body = rig.at("card-body-tools-s0");
    rig.wheel(body.origin + point(px(6.), px(120.)), -5000.0);
    let head_4 = rig.y("card-head-tools-s0");
    assert_eq!(head_4, head, "the chat moved before the card was at its start");
    // At the card's start the chat takes it.
    let body = rig.at("card-body-tools-s0");
    rig.wheel(body.origin + point(px(6.), px(120.)), -80.0);
    assert!(
        rig.y("card-head-tools-s0") > head_4,
        "the chat did not take the wheel at the card's start"
    );
    let _ = text_2;
}

/// The arrow to the newest is for something out of view. With the page at its
/// end, a turn of the wheel over an open card moved the card's own rows, the
/// page not at all, and brought the arrow (Alvan's recording, 2026-12-31).
#[gpui_kit::test]
fn the_wheel_inside_a_card_at_the_end_of_the_chat_brings_no_arrow(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    // His screen: sizes are fractions of a pixel there.
    rig.cx.simulate_scale_factor_change(1.5);
    let mut items = history();
    items.push(user("u", "Go", true));
    items.extend((0..30).map(|n| tool(&format!("s{n}"), "file_read", 60)));
    items.push(words("end", "Done."));
    rig.show(items);
    rig.click("card-head-tools-s0");
    rig.settle();
    // To the end of the chat, with the arrow if the open card left it behind.
    if rig.find("latest-jump").is_some() {
        rig.click("latest-jump");
        rig.settle();
        rig.settle();
    }
    let end = rig.at("prose-end").bottom();
    assert!(end <= rig.at("chat-list").bottom(), "the end of the chat is not in view");
    assert!(rig.find("latest-jump").is_none(), "the arrow is there at the end, before any turn");

    // On the page itself first: there is nothing further, and nothing moves.
    let page = rig.at("prose-end").center();
    rig.wheel(page, 120.0);
    assert_eq!(rig.at("prose-end").bottom(), end, "the page moved past its end");
    assert!(rig.find("latest-jump").is_none(), "the arrow came with a turn at the end of the page");

    let inside = rig.at("card-body-tools-s0").origin + point(px(6.), px(120.));
    for (turn, by) in [("on", 300.0), ("back", -120.0), ("on again", 60.0), ("back again", -120.0)] {
        let row = rig.y("step-s20");
        rig.wheel(inside, by);
        assert_ne!(rig.y("step-s20"), row, "{turn}: the card's rows did not move");
        assert_eq!(rig.at("prose-end").bottom(), end, "{turn}: the page moved");
        assert!(rig.find("latest-jump").is_none(), "{turn}: the arrow came, with the page at its end");
    }
}

#[gpui_kit::test]
fn new_steps_move_nothing_while_the_reader_is_scrolled_up(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    running(&mut rig, 40);
    rig.click(&format!("card-head-{CARD}"));
    rig.settle();
    let over = rig.at("step-s35").center();
    rig.wheel(over, -200.0);
    let watched = ["step-s33", "step-s35", "card-head-tools-s0"];
    let before: Vec<f32> = watched.iter().map(|s| rig.y(s)).collect();
    for n in 40..60 {
        rig.send(vec![upsert(tool(&format!("s{n}"), "file_read", 3))]);
        for _ in 0..3 {
            rig.frame();
            let now: Vec<f32> = watched.iter().map(|s| rig.y(s)).collect();
            assert_eq!(now, before, "step {n} moved what the reader was on");
        }
    }
}

#[gpui_kit::test]
fn dragging_a_selection_opens_closes_and_scrolls_nothing(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    running(&mut rig, 8);
    rig.click(&format!("card-head-{CARD}"));
    rig.settle();
    rig.click("step-s1");
    rig.settle();
    let result = rig.at("result-s1");
    let from = point(result.left() + px(12.), result.top() + px(14.));
    let to = point(result.left() + px(60.), result.top() + px(90.));
    let before = [rig.y("step-s1"), rig.y("result-text-s1"), rig.y("step-s0")];
    rig.cx
        .simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    rig.frame();
    rig.cx
        .simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    rig.frame();
    rig.cx
        .simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    rig.settle();
    assert_eq!(
        [rig.y("step-s1"), rig.y("result-text-s1"), rig.y("step-s0")],
        before
    );
    assert!(rig.find("result-s1").is_some());
}

/// Every step's place in every frame while a turn streams: rows only climb.
#[gpui_kit::test]
fn rows_inside_the_card_never_step_back_while_it_streams(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    let mut items = history();
    items.push(user("u", "Go", false));
    rig.show(items);
    rig.send(vec![started()]);
    let mut last = std::collections::HashMap::<usize, f32>::new();
    let mut worst = 0.0_f32;
    for n in 0..50 {
        let item = if n % 7 == 3 {
            words(&format!("n{n}"), "Checking the next file before I change it.")
        } else {
            tool(&format!("s{n}"), "file_read", 4)
        };
        rig.send(vec![upsert(item)]);
        for frame in 0..6 {
            rig.frame();
            for step in 0..=n {
                let Some(bounds) = rig.find(&format!("step-s{step}")) else {
                    continue;
                };
                let y = f32::from(bounds.origin.y);
                if let Some(&before) = last.get(&step) {
                    assert!(
                        y <= before + 0.5,
                        "s{step} moved down {} at step {n}, frame {frame}",
                        y - before
                    );
                    worst = worst.max(before - y);
                }
                last.insert(step, y);
            }
        }
    }
    println!("largest move in one frame: {worst}px");
    // No row leaves a frame behind and then leaps.
    assert!(worst <= 48.0, "a row jumped {worst}px in one frame");
}

#[gpui_kit::test]
fn the_old_work_card_bugs_stay_gone(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    running(&mut rig, 40);
    // The newest step sits whole inside the card.
    let body = rig.at(&format!("card-body-{CARD}"));
    let newest = rig.at("step-s39");
    assert!(newest.bottom() <= body.bottom() + px(0.5), "newest step is cut off");
    assert!(newest.top() >= body.top());
    // The card is as tall as it may be, not stuck half way.
    assert!(body.size.height > px(500.), "body is {:?}", body.size.height);
    // Ending the turn: the card folds to its header and draws no blank box.
    let head = format!("card-head-{CARD}");
    rig.send(vec![upsert(words("end", "Done.")), finished()]);
    rig.settle();
    assert!(rig.find("step-s39").is_none_or(|b| b.size.height == px(0.)) || rig.find(&format!("card-body-{CARD}")).is_none());
    // Opened, the finished card shows its steps.
    rig.click(&head);
    rig.settle();
    let body = rig.at(&format!("card-body-{CARD}"));
    let first = rig.at("step-s0");
    assert!(first.top() >= body.top() && first.bottom() <= body.bottom());
    // A step left open stays open when the chat is shown again.
    rig.click("step-s0");
    rig.settle();
    assert!(rig.find("result-s0").is_some());
    let mut items = history();
    items.push(user("u", "Go", true));
    items.extend((0..40).map(|n| tool(&format!("s{n}"), "file_read", 60)));
    rig.show(items);
    assert!(rig.find("result-s0").is_some(), "the open step closed");
    // Closing a tall open card leaves the view on the chat, not blank.
    rig.click(&head);
    rig.settle();
    let head = rig.at(&head);
    assert!(head.top() >= px(0.) && head.bottom() <= px(700.), "the view lost the card");
}

#[gpui_kit::test]
fn positions_rest_on_device_pixels_and_clicks_hold_at_each_scale(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    running(&mut rig, 30);
    rig.click(&format!("card-head-{CARD}"));
    rig.settle();
    back_to_the_first(&mut rig);
    for scale in [1.0_f32, 1.25, 1.5] {
        // The window opens at 1: telling it so again is no change of scale, and
        // on gpui-fast it is a fault of its own
        // (`being_told_its_scale_again_moves_nothing`).
        if scale != 1.0 {
            rig.cx.simulate_scale_factor_change(scale);
        }
        rig.settle();
        for step in ["step-s8", "step-s12"] {
            let device = rig.y(step) * scale;
            assert!(
                (device - device.round()).abs() < 0.05,
                "{step} rests at {device} device pixels at {scale}"
            );
        }
        holds_still(&mut rig, &["step-s8", "step-s12"]);
        opens_in_place(&mut rig, "s4", "step-s3");
    }
}

/// What the person typed keeps its lines.
#[gpui_kit::test]
fn a_message_keeps_its_line_breaks(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.show(vec![
        user("one", "a short line", true),
        user("four", "first\nsecond\n\n  - kept as typed", true),
    ]);
    // A band across the column however short the words are (Alvan, 2026-12-24).
    assert_eq!(rig.at("user-one").size.width, rig.at("user-four").size.width);
    assert!(rig.at("user-one").size.width > px(400.), "{:?}", rig.at("user-one"));
    let one = rig.at("user-one").size.height;
    let four = rig.at("user-four").size.height;
    let line = px(14. * 1.5);
    assert!(
        four >= one + line * 3.0 - px(1.),
        "four lines are {four:?}, one is {one:?}"
    );
}

#[gpui_kit::test]
fn the_turn_ending_and_the_next_message_move_no_row_back_and_forth(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    running(&mut rig, 30);
    rig.click(&format!("card-head-{CARD}"));
    rig.settle();
    let watched = ["step-s27", "step-s29"];
    let before: Vec<f32> = watched.iter().map(|s| rig.y(s)).collect();
    // The answer and the end of the turn under an open card: the view follows
    // the answer, rows only climb, and then they are still.
    // The engine gives the message its end as the turn finishes.
    let end = upsert(words("end", "Done."));
    rig.send(vec![end, upsert(user("u", "Go", true)), finished()]);
    let mut last = before;
    for frame in 0..40 {
        rig.frame();
        let now: Vec<f32> = watched.iter().map(|s| rig.y(s)).collect();
        assert!(
            now.iter().zip(&last).all(|(n, l)| *n <= l + 0.5),
            "frame {frame} after the turn ended: {last:?} -> {now:?}"
        );
        last = now;
    }
    holds_still(&mut rig, &watched);
    // The next message: the same, once.
    rig.send(vec![upsert(user("next", "And now?", false)), started()]);
    rig.frame();
    for frame in 0..40 {
        rig.frame();
        let now: Vec<f32> = watched
            .iter()
            .filter_map(|s| rig.find(s).map(|b| f32::from(b.origin.y)))
            .collect();
        assert!(
            now.iter().zip(&last).all(|(n, l)| *n <= l + 0.5),
            "frame {frame} after the next message: {last:?} -> {now:?}"
        );
        if now.len() == last.len() {
            last = now;
        }
    }
}

#[gpui_kit::test]
fn a_result_keeps_its_place_and_rows_keep_their_width(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    running(&mut rig, 3);
    rig.click(&format!("card-head-{CARD}"));
    rig.settle();
    let narrow = rig.at("step-s1").size.width;
    rig.click("step-s1");
    rig.settle();
    // Opened at the bottom edge the result is below the view: bring it up, as
    // a reader would.
    rig.wheel(point(px(400.), px(60.)), 400.0);
    let over = rig.at("result-s1").center();
    rig.wheel(over, 150.0);
    let read = |rig: &mut Rig<'_>| rig.y("result-text-s1") - rig.y("result-s1");
    let scrolled = read(&mut rig);
    assert!(scrolled < -100.0, "the result did not scroll: {scrolled}");
    for n in 3..30 {
        rig.send(vec![upsert(tool(&format!("s{n}"), "file_read", 3))]);
        rig.frames(2);
        assert_eq!(read(&mut rig), scrolled, "step {n} reset the result's place");
    }
    // The body now scrolls; its rows did not get narrower.
    assert_eq!(rig.at("step-s1").size.width, narrow);
}

const LONG: &str = "A paragraph long enough to need several lines in any window, saying what \
the engine does with a message, how it builds the request, runs the tools and sends back \
events while the window draws them as they arrive.

| Part | What it does | State |
| --- | --- | --- |
| Theme | Holds every colour, size and corner the window uses | ready |
| Transcript | Draws the chat and the work of each turn as it runs | ready |

```rust
pub async fn run_turn(&self, chat: &str, text: &str) -> anyhow::Result<TurnId> {
    self.engine.begin(chat, text).await // a long line that must scroll, not push the window wider than it is
}
```";

fn chat_with_a_long_reply(rig: &mut Rig<'_>) {
    let mut items = history();
    items.push(user("u", "Go", true));
    items.push(tool("s0", "file_read", 3));
    items.push(words("long", LONG));
    rig.show(items);
}

/// The reply and the card sit inside the window with the same room both sides.
#[gpui_kit::test]
fn the_column_follows_the_window_at_three_widths(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    chat_with_a_long_reply(&mut rig);
    for width in [480.0_f32, 820., 1400.] {
        rig.cx.simulate_resize(size(px(width), px(700.)));
        rig.settle();
        for selector in ["prose-long", "card-head-tools-s0"] {
            let bounds = rig.at(selector);
            let left = f32::from(bounds.left());
            let right = width - f32::from(bounds.right());
            assert!(
                left >= 20. && right >= 20. && (left - right).abs() <= 2.0,
                "{selector} in {width}px: {left} left, {right} right"
            );
        }
    }
}

#[gpui_kit::test]
fn a_reader_keeps_their_place_when_the_width_changes(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    let mut items = history();
    items.extend(history().into_iter().enumerate().map(|(n, item)| match item {
        Item::User { text, started_at, ended_at, pictures, .. } => Item::User {
            id: format!("g{n}"),
            text,
            started_at,
            ended_at,
            pictures,
        },
        Item::Assistant { .. } => words(&format!("ga{n}"), LONG),
        other => other,
    }));
    rig.show(items);
    rig.wheel(point(px(400.), px(300.)), -2500.0);
    // A message near the top of what is on screen.
    let ids: Vec<String> = (0..12)
        .step_by(2)
        .map(|n| format!("user-g{n}"))
        .chain((0..6).map(|n| format!("user-h{n}")))
        .chain((1..12).step_by(2).map(|n| format!("prose-ga{n}")))
        .chain((0..6).map(|n| format!("prose-ha{n}")))
        .collect();
    let watched = ids
        .iter()
        .find(|id| {
            rig.find(id)
                .is_some_and(|b| b.top() > px(0.) && b.top() < px(500.))
        })
        .cloned()
        .expect("a message on screen");
    let before = rig.y(&watched);
    for width in [600.0_f32, 1200., 820.] {
        rig.cx.simulate_resize(size(px(width), px(700.)));
        rig.settle();
        let now = rig.y(&watched);
        assert!(
            (now - before).abs() < 250.0 && now > -40. && now < 700.,
            "at {width}px the reader's place went from {before} to {now}"
        );
    }
}

#[gpui_kit::test]
fn the_thumb_can_be_dragged_and_a_selection_scrolls_at_the_edge(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    // A finished card scrolls inside itself.
    let mut items = history();
    items.push(user("u", "Go", true));
    items.extend((0..40).map(|n| tool(&format!("s{n}"), "file_read", 3)));
    items.push(words("end", &"Done.\n\n".repeat(30)));
    rig.show(items);
    let view = rig.view.clone();
    rig.cx
        .update(|_, cx| view.update(cx, |view, cx| view.scroll_to_row(13, cx)));
    rig.settle();
    rig.click(&format!("card-head-{CARD}"));
    rig.settle();
    let body = rig.at(&format!("card-body-{CARD}"));
    let drag = |rig: &mut Rig<'_>, from: Point<Pixels>, to: Point<Pixels>| {
        rig.cx
            .simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        rig.frame();
        rig.cx
            .simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
        rig.settle();
        rig.cx
            .simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        rig.settle();
    };
    // The thumb sits in the gutter, at the top of a card just opened.
    let gutter = body.right() - px(4.);
    let before = rig.y("step-s0");
    drag(
        &mut rig,
        point(gutter, body.top() + px(8.)),
        point(gutter, body.bottom() - px(40.)),
    );
    assert!(rig.y("step-s0") < before - 200.0, "the thumb did not move the rows");
    drag(
        &mut rig,
        point(gutter, body.bottom() - px(40.)),
        point(gutter, body.top() - px(40.)),
    );

    // At its first row again. A selection dragged below it scrolls on toward
    // the newest.
    let row = rig.at("step-s5").center();
    let before = rig.y("step-s5");
    rig.cx
        .simulate_mouse_down(row, MouseButton::Left, Modifiers::default());
    rig.frame();
    let below = point(row.x, body.bottom() + px(60.));
    rig.cx
        .simulate_mouse_move(below, MouseButton::Left, Modifiers::default());
    rig.frames(10);
    assert!(rig.y("step-s5") < before, "nothing scrolled at the edge");
    rig.cx
        .simulate_mouse_up(below, MouseButton::Left, Modifiers::default());
    rig.settle();
    holds_still(&mut rig, &["step-s5"]);
}

fn thought(id: &str) -> Item {
    Item::Thinking {
        id: id.into(),
        text: "Read it first.".into(),
        started_at: Some(1),
        duration_ms: Some(2_000),
    }
}

/// The most a glide may move in one frame: 12 px of a 16 ms one. The glide goes
/// by the clock, so a frame that a busy machine made longer may move more.
fn most_in(frame: Duration) -> f32 {
    12.0 * (frame.as_secs_f32() / 0.016).max(1.0)
}

/// Play the lab's fast turn (a step every eighth frame: thoughts, calls and
/// narration lines) and return the card title's place in every frame and how
/// long that frame took, with the place of each narration line while it is drawn.
fn play(rig: &mut Rig<'_>, open: bool) -> Vec<(f32, Duration)> {
    let mut items = history();
    items.push(user("u", "Go", false));
    rig.show(items);
    rig.send(vec![started(), upsert(thought("s0"))]);
    rig.frames(3);
    if open {
        rig.click("card-head-s0");
        rig.settle();
    }
    let mut titles = vec![(rig.y("card-head-s0"), Duration::ZERO)];
    let mut drawn = Instant::now();
    // The most any line moved when the next step took it into the card.
    for n in 1..60 {
        let id = format!("s{n}");
        let item = match n % 7 {
            3 => words(&id, "Checking the tests that pin the order before I change anything."),
            0 => thought(&id),
            _ => tool(&id, "file_read", 3),
        };
        let line = ((n - 1) % 7 == 3).then(|| format!("prose-s{}", n - 1));
        let before = line.as_deref().map(|line| rig.y(line));
        rig.send(vec![upsert(item)]);
        for frame in 0..8 {
            rig.frame();
            let took = drawn.elapsed();
            drawn = Instant::now();
            titles.push((rig.y("card-head-s0"), took));
            if let (0, Some(line), Some(before)) = (frame, &line, before) {
                // Only a full card holds its lines still.
                if n > 40 {
                    // Upward with the rows, or still; never back down.
                    let by = rig.y(line) - before;
                    assert!(
                        (-most_in(took)..=0.5).contains(&by),
                        "a line moved {by}px on its way in, in {took:?}"
                    );
                }
            }
        }
    }
    titles
}

#[track_caller]
fn title_holds(cx: &mut TestAppContext, open: bool) {
    let mut rig = rig(cx);
    let titles = play(&mut rig, open);
    let steps: Vec<f32> = titles.windows(2).map(|w| w[1].0 - w[0].0).collect();
    let moves: Vec<(usize, f32)> = steps
        .iter()
        .copied()
        .enumerate()
        .filter(|(_, d)| *d != 0.0)
        .collect();
    assert!(
        steps.iter().all(|&d| d <= 0.0),
        "the title came back down: {moves:?}"
    );
    assert!(
        steps.iter().zip(&titles[1..]).all(|(&d, (_, took))| d >= -most_in(*took)),
        "the title jumped: {moves:?}"
    );
    // Full after forty steps: from then on not one pixel.
    let full = &titles[8 * 40..];
    assert!(
        full.iter().all(|(y, _)| *y == full[0].0),
        "the title moved on a full card: {moves:?}"
    );
}

#[gpui_kit::test]
fn the_title_holds_still_through_a_fast_turn_closed(cx: &mut TestAppContext) {
    title_holds(cx, false);
}

#[gpui_kit::test]
fn the_title_holds_still_through_a_fast_turn_open(cx: &mut TestAppContext) {
    title_holds(cx, true);
}

/// Alvan's recording, 2026-12-28: each look at a helper agent's tab played its
/// work again from an empty card for two seconds. The tab is made new at every
/// look, so its chat is there before the view was ever drawn.
#[gpui_kit::test]
fn work_opened_under_way_is_simply_there(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        aurora_theme::init(cx, aurora_theme::Appearance::Dark);
    });
    let mut items = vec![user("u", "Look over the project", false)];
    items.extend((0..40).map(|n| tool(&format!("s{n}"), "file_read", 3)));
    let mut view = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let transcript = cx.new(|cx| {
            let mut transcript = TranscriptView::new(window, cx);
            let shown = Transcript { chat_id: CHAT.into(), title: "Test".into(), items };
            transcript.show(shown, cx);
            transcript.set_running(true, cx);
            transcript
        });
        view = Some(transcript.clone());
        Root::new(transcript, window, cx)
    });
    cx.simulate_resize(size(px(820.), px(860.)));
    let mut rig = Rig { cx, view: view.expect("a view") };
    rig.frames(4);
    let head = format!("card-head-{CARD}");
    let place = |rig: &mut Rig<'_>| (rig.y(&head), rig.y("step-s39"));
    let soon = place(&mut rig);
    rig.settle();
    let settled = place(&mut rig);
    assert!(
        (soon.0 - settled.0).abs() < 1.0 && (soon.1 - settled.1).abs() < 1.0,
        "it went from {soon:?} to {settled:?}"
    );
}

/// One long result of every kind that has a view of its own.
fn kinds() -> Vec<(&'static str, String, String)> {
    let lines: String = (1..=300).map(|n| format!("line {n}\\n")).collect();
    let many = |one: &str| vec![one.to_string(); 80].join(",");
    vec![
        (
            "shell_execute",
            r#"{"command":"cargo test"}"#.into(),
            format!(r#"{{"command":"cargo test","stdout":"\u001b[32mok\u001b[0m\n{lines}","exitCode":1}}"#),
        ),
        (
            "file_edit",
            format!(r#"{{"edits":[{{"path":"a.rs","old_string":"{lines}","new_string":"{}"}}]}}"#, lines.replace("line", "word")),
            r#"{"success":true}"#.into(),
        ),
        (
            "file_read",
            r#"{"path":"a.rs"}"#.into(),
            format!(r#"{{"files":[{{"path":"a.rs","content":"{lines}","lines":300}}]}}"#),
        ),
        (
            "grep",
            r#"{"pattern":"x"}"#.into(),
            format!(r#"{{"matches":[{}]}}"#, many(r#"{"file":"a.rs","lineNumber":1,"content":"x"}"#)),
        ),
        (
            "TaskUpdate",
            "{}".into(),
            format!(r#"{{"items":[{}]}}"#, many(r#"{"content":"A step","status":"in_progress"}"#)),
        ),
        (
            "auroro_websearch",
            r#"{"query":"x"}"#.into(),
            // The engine's own shape: an answer with the results at the top was
            // made up here, and the real one was drawn as its raw data.
            format!(
                r#"{{"action":"search","query":"x","success":true,"search":{{"query":"x","engine":"duckduckgo","count":80,"results":[{}]}}}}"#,
                many(r#"{"rank":1,"title":"A page","url":"https://example.com/a","displayUrl":"example.com","snippet":"words"}"#)
            ),
        ),
        (
            "auroro_websearch",
            r#"{"url":"https://example.com/a"}"#.into(),
            format!(
                r##"{{"action":"fetch","success":true,"document":{{"title":"A page with a title that is far longer than the head of any result has room for, however wide it is","url":"https://example.com/a","kind":"article","content":"# Heading\n\n{}","totalChars":9000,"offset":0,"hasMore":true}}}}"##,
                "Words of the page.\\n\\n".repeat(80)
            ),
        ),
    ]
}

#[gpui_kit::test]
fn every_result_view_opens_in_place_and_scrolls_inside_itself(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    let mut items = history();
    items.push(user("u", "Go", true));
    for (n, (tool_name, args, result)) in kinds().into_iter().enumerate() {
        let Item::Tool { id, name, summary, status, .. } = tool(&format!("k{n}"), tool_name, 1)
        else {
            unreachable!()
        };
        items.push(Item::Tool {
            id,
            name,
            summary,
            status,
            call: Arc::new(ToolCall {
                tool: tool_name.into(),
                args: args.into(),
                args_complete: true,
                result: Some(result.into()),
                ..ToolCall::default()
            }),
        });
    }
    // Room under the card, so it can stand at the top of the view.
    items.push(words("end", &"Done.\n\n".repeat(30)));
    rig.show(items);
    let view = rig.view.clone();
    rig.cx
        .update(|_, cx| view.update(cx, |view, cx| view.scroll_to_row(13, cx)));
    rig.settle();
    rig.click("card-head-tools-k0");
    rig.settle();
    for n in 0..kinds().len() {
        let step = format!("step-k{n}");
        let before = rig.y(&step);
        rig.click(&step);
        rig.settle();
        // Still, or up by as much as its result needs to be seen whole.
        let result = rig.at(&format!("result-k{n}"));
        let body = rig.at("card-body-tools-k0");
        let after = rig.y(&step);
        // A search is a list and a page is a document, never their raw data.
        match kinds()[n].1.as_str() {
            r#"{"query":"x"}"# => assert!(rig.find("web-hit-0").is_some(), "the search is raw data"),
            r#"{"url":"https://example.com/a"}"# => {
                assert!(rig.find("web-page").is_some(), "the page is raw data");
                // Its site and how much was read stand inside the head.
                let (place, amount) = (rig.at("web-place"), rig.at("web-amount"));
                assert!(place.size.width > px(20.) && place.right() <= amount.left() && amount.right() <= result.right());
            }
            _ => {}
        }
        assert!(
            after == before || (after < before && after >= f32::from(body.top())),
            "k{n} went from {before} to {after} on opening"
        );
        assert!(result.bottom() <= body.bottom() + px(0.5), "k{n} is cut off: {result:?}");
        let before = after;
        assert!(
            result.size.height <= px(330.),
            "k{n} is not held in its box: {result:?}"
        );
        let text = rig.y(&format!("result-text-k{n}"));
        rig.wheel(result.center(), 80.0);
        assert!(rig.y(&format!("result-text-k{n}")) < text, "k{n} did not scroll");
        assert_eq!(rig.y(&step), before, "k{n}: something outside scrolled");
        rig.click(&step);
        rig.settle();
    }
}

fn step_read(rig: &mut Rig<'_>, n: usize) {
    rig.send(vec![upsert(tool(&format!("s{n}"), "file_read", 3))]);
}

/// The body's height once everything has come to rest, 0 when it is gone.
fn body_height(rig: &mut Rig<'_>) -> f32 {
    rig.find(&format!("card-body-{CARD}"))
        .map_or(0.0, |body| f32::from(body.size.height))
}

/// A: the clicked title of a full card stays under the mouse while the turn goes
/// on, however often and however fast it is clicked. (One that is still growing
/// carries the page up, clicked or not, as today.)
#[gpui_kit::test]
fn a_clicked_title_stays_under_the_mouse_while_the_turn_goes_on(cx: &mut TestAppContext) {
    for steps in [30] {
        for gap in [2, 8, 40] {
            let mut rig = rig(cx);
            running(&mut rig, steps);
            let head = format!("card-head-{CARD}");
            let at = rig.at(&head).center();
            let title = rig.y(&head);
            let mut next = steps;
            for click in 0..4 {
                rig.cx.simulate_click(at, Modifiers::default());
                for frame in 0..gap {
                    if frame % 7 == 0 {
                        step_read(&mut rig, next);
                        next += 1;
                    }
                    rig.frame();
                    assert_eq!(
                        rig.y(&head),
                        title,
                        "steps {steps}, gap {gap}, click {click}, frame {frame}"
                    );
                }
            }
        }
    }
}

/// C: a click as the card ends never turns around.
#[gpui_kit::test]
fn a_click_as_the_card_ends_leaves_it_closed(cx: &mut TestAppContext) {
    for wait in [0, 1, 4, 10] {
        let mut rig = rig(cx);
        running(&mut rig, 30);
        let head = format!("card-head-{CARD}");
        rig.send(vec![
            upsert(words("end", "Done.")),
            upsert(user("u", "Go", true)),
            finished(),
        ]);
        rig.frames(wait);
        rig.click(&head);
        rig.settle();
        assert_eq!(body_height(&mut rig), 0.0, "clicked {wait} frames after the end");
        // Later it is an ordinary finished card.
        rig.frames(40);
        let title = rig.y(&head);
        let at = rig.at(&head).center();
        for click in 0..4 {
            rig.cx.simulate_click(at, Modifiers::default());
            rig.settle();
            assert_eq!(rig.y(&head), title, "the title moved, click {click}");
            assert_eq!(body_height(&mut rig) > 0.0, click % 2 == 0, "click {click}");
        }
    }
}

/// C: the same for an open card that ends under the mouse.
#[gpui_kit::test]
fn an_open_card_that_ends_still_closes_on_a_click(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    running(&mut rig, 30);
    let head = format!("card-head-{CARD}");
    rig.click(&head);
    rig.settle();
    rig.send(vec![upsert(user("u", "Go", true)), finished()]);
    rig.frame();
    let title = rig.y(&head);
    rig.click(&head);
    rig.settle();
    assert_eq!(body_height(&mut rig), 0.0);
    assert_eq!(rig.y(&head), title);
}

/// A long answer is written in the chat itself and does not change place when
/// it ends.
#[gpui_kit::test]
fn a_long_answer_streams_in_the_chat_and_stays_where_it_is(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    running(&mut rig, 30);
    let head = format!("card-head-{CARD}");
    let title = rig.y(&head);
    let mut text = String::new();
    let mut last = None;
    for n in 0..16 {
        text.push_str("The order is pinned by three tests and each of them passes. ");
        rig.send(vec![upsert(words("end", &text))]);
        rig.settle();
        let top = rig.y("prose-end");
        let bottom = f32::from(rig.at("prose-end").bottom());
        if let Some(last) = last {
            assert!((bottom - last as f32).abs() < 3.0, "part {n}: {bottom} after {last}");
        }
        last = Some(bottom);
        if text.len() < 500 {
            assert_eq!(rig.y(&head), title, "part {n}: the title moved for a short line");
        }
        assert!(top > rig.y(&head), "part {n}");
    }
    assert!(rig.y(&head) < title, "a long answer did not scroll the chat");
}

/// Where each step drawn now stands.
fn rows(rig: &mut Rig<'_>, steps: usize) -> Vec<Option<f32>> {
    (0..steps)
        .map(|n| rig.find(&format!("step-s{n}")).map(|b| f32::from(b.origin.y)))
        .collect()
}

/// Click the title and hold the first frame against where the rows were and
/// where they come to rest. `still`: opening may not move a row by itself. A
/// card whose window is still growing is carrying the page up as the title is
/// pressed: the first frame may carry on that way by about as much as the frame
/// before it did (a busy PC draws them further apart), never back. It goes on
/// growing: a click on the title does not stop the chat following.
#[track_caller]
fn starts_from_the_screen(rig: &mut Rig<'_>, steps: usize, still: bool, what: &str) {
    let head = format!("card-head-{CARD}");
    let earlier = rows(rig, steps);
    rig.frame();
    let before = rows(rig, steps);
    let at = rig.at(&head).center();
    rig.cx.simulate_click(at, Modifiers::default());
    rig.cx.update(|window, cx| window.render_frame(cx));
    rig.cx.run_until_parked();
    let first = rows(rig, steps);
    assert!(rig.find("latest-jump").is_none(), "{what}: the jump button showed");
    rig.settle();
    let end = rows(rig, steps);
    for n in 0..steps {
        let (Some(was), Some(now)) = (before[n], first[n]) else {
            continue;
        };
        let rest = end[n].unwrap_or(was);
        let moved = now - was;
        if still {
            let step = was - earlier[n].unwrap_or(was);
            let (low, high) = ((2.0 * step).min(0.0) - 0.6, (2.0 * step).max(0.0) + 0.6);
            assert!(
                (low..=high).contains(&moved) && rest <= now + 0.6,
                "{what}: s{n} went from {was} to {now} in the first frame (the frame before moved {step}), resting at {rest}"
            );
        } else {
            assert!(
                moved.abs() <= (rest - was).abs() * 0.3 + 2.0,
                "{what}: s{n} went from {was} to {now} in the first frame, resting at {rest}"
            );
        }
    }
}

#[gpui_kit::test]
fn opening_a_growing_card_moves_no_row(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    running(&mut rig, 3);
    // Three more at once: the newest are still under the edge.
    rig.send((3..6).map(|n| upsert(tool(&format!("s{n}"), "file_read", 3))).collect());
    rig.frames(2);
    starts_from_the_screen(&mut rig, 6, true, "open, growing");
    starts_from_the_screen(&mut rig, 6, true, "close, growing");
}

#[gpui_kit::test]
fn opening_and_closing_a_full_card_start_from_what_is_on_screen(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    running(&mut rig, 40);
    for round in 0..2 {
        starts_from_the_screen(&mut rig, 40, false, &format!("open, full, {round}"));
        starts_from_the_screen(&mut rig, 40, false, &format!("close, full, {round}"));
    }
}

/// The list cannot say where a row is between a streamed word and the next
/// frame. A click that lands there must still hold the view where it is.
#[gpui_kit::test]
fn a_click_between_a_word_and_its_frame_moves_nothing(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    running(&mut rig, 40);
    let thought = Item::Thinking {
        id: "th".into(),
        text: "Looking".into(),
        started_at: Some(2),
        duration_ms: None,
    };
    // A line under the running card: a row the list still has a place for.
    rig.send(vec![upsert(thought), upsert(words("say", "Checking one more file."))]);
    rig.settle();
    rig.click(&format!("card-head-{CARD}"));
    rig.settle();
    // Down into the card, so its own row is the one at the top edge.
    rig.wheel(point(px(400.), px(400.)), 600.);
    let (step, row) = (0..40)
        .map(|n| format!("step-s{n}"))
        .find_map(|name| {
            let row = rig.find(&name)?;
            (f32::from(row.top()) > 300.0).then_some((name, row))
        })
        .expect("a step in view");
    let before = f32::from(row.top());
    let at = point(row.left() + px(60.), row.center().y);
    let view = rig.view.clone();
    rig.cx.update(|window, cx| {
        let word = ChatEvent::TextDelta {
            chat_id: CHAT.into(),
            item_id: "th".into(),
            text: " and more".into(),
        };
        view.update(cx, |view, cx| view.apply(&word, cx));
        let down = MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        };
        let up = MouseUpEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::default(),
            click_count: 1,
        };
        window.dispatch_event(PlatformInput::MouseDown(down), cx);
        window.dispatch_event(PlatformInput::MouseUp(up), cx);
    });
    for frame in 0..30 {
        rig.frame();
        let now = rig.y(&step);
        assert!(
            (now - before).abs() <= 0.6,
            "frame {frame}: the clicked row went from {before} to {now}"
        );
    }
    let result = step.replace("step-", "result-");
    assert!(rig.find(&result).is_some(), "the click did not open it");
}

/// Faults the user test saw, kept from coming back.
#[gpui_kit::test]
fn the_chat_runs_down_to_the_bottom_of_its_view(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    running(&mut rig, 40);
    // No strip of its own under the list: an opened card is not cut above the
    // message box.
    let list = rig.at("chat-list");
    assert!(
        (f32::from(list.size.height) - 860.0).abs() < 1.0,
        "the list is {:?} tall in a window of 860",
        list.size.height
    );
}

#[gpui_kit::test]
fn the_turn_ending_folds_the_card_without_a_jump_first(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    running(&mut rig, 30);
    rig.send(vec![upsert(words("say", "Here is what I found, in one short line."))]);
    rig.settle();
    let head = format!("card-head-{CARD}");
    // At the end of the chat a shorter card moves its title down, never up: up
    // would mean the page held the written line twice for a moment.
    let mut last = rig.y(&head);
    let line = rig.y("prose-say");
    rig.send(vec![finished()]);
    // The frame the event itself draws, before any time has passed: nothing
    // has folded yet, so nothing may have moved.
    let (title, written) = (rig.y(&head), rig.y("prose-say"));
    assert!(
        (title - last).abs() <= 3.0 && (written - line).abs() <= 3.0,
        "the first frame hopped: title {last} to {title}, line {line} to {written}"
    );
    for frame in 0..40 {
        rig.frame();
        let now = rig.y(&head);
        assert!(
            // Two or three pixels of row spacing differ between a line under
            // the card and the same line in the chat; the old fault was 35.
            now >= last - 3.0,
            "frame {frame}: the title went up from {last} to {now}"
        );
        last = now;
    }
}

/// Known and open (2027-01-01, gpui-fast 0.1.24): told the scale it already has,
/// the window draws the whole chat one pixel lower (the card's head at 20, not
/// 19) and keeps it there until the next click, which puts it back. The same
/// event on the official GPUI 0.3.0 moves nothing; resizing the window moves
/// nothing on either. It happens with the engine's kept views and kept scroll
/// layers switched off too (`GPUI_VIEW_RETENTION=0`, `GPUI_SCROLL_LAYERS=0`).
/// Run it with `--ignored` after taking a newer gpui-fast.
#[gpui_kit::test]
#[ignore = "gpui-fast 0.1.24: a repeated scale event draws the chat a pixel lower"]
fn being_told_its_scale_again_moves_nothing(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    let rig = &mut rig;
    running(rig, 30);
    rig.click(&format!("card-head-{CARD}"));
    rig.settle();
    back_to_the_first(rig);
    let head = format!("card-head-{CARD}");
    let rest = rig.y(&head);
    rig.cx.simulate_scale_factor_change(1.0);
    rig.settle();
    assert_eq!(rig.y(&head), rest, "the page moved when told its scale again");
}
