//! The pictures of a message: one tile each, in the bubble, saved or not.

use std::sync::Arc;

use aurora_chat_model::{Item, Picture, Transcript};
use aurora_transcript::TranscriptView;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{px, size, AppContext as _, Modifiers, TestAppContext, VisualTestContext};

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..30 {
        std::thread::sleep(std::time::Duration::from_millis(16)); // theme-exempt: a test frame
        cx.update(|window, cx| window.render_frame(cx));
        cx.run_until_parked();
    }
}

fn picture(data: Arc<[u8]>, side: u32) -> Picture {
    Picture {
        media_type: "image/png".into(),
        width: side,
        height: side,
        data,
    }
}

#[gpui_kit::test]
fn a_message_shows_a_tile_for_each_picture(cx: &mut TestAppContext) {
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
                    items: vec![Item::User {
                        id: "u".into(),
                        text: String::new(),
                        started_at: Some(1),
                        ended_at: Some(2),
                        pictures: vec![picture(Arc::from([1u8, 2, 3]), 8), picture(Arc::from([]), 0)],
                    }],
                },
                cx,
            )
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    cx.run_until_parked();
    let first = cx.debug_bounds("picture-u-0").expect("the first tile");
    let second = cx.debug_bounds("picture-u-1").expect("the tile of the missing one");
    assert_eq!(first.size.width, aurora_theme::THUMB_SIZE);
    assert_eq!(second.size.height, aurora_theme::THUMB_SIZE);
    assert!(cx.debug_bounds("user-u").is_some(), "pictures alone still make a bubble");

    // A click opens it large; Escape closes it. The missing one opens nothing.
    cx.simulate_click(second.center(), Modifiers::default());
    frames(cx);
    assert!(cx.debug_bounds("picture-full").is_none());
    cx.simulate_click(first.center(), Modifiers::default());
    frames(cx);
    assert!(cx.debug_bounds("picture-full").is_some(), "the picture is shown large");
    cx.simulate_keystrokes("escape");
    frames(cx);
    assert!(cx.debug_bounds("picture-full").is_none());
}
