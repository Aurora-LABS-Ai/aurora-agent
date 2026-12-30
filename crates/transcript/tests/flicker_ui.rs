//! Alvan, 2026-12-24: the pinned question flickered over the running work card
//! while a thought was streamed. A turn is played with motion on and the pinned
//! copy is counted over every frame that is drawn: it may come and go only when
//! the chat moves.

use std::sync::Arc;
use std::time::Duration;

use aurora_chat_model::{ChatEvent, Item, ToolCall, ToolStatus, Transcript};
use aurora_transcript::TranscriptView;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    point, px, size, AppContext as _, Entity, Modifiers, ScrollDelta, ScrollEvent, TestAppContext,
    VisualTestContext,
};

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
    Rig {
        cx,
        view: view.expect("a view"),
    }
}

impl Rig<'_> {
    fn frame(&mut self) {
        std::thread::sleep(Duration::from_millis(16)); // theme-exempt: a test frame
        self.cx.update(|window, cx| window.render_frame(cx));
        self.cx.run_until_parked();
    }

    fn frames(&mut self, many: usize) {
        for _ in 0..many {
            self.frame();
        }
    }

    fn send(&mut self, event: ChatEvent) {
        let view = self.view.clone();
        self.cx
            .update(|_, cx| view.update(cx, |view, cx| view.apply(&event, cx)));
        self.cx.run_until_parked();
    }

    fn changes(&mut self) -> usize {
        self.view.read_with(self.cx, |view, _| view.pin_changes())
    }

    fn showing(&mut self) -> bool {
        self.view.read_with(self.cx, |view, _| view.pin_showing())
    }

    /// Positive `by` reads toward the newest.
    fn wheel(&mut self, by: f32) {
        let at = point(px(400.), px(300.));
        self.cx.simulate_mouse_move(at, None, Modifiers::default());
        self.cx.simulate_event(ScrollEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.), px(-by))),
            ..Default::default()
        });
        self.frames(6);
    }

    /// A thought written a few words at a time; a frame on its own between the
    /// words, as the spinner and the shimmer draw one in the window. Returns how
    /// often the "Latest" button came or went, looking at every frame.
    fn stream(&mut self, deltas: usize) -> usize {
        let mut there = self.cx.debug_bounds("latest-jump").is_some();
        let mut flips = 0;
        // A copy sliding away stays drawn, off the top. Left out of one frame it
        // forgets how far it had slid and leaves all over again: in the window
        // that was the flicker, with nothing else changing.
        let copy = self.cx.debug_bounds("pinned-question").is_some();
        for _ in 0..deltas {
            self.send(ChatEvent::TextDelta {
                chat_id: "test".into(),
                item_id: "th".into(),
                text: " and more words about the window".into(),
            });
            for looked in 0..3 {
                // First the frame the words themselves draw.
                if looked > 0 {
                    self.frame();
                }
                let now = self.cx.debug_bounds("latest-jump").is_some();
                flips += usize::from(now != there);
                there = now;
                assert_eq!(
                    self.cx.debug_bounds("pinned-question").is_some(),
                    copy,
                    "the pinned copy was dropped from a frame and will replay its slide"
                );
            }
        }
        flips
    }

    /// A question of `lines` lines, then thirty steps, one at a time.
    fn start(&mut self, lines: usize) {
        let text = vec!["Why does the window feel light?"; lines].join("\n");
        let view = self.view.clone();
        self.cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.show(
                    Transcript {
                        chat_id: "test".into(),
                        title: "Test".into(),
                        items: vec![Item::User {
                            id: "u".into(),
                            text: text.into(),
                            started_at: Some(1),
                            ended_at: None,
                            pictures: Vec::new(),
                        }],
                    },
                    cx,
                )
            })
        });
        self.frames(2);
        self.send(ChatEvent::TurnStarted {
            chat_id: "test".into(),
            turn_id: "t".into(),
            started_at: 1,
        });
        for n in 0..30 {
            self.send(ChatEvent::ItemUpsert {
                chat_id: "test".into(),
                item: step(n),
            });
            self.frames(3);
        }
        self.send(ChatEvent::ItemUpsert {
            chat_id: "test".into(),
            item: Item::Thinking {
                id: "th".into(),
                text: "Looking".into(),
                started_at: Some(2),
                duration_ms: None,
            },
        });
        // The card grows to its full height.
        self.frames(90);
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

