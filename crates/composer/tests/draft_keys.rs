//! What is typed stays with its chat, and comes back when a send fails.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use aurora_composer::{Composer, ComposerEvent};
use aurora_host::Host;
use aurora_models::{sample, Models};
use gpui_kit::{
    div, px, size, AppContext as _, ClipboardItem, Context, Entity, Image, ImageFormat,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, Styled as _, TestAppContext,
    VisualTestContext, Window,
};
use serde_json::json;

struct Stage(Entity<Composer>);

impl Render for Stage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().id("stage").flex().flex_col().justify_end().size_full().child(self.0.clone())
    }
}

type Sent = Rc<RefCell<Vec<String>>>;

fn open(cx: &mut TestAppContext) -> (Entity<Composer>, Sent, &mut VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| aurora_theme::init(cx, aurora_theme::Appearance::Dark));
    let mut db = sample::Db::default();
    db.providers = vec![sample::provider("acme", "Acme", "sk-test", true)];
    let mut model = sample::model("acme", "acme-one", 0);
    model["supportsVision"] = json!(true);
    db.models = vec![model];
    db.settings.insert("selectedModel".into(), json!("acme:acme-one"));
    let (host, _db) = sample::host(db);
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let composer = cx.new(|cx| {
            let mut composer = Composer::new(window, cx);
            let host: Arc<dyn Host> = host;
            composer.set_models(Models::new(host.clone()), host, window, cx);
            composer.accept_pictures(cx);
            composer.set_state(true, false, cx);
            composer.focus(window, cx);
            composer
        });
        made = Some(composer.clone());
        Stage(composer)
    });
    cx.simulate_resize(size(px(1000.), px(900.)));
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

fn chat(composer: &Entity<Composer>, id: &str, cx: &mut VisualTestContext) {
    let id = id.to_string();
    cx.update(|_, cx| composer.update(cx, |c, cx| c.set_chat(Some(id), None, None, cx)));
    cx.run_until_parked();
}

fn text(composer: &Entity<Composer>, cx: &mut VisualTestContext) -> String {
    cx.update(|_, cx| composer.read(cx).text(cx))
}

