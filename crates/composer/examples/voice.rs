//! Every state of the microphone and read aloud in one window, against a
//! made-up engine, microphone and speaker: nothing is recorded or played.
//!
//! `cargo +1.100.0 run --example voice -- [--light] [--look <folder>]`

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use aurora_chat_model::{ChatEvent, Item};
use aurora_composer::Composer;
use aurora_host::FakeHost;
use aurora_theme as theme;
use aurora_voice::{Microphone, Recording, Speaker};
use gpui_kit::{
    div, point, size, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    Styled as _, TaskExt as _, TitlebarOptions, Window, WindowBounds, WindowOptions,
};
use serde_json::json;

struct Mic {
    refused: bool,
}
struct Hearing(#[allow(dead_code)] Box<dyn FnMut(Vec<f32>, f32) + Send>);
impl Recording for Hearing {}
impl Microphone for Mic {
    fn open(&self, mut heard: Box<dyn FnMut(Vec<f32>, f32) + Send>) -> Result<Box<dyn Recording>, String> {
        if self.refused {
            return Err("Microphone access was blocked. Click the mic again to retry.".into());
        }
        heard(vec![0.2; 1_600], 0.7);
        Ok(Box::new(Hearing(heard)))
    }
}

struct NoSound;
impl Speaker for NoSound {
    fn play(&mut self, _: Vec<f32>, _: f32) -> Result<(), String> {
        Ok(())
    }
    fn ahead(&self) -> f32 {
        4.0
    }
    fn stop(&mut self) {}
}

const STATES: [&str; 10] = [
    "idle",
    "question",
    "loading the model",
    "listening",
    "words, correcting",
    "stopping",
    "not set up",
    "microphone refused",
    "runtime missing",
    "reading aloud (reply running)",
];

fn scene(state: &'static str, window: &mut Window, cx: &mut gpui_kit::App) -> Entity<Composer> {
    let host = Arc::new(FakeHost::new());
    let engine = if state == "loading the model" { "r2t2" } else { "phonon" };
    let phonon = if state == "not set up" { "" } else { "y" };
    let prefs = json!({ "state": { "enabled": true, "voiceFolder": "x" } }).to_string();
    host.answer(
        "get_app_settings",
        json!({ "speechEnabled": true, "speechMode": "live", "speechRuntimePath": "x",
            "speechLive": { "engine": engine, "phononModelPath": phonon, "runtimePath": "x", "modelPath": "y" } }),
    )
    .answer("client_prefs_get", json!({ "values": { "aurora-agent-window-read-aloud": prefs } }))
    .answer("lights_feature_get", json!(false))
    .answer("speech_stream_stop", json!(null))
    .answer("speech_stream_write", json!(null))
    .answer("read_aloud_speak", json!({ "pcm": "AEA=" }));
    if state == "runtime missing" {
        host.fail("speech_stream_arm", "crispasr was not found at the configured path.");
    } else {
        host.answer("speech_stream_arm", json!("s1"));
    }
    // Allowed already (an empty throwaway file), except for the question.
    let memory = std::env::temp_dir().join(format!("aurora-voice-example-{}", state.len()));
    let memory = if state == "question" { None } else { std::fs::write(&memory, b"").ok().map(|()| memory) };
    cx.new(|cx| {
        let mut composer = Composer::new(window, cx);
        let running = state.starts_with("reading");
        composer.set_state(true, running, cx);
        let mic = Mic { refused: state == "microphone refused" };
        composer.join_voice(host.clone(), Rc::new(mic), Box::new(NoSound), memory, window, cx);
        composer.set_chat(Some("chat-1".into()), None, None, cx);
        cx.spawn_in(window, async move |this, cx| {
            let clock = cx.background_executor().clone();
            let wait = |ms| clock.timer(Duration::from_millis(ms)); // theme-exempt: the example's own pace
            wait(300).await;
            let _ = this.update_in(cx, |composer, window, cx| {
                if state.starts_with("reading") {
                    let item = Item::Assistant { id: "w".into(), markdown: "A made-up sentence. ".into() };
                    composer.hear(&ChatEvent::ItemUpsert { chat_id: "chat-1".into(), item }, window, cx);
                } else if state != "idle" {
                    composer.press_mic(window, cx);
                }
            });
            wait(500).await;
            let say = |name: &str, text: &str| host.emit(name, json!({ "sessionId": "s1", "text": text }));
            if matches!(state, "listening" | "words, correcting" | "stopping") {
                say("speech_stream_ready", "");
            }
            if matches!(state, "words, correcting" | "stopping") {
                say("speech_stream_commit", "Open the settings file.");
                say("speech_stream_revise", "Then run the test for the");
                wait(200).await;
                say("speech_stream_revise", "Then run the tests for this folder");
            }
            if state == "stopping" {
                wait(200).await;
                let _ = this.update_in(cx, |composer, window, cx| composer.press_mic(window, cx));
            }
        })
        .detach();
        composer
    })
}

struct Stage(Vec<(&'static str, Entity<Composer>)>);

impl Render for Stage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        let column = |half: usize| {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .justify_between()
                .gap(t.space.s3)
                .children(self.0.iter().skip(half * 5).take(5).map(|(name, composer)| {
                    div()
                        .flex()
                        .flex_col()
                        .justify_end()
                        .flex_1()
                        .gap(t.space.s1)
                        .child(div().text_size(t.roles.get(theme::Role::Quiet).size).text_color(t.color.accent).child(*name))
                        .child(composer.clone())
                }))
        };
        div()
            .flex()
            .size_full()
            .gap(t.space.s6)
            .p(t.space.s4)
            .bg(t.color.conversation)
            .text_color(t.color.text)
            .font_family(t.ui_font.clone())
            .child(column(0))
            .child(column(1))
    }
}

fn main() {
    let light = std::env::args().any(|a| a == "--light");
    let look = std::env::args().skip_while(|a| a != "--look").nth(1);
    // As the app does it; also lets the window be captured.
    std::env::set_var("GPUI_DISABLE_DIRECT_COMPOSITION", "true");
    gpui_kit::application().with_assets(aurora_ui::Assets).run(move |cx| {
        gpui_kit::init(cx);
        let appearance = if light { theme::Appearance::Light } else { theme::Appearance::Dark };
        theme::init(cx, appearance);
        // `--look <folder>`: the fonts and switches saved there (read only).
        if let Some(folder) = &look {
            theme::apply(cx, &theme::Settings::load(std::path::Path::new(folder)));
            theme::set_appearance(cx, appearance);
        }
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        // Off the screen, for the capture; it never takes the keyboard.
        let window = size(theme::COLUMN_WIDTH * 2.0, theme::WINDOW_HEIGHT * 1.25);
        let at = point(theme::WINDOW_WIDTH * -4.0, theme::WINDOW_HEIGHT * 0.0);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(gpui_kit::Bounds::new(at, window))),
            titlebar: Some(TitlebarOptions { title: Some("composer voices".into()), ..Default::default() }),
            focus: false,
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, move |window, cx| {
            let scenes = STATES.map(|state| (state, scene(state, window, cx))).to_vec();
            cx.new(|_| Stage(scenes))
        })
        .detach_and_log_err(cx);
    });
}
