//! A long, fast turn to try the work card by hand: click, scroll and open
//! things while it runs.
//!
//! `cargo run --example work_card_lab -- [--steps N] [--end] [--open] [--log]
//! [--times] [--fold]`
//!
//! For a still picture: `--steps N` plays N steps at once, `--end` finishes the
//! turn, `--open` opens the card. `--log` prints where each row is drawn.
//! `--times` prints what each frame cost to lay out and paint, and `--fold`
//! opens and closes the newest card over and over to measure that.

use std::sync::Arc;
use std::time::Duration;

use aurora_chat_model::{ChatEvent, Item, ToolCall, ToolStatus, Transcript};
use aurora_theme as theme;
use aurora_transcript::TranscriptView;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::*;

const CHAT: &str = "lab";

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as i64)
}

fn upsert(item: Item) -> ChatEvent {
    ChatEvent::ItemUpsert {
        chat_id: CHAT.into(),
        item,
    }
}

fn tool(id: &str, name: &str, args: &str, result: Option<&str>, failed: bool) -> Item {
    Item::Tool {
        id: id.into(),
        name: name.into(),
        summary: String::new(),
        status: if result.is_none() {
            ToolStatus::Running
        } else if failed {
            ToolStatus::Failed
        } else {
            ToolStatus::Done
        },
        call: Arc::new(ToolCall {
            tool: name.into(),
            args: args.into(),
            args_complete: true,
            result: result.map(Into::into),
            started_ms: Some(now_ms()),
            ended_ms: result.map(|_| now_ms() + 300),
            ..ToolCall::default()
        }),
    }
}

