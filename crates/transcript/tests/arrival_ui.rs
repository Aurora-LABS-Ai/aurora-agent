//! The three saved choices about how a reply arrives (Preferences → Transcript):
//! steps opening their own room, one live line for a run of calls, and the pace
//! of streamed text.

use std::sync::Arc;
use std::time::Duration;

use aurora_chat_model::{ChatEvent, Item, ToolCall, ToolStatus, Transcript};
use aurora_transcript::{Options, TextPace, TranscriptView};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{px, size, AppContext as _, Entity, Modifiers, TestAppContext, VisualTestContext};

const CHAT: &str = "test";

struct Rig<'a> {
    cx: &'a mut VisualTestContext,
    view: Entity<TranscriptView>,
}

fn rig<'a>(cx: &'a mut TestAppContext, options: Options) -> Rig<'a> {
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
    cx.simulate_resize(size(px(820.), px(860.)));
    let mut rig = Rig { cx, view: view.expect("a view") };
    let view = rig.view.clone();
    rig.cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.set_options(options, cx);
            view.show(
                Transcript { chat_id: CHAT.into(), title: "Test".into(), items: Vec::new() },
                cx,
            );
        })
    });
    rig.frames(2);
    rig
}

impl Rig<'_> {
    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            std::thread::sleep(Duration::from_millis(16)); // theme-exempt: a test frame
            self.cx.update(|window, cx| window.render_frame(cx));
            self.cx.run_until_parked();
        }
    }

    /// Events, with no frame drawn after them.
    fn apply(&mut self, events: Vec<ChatEvent>) {
        let view = self.view.clone();
        self.cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                for event in &events {
                    view.apply(event, cx);
                }
            })
        });
    }

    fn send(&mut self, events: Vec<ChatEvent>) {
        self.apply(events);
        self.frames(40);
    }

    fn has(&mut self, selector: &str) -> bool {
        self.cx
            .debug_bounds(Box::leak(selector.to_string().into_boxed_str()))
            .is_some()
    }

    fn shown(&mut self, id: &str) -> usize {
        let view = self.view.clone();
        self.cx
            .update(|_, cx| view.read(cx).shown_text(id))
            .expect("the reply")
    }
}

fn upsert(item: Item) -> ChatEvent {
    ChatEvent::ItemUpsert { chat_id: CHAT.into(), item }
}

fn started() -> ChatEvent {
    ChatEvent::TurnStarted { chat_id: CHAT.into(), turn_id: "t".into(), started_at: 1 }
}

fn user() -> Item {
    Item::User {
        id: "u".into(),
        text: "Go".into(),
        started_at: Some(1_700_000_000_000),
        ended_at: None,
        pictures: Vec::new(),
    }
}

fn words(id: &str, text: &str) -> Item {
    Item::Assistant { id: id.into(), markdown: text.into() }
}

fn read(id: &str) -> Item {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("a clock")
        .as_millis() as i64;
    Item::Tool {
        id: id.into(),
        name: "file_read".into(),
        summary: String::new(),
        status: ToolStatus::Done,
        call: Arc::new(ToolCall {
            tool: "file_read".into(),
            args: "{\"path\":\"a.rs\"}".into(),
            args_complete: true,
            result: Some("ok".into()),
            started_ms: Some(now),
            ..ToolCall::default()
        }),
    }
}

fn plain() -> Options {
    Options { work_cards: false, spine: false, ..Options::default() }
}

fn more(id: &str, text: &str) -> ChatEvent {
    ChatEvent::TextDelta { chat_id: CHAT.into(), item_id: id.into(), text: text.into() }
}

#[gpui_kit::test]
fn eased_text_comes_on_over_several_frames_and_ends_whole(cx: &mut TestAppContext) {
    let mut rig = rig(cx, Options { text_pace: TextPace::Eased, ..plain() });
    rig.send(vec![started(), upsert(user()), upsert(words("w", "Well. "))]);
    let burst = "word ".repeat(200);
    let full = "Well. ".len() + burst.len();
    // Read as the words land, before any frame: a test window draws its own
    // frames without waiting for a screen, so the pace itself is proven in
    // `reveal.rs`.
    let view = rig.view.clone();
    let landed = rig.cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.apply(&more("w", &burst), cx);
            view.shown_text("w")
        })
    });
    assert_eq!(landed, Some("Well. ".len()), "a burst is not dumped where it lands");
    rig.frames(90);
    assert_eq!(rig.shown("w"), full);
}

#[gpui_kit::test]
fn anything_after_the_words_shows_them_whole_at_once(cx: &mut TestAppContext) {
    let mut rig = rig(cx, Options { text_pace: TextPace::Eased, ..plain() });
    rig.send(vec![started(), upsert(user()), upsert(words("w", "Well. "))]);
    let burst = "word ".repeat(200);
    rig.apply(vec![more("w", &burst), upsert(read("a"))]);
    assert_eq!(rig.shown("w"), "Well. ".len() + burst.len());
}

#[gpui_kit::test]
fn instant_text_is_there_the_moment_it_lands(cx: &mut TestAppContext) {
    let mut rig = rig(cx, plain());
    rig.send(vec![started(), upsert(user()), upsert(words("w", "Well. "))]);
    rig.apply(vec![more("w", "All of it.")]);
    assert_eq!(rig.shown("w"), "Well. All of it.".len());
}

