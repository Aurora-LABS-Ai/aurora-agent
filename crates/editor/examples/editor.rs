//! One file tab with made-up files, in a temporary folder of its own.
//!
//! `cargo run --example editor -- [--light] [--narrow] [--show code|unsaved|failed|conflict|goto|find|binary|readonly|close|huge|scroll|longline|python|markdown|agent|marks|git|menu|compare|picture]`
//! The window opens without taking the keyboard and prints how long the file
//! took to be on screen.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use aurora_editor::{editors, request_close, Editors, Pane, Place, WithDisk};
use aurora_host::{async_trait, FakeHost, Host, Value};
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::component::input::{EditorState, Position};
use gpui_kit::*;

const CODE: &str = r#"//! A made-up file for the gallery.

use std::collections::HashMap;

/// Keeps the last few answers so the same question is not asked twice.
pub struct Cache<V> {
    entries: HashMap<String, V>,
    limit: usize,
}

impl<V: Clone> Cache<V> {
    pub fn new(limit: usize) -> Self {
        Self {
            entries: HashMap::with_capacity(limit),
            limit,
        }
    }

    pub fn get_or_insert(&mut self, key: &str, make: impl FnOnce() -> V) -> V {
        if let Some(found) = self.entries.get(key) {
            return found.clone();
        }
        let value = make();
        if self.entries.len() >= self.limit {
            // Forget everything; it is cheap to ask again.
            self.entries.clear();
        }
        self.entries.insert(key.to_string(), value.clone());
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_is_made_once() {
        let mut cache = Cache::new(8);
        let mut calls = 0;
        for _ in 0..3 {
            cache.get_or_insert("answer", || {
                calls += 1;
                42
            });
        }
        assert_eq!(calls, 1);
    }
}
"#;

const PYTHON: &str = r#"import json
from pathlib import Path


class Feed:
    """Reads a folder of notes."""

    def __init__(self, root: Path):
        self.root = root
        self.items = {}

    def load(self):
        for path in sorted(self.root.glob("*.json")):
            with path.open() as handle:
                data = json.load(handle)
            if data.get("hidden"):
                continue
            self.items[path.stem] = data["title"]
        return len(self.items)
"#;

/// Reads work, writes fail as a full disk does.
struct FullDisk(WithDisk);

#[async_trait]
impl Host for FullDisk {
    async fn call(&self, command: &str, args: Value) -> Result<Value, String> {
        if command == "editor_write_file" {
            return Err("There is not enough space on the disk. (os error 112)".into());
        }
        self.0.call(command, args).await
    }

    fn events(&self, name: &str) -> async_channel::Receiver<Value> {
        self.0.events(name)
    }
}

const NOTES: &str = "# Release notes\n\nWhat changed in **this** version. See [the cache](cache.rs).\n\n## Fixed\n\n- A save keeps CRLF line endings.\n- A file changed on disk asks first.\n\n| File | Lines |\n|---|---:|\n| `cache.rs` | 66 |\n| `feed.py` | 20 |\n\n```rust\nfn main() {\n    println!(\"hello\");\n}\n```\n";

struct Args {
    light: bool,
    narrow: bool,
    show: String,
}

fn args() -> Args {
    let all: Vec<String> = std::env::args().skip(1).collect();
    let has = |flag: &str| all.iter().any(|a| a == flag);
    Args {
        light: has("--light"),
        narrow: has("--narrow"),
        show: all
            .iter()
            .position(|a| a == "--show")
            .and_then(|i| all.get(i + 1).cloned())
            .unwrap_or_else(|| "code".into()),
    }
}

fn demo_folder() -> PathBuf {
    let folder = std::env::temp_dir().join(format!("aurora-editor-demo-{}", std::process::id()));
    std::fs::create_dir_all(folder.join("src")).expect("temp folder");
    folder
}

/// A large made-up source file: `lines` lines of ordinary Rust.
fn big_source(lines: usize) -> String {
    let mut text = String::with_capacity(lines * 48);
    for i in 0..lines / 5 {
        text.push_str(&format!(
            "/// Step {i} of the pipeline.\npub fn step_{i}(input: &[u8]) -> usize {{\n    let total = input.iter().map(|b| *b as usize).sum::<usize>(); // {i}\n    total + {i}\n}}\n"
        ));
    }
    text
}

fn main() {
    let args = args();
    let folder = demo_folder();
    let (name, bytes): (&str, Vec<u8>) = match args.show.as_str() {
        "binary" => ("tool.bin", b"MZ\x90\0\x03\0\0\0\x04\0\0\0".to_vec()),
        "huge" | "scroll" => ("pipeline.rs", big_source(200_000).into_bytes()),
        "python" => ("feed.py", PYTHON.as_bytes().to_vec()),
        "markdown" => ("notes.md", NOTES.as_bytes().to_vec()),
        "picture" => ("chart.png", chart()),
        "longline" => (
            "bundle.min.js",
            format!("var a=1;{}\nconsole.log(a);\n", "a+=\"xyz\";".repeat(520_000)).into_bytes(),
        ),
        _ => ("cache.rs", CODE.replace('\n', "\r\n").into_bytes()),
    };
    let path = folder.join("src").join(name);
    std::fs::write(&path, &bytes).expect("demo file");
    if args.show == "readonly" {
        let mut perms = std::fs::metadata(&path).expect("demo file").permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&path, perms).expect("read-only");
    }