/// One turn, start to end, with every rule asked of the pinned copy.
fn a_turn(rig: &mut Rig<'_>, height: f32, lines: usize, open: bool) -> Vec<String> {
    let case = format!("{height} high, {lines} lines, card {}", if open { "open" } else { "closed" });
    let mut wrong = Vec::new();
    // Apply the test viewport height before snapshotting `changes` so resizing
    // the previous iteration's chat is not counted as a flicker in this turn.
    rig.cx.simulate_resize(size(px(820.), px(height)));
    let before = rig.changes();
    rig.start(lines);
    let grown = rig.changes() - before;
    // It may stay while its own place goes past the edge, then leaves once.
    if grown > 2 || rig.showing() {
        wrong.push(format!(
            "{case}: {grown} changes while the card grew, showing {} at its end",
            rig.showing()
        ));
    }
    if open {
        let view = rig.view.clone();
        rig.cx
            .update(|_, cx| view.update(cx, |view, cx| view.toggle_newest_card(cx)));
        rig.frames(30);
    }

    let before = rig.changes();
    let latest = rig.stream(25);
    // A card opened by a click holds the view still, so the button may arrive
    // once, when what is written first passes the bottom edge.
    if latest > usize::from(open) {
        wrong.push(format!("{case}: \"Latest\" came or went {latest} times while streaming"));
    }
    if rig.changes() != before || rig.showing() {
        wrong.push(format!(
            "{case}: {} changes while the thought streamed, showing {}",
            rig.changes() - before,
            rig.showing()
        ));
    }

    // The reader scrolls up, a little: the question's place stays past the edge
    // or just crosses it.
    // Over an open card the wheel goes through its steps first, then to the chat.
    let before = rig.changes();
    rig.wheel(-30.);
    for _ in 0..80 {
        if !open || rig.showing() {
            break;
        }
        rig.wheel(-30.);
    }
    let latest = rig.stream(15);
    if latest != 0 {
        wrong.push(format!("{case}: \"Latest\" came or went {latest} times after scrolling up"));
    }
    let came = rig.changes() - before;
    if came != 1 || !rig.showing() {
        wrong.push(format!(
            "{case}: {came} changes after scrolling up, showing {}",
            rig.showing()
        ));
    }

    let before = rig.changes();
    rig.wheel(100.);
    for _ in 0..40 {
        if !open || !rig.showing() {
            break;
        }
        rig.wheel(100.);
    }
    let latest = rig.stream(15);
    if latest != 0 {
        wrong.push(format!("{case}: \"Latest\" came or went {latest} times back at the end"));
    }
    let went = rig.changes() - before;
    if went != 1 || rig.showing() {
        wrong.push(format!(
            "{case}: {went} changes after scrolling down again, showing {}",
            rig.showing()
        ));
    }

    let before = rig.changes();
    rig.send(ChatEvent::TurnFinished {
        chat_id: "test".into(),
        turn_id: "t".into(),
    });
    rig.frames(30);
    if rig.changes() != before {
        wrong.push(format!(
            "{case}: {} changes at turn end",
            rig.changes() - before
        ));
    }
    wrong
}

/// Alvan's turn, in the order the window drives the view: a long chat read back
/// some way, then a new one, `TurnStarted` before his message, steps in named
/// chapters, then a long thought.
fn as_the_window_does_it(rig: &mut Rig<'_>, height: f32) {
    rig.cx.simulate_resize(size(px(820.), px(height)));
    let view = rig.view.clone();
    let show = |rig: &mut Rig<'_>, id: &str, items: Vec<Item>| {
        rig.cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.show(
                    Transcript {
                        chat_id: id.into(),
                        title: "Test".into(),
                        items,
                    },
                    cx,
                );
                view.set_running(false, cx);
            })
        });
        rig.frames(3);
    };
    let old = (0..30)
        .flat_map(|n| {
            [
                Item::User { id: format!("o{n}"), text: "Before".into(), started_at: Some(1), ended_at: Some(2), pictures: Vec::new() },
                Item::Assistant { id: format!("a{n}"), markdown: "An answer.\n\nWith more lines.\n\nAnd more.".into() },
            ]
        })
        .collect();
    show(rig, "old", old);
    rig.wheel(-400.);
    show(rig, "test", Vec::new());
    rig.send(ChatEvent::TurnStarted { chat_id: "test".into(), turn_id: "t".into(), started_at: 1 });
    rig.send(ChatEvent::ItemUpsert {
        chat_id: "test".into(),
        item: Item::User {
            id: "u".into(),
            text: "Explain the architecture of the workspace, focusing on the main modules, data flow, and how the primary features are organized.".into(),
            started_at: Some(1),
            ended_at: None,
            pictures: Vec::new(),
        },
    });
    rig.frames(20);
    for n in 0..30 {
        let item = if n % 7 == 1 {
            Item::Tool {
                id: format!("s{n}"),
                name: "chapter".into(),
                summary: String::new(),
                status: ToolStatus::Done,
                call: Arc::new(ToolCall {
                    tool: "chapter".into(),
                    args: format!("{{\"title\": \"Part {n}\"}}").into(),
                    args_complete: true,
                    result: Some("ok".into()),
                    ..ToolCall::default()
                }),
            }
        } else {
            step(n)
        };
        rig.send(ChatEvent::ItemUpsert { chat_id: "test".into(), item });
        rig.frames(if n % 3 == 0 { 4 } else { 1 });
    }
    rig.send(ChatEvent::ItemUpsert {
        chat_id: "test".into(),
        item: Item::Thinking { id: "th".into(), text: "Looking".into(), started_at: Some(2), duration_ms: None },
    });
    rig.frames(90);
}

