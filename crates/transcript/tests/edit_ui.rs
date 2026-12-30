//! Changing a sent message: the pencil, the box, and what is handed back.

use std::cell::RefCell;
use std::rc::Rc;

use aurora_chat_model::{ChatEvent, Item, Transcript};
use aurora_transcript::{TranscriptEvent, TranscriptView};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{px, size, AppContext as _, Modifiers, TestAppContext};

#[gpui_kit::test]
fn a_changed_message_is_handed_to_the_window(cx: &mut TestAppContext) {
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
    let sent = Rc::new(RefCell::new(Vec::new()));
    let kept = sent.clone();
    cx.update(|_, cx| {
        cx.subscribe(&view, move |_, event: &TranscriptEvent, _| {
            if let TranscriptEvent::EditMessage { user_item_id, text, .. } = event {
                kept.borrow_mut().push((user_item_id.clone(), text.clone()));
            }
        })
        .detach();
        view.update(cx, |view, cx| {
            view.offer_edit(true, cx);
            view.show(
                Transcript {
                    chat_id: "test".into(),
                    title: "Test".into(),
                    items: vec![Item::User {
                        id: "u".into(),
                        text: "first words".into(),
                        started_at: Some(1),
                        ended_at: None,
                        pictures: Vec::new(),
                    }],
                },
                cx,
            )
        })
    });
    let press = |cx: &mut gpui_kit::VisualTestContext, name: &'static str| {
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        let at = cx.debug_bounds(name).unwrap_or_else(|| panic!("no {name}")).center();
        cx.simulate_mouse_move(at, None, Modifiers::default());
        cx.simulate_click(at, Modifiers::default());
        cx.run_until_parked();
    };
    press(cx, "edit-u");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(cx.debug_bounds("editing").is_some());
    cx.simulate_input(" and more");
    press(cx, "edit-send");
    assert_eq!(sent.borrow().as_slice(), [("u".to_string(), "first words and more".to_string())]);

    // Nothing to change while a reply is being written.
    cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.apply(&ChatEvent::TurnStarted { chat_id: "test".into(), turn_id: "t".into(), started_at: 2 }, cx)
        })
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    assert!(cx.debug_bounds("edit-u").is_none());
}
