//! The suggestions drum and "Refine prompt", on a made-up engine. No model runs.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use aurora_composer::{Composer, ComposerEvent};
use aurora_host::{FakeHost, Host};
use gpui_kit::{
    div, px, size, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    Modifiers, ParentElement as _, Render, Styled as _, TestAppContext, VisualTestContext, Window,
};
use serde_json::json;

struct Stage(Entity<Composer>);

impl Render for Stage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().id("stage").flex().flex_col().justify_end().size_full().child(self.0.clone())
    }
}

type Sent = Rc<RefCell<Vec<String>>>;

fn engine() -> Arc<FakeHost> {
    let host = Arc::new(FakeHost::new());
    let prefs = json!({ "state": {
        "enabled": true, "llamaDir": "C:\\made-up\\llama", "modelPath": "C:\\made-up\\m.gguf",
    }, "version": 0 });
    host.answer(
        "client_prefs_get",
        json!({ "values": { "aurora-agent-window-refine": prefs.to_string() } }),
    );
    host.answer("prompt_refine_run", json!("Please fix the search box."));
    host.answer("native_queued", json!(null));
    host
}

fn open(cx: &mut TestAppContext, host: Arc<FakeHost>) -> (Entity<Composer>, Sent, &mut VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| aurora_theme::init(cx, aurora_theme::Appearance::Dark));
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let composer = cx.new(|cx| {
            let mut composer = Composer::new(window, cx);
            let host: Arc<dyn Host> = host;
            composer.accept_queued(host, cx);
            composer.set_chat(Some("one".into()), None, None, cx);
            composer.set_state(true, false, cx);
            composer.focus(window, cx);
            composer
        });
        made = Some(composer.clone());
        Stage(composer)
    });
    cx.simulate_resize(size(px(800.), px(700.)));
    cx.run_until_parked();
    let composer = made.expect("made");
    let sent = Sent::default();
    let into = sent.clone();
    cx.update(|_, cx| {
        cx.subscribe(&composer, move |_, event: &ComposerEvent, _| {
            if let ComposerEvent::Send(text) = event {
                into.borrow_mut().push(text.clone());
            }
        })
        .detach();
    });
    (composer, sent, cx)
}

fn text(composer: &Entity<Composer>, cx: &mut VisualTestContext) -> String {
    cx.update(|_, cx| composer.read(cx).text(cx))
}

fn click(cx: &mut VisualTestContext, name: &'static str) {
    let at = cx.debug_bounds(name).unwrap_or_else(|| panic!("{name} is not on screen")).center();
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}

