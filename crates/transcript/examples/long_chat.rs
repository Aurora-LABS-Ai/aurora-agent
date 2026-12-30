//! A made-up long chat with a table, code and a reply that writes itself.
//!
//! `cargo run --example long_chat -- [--light] [--row N] [--turns N] [--still]`
//! `[--small | --large]`. The buttons at the top change the theme settings live.
//!
//! `--row N` starts scrolled to row N, `--turns N` sets how many earlier turns
//! there are, `--still` leaves out the live reply.

use std::sync::Arc;
use std::time::Duration;

use aurora_chat_model::{ChatEvent, Item, ToolCall, ToolStatus, Transcript};
use aurora_theme as theme;
use aurora_transcript::TranscriptView;
use gpui_kit::component::button::Button;

/// One change to the settings, applied at once.
fn change(cx: &mut App, edit: impl FnOnce(&mut theme::Settings)) {
    let mut settings = theme::get(cx).settings.clone();
    edit(&mut settings);
    theme::apply(cx, &settings.limited());
}

/// Larger or smaller text everywhere, by whole points.
fn text_size(settings: &mut theme::Settings, by: f32) {
    settings.ui_size += by;
    settings.chat_size += by;
    settings.code_size += by;
}

fn button(
    id: &'static str,
    label: &'static str,
    edit: impl Fn(&mut theme::Settings) + 'static,
) -> Button {
    Button::new(id)
        .label(label)
        .on_click(move |_, _, cx| change(cx, &edit))
}
use gpui_kit::*;

const CHAT: &str = "example";

const PROSE: &str = "## How a turn runs

