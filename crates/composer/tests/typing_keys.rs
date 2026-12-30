//! Typing help and quick replies, on a made-up engine with real keys. No
//! dictionary is loaded and no model runs.

use std::sync::Arc;

use aurora_chat_model::ChatEvent;
use aurora_composer::Composer;
use aurora_host::{FakeHost, Host};
use gpui_kit::{
    div, px, size, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    Styled as _, TestAppContext, VisualTestContext, Window,
};
use serde_json::{json, Value};

struct Stage(Entity<Composer>);

impl Render for Stage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().flex().flex_col().justify_end().size_full().child(self.0.clone())
    }
}

fn engine(typing: Value, assists: Value) -> Arc<FakeHost> {
    let host = Arc::new(FakeHost::new());
    host.answer(
        "client_prefs_get",
        json!({ "values": {
            "aurora-agent-window-typing": json!({ "state": typing, "version": 0 }).to_string(),
            "aurora-agent-window-refine": json!({ "state": assists, "version": 0 }).to_string(),
        } }),
    );
    host.answer("typing_assist_ensure_ready", json!(true));
    host.answer_with("typing_assist_correct", |args| {
        Ok(match args["word"].as_str() {
            Some("teh") => json!("the"),
            _ => Value::Null,
        })
    });
    host.answer_with("typing_assist_query", |args| {
        let text = args["textBeforeCaret"].as_str().unwrap_or_default();
        Ok(if text.ends_with("hel") {
            json!({ "insert": "lo", "word": "hello" })
        } else {
            Value::Null
        })
    });
    host.answer("native_queued", json!(null));
    host.answer("typing_assist_learn", json!(null));
    host.answer("typing_assist_undo_correct", json!(null));
    host
}

fn all_on() -> Arc<FakeHost> {
    engine(json!({ "autocorrect": true, "completion": true, "nextWord": true, "learn": true }), json!({}))
}

fn open(cx: &mut TestAppContext, host: Arc<FakeHost>) -> (Entity<Composer>, &mut VisualTestContext) {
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
    (made.expect("made"), cx)
}

fn typed(cx: &mut VisualTestContext, words: &str) {
    cx.simulate_input(words);
    cx.executor().advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
}

