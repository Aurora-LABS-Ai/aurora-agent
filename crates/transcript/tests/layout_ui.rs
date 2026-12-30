//! A reply with a layout block is drawn as one and stays part of the answer,
//! below the card, even when it is short and work follows it.

use std::sync::Arc;
use std::time::Duration;

use aurora_chat_model::{Item, ToolCall, ToolStatus, Transcript};
use aurora_transcript::TranscriptView;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{px, size, AppContext as _, TestAppContext};

fn call(id: &str) -> Item {
    Item::Tool {
        id: id.into(),
        name: "file_read".into(),
        summary: String::new(),
        status: ToolStatus::Done,
        call: Arc::new(ToolCall {
            tool: "file_read".into(),
            args: r#"{"path":"a.rs"}"#.into(),
            args_complete: true,
            result: Some("ok".into()),
            ..ToolCall::default()
        }),
    }
}

#[gpui_kit::test]
fn a_short_reply_with_a_layout_is_not_taken_into_the_card(cx: &mut TestAppContext) {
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
                            text: "Show it".into(),
                            started_at: Some(1),
                            ended_at: Some(2_000),
                            pictures: Vec::new(),
                        },
                        call("a"),
                        Item::Assistant {
                            id: "r".into(),
                            markdown: "```aurora-facts\nStack\nRuntime | Rust\n```\n".into(),
                        },
                        call("b"),
                    ],
                },
                cx,
            )
        })
    });
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(16)); // theme-exempt: a test frame
        cx.update(|window, cx| window.render_frame(cx));
        cx.run_until_parked();
    }
    assert!(
        cx.debug_bounds("reply-layout").is_some(),
        "the block is drawn as a layout, outside a closed card"
    );
    assert!(cx.debug_bounds("prose-r").is_some(), "and the reply stays in the answer");
}
