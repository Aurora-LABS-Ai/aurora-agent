//! One panel state in a window, for pictures. Made-up data only.
//!
//! `states --show <state> [--light] [--narrow]`; opens without taking the
//! keyboard. States: new, new-empty, terminal, terminal-error, terminal-exit,
//! terminal-none, agents, agents-empty, agents-error, chips-tasks, chips-runs,
//! memory, memory-empty, memory-error, agents-graph, agents-timeline,
//! agents-messages, agents-tab, chips-agents, session, session-error,
//! project, rail.
#[path = "support/agents.rs"]
mod children;
#[path = "support/memory.rs"]
mod facts;
#[path = "support/details.rs"]
mod figures;
mod support;

use aurora_host::FakeHost;
use aurora_panels::chips::{BackgroundRuns, Checklist, SubAgents, SubagentRail};
use aurora_panels::memory;
use aurora_panels::{Dock, Kind, Registry, Surface, Tab};
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::*;
use serde_json::json;
use std::sync::Arc;

fn scripts(host: &FakeHost) {
    host.answer(
        "project_run_scripts",
        json!([
            {"name": "dev", "command": "pnpm run dev", "source": "package.json"},
            {"name": "test", "command": "pnpm run test", "source": "package.json"},
            {"name": "check", "command": "cargo check --lib", "source": "Cargo.toml"}
        ]),
    );
}

fn host(state: &str) -> Arc<FakeHost> {
    let host = support::host();
    scripts(&host);
    facts::register(&host, state);
    figures::register(&host, state);
    // `AGENTS=40` draws the agents views with that many.
    let agents = std::env::var("AGENTS").ok().and_then(|n| n.parse().ok()).unwrap_or(6);
    children::register(&host, if state == "agents-empty" { 0 } else { agents });
    match state {
        "terminal-error" => {
            host.fail("terminal_pty_open_events", "No pwsh shell is set up. Open Settings → Tools → Shells to scan for one, or add it by path.");
        }
        "new-empty" => {
            host.answer("project_run_scripts", json!([]));
        }
        "review" | "review-open" => {
            let edit = |path: &str, old: &str, new: &str| {
                json!({"id": path, "name": "file_edit", "arguments": "{}",
                "result": json!({"path": path, "oldContent": old, "newContent": new}).to_string()})
            };
            host.answer("thread_load", json!({"messages": [{"role": "user", "content": "go"}, {"role": "assistant", "tool_calls": [
                edit("src/release/notes.rs", "pub fn title() -> &str {\n    \"Draft\"\n}\n", "pub fn title() -> &str {\n    \"Release notes\"\n}\n\npub fn date() -> &str {\n    \"today\"\n}\n"),
                edit("website/index.html", "<h1>Old</h1>\n", "<h1>New</h1>\n")]}]}));
        }
        "review-long" => {
            let calls: Vec<_> = (0..30)
                .map(|n| {
                    let path = format!("src/a/very/deep/folder/chain/that/goes/on/release_notes_generator_with_a_very_long_name_{n}.rs");
                    json!({"id": path, "name": "file_edit", "arguments": "{}",
                        "result": json!({"path": path, "oldContent": "one\ntwo\n", "newContent": "one\nthree\nfour\n"}).to_string()})
                })
                .collect();
            host.answer("thread_load", json!({"messages": [{"role": "user", "content": "go"}, {"role": "assistant", "tool_calls": calls}]}));
        }
        "new-long" => {
            host.answer(
                "project_run_scripts",
                json!([{"name": "rebuild-every-single-package-and-run-the-whole-test-suite-twice",
                        "command": "pnpm run everything --twice", "source": "package.json"}]),
            );
        }
        "review-empty" => {
            host.answer("thread_load", json!({"messages": []}));
        }
        "review-error" => {
            host.fail("thread_load", "access denied");
        }
        "agents-error" => {
            host.fail(
                "agent_subagent_list",
                "Could not read the agents folder: access denied.",
            );
        }
        _ => {}
    }
    let run = |id: &str, title: &str, status: &str, code: Option<i32>| {
        json!({
        "processId": id, "requestId": id, "title": title, "command": title, "threadId": "release",
        "outputFile": "D:\\demo\\run.log", "startedAtMs": 1, "status": status, "exitCode": code})
    };
    host.answer("shell_background_runs", json!({"projectDir": "d--demo", "runs": [
            run("p1", "pnpm dev", "running", None), run("p2", "pnpm test", "exited", Some(1)),
            run("p3", "cargo build", "exited", Some(0)), run("p4", "watch notes", "stopped", None)]}))
        .answer("read_file_content", json!("\u{1b}[32mVITE v8\u{1b}[0m ready in \u{1b}[1m412 ms\u{1b}[0m\n\n  Local:   \u{1b}[36mhttp://localhost:5273/\u{1b}[0m\n"))
        .answer("todo_list_for_thread", json!([
            {"id": "t1", "content": "Read the release notes", "status": "completed"},
            {"id": "t2", "content": "Check the file list", "activeForm": "Checking the file list", "status": "in_progress"},
            {"id": "t3", "content": "Compare the changes with the last release", "status": "pending"},
            {"id": "t4", "content": "Update the website", "status": "cancelled"}]));
    host
}