fn keys(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

fn text(composer: &Entity<Composer>, cx: &mut VisualTestContext) -> String {
    composer.read_with(cx, |c, cx| c.text(cx))
}

fn ghost(composer: &Entity<Composer>, cx: &mut VisualTestContext) -> Option<String> {
    composer.read_with(cx, |c, _| c.suggested_words().map(str::to_string))
}

fn asked(host: &FakeHost, command: &str) -> Vec<Value> {
    host.calls().into_iter().filter(|c| c.command == command).map(|c| c.args).collect()
}

#[gpui_kit::test]
fn a_fix_is_one_undo_step_and_is_not_made_again(cx: &mut TestAppContext) {
    let host = all_on();
    let (composer, cx) = open(cx, host.clone());
    typed(cx, "teh ");
    assert_eq!(text(&composer, cx), "the ");
    keys(cx, "ctrl-z");
    assert_eq!(text(&composer, cx), "teh ", "one step gives back what was typed");
    assert_eq!(asked(&host, "typing_assist_undo_correct")[0]["original"], "teh");

    keys(cx, "ctrl-a backspace");
    typed(cx, "teh ");
    assert_eq!(text(&composer, cx), "the ");
    keys(cx, "backspace");
    assert_eq!(text(&composer, cx), "teh ", "Backspace right after a fix undoes it too");
    assert_eq!(asked(&host, "typing_assist_undo_correct").len(), 2);
}

#[gpui_kit::test]
fn grey_words_are_taken_with_tab_or_right_and_let_go_with_escape(cx: &mut TestAppContext) {
    let host = all_on();
    let (composer, cx) = open(cx, host.clone());
    typed(cx, "hel");
    assert_eq!(ghost(&composer, cx).as_deref(), Some("lo"));
    assert_eq!(text(&composer, cx), "hel", "grey words are not in the box");
    keys(cx, "tab");
    assert_eq!(text(&composer, cx), "hello");
    assert_eq!(ghost(&composer, cx), None);
    assert_eq!(asked(&host, "typing_assist_learn").last().unwrap()["word"], "hello");
    keys(cx, "ctrl-z");
    assert_eq!(text(&composer, cx), "hel", "one step takes them back out");

    typed(cx, " hel");
    keys(cx, "right");
    assert_eq!(text(&composer, cx), "hel hello");

    typed(cx, " hel");
    keys(cx, "escape");
    assert_eq!(ghost(&composer, cx), None);
    keys(cx, "tab");
    assert!(!text(&composer, cx).ends_with("hello"), "let go is let go");

    // Typing what they say shortens them without another question.
    keys(cx, "ctrl-a backspace");
    typed(cx, "hel");
    let before = asked(&host, "typing_assist_query").len();
    typed(cx, "l");
    assert_eq!(ghost(&composer, cx).as_deref(), Some("o"));
    assert_eq!(asked(&host, "typing_assist_query").len(), before);
    // The caret moved away: nothing is offered there.
    keys(cx, "left");
    assert_eq!(ghost(&composer, cx), None);
}

#[gpui_kit::test]
fn words_the_window_put_in_are_typed_after(cx: &mut TestAppContext) {
    let (composer, cx) = open(cx, all_on());
    cx.update(|window, cx| composer.update(cx, |c, cx| c.set_text("say he", window, cx)));
    typed(cx, "l");
    assert_eq!(text(&composer, cx), "say hel");
    assert_eq!(ghost(&composer, cx).as_deref(), Some("lo"), "the first key after them gets help");
}

#[gpui_kit::test]
fn code_paths_and_commands_get_no_help(cx: &mut TestAppContext) {
    let host = all_on();
    let (composer, cx) = open(cx, host.clone());
    for words in ["see src/teh ", "a `teh ", "@teh ", "mail a@teh ", "আমি teh "] {
        keys(cx, "ctrl-a backspace");
        typed(cx, words);
        assert_eq!(text(&composer, cx), words);
    }
    // The plain words before them are checked; the code word never is.
    let corrected = asked(&host, "typing_assist_correct");
    assert!(corrected.iter().all(|a| a["word"] != "teh"), "{corrected:?}");
    assert!(asked(&host, "typing_assist_query")
        .iter()
        .all(|a| !a["textBeforeCaret"].as_str().unwrap().contains('/')));
}

#[gpui_kit::test]
fn switched_off_it_asks_nothing(cx: &mut TestAppContext) {
    let host = engine(json!({ "learn": false }), json!({}));
    let (composer, cx) = open(cx, host.clone());
    typed(cx, "teh hel");
    assert_eq!(text(&composer, cx), "teh hel");
    assert_eq!(ghost(&composer, cx), None);
    assert!(host.calls().iter().all(|c| !c.command.starts_with("typing_assist_")));
}

#[gpui_kit::test]
fn quick_replies_follow_a_reply_only_with_the_switch_on(cx: &mut TestAppContext) {
    let on = json!({ "replySuggestionsEnabled": true, "replySuggestModel": "acme:small" });
    for (assists, expected) in [(on, 1), (json!({ "replySuggestModel": "acme:small" }), 0)] {
        let host = engine(json!({}), assists);
        host.answer("native_suggest", json!(["Run the tests", "Show the diff"]));
        let (composer, cx) = open(cx, host.clone());
        let finished = ChatEvent::TurnFinished { chat_id: "one".into(), turn_id: "t".into() };
        cx.update(|window, cx| composer.update(cx, |c, cx| c.hear(&finished, window, cx)));
        cx.run_until_parked();
        let runs = asked(&host, "native_suggest");
        assert_eq!(runs.len(), expected);
        if expected == 1 {
            assert_eq!(runs[0]["threadId"], "one");
            assert!(cx.debug_bounds("drum").is_some(), "the chips show");
        }
    }
}
