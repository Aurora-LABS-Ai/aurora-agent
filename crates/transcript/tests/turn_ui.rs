//! Retry on a failed turn, "Stop waiting", a long message and a folded chapter
//! that stays folded.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use aurora_chat_model::{ChatEvent, Item, ToolCall, ToolStatus, Transcript};
use aurora_transcript::{TranscriptEvent, TranscriptView};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{px, size, AppContext as _, Entity, Modifiers, TestAppContext, VisualTestContext};

struct Rig<'a> {
    cx: &'a mut VisualTestContext,
    view: Entity<TranscriptView>,
    asked: Rc<RefCell<Vec<TranscriptEvent>>>,
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as i64)
}

fn rig(cx: &mut TestAppContext) -> Rig<'_> {
    cx.update(|cx| {
        gpui_kit::init(cx);
        aurora_theme::init(cx, aurora_theme::Appearance::Dark);
    });
    let asked = Rc::new(RefCell::new(Vec::new()));
    let seen = asked.clone();
    let mut view = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let transcript = cx.new(|cx| TranscriptView::new(window, cx));
        cx.subscribe(&transcript, move |_, _, event: &TranscriptEvent, _| {
            seen.borrow_mut().push(event.clone());
        })
        .detach();
        view = Some(transcript.clone());
        Root::new(transcript, window, cx)
    });
    cx.simulate_resize(size(px(820.), px(700.)));
    let view = view.expect("a view");
    cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.offer_retry(true, cx);
            view.offer_stop_waiting(true, cx);
        })
    });
    Rig { cx, view, asked }
}

impl Rig<'_> {
    fn frames(&mut self) {
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(16)); // theme-exempt: a test frame
            self.cx.update(|window, cx| window.render_frame(cx));
            self.cx.run_until_parked();
        }
    }

    fn show(&mut self, items: Vec<Item>) {
        let view = self.view.clone();
        self.cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.show(
                    Transcript {
                        chat_id: "test".into(),
                        title: "Test".into(),
                        items,
                    },
                    cx,
                )
            })
        });
        self.frames();
    }

    fn apply(&mut self, event: ChatEvent) {
        let view = self.view.clone();
        self.cx
            .update(|_, cx| view.update(cx, |view, cx| view.apply(&event, cx)));
        self.frames();
    }

    fn click(&mut self, selector: &'static str) {
        let at = self
            .cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is not drawn"));
        self.cx.simulate_click(at.center(), Modifiers::default());
        self.frames();
    }

    fn drawn(&mut self, selector: &'static str) -> bool {
        self.cx.debug_bounds(selector).is_some()
    }

    fn asked(&mut self) -> Vec<TranscriptEvent> {
        std::mem::take(&mut self.asked.borrow_mut())
    }
}

fn user(text: &str, ended: bool) -> Item {
    Item::User {
        id: "u".into(),
        text: text.into(),
        started_at: Some(1),
        ended_at: ended.then_some(2_000),
        pictures: Vec::new(),
    }
}

fn tool(id: &str, name: &str, args: &str, status: ToolStatus, ran_for_ms: i64) -> Item {
    let done = status == ToolStatus::Done;
    Item::Tool {
        id: id.into(),
        name: name.into(),
        summary: String::new(),
        status,
        call: Arc::new(ToolCall {
            tool: name.into(),
            args: args.into(),
            args_complete: true,
            result: done.then(|| "ok".into()),
            started_ms: Some(now() - ran_for_ms),
            ..ToolCall::default()
        }),
    }
}

#[gpui_kit::test]
fn a_failed_turn_offers_retry_with_its_message(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.show(vec![user("Explain it", false)]);
    rig.apply(ChatEvent::TurnStarted {
        chat_id: "test".into(),
        turn_id: "t".into(),
        started_at: now(),
    });
    assert!(!rig.drawn("turn-retry"), "nothing to retry while it runs");
    rig.apply(ChatEvent::TurnFailed {
        chat_id: "test".into(),
        turn_id: "t".into(),
        error: "529: the provider is overloaded".into(),
    });
    rig.click("turn-retry");
    assert_eq!(
        rig.asked(),
        [TranscriptEvent::Retry {
            chat_id: "test".into(),
            user_item_id: "u".into(),
            text: "Explain it".into(),
            pictures: Vec::new(),
        }]
    );
}

