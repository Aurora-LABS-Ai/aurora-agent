//! What a click moves, frame by frame: a result comes out of its row and folds
//! back into it, "Jump to latest" travels, and a command that was sent to the
//! background is not shown as finished (Alvan, 2026-12-29).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use aurora_chat_model::{ChatEvent, Item, ToolCall, ToolStatus, Transcript};
use aurora_transcript::{Options, RunState, TextPace, TranscriptView};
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
            let options = Options { text_pace: TextPace::Instant, work_cards: false, ..Options::default() };
            view.set_options(options, cx);
            view
        });
        view = Some(transcript.clone());
        Root::new(transcript, window, cx)
    });
    cx.simulate_resize(size(px(820.), px(700.)));
    let mut rig = Rig { cx, view: view.expect("a view") };
    rig.frames(2);
    rig
}

impl Rig<'_> {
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

    fn with(&mut self, change: impl FnOnce(&mut TranscriptView, &mut gpui_kit::Context<TranscriptView>)) {
        let view = self.view.clone();
        self.cx.update(|_, cx| view.update(cx, change));
    }

    fn show(&mut self, items: Vec<Item>) {
        self.with(|view, cx| {
            view.show(Transcript { chat_id: CHAT.into(), title: "Test".into(), items }, cx)
        });
        self.frames(30);
    }

    fn bounds(&mut self, selector: &str) -> Option<gpui_kit::Bounds<gpui_kit::Pixels>> {
        self.cx.debug_bounds(Box::leak(selector.to_string().into_boxed_str()))
    }

    fn y(&mut self, selector: &str) -> f32 {
        f32::from(self.bounds(selector).unwrap_or_else(|| panic!("{selector} is not drawn")).top())
    }

    fn click(&mut self, selector: &str) {
        let at = self.bounds(selector).unwrap_or_else(|| panic!("{selector} is not drawn"));
        let name = point(at.left() + at.size.width.min(px(60.)) / 2.0, at.center().y);
        self.cx.simulate_click(name, Modifiers::default());
    }

    fn wheel(&mut self, by: f32) {
        let at = point(px(400.), px(300.));
        self.cx.simulate_mouse_move(at, None, Modifiers::default());
        self.cx.simulate_event(ScrollEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.), px(-by))),
            ..Default::default()
        });
    }
}

fn user(id: &str) -> Item {
    Item::User { id: id.into(), text: "Go".into(), started_at: Some(1), ended_at: Some(2_000), pictures: Vec::new() }
}

fn reply(id: &str, paragraphs: usize) -> Item {
    Item::Assistant {
        id: id.into(),
        markdown: (0..paragraphs).map(|n| format!("Paragraph {n}.")).collect::<Vec<_>>().join("\n\n"),
    }
}

fn call(id: &str, tool: &str, result: &str) -> Item {
    Item::Tool {
        id: id.into(),
        name: tool.into(),
        summary: String::new(),
        status: ToolStatus::Done,
        call: Arc::new(ToolCall {
            tool: tool.into(),
            args: r#"{"command": "pnpm build", "path": "src/a.rs"}"#.into(),
            args_complete: true,
            result: Some(result.into()),
            ..ToolCall::default()
        }),
    }
}

fn long_result() -> String {
    (0..60).map(|n| format!("line {n}\n")).collect()
}

/// Two steps with words under them, all of it in view.
fn two_steps() -> Vec<Item> {
    vec![user("u"), call("a", "file_read", &long_result()), call("b", "file_read", &long_result()), reply("r", 2)]
}

#[gpui_kit::test]
fn a_result_comes_out_of_its_row_and_folds_back_into_it(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.show(two_steps());
    let (row, under) = (rig.y("step-a"), rig.y("step-b"));
    rig.click("step-a");
    let mut way = Vec::new();
    for _ in 0..40 {
        rig.frame();
        assert_eq!(rig.y("step-a"), row, "the row that was clicked moved");
        way.push(rig.y("step-b"));
    }
    let open = way[way.len() - 1];
    assert!(open - under > 200.0, "it did not open: {way:?}");
    assert!(way.windows(2).all(|two| two[1] >= two[0]), "it went back: {way:?}");
    let most = way.windows(2).map(|two| two[1] - two[0]).fold(way[0] - under, f32::max);
    assert!(most < (open - under) * 0.45, "it opened with a jump of {most}: {way:?}");

    rig.click("step-a");
    let mut back = Vec::new();
    for _ in 0..40 {
        rig.frame();
        assert_eq!(rig.y("step-a"), row);
        back.push(rig.y("step-b"));
    }
    assert!(back.windows(2).all(|two| two[1] <= two[0]), "{back:?}");
    assert!(back[0] > under + 100.0, "it was gone at once: {back:?}");
    assert_eq!(back[back.len() - 1], under);
    assert!(rig.bounds("result-a").is_none(), "nothing of it is left");
}

