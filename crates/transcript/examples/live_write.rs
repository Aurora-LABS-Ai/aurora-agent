//! A file being written by a made-up model, its step opened.
//!
//! `cargo run --example live_write -- [--light] [--edit] [--lines N] [--times]`
//!
//! The path comes first and then nothing for a second, as with a slow start;
//! then the text, 24 letters every 16 ms. `--edit` writes two edits instead.
//! `--times` writes what the frames cost to lay out and paint into
//! `live-write-times.txt` in the temp folder, once the text is whole.

use std::sync::Arc;
use std::time::{Duration, Instant};

use aurora_chat_model::{ChatEvent, Item, ToolCall, ToolStatus, Transcript};
use aurora_theme as theme;
use aurora_transcript::TranscriptView;
use gpui_kit::*;
use serde_json::json;

const CHAT: &str = "live";

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as i64)
}

fn code(lines: usize) -> String {
    (0..lines)
        .map(|n| match n % 6 {
            0 => format!("def chord_{n}(root, scale):\n"),
            1 => "    \"\"\"Stack thirds on the root.\"\"\"\n".into(),
            2 => format!("    notes = [root + step for step in scale[:{}]]  # triad or more\n", 3 + n % 4),
            3 => "    if not notes:\n".into(),
            4 => "        raise ValueError(\"empty scale\")\n".into(),
            _ => "    return notes\n".into(),
        })
        .collect()
}

fn call(tool: &str, args: &str, whole: bool, result: Option<String>, from: i64) -> ChatEvent {
    ChatEvent::ItemUpsert {
        chat_id: CHAT.into(),
        item: Item::Tool {
            id: "w".into(),
            name: "Write".into(),
            summary: String::new(),
            status: if result.is_some() { ToolStatus::Done } else { ToolStatus::Running },
            call: Arc::new(ToolCall {
                tool: tool.into(),
                args: args.into(),
                args_complete: whole,
                ended_ms: result.is_some().then(now_ms),
                result: result.map(Into::into),
                started_ms: Some(from),
                ..ToolCall::default()
            }),
        },
    }
}

thread_local! {
    /// What each frame cost, in ms.
    static FRAMES: std::cell::RefCell<Vec<f64>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The frames in eight parts, first to last: whether a long file costs more.
fn told() -> String {
    FRAMES.with_borrow(|frames| {
        frames
            .chunks(frames.len().div_ceil(8).max(1))
            .map(|part| {
                let mut part = part.to_vec();
                part.sort_by(f64::total_cmp);
                let at = |share: f64| part[((part.len() - 1) as f64 * share) as usize];
                format!("{} frames: middle {:.2} ms, 95 of 100 under {:.2}, worst {:.2}\n", part.len(), at(0.5), at(0.95), at(1.0))
            })
            .collect()
    })
}

struct Live {
    transcript: Entity<TranscriptView>,
    times: bool,
    _typing: Task<()>,
}

impl Render for Live {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        div()
            .size_full()
            .bg(t.color.conversation)
            .font_family(t.ui_font.clone())
            .child(self.transcript.clone())
            // Painted last: the time since this render is layout and paint.
            .children(self.times.then(|| {
                let from = Instant::now();
                canvas(|_, _, _| {}, move |_, _, _, _| {
                    FRAMES.with_borrow_mut(|frames| frames.push(from.elapsed().as_secs_f64() * 1e3))
                })
                .absolute()
                .size_0()
            }))
    }
}

fn main() {
    let has = |flag: &str| std::env::args().any(|arg| arg == flag);
    let lines = std::env::args()
        .skip_while(|arg| arg != "--lines")
        .nth(1)
        .and_then(|n| n.parse().ok())
        .unwrap_or(40);
    let (light, edit, times) = (has("--light"), has("--edit"), has("--times"));
    let text = code(lines);
    let (tool, args, result) = if edit {
        let (old, new) = (code(8), code(14));
        let edits = json!({"path": "scripts/chords.py", "edits": [
            {"path": "scripts/chords.py", "old_string": "import math\nroot = 60\n", "new_string": "import math\nroot = 57\n"},
            {"path": "scripts/chords.py", "old_string": old, "new_string": new},
        ]});
        let whole = json!({"path": "scripts/chords.py", "oldContent": old, "newContent": new});
        ("file_edit", edits.to_string(), whole.to_string())
    } else {
        let whole = json!({"path": "scripts/chords.py", "oldContent": "", "newContent": text, "linesAdded": lines});
        ("file_write", json!({"path": "scripts/chords.py", "content": text}).to_string(), whole.to_string())
    };
    gpui_kit::application().with_assets(aurora_ui::Assets).run(move |cx| {
        gpui_kit::init(cx);
        theme::init(cx, if light { theme::Appearance::Light } else { theme::Appearance::Dark });
        let mut settings = theme::get(cx).settings.clone();
        // Its motion is what is looked at, also where Windows has it off.
        settings.reduce_motion = theme::ReduceMotion::Off;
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
            // The path is whole, the text has not begun.
            let begun = args.find("\"content\"").or_else(|| args.find("\"edits\"")).unwrap_or(0);
            let from = now_ms();
            transcript.update(cx, |view, cx| {
                let question = Item::User {
                    id: "u".into(),
                    text: "Write the chord maker.".into(),
                    started_at: Some(from),
                    ended_at: None,
                    pictures: Vec::new(),
                };
                view.show(Transcript { chat_id: CHAT.into(), title: "Live".into(), items: vec![question] }, cx);
                view.apply(&ChatEvent::TurnStarted { chat_id: CHAT.into(), turn_id: "1".into(), started_at: from }, cx);
                view.apply(&call(tool, &args[..begun], false, None, from), cx);
                view.toggle_step_by_id("w", cx);
            });
            let view = transcript.downgrade();
            let typing = cx.spawn(async move |cx| {
                let clock = cx.background_executor().clone();
                let wait = |ms| clock.timer(Duration::from_millis(ms)); // theme-exempt: the made-up model's pace
                wait(1_000).await;
                let letters: Vec<char> = args[begun..].chars().collect();
                for piece in letters.chunks(24) {
                    let event = ChatEvent::ArgsDelta { chat_id: CHAT.into(), item_id: "w".into(), text: piece.iter().collect() };
                    if view.update(cx, |view, cx| view.apply(&event, cx)).is_err() {
                        return;
                    }
                    wait(16).await;
                }
                view.update(cx, |view, cx| view.apply(&call(tool, &args, true, None, from), cx)).ok();
                if times {
                    let file = std::env::temp_dir().join("live-write-times.txt");
                    if let Err(error) = std::fs::write(&file, told()) {
                        eprintln!("the times were not written: {error}");
                    }
                }
                wait(300).await;
                view.update(cx, |view, cx| view.apply(&call(tool, &args, true, Some(result), from), cx)).ok();
            });
            cx.new(|cx| {
                // Drawn with every frame of the chat, or its cost is not seen.
                if times {
                    cx.observe(&transcript, |_, _, cx| cx.notify()).detach();
                }
                Live { transcript, times, _typing: typing }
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