#[gpui_kit::test]
fn only_a_wait_that_is_old_enough_can_be_stopped(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.show(Vec::new());
    rig.apply(ChatEvent::TurnStarted {
        chat_id: "test".into(),
        turn_id: "t".into(),
        started_at: now(),
    });
    for item in [
        tool("young", "browser_wait_for", "{}", ToolStatus::Running, 1_000),
        tool("old", "shell_read_output", r#"{"wait_ms":60000}"#, ToolStatus::Running, 9_000),
        tool("read", "file_read", r#"{"path":"a"}"#, ToolStatus::Running, 9_000),
    ] {
        rig.apply(ChatEvent::ItemUpsert {
            chat_id: "test".into(),
            item,
        });
    }
    assert!(!rig.drawn("stop-waiting-young") && !rig.drawn("stop-waiting-read"));
    // Closed, the running card is only a way to open it, as today: the first
    // click opens it, and then its buttons work.
    rig.click("stop-waiting-old");
    assert_eq!(rig.asked(), []);
    rig.click("stop-waiting-old");
    assert_eq!(
        rig.asked(),
        [TranscriptEvent::StopWaiting {
            chat_id: "test".into(),
            tool_use_id: "old".into(),
        }]
    );
    assert!(!rig.drawn("result-old"), "the row did not open");
}

#[gpui_kit::test]
fn a_long_message_shows_six_lines_until_opened(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    let long = (1..=20).map(|n| format!("line {n}")).collect::<Vec<_>>().join("\n");
    rig.show(vec![user(&long, true)]);
    let shut = rig.cx.debug_bounds("words-u").expect("the words").size.height;
    rig.click("more-u");
    let open = rig.cx.debug_bounds("words-u").expect("the words").size.height;
    assert!(open > shut * 2.0, "opened it shows all of it: {shut:?} then {open:?}");
    rig.click("more-u");
    assert_eq!(rig.cx.debug_bounds("words-u").expect("the words").size.height, shut);

    rig.show(vec![user("Short", true)]);
    assert!(!rig.drawn("more-u"), "a short message has no control");
}

#[gpui_kit::test]
fn a_folded_chapter_never_hides_the_streaming_answer(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.show(vec![user("Explain the project", false)]);
    rig.apply(ChatEvent::TurnStarted {
        chat_id: "test".into(), turn_id: "t".into(), started_at: now(),
    });
    for item in [
        tool("c1", "chapter", r#"{"title":"Map the workspace"}"#, ToolStatus::Done, 0),
        tool("a", "workspace_tree", "{}", ToolStatus::Done, 0),
        Item::Assistant { id: "answer".into(), markdown: "This workspace".into() },
    ] {
        rig.apply(ChatEvent::ItemUpsert { chat_id: "test".into(), item });
    }
    // A compact running card opens on its first click.
    rig.click("chapter-c1");
    if rig.drawn("step-a") { rig.click("chapter-c1"); }
    assert!(!rig.drawn("step-a"));
    assert!(rig.drawn("prose-answer"), "the live answer is below the card");
}

#[gpui_kit::test]
fn a_folded_chapter_is_still_folded_after_the_chat_is_reopened(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    let items = || {
        vec![
            user("Go", true),
            tool("c1", "chapter", r#"{"title":"Read"}"#, ToolStatus::Done, 0),
            tool("a", "file_read", r#"{"path":"a.rs"}"#, ToolStatus::Done, 0),
            Item::Assistant { id: "answer".into(), markdown: "The workspace is empty.".into() },
        ]
    };
    rig.show(items());
    let view = rig.view.clone();
    rig.cx
        .update(|_, cx| view.update(cx, |view, cx| view.toggle_newest_card(cx)));
    rig.frames();
    assert!(rig.drawn("prose-answer") && rig.drawn("retry-r:answer"));
    rig.click("chapter-c1");
    assert!(!rig.drawn("step-a"));
    assert!(rig.drawn("prose-answer"), "the answer is outside the chapter");
    assert!(rig.drawn("retry-r:answer"), "the answer footer stays");
    rig.show(items());
    assert!(!rig.drawn("step-a"), "folded as it was left");
    assert!(rig.drawn("prose-answer") && rig.drawn("retry-r:answer"));
    rig.click("chapter-c1");
    assert!(rig.drawn("step-a") && rig.drawn("prose-answer"));
}
