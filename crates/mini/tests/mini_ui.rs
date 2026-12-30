//! Mini clicked and typed into, in a window of GPUI's own: one line while
//! Aurora works, open for a question and for the reply.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use aurora_chat_model::{ChatEvent, Item, Prompt, PromptEvent, Question, QuestionOption, Transcript};
use aurora_mini::{Mini, MiniEvent, Now};
use aurora_theme as theme;
use aurora_transcript::{PromptAnswer, PromptDock, TranscriptView};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{px, size, AppContext as _, Entity, Modifiers, Pixels, TestAppContext, VisualTestContext};

const CHAT: &str = "c";

struct Rig {
    cx: VisualTestContext,
    mini: Entity<Mini>,
    transcript: Entity<TranscriptView>,
    prompts: Entity<PromptDock>,
    events: Rc<RefCell<Vec<MiniEvent>>>,
    answers: Rc<RefCell<Vec<PromptAnswer>>>,
}

fn rig(cx: &mut TestAppContext) -> Rig {
    cx.update(|cx| {
        gpui_kit::init(cx);
        theme::init(cx, theme::Appearance::Dark);
        let mut settings = theme::get(cx).settings.clone();
        settings.reduce_motion = theme::ReduceMotion::On;
        theme::apply(cx, &settings);
    });
    let parts = Rc::new(RefCell::new(None));
    let made = parts.clone();
    let opened = cx.update(|cx| {
        aurora_mini::open(None, None, cx, move |window, cx| {
            let transcript = cx.new(|cx| TranscriptView::new(window, cx));
            transcript.update(cx, |view, cx| {
                view.show(Transcript { chat_id: CHAT.into(), title: String::new(), items: Vec::new() }, cx)
            });
            let prompts = cx.new(|cx| PromptDock::new(window, cx));
            prompts.update(cx, |dock, cx| dock.set_chat(Some(CHAT), cx));
            *made.borrow_mut() = Some((transcript.clone(), prompts.clone()));
            (transcript, prompts, Now { title: "Export button".into(), ready: true, ..Now::default() })
        })
    });
    let found = Rc::new(RefCell::new(None));
    let kept = found.clone();
    cx.update(|cx| {
        cx.spawn(async move |_| *kept.borrow_mut() = Some(opened.await.expect("opened"))).detach();
    });
    cx.run_until_parked();
    let (window, mini) = found.borrow_mut().take().expect("a window");
    let (transcript, prompts) = parts.borrow_mut().take().expect("its parts");
    let (events, answers) = (Rc::<RefCell<Vec<_>>>::default(), Rc::<RefCell<Vec<_>>>::default());
    let (heard, said) = (events.clone(), answers.clone());
    cx.update(|cx| {
        cx.subscribe(&mini, move |_, event: &MiniEvent, _| heard.borrow_mut().push(event.clone())).detach();
        cx.subscribe(&prompts, move |_, answer: &PromptAnswer, _| said.borrow_mut().push(answer.clone())).detach();
    });
    let mut rig =
        Rig { cx: VisualTestContext::from_window(window, cx), mini, transcript, prompts, events, answers };
    rig.frames();
    rig
}

impl Rig {
    fn frames(&mut self) {
        for _ in 0..4 {
            std::thread::sleep(Duration::from_millis(10)); // theme-exempt: a test frame
            self.cx.update(|window, cx| window.render_frame(cx));
            self.cx.run_until_parked();
            // A test's window is not told by itself that it was resized.
            let to = size(theme::MINI_WIDTH, px(self.standing().2));
            if self.cx.update(|window, _| window.viewport_size()) != to {
                self.cx.simulate_resize(to);
            }
        }
    }

    fn tell(&mut self, event: ChatEvent) {
        let view = self.transcript.clone();
        self.cx.update(|_, cx| view.update(cx, |view, cx| view.apply(&event, cx)));
        self.frames();
    }

    fn now(&mut self, working: bool, doing: &str) {
        let now = Now {
            title: "Export button".into(),
            working,
            doing: Some(doing.to_string().into()),
            ready: !working,
            ..Now::default()
        };
        let mini = self.mini.clone();
        self.cx.update(|_, cx| mini.update(cx, |mini, cx| mini.set_now(now, cx)));
        self.frames();
    }

    fn start(&mut self, n: usize, asked: &str) {
        let (chat_id, turn_id) = (CHAT.to_string(), format!("t{n}"));
        self.tell(ChatEvent::TurnStarted { chat_id: chat_id.clone(), turn_id, started_at: 1 });
        let item = Item::User {
            id: format!("u{n}"),
            text: asked.into(),
            started_at: Some(1),
            ended_at: None,
            pictures: Vec::new(),
        };
        self.tell(ChatEvent::ItemUpsert { chat_id, item });
        self.now(true, "Editing export.rs");
    }

    fn end(&mut self, n: usize, markdown: &str) {
        let item = Item::Assistant { id: format!("a{n}"), markdown: markdown.into() };
        self.tell(ChatEvent::ItemUpsert { chat_id: CHAT.into(), item });
        self.tell(ChatEvent::TurnFinished { chat_id: CHAT.into(), turn_id: format!("t{n}") });
        self.now(false, "");
    }

