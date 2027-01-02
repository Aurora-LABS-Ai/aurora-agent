//! One composer state in its own window, for screenshots.
//!
//! `cargo +1.100.0 run --example states -- [--light] [rest|typing|long|running|queued|pills]`

use aurora_composer::Composer;
use aurora_theme as theme;
use gpui_kit::{
    div, size, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    Styled as _, TaskExt as _, TitlebarOptions, Window, WindowBounds, WindowOptions,
};

struct Stage(Entity<Composer>, Option<Entity<aurora_composer::ContextRing>>);

impl Render for Stage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        div()
            .flex()
            .flex_col()
            .justify_between()
            .items_center()
            .size_full()
            .p(t.space.s4)
            .bg(t.color.conversation)
            .font_family(t.ui_font.clone())
            .child(div().flex().justify_end().w_full().children(self.1.clone()))
            .child(self.0.clone())
    }
}

/// A half-full chat with the ring's card open, against made-up figures.
fn ring_of(
    composer: &Entity<Composer>,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) -> Option<Entity<aurora_composer::ContextRing>> {
    use aurora_models::{sample, Models};
    let mut db = sample::Db::default();
    db.providers = vec![sample::provider("acme", "Acme AI", "sk-test", true)];
    db.models = vec![sample::model("acme", "acme-large", 0)];
    db.settings.insert("selectedModel".into(), serde_json::json!("acme:acme-large"));
    let (host, _db) = sample::host(db);
    host.answer(
        "native_context",
        serde_json::json!({ "used": 128_400, "cacheRead": 121_000, "cacheWrite": 5_200, "input": 900 }),
    );
    host.answer(
        "thread_usage_breakdown",
        serde_json::json!({
            "lastTurn": [{ "inputTokens": 2_100, "cacheReadTokens": 340_000, "outputTokens": 4_800, "requests": 3 }],
            "byModel": [{ "inputTokens": 41_000, "cacheReadTokens": 2_300_000, "outputTokens": 38_200, "requests": 24 }],
        }),
    );
    let host: std::sync::Arc<dyn aurora_host::Host> = host;
    let models = Models::new(host.clone());
    let ring = composer.update(cx, |composer, cx| {
        composer.set_models(models.clone(), host.clone(), window, cx);
        composer.set_chat(Some("chat-1".into()), None, None, cx);
        composer.context_ring(models, host, cx)
    })?;
    ring.update(cx, |ring, cx| ring.show(cx));
    Some(ring)
}

/// A click on the `+` button, a moment after the window is up.
fn press_plus(window: &mut Window, cx: &mut gpui_kit::App) {
    use gpui_kit::{point, px, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput};
    window
        .spawn(cx, async move |cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(600)).await; // theme-exempt: the example waits for its window
            let _ = cx.update(|window, cx| {
                let size = window.viewport_size();
                let position = point(px(44.), size.height - px(36.)); // theme-exempt: where the button is in this stage
                let down = MouseDownEvent { button: MouseButton::Left, position, modifiers: Modifiers::default(), click_count: 1, first_mouse: false };
                let up = MouseUpEvent { button: MouseButton::Left, position, modifiers: Modifiers::default(), click_count: 1 };
                window.dispatch_event(PlatformInput::MouseDown(down), cx);
                window.refresh();
                window.dispatch_event(PlatformInput::MouseUp(up), cx);
            });
        })
        .detach();
}

/// Typing help on a made-up engine: a word half typed, its end in grey.
fn ghost(composer: &mut Composer, window: &mut Window, cx: &mut Context<Composer>) {
    let host = std::sync::Arc::new(aurora_host::FakeHost::new());
    let on = serde_json::json!({ "state": { "completion": true } }).to_string();
    host.answer(
        "client_prefs_get",
        serde_json::json!({ "values": { "aurora-agent-window-typing": on } }),
    );
    host.answer("typing_assist_ensure_ready", serde_json::json!(true));
    host.answer("typing_assist_query", serde_json::json!({ "insert": "itecture", "word": "architecture" }));
    host.answer("native_queued", serde_json::Value::Null);
    composer.accept_queued(host, cx);
    composer.set_chat(Some("chat-1".into()), None, None, cx);
    composer.set_text("Explain the arc", window, cx);
    cx.spawn_in(window, async move |this, cx| {
        cx.background_executor().timer(std::time::Duration::from_millis(600)).await; // theme-exempt: the example waits for its window
        let _ = this.update_in(cx, |composer, window, cx| {
            composer.focus(window, cx);
            composer.type_in("h", window, cx);
        });
    })
    .detach();
}