/// A fast model: every frame that is drawn follows a new word or step, so the
/// list never has a place for the card when `render` asks. The card must still
/// learn how tall to be, and take the question away.
#[gpui_kit::test]
fn a_stream_with_no_quiet_frame_still_takes_the_question_away(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.cx.simulate_resize(size(px(820.), px(600.)));
    let view = rig.view.clone();
    rig.cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.show(
                Transcript {
                    chat_id: "test".into(),
                    title: "Test".into(),
                    items: vec![Item::User {
                        id: "u".into(),
                        text: "Why does the window feel light?".into(),
                        started_at: Some(1),
                        ended_at: None,
                        pictures: Vec::new(),
                    }],
                },
                cx,
            )
        })
    });
    rig.send(ChatEvent::TurnStarted { chat_id: "test".into(), turn_id: "t".into(), started_at: 1 });
    for n in 0..30 {
        rig.send(ChatEvent::ItemUpsert { chat_id: "test".into(), item: step(n) });
    }
    rig.send(ChatEvent::ItemUpsert {
        chat_id: "test".into(),
        item: Item::Thinking { id: "th".into(), text: "Looking".into(), started_at: Some(2), duration_ms: None },
    });
    for _ in 0..150 {
        std::thread::sleep(Duration::from_millis(16)); // theme-exempt: a test frame
        rig.send(ChatEvent::TextDelta {
            chat_id: "test".into(),
            item_id: "th".into(),
            text: " and more".into(),
        });
    }
    assert!(!rig.showing(), "the question is still pinned over the card");
}

/// Chapters arriving while the view is full: the question must be away, and
/// stay away.
#[gpui_kit::test]
fn a_new_chat_after_a_scrolled_one_leaves_the_question_away(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    for height in [600., 900.] {
        as_the_window_does_it(&mut rig, height);
        assert!(!rig.showing(), "{height} high: the question is still pinned over the card");
        let before = rig.changes();
        rig.stream(25);
        assert_eq!(rig.changes(), before, "{height} high: it came or went while streaming");
    }
}

/// Two turns in one window: the card left closed, then opened.
fn the_question_does_not_flicker(cx: &mut TestAppContext, height: f32, lines: usize) {
    let mut rig = rig(cx);
    let mut wrong = a_turn(&mut rig, height, lines, false);
    wrong.extend(a_turn(&mut rig, height, lines, true));
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

// One test for each size, so that they run side by side: together they took
// more than three minutes.
#[gpui_kit::test]
fn no_flicker_in_a_low_window_with_one_line(cx: &mut TestAppContext) {
    the_question_does_not_flicker(cx, 600., 1);
}

#[gpui_kit::test]
fn no_flicker_in_a_low_window_with_six_lines(cx: &mut TestAppContext) {
    the_question_does_not_flicker(cx, 600., 6);
}

#[gpui_kit::test]
fn no_flicker_in_a_low_window_with_forty_lines(cx: &mut TestAppContext) {
    the_question_does_not_flicker(cx, 600., 40);
}

#[gpui_kit::test]
fn no_flicker_in_a_high_window_with_one_line(cx: &mut TestAppContext) {
    the_question_does_not_flicker(cx, 900., 1);
}

#[gpui_kit::test]
fn no_flicker_in_a_high_window_with_six_lines(cx: &mut TestAppContext) {
    the_question_does_not_flicker(cx, 900., 6);
}

#[gpui_kit::test]
fn no_flicker_in_a_high_window_with_forty_lines(cx: &mut TestAppContext) {
    the_question_does_not_flicker(cx, 900., 40);
}