    fn prompt(&mut self, prompt: Prompt) {
        let prompts = self.prompts.clone();
        let event = PromptEvent::Open { chat_id: CHAT.into(), prompt };
        self.cx.update(|_, cx| prompts.update(cx, |dock, cx| dock.apply(&event, cx)));
        self.frames();
    }

    fn close_prompt(&mut self) {
        let prompts = self.prompts.clone();
        let event = PromptEvent::Closed { chat_id: CHAT.into(), tool_use_id: "p".into() };
        self.cx.update(|_, cx| prompts.update(cx, |dock, cx| dock.apply(&event, cx)));
        self.frames();
    }

    fn drawn(&mut self, name: &'static str) -> bool {
        self.cx.debug_bounds(name).is_some()
    }

    fn click(&mut self, name: &'static str) {
        let at = self.cx.debug_bounds(name).unwrap_or_else(|| panic!("{name} is not drawn"));
        self.cx.simulate_click(at.center(), Modifiers::default());
        self.frames();
    }

    fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
        self.frames();
    }

    fn words(&mut self, words: &str) {
        self.cx.simulate_input(words);
        self.frames();
    }

    fn standing(&mut self) -> (bool, bool, f32) {
        self.mini.read_with(&self.cx, |mini, _| mini.standing())
    }

    fn heard(&mut self) -> Vec<MiniEvent> {
        std::mem::take(&mut self.events.borrow_mut())
    }

    /// Every part named is inside the window.
    fn fits(&mut self, names: &[&'static str]) {
        let whole = self.cx.update(|window, _| window.viewport_size());
        for &name in names {
            let at = self.cx.debug_bounds(name).unwrap_or_else(|| panic!("{name} is not drawn"));
            assert!(at.left() >= px(0.) && at.right() <= whole.width, "{name}: {at:?} in {whole:?}");
            assert!(at.top() >= px(0.) && at.bottom() <= whole.height, "{name}: {at:?} in {whole:?}");
        }
    }
}

fn question(many: usize) -> Prompt {
    let option = |label: &str| QuestionOption { id: label.into(), label: label.into() };
    Prompt::Questions {
        turn_id: "t".into(),
        tool_use_id: "p".into(),
        title: "Export".into(),
        questions: (0..many)
            .map(|n| Question {
                id: format!("q{n}"),
                prompt: "Which format should exports use?".into(),
                options: vec![option("wav"), option("mp3")],
                allow_multiple: false,
            })
            .collect(),
    }
}

#[gpui_kit::test]
fn one_line_until_it_matters(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.start(1, "Why does export do nothing?");
    let line = rig.cx.update(|_, cx| f32::from(theme::get(cx).control.md.height));
    assert_eq!(rig.standing(), (true, false, line), "one line while it works");
    rig.fits(&["mini-line", "mini-expand", "mini-close"]);

    // Pulled by the line it is moved, not opened; a click after that opens it.
    let at = rig.cx.debug_bounds("mini-line").expect("drawn").center();
    let (left, none) = (gpui_kit::MouseButton::Left, Modifiers::default());
    rig.cx.simulate_mouse_down(at, left, none);
    rig.cx.simulate_mouse_move(at + gpui_kit::point(px(12.), px(0.)), Some(left), none);
    rig.cx.simulate_mouse_up(at + gpui_kit::point(px(12.), px(0.)), left, none);
    rig.frames();
    assert!(rig.standing().0, "it was only moved");
    rig.click("mini-line");
    assert!(!rig.standing().0);
    rig.click("mini-fold");

    // A question opens it. Ticking and Enter answer it.
    rig.prompt(question(1));
    assert!(!rig.standing().0, "a question opens it");
    assert!(rig.drawn("mini-needs-you"));
    rig.fits(&["option-0-0", "option-0-1", "questions-go", "mini-fold"]);
    rig.keys("escape");
    assert!(rig.answers.borrow().is_empty(), "nothing says that Escape would skip it");
    rig.click("questions-go");
    assert!(rig.answers.borrow().is_empty(), "nothing is chosen yet");
    rig.click("option-0-1");
    rig.click("answer-0");
    rig.words("but loud");
    rig.keys("enter");
    match rig.answers.borrow().as_slice() {
        [PromptAnswer::Questions { answers: Some(answers), .. }] => {
            assert_eq!(answers[0].selected, ["mp3"]);
            assert_eq!(answers[0].text, "but loud");
        }
        other => panic!("{other:?}"),
    }
    rig.close_prompt();
    assert!(rig.standing().0, "answered: one line again");

    // The reply opens it.
    rig.heard();
    rig.end(1, "The export button works again.");
    assert!(!rig.standing().0, "the reply opens it");
    assert_eq!(rig.heard(), [MiniEvent::Read]);
    rig.fits(&["mini-words", "mini-reply"]);

    // The arrow folds it and a click on the line opens it.
    rig.click("mini-fold");
    assert_eq!(rig.standing(), (true, false, line));
    rig.now(false, "");
    assert!(rig.standing().0, "it stays folded");
    rig.click("mini-line");
    assert!(!rig.standing().0);
}

