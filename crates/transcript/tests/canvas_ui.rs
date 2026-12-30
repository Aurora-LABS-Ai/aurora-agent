//! An inline canvas is part of the answer: drawn in the reply, not as a step,
//! once the window gives the transcript somewhere to read documents from.

use std::sync::Arc;
use std::time::Duration;

use aurora_chat_model::{Item, ToolCall, ToolStatus, Transcript};
use aurora_host::{FakeHost, Host};
use aurora_transcript::TranscriptView;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{px, size, AppContext as _, TestAppContext, VisualTestContext};
use serde_json::json;

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(16)); // theme-exempt: a test frame
        cx.update(|window, cx| window.render_frame(cx));
        cx.run_until_parked();
    }
}

fn items() -> Vec<Item> {
    let args = r#"{"artifactPlacement":"inline","artifactKind":"react","title":"Growth"}"#;
    vec![
        Item::User {
            id: "u".into(),
            text: "What does it become?".into(),
            started_at: Some(1),
            ended_at: Some(2_000),
            pictures: Vec::new(),
        },
        Item::Tool {
            id: "art".into(),
            name: "present_artifact".into(),
            summary: String::new(),
            status: ToolStatus::Done,
            call: Arc::new(ToolCall {
                tool: "present_artifact".into(),
                args: args.into(),
                args_complete: true,
                result: Some(r#"{"success":true,"artifactId":"growth","versionTag":"v1"}"#.into()),
                ..ToolCall::default()
            }),
        },
    ]
}

#[gpui_kit::test]
fn an_inline_canvas_is_drawn_in_the_reply(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        aurora_theme::init(cx, aurora_theme::Appearance::Dark);
    });
    let host = Arc::new(FakeHost::new());
    host.answer("thread_artifact_list", json!([]));
    let mut view = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let transcript = cx.new(|cx| TranscriptView::new(window, cx));
        view = Some(transcript.clone());
        Root::new(transcript, window, cx)
    });
    cx.simulate_resize(size(px(820.), px(700.)));
    let view = view.expect("a view");
    cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.show(
                Transcript {
                    chat_id: "test".into(),
                    title: "Test".into(),
                    items: items(),
                },
                cx,
            )
        })
    });
    frames(cx);
    assert!(cx.debug_bounds("canvas-art").is_none(), "without a host it stays a step");
    cx.update(|_, cx| view.update(cx, |view, cx| view.draw_canvases(host as Arc<dyn Host>, cx)));
    frames(cx);
    assert!(cx.debug_bounds("canvas-art").is_some(), "drawn as part of the answer");
    assert!(cx.debug_bounds("step-art").is_none(), "and not as a step");
}