fn long_output(lines: usize) -> String {
    (1..=lines)
        .map(|n| format!("{n:>4}  running 1 test ... ok   src/agent_runtime/conversation/mod.rs"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The events of step `n` of the turn.
fn step(n: usize, long: bool) -> Vec<ChatEvent> {
    let id = |kind: &str| format!("{kind}{n}");
    let call = |name: &str, args: String, result: String, failed: bool| {
        vec![
            upsert(tool(&id("c"), name, &args, None, false)),
            upsert(tool(&id("c"), name, &args, Some(&result), failed)),
        ]
    };
    match n % 7 {
        0 => vec![
            upsert(Item::Thinking {
                id: id("th"),
                text: "The loop owns the turn, so the change belongs there. Read it first, then \
                       the tests that pin its order."
                    .into(),
                started_at: Some(now_ms()),
                duration_ms: Some(2_400),
            }),
        ],
        1 => call(
            "file_read",
            format!("{{\"path\": \"src/agent_runtime/conversation/part_{n}.rs\"}}"),
            long_output(if long { 400 } else { 30 }),
            false,
        ),
        2 => call(
            "grep",
            "{\"pattern\": \"run_turn\"}".into(),
            "conversation/mod.rs:412: pub async fn run_turn(\nhost/engine_turn.rs:88: .run_turn("
                .into(),
            false,
        ),
        3 => vec![upsert(Item::Assistant {
            id: id("say"),
            markdown: "Checking the tests that pin the order before I change anything.".into(),
        })],
        4 => call(
            "shell_execute",
            "{\"command\": \"cargo test --lib conversation -- --nocapture\"}".into(),
            long_output(if long { 600 } else { 12 }),
            n % 35 == 4,
        ),
        5 => call(
            "file_edit",
            format!("{{\"path\": \"src/agent_runtime/conversation/part_{n}.rs\"}}"),
            "Edited 1 place: +12 -4".into(),
            false,
        ),
        _ => call(
            "file_read",
            "{\"path\": \"src/agent_runtime/host/startup.rs\"}".into(),
            long_output(20),
            false,
        ),
    }
}

/// The turn: 60 and more steps, a question half way, a long report near the end.
fn turn(steps: usize, long: bool) -> Vec<ChatEvent> {
    let mut events = Vec::new();
    for n in 0..steps {
        if n == 40 {
            events.push(upsert(Item::Assistant {
                id: "ask-text".into(),
                markdown: "Two ways to do this. Which one do you want?".into(),
            }));
            events.push(upsert(tool(
                "q",
                "ask_question",
                "{\"title\": \"Which way\"}",
                Some("The first"),
                false,
            )));
        }
        if n == 55 {
            events.push(upsert(Item::Assistant {
                id: "report".into(),
                markdown: format!("## Where it stands\n\n{}", "The order is pinned by three tests and each of them passes. ".repeat(14)),
            }));
        }
        events.extend(step(n, long));
    }
    events
}

fn opening() -> Transcript {
    Transcript {
        chat_id: CHAT.into(),
        title: "Work card lab".into(),
        items: vec![Item::User {
            id: "u0".into(),
            text: "Make the turn keep its order when a tool is slow.\n\n  - keep the tests\n  - no new setting"
                .into(),
            started_at: Some(now_ms()),
            ended_at: None,
            pictures: Vec::new(),
        }],
    }
}

fn finish() -> Vec<ChatEvent> {
    vec![
        upsert(Item::Assistant {
            id: "answer".into(),
            markdown: "Done. The order is kept, and the three tests pass.".into(),
        }),
        ChatEvent::TurnFinished {
            chat_id: CHAT.into(),
            turn_id: "1".into(),
        },
    ]
}

struct Lab {
    transcript: Entity<TranscriptView>,
    next: usize,
    paused: bool,
    fast: bool,
    long: bool,
    feed: Option<Task<()>>,
    /// Print each frame's cost.
    times: bool,
}

impl Lab {
    fn send(&mut self, events: Vec<ChatEvent>, cx: &mut Context<Self>) {
        self.transcript.update(cx, |view, cx| {
            for event in &events {
                view.apply(event, cx);
            }
        });
    }

    fn start(&mut self, steps: usize, cx: &mut Context<Self>) {
        self.next = 0;
        self.transcript
            .update(cx, |view, cx| view.show(opening(), cx));
        self.send(
            vec![ChatEvent::TurnStarted {
                chat_id: CHAT.into(),
                turn_id: "1".into(),
                started_at: now_ms(),
            }],
            cx,
        );
        for _ in 0..steps {
            self.advance(cx);
        }
    }

    fn advance(&mut self, cx: &mut Context<Self>) {
        let events = turn(self.next + 1, self.long);
        let before = turn(self.next, self.long).len();
        self.next += 1;
        self.send(events[before..].to_vec(), cx);
    }

    fn play(&mut self, cx: &mut Context<Self>) {
        self.feed = Some(cx.spawn(async move |lab, cx| loop {
            let Ok((paused, fast)) = lab.update(cx, |lab, _| (lab.paused, lab.fast)) else {
                return;
            };
            let millis = if fast { 120 } else { 700 };
            let pace = Duration::from_millis(millis); // theme-exempt: the made-up model's pace
            cx.background_executor().timer(pace).await;
            if !paused {
                let alive = lab.update(cx, |lab, cx| {
                    if lab.next < 90 {
                        lab.advance(cx);
                    }
                });
                if alive.is_err() {
                    return;
                }
            }
        }));
    }
}

impl Render for Lab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        let (color, space) = (t.color, t.space);
        let button = |id: &'static str, label: &'static str, on: bool| {
            let button = Button::new(id).label(label);
            if on {
                button.primary()
            } else {
                button
            }
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(color.conversation)
            .font_family(t.ui_font.clone())
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(space.s1)
                    .p(space.s2)
                    .bg(color.rail)
                    .child(button("again", "Start again", false).on_click(cx.listener(
                        |lab, _, _, cx| {
                            lab.start(0, cx);
                            lab.play(cx);
                        },
                    )))
                    .child(button("pause", "Pause", self.paused).on_click(cx.listener(
                        |lab, _, _, cx| {
                            lab.paused = !lab.paused;
                            cx.notify();
                        },
                    )))
                    .child(button("fast", "Fast", self.fast).on_click(cx.listener(
                        |lab, _, _, cx| {
                            lab.fast = !lab.fast;
                            cx.notify();
                        },
                    )))
                    .child(button("long", "Long results", self.long).on_click(cx.listener(
                        |lab, _, _, cx| {
                            lab.long = !lab.long;
                            cx.notify();
                        },
                    )))
                    .child(button("end", "End turn", false).on_click(cx.listener(
                        |lab, _, _, cx| {
                            lab.feed = None;
                            lab.send(finish(), cx);
                        },
                    )))
                    .child(button("smaller", "Text -", false).on_click(|_, _, cx| scale(cx, -1.0)))
                    .child(button("larger", "Text +", false).on_click(|_, _, cx| scale(cx, 1.0))),
            )
            .child(div().flex_1().min_h_0().child(self.transcript.clone()))
            // Painted last: the time since this render is layout and paint.
            .children(self.times.then(|| {
                static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
                let started = *START.get_or_init(std::time::Instant::now);
                let from = std::time::Instant::now();
                canvas(
                    |_, _, _| {},
                    move |_, _, _, _| {
                        let since = started.elapsed().as_secs_f64() * 1e3;
                        println!("frame {:.2} ms at {since:.1}", from.elapsed().as_secs_f64() * 1e3)
                    },
                )
                .absolute()
                .size_0()
            }))
    }
}

fn scale(cx: &mut App, by: f32) {
    let mut settings = theme::get(cx).settings.clone();
    settings.ui_size += by;
    settings.chat_size += by;
    settings.code_size += by;
    theme::apply(cx, &settings.limited());
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |name: &str| args.iter().any(|a| a == name);
    let steps = args
        .iter()
        .position(|a| a == "--steps")
        .and_then(|at| args.get(at + 1))
        .and_then(|v| v.parse::<usize>().ok());
    let (end, open, log) = (flag("--end"), flag("--open"), flag("--log"));
    let (flag_times, fold) = (flag("--times"), flag("--fold"));

    gpui_kit::application()
        .with_assets(aurora_ui::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            theme::init(cx, theme::Appearance::Dark);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(
                    None,
                    size(theme::WINDOW_MIN_WIDTH, theme::WINDOW_HEIGHT),
                    cx,
                )),
                titlebar: Some(TitlebarOptions {
                    title: Some("Aurora work card lab".into()),
                    ..Default::default()
                }),
                // A screenshot run must not take the keyboard from anyone.
                focus: std::env::var_os("AURORA_SHOT").is_none(),
                ..Default::default()
            };
            // Measuring from a window that is not in front: GPUI would halve
            // its frame rate, and the figures would be the throttle's.
            let options = WindowOptions {
                inactive_frame_interval: if flag_times {
                    None
                } else {
                    options.inactive_frame_interval
                },
                ..options
            };
            let opened = gpui_kit::open_window(options, cx, move |window, cx| {
                let transcript = cx.new(|cx| TranscriptView::new(window, cx));
                cx.new(|cx: &mut Context<Lab>| {
                    let mut lab = Lab {
                        transcript: transcript.clone(),
                        next: 0,
                        paused: false,
                        fast: true,
                        long: false,
                        feed: None,
                        times: flag_times,
                    };
                    if log {
                        cx.observe(&transcript, |_, view, cx| {
                            println!("{:?}", view.read(cx).row_tops());
                        })
                        .detach();
                    }
                    match steps {
                        Some(steps) => {
                            lab.start(steps, cx);
                            if end {
                                lab.send(finish(), cx);
                            }
                            if open {
                                transcript.update(cx, |view, cx| view.toggle_newest_card(cx));
                            }
                            if fold {
                                let card = transcript.clone();
                                cx.spawn(async move |_, cx| loop {
                                    let pause = Duration::from_millis(600); // theme-exempt: between folds
                                    cx.background_executor().timer(pause).await;
                                    card.update(cx, |view, cx| view.toggle_newest_card(cx));
                                })
                                .detach();
                            }
                        }
                        None => {
                            lab.start(0, cx);
                            lab.play(cx);
                        }
                    }
                    lab
                })
            });
            cx.spawn(async move |_| {
                if let Err(error) = opened.await {
                    eprintln!("the lab did not open: {error:#}");
                }
            })
            .detach();
            if std::env::var_os("AURORA_SHOT").is_none() {
                cx.activate(true);
            }
        });
}