#[gpui_kit::test]
fn a_message_is_written_and_sent_in_it(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    assert!(rig.drawn("mini-box"), "with nothing said yet there is only the box");
    rig.start(1, "Why?");
    rig.end(1, "Because.");
    rig.heard();
    rig.click("mini-reply");
    rig.fits(&["mini-box", "mini-send"]);
    rig.keys("enter");
    assert!(rig.heard().is_empty(), "nothing to send");

    // Closed by Escape the words are kept, and while there are some the chat is
    // not to be woken.
    rig.words("make it louder");
    rig.keys("escape");
    assert!(!rig.standing().1);
    assert!(rig.mini.read_with(&rig.cx, |mini, cx| mini.is_writing(cx)));
    rig.click("mini-reply");
    rig.keys("shift-enter");
    rig.words("please");
    let tall = rig.standing().2;
    rig.keys("enter");
    assert_eq!(rig.heard(), [MiniEvent::Send("make it louder\nplease".into())]);
    assert!(!rig.mini.read_with(&rig.cx, |mini, cx| mini.is_writing(cx)));

    // Sent from here: it stays open and shows what was asked.
    rig.start(2, "make it louder please");
    assert!(!rig.standing().0);
    rig.fits(&["mini-asked", "mini-doing"]);
    assert!(rig.standing().2 != tall);
    // The next one, from the big window, is one line again.
    rig.end(2, "Louder.");
    rig.start(3, "and quieter");
    assert!(rig.standing().0);

    // Refused: the words are back in the box.
    rig.end(3, "Quieter.");
    let mini = rig.mini.clone();
    rig.cx.update(|window, cx| mini.update(cx, |mini, cx| mini.give_back("again", window, cx)));
    rig.frames();
    assert!(rig.standing().1);
    assert_eq!(rig.mini.read_with(&rig.cx, |mini, cx| mini.unsent(cx)), "again");
}

#[gpui_kit::test]
fn nothing_is_cut_off_when_there_is_much(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    let title = "a-very-long-chat-title-without-a-single-space-in-it-".repeat(4);
    rig.start(1, &"One long question. ".repeat(60));
    let mini = rig.mini.clone();
    let now = Now {
        title: title.into(),
        working: true,
        doing: Some("Reading src/a/very/long/path/that/goes/on/and/on/export_everything.rs".into()),
        clock: Some("12h 34m".into()),
        ..Now::default()
    };
    rig.cx.update(|_, cx| mini.update(cx, |mini, cx| mini.set_now(now, cx)));
    rig.frames();
    rig.fits(&["mini-line", "mini-expand", "mini-close"]);
    rig.click("mini-line");
    rig.fits(&["mini-title", "mini-asked", "mini-doing", "mini-fold", "mini-expand", "mini-close"]);

    rig.prompt(question(6));
    rig.fits(&["questions-body", "mini-close"]);
    let limit: Pixels = theme::PROMPT_BODY_MAX_HEIGHT + px(80.);
    assert!(px(rig.standing().2) <= limit, "{:?}", rig.standing());
    rig.close_prompt();

    rig.prompt(Prompt::Approval {
        turn_id: "t".into(),
        tool_use_id: "p".into(),
        tool: "Run".into(),
        summary: String::new(),
        input: format!("{{\"command\": \"cargo test {}\"}}", "--and-more ".repeat(40)),
    });
    rig.fits(&["approval-preview", "approval-reject", "approval-approve"]);
    rig.click("approval-approve");
    assert_eq!(rig.answers.borrow().last(), Some(&PromptAnswer::Approve { tool_use_id: "p".into() }));
    rig.close_prompt();

    let table = "| a | b |\n|---|---|\n| one | two |\n\n".repeat(3);
    rig.end(1, &format!("{}\n\n{table}\n```\n{}\n```", "word ".repeat(400), "x".repeat(300)));
    rig.fits(&["mini-words", "mini-reply"]);
    assert!(px(rig.standing().2) <= theme::MINI_BODY_MAX_HEIGHT + px(80.), "{:?}", rig.standing());
}

#[gpui_kit::test]
fn a_turn_that_gave_no_reply_says_so(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.start(1, "Why?");
    rig.tell(ChatEvent::TurnFinished { chat_id: CHAT.into(), turn_id: "t1".into() });
    rig.now(false, "");
    rig.fits(&["mini-words", "mini-reply"]);
    rig.start(2, "Again?");
    rig.tell(ChatEvent::TurnFailed { chat_id: CHAT.into(), turn_id: "t2".into(), error: "The provider is busy.".into() });
    rig.now(false, "");
    rig.fits(&["mini-words", "mini-reply"]);
    rig.click("mini-expand");
    rig.click("mini-close");
    let heard = rig.heard();
    assert!(heard.ends_with(&[MiniEvent::Expand, MiniEvent::Close]), "{heard:?}");
}
