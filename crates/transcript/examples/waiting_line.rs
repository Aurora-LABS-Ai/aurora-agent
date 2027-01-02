//! A message sent while a turn runs, and a box that opens and closes under the
//! chat, as the window does it. Nobody scrolls, so the pinned question may never
//! show.
//!
//! `cargo run --example waiting_line -- [--light] [--short]`
//!
//! 2 s: sent. 3 s: being changed. 4.5 s: sent again. 5.5 s: read, and the next
//! step begins. 6.5 to 8.5 s: the box under the chat opens and closes twice.
//! `--short` has few steps, so the line stands in the middle of the view.

use std::sync::Arc;
use std::time::Duration;

use aurora_chat_model::{ChatEvent, Item, ToolCall, ToolStatus, Transcript};
use aurora_theme as theme;
use aurora_transcript::{TranscriptView, Waiting};
use gpui_kit::*;

const CHAT: &str = "line";

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as i64)
}

fn upsert(item: Item) -> ChatEvent {
    ChatEvent::ItemUpsert { chat_id: CHAT.into(), item }
}

fn step(n: usize, from: i64, done: bool) -> ChatEvent {
    upsert(Item::Tool {
        id: format!("s{n}"),
        name: "Run".into(),
        summary: String::new(),
        status: if done { ToolStatus::Done } else { ToolStatus::Running },
        call: Arc::new(ToolCall {
            tool: "shell_execute".into(),
            args: r#"{"command":"echo ok","shell":"bash"}"#.into(),
            args_complete: true,
            result: done.then(|| r#"{"exitCode":0,"stdout":"ok"}"#.into()),
            started_ms: Some(from),
            ended_ms: done.then(|| from + 3_000),
            ..ToolCall::default()
        }),
    })
}

fn user(id: &str, text: &str) -> Item {
    Item::User { id: id.into(), text: text.into(), started_at: Some(now_ms()), ended_at: None, pictures: Vec::new() }
}

struct Stage {
    transcript: Entity<TranscriptView>,
    /// The box under the chat is open.
    open: bool,
    _play: Task<()>,
}

impl Render for Stage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        let tall = if self.open { theme::BLOCK_MAX_HEIGHT } else { t.control.lg.height * 2.0 };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(t.color.conversation)
            .font_family(t.ui_font.clone())
            .child(div().flex_1().min_h_0().child(self.transcript.clone()))
            .child(div().flex_none().h(tall).m(t.space.s3).rounded(t.radius.composer).bg(t.color.composer))
    }
}

fn main() {
    let has = |flag: &str| std::env::args().any(|arg| arg == flag);
    let light = has("--light");
    let steps = if has("--short") { 6 } else { 24 };
    gpui_kit::application().with_assets(aurora_ui::Assets).run(move |cx| {
        gpui_kit::init(cx);
        theme::init(cx, if light { theme::Appearance::Light } else { theme::Appearance::Dark });
        let mut settings = theme::get(cx).settings.clone();
        // Its motion is what is looked at, also where Windows has it off.
        settings.reduce_motion = theme::ReduceMotion::Off;
        settings.outlines = true;
        theme::apply(cx, &settings);
        let options = WindowOptions {
            focus: false,
            window_bounds: Some(WindowBounds::centered(
                None,
                size(theme::WINDOW_MIN_WIDTH, theme::WINDOW_MIN_HEIGHT * 1.4),
                cx,
            )),
            ..Default::default()
        };
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            let transcript = cx.new(|cx| TranscriptView::new(window, cx));
            transcript.update(cx, |view, cx| {
                let items = vec![user("u", "check the project, then find a way to get the vocal out of the song")];
                view.show(Transcript { chat_id: CHAT.into(), title: "Line".into(), items }, cx);
                view.apply(&ChatEvent::TurnStarted { chat_id: CHAT.into(), turn_id: "1".into(), started_at: now_ms() }, cx);
                for n in 0..steps {
                    view.apply(&step(n, now_ms() - 20_000, n + 3 < steps), cx);
                }
            });
            let view = transcript.downgrade();
            cx.new(|cx| {
                let play = cx.spawn(async move |this: WeakEntity<Stage>, cx| {
                    let clock = cx.background_executor().clone();
                    let wait = |ms| clock.timer(Duration::from_millis(ms)); // theme-exempt: the made-up turn's pace
                    let says = |text: &str, held| {
                        Some(Waiting { text: text.into(), pictures: Vec::new(), chips: Vec::new(), held })
                    };
                    wait(2_000).await;
                    view.update(cx, |view, cx| view.set_waiting(CHAT, says("perfect, and show me the slowest one", false), cx)).ok();
                    wait(1_000).await;
                    view.update(cx, |view, cx| view.set_waiting(CHAT, says("perfect, and show me the slowest one", true), cx)).ok();
                    wait(1_500).await;
                    view.update(cx, |view, cx| view.set_waiting(CHAT, says("perfect, and show me the two slowest", false), cx)).ok();
                    wait(1_000).await;
                    view.update(cx, |view, cx| {
                        for n in steps - 3..steps {
                            view.apply(&step(n, now_ms() - 25_000, true), cx);
                        }
                        view.set_waiting(CHAT, None, cx);
                    })
                    .ok();
                    wait(60).await;
                    view.update(cx, |view, cx| view.apply(&upsert(user("said", "perfect, and show me the two slowest")), cx)).ok();
                    wait(400).await;
                    view.update(cx, |view, cx| view.apply(&step(steps, now_ms(), false), cx)).ok();
                    for open in [true, false, true, false] {
                        wait(500).await;
                        this.update(cx, |this, cx| {
                            this.open = open;
                            cx.notify();
                        })
                        .ok();
                    }
                });
                Stage { transcript, open: false, _play: play }
            })
        });
        cx.spawn(async move |_| {
            if let Err(error) = opened.await {
                eprintln!("the window did not open: {error:#}");
            }
        })
        .detach();
    });
}