#[gpui_kit::test]
fn a_live_run_is_one_line_and_folds_where_it_stood(cx: &mut TestAppContext) {
    let mut rig = rig(cx, Options { live_line: true, ..plain() });
    rig.send(vec![started(), upsert(user()), upsert(read("a"))]);
    assert!(rig.has("step-a") && !rig.has("live-line-tools-a"), "one call is one row");
    rig.send(vec![upsert(read("b")), upsert(read("c"))]);
    assert!(rig.has("live-line-tools-a"));
    assert!(rig.has("step-c") && !rig.has("step-a") && !rig.has("step-b"), "the newest only");
    rig.send(vec![upsert(words("w", "Read them."))]);
    assert!(rig.has("run-head-tools-a") && !rig.has("step-c"), "folded, never burst open");
}

#[gpui_kit::test]
fn the_count_on_the_live_line_opens_every_call(cx: &mut TestAppContext) {
    let mut rig = rig(cx, Options { live_line: true, ..plain() });
    rig.send(vec![started(), upsert(user()), upsert(read("a")), upsert(read("b"))]);
    let line = rig.cx.debug_bounds("live-line-tools-a").expect("the line");
    let count = gpui_kit::point(line.right() - px(20.), line.top() + px(10.));
    rig.cx.simulate_click(count, Modifiers::default());
    rig.frames(20);
    assert!(rig.has("step-a") && rig.has("step-b") && rig.has("run-head-tools-a"));
}

#[gpui_kit::test]
fn with_smooth_arrival_a_finished_run_stays_open_a_moment(cx: &mut TestAppContext) {
    let mut rig = rig(cx, Options { smooth_tools: true, ..plain() });
    rig.send(vec![started(), upsert(user())]);
    rig.send(vec![upsert(read("a")), upsert(read("b")), upsert(read("c"))]);
    assert!(rig.has("step-c"));
    // Few frames: the pause is short.
    rig.apply(vec![upsert(words("w", "Reading done."))]);
    rig.frames(2);
    assert!(rig.has("step-c"), "not folded in the same breath");
    std::thread::sleep(Duration::from_millis(700));
    rig.cx.executor().advance_clock(Duration::from_millis(700));
    rig.frames(10);
    assert!(rig.has("run-head-tools-a") && !rig.has("step-c"));
}

#[gpui_kit::test]
fn without_smooth_arrival_it_folds_at_once(cx: &mut TestAppContext) {
    let mut rig = rig(cx, plain());
    rig.send(vec![started(), upsert(user())]);
    rig.send(vec![upsert(read("a")), upsert(read("b")), upsert(read("c"))]);
    assert!(!rig.has("arriving-c"));
    rig.send(vec![upsert(words("w", "Reading done."))]);
    assert!(!rig.has("step-c"));
}

#[gpui_kit::test]
fn a_finished_chapter_says_how_long_it_took_without_work_cards(cx: &mut TestAppContext) {
    let mut rig = rig(cx, plain());
    let chapter = |id: &str, at: i64| Item::Tool {
        id: id.into(),
        name: "chapter".into(),
        summary: String::new(),
        status: ToolStatus::Done,
        call: Arc::new(ToolCall {
            tool: "chapter".into(),
            args: format!("{{\"title\":\"{id}\"}}").into(),
            args_complete: true,
            result: Some("ok".into()),
            started_ms: Some(at),
            ..ToolCall::default()
        }),
    };
    let asked = Item::User {
        id: "u".into(),
        text: "Go".into(),
        started_at: Some(1_000),
        ended_at: Some(90_000),
        pictures: Vec::new(),
    };
    let view = rig.view.clone();
    rig.cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.show(
                Transcript {
                    chat_id: CHAT.into(),
                    title: "Test".into(),
                    items: vec![asked, chapter("c1", 2_000), chapter("c2", 30_000), words("w", "Done.")],
                },
                cx,
            )
        })
    });
    rig.frames(10);
    assert!(rig.has("chapter-took-c1") && rig.has("chapter-took-c2"));
}

#[gpui_kit::test]
fn an_element_marked_in_the_words_has_its_hover_text(cx: &mut TestAppContext) {
    let mut rig = rig(cx, plain());
    let view = rig.view.clone();
    rig.cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.show(
                Transcript {
                    chat_id: CHAT.into(),
                    title: "Test".into(),
                    items: vec![Item::User {
                        id: "u".into(),
                        text: "make @element:1 bigger".into(),
                        started_at: None,
                        ended_at: None,
                        pictures: Vec::new(),
                    }],
                },
                cx,
            );
            let chip = aurora_transcript::Chip {
                kind: "element".into(),
                title: "<button> Save".into(),
                marker: Some("@element:1".into()),
                hint: Some("selector: #save".into()),
            };
            view.set_chips([("u".to_string(), vec![chip])].into(), cx);
        })
    });
    rig.frames(10);
    assert!(rig.has("pill-u-0"));
}

#[gpui_kit::test]
fn a_new_step_of_a_running_turn_opens_its_room_when_asked(cx: &mut TestAppContext) {
    let mut rig = rig(cx, Options { smooth_tools: true, ..plain() });
    rig.send(vec![started(), upsert(user())]);
    rig.send(vec![upsert(read("a"))]);
    assert!(rig.has("arriving-a"));
}
