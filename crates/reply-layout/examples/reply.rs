//! Reply layouts in a window of their own, from made-up replies.
//!
//! `cargo run --example reply -- [--light] [--show report|layers|live|old|stream|data|charts]`
//! `--width N` sets the window's width, `--scroll N` shows the page N down.
//! `--away` opens off screen without taking the keyboard, for captures.

use std::rc::Rc;

use aurora_reply_layout::{view, Inline};
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::*;

const REPORT: &str = r#"root = Page("How a turn reaches the model", [stats, stack, gates, flow, grid, split, note])
stats = Stats([Stat("Route handlers", 94), Stat("Failed checks", 3, "of 40", "bad"), Stat("p95", "42 ms", "under 100 ms", "good", delta: "-42%"), Stat("Unverified", 2, "", "warn", badge: "Live")])
stack = Facts("Stack", ["Framework | Next.js 16 | App Router", "Auth | NextAuth v5 [warn] | JWT sessions, no adapter", "Data | Prisma 7 + `PostgreSQL`"])
gates = Diagram("Routing and gates", [Column("Surfaces", [Node("Storefront", "app/(client)"), Node("Admin", "app/admin"), Node("REST API", "app/api")]), Column("Gate", [Node("proxy.ts", "Reads the cookie", ["Prisma 7 -> queries"], tone: "warn")]), Column("Data", [Node("Prisma 7", "PostgreSQL")])])
flow = Flow("Request lifecycle", ["Enter | proxy.ts reads the cookie", "Gate | signin or 401 || Allow | role matches", "Render | the page queries the database"])
grid = Grid("Causal mask", ["Token | The | cat | sat", "The | yes | no | no | Sees only itself", "cat | yes | yes | no | Sees The", "sat | yes | yes | yes"], "Allowed | Blocked")
split = Split("Where it goes", ["Contributions | 130,000", "Interest | 170,851 [good]"], "$ 0")
note = Note("Docs lag the code", ["Doc | DOCS/01-ARCHITECTURE.md", "Reality | middleware.ts is now proxy.ts"], "Trust the [good: source] over the [bad: doc].")
"#;

const LIVE: &str = r#"root = Page("Savings", [controls, result, curve, tabs, more])
start = Slider("Initial", 10000, 0, 100000, 1000, "$")
years = Slider("Years", 20, 1, 40, 1, "year/years")
rate = Choice("Return", 7, ["Careful | 4", "Usual | 7", "Bold | 10"])
monthly = Number("Each month", 500, min: 0, max: 5000, step: 50, unit: "$")
tax = Toggle("After tax", false)
total = Calc("(start + monthly * 12 * years) * (1 + rate / 100) ^ (years / 2) * if(tax, 0.85, 1)")
controls = Controls("Your numbers", [start, years, rate, monthly, tax], cols: 2, presets: [Preset("Short", { years: 5 }), Preset("Long", { years: 35 })])
result = Stats([Stat("Final value", "{total : $ 0}"), Stat("Paid in", "{start + monthly * 12 * years : $ 0}")])
curve = Plot("Growth", ["Value | (start + monthly * 12 * x) * (1 + rate / 100) ^ (x / 2)", "Paid in | start + monthly * 12 * x | muted"], "Year | 0 | years", "$ 0")
tabs = Tabs([Tab("Summary", [Text("Time does most of the work.")]), Tab("Risks", [Callout("Returns are not fixed", "A bad decade changes this.", tone: "warn")])])
more = Section("How it is worked out", [Pairs(["Formula | paid in, grown at half the years"])], open: false)
"#;

/// Today's own example of an `aurora-report`.
const ROYALTIES: &str =
    include_str!("../../../engine/src/tools/canvas/report-example.json");

/// The kinds of chart the royalties do not use, and a block nothing knows.
const CHARTS: &str = r#"{"title":"Made-up shop, by month","data":[
{"month":"Jan","web":42,"shop":18},{"month":"Feb","web":55,"shop":22},{"month":"Mar","web":49,"shop":31},{"month":"Apr","web":70,"shop":27}],
"sections":[{"blocks":[
{"type":"chart","kind":"area","title":"Orders","x":"month","y":["web","shop"]},
{"type":"chart","kind":"donut","title":"Web orders by month","x":"month","y":["web"]},
{"type":"chart","kind":"heatmap","title":"Both","x":"month","y":["web","shop"]},
{"type":"chart","kind":"funnel","title":"Shop orders","x":"month","y":["shop"]},
{"type":"timeline","items":[{"title":"Opened the shop","when":"January","status":"done"},{"title":"Second till","when":"May","status":"todo"}]},
{"type":"gauge","label":"A block this window does not know","reading":42}]}]}"#;

