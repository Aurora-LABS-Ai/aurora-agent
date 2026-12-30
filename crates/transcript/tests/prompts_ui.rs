//! The approval bar and the question card, clicked and typed into in a test
//! window of GPUI's own.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use aurora_chat_model::{Prompt, PromptEvent, Question, QuestionAnswer, QuestionOption};
use aurora_transcript::{PromptAnswer, PromptDock};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{px, size, AppContext as _, Entity, Modifiers, TestAppContext, VisualTestContext};

const CHAT: &str = "test";

struct Rig<'a> {
    cx: &'a mut VisualTestContext,
    dock: Entity<PromptDock>,
    answers: Rc<RefCell<Vec<PromptAnswer>>>,
}

fn rig(cx: &mut TestAppContext) -> Rig<'_> {
    cx.update(|cx| {
        gpui_kit::init(cx);
        aurora_theme::init(cx, aurora_theme::Appearance::Dark);
        // The bar glides open on the real clock: these tests click it at once.
        let mut settings = aurora_theme::get(cx).settings.clone();
        settings.reduce_motion = aurora_theme::ReduceMotion::On;
        aurora_theme::apply(cx, &settings);
    });
    let answers = Rc::new(RefCell::new(Vec::new()));
    let seen = answers.clone();
    let mut dock = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| PromptDock::new(window, cx));
        cx.subscribe(&view, move |_, _, answer: &PromptAnswer, _| {
            seen.borrow_mut().push(answer.clone());
        })
        .detach();
        dock = Some(view.clone());
        Root::new(view, window, cx)
    });
    cx.simulate_resize(size(px(900.), px(700.)));
    let mut rig = Rig {
        cx,
        dock: dock.expect("a dock"),
        answers,
    };
    rig.update(|dock, cx| dock.set_chat(Some(CHAT), cx));
    rig
}

impl Rig<'_> {
    fn frame(&mut self) {
        std::thread::sleep(Duration::from_millis(16)); // theme-exempt: a test frame
        self.cx.update(|window, cx| window.render_frame(cx));
        self.cx.run_until_parked();
    }

    fn frames(&mut self) {
        for _ in 0..4 {
            self.frame();
        }
    }

    fn update(&mut self, change: impl FnOnce(&mut PromptDock, &mut gpui_kit::Context<PromptDock>)) {
        let dock = self.dock.clone();
        self.cx.update(|_, cx| dock.update(cx, change));
        self.frames();
    }

    fn open(&mut self, chat: &str, prompt: Prompt) {
        let event = PromptEvent::Open {
            chat_id: chat.into(),
            prompt,
        };
        self.update(|dock, cx| dock.apply(&event, cx));
    }

    fn drawn(&mut self, selector: &'static str) -> bool {
        self.cx.debug_bounds(selector).is_some()
    }

    fn click(&mut self, selector: &'static str) {
        let bounds = self
            .cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is not drawn"));
        self.cx.simulate_click(bounds.center(), Modifiers::default());
        self.frames();
    }

    fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
        self.frames();
    }

    fn answers(&mut self) -> Vec<PromptAnswer> {
        std::mem::take(&mut self.answers.borrow_mut())
    }
}

fn approval(id: &str) -> Prompt {
    Prompt::Approval {
        turn_id: "t".into(),
        tool_use_id: id.into(),
        tool: "Run".into(),
        summary: "cargo test".into(),
        input: "{\"command\": \"cargo test\"}".into(),
    }
}

fn option(id: &str, label: &str) -> QuestionOption {
    QuestionOption {
        id: id.into(),
        label: label.into(),
    }
}

fn questions(id: &str) -> Prompt {
    Prompt::Questions {
        turn_id: "t".into(),
        tool_use_id: id.into(),
        title: "Questions".into(),
        questions: vec![
            Question {
                id: "q1".into(),
                prompt: "Which database?".into(),
                options: vec![option("a", "SQLite"), option("b", "Postgres")],
                allow_multiple: false,
            },
            Question {
                id: "q2".into(),
                prompt: "Which platforms?".into(),
                options: vec![option("w", "Windows"), option("l", "Linux")],
                allow_multiple: true,
            },
        ],
    }
}

fn answered(question: &str, selected: &[&str], text: &str) -> QuestionAnswer {
    QuestionAnswer {
        question_id: question.into(),
        selected: selected.iter().map(|s| s.to_string()).collect(),
        text: text.into(),
    }
}

#[gpui_kit::test]
fn an_approval_is_answered_once_and_leaves_when_closed(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.open(CHAT, approval("one"));
    assert!(rig.drawn("approval"));
    assert!(rig.drawn("approval-preview"));
    assert!(!rig.drawn("approval-always"), "only offered when the window saves it");
    rig.click("approval-approve");
    rig.click("approval-approve");
    rig.click("approval-reject");
    assert_eq!(rig.answers(), [PromptAnswer::Approve { tool_use_id: "one".into() }]);
    rig.update(|dock, cx| {
        dock.apply(
            &PromptEvent::Closed {
                chat_id: CHAT.into(),
                tool_use_id: "one".into(),
            },
            cx,
        )
    });
    assert!(!rig.drawn("approval"));
}