fn keys(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

/// A new chat has a new id every time; its words belong to the project. They
/// survive going to another chat, a newer new chat, and the next run.
#[gpui_kit::test]
fn a_new_chats_words_belong_to_its_project_and_outlive_the_program(cx: &mut TestAppContext) {
    let folder = std::env::temp_dir().join(format!("aurora-drafts-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let (composer, _, cx) = open(cx);
    let new_chat = |composer: &Entity<Composer>, id: &str, project: &str, cx: &mut VisualTestContext| {
        let (id, key) = (id.to_string(), format!("new:{project}"));
        cx.update(|_, cx| composer.update(cx, |c, cx| c.set_draft_key(&id, Some(key), cx)));
        chat(composer, &id, cx);
    };
    cx.update(|_, cx| composer.update(cx, |c, _| c.keep_drafts_in(Some(folder.clone()))));
    new_chat(&composer, "a1", "A", cx);
    cx.simulate_input("an idea for A");
    new_chat(&composer, "b1", "B", cx);
    assert_eq!(text(&composer, cx), "");
    chat(&composer, "written", cx);
    cx.simulate_input("half a reply");
    new_chat(&composer, "a2", "A", cx);
    assert_eq!(text(&composer, cx), "an idea for A", "a newer new chat of A finds them");

    // Typing has paused: the words are on disk.
    cx.executor().advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    let saved: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(folder.join("drafts.json")).expect("written"),
    )
    .expect("json");
    assert_eq!(saved, json!({ "new:A": "an idea for A", "written": "half a reply" }));

    // The first message is taken: from then on the chat keeps its own.
    keys(cx, "enter");
    cx.update(|_, cx| composer.update(cx, |c, cx| c.set_draft_key("a2", None, cx)));
    cx.simulate_input("a follow up");
    new_chat(&composer, "a3", "A", cx);
    assert_eq!(text(&composer, cx), "", "the sent words are not A's draft any more");
    chat(&composer, "a2", cx);
    assert_eq!(text(&composer, cx), "a follow up");

    // The next run reads them back.
    let again = cx.update(|window, cx| {
        cx.new(|cx| {
            let mut composer = Composer::new(window, cx);
            composer.keep_drafts_in(Some(folder.clone()));
            composer
        })
    });
    chat(&again, "written", cx);
    cx.update(|window, cx| again.update(cx, |c, cx| c.type_in("", window, cx)));
    assert_eq!(text(&again, cx), "half a reply");
    let _ = std::fs::remove_dir_all(&folder);
}

/// Alvan, 2026-12-29: a message already sent stood in the box of the next new
/// chat. The box was emptied, but not the words on disk: Aurora was started
/// again before anything else was typed.
#[gpui_kit::test]
fn a_sent_message_is_not_a_draft_after_a_restart(cx: &mut TestAppContext) {
    let folder = std::env::temp_dir().join(format!("aurora-sent-draft-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let (composer, sent, cx) = open(cx);
    cx.update(|_, cx| {
        composer.update(cx, |c, cx| {
            c.keep_drafts_in(Some(folder.clone()));
            c.set_draft_key("a1", Some("new:A".into()), cx);
        })
    });
    chat(&composer, "a1", cx);
    cx.simulate_input("let me know last work");
    cx.executor().advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    let on_disk = || std::fs::read_to_string(folder.join("drafts.json")).expect("written");
    assert!(on_disk().contains("let me know last work"));
    keys(cx, "enter");
    assert_eq!(sent.borrow().as_slice(), ["let me know last work"]);
    assert_eq!(on_disk(), "{}", "gone from the disk with the sending itself");

    // It did not get through: the words are back, and kept again.
    cx.update(|window, cx| composer.update(cx, |c, cx| assert!(c.send_failed("a1", window, cx))));
    cx.executor().advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    assert!(on_disk().contains("let me know last work"));
    let _ = std::fs::remove_dir_all(&folder);
}

#[gpui_kit::test]
fn each_chat_keeps_its_own_words_and_pictures(cx: &mut TestAppContext) {
    let (composer, _, cx) = open(cx);
    chat(&composer, "one", cx);
    cx.simulate_input("for one");
    let picture = Image::from_bytes(ImageFormat::Png, b"made-up".to_vec());
    cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_image(&picture)));
    keys(cx, "ctrl-v");
    assert!(cx.debug_bounds("picture-0").is_some());
    chat(&composer, "two", cx);
    assert_eq!(text(&composer, cx), "");
    assert!(cx.debug_bounds("picture-0").is_none(), "the picture is chat one's");
    cx.simulate_input("for two");
    chat(&composer, "one", cx);
    assert_eq!(text(&composer, cx), "for one");
    assert!(cx.debug_bounds("picture-0").is_some());
}

#[gpui_kit::test]
fn a_failed_send_goes_back_to_the_chat_it_came_from(cx: &mut TestAppContext) {
    let (composer, sent, cx) = open(cx);
    chat(&composer, "one", cx);
    cx.simulate_input("hello");
    keys(cx, "enter");
    assert_eq!(sent.borrow().as_slice(), ["hello"]);
    chat(&composer, "two", cx);
    cx.simulate_input("other words");
    cx.update(|window, cx| composer.update(cx, |c, cx| assert!(c.send_failed("one", window, cx))));
    cx.run_until_parked();
    assert_eq!(text(&composer, cx), "other words", "chat two is not written over");
    chat(&composer, "one", cx);
    assert_eq!(text(&composer, cx), "hello");
}

/// Film of the box: what can appear around it must not move it.
#[gpui_kit::test]
fn a_warning_and_a_pill_do_not_move_the_box(cx: &mut TestAppContext) {
    let (composer, _, cx) = open(cx);
    chat(&composer, "one", cx);
    cx.simulate_input("look at ");
    let before = cx.debug_bounds("composer-box").expect("box");
    cx.update(|window, cx| {
        composer.update(cx, |c, cx| {
            c.insert_pill("file:a.rs", "@a.rs", "a.rs", window, cx).expect("pill");
        })
    });
    cx.run_until_parked();
    assert_eq!(cx.debug_bounds("composer-box"), Some(before), "a pill");
    // A file that cannot be read says so.
    let gone = aurora_ui::DragPaths::new([std::path::PathBuf::from("Z:\\no\\such.png")]);
    cx.update(|window, cx| composer.update(cx, |c, cx| c.drop_dragged(&gone, window, cx)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("composer-problem").is_some(), "the reason is shown");
    assert_eq!(cx.debug_bounds("composer-box"), Some(before), "a warning");
}

/// A pasted log: the box still takes keys and sends the whole of it.
#[gpui_kit::test]
fn a_very_long_paste_stays_usable(cx: &mut TestAppContext) {
    let (composer, sent, cx) = open(cx);
    chat(&composer, "one", cx);
    let log = "2026-12-23 ERROR a long log line from a build\n".repeat(20_000);
    cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string(log.clone())));
    let started = std::time::Instant::now();
    keys(cx, "ctrl-v");
    println!("pasted {} KB in {:?}", log.len() / 1024, started.elapsed());
    let started = std::time::Instant::now();
    cx.simulate_input("why");
    cx.run_until_parked();
    println!("three keys after it in {:?}", started.elapsed());
    keys(cx, "enter");
    assert_eq!(sent.borrow()[0].len(), log.len() + "why".len());
}

/// The window may name Aurora Chat before it hands over the models.
#[gpui_kit::test]
fn the_product_named_before_the_models_is_kept(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| aurora_theme::init(cx, aurora_theme::Appearance::Dark));
    let mut db = sample::Db::default();
    db.providers = vec![sample::provider("acme", "Acme", "sk-test", true)];
    db.models = vec![sample::model("acme", "acme-one", 0)];
    db.settings.insert("selectedModel".into(), json!("acme:acme-one"));
    let (host, _db) = sample::host(db);
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let composer = cx.new(|cx| {
            let mut composer = Composer::new(window, cx);
            composer.set_chat_surface(true, cx);
            let host: Arc<dyn Host> = host;
            composer.set_models(Models::new(host.clone()), host, window, cx);
            composer.set_state(true, false, cx);
            composer
        });
        made = Some(composer.clone());
        Stage(composer)
    });
    cx.run_until_parked();
    let composer = made.expect("made");
    cx.update(|_, cx| {
        composer.update(cx, |c, cx| assert!(!c.toggle_plan(cx), "Aurora Chat has no Plan"));
    });
}

#[gpui_kit::test]
fn the_command_center_can_switch_to_plan(cx: &mut TestAppContext) {
    let (composer, _, cx) = open(cx);
    cx.update(|_, cx| composer.update(cx, |c, cx| assert!(c.toggle_plan(cx))));
    cx.run_until_parked();
    cx.update(|_, cx| assert!(composer.read(cx).plan(cx)));
    // Not while a reply runs.
    cx.update(|_, cx| {
        composer.update(cx, |c, cx| {
            c.set_state(true, true, cx);
            assert!(!c.toggle_plan(cx));
        })
    });
}

#[gpui_kit::test]
fn the_model_button_can_sit_above_the_words(cx: &mut TestAppContext) {
    let (composer, _, cx) = open(cx);
    assert!(cx.debug_bounds("model-band").is_none());
    cx.update(|_, cx| composer.update(cx, |c, cx| c.set_model_at_top(true, cx)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("model-band").is_some());
}
