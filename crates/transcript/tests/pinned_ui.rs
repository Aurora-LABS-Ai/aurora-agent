//! The question pinned at the top: there only when its own place is past and
//! the reader has scrolled up, gone as the view moves down.

use std::sync::Arc;
use std::time::Duration;

use aurora_chat_model::{ChatEvent, Item, ToolCall, ToolStatus, Transcript};
use aurora_transcript::TranscriptView;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    point, px, size, AppContext as _, Entity, Modifiers, ScrollDelta, ScrollEvent, TestAppContext,
    VisualTestContext,
};

struct Rig<'a> {
    cx: &'a mut VisualTestContext,
    view: Entity<TranscriptView>,
}

fn rig(cx: &mut TestAppContext) -> Rig<'_> {
    cx.update(|cx| {
        gpui_kit::init(cx);
        aurora_theme::init(cx, aurora_theme::Appearance::Dark);
        // GPUI's test clock does not run element animations: without motion the
        // pinned copy is simply there or not.
        let mut settings = aurora_theme::get(cx).settings.clone();
        settings.reduce_motion = aurora_theme::ReduceMotion::On;
        aurora_theme::apply(cx, &settings);
    });
    let mut view = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let transcript = cx.new(|cx| TranscriptView::new(window, cx));
        view = Some(transcript.clone());
        Root::new(transcript, window, cx)
    });
    cx.simulate_resize(size(px(820.), px(600.)));
    Rig {
        cx,
        view: view.expect("a view"),
    }
}

impl Rig<'_> {
    fn frames(&mut self) {
        for _ in 0..25 {
            std::thread::sleep(Duration::from_millis(16)); // theme-exempt: a test frame
            self.cx.update(|window, cx| window.render_frame(cx));
            self.cx.run_until_parked();
        }
    }

    fn apply(&mut self, event: ChatEvent) {
        let view = self.view.clone();
        self.cx
            .update(|_, cx| view.update(cx, |view, cx| view.apply(&event, cx)));
        self.frames();
    }

    /// Positive `by` reads toward the newest.
    fn wheel(&mut self, by: f32) {
        let at = point(px(400.), px(300.));
        self.cx.simulate_mouse_move(at, None, Modifiers::default());
        self.cx.simulate_event(ScrollEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.), px(-by))),
            ..Default::default()
        });
        self.frames();
    }

    /// The pinned copy is on screen (not slid out of the top).
    fn pinned(&mut self) -> bool {
        self.cx
            .debug_bounds("pinned-question")
            .is_some_and(|bounds| f32::from(bounds.top()) >= -1.0)
    }
}

fn long_reply(id: &str, paragraphs: usize) -> Item {
    Item::Assistant {
        id: id.into(),
        markdown: (0..paragraphs)
            .map(|n| format!("Paragraph {n} of a long answer that goes on for a while."))
            .collect::<Vec<_>>()
            .join("\n\n"),
    }
}

fn question() -> Item {
    Item::User {
        id: "u".into(),
        text: "Why does the window feel light?".into(),
        started_at: Some(1),
        ended_at: None,
        pictures: Vec::new(),
    }
}

fn step(n: usize) -> Item {
    Item::Tool {
        id: format!("s{n}"),
        name: "file_read".into(),
        summary: String::new(),
        status: ToolStatus::Done,
        call: Arc::new(ToolCall {
            tool: "file_read".into(),
            args: format!("{{\"path\": \"src/s{n}.rs\"}}").into(),
            args_complete: true,
            result: Some("one line".into()),
            ..ToolCall::default()
        }),
    }
}