The window never talks to a model. It hands your words to the **engine**, which builds the \
request, runs the tools and sends back events. See the [plan](https://gpui-kit.com) and the \
`ChatEvent` type.

### What happens, in order

1. Your message is saved to `conversation.jsonl`.
2. The engine builds the prompt and the tool list.
3. The reply arrives in pieces and is drawn as it lands.

- Stop works at any point.
- A tool that fails says why, on its own row.

> One engine, two windows: the current one and this one.

#### A smaller heading

Plain paragraph after it, long enough to wrap onto a second line so the line height of a reply \
can be judged against today's window.";

const CODE: &str = "The loop, shortened:

```rust
/// Run one turn and report every step to the window.
pub async fn run_turn(&self, chat: &str, text: &str) -> anyhow::Result<TurnId> {
    let turn = self.begin(chat).await?;
    while let Some(event) = turn.next().await {
        self.events.send(event).await?; // the window draws it
    }
    Ok(turn.id)
}
```

Nothing in it knows which window is listening.";

const TABLE: &str = "Where each part lives:

| Part | Folder | Lines | State |
| --- | --- | ---: | --- |
| Theme | `crates/aurora-window/theme/` | 960 | ready |
| Transcript | `crates/aurora-window/transcript/` | 840 | ready |
| Engine link | `crates/aurora-window/engine/` | 610 | in work |
| Window shell | `crates/aurora-window/app/` | 720 | in work |

The numbers are made up for this example.";

/// A call whose one argument is the file or command the row names.
fn tool(id: &str, name: &str, summary: &str, status: ToolStatus) -> Item {
    let done = status != ToolStatus::Running;
    Item::Tool {
        id: id.into(),
        name: name.into(),
        summary: summary.into(),
        status,
        call: Arc::new(ToolCall {
            tool: name.into(),
            args: "{}".into(),
            args_complete: true,
            result: done.then(|| "ok".into()),
            ..ToolCall::default()
        }),
    }
}

fn earlier_turns(turns: usize) -> Vec<Item> {
    let mut items = Vec::new();
    for turn in 0..turns {
        items.push(Item::User {
            id: format!("u{turn}"),
            text: format!("Question {}: explain part {} of the engine.", turn + 1, turn + 1),
            started_at: None,
            ended_at: Some(1),
            pictures: Vec::new(),
        });
        items.push(Item::Thinking {
            id: format!("th{turn}"),
            text: "The reader wants the shape first, then the detail.".into(),
            started_at: None,
            duration_ms: None,
        });
        items.push(tool(
            &format!("g{turn}"),
            "grep",
            "run_turn in src-tauri/src",
            ToolStatus::Done,
        ));
        items.push(Item::Assistant {
            id: format!("a{turn}"),
            markdown: [PROSE, CODE, TABLE][turn % 3].into(),
        });
    }
    items
}

fn last_turn() -> Vec<Item> {
    vec![
        Item::User {
            id: "u-last".into(),
            text: "Show me how a turn runs, with the code and a table of the folders.".into(),
            started_at: None,
            ended_at: Some(1),
            pictures: Vec::new(),
        },
        Item::Thinking {
            id: "th-last".into(),
            text: "Read the loop, then answer in three parts.".into(),
            started_at: None,
            duration_ms: None,
        },
        tool("t1", "file_read", "conversation/mod.rs · 214 lines", ToolStatus::Done),
        tool("t2", "shell_execute", "cargo check --lib", ToolStatus::Failed),
        Item::Assistant {
            id: "a-prose".into(),
            markdown: PROSE.into(),
        },
        Item::Assistant {
            id: "a-code".into(),
            markdown: CODE.into(),
        },
        Item::Assistant {
            id: "a-table".into(),
            markdown: TABLE.into(),
        },
    ]
}

/// The events of one made-up reply, a piece every few milliseconds.
fn live_events() -> Vec<ChatEvent> {
    let chat = || CHAT.to_string();
    let upsert = |item| ChatEvent::ItemUpsert {
        chat_id: chat(),
        item,
    };
    let deltas = |id: &str, text: &str| -> Vec<ChatEvent> {
        text.chars()
            .collect::<Vec<_>>()
            .chunks(6)
            .map(|piece| ChatEvent::TextDelta {
                chat_id: chat(),
                item_id: id.to_string(),
                text: piece.iter().collect(),
            })
            .collect()
    };
    let mut events = vec![
        upsert(Item::User {
            id: "u-live".into(),
            text: "And once more, while I watch.".into(),
            started_at: None,
            ended_at: Some(1),
            pictures: Vec::new(),
        }),
        ChatEvent::TurnStarted {
            chat_id: chat(),
            turn_id: "1".into(),
            started_at: 1,
        },
        upsert(Item::Thinking {
            id: "th-live".into(),
            text: String::new(),
            started_at: None,
            duration_ms: None,
        }),
    ];
    events.extend(deltas(
        "th-live",
        "A short plan: say what runs, show the loop, list the folders.",
    ));
    events.push(upsert(tool("t-live", "file_read", "conversation/mod.rs", ToolStatus::Running)));
    events.push(upsert(tool("t-live", "file_read", "conversation/mod.rs · 214 lines", ToolStatus::Done)));
    events.push(upsert(Item::Assistant {
        id: "a-live".into(),
        markdown: String::new(),
    }));
    events.extend(deltas("a-live", &format!("{PROSE}\n\n{CODE}\n\n{TABLE}")));
    events.push(ChatEvent::TurnFinished {
        chat_id: chat(),
        turn_id: "1".into(),
    });
    events
}

struct Example {
    transcript: Entity<TranscriptView>,
    _feed: Task<()>,
}

impl Render for Example {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(t.color.conversation)
            .font_family(t.ui_font.clone())
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap(t.space.s1)
                    .p(t.space.s2)
                    .bg(t.color.rail)
                    .child(button("mode", "Dark / light", |s| {
                        s.mode = if s.mode == theme::Mode::Light {
                            theme::Mode::Dark
                        } else {
                            theme::Mode::Light
                        };
                    }))
                    .child(button("compact", "Compact", |s| {
                        s.spacing = theme::Density::Compact
                    }))
                    .child(button("normal", "Normal", |s| {
                        s.spacing = theme::Density::Normal
                    }))
                    .child(button("roomy", "Roomy", |s| s.spacing = theme::Density::Roomy))
                    .child(button("smaller", "Text -", |s| text_size(s, -1.0)))
                    .child(button("larger", "Text +", |s| text_size(s, 1.0)))
                    .child(button("square", "Corners -", |s| s.roundness -= 0.5))
                    .child(button("round", "Corners +", |s| s.roundness += 0.5))
                    .child(button("reset", "Reset", |s| *s = theme::Settings::default())),
            )
            .child(div().flex_1().min_h_0().child(self.transcript.clone()))
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|at| args.get(at + 1))
            .and_then(|v| v.parse::<usize>().ok())
    };
    let light = args.iter().any(|a| a == "--light");
    let still = args.iter().any(|a| a == "--still");
    let small = args.iter().any(|a| a == "--small");
    let large = args.iter().any(|a| a == "--large");
    let row = value("--row");
    let turns = value("--turns").unwrap_or(100);

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            let appearance = if light {
                theme::Appearance::Light
            } else {
                theme::Appearance::Dark
            };
            theme::init(cx, appearance);
            change(cx, |settings| {
                if small {
                    settings.spacing = theme::Density::Compact;
                    text_size(settings, -2.0);
                }
                if large {
                    settings.spacing = theme::Density::Roomy;
                    text_size(settings, 3.0);
                }
            });
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(None, size(theme::WINDOW_WIDTH, theme::WINDOW_HEIGHT), cx)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Aurora transcript example".into()),
                    ..Default::default()
                }),
                // A screenshot run must not take the keyboard from anyone.
                focus: std::env::var_os("AURORA_SHOT").is_none(),
                ..Default::default()
            };
            let opened = gpui_kit::open_window(options, cx, move |window, cx| {
                let transcript = cx.new(|cx| TranscriptView::new(window, cx));
                let mut items = earlier_turns(turns);
                items.extend(last_turn());
                transcript.update(cx, |view, cx| {
                    view.show(
                        Transcript {
                            chat_id: CHAT.into(),
                            title: "Example".into(),
                            items,
                        },
                        cx,
                    );
                    if let Some(row) = row {
                        view.scroll_to_row(row, cx);
                    }
                });
                let live = transcript.clone();
                cx.new(|cx: &mut Context<Example>| {
                    let feed = cx.spawn(async move |_, cx| {
                        if still {
                            return;
                        }
                        let pause = Duration::from_millis(20); // theme-exempt: fake network pace
                        if let Some(row) = row {
                            // Again once the window has drawn, as a reader would.
                            let second = Duration::from_secs(1); // theme-exempt: example timing
                            cx.background_executor().timer(second).await;
                            live.update(cx, |view, cx| view.scroll_to_row(row, cx));
                        }
                        for event in live_events() {
                            cx.background_executor().timer(pause).await;
                            live.update(cx, |view, cx| view.apply(&event, cx));
                        }
                    });
                    Example {
                        transcript,
                        _feed: feed,
                    }
                })
            });
            cx.spawn(async move |_| {
                if let Err(error) = opened.await {
                    eprintln!("the example window did not open: {error:#}");
                }
            })
            .detach();
            if std::env::var_os("AURORA_SHOT").is_none() {
                cx.activate(true);
            }
        });
}
