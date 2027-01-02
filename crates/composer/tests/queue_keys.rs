//! Sending while a reply runs, with real keys and clicks, against a made-up
//! engine queue that joins messages as the engine does.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use aurora_composer::{Composer, ComposerEvent, Waiting};
use aurora_host::{FakeHost, Host};
use gpui_kit::{
    div, px, size, AppContext as _, Context, Entity, IntoElement, ParentElement as _,
    Render, Styled as _, TestAppContext, VisualTestContext, Window,
};
use serde_json::{json, Value};

struct Stage(Entity<Composer>);

impl Render for Stage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().flex().flex_col().justify_end().size_full().child(self.0.clone())
    }
}

type Held = Arc<Mutex<Option<String>>>;

struct Made<'a> {
    composer: Entity<Composer>,
    host: Arc<FakeHost>,
    waiting: Held,
    sent: Rc<RefCell<Vec<String>>>,
    cx: &'a mut VisualTestContext,
}

fn answer(waiting: &Option<String>) -> Value {
    waiting.as_ref().map_or(Value::Null, |text| json!({ "text": text, "pictures": [] }))
}

fn open(cx: &mut TestAppContext) -> Made<'_> {
    cx.update(gpui_kit::init);
    cx.update(|cx| aurora_theme::init(cx, aurora_theme::Appearance::Dark));
    let host = Arc::new(FakeHost::new());
    let waiting = Held::default();
    let queue = waiting.clone();
    host.answer_with("native_enqueue", move |args| {
        let mut queue = queue.lock().unwrap();
        let text = args["text"].as_str().unwrap_or_default();
        *queue = Some(queue.take().map_or(text.to_string(), |first| format!("{first}\n{text}")));
        Ok(answer(&queue))
    });
    let queue = waiting.clone();
    host.answer_with("native_queued", move |_| Ok(answer(&queue.lock().unwrap())));
    let queue = waiting.clone();
    host.answer_with("native_take_queued", move |_| Ok(answer(&queue.lock().unwrap().take())));
    let given = host.clone();
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let composer = cx.new(|cx| {
            let mut composer = Composer::new(window, cx);
            composer.accept_queued(given as Arc<dyn Host>, cx);
            composer.set_chat(Some("chat-1".into()), None, None, cx);
            composer.set_state(true, true, cx);
            composer.focus(window, cx);
            composer
        });
        made = Some(composer.clone());
        Stage(composer)
    });
    cx.simulate_resize(size(px(1000.), px(900.)));
    cx.run_until_parked();
    let composer = made.expect("made");
    let sent = Rc::new(RefCell::new(Vec::new()));
    let into = sent.clone();
    cx.update(|_, cx| {
        cx.subscribe(&composer, move |_, event: &ComposerEvent, _| {
            if let ComposerEvent::Send(text) = event {
                into.borrow_mut().push(text.clone());
            }
        })
        .detach();
    });
    Made { composer, host, waiting, sent, cx }
}

