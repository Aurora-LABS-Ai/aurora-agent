//! The microphone button and read aloud in a headless window, against a
//! made-up engine, microphone and speaker. Nothing is recorded or played.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use aurora_chat_model::{ChatEvent, Item};
use aurora_composer::Composer;
use aurora_host::{FakeHost, Host};
use aurora_voice::{Microphone, Recording, Speaker};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, Modifiers, TestAppContext, VisualTestContext};
use serde_json::json;

/// A microphone that hears a made-up tone when asked to.
#[derive(Clone, Default)]
struct Mic(Rc<RefCell<Option<Box<dyn FnMut(Vec<f32>, f32) + Send>>>>, Rc<RefCell<u32>>);

struct Open(Mic);
impl Recording for Open {}
impl Drop for Open {
    fn drop(&mut self) {
        (self.0).0.borrow_mut().take();
    }
}

impl Microphone for Mic {
    fn open(&self, heard: Box<dyn FnMut(Vec<f32>, f32) + Send>) -> Result<Box<dyn Recording>, String> {
        *self.1.borrow_mut() += 1;
        *self.0.borrow_mut() = Some(heard);
        Ok(Box::new(Open(self.clone())))
    }
}

/// Counts what it is given; "hears" nothing.
#[derive(Clone, Default)]
struct Out(Rc<RefCell<(Vec<usize>, u32)>>);
impl Speaker for Out {
    fn play(&mut self, sound: Vec<f32>, _: f32) -> Result<(), String> {
        self.0.borrow_mut().0.push(sound.len());
        Ok(())
    }
    fn ahead(&self) -> f32 {
        0.0
    }
    fn stop(&mut self) {
        self.0.borrow_mut().1 += 1;
    }
}

/// "Remember this choice", in a throwaway place of this test's own.
fn remembered() -> std::path::PathBuf {
    let name = std::thread::current().name().unwrap_or("test").replace("::", "-");
    std::env::temp_dir().join(format!("aurora-voice-{}-{name}", std::process::id()))
}

struct Box_<'a> {
    composer: Entity<Composer>,
    host: Arc<FakeHost>,
    mic: Mic,
    out: Out,
    cx: &'a mut VisualTestContext,
}

fn open(cx: &mut TestAppContext) -> Box_<'_> {
    cx.update(gpui_kit::init);
    cx.update(|cx| aurora_theme::init(cx, aurora_theme::Appearance::Dark));
    let host = Arc::new(FakeHost::new());
    host.answer(
        "get_app_settings",
        json!({ "speechEnabled": true, "speechMode": "live", "speechRuntimePath": "C:/made-up",
            "speechLive": { "phononModelPath": "C:/made-up/p.gguf" } }),
    )
    .answer(
        "client_prefs_get",
        json!({ "seeded": true, "values": { "aurora-agent-window-read-aloud":
            r#"{"state":{"enabled":true,"voiceFolder":"C:/made-up"},"version":0}"# } }),
    )
    .answer("lights_feature_get", json!(false))
    .answer("speech_stream_arm", json!("s1"))
    .answer("speech_stream_write", json!(null))
    .answer("speech_stream_stop", json!(null))
    .answer("read_aloud_speak", json!({ "pcm": "AEAAwA==" }));
    let (mic, out) = (Mic::default(), Out::default());
    let (engine, ear, mouth) = (host.clone() as Arc<dyn Host>, mic.clone(), out.clone());
    let memory = remembered();
    let _ = std::fs::remove_file(&memory);
    let (composer, cx) = cx.add_window_view(|window, cx| {
        let mut composer = Composer::new(window, cx);
        composer.join_voice(engine, Rc::new(ear), Box::new(mouth), Some(memory.clone()), window, cx);
        composer.set_chat(Some("a".into()), None, None, cx);
        composer.set_state(true, false, cx);
        composer.focus(window, cx);
        composer
    });
    cx.run_until_parked();
    Box_ { composer, host, mic, out, cx }
}

impl Box_<'_> {
    fn click(&mut self, id: &'static str) {
        self.cx.update(|window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        });
        self.cx.run_until_parked();
    }

    fn called(&self, command: &str) -> usize {
        self.host.calls().iter().filter(|c| c.command == command).count()
    }

    fn shown(&mut self, selector: &'static str) -> bool {
        self.cx.update(|window, cx| window.render_frame(cx));
        self.cx.debug_bounds(selector).is_some()
    }

    fn send(&mut self, name: &str, text: &str) {
        self.host.emit(name, json!({ "sessionId": "s1", "text": text }));
        self.cx.run_until_parked();
    }

    fn text(&mut self) -> String {
        self.cx.update(|_, cx| self.composer.read(cx).text(cx).to_string())
    }
}

