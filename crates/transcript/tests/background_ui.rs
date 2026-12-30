//! "Run in background" on a long command: offered late, pressed once, and it
//! opens nothing.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use aurora_chat_model::{ChatEvent, Item, ToolCall, ToolStatus, Transcript};
use aurora_transcript::{TranscriptEvent, TranscriptView};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{px, size, AppContext as _, Modifiers, TestAppContext, VisualTestContext};

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as i64)
}

fn command(id: &str, ran_for_ms: i64) -> ChatEvent {
    ChatEvent::ItemUpsert {
        chat_id: "test".into(),
        item: Item::Tool {
            id: id.into(),
            name: "Run".into(),
            summary: String::new(),
            status: ToolStatus::Running,
            call: Arc::new(ToolCall {
                tool: "shell_execute".into(),
                args: r#"{"command":"pnpm build"}"#.into(),
                args_complete: true,
                started_ms: Some(now() - ran_for_ms),
                ..ToolCall::default()
            }),
        },
    }
}

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(16)); // theme-exempt: a test frame
        cx.update(|window, cx| window.render_frame(cx));
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn a_long_command_offers_the_button_and_a_refusal_is_said(cx: &mut TestAppContext) {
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
            view.offer_background(true, cx);
            view.show(
                Transcript {
                    chat_id: "test".into(),
                    title: "Test".into(),
                    items: Vec::new(),
                },
                cx,
            );
            view.apply(
                &ChatEvent::TurnStarted {
                    chat_id: "test".into(),
                    turn_id: "t".into(),
                    started_at: now(),
                },
                cx,
            );
            view.apply(&command("young", 1_000), cx);
            view.apply(&command("old", 30_000), cx);
        })
    });
    frames(cx);
    assert!(cx.debug_bounds("background-young").is_none(), "not offered at once");
    let button = cx.debug_bounds("background-old").expect("offered after 10 s");
    cx.simulate_click(button.center(), Modifiers::default());
    frames(cx);
    cx.simulate_click(button.center(), Modifiers::default());
    frames(cx);
    assert_eq!(
        *asked.borrow(),
        [TranscriptEvent::RunInBackground {
            tool_use_id: "old".into()
        }],
        "asked once"
    );
    assert!(cx.debug_bounds("result-old").is_none(), "the row did not open");
    cx.update(|_, cx| view.update(cx, |view, cx| view.background_failed("old", cx)));
    frames(cx);
    assert!(cx.debug_bounds("background-old").is_none(), "the refusal is said in its place");
}
