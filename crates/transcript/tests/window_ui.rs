//! What the window asks of the view: the activity line, a turn joined midway,
//! an opened edit and a made document's card.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use aurora_chat_model::{Item, ToolCall, ToolStatus, Transcript};
use aurora_transcript::{TranscriptEvent, TranscriptView};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{px, size, AppContext as _, Modifiers, TestAppContext, VisualTestContext};

fn call(id: &str, tool: &str, args: &str, result: &str) -> Item {
    Item::Tool {
        id: id.into(),
        name: tool.into(),
        summary: String::new(),
        status: ToolStatus::Done,
        call: Arc::new(ToolCall {
            tool: tool.into(),
            args: args.into(),
            args_complete: true,
            result: Some(result.into()),
            ..ToolCall::default()
        }),
    }
}

fn press(cx: &mut VisualTestContext, name: &'static str) {
    for _ in 0..25 {
        std::thread::sleep(std::time::Duration::from_millis(16)); // theme-exempt: a test frame
        cx.update(|window, cx| window.render_frame(cx));
        cx.run_until_parked();
    }
    let at = cx.debug_bounds(name).unwrap_or_else(|| panic!("no {name}")).center();
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}

#[gpui_kit::test]
fn the_window_can_follow_and_open_what_the_reply_shows(cx: &mut TestAppContext) {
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
    cx.simulate_resize(size(px(900.), px(900.)));
    let view = view.expect("a view");
    let seen = Rc::new(RefCell::new(Vec::new()));
    let kept = seen.clone();
    cx.update(|_, cx| {
        cx.subscribe(&view, move |_, event: &TranscriptEvent, _| match event {
            TranscriptEvent::ShowArtifact { artifact_id, .. } => {
                kept.borrow_mut().push(artifact_id.clone())
            }
            _ => {}
        })
        .detach();
        view.update(cx, |view, cx| {
            view.offer_canvas(true, cx);
            view.show(
                Transcript {
                    chat_id: "test".into(),
                    title: "Test".into(),
                    items: vec![
                        call("e", "file_edit", r#"{"path":"src/a.rs"}"#, r#"{"fullPath":"C:/p/src/a.rs"}"#),
                        call(
                            "d",
                            "present_artifact",
                            r#"{"artifactId":"art","artifactTitle":"Plan"}"#,
                            r#"{"versionTag":"v1"}"#,
                        ),
                    ],
                },
                cx,
            )
        })
    });
    // No turn under way: nothing to say.
    assert_eq!(cx.update(|_, cx| view.read(cx).now_doing()), None);
    // A document for the side panel is a step of the card, as today.
    press(cx, "card-head-tools-e");
    press(cx, "document-d");
    press(cx, "step-e");
    // The opened edit is the change and nothing else (Alvan, 2026-12-28).
    cx.update(|window, cx| window.render_frame(cx));
    assert!(cx.debug_bounds("result-e").is_some() && cx.debug_bounds("review-e").is_none());
    assert_eq!(seen.borrow().as_slice(), ["art"]);

    cx.update(|_, cx| view.update(cx, |view, cx| view.set_running(true, cx)));
    let doing = cx.update(|_, cx| view.read(cx).now_doing());
    assert!(doing.is_some(), "a turn joined midway says what it does");
}
