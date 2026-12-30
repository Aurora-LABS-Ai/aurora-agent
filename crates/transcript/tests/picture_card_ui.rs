//! A `generate_image` step, opened: prompt, facts, picture, Open in Canvas,
//! a background one that lands, and a failure. Made-up pictures only.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use aurora_chat_model::{Item, ToolCall, ToolStatus, Transcript};
use aurora_transcript::{TranscriptEvent, TranscriptView};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{px, size, AppContext as _, Modifiers, TestAppContext, VisualTestContext};

/// A one-pixel PNG.
const PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0,
    0, 0, 31, 21, 196, 137, 0, 0, 0, 13, 73, 68, 65, 84, 120, 156, 99, 248, 207, 192, 240, 31, 0,
    5, 0, 1, 255, 137, 153, 61, 29, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

fn call(id: &str, result: String) -> Item {
    Item::Tool {
        id: id.into(),
        name: "Make picture".into(),
        summary: String::new(),
        status: ToolStatus::Done,
        call: Arc::new(ToolCall {
            tool: "generate_image".into(),
            args: r#"{"prompt":"a made-up red kite","model":"made-up-image","quality":"high"}"#.into(),
            args_complete: true,
            result: Some(result.into()),
            ..ToolCall::default()
        }),
    }
}

fn press(cx: &mut VisualTestContext, name: &'static str) {
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    let at = cx.debug_bounds(name).unwrap_or_else(|| panic!("no {name}")).center();
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_made_picture_shows_and_opens_in_canvas(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = std::env::temp_dir().join(format!("aurora-made-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("folder");
    let picture = dir.join("kite.png");
    std::fs::write(&picture, PNG).expect("picture");
    let outcome = dir.join("bg-1.picture.json");
    let made = serde_json::json!({"outcome":"made","image":{"path":picture,"artifactId":"art-9","width":1,"height":1}});
    // Leave the outcome pending until the expanded card has painted.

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
    let opened = Rc::new(RefCell::new(Vec::new()));
    let kept = opened.clone();
    let background = serde_json::json!({"success":true,"background":true,"pictureFile":outcome}).to_string();
    cx.update(|_, cx| {
        cx.subscribe(&view, move |_, event: &TranscriptEvent, _| {
            if let TranscriptEvent::ShowArtifact { artifact_id, .. } = event {
                kept.borrow_mut().push(artifact_id.clone());
            }
        })
        .detach();
        view.update(cx, |view, cx| {
            view.offer_canvas(true, cx);
            view.show(
                Transcript {
                    chat_id: "test".into(),
                    title: "Test".into(),
                    items: vec![call("g", background)],
                },
                cx,
            )
        })
    });
    press(cx, "card-head-tools-g");
    for _ in 0..30 {
        std::thread::sleep(std::time::Duration::from_millis(16)); // theme-exempt: a test frame
        cx.update(|window, cx| window.render_frame(cx));
    }
    press(cx, "step-g");
    cx.update(|window, cx| window.render_frame(cx));
    let pending = cx.debug_bounds("making-g").expect("silk before the background result");
    assert!(pending.size.width > px(0.) && pending.size.height > px(0.));
    std::fs::write(&outcome, made.to_string()).expect("outcome");
    cx.executor().advance_clock(std::time::Duration::from_secs(3));
    for _ in 0..30 {
        std::thread::sleep(std::time::Duration::from_millis(16)); // theme-exempt: a test frame
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
    }
    assert!(cx.debug_bounds("making-g").is_none());
    let picture = cx.debug_bounds("made-g").expect("the picture from the outcome file");
    // No box around it: it starts where the step's result does.
    let result = cx.debug_bounds("result-g").expect("the opened step");
    assert_eq!(picture.origin, result.origin);
    press(cx, "open-canvas-g");
    assert_eq!(opened.borrow().as_slice(), ["art-9"]);
}
