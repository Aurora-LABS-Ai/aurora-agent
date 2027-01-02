//! Picked page elements in the message box: a pill where the caret is, and
//! what goes out with the words.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use aurora_composer::{Attached, Composer, ComposerEvent};
use aurora_host::{FakeHost, Host};
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use serde_json::{json, Value};

type Sent = Rc<RefCell<Vec<(String, Attached)>>>;

fn element(selector: &str, text: &str) -> Value {
    json!({ "selector": selector, "tagName": "button", "text": text, "url": "http://localhost:1/" })
}

fn open(cx: &mut TestAppContext) -> (Entity<Composer>, Sent, &mut VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| aurora_theme::init(cx, aurora_theme::Appearance::Dark));
    let (composer, cx) = cx.add_window_view(|window, cx| {
        let mut composer = Composer::new(window, cx);
        composer.set_state(true, false, cx);
        composer.focus(window, cx);
        composer
    });
    cx.run_until_parked();
    let sent = Sent::default();
    let into = sent.clone();
    cx.update(|_, cx| {
        cx.subscribe(&composer, move |composer, event: &ComposerEvent, cx| {
            if let ComposerEvent::Send(text) = event {
                into.borrow_mut().push((text.clone(), composer.read(cx).attached()));
            }
        })
        .detach();
    });
    (composer, sent, cx)
}

fn pick(composer: &Entity<Composer>, cx: &mut VisualTestContext, element: Value) -> bool {
    let composer = composer.clone();
    let added = cx.update(|window, cx| composer.update(cx, |c, cx| c.add_element(element, window, cx)));
    cx.run_until_parked();
    added
}

fn keys(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_pick_lands_at_the_caret_and_goes_out_in_full(cx: &mut TestAppContext) {
    let (composer, sent, cx) = open(cx);
    cx.simulate_input("make");
    assert!(pick(&composer, cx, element("#save", "Save")));
    assert!(!pick(&composer, cx, element("#save", "Save")), "the same node is not added twice");
    cx.simulate_input("bigger than");
    assert!(pick(&composer, cx, element("#drop", "Drop")));
    keys(cx, "enter");

    let (text, attached) = sent.borrow()[0].clone();
    assert_eq!(text, "make @element:1 bigger than @element:2");
    assert_eq!(
        attached.context.expect("context")["pickedElements"],
        json!([{ "index": 1, "element": element("#save", "Save") },
               { "index": 2, "element": element("#drop", "Drop") }])
    );
    assert!(attached.chips.is_empty(), "the engine link makes the saved pills from the elements");
    // Gone with the message.
    cx.simulate_input("thanks");
    keys(cx, "enter");
    assert_eq!(sent.borrow()[1], ("thanks".to_string(), Attached::default()));
}

#[gpui_kit::test]
fn a_removed_pill_takes_its_element_and_the_rest_are_numbered_again(cx: &mut TestAppContext) {
    let (composer, sent, cx) = open(cx);
    assert!(pick(&composer, cx, element("#one", "One")));
    assert!(pick(&composer, cx, element("#two", "Two")));
    // Before the second pill: one step over its space, one over the pill,
    // then Backspace twice takes the first one's space and the pill.
    keys(cx, "left left backspace backspace");
    keys(cx, "enter");
    let (text, attached) = sent.borrow()[0].clone();
    assert_eq!(text, "@element:1");
    assert_eq!(attached.context.expect("context")["pickedElements"], json!([{ "index": 1, "element": element("#two", "Two") }]));
}

#[gpui_kit::test]
fn aurora_chat_takes_no_elements(cx: &mut TestAppContext) {
    let (composer, _sent, cx) = open(cx);
    cx.update(|_, cx| composer.update(cx, |c, cx| c.set_chat_surface(true, cx)));
    assert!(!pick(&composer, cx, element("#save", "Save")));
}

#[gpui_kit::test]
fn a_queued_message_keeps_its_elements_when_it_is_changed(cx: &mut TestAppContext) {
    let (composer, _sent, cx) = open(cx);
    let host = Arc::new(FakeHost::new());
    let waiting = Arc::new(Mutex::new(None::<String>));
    let asked = Arc::new(Mutex::new(Vec::<Value>::new()));
    let (queue, seen) = (waiting.clone(), asked.clone());
    host.answer_with("native_enqueue", move |args| {
        seen.lock().unwrap().push(args.clone());
        let mut queue = queue.lock().unwrap();
        let text = args["text"].as_str().unwrap_or_default();
        *queue = Some(queue.take().map_or(text.to_string(), |first| format!("{first}\n{text}")));
        Ok(json!({ "text": *queue, "pictures": [] }))
    });
    let queue = waiting.clone();
    host.answer_with("native_queued", move |_| Ok(queue.lock().unwrap().as_ref().map_or(Value::Null, |t| json!({ "text": t }))));
    let queue = waiting.clone();
    host.answer_with("native_take_queued", move |_| Ok(json!({ "text": queue.lock().unwrap().take(), "pictures": [] })));
    cx.update(|_, cx| {
        composer.update(cx, |c, cx| {
            c.accept_queued(host.clone() as Arc<dyn Host>, cx);
            c.set_chat(Some("chat-1".into()), None, None, cx);
            c.set_state(true, true, cx);
        })
    });
    cx.run_until_parked();

    assert!(pick(&composer, cx, element("#one", "One")));
    keys(cx, "enter");
    assert!(pick(&composer, cx, element("#two", "Two")));
    keys(cx, "enter");
    {
        let asked = asked.lock().unwrap();
        assert_eq!(asked[0]["text"], "@element:1");
        assert_eq!(asked[1]["text"], "@element:2", "numbered on from the message waiting");
        assert_eq!(asked[1]["context"]["pickedElements"][0]["index"], 2);
        assert_eq!(asked[1]["chips"][0], json!({ "kind": "element", "title": "<button> Two", "value": "#two", "path": "2" }));
    }

    // Changed in its line: both elements go with the new words.
    cx.update(|_, cx| composer.update(cx, |c, cx| c.hold_waiting(cx)));
    cx.run_until_parked();
    cx.update(|_, cx| composer.update(cx, |c, cx| c.send_waiting(Some("@element:1 and @element:2, please".into()), cx)));
    cx.run_until_parked();
    let asked = asked.lock().unwrap();
    assert_eq!(asked[2]["context"]["pickedElements"].as_array().map(Vec::len), Some(2));
}