    let started = Instant::now();
    gpui_kit::application().with_assets(ui::Assets).run(move |cx: &mut App| {
        gpui_kit::init(cx);
        let appearance = if args.light {
            theme::Appearance::Light
        } else {
            theme::Appearance::Dark
        };
        theme::init(cx, appearance);
        aurora_editor::init(cx);

        let width = if args.narrow { 0.3 } else { 0.55 };
        let display = cx.primary_display().map(|d| d.bounds());
        let size = size(theme::WINDOW_WIDTH * width, theme::WINDOW_HEIGHT * 0.8);
        // The lower right corner, out of the way.
        let bounds = display.map(|d| Bounds {
            origin: point(d.right() - size.width, d.bottom() - size.height),
            size,
        });
        let options = WindowOptions {
            focus: false,
            window_bounds: bounds.map(WindowBounds::Windowed),
            titlebar: Some(TitlebarOptions {
                title: Some("Aurora editor example".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        let path = path.to_string_lossy().into_owned();
        let folder = folder.to_string_lossy().into_owned();
        let show = args.show.clone();
        let fake = Arc::new(FakeHost::new());
        let disk = WithDisk(fake.clone());
        if show == "git" {
            let before = CODE
                .replace("limit: usize,\n}", "max: usize,\n}")
                .replace("            // Forget everything; it is cheap to ask again.\n", "")
                .replace("use std::collections::HashMap;\n", "use std::collections::HashMap;\nuse std::fmt;\n");
            fake.answer(
                "git_get_file_versions",
                serde_json::json!({ "originalContent": before, "modifiedContent": "" }),
            );
        }
        let host: Arc<dyn Host> = if show == "failed" {
            Arc::new(FullDisk(disk))
        } else {
            Arc::new(disk)
        };
        let options = WindowOptions {
            // A window behind others draws at half rate: not what is measured.
            inactive_frame_interval: (show != "scroll")
                .then_some(options.inactive_frame_interval)
                .flatten(),
            ..options
        };
        gpui_kit::open_window(options, cx, move |window, cx| {
            let store = editors(&host, window, cx);
            store.update(cx, |store, _| store.root = Some(folder.clone()));
            let pane = cx.new(|cx| Pane::new(store.clone(), &path, window, cx));
            stage(show, path, store, pane.clone(), fake, started, window, cx);
            pane
        })
        .detach_and_log_err(cx);
    });
}

/// Once the file is in, put the window into the state asked for.
fn stage(
    show: String,
    path: String,
    store: Entity<Editors>,
    pane: Entity<Pane>,
    fake: Arc<FakeHost>,
    started: Instant,
    window: &mut Window,
    cx: &mut App,
) {
    let document = pane.read(cx).document.clone();
    window
        .spawn(cx, async move |cx| {
            let pause = |cx: &mut AsyncWindowContext, ms| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(ms))
            };
            let mut editor: Option<Entity<EditorState>> = None;
            for _ in 0..600 {
                pause(cx, 10).await;
                let ready = cx.update(|_, cx| {
                    let document = document.read(cx);
                    editor = document.editor();
                    !matches!(document.content, aurora_editor::Content::Loading)
                });
                if ready.unwrap_or(true) {
                    break;
                }
            }
            println!("on screen after {} ms", started.elapsed().as_millis());
            pause(cx, 300).await;
            let _ = cx.update(|window, cx| {
                let Some(editor) = editor else { return };
                match show.as_str() {
                    "unsaved" | "conflict" | "close" | "failed" => {
                        editor.update(cx, |state, cx| {
                            state.set_cursor_position(Position::new(4, 0), window, cx);
                            state.insert("// A line typed here.\n", window, cx);
                        });
                    }
                    "git" => editor.update(cx, |state, cx| {
                        state.focus(window, cx);
                        state.set_cursor_position(Position::new(6, 6), window, cx);
                    }),
                    "menu" => right_click(window, cx),
                    "compare" => editor.update(cx, |state, cx| {
                        state.set_cursor_position(Position::new(4, 0), window, cx);
                        state.insert("// A line typed here.\n", window, cx);
                    }),
                    "goto" => window.dispatch_action(Box::new(aurora_editor::GoToLine), cx),
                    "find" => {
                        editor.update(cx, |state, cx| {
                            state.focus(window, cx);
                            state.open_search(true, cx);
                            state.set_search_query("entries", true, cx);
                        });
                    }
                    "huge" => store.update(cx, |store, cx| {
                        store.open_at(&path, Place::line(150_000), window, cx)
                    }),
                    _ => {}
                }
            });
            pause(cx, 300).await;
            if show == "conflict" || show == "compare" {
                let other = if show == "compare" {
                    CODE.replace("limit: usize,\n}", "max: usize,\n}")
                } else {
                    "// Written by another program.\r\n".into()
                };
                let _ = std::fs::write(&path, other);
                let _ = cx.update(|window, cx| {
                    document.update(cx, |document, cx| document.check_disk(window, cx));
                });
            }
            if show == "failed" {
                let _ = cx.update(|window, cx| {
                    document.update(cx, |document, cx| document.save(window, cx).detach());
                });
            }
            if show == "scroll" {
                let _ = cx.update(|window, cx| {
                    if let Some(editor) = document.read(cx).editor() {
                        scroll(editor, Vec::new(), Instant::now(), window);
                    }
                });
            }
            if show == "agent" || show == "marks" {
                let name = path.replace('\\', "\\\\");
                let arguments = format!(
                    r#"{{"path":"{name}","old_string":"        let value = make();","new_string":"        // Ask once, keep the answer.\n        let value = make();"}}"#
                );
                fake.emit(
                    "agent_event",
                    serde_json::json!({ "turn_id": "t", "seq": 1, "event": {
                        "type": "tool_use_delta", "id": "c", "name": "file_edit",
                        "arguments": arguments } }),
                );
                pause(cx, 300).await;
                if show == "marks" {
                    let now = std::fs::read_to_string(&path).unwrap_or_default().replace(
                        "        let value = make();",
                        "        // Ask once, keep the answer.\r\n        let value = make();",
                    );
                    let _ = std::fs::write(&path, now);
                    fake.emit(
                        "agent_file_changed",
                        serde_json::json!({ "path": path, "kind": "modified" }),
                    );
                }
            }
            if show == "compare" {
                pause(cx, 300).await;
                let _ = cx.update(|_, cx| pane.update(cx, |pane, cx| pane.toggle_compare(cx)));
            }
            if show == "close" {
                let _ = cx.update(|window, cx| {
                    request_close(&store, &path, window, cx, |_, _| {});
                });
            }
        })
        .detach();
}

/// Scroll down three lines on every frame and say how long the frames took.
fn scroll(editor: Entity<EditorState>, mut frames: Vec<f64>, last: Instant, window: &mut Window) {
    window.on_next_frame(move |window, cx| {
        let now = Instant::now();
        frames.push((now - last).as_secs_f64() * 1000.0);
        if frames.len() < 300 {
            editor.update(cx, |state, cx| {
                let mut offset = state.scroll_offset();
                offset.y -= theme::get(cx).roles.get(theme::Role::Code).size * 4.5;
                state.set_scroll_offset(offset, cx);
            });
            scroll(editor, frames, now, window);
        } else {
            // The first frames are the ones that set the loop going.
            let mut rest = frames.split_off(10);
            rest.sort_by(f64::total_cmp);
            let at = |share: f64| rest[((rest.len() - 1) as f64 * share) as usize];
            println!(
                "scrolled {} frames: half under {:.1} ms, 95% under {:.1} ms, worst {:.1} ms",
                rest.len(),
                at(0.5),
                at(0.95),
                at(1.0)
            );
            cx.quit();
        }
    });
    window.refresh();
}

/// A right click in the text, as the window itself would receive it.
fn right_click(window: &mut Window, cx: &mut App) {
    let at = point(window.viewport_size().width * 0.45, window.viewport_size().height * 0.4);
    window.dispatch_event(
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Right,
            position: at,
            click_count: 1,
            ..Default::default()
        }),
        cx,
    );
}

/// A made-up picture larger than the window.
fn chart() -> Vec<u8> {
    let picture = image::RgbaImage::from_fn(1600, 1000, |x, y| {
        let bar = (x / 100) % 2 == 0 && y > 1000 - (x / 100) * 60 - 100;
        let shade = if bar { [47, 144, 235, 255] } else { [40, 40, 40, 255] };
        image::Rgba(shade)
    });
    let mut out = std::io::Cursor::new(Vec::new());
    picture
        .write_to(&mut out, image::ImageFormat::Png)
        .expect("png");
    out.into_inner()
}