/// Alvan, 2026-12-24: a running work card reached the bottom of the view and
/// his message stayed at the top. The card must take the page down until the
/// message's own place is past the edge, however long the message is.
#[gpui_kit::test]
fn a_running_card_takes_the_question_away(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    let view = rig.view.clone();
    let chat = || "test".to_string();
    for (height, lines) in [(600., 1), (600., 6), (900., 1), (900., 12)] {
        rig.cx.simulate_resize(size(px(820.), px(height)));
        let text = vec!["Why does the window feel light?"; lines].join("\n");
        rig.cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.show(
                    Transcript {
                        chat_id: "test".into(),
                        title: "Test".into(),
                        items: vec![Item::User {
                            id: "u".into(),
                            text: text.into(),
                            started_at: Some(1),
                            ended_at: None,
                            pictures: Vec::new(),
                        }],
                    },
                    cx,
                )
            })
        });
        rig.apply(ChatEvent::TurnStarted {
            chat_id: chat(),
            turn_id: "t".into(),
            started_at: 1,
        });
        for n in 0..40 {
            let event = ChatEvent::ItemUpsert {
                chat_id: chat(),
                item: step(n),
            };
            rig.cx
                .update(|_, cx| view.update(cx, |view, cx| view.apply(&event, cx)));
        }
        rig.frames();
        rig.frames();
        assert!(
            !rig.pinned(),
            "the card fills a view of {height} and a question of {lines} lines is still there"
        );
    }
}

/// The copy takes over where the question's own bubble reaches its place: any
/// earlier and the bubble shows under it, the question twice.
#[gpui_kit::test]
fn the_question_is_never_seen_twice(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    let view = rig.view.clone();
    rig.cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.show(
                Transcript {
                    chat_id: "test".into(),
                    title: "Test".into(),
                    items: vec![question(), long_reply("r", 40)],
                },
                cx,
            )
        })
    });
    rig.frames();
    rig.wheel(-5000.0);
    rig.wheel(-5000.0);
    let mut pinned = false;
    for step in 1..=12 {
        rig.wheel(2.0);
        let Some(copy) = rig.cx.debug_bounds("pinned-question") else {
            continue;
        };
        pinned = true;
        let own = rig.cx.debug_bounds("user-u").expect("its own bubble");
        assert!(
            f32::from(own.bottom()) <= f32::from(copy.bottom()) + 0.5,
            "after {step} steps the question shows under its pinned copy: {own:?} and {copy:?}"
        );
    }
    assert!(!pinned || rig.cx.debug_bounds("user-u").is_some());
}

#[gpui_kit::test]
fn it_follows_the_one_rule(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    let view = rig.view.clone();
    rig.cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.show(
                Transcript {
                    chat_id: "test".into(),
                    title: "Test".into(),
                    items: vec![question(), long_reply("r", 40)],
                },
                cx,
            )
        })
    });
    rig.frames();
    assert!(!rig.pinned(), "a chat just opened starts with it away");
    rig.wheel(-100.0);
    assert!(rig.pinned(), "the reader scrolling up brings it");
    rig.wheel(120.0);
    assert!(!rig.pinned(), "going down it slides away");
    rig.wheel(-60.0);
    assert!(rig.pinned());
    // Twice: the list only knows a row.s height once it has been near it.
    rig.wheel(-5000.0);
    rig.wheel(-5000.0);
    assert!(!rig.pinned(), "at the top the question is in its own place");
}

#[gpui_kit::test]
fn a_new_question_is_shown_while_streaming_and_turn_end_changes_nothing(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    let view = rig.view.clone();
    rig.cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.show(
                Transcript {
                    chat_id: "test".into(),
                    title: "Test".into(),
                    items: vec![question()],
                },
                cx,
            )
        })
    });
    let chat = || "test".to_string();
    rig.apply(ChatEvent::TurnStarted {
        chat_id: chat(),
        turn_id: "t".into(),
        started_at: 1,
    });
    assert!(!rig.pinned(), "nothing pins while its own place is in view");
    // The reply grows past the view and the follow carries the page down.
    for paragraphs in [4, 10, 20, 40] {
        rig.apply(ChatEvent::ItemUpsert {
            chat_id: chat(),
            item: long_reply("r", paragraphs),
        });
    }
    assert!(!rig.pinned(), "the follow takes it away");
    rig.apply(ChatEvent::TurnFinished {
        chat_id: chat(),
        turn_id: "t".into(),
    });
    assert!(!rig.pinned(), "turn end does not bring it back");
    rig.wheel(-80.0);
    assert!(rig.pinned());
}
