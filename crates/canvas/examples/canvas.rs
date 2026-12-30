//! The Canvas on made-up documents. Nothing real is read.
//!
//! `cargo run --example canvas -- [--light] [--show list|report|markdown|svg|page|reply]`
//! `--width N` sets the window's width. `--away` opens off screen without
//! taking the keyboard, for captures.

use std::sync::Arc;

use aurora_canvas::{Document, InlineDocument};
use aurora_host::{FakeHost, Host};
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::{json, Value};

const CHAT: &str = "made-up-chat";

const REPORT: &str = "# Cycling in three cities\n\nTrips rose in all three after the lanes were joined up[^a].\n\n## What changed\n\n- One continuous route across each centre\n- Signals timed for bicycles\n- Winter clearing before the roads\n\n## What the counts say\n\n```aurora-report\n{\"title\":\"Daily trips\",\"data\":[{\"city\":\"Northport\",\"trips\":6900},{\"city\":\"Elm Vale\",\"trips\":3000}],\"sections\":[{\"blocks\":[{\"type\":\"chart\",\"kind\":\"bar\",\"x\":\"city\",\"y\":[\"trips\"]}]}]}\n```\n\nThe smallest rise was where the route still breaks at the station[^b].\n\n### Caveat\n\nTwo of the counters were moved in the second year.\n\n[^a]: City counters, annual summary — https://example.test/counters\n[^b]: [Station area study](https://example.test/station)";

const DRAWING: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="360" height="200" viewBox="0 0 360 200"><rect width="360" height="200" rx="12" fill="#1f2933"/><circle cx="90" cy="100" r="46" fill="#2f90eb"/><rect x="170" y="62" width="140" height="28" rx="6" fill="#e5e7eb"/><rect x="170" y="108" width="96" height="28" rx="6" fill="#9ca3af"/></svg>"##; // theme-exempt: a made-up graphic's own colours

fn made(id: &str, title: &str, kind: &str, versions: &[&str]) -> Value {
    let versions: Vec<Value> = versions
        .iter()
        .enumerate()
        .map(|(at, content)| json!({ "tag": format!("v{}", at + 1), "content": content, "createdAt": "" }))
        .collect();
    json!({ "id": id, "title": title, "kind": kind, "versions": versions })
}

fn engine() -> Arc<dyn Host> {
    let host = FakeHost::new();
    host.answer(
        "thread_artifact_list",
        json!({ "threadId": CHAT, "artifacts": [
            made("report", "Cycling in three cities", "report", &["draft", REPORT]),
            made("notes", "Release notes", "markdown",
                &["## Version 2\n\nThe **side panel** remembers its width.\n\n```rust\nfn width() -> f32 { 0.4 }\n```\n\n> Restart once after updating."]),
            made("mark", "Toolbar mark", "svg", &[DRAWING]),
            made("page", "Pricing page", "html", &["<!doctype html>\n<h1>Plans</h1>"]),
            made("calc", "Savings calculator", "react",
                &["export default function App() {\n  return <p>Hi</p>;\n}"]),
        ]}),
    );
    host.answer(
        "plan_get_active",
        json!({
            "id": "p1", "title": "Release the new side panel",
            "path": "C:\\made-up\\.aurora\\plans\\release.aurora.md",
            "overview": "Three steps, then the release notes.",
            "steps": [
                { "id": "a", "title": "Keep the width between starts", "status": "done", "note": "Saved with the layout." },
                { "id": "b", "title": "Test on a narrow window", "status": "in_progress", "runId": "an-older-chat" },
                { "id": "c", "title": "Write the release notes", "status": "pending" },
            ],
            "sections": [{ "stepId": "b", "content": "Open the window at **820** wide and drag the edge." }],
        }),
    );
    // Documents an engine run wrote out (`engine/tests/documents.rs`) instead.
    if let Some(file) = std::env::var_os("CANVAS_BUNDLE") {
        let text = std::fs::read_to_string(&file).expect("the bundle file");
        let mut bundle: Value = serde_json::from_str(&text).expect("a bundle");
        bundle["threadId"] = json!(CHAT);
        host.answer("thread_artifact_list", bundle);
    }
    Arc::new(host)
}

/// The side panel's place: its fill and text colour around one view.
struct Frame(AnyView);

impl Render for Frame {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        let color = t.color;
        div()
            .size_full()
            // A reply sits in its own column with room around it.
            .when_some(
                std::env::args()
                    .any(|a| a == "reply")
                    .then_some(t.space.s4),
                |d, pad| d.p(pad),
            )
            .bg(color.conversation)
            .text_color(color.text)
            .child(self.0.clone())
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
    let show = value("--show").unwrap_or_else(|| "list".into());
    let width: Pixels = value("--width")
        .and_then(|n| n.parse::<f32>().ok())
        .map(Pixels::from)
        .unwrap_or(theme::WINDOW_MIN_WIDTH * 0.75);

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
            aurora_canvas::set_chat(Some(CHAT.into()), cx);
            if show == "plan" {
                aurora_canvas::set_project(Some("C:\\made-up".into()), cx);
            }
            let window_size = size(width, theme::WINDOW_HEIGHT);
            let options = WindowOptions {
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
                    title: Some("Aurora canvas".into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            let show = show.clone();
            let opened = gpui_kit::open_window(options, cx, move |window, cx| {
                let host = engine();
                let view: AnyView = match show.as_str() {
                    "list" | "plan" => aurora_canvas::page(host, window, cx),
                    "reply" => {
                        // What the window does when it opens tabs.
                        aurora_canvas::on_open(|_, _, _| {}, cx);
                        cx.new(|cx| {
                            InlineDocument::new(
                                host,
                                CHAT.into(),
                                "calc".into(),
                                "v1".into(),
                                "Savings calculator".into(),
                                cx,
                            )
                        })
                        .into()
                    }
                    id => {
                        let id = if id == "markdown" { "notes" } else { id };
                        let id = if id == "svg" { "mark" } else { id };
                        cx.new(|cx| Document::new(host, CHAT.into(), id.into(), window, cx))
                            .into()
                    }
                };
                cx.new(|_| Frame(view))
            });
            cx.spawn(async move |_| {
                if let Err(error) = opened.await {
                    eprintln!("the canvas example did not open: {error:#}");
                }
            })
            .detach();
            if !quiet {
                cx.activate(true);
            }
        });
}
