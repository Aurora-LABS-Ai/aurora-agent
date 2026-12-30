//! The reconnect line: there while the request goes out again, gone when the
//! reply arrives.

use aurora_chat_model::{ChatEvent, Item, Transcript};
use aurora_transcript::TranscriptView;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{px, size, AppContext as _, TestAppContext};

#[gpui_kit::test]
fn it_shows_the_try_and_leaves_with_the_reply(cx: &mut TestAppContext) {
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
    cx.simulate_resize(size(px(820.), px(600.)));
    let view = view.expect("a view");
    let chat = || "test".to_string();
    cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.show(
                Transcript { chat_id: chat(), title: "Test".into(), items: Vec::new() },
                cx,
            );
            view.apply(&ChatEvent::TurnStarted { chat_id: chat(), turn_id: "t".into(), started_at: 1 }, cx);
            view.retrying(1, 3, "error decoding response body", cx);
            // The engine empties the half reply as the retry starts.
            view.apply(
                &ChatEvent::ItemUpsert { chat_id: chat(), item: Item::Assistant { id: "r".into(), markdown: String::new() } },
                cx,
            );
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("retrying").is_some(), "the line shows");
    cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.apply(&ChatEvent::TextDelta { chat_id: chat(), item_id: "r".into(), text: "Again".into() }, cx)
        })
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    assert!(cx.debug_bounds("retrying").is_none(), "gone once the reply arrives");
}
