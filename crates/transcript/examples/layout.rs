//! A reply with a layout block, after a turn's work, made-up data.
//!
//! `cargo run --example layout -- [--stream] [--narrow] [--light] [--top]`
//! `--top` shows the start of the reply instead of its end.

use std::sync::Arc;

use aurora_chat_model::{ChatEvent, Item, ToolCall, ToolStatus, Transcript};
use aurora_theme as theme;
use aurora_transcript::TranscriptView;
use gpui_kit::*;

const REPLY: &str = r#"The turn goes through **three gates** before the model sees it.

```aurora-ui
root = Page("How a turn reaches the model", [stats, stack, gates, note])
stats = Stats([Stat("Route handlers", 94), Stat("Failed checks", 3, "of 40", "bad"), Stat("p95", "42 ms", "under 100 ms", "good", delta: "-42%")])
stack = Facts("Stack", ["Runtime | Rust | `agent_runtime`", "Auth | OAuth [warn] | tokens, see **notes**", "Data | SQLite + JSONL"])
gates = Diagram("Gates", [Column("Window", [Node("Composer", "composer")]), Column("Engine", [Node("turn_build", "prompt and tools", tone: "warn")]), Column("Provider", [Node("Adapter", "SSE")])])
note = Note("Docs lag the code", ["Doc | `DOCS/01.md`", "Reality | the engine builds the turn"], "Trust the [good: source] over the [bad: doc].")
```

After that the reply streams back over the same path.
"#;

fn work() -> Vec<Item> {
    let call = |id: &str, tool: &str, args: &str| Item::Tool {
        id: id.into(),
        name: tool.into(),
        summary: String::new(),
        status: ToolStatus::Done,
        call: Arc::new(ToolCall {
            tool: tool.into(),
            args: args.into(),
            args_complete: true,
            result: Some("ok".into()),
            ..ToolCall::default()
        }),
    };
    vec![
        Item::User {
            id: "u".into(),
            text: "Explain the architecture.".into(),
            started_at: Some(1),
            ended_at: None,
            pictures: Vec::new(),
        },
        call("a", "file_read", r#"{"path":"mod.rs"}"#),
        call("b", "grep", r#"{"pattern":"run_turn"}"#),
    ]
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |flag: &str| args.iter().any(|a| a == flag);
    let (stream, narrow, light, top) =
        (has("--stream"), has("--narrow"), has("--light"), has("--top"));
    gpui_kit::application().with_assets(aurora_ui::Assets).run(move |cx| {
        gpui_kit::init(cx);
        theme::init(cx, if light { theme::Appearance::Light } else { theme::Appearance::Dark });
        let quiet = std::env::var_os("AURORA_SHOT").is_some();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(
                None,
                size(theme::WINDOW_MIN_WIDTH, theme::WINDOW_MIN_HEIGHT + theme::WINDOW_MIN_HEIGHT / 2.0),
                cx,
            )),
            focus: !quiet,
            ..Default::default()
        };
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            let view = cx.new(|cx| TranscriptView::new(window, cx));
            view.update(cx, |view, cx| {
                // There is no message box here: the menu's rows are only shown.
                view.offer_selected(|selected, _, _| println!("{selected:?}"), cx);
                view.show(
                    Transcript { chat_id: "layout".into(), title: "Layout".into(), items: work() },
                    cx,
                );
                if stream {
                    let chat = || "layout".to_string();
                    view.apply(
                        &ChatEvent::TurnStarted { chat_id: chat(), turn_id: "t".into(), started_at: 1 },
                        cx,
                    );
                    // Cut in the middle of a line, as a reply arrives.
                    let cut = REPLY.find("gates = ").map_or(REPLY.len(), |at| at + 60);
                    view.apply(
                        &ChatEvent::ItemUpsert {
                            chat_id: chat(),
                            item: Item::Assistant { id: "r".into(), markdown: REPLY[..cut].into() },
                        },
                        cx,
                    );
                } else {
                    let mut items = work();
                    items.push(Item::Assistant { id: "r".into(), markdown: REPLY.into() });
                    view.show(
                        Transcript { chat_id: "layout".into(), title: "Layout".into(), items },
                        cx,
                    );
                }
                if top {
                    view.scroll_to_row(1, cx);
                }
            });
            cx.new(|_| Page { view, narrow })
        });
        cx.spawn(async move |_| {
            if let Err(error) = opened.await {
                eprintln!("the window did not open: {error:#}");
            }
        })
        .detach();
    });
}

struct Page {
    view: Entity<TranscriptView>,
    narrow: bool,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        let width = if self.narrow {
            theme::WINDOW_WIDTH * theme::DOCK_MIN_SHARE
        } else {
            theme::WINDOW_MIN_WIDTH
        };
        div()
            .size_full()
            .flex()
            .bg(t.color.rail)
            .child(div().w(width).h_full().flex().flex_col().child(self.view.clone()))
    }
}