struct Chips {
    tasks: Entity<Checklist>,
    runs: Entity<BackgroundRuns>,
    agents: Entity<SubAgents>,
}

impl Render for Chips {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .justify_between()
            .p(t.space.s4)
            .bg(t.color.conversation)
            .text_color(t.color.text)
            .font_family(t.ui_font.clone())
            .text_size(t.roles.get(theme::Role::Name).size)
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child("Release notes")
                    .child(
                        div()
                            .flex()
                            .gap(t.space.s2)
                            .child(self.agents.clone())
                            .child(self.tasks.clone()),
                    ),
            )
            .child(div().flex().justify_end().child(self.runs.clone()))
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let has = |flag: &str| args.iter().any(|a| a == flag);
    let state = args
        .iter()
        .position(|a| a == "--show")
        .and_then(|i| args.get(i + 1))
        .cloned()
        .unwrap_or_else(|| "new".into());
    let (light, narrow) = (has("--light"), has("--narrow"));
    gpui_kit::application().with_assets(ui::Assets).run(move |cx| {
        gpui_kit::init(cx);
        theme::init(cx, if light { theme::Appearance::Light } else { theme::Appearance::Dark });
        if std::env::args().any(|a| a == "--compact") {
            let mut settings = theme::get(cx).settings.clone();
            settings.mode = if light { theme::Mode::Light } else { theme::Mode::Dark };
            settings.spacing = theme::Density::Compact;
            theme::apply(cx, &settings);
        }
        cx.on_window_closed(|cx, _| if cx.windows().is_empty() { cx.quit(); }).detach();
        // The panel's own widths: its usual share of a wide window, and narrow.
        let width = if narrow { theme::WINDOW_WIDTH * theme::DOCK_MIN_SHARE } else { theme::WINDOW_WIDTH * theme::DOCK_SHARE };
        let options = WindowOptions {
            focus: false,
            window_bounds: Some(WindowBounds::centered(None, size(width, theme::WINDOW_MIN_HEIGHT), cx)),
            titlebar: Some(TitlebarOptions { title: Some("Aurora panels — states".into()), ..Default::default() }),
            ..Default::default()
        };
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            let host = host(&state);
            if state.starts_with("chips") {
                let tasks = cx.new(|cx| Checklist::new(host.clone(), cx));
                let runs = cx.new(|cx| BackgroundRuns::new(host.clone(), cx));
                tasks.update(cx, |t, cx| {
                    t.set_chat(Some("release".into()), true, cx);
                    if state == "chips-tasks" { t.open_card(cx); }
                });
                runs.update(cx, |r, cx| {
                    r.set_project(Some("D:\\demo\\orbit".into()), cx);
                    if state == "chips-runs" {
                        r.open_card(cx);
                        cx.spawn(async move |this, cx| {
                            let _ = this.update(cx, |r, cx| r.toggle_output("p1".into(), cx));
                        }).detach();
                    }
                });
                let agents = cx.new(|cx| SubAgents::new(host.clone(), cx));
                agents.update(cx, |a, cx| {
                    a.set_chat(Some("release".into()), cx);
                    if state == "chips-agents" { a.open_card(cx); }
                });
                let view: AnyView = cx.new(|_| Chips { tasks, runs, agents }).into();
                return cx.new(|_| Frame(view));
            }
            if state == "rail" {
                let rail = cx.new(|cx| SubagentRail::new(host.clone(), window, cx));
                rail.update(cx, |r, cx| r.set_chat(Some("release".into()), window, cx));
                // The list answers on a later frame; open a running card then.
                let shown = rail.clone();
                window.on_next_frame(move |window, _| {
                    window.on_next_frame(move |window, cx| {
                        shown.update(cx, |r, cx| r.show("child-0", window, cx));
                        let host = host.clone();
                        window.on_next_frame(move |_, _| {
                            host.emit("agent_event", json!({"turnId": "turn-0", "event":
                                {"type": "tool_execution_start", "id": "read", "name": "file_read", "input": {"path": ["CHANGELOG.md"]}}}));
                        });
                    });
                });
                let view: AnyView = cx.new(|_| Beside(rail)).into();
                return cx.new(|_| Frame(view));
            }
            let registry = Registry::default().with_terminal(Some("D:\\demo\\orbit".into())).with_agents("release")
                .with(Kind::Memory, memory::page);
            let surface = if state.starts_with("memory") { Surface::Chat } else { Surface::Build };
            let dock = cx.new(|cx| Dock::new(host.clone(), registry, surface, cx));
            if state.starts_with("session") || state == "project" {
                let mut tab = Tab::panel(if state == "project" { Kind::Project } else { Kind::Session });
                tab.key = if state == "project" { "D:\\demo\\orbit".into() } else { "release".into() };
                tab.title = if state == "project" { "orbit".into() } else { "Conversation details".into() };
                dock.update(cx, |d, cx| { d.open(tab, window, cx); d.set_width_share(theme::DOCK_MAX_SHARE, cx); });
                let view: AnyView = dock.into();
                return cx.new(|_| Frame(view));
            }
            let kind = match state.split('-').next() {
                Some("terminal") => Kind::Terminal,
                Some("agents") => Kind::Agents,
                Some("memory") => Kind::Memory,
                Some("review") => Kind::Review,
                _ => Kind::New,
            };
            dock.update(cx, |dock, cx| {
                // A row with more tabs than it can hold.
                if state == "agents-many" {
                    dock.open(Tab::panel(Kind::Review), window, cx);
                    dock.open(Tab::panel(Kind::New), window, cx);
                }
                dock.open(Tab::panel(kind), window, cx);
                dock.set_width_share(theme::DOCK_MAX_SHARE, cx);
                if state == "terminal-none" {
                    let term = dock.terminal().unwrap();
                    term.update(cx, |t, cx| t.request_close(1, window, cx));
                }
            });
            if state == "terminal-exit" {
                let host = host.clone();
                window.on_next_frame(move |window, _| {
                    window.on_next_frame(move |_, _| host.emit("terminal-pty-1", json!({"kind": "exit", "code": 1})));
                });
            }
            let views = ["agents-graph", "agents-timeline", "agents-messages"];
            if let Some(index) = views.iter().position(|v| *v == state) {
                let view = dock.read(cx).agents().unwrap();
                window.on_next_frame(move |window, cx| view.update(cx, |s, cx| s.change_view(index + 1, window, cx)));
            }
            if state == "agents-tab" {
                dock.update(cx, |d, cx| { d.open_agent("release".into(), "child-0".into(), "Check release notes".into(), window, cx); });
            }
            if state == "agents" {
                let view = dock.read(cx).agents().unwrap();
                window.on_next_frame(move |window, cx| {
                    view.update(cx, |s, cx| s.toggle("child-0".into(), window, cx));
                    host.emit("agent_event", json!({"turnId": "turn-0", "event":
                        {"type": "tool_execution_start", "id": "read", "name": "file_read", "input": {"path": ["CHANGELOG.md"]}}}));
                });
            }
            let view: AnyView = dock.into();
            cx.new(|_| Frame(view))
        });
        cx.spawn(async move |cx| {
            if let Err(error) = opened.await {
                eprintln!("Could not open the window: {error:#}");
                let _ = cx.update(|cx| cx.quit());
            }
        }).detach();
    });
}

/// The rail low in the icon strip, where the window puts it.
struct Beside(Entity<SubagentRail>);
impl Render for Beside {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        div().size_full().flex().bg(t.color.rail).child(
            div()
                .flex()
                .flex_col()
                .justify_end()
                .items_center()
                .w(theme::ICON_RAIL_WIDTH)
                .h_full()
                .pb(t.space.s6)
                .child(self.0.clone()),
        )
    }
}

struct Frame(AnyView);
impl Render for Frame {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.0.clone())
    }
}