const OLD: (&str, &str) = (
    "aurora-checklist",
    "Release\ndone | Build | Bundle saved\ndoing | Tests\nblocked | Sign | Missing certificate\ntodo | Publish\nwrong | row\n",
);

struct Reply {
    language: &'static str,
    source: String,
    streaming: bool,
    width: Pixels,
    scroll: ScrollHandle,
}

impl Render for Reply {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let inline: Inline = Rc::new(|text, _, _| text.to_string().into_any_element());
        let block = view(
            "reply",
            self.language,
            &self.source,
            self.streaming,
            self.width,
            &inline,
            window,
            cx,
        );
        let t = theme::get(cx);
        div()
            .id("page")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .bg(t.color.conversation)
            .text_color(t.color.text)
            .font_family(t.ui_font.clone())
            .child(
                div()
                    .flex()
                    .justify_center()
                    .py(t.space.s6)
                    .child(div().w(self.width).child(block)),
            )
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |name: &str| args.iter().any(|a| a == name);
    let value = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|at| args.get(at + 1))
            .cloned()
    };
    let settings = theme::Settings {
        mode: if has("--light") {
            theme::Mode::Light
        } else {
            theme::Mode::Dark
        },
        spacing: if has("--compact") {
            theme::Density::Compact
        } else {
            theme::Density::Normal
        },
        ..theme::Settings::default()
    };
    let away = has("--away");
    let quiet = away || std::env::var_os("AURORA_SHOT").is_some();
    let (language, source, streaming) = match value("--show").as_deref() {
        Some("live") => ("aurora-ui", LIVE.to_string(), false),
        Some("layers") => ("aurora-ui", include_str!("architecture.txt").to_string(), false),
        Some("old") => (OLD.0, OLD.1.to_string(), false),
        Some("data") => ("aurora-report", ROYALTIES.to_string(), false),
        Some("charts") => ("aurora-report", CHARTS.to_string(), false),
        Some("stream") => (
            "aurora-ui",
            REPORT[..REPORT.find("flow = ").unwrap_or(REPORT.len()) + 40].to_string(),
            true,
        ),
        _ => ("aurora-ui", REPORT.to_string(), false),
    };
    // The window's width; the block takes what the column would give it.
    let window_width: Pixels = value("--width")
        .and_then(|n| n.parse::<f32>().ok())
        .map(Pixels::from)
        .unwrap_or(theme::WINDOW_MIN_WIDTH * 1.4);
    let scroll: f32 = value("--scroll").and_then(|n| n.parse().ok()).unwrap_or(0.0);

    gpui_kit::application()
        .with_assets(ui::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            theme::apply(cx, &settings);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let room = theme::get(cx).space.s6 * 2.0;
            let width = theme::COLUMN_WIDTH.min(window_width - room);
            let window_size = size(window_width, theme::WINDOW_HEIGHT);
            let options = WindowOptions {
                // Opened without taking the keyboard from whoever is at this PC.
                focus: !quiet,
                window_bounds: Some(if away {
                    WindowBounds::Windowed(Bounds::new(
                        point(theme::WINDOW_WIDTH * -4.0, theme::WINDOW_HEIGHT * 0.0),
                        window_size,
                    ))
                } else {
                    WindowBounds::centered(None, window_size, cx)
                }),
                titlebar: Some(TitlebarOptions {
                    title: Some("Aurora reply layout".into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            let source = source.clone();
            let opened = gpui_kit::open_window(options, cx, move |_, cx| {
                cx.new(|cx| {
                    // Scrolled once the window has its final size (a capture
                    // resizes it just after opening).
                    cx.spawn(async move |this, cx| {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(1200)) // theme-exempt: example only
                            .await;
                        this.update(cx, |this: &mut Reply, cx| {
                            this.scroll
                                .set_offset(point(Pixels::ZERO, Pixels::from(-scroll)));
                            cx.notify();
                        })
                        .ok();
                    })
                    .detach();
                    Reply {
                        language,
                        source: source.clone(),
                        streaming,
                        width,
                        scroll: ScrollHandle::new(),
                    }
                })
            });
            cx.spawn(async move |_| {
                if let Err(error) = opened.await {
                    eprintln!("the reply example did not open: {error:#}");
                }
            })
            .detach();
            if !quiet {
                cx.activate(true);
            }
        });
}
