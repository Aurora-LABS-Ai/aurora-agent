//! Tables in a reply, for looking at. Made-up data.
//!
//! `cargo run --example tables -- [--wide=1200] [--compact] [--light] [--case=paths]`
//! With `AURORA_SHOT` set it takes no focus.

use aurora_chat_model::{Item, Transcript};
use aurora_theme as theme;
use aurora_transcript::TranscriptView;
use gpui_kit::*;

const ORDINARY: &str = "**Two columns**\n\n\
| Gate | What it adds |\n|---|---|\n| Window | the words and pictures |\n| Engine | the prompt and the tool list, built once for every turn and kept while the chat is open |\n\n\
**Five columns, numbers on the right**\n\n\
| Area | Files | Lines | Tests | Share |\n|---|---:|---:|---:|---:|\n| `transcript` | 24 | 8,120 | 131 | 34% |\n| `composer` | 17 | 5,004 | 85 | 21% |\n| `panels` | 31 | 9,450 | 81 | 40% |\n\n\
A line after the tables.";

const PATHS: &str = "**File paths**\n\n\
| File | Line | What is wrong | Risk |\n|---|---:|---|---|\n\
| `src/apps/agent/components/conversation/work-log/WorkLog.tsx` | 214 | the card is read before it is laid out | high |\n\
| src-tauri/src/agent_runtime/conversation/compaction.rs | 1,061 | one file holds two jobs and should be split in two | low |\n\n\
**One long word**\n\n\
| Key | Value | Note |\n|---|---|---|\n\
| token | WORD | kept whole, the table scrolls |\n\n\
A line after the tables.";

fn wide() -> String {
    let line = |parts: Vec<String>| format!("| {} |\n", parts.join(" | "));
    let heads = [
        "Provider", "Model", "Context", "Output", "Input price", "Cached price", "Output price",
        "Requests", "Failures", "Retries", "Latency", "Tokens per second", "Vision", "Reasoning",
    ];
    let mut out = String::from("**Fourteen columns**\n\n");
    out += &line(heads.iter().map(|h| h.to_string()).collect());
    out += &line((0..heads.len()).map(|n| if n > 1 && n < 12 { "---:".into() } else { "---".into() }).collect());
    for row in ["Anthropic", "OpenAI", "DeepSeek"] {
        let mut cells = vec![row.to_string(), "a model name".to_string()];
        cells.extend(["262,000", "64,000", "$3.00", "$0.30", "$15.00", "1,204", "3", "11", "2.4s", "134", "yes", "xhigh"].map(String::from));
        out += &line(cells);
    }
    out + "\nA line after the table."
}

fn main() {
    let arg = |name: &str| {
        std::env::args().find_map(|a| a.strip_prefix(name).map(str::to_string))
    };
    let flag = |name: &str| std::env::args().any(|a| a == name);
    let width: f32 = arg("--wide=").and_then(|w| w.parse().ok()).unwrap_or(1200.0);
    let case = arg("--case=").unwrap_or_else(|| "ordinary".into());
    let (compact, light) = (flag("--compact"), flag("--light"));
    gpui_kit::application().with_assets(aurora_ui::Assets).run(move |cx| {
        gpui_kit::init(cx);
        theme::init(cx, if light { theme::Appearance::Light } else { theme::Appearance::Dark });
        if compact {
            let mut settings = theme::get(cx).settings.clone();
            settings.spacing = theme::Density::Compact;
            theme::apply(cx, &settings);
        }
        let markdown = match case.as_str() {
            "wide" => wide(),
            "paths" => PATHS.replace("WORD", &"abcdefghij".repeat(20)),
            _ => ORDINARY.to_string(),
        };
        let quiet = std::env::var_os("AURORA_SHOT").is_some();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(width), px(640.)), cx)), // theme-exempt: example window size
            focus: !quiet,
            ..Default::default()
        };
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            let view = cx.new(|cx| TranscriptView::new(window, cx));
            view.update(cx, |view, cx| {
                view.show(
                    Transcript {
                        chat_id: "tables".into(),
                        title: "Tables".into(),
                        items: vec![Item::Assistant { id: "r".into(), markdown }],
                    },
                    cx,
                );
            });
            view
        });
        cx.spawn(async move |_| {
            if let Err(error) = opened.await {
                eprintln!("the window did not open: {error:#}");
            }
        })
        .detach();
    });
}