impl Made<'_> {
    fn say(&mut self, text: &str) {
        self.cx.simulate_input(text);
        self.cx.simulate_keystrokes("enter");
        self.cx.run_until_parked();
    }

    /// What the person did with the line in the chat.
    fn line(&mut self, what: impl FnOnce(&mut Composer, &mut Context<Composer>)) {
        let composer = self.composer.clone();
        self.cx.update(|_, cx| composer.update(cx, what));
        self.cx.run_until_parked();
    }

    fn shown(&mut self) -> Option<Waiting> {
        self.composer.read_with(self.cx, |c, _| c.waiting().expect("a chat").1)
    }

    fn card(&mut self) -> bool {
        self.shown().is_some()
    }

    fn reply_ends(&mut self) {
        let composer = self.composer.clone();
        self.cx.update(|_, cx| composer.update(cx, |c, cx| c.set_state(true, false, cx)));
        self.cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn a_queued_message_shows_what_its_pills_attach(cx: &mut TestAppContext) {
    let mut made = open(cx);
    made.host.answer(
        "native_prompt_catalog",
        json!({ "rules": [], "skills": [{ "storageKey": "global:x", "id": "review", "name": "Review",
            "description": "", "triggers": [], "source": "global" }] }),
    );
    made.host.answer("mcp_get_servers", json!([]));
    let (composer, host) = (made.composer.clone(), made.host.clone());
    made.cx.update(|_, cx| composer.update(cx, |c, cx| c.set_commands(host as Arc<dyn Host>, cx)));
    made.cx.simulate_input("/rev");
    made.cx.run_until_parked();
    made.cx.simulate_keystrokes("enter");
    made.cx.run_until_parked();
    made.say("please");
    let chips = made.shown().expect("it waits").attached.chips;
    assert_eq!(chips.len(), 1, "the chat draws its pill: {chips:?}");
}

#[gpui_kit::test]
fn a_message_being_changed_is_out_of_the_models_reach(cx: &mut TestAppContext) {
    let mut m = open(cx);
    m.say("one");
    m.say("two");
    assert!(m.sent.borrow().is_empty(), "nothing is sent while the reply runs");
    assert_eq!(m.waiting.lock().unwrap().as_deref(), Some("one\ntwo"));
    m.line(Composer::hold_waiting);
    assert_eq!(*m.waiting.lock().unwrap(), None, "the engine has nothing to give the model");
    assert!(m.shown().is_some_and(|waiting| waiting.held));
    // One more goes with it, and the reply goes on reading other things.
    m.say("three");
    m.host.emit("agent_event", json!({ "turn_id": "t", "event": { "type": "queued_message_injected" } }));
    m.cx.run_until_parked();
    assert_eq!(m.shown().map(|waiting| waiting.text).as_deref(), Some("one\ntwo\nthree"));
    assert_eq!(*m.waiting.lock().unwrap(), None);
    m.line(|composer, cx| composer.send_waiting(Some("changed".into()), cx));
    assert_eq!(m.waiting.lock().unwrap().as_deref(), Some("changed"));
    assert!(m.shown().is_some_and(|waiting| !waiting.held));
}

#[gpui_kit::test]
fn a_reply_that_ends_while_it_is_changed_waits_for_it(cx: &mut TestAppContext) {
    let mut m = open(cx);
    m.say("later");
    m.line(Composer::hold_waiting);
    m.reply_ends();
    assert!(m.sent.borrow().is_empty() && m.card(), "it is still being changed");
    m.line(|composer, cx| composer.send_waiting(None, cx));
    assert_eq!(*m.sent.borrow(), ["later"], "let go as it was, it is the next message");
    assert!(!m.card());
}

#[gpui_kit::test]
fn a_reply_that_ends_first_sends_what_waited(cx: &mut TestAppContext) {
    let mut m = open(cx);
    m.say("later");
    m.reply_ends();
    assert_eq!(*m.sent.borrow(), ["later"]);
    assert!(!m.card());
    assert_eq!(*m.waiting.lock().unwrap(), None);
}

#[gpui_kit::test]
fn the_card_goes_when_the_reply_reads_it(cx: &mut TestAppContext) {
    let mut m = open(cx);
    m.say("now");
    m.waiting.lock().unwrap().take();
    m.host.emit("agent_event", json!({ "turn_id": "t", "event": { "type": "queued_message_injected" } }));
    m.cx.run_until_parked();
    assert!(!m.card());
    m.reply_ends();
    assert!(m.sent.borrow().is_empty(), "it went in already");
}

#[gpui_kit::test]
fn cancel_drops_it_and_a_failure_gives_the_words_back(cx: &mut TestAppContext) {
    let mut m = open(cx);
    m.say("no");
    m.line(Composer::drop_waiting);
    assert!(!m.card());
    m.reply_ends();
    assert!(m.sent.borrow().is_empty());

    let composer = m.composer.clone();
    m.cx.update(|_, cx| composer.update(cx, |c, cx| c.set_state(true, true, cx)));
    m.host.fail("native_enqueue", "disk full");
    m.say("keep me");
    assert!(!m.card());
    let problem = m.composer.read_with(m.cx, |c, _| c.problem());
    assert!(problem.is_some_and(|p| p.contains("disk full")));
    m.reply_ends();
    m.cx.simulate_keystrokes("enter");
    assert_eq!(*m.sent.borrow(), ["keep me"]);
}

#[gpui_kit::test]
fn pills_are_queued_and_stay_with_a_message_sent_afterwards(cx: &mut TestAppContext) {
    let mut m = open(cx);
    m.host.answer(
        "native_prompt_catalog",
        json!({ "rules": ["style.md"], "skills": [] }),
    );
    m.host.answer("mcp_get_servers", json!([]));
    let (composer, host) = (m.composer.clone(), m.host.clone());
    m.cx.update(|_, cx| composer.update(cx, |c, cx| c.set_commands(host, cx)));
    m.cx.simulate_input("/sty");
    m.cx.run_until_parked();
    m.cx.simulate_keystrokes("enter");
    m.cx.run_until_parked();
    m.say("tidy it");
    assert!(m.card());
    let calls = m.host.calls();
    let call = calls.iter().find(|call| call.command == "native_enqueue").expect("queued");
    assert_eq!(call.args["ruleFiles"], json!(["style.md"]));
    assert_eq!(call.args["text"], "/style tidy it");
    m.reply_ends();
    let attached = m.composer.read_with(m.cx, |c, _| c.attached());
    assert_eq!(attached.rule_files, ["style.md"]);
    assert_eq!(*m.sent.borrow(), ["/style tidy it"]);
}