/// What happens around the box in one reply, on timers, for a film: running,
/// a message queued, taken in, the reply ends, suggestions written and shown.
fn film(composer: &mut Composer, window: &mut Window, cx: &mut Context<Composer>) {
    let host = std::sync::Arc::new(aurora_host::FakeHost::new());
    let waiting = std::sync::Arc::new(std::sync::Mutex::new(serde_json::Value::Null));
    let held = waiting.clone();
    host.answer_with("native_queued", move |_| Ok(held.lock().unwrap().clone()));
    composer.accept_queued(host.clone(), cx);
    composer.set_chat(Some("chat-1".into()), None, None, cx);
    cx.spawn_in(window, async move |this, cx| {
        for step in 0..6 {
            cx.background_executor().timer(std::time::Duration::from_millis(700)).await; // theme-exempt: the film's own pace
            let waiting = waiting.clone();
            let host = host.clone();
            let _ = this.update_in(cx, |composer, _, cx| match step {
                0 => composer.set_state(true, true, cx),
                1 | 2 => {
                    *waiting.lock().unwrap() = if step == 1 {
                        serde_json::json!({ "text": "Also check the light theme", "pictures": [] })
                    } else {
                        serde_json::Value::Null
                    };
                    host.emit("agent_event", serde_json::json!({ "threadId": "chat-1",
                        "event": { "type": "queued_message_injected" } }));
                }
                3 => {
                    composer.set_state(true, false, cx);
                    composer.suggestions_writing("chat-1", cx);
                }
                4 => composer.set_suggestions(
                    "chat-1",
                    ["Yes, make that change", "Show me the diff first"].map(String::from).to_vec(),
                    cx,
                ),
                _ => composer.set_suggestions("chat-1", Vec::new(), cx),
            });
        }
    })
    .detach();
}

const ROUGH: &str = "look at the settings page the save button dont work when i change theme and close the window its \
    gone again, check why and fix it but dont touch the other pages and keep same colors";
const REFINED: &str = "Look at the settings page. When I change the theme and close the window, the change is gone again: \
    the Save button does not work. Find out why and fix it. Do not touch the other pages, and keep the same colors.";

/// A made-up engine whose model takes its time.
struct Slow(aurora_host::FakeHost, gpui_kit::BackgroundExecutor);

impl aurora_host::Host for Slow {
    fn call<'a, 'b, 'c>(
        &'a self,
        command: &'b str,
        args: serde_json::Value,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<serde_json::Value, String>> + Send + 'c>>
    where
        'a: 'c,
        'b: 'c,
    {
        Box::pin(async move {
            if command == "prompt_refine_run" {
                self.1.timer(std::time::Duration::from_secs(5)).await; // theme-exempt: the made-up model's pace
            }
            self.0.call(command, args).await
        })
    }

