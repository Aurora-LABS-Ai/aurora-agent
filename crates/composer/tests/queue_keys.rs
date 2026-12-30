//! Sending while a reply runs, with real keys and clicks, against a made-up
//! engine queue that joins messages as the engine does.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use aurora_composer::{Composer, ComposerEvent};
use aurora_host::{FakeHost, Host};
use gpui_kit::{
    div, px, size, AppContext as _, Context, Entity, IntoElement, Modifiers, ParentElement as _,
    Render, Styled as _, TestAppContext, VisualTestContext, Window,
};
use serde_json::{json, Value};

struct Stage(Entity<Composer>);

impl Render for Stage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().flex().flex_col().justify_end().size_full().child(self.0.clone())
    }
}

type Waiting = Arc<Mutex<Option<String>>>;

struct Made<'a> {
    composer: Entity<Composer>,
    host: Arc<FakeHost>,
    waiting: Waiting,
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
    let waiting = Waiting::default();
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

    fn click(&mut self, name: &'static str) {
        let at = self.cx.debug_bounds(name).unwrap_or_else(|| panic!("{name} is not on screen")).center();
        self.cx.simulate_mouse_move(at, None, Modifiers::default());
        self.cx.simulate_click(at, Modifiers::default());
        self.cx.run_until_parked();
    }

    fn card(&mut self) -> bool {
        self.cx.debug_bounds("queued-card").is_some()
    }

    fn reply_ends(&mut self) {
        let composer = self.composer.clone();
        self.cx.update(|_, cx| composer.update(cx, |c, cx| c.set_state(true, false, cx)));
        self.cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn a_cancelled_card_fades_before_it_goes(cx: &mut TestAppContext) {
    let mut made = open(cx);
    made.say("one");
    made.click("queued-cancel");
    assert!(!made.card());
    assert!(made.cx.debug_bounds("queued-card-leaving").is_some());
    made.cx.executor().advance_clock(std::time::Duration::from_millis(200));
    made.cx.run_until_parked();
    assert!(made.cx.debug_bounds("queued-card-leaving").is_none());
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
    assert!(made.cx.debug_bounds("queued-pill-0").is_none());
    made.say("please");
    assert!(made.card());
    assert!(made.cx.debug_bounds("queued-pill-0").is_some(), "the pill's name is on the card");
}

#[gpui_kit::test]
fn a_second_message_joins_and_the_pencil_brings_both_back(cx: &mut TestAppContext) {
    let mut m = open(cx);
    m.say("one");
    m.say("two");
    assert!(m.sent.borrow().is_empty(), "nothing is sent while the reply runs");
    assert!(m.card());
    assert_eq!(m.waiting.lock().unwrap().as_deref(), Some("one\ntwo"));
    m.click("queued-edit");
    assert!(!m.card());
    assert_eq!(*m.waiting.lock().unwrap(), None);
    m.reply_ends();
    m.cx.simulate_keystrokes("enter");
    assert_eq!(*m.sent.borrow(), ["one\ntwo"]);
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
    m.click("queued-cancel");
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