/// Alvan's recording of 2026-12-29, 19:32: the words of an opened result stood a
/// pixel further left from the moment it had finished opening. His spacing puts
/// them on a fraction of a pixel.
#[gpui_kit::test]
fn the_words_of_a_result_stand_still_sideways_as_it_arrives(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.cx.update(|_, cx| {
        let mut settings = aurora_theme::get(cx).settings.clone();
        settings.spacing = aurora_theme::Density::Compact;
        aurora_theme::apply(cx, &settings);
    });
    let mut moved = Vec::new();
    for (scale, cards) in [(1.5, true), (1.25, false)] {
        rig.cx.simulate_scale_factor_change(scale);
        rig.with(|view, cx| {
            let options = Options { text_pace: TextPace::Instant, work_cards: cards, ..Options::default() };
            view.set_options(options, cx);
        });
        // Every width a real window has: whole pixels of the screen.
        for width in 1501..1505 {
            let width = width as f32 / scale;
            rig.cx.simulate_resize(size(px(width), px(700.)));
            rig.show(two_steps());
            if cards && rig.bounds("step-a").is_none() {
                rig.click("card-head-tools-a");
                rig.frames(30);
            }
            rig.click("step-a");
            let mut at = Vec::new();
            for _ in 0..34 {
                rig.frame();
                let words = rig.bounds("result-text-a").expect("the words");
                at.push((f32::from(words.left()), f32::from(words.size.width)));
            }
            if at.iter().any(|now| *now != at[0]) {
                moved.push((scale, cards, width, at[0], at[at.len() - 1]));
            }
            rig.click("step-a");
            rig.frames(34);
        }
    }
    assert!(moved.is_empty(), "(scale, cards, width, opening, open): {moved:?}");
}

#[gpui_kit::test]
fn a_second_click_half_way_turns_it_round(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.show(two_steps());
    let under = rig.y("step-b");
    rig.click("step-a");
    rig.frames(5);
    let half = rig.y("step-b");
    assert!(half > under, "it is opening");
    rig.click("step-a");
    let mut way = vec![half];
    for _ in 0..40 {
        rig.frame();
        way.push(rig.y("step-b"));
    }
    let most = way.windows(2).map(|two| (two[1] - two[0]).abs()).fold(0.0, f32::max);
    assert!(most < 120.0, "it jumped by {most}: {way:?}");
    assert_eq!(way[way.len() - 1], under);
}

#[gpui_kit::test]
fn the_page_goes_along_while_the_last_step_opens(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    let mut items = vec![user("u"), reply("r", 30)];
    items.push(call("z", "file_read", &long_result()));
    rig.show(items);
    let bottom = f32::from(rig.bounds("chat-list").expect("the list").bottom());
    let row = rig.y("step-z");
    rig.click("step-z");
    let mut way = vec![row];
    for _ in 0..60 {
        rig.frame();
        way.push(rig.y("step-z"));
    }
    assert!(way.windows(2).all(|two| two[1] <= two[0] + 0.7), "the page turned round: {way:?}");
    let result = rig.bounds("result-z").expect("the result");
    assert!(f32::from(result.bottom()) <= bottom, "it is cut off at {:?}, the view ends at {bottom}", result.bottom());
    rig.click("step-z");
    rig.frames(70);
    assert_eq!(rig.y("step-z"), row, "not back where it was");
}

#[gpui_kit::test]
fn jump_to_latest_travels_there_and_a_scroll_stops_it(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.show(vec![user("u"), reply("r", 120)]);
    let end = f32::from(rig.bounds("prose-r").expect("the reply").bottom());
    let near = |rig: &mut Rig<'_>| f32::from(rig.bounds("prose-r").expect("the reply").bottom());
    rig.wheel(-2_000.0);
    rig.frames(3);
    rig.click("latest-jump");
    let mut way = Vec::new();
    for _ in 0..70 {
        rig.frame();
        way.push(near(&mut rig));
    }
    assert!(way.iter().filter(|at| **at > end + 1.0).count() > 6, "it was there at once: {way:?}");
    assert!(way.windows(2).all(|two| two[1] <= two[0] + 0.7), "{way:?}");
    assert_eq!(way[way.len() - 1], end);
    assert!(rig.bounds("latest-jump").is_none());

    rig.wheel(-600.0);
    rig.frames(3);
    rig.click("latest-jump");
    rig.frames(4);
    rig.wheel(-50.0);
    rig.frames(2);
    let held = near(&mut rig);
    rig.frames(20);
    assert_eq!(near(&mut rig), held, "it went on after the reader took the page");
}

#[gpui_kit::test]
fn a_command_sent_to_the_background_is_shown_as_running(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    let moved = r#"{"success":true,"detached":true,"processId":"k","stdout":"ready"}"#;
    rig.show(vec![user("u"), call("k", "shell_execute", moved), reply("r", 1)]);
    let runs = |state| HashMap::from([("k".to_string(), state)]);
    rig.with(|view, cx| view.set_runs(runs(RunState::Running), cx));
    rig.frames(2);
    assert!(rig.bounds("step-away-k").is_some(), "an open ring, no tick");
    assert!(rig.bounds("step-outcome-k").is_some(), "and it says so");
    rig.with(|view, cx| view.set_runs(runs(RunState::Ended(Some(0))), cx));
    rig.frames(2);
    assert!(rig.bounds("step-away-k").is_none(), "it is over");
}

#[gpui_kit::test]
fn a_running_step_says_for_how_long(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64;
    rig.show(Vec::new());
    let running = |id: &str, ago: i64| {
        let Item::Tool { id, name, summary, call, .. } = call(id, "shell_execute", "") else { unreachable!() };
        let call = ToolCall { result: None, started_ms: Some(now - ago), ..(*call).clone() };
        let item = Item::Tool { id, name, summary, status: ToolStatus::Running, call: Arc::new(call) };
        ChatEvent::ItemUpsert { chat_id: CHAT.into(), item }
    };
    let events = [
        ChatEvent::TurnStarted { chat_id: CHAT.into(), turn_id: "t".into(), started_at: now },
        running("young", 500),
        running("old", 14_000),
    ];
    rig.with(|view, cx| events.iter().for_each(|event| view.apply(event, cx)));
    rig.frames(2);
    assert!(rig.bounds("step-time-young").is_none(), "most steps are over before it matters");
    assert!(rig.bounds("step-time-old").is_some());
}
