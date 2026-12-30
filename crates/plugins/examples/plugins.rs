//! The Plugins page on a made-up engine. No server is started and nothing real
//! is read or saved.
//!
//! `cargo run --example plugins -- [--light] [--show list|server|add|form|skills] [--many]`
//! `--width N` sets the window's width. `--away` opens off screen without
//! taking the keyboard, for captures.

use std::sync::Arc;

use aurora_host::{FakeHost, Host};
use aurora_plugins::PluginsPage;
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::*;
use serde_json::{json, Value};

fn server(name: &str, status: &str, args: Value, error: Value) -> Value {
    let tools = if status == "connected" {
        json!([
            { "name": "search_notes", "description": "Find a note by words in it." },
            { "name": "read_note", "description": "Read one note." },
            { "name": "add_note", "description": "Write a new note." },
        ])
    } else {
        json!([])
    };
    json!({
        "config": {
            "id": name, "name": name, "transport": "stdio", "command": "npx.cmd", "args": args,
            "env": { "API_KEY": "made-up-value-not-a-key" }, "headers": {}, "url": null,
            "enabled": true, "autoStart": name == "notes", "autoApprove": true,
            "scope": if name == "tracker" { "project" } else { "global" },
            "source": "C:\\made-up\\.aurora\\mcp.json",
        },
        "status": status, "tools": tools, "resources": [], "error": error,
    })
}

fn engine() -> Arc<dyn Host> {
    let host = FakeHost::new();
    let servers = json!([
        server(
            "notes",
            "connected",
            json!(["-y", "@made-up/notes-server", "--api-key=made-up-value"]),
            Value::Null
        ),
        server(
            "tracker",
            "error",
            json!(["-y", "@made-up/tracker"]),
            json!("The server stopped before it answered.\n\nThe server's last output:\nError: cannot find module '@made-up/tracker'\nnode exited with code 1")
        ),
        server("files", "disconnected", json!(["-y", "@made-up/files", "C:\\work"]), Value::Null),
    ]);
    // About as many as a person has, most of them off.
    let mut servers = servers;
    if std::env::args().any(|a| a == "--many") {
        let off = ["web-fetch", "Notes SQLite MCP Server", "speech", "browser", "browser_testing", "billing",
            "dns", "domains", "hosting", "reach", "vps", "http-toolkit", "test-runner"];
        for name in off {
            let mut one = server(name, "disconnected", json!(["-y", format!("@made-up/{name}")]), Value::Null);
            one["config"]["enabled"] = json!(false);
            servers.as_array_mut().expect("a list").push(one);
        }
    }
    for command in ["mcp_get_servers", "mcp_load_servers", "mcp_set_workspace"] {
        host.answer(command, servers.clone());
    }
    host.answer("mcp_get_config_path", json!("C:\\made-up\\.aurora\\mcp.json"));
    host.answer(
        "mcp_check_command",
        json!({ "found": true, "resolved": "C:\\Program Files\\nodejs\\npx.cmd" }),
    );
    host.answer(
        "get_app_settings",
        json!({ "skillsEnabled": true, "skillToggles": { "c:/work/piano-roll": {
            "workspace:c:/work/piano-roll/.aurora/skills/tidy/skill.md": true } } }),
    );
    host.answer("get_global_skills_path", json!("C:\\made-up\\skills"));
    host.answer(
        "read_file_content",
        json!("---\nname: Tidy\n---\n# Tidy\n\nSplit a file that does two things.\n\n## When\n\n- A file is longer than `400` lines\n- Two people would look for its parts in different places\n\n```sh\npnpm lint\n```\n"),
    );
    host.answer(
        "native_prompt_catalog",
        json!({ "rules": [], "skills": [
            { "storageKey": "workspace:c:/work/piano-roll/.aurora/skills/tidy/skill.md", "id": "tidy",
              "name": "Tidy", "description": "Keep files small and named for what they do.",
              "triggers": ["tidy up"], "source": "workspace" },
            { "storageKey": "global:c:/made-up/skills/write/skill.md", "id": "write-plainly",
              "name": "Write plainly", "description": "Plain words, short sentences.",
              "triggers": [], "source": "global" },
        ]}),
    );
    Arc::new(host)
}

/// Far more and far longer than real data (`overfull`), or nothing at all.
fn extreme(overfull: bool) -> Arc<dyn Host> {
    const LONG: &str = "a-very-long-name-that-nobody-would-type-but-somebody-will-have-anyway-2026";
    let host = FakeHost::new();
    let count = if overfull { 40 } else { 0 };
    let servers: Vec<Value> = (0..count)
        .map(|n| {
            let status = ["connected", "error", "disconnected"][n % 3];
            server(
                &format!("{n}-{LONG}"),
                status,
                json!(["-y", format!("@made-up/{}", LONG.repeat(4))]),
                json!(LONG.repeat(12)),
            )
        })
        .collect();
    for command in ["mcp_get_servers", "mcp_load_servers", "mcp_set_workspace"] {
        host.answer(command, json!(servers));
    }
    host.answer("mcp_get_config_path", json!(format!("C:\\{LONG}\\{LONG}\\.aurora\\mcp.json")));
    host.answer("mcp_check_command", json!({ "found": false, "resolved": null }));
    host.answer("get_app_settings", json!({ "skillsEnabled": true }));
    host.answer("get_global_skills_path", json!(format!("C:\\{LONG}\\{LONG}\\skills")));
    let skills: Vec<Value> = (0..count * 2)
        .map(|n| {
            let path = format!("c:/{LONG}/skills/{LONG}-{n}/SKILL.md");
            json!({ "storageKey": format!("global:{path}"), "id": format!("{LONG}-{n}"),
                    "name": format!("{LONG} {n}"), "description": LONG.repeat(6),
                    "triggers": [LONG, LONG], "source": "global", "path": path })
        })
        .collect();
    host.answer("native_prompt_catalog", json!({ "rules": [], "skills": skills }));
    host.answer("read_file_content", json!(format!("# {LONG}\n\n{}", LONG.repeat(200))));
    Arc::new(host)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |name: &str| args.iter().any(|a| a == name);
    let ends = (has("--overfull"), has("--empty"), has("--locked"));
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
        ..theme::Settings::default()
    };
    let away = has("--away");
    let quiet = away || std::env::var_os("AURORA_SHOT").is_some();
    let show = value("--show").unwrap_or_default();
    let width: Pixels = value("--width")
        .and_then(|n| n.parse::<f32>().ok())
        .map(Pixels::from)
        .unwrap_or(theme::WINDOW_MIN_WIDTH * 1.25);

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
            let window_size = size(width, theme::WINDOW_HEIGHT);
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
                    title: Some("Aurora plugins".into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            let show = show.clone();
            let (overfull, empty, locked) = ends;
            let opened = gpui_kit::open_window(options, cx, move |window, cx| {
                let host = if overfull || empty { extreme(overfull) } else { engine() };
                let view = cx.new(|cx| PluginsPage::new(host, window, cx));
                view.update(cx, |view, cx| {
                    view.set_workspace(Some("C:\\work\\piano-roll".into()), cx);
                    if locked {
                        view.set_look_only(Some("Close the other Aurora to change settings here.".into()), cx);
                    }
                    view.demonstrate(&show, window, cx);
                });
                view
            });
            cx.spawn(async move |_| {
                if let Err(error) = opened.await {
                    eprintln!("the plugins example did not open: {error:#}");
                }
            })
            .detach();
            if !quiet {
                cx.activate(true);
            }
        });
}