#[gpui_kit::test]
fn a_refused_answer_can_be_given_again(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.open(CHAT, approval("one"));
    rig.click("approval-reject");
    rig.update(|dock, cx| dock.failed("one", "that approval is no longer waiting", cx));
    rig.click("approval-reject");
    let reject = PromptAnswer::Reject { tool_use_id: "one".into() };
    assert_eq!(rig.answers(), [reject.clone(), reject]);
}

#[gpui_kit::test]
fn escape_refuses_and_enter_allows_without_a_click(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.open(CHAT, approval("one"));
    rig.keys("escape");
    rig.open(CHAT, approval("two"));
    rig.update(|dock, cx| {
        dock.apply(
            &PromptEvent::Closed {
                chat_id: CHAT.into(),
                tool_use_id: "one".into(),
            },
            cx,
        )
    });
    rig.keys("enter");
    assert_eq!(
        rig.answers(),
        [
            PromptAnswer::Reject { tool_use_id: "one".into() },
            PromptAnswer::Approve { tool_use_id: "two".into() },
        ]
    );
}

#[gpui_kit::test]
fn another_chat_waits_unshown(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.open("other", approval("one"));
    assert!(!rig.drawn("approval"));
    rig.keys("enter");
    assert!(rig.answers().is_empty());
    rig.update(|dock, cx| dock.set_chat(Some("other"), cx));
    assert!(rig.drawn("approval"));
}

#[gpui_kit::test]
fn ticks_and_typed_words_go_back_together(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.open(CHAT, questions("ask"));
    assert!(rig.drawn("answer-0") && rig.drawn("answer-1"), "the boxes are always there");
    // One answer: the second replaces the first.
    rig.click("option-0-0");
    rig.click("option-0-1");
    // Several: each on its own.
    rig.click("option-1-0");
    rig.click("option-1-1");
    rig.click("answer-0");
    rig.cx.simulate_input("but keep a backup");
    rig.frames();
    rig.click("questions-go");
    assert_eq!(
        rig.answers(),
        [PromptAnswer::Questions {
            tool_use_id: "ask".into(),
            answers: Some(vec![
                answered("q1", &["b"], "but keep a backup"),
                answered("q2", &["w", "l"], ""),
            ]),
        }]
    );
}

#[gpui_kit::test]
fn a_second_click_unticks_and_untouched_questions_are_left_out(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.open(CHAT, questions("ask"));
    rig.click("option-0-0");
    rig.click("option-0-0");
    rig.click("answer-0");
    rig.cx.simulate_input("  only mine  ");
    rig.keys("ctrl-enter");
    assert_eq!(
        rig.answers(),
        [PromptAnswer::Questions {
            tool_use_id: "ask".into(),
            answers: Some(vec![answered("q1", &[], "only mine")]),
        }]
    );
}

#[gpui_kit::test]
fn escape_in_a_text_box_skips(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.open(CHAT, questions("ask"));
    rig.click("answer-0");
    rig.cx.simulate_input("never mind");
    rig.keys("escape");
    assert_eq!(
        rig.answers(),
        [PromptAnswer::Questions {
            tool_use_id: "ask".into(),
            answers: None,
        }]
    );
}

#[gpui_kit::test]
fn skip_and_fold(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.open(CHAT, questions("ask"));
    rig.click("questions-fold");
    assert!(!rig.drawn("option-0-0"));
    rig.click("questions-fold");
    assert!(rig.drawn("option-0-0"));
    rig.click("questions-skip");
    assert_eq!(
        rig.answers(),
        [PromptAnswer::Questions {
            tool_use_id: "ask".into(),
            answers: None,
        }]
    );
}

#[gpui_kit::test]
fn an_answered_bar_tucks_away_and_is_then_gone(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.cx.update(|_, cx| {
        let mut settings = aurora_theme::get(cx).settings.clone();
        settings.reduce_motion = aurora_theme::ReduceMotion::Off;
        aurora_theme::apply(cx, &settings);
    });
    rig.open(CHAT, approval("one"));
    rig.update(|dock, cx| {
        dock.apply(
            &PromptEvent::Closed {
                chat_id: CHAT.into(),
                tool_use_id: "one".into(),
            },
            cx,
        )
    });
    assert!(!rig.drawn("approval"));
    assert!(rig.drawn("approval-leaving"));
    rig.cx.executor().advance_clock(Duration::from_millis(400));
    rig.frames();
    assert!(!rig.drawn("approval-leaving"));
}