    fn events(&self, name: &str) -> async_channel::Receiver<serde_json::Value> {
        self.0.events(name)
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let light = args.iter().any(|a| a == "--light");
    let away = args.iter().any(|a| a == "--away");
    // The word that is neither a switch nor a switch's number.
    let state = args
        .iter()
        .find(|a| !a.starts_with("--") && a.parse::<u32>().is_err())
        .cloned()
        .unwrap_or_else(|| "rest".into());

    // As the app does it; also lets the window be captured.
    std::env::set_var("GPUI_DISABLE_DIRECT_COMPOSITION", "true");

    gpui_kit::application().with_assets(aurora_ui::Assets).run(move |cx| {
        gpui_kit::init(cx);
        let appearance = if light { theme::Appearance::Light } else { theme::Appearance::Dark };
        theme::init(cx, appearance);
        // `--look <folder>`: the fonts and switches saved there (read only).
        if let Some(folder) = std::env::args().skip_while(|a| a != "--look").nth(1) {
            let mut look = theme::Settings::load(std::path::Path::new(&folder));
            look.mode = theme::Settings::default().mode;
            theme::apply(cx, &look);
            theme::set_appearance(cx, appearance);
        }
        if state == "refine" {
            // Its motion is what is looked at, also where Windows has it off.
            let mut look = theme::get(cx).settings.clone();
            look.reduce_motion = theme::ReduceMotion::Off;
            theme::apply(cx, &look);
        }
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let options = WindowOptions {
            window_bounds: Some({
                let width = theme::COLUMN_WIDTH + theme::ICON_RAIL_WIDTH;
                let window = size(width, theme::WINDOW_MIN_HEIGHT);
                if away {
                    // Off the screen, for captures.
                    let at = gpui_kit::point(theme::WINDOW_WIDTH * -4.0, theme::WINDOW_HEIGHT * 0.0);
                    WindowBounds::Windowed(gpui_kit::Bounds::new(at, window))
                } else {
                    WindowBounds::centered(None, window, cx)
                }
            }),
            titlebar: Some(TitlebarOptions {
                title: Some(format!("composer {state}").into()),
                appears_transparent: false,
                traffic_light_position: None,
            }),
            // Never takes the keyboard from what the person is doing.
            focus: false,
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, move |window, cx| {
            let composer = cx.new(|cx| {
                let mut composer = Composer::new(window, cx);
                let running = matches!(state.as_str(), "running" | "queued");
                composer.set_state(true, running, cx);
                match state.as_str() {
                    "typing" | "queued" => composer.set_text("Explain how the engine starts", window, cx),
                    "long" => {
                        let lines: Vec<String> = (1..=14).map(|n| format!("Line {n} of a long message")).collect();
                        composer.set_text(&lines.join("\n"), window, cx);
                    }
                    "pills" => {
                        let mut say = |composer: &mut Composer, words: &str, pill: Option<&str>| {
                            composer.type_in(words, window, cx);
                            if let Some(path) = pill {
                                let name = path.rsplit('/').next().unwrap_or(path);
                                let id = format!("file:{path}");
                                let text = format!("@{path}");
                                if let Err(error) = composer.insert_pill(&id, &text, name, window, cx) {
                                    eprintln!("no pill: {error:?}");
                                }
                            }
                        };
                        say(&mut composer, "", Some("src/apps/agent/AgentWindow.tsx"));
                        say(&mut composer, " is where the window starts; compare it with ", Some("src/App.tsx"));
                        say(&mut composer, " and then look at how the engine starts in ", Some("src-tauri/src/lib.rs"));
                        say(&mut composer, " before you change anything.", None);
                    }
                    "drum" | "writing" | "bar" | "bangla" | "paste" => {
                        let mut db = aurora_models::sample::Db::default();
                        db.providers = vec![aurora_models::sample::provider("acme", "Acme AI", "sk-test", true)];
                        db.models = vec![aurora_models::sample::model("acme", "acme-large-reasoning-preview", 0)];
                        db.settings.insert("selectedModel".into(), serde_json::json!("acme:acme-large-reasoning-preview"));
                        let (models_host, _) = aurora_models::sample::host(db);
                        let models_host: std::sync::Arc<dyn aurora_host::Host> = models_host;
                        composer.set_models(aurora_models::Models::new(models_host.clone()), models_host, window, cx);
                        let host = std::sync::Arc::new(aurora_host::FakeHost::new());
                        let prefs = serde_json::json!({ "state": { "enabled": true, "llamaDir": "x", "modelPath": "y" } });
                        host.answer("client_prefs_get", serde_json::json!({ "values": { "aurora-agent-window-refine": prefs.to_string() } }));
                        host.answer("native_queued", serde_json::json!(null));
                        composer.accept_queued(host, cx);
                        composer.set_chat(Some("chat-1".into()), None, None, cx);
                        match state.as_str() {
                            "drum" => composer.set_suggestions(
                                "chat-1",
                                ["Yes, make that change", "Show me the diff first", "Explain why it happens"]
                                    .map(String::from)
                                    .to_vec(),
                                cx,
                            ),
                            "writing" => composer.suggestions_writing("chat-1", cx),
                            "bangla" => composer.set_text("আমার কোডের ভুলটা ঠিক করে দাও, তারপর পরীক্ষাগুলো চালাও। ক্ষ ত্র জ্ঞ", window, cx),
                            "paste" => {
                                let line = "2026-12-23T10:00:00 ERROR a long log line that wraps past the edge of the box ";
                                composer.set_text(&format!("{line}{line}\n").repeat(3000), window, cx);
                            }
                            _ => composer.set_text("Fix the search box", window, cx),
                        }
                    }
                    // Press Refine: the made-up model takes 5 s.
                    "refine" => {
                        let made_up = aurora_host::FakeHost::new();
                        let prefs = serde_json::json!({ "state": { "enabled": true, "llamaDir": "x", "modelPath": "y" } });
                        made_up.answer("client_prefs_get", serde_json::json!({ "values": { "aurora-agent-window-refine": prefs.to_string() } }));
                        made_up.answer("native_queued", serde_json::json!(null));
                        made_up.answer("prompt_refine_run", serde_json::json!(REFINED));
                        let host = std::sync::Arc::new(Slow(made_up, cx.background_executor().clone()));
                        composer.accept_queued(host, cx);
                        composer.set_chat(Some("chat-1".into()), None, None, cx);
                        composer.set_text(ROUGH, window, cx);
                    }
                    "film" => film(&mut composer, window, cx),
                    "ghost" => ghost(&mut composer, window, cx),
                    "terminal" => {
                        composer.type_in("Why does the build stop here?", window, cx);
                        let log: String = (1..=240).map(|n| format!("   Compiling crate-{n} v0.1.0\n")).collect();
                        composer.add_terminal_text("PowerShell 7 (a long tab title that goes on)", &log, window, cx);
                        composer.add_terminal_text("cmd", "error: linker not found", window, cx);
                    }
                    "annotate" => {
                        composer.accept_pictures(cx);
                        let picture = include_bytes!("../../../assets/aurora.png");
                        composer.stage_picture(picture.to_vec(), cx);
                        composer.annotate(0, window, cx);
                    }
                    "pictures" => {
                        composer.accept_pictures(cx);
                        let picture = include_bytes!("../../../assets/aurora.png");
                        composer.stage_picture(picture.to_vec(), cx);
                        composer.stage_picture(picture.to_vec(), cx);
                        composer.type_in("What is different between these two?", window, cx);
                    }
                    "slash" => {
                        let host = std::sync::Arc::new(aurora_host::FakeHost::new());
                        let skill = |id: &str, name: &str, source: &str| {
                            serde_json::json!({"storageKey": id, "id": id, "name": name,
                                "description": "", "triggers": [], "source": source})
                        };
                        host.answer(
                            "native_prompt_catalog",
                            serde_json::json!({ "rules": ["style.md", "testing.md"], "skills": [
                                skill("aurora-dev-workflow", "aurora-dev-workflow", "workspace"),
                                skill("surface-philosophy", "surface-philosophy", "global"),
                            ]}),
                        );
                        host.answer(
                            "mcp_get_servers",
                            serde_json::json!([{"config": {"id": "har", "name": "har-analyzer"},
                                "status": "connected", "tools": [{"name": "load"}, {"name": "search"}]}]),
                        );
                        composer.set_commands(host, cx);
                        composer.type_in("/", window, cx);
                    }
                    "plus" => {
                        let host = std::sync::Arc::new(aurora_host::FakeHost::new());
                        host.answer("explorer_list_files", serde_json::json!({ "files": [], "truncated": false }));
                        host.answer("native_prompt_catalog", serde_json::json!({ "rules": [], "skills": [] }));
                        host.answer("mcp_get_servers", serde_json::json!([]));
                        composer.set_project(host.clone(), Some("E:/demo".into()), cx);
                        composer.set_commands(host, cx);
                        composer.accept_pictures(cx);
                        press_plus(window, cx);
                    }
                    "files" => {
                        let host = std::sync::Arc::new(aurora_host::FakeHost::new());
                        host.answer(
                            "explorer_list_files",
                            serde_json::json!({ "truncated": false, "files": [
                                "src/apps/agent/AgentWindow.tsx",
                                "src/apps/agent/components/composer/AgentComposer.tsx",
                                "src/apps/agent/components/composer/ComposerMenu.tsx",
                                "src/apps/agent/components/composer/ComposerPlusMenu.tsx",
                                "src/App.tsx",
                                "src-tauri/src/app_state.rs",
                                "package.json",
                            ]}),
                        );
                        composer.set_project(host, Some("E:/demo".into()), cx);
                        composer.type_in("Have a look at @comp", window, cx);
                    }
                    "model" | "model-page" | "model-fly" => {
                        let mut db = aurora_models::sample::Db::default();
                        db.providers = vec![aurora_models::sample::provider("acme", "Acme AI", "sk-test", true)];
                        db.models = vec![
                            aurora_models::sample::model("acme", "acme-large", 0),
                            aurora_models::sample::model("acme", "acme-small", 1),
                        ];
                        db.settings.insert("selectedModel".into(), serde_json::json!("acme:acme-large"));
                        if let Some(row) = db.models.first_mut() {
                            row["reasoning"] = serde_json::json!({ "type": "effort", "enabled": true,
                                "levels": ["low", "medium", "high"], "default": "high" });
                        }
                        let (host, _) = aurora_models::sample::host(db);
                        let host: std::sync::Arc<dyn aurora_host::Host> = host;
                        composer.set_models(aurora_models::Models::new(host.clone()), host, window, cx);
                        composer.open_models(window, cx);
                        if state != "model" {
                            let page = state == "model-page";
                            composer.show_models("acme", !page, window, cx);
                        }
                    }
                    _ => {}
                }
                composer
            });
            let ring = (state == "ring").then(|| ring_of(&composer, window, cx)).flatten();
            cx.new(|_| Stage(composer, ring))
        })
        .detach_and_log_err(cx);
    });
}
