//! A click on a chapter heading folds the steps under it, up to the next one.

use std::sync::Arc;
use std::time::Duration;

use aurora_chat_model::{Item, ToolCall, ToolStatus, Transcript};
use aurora_transcript::TranscriptView;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{px, size, AppContext as _, Modifiers, TestAppContext, VisualTestContext};

fn tool(id: &str, name: &str, args: &str) -> Item {
    Item::Tool {
        id: id.into(),
        name: name.into(),
        summary: String::new(),
        status: ToolStatus::Done,
        call: Arc::new(ToolCall {
            tool: name.into(),
            args: args.into(),
            args_complete: true,
            result: Some("ok".into()),
            ..ToolCall::default()
        }),
    }
}

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..30 {
        std::thread::sleep(Duration::from_millis(16)); // theme-exempt: a test frame
        cx.update(|window, cx| window.render_frame(cx));
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn a_chapter_folds_its_own_steps_only(cx: &mut TestAppContext) {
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
    cx.simulate_resize(size(px(820.), px(700.)));
    let view = view.expect("a view");
    cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.show(
                Transcript {
                    chat_id: "test".into(),
                    title: "Test".into(),
                    items: vec![
                        Item::User {
                            id: "u".into(),
                            text: "Go".into(),
                            started_at: Some(1),
                            ended_at: Some(2_000),
                            pictures: Vec::new(),
                        },
                        tool("c1", "chapter", r#"{"title":"Read"}"#),
                        tool("a", "file_read", r#"{"path":"a.rs"}"#),
                        tool("c2", "chapter", r#"{"title":"Change"}"#),
                        tool("b", "file_read", r#"{"path":"b.rs"}"#),
                    ],
                },
                cx,
            );
            view.toggle_newest_card(cx);
        })
    });
    frames(cx);
    let drawn = |cx: &mut VisualTestContext, selector: &'static str| cx.debug_bounds(selector).is_some();
    assert!(drawn(cx, "step-a") && drawn(cx, "step-b"));
    let head = cx.debug_bounds("chapter-c1").expect("the first chapter");
    cx.simulate_click(head.center(), Modifiers::default());
    frames(cx);
    assert!(!drawn(cx, "step-a"), "its step is folded away");
    assert!(drawn(cx, "step-b"), "the next chapter's is not");
    let head = cx.debug_bounds("chapter-c1").expect("the heading stays");
    cx.simulate_click(head.center(), Modifiers::default());
    frames(cx);
    assert!(drawn(cx, "step-a"));
}