#[gpui_kit::test]
fn nothing_starts_until_the_microphone_is_pressed_and_words_land_in_the_box(cx: &mut TestAppContext) {
    let mut b = open(cx);
    assert!(b.shown("mic"));
    // Opening the box started no program and no microphone.
    assert_eq!(b.called("speech_stream_arm") + b.called("speech_validate_config") + b.called("read_aloud_speak"), 0);
    assert_eq!(*b.mic.1.borrow(), 0);

    b.cx.simulate_input("Note:");
    b.click("mic");
    assert!(b.shown("mic-question"), "asked first");
    b.click("mic-allow");
    assert!(remembered().exists(), "remembered in the window's own file");
    assert_eq!(b.called("client_prefs_save"), 0, "nothing of the saved settings is written");
    assert_eq!(b.called("speech_stream_arm"), 1);
    assert_eq!(*b.mic.1.borrow(), 1);
    assert!(b.shown("voice-curtain"));

    (b.mic.0.borrow_mut().as_mut().expect("open"))(vec![0.1; 1_600], 0.5);
    b.cx.run_until_parked();
    b.send("speech_stream_ready", "");
    assert_eq!(b.called("speech_stream_write"), 1, "what was said before it was ready");
    b.send("speech_stream_revise", "settings for the");
    b.send("speech_stream_revise", "settings file and");
    b.send("speech_stream_commit", "settings file and run.");
    assert_eq!(b.text(), "Note: settings file and run.");

    b.click("mic");
    assert_eq!(b.called("speech_stream_stop"), 1);
    assert!(b.mic.0.borrow().is_none(), "the microphone is closed");
    assert!(b.shown("mic-busy"));
}

#[gpui_kit::test]
fn escape_answers_not_now_and_nothing_is_started(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.click("mic");
    b.cx.simulate_keystrokes("escape");
    b.cx.run_until_parked();
    assert!(!b.shown("mic-question"));
    assert_eq!(b.called("speech_stream_arm"), 0);
}

#[gpui_kit::test]
fn a_reply_is_read_and_the_stop_button_cuts_it_off(cx: &mut TestAppContext) {
    let mut b = open(cx);
    let composer = b.composer.clone();
    b.cx.update(|window, cx| {
        composer.update(cx, |c, cx| {
            c.hear(&ChatEvent::TurnStarted { chat_id: "a".into(), turn_id: "t".into(), started_at: 0 }, window, cx);
            let item = Item::Assistant { id: "w".into(), markdown: "A made-up sentence. ".into() };
            c.hear(&ChatEvent::ItemUpsert { chat_id: "a".into(), item }, window, cx);
        })
    });
    b.cx.run_until_parked();
    assert_eq!(b.called("read_aloud_speak"), 1);
    assert_eq!(b.out.0.borrow().0.len(), 1);
    // Another chat cuts it off.
    let composer = b.composer.clone();
    b.cx.update(|_, cx| composer.update(cx, |c, cx| c.set_chat(Some("b".into()), None, None, cx)));
    b.cx.run_until_parked();
    assert!(!b.shown("read-stop"));
}

#[gpui_kit::test]
fn the_microphone_button_closes_its_own_question_and_does_not_ask_again(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.click("mic");
    assert!(b.shown("mic-question"));
    b.click("mic");
    assert!(!b.shown("mic-question"), "the second press closes it");
    assert_eq!(b.called("speech_stream_arm"), 0);
    b.click("mic");
    assert!(b.shown("mic-question"), "and the third asks");
}

#[gpui_kit::test]
fn a_press_elsewhere_or_leaving_the_window_is_not_now(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.click("mic");
    assert!(b.shown("mic-question"));
    let below = gpui_kit::point(gpui_kit::px(3.), gpui_kit::px(900.));
    b.cx.simulate_click(below, Modifiers::default());
    b.cx.run_until_parked();
    assert!(!b.shown("mic-question"), "a press elsewhere closes it");
    b.cx.update(|window, _| window.activate_window());
    b.cx.run_until_parked();
    b.click("mic");
    assert!(b.shown("mic-question"));
    b.cx.deactivate_window();
    b.cx.run_until_parked();
    assert!(!b.shown("mic-question"), "leaving the window closes it");
}
