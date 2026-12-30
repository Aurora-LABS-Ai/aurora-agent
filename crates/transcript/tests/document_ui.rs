//! A refused document's card: the reason wraps inside it, and one too long to
//! show is opened by a click.

use std::sync::Arc;
use std::time::Duration;

use aurora_chat_model::{Item, ToolCall, ToolStatus, Transcript};
use aurora_transcript::TranscriptView;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{px, size, AppContext as _, Modifiers, TestAppContext, VisualTestContext};

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..8 {
        std::thread::sleep(Duration::from_millis(8)); // theme-exempt: a test frame
        cx.update(|window, cx| window.render_frame(cx));
        cx.run_until_parked();
    }
}

fn refused(id: &str, error: &str) -> Item {
    Item::Tool {
        id: id.into(),
        name: "present_artifact".into(),
        summary: String::new(),
        status: ToolStatus::Failed,
        call: Arc::new(ToolCall {
            tool: "present_artifact".into(),
            args: r#"{"artifactKind":"mermaid","title":"Turn flow"}"#.into(),
            args_complete: true,
            error: Some(error.into()),
            ..ToolCall::default()
        }),
    }
}

#[gpui_kit::test]
fn the_reason_is_read_whole_on_the_card(cx: &mut TestAppContext) {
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
    cx.simulate_resize(size(px(820.), px(900.)));
    let view = view.expect("a view");
    let items = vec![
        Item::User {
            id: "u".into(),
            text: "Draw the turn.".into(),
            started_at: Some(1),
            ended_at: Some(2_000),
            pictures: Vec::new(),
        },
        refused("short", "execution failed: present_artifact: nothing was saved."),
        refused("usual", "execution failed: present_artifact: this window cannot draw or check a Mermaid diagram yet, so nothing was saved. Use markdown, html or svg, or put it in your reply. It works in the Aurora desktop app."),
        refused("long", &"expected a closing tag ".repeat(60)),
    ];
    cx.update(|_, cx| {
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
    frames(cx);
    if cx.debug_bounds("document-short").is_none() {
        // A finished turn's work is folded away: open it.
        cx.update(|_, cx| view.update(cx, |view, cx| view.toggle_newest_card(cx)));
        frames(cx);
        std::thread::sleep(Duration::from_millis(400)); // theme-exempt: the card's glide
        frames(cx);
    }
    let tall =|cx: &mut VisualTestContext, id: &'static str| {
        f32::from(cx.debug_bounds(id).expect("the card").size.height)
    };
    let (short, usual, long) = (
        tall(cx, "document-short"),
        tall(cx, "document-usual"),
        tall(cx, "document-long"),
    );
    assert!(usual >= short + 25.0, "the reason does not wrap: {usual} against {short}");
    assert!(long < short * 4.0, "a long reason is shown closed at {long}");

    let at = cx.debug_bounds("document-long").expect("the card").center();
    cx.simulate_click(at, Modifiers::default());
    frames(cx);
    assert!(tall(cx, "document-long") > long + 40.0, "a click shows it whole");
    // Opened it can run past the view: press it near its top.
    let card = cx.debug_bounds("document-long").expect("the card");
    cx.simulate_click(
        gpui_kit::point(card.center().x, card.top() + px(12.)),
        Modifiers::default(),
    );
    frames(cx);
    assert_eq!(tall(cx, "document-long"), long, "and another closes it");
}
