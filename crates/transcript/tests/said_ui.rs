//! The message that waits for the model: a line among the steps from the moment
//! it is sent, in the place it has once it was read (Alvan, 2027-01-02).

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use aurora_chat_model::{ChatEvent, Item, ToolCall, ToolStatus, Transcript};
use aurora_transcript::{TranscriptEvent, TranscriptView, Waiting, WaitingAsk};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{px, size, AppContext as _, Bounds, Entity, Modifiers, Pixels, TestAppContext, VisualTestContext};

const CHAT: &str = "test";

struct Rig<'a> {
    cx: &'a mut VisualTestContext,
    view: Entity<TranscriptView>,
    asked: Rc<RefCell<Vec<WaitingAsk>>>,
}

fn user(id: &str, text: &str) -> Item {
    Item::User { id: id.into(), text: text.into(), started_at: Some(1), ended_at: None, pictures: Vec::new() }
}

fn step(id: &str, done: bool) -> Item {
    Item::Tool {
        id: id.into(),
        name: "Run".into(),
        summary: String::new(),
        status: if done { ToolStatus::Done } else { ToolStatus::Running },
        call: Arc::new(ToolCall {
            tool: "shell_execute".into(),
            args: r#"{"command":"sleep 60","shell":"bash"}"#.into(),
            args_complete: true,
            result: done.then(|| r#"{"exitCode":0}"#.into()),
            ..ToolCall::default()
        }),
    }
}

fn waits(text: &str, held: bool) -> Option<Waiting> {
    Some(Waiting { text: text.into(), pictures: Vec::new(), chips: Vec::new(), held })
}

/// A turn with two steps done and one running.
fn rig(cx: &mut TestAppContext) -> Rig<'_> {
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
    let asked = Rc::new(RefCell::new(Vec::new()));
    let into = asked.clone();
    cx.update(|_, cx| {
        cx.subscribe(&view, move |_, event: &TranscriptEvent, _| {
            if let TranscriptEvent::Waiting { what, .. } = event {
                into.borrow_mut().push(what.clone());
            }
        })
        .detach();
        view.update(cx, |view, cx| {
            let items = vec![user("u", "go")];
            view.show(Transcript { chat_id: CHAT.into(), title: "Test".into(), items }, cx);
        });
    });
    let mut rig = Rig { cx, view, asked };
    rig.send(ChatEvent::TurnStarted { chat_id: CHAT.into(), turn_id: "t".into(), started_at: 1 });
    for (id, done) in [("a", true), ("b", true), ("c", false)] {
        rig.item(step(id, done));
    }
    rig.frames(70);
    rig
}

impl Rig<'_> {
    fn frames(&mut self, count: usize) {
        for _ in 0..count {
            let frame = Duration::from_millis(16); // theme-exempt: a test frame
            std::thread::sleep(frame);
            self.cx.executor().advance_clock(frame);
            self.cx.update(|window, cx| window.render_frame(cx));
            self.cx.run_until_parked();
        }
    }

    fn send(&mut self, event: ChatEvent) {
        let view = self.view.clone();
        self.cx.update(|_, cx| view.update(cx, |view, cx| view.apply(&event, cx)));
    }

    fn item(&mut self, item: Item) {
        self.send(ChatEvent::ItemUpsert { chat_id: CHAT.into(), item });
    }

    fn tell(&mut self, waiting: Option<Waiting>) {
        let view = self.view.clone();
        self.cx.update(|_, cx| view.update(cx, |view, cx| view.set_waiting(CHAT, waiting, cx)));
    }

    fn at(&mut self, name: &'static str) -> Option<Bounds<Pixels>> {
        self.cx.debug_bounds(name)
    }

    fn click(&mut self, name: &'static str) {
        let at = self.at(name).unwrap_or_else(|| panic!("{name} is not drawn")).center();
        self.cx.simulate_click(at, Modifiers::default());
        self.frames(3);
    }
}

#[gpui_kit::test]
fn it_stands_under_the_last_step_and_does_not_move_when_it_is_read(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.tell(waits("and the docs", false));
    rig.frames(2);
    let last = rig.at("step-c").expect("the running step");
    let line = rig.at("user-waiting:1").expect("there at once");
    assert!(line.top() >= last.bottom() && line.top() - last.bottom() < px(16.), "{line:?} under {last:?}");
    rig.frames(70);
    let line = rig.at("user-waiting:1").expect("the line");

    // The message box hears of it first: for a moment nothing waits and the chat
    // has no message yet.
    rig.item(step("c", true));
    rig.tell(None);
    rig.frames(3);
    assert_eq!(rig.at("user-waiting:1"), Some(line), "it went away in between");
    rig.item(user("said", "and the docs"));
    rig.frames(1);
    assert_eq!(rig.at("user-said"), Some(line), "read, it stands where it stood");
    assert!(rig.at("user-waiting:1").is_none(), "and only once");
    // The next step goes under it, and it stays.
    rig.item(step("d", false));
    rig.frames(70);
    assert_eq!(rig.at("user-said"), Some(line));
    assert!(rig.at("step-d").is_some_and(|next| next.top() >= line.bottom()));
}

#[gpui_kit::test]
fn it_is_changed_in_its_own_place(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.tell(waits("and the docs", false));
    rig.frames(30);
    let line = rig.at("user-waiting:1").expect("the line");
    rig.click("waiting-edit");
    assert_eq!(*rig.asked.borrow(), [WaitingAsk::Edit]);
    rig.tell(waits("and the docs", true));
    rig.frames(3);
    let open = rig.at("user-waiting:1").expect("the line with its field");
    assert_eq!(open.origin, line.origin, "in the same place");
    assert!((open.size.height - line.size.height).abs() <= px(3.), "{open:?} {line:?}");

    // Something more is sent meanwhile, then it is changed with real keys.
    rig.tell(waits("and the docs\nand tests", true));
    rig.frames(2);
    rig.cx.simulate_input(" now");
    rig.cx.simulate_keystrokes("enter");
    rig.frames(2);
    let sent = rig.asked.borrow().last().cloned();
    assert!(
        matches!(&sent, Some(WaitingAsk::Send(text)) if text.contains("and the docs") && text.contains("and tests") && text.contains("now")),
        "{sent:?}"
    );
    assert!(rig.at("waiting-words").is_none(), "the line is a line again");

    rig.tell(waits("x", true));
    rig.frames(3);
    rig.cx.simulate_input("yz");
    rig.cx.simulate_keystrokes("escape");
    rig.frames(2);
    assert_eq!(rig.asked.borrow().last(), Some(&WaitingAsk::Keep));
    rig.click("waiting-drop");
    assert_eq!(rig.asked.borrow().last(), Some(&WaitingAsk::TakeBack));
    assert!(rig.at("user-waiting:1").is_none());
}

#[gpui_kit::test]
fn what_was_typed_is_there_when_the_person_comes_back(cx: &mut TestAppContext) {
    let mut rig = rig(cx);
    rig.tell(waits("one", true));
    rig.frames(3);
    rig.cx.simulate_input(" two");
    rig.frames(1);
    let view = rig.view.clone();
    for (chat, text) in [("other", "elsewhere"), (CHAT, "go")] {
        rig.cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.show(Transcript { chat_id: chat.into(), title: "T".into(), items: vec![user("u", text)] }, cx)
            })
        });
        rig.frames(4);
        assert_eq!(rig.at("waiting-words").is_some(), chat == CHAT, "only in its own chat");
    }
    rig.click("waiting-send");
    assert_eq!(rig.asked.borrow().last(), Some(&WaitingAsk::Send("one two".into())));
}