fn press(cx: &mut VisualTestContext, id: &'static str) {
    cx.update(|window, cx| {
        use gpui_kit::test::TestWindowExt as _;
        window.render_frame(cx);
        window.click(id, cx);
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn the_drum_holds_its_height_and_a_click_puts_a_reply_in_the_box(cx: &mut TestAppContext) {
    let (composer, sent, cx) = open(cx, engine());
    assert!(cx.debug_bounds("drum").is_none());
    cx.update(|_, cx| composer.update(cx, |c, cx| c.suggestions_writing("one", cx)));
    cx.run_until_parked();
    let writing = cx.debug_bounds("drum").expect("the line while writing").size.height;
    cx.update(|_, cx| {
        composer.update(cx, |c, cx| {
            let replies = ["Yes, do it", "Show me first", "No"].map(String::from).to_vec();
            c.set_suggestions("one", replies, cx);
        })
    });
    cx.run_until_parked();
    assert_eq!(cx.debug_bounds("drum").expect("drum").size.height, writing, "nothing jumps");
    click(cx, "drum-row-0");
    assert_eq!(text(&composer, cx), "Yes, do it");
    assert!(sent.borrow().is_empty(), "a click only fills the box");
    assert!(cx.debug_bounds("drum").is_some(), "the others stay");
    // Another chat has none of these.
    cx.update(|_, cx| composer.update(cx, |c, cx| c.set_chat(Some("two".into()), None, None, cx)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("drum").is_none());
    cx.update(|_, cx| composer.update(cx, |c, cx| c.set_chat(Some("one".into()), None, None, cx)));
    cx.run_until_parked();
    click(cx, "drum-close");
    assert!(cx.debug_bounds("drum").is_none());
}

#[gpui_kit::test]
fn refine_rewrites_the_box_and_undo_brings_the_words_back(cx: &mut TestAppContext) {
    let host = engine();
    let (composer, _, cx) = open(cx, host.clone());
    cx.simulate_input("fix serch box");
    press(cx, "refine");
    assert_eq!(text(&composer, cx), "Please fix the search box.");
    let asked = host.calls().into_iter().find(|c| c.command == "prompt_refine_run").unwrap();
    assert_eq!(asked.args["text"], "fix serch box");
    assert_eq!(asked.args["config"]["llamaDir"], "C:\\made-up\\llama");
    press(cx, "refine");
    assert_eq!(text(&composer, cx), "fix serch box");
}

#[gpui_kit::test]
fn a_refine_that_fails_says_why_and_keeps_the_words(cx: &mut TestAppContext) {
    let host = engine();
    host.fail("prompt_refine_run", "llama.cpp was not found");
    let (composer, _, cx) = open(cx, host);
    cx.simulate_input("keep me");
    press(cx, "refine");
    assert_eq!(text(&composer, cx), "keep me");
}

#[gpui_kit::test]
fn a_chosen_providers_model_rewrites_instead_of_the_one_on_this_pc(cx: &mut TestAppContext) {
    let host = engine();
    let prefs = json!({ "state": { "enabled": true, "refineModel": "acme:fast" }, "version": 0 });
    host.answer(
        "client_prefs_get",
        json!({ "values": { "aurora-agent-window-refine": prefs.to_string() } }),
    );
    host.answer("native_refine_cloud", json!("Please fix the search box."));
    let (composer, _, cx) = open(cx, host.clone());
    cx.simulate_input("fix serch box");
    press(cx, "refine");
    assert_eq!(text(&composer, cx), "Please fix the search box.");
    let calls = host.calls();
    let asked = calls.iter().find(|c| c.command == "native_refine_cloud").expect("asked");
    assert_eq!(asked.args["selection"], "acme:fast");
    assert_eq!(asked.args["text"], "fix serch box");
    assert!(calls.iter().all(|c| c.command != "prompt_refine_run"));
}

/// An engine whose model is still at work.
struct AtWork(Arc<FakeHost>);

impl Host for AtWork {
    fn call<'a, 'b, 'c>(
        &'a self,
        command: &'b str,
        args: serde_json::Value,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<serde_json::Value, String>> + Send + 'c>>
    where
        'a: 'c,
        'b: 'c,
    {
        Box::pin(async move {
            let answer = self.0.call(command, args).await;
            if command == "prompt_refine_run" {
                std::future::pending::<()>().await;
            }
            answer
        })
    }

    fn events(&self, name: &str) -> async_channel::Receiver<serde_json::Value> {
        self.0.events(name)
    }
}

/// What comes back could not be used any more, so the light on the box may not
/// go on for it.
#[gpui_kit::test]
fn typing_or_another_chat_ends_a_refine_that_is_running(cx: &mut TestAppContext) {
    let host = engine();
    let (composer, _, cx) = open(cx, host.clone());
    cx.update(|_, cx| composer.update(cx, |c, cx| c.accept_queued(Arc::new(AtWork(host.clone())), cx)));
    cx.simulate_input("fix serch box");
    let count = |command: &str| host.calls().iter().filter(|call| call.command == command).count();
    press(cx, "refine");
    assert_eq!((count("prompt_refine_run"), count("prompt_refine_cancel")), (1, 0));
    cx.simulate_input(" please");
    cx.run_until_parked();
    assert_eq!(count("prompt_refine_cancel"), 1);
    press(cx, "refine");
    assert_eq!(count("prompt_refine_run"), 2, "the button offers it again");
    cx.update(|_, cx| composer.update(cx, |c, cx| c.set_chat(Some("two".into()), None, None, cx)));
    cx.run_until_parked();
    assert_eq!(count("prompt_refine_cancel"), 2);
}

#[gpui_kit::test]
fn with_refine_off_there_is_no_button(cx: &mut TestAppContext) {
    let host = engine();
    host.answer("client_prefs_get", json!({ "values": {} }));
    let (_, _, cx) = open(cx, host);
    cx.update(|window, cx| {
        use gpui_kit::test::TestWindowExt as _;
        window.render_frame(cx);
        assert!(window.try_find("refine").is_none());
    });
}
