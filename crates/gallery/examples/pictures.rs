//! `pictures [--images] [--light] [--narrow] [--look-only] [--open] [--fail]`,
//! with made-up pictures written to the temp folder. It takes no focus.
//! For looking: `--his` (Arial, outlines on), `--width N`, `--lines N` (words in
//! the box), `--model providerId:modelKey`, `--no-provider`, `--cannot-edit`.

use std::sync::Arc;

use aurora_gallery::{GalleryPage, Mode};
use aurora_models::sample::{self, Db};
use aurora_models::Models;
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::*;
use serde_json::{json, Value};

/// Flat shapes in two colours, so every tile is different and plainly fake.
fn pictures() -> Vec<Value> {
    let folder = std::env::temp_dir().join("aurora-gallery-made-up");
    std::fs::create_dir_all(&folder).expect("a temp folder");
    let sizes = [
        (1024, 1024),
        (1536, 1024),
        (1024, 1536),
        (1280, 720),
        (1024, 1024),
        (720, 1280),
        (1536, 1024),
        (1024, 1024),
    ];
    sizes
        .iter()
        .enumerate()
        .map(|(i, (w, h))| {
            let path = folder.join(format!("made-up-{i}.png"));
            let hue = (i * 8) as u8;
            image::RgbImage::from_fn(w / 4, h / 4, |x, y| {
                if (x + y * 2 + i as u32 * 40) % 160 < 80 {
                    image::Rgb([40 + hue, 90, 200 - hue / 2])
                } else {
                    image::Rgb([220 - hue / 2, 150, 60 + hue])
                }
            })
            .save(&path)
            .expect("a made-up picture");
            let day = if i < 3 { 22 } else { 20 };
            json!({"threadId": "t", "threadTitle": "A made-up chat", "name": format!("{i}.png"),
                "path": path.to_string_lossy(), "source": if i == 4 { "attached" } else { "generated" },
                "mediaType": "image/png", "width": w, "height": h,
                "prompt": format!("Made-up picture {i}: stripes in two colours"), "model": "made-up-image",
                "hidden": i == 6, "video": (i == 2).then(|| json!({"duration": 6, "resolution": "768P", "status": "done"})), "createdAt": format!("2026-12-{day}T0{}:00:00Z", 8 - i % 8)})
        })
        .collect()
}

/// `--many N`: N pictures at the sizes the engine's small pictures have, kept in
/// the temp folder between runs.
fn many(count: usize) -> Vec<Value> {
    let folder = std::env::temp_dir().join("aurora-gallery-many");
    std::fs::create_dir_all(&folder).expect("a temp folder");
    let sizes = [(384, 384), (384, 256), (256, 384), (384, 216), (384, 682)];
    (0..count)
        .map(|i| {
            let (w, h): (u32, u32) = sizes[i % sizes.len()];
            let path = folder.join(format!("{i}.png"));
            if !path.exists() {
                image::RgbImage::from_fn(w, h, |x, y| {
                    let band = (x + y * 2 + i as u32 * 40) % 160 < 80;
                    let grain = ((x * 7 + y * 13 + i as u32) % 23) as u8;
                    image::Rgb([if band { 40 } else { 200 } + grain, 90 + (i % 100) as u8, 150])
                })
                .save(&path)
                .expect("a made-up picture");
            }
            json!({"threadId": "t", "name": format!("{i}.png"), "path": path.to_string_lossy(),
                "source": "generated", "mediaType": "image/png", "width": w * 3, "height": h * 3,
                "prompt": format!("made up {i}"),
                "createdAt": format!("2026-{:02}-{:02}T10:00:00Z", 12 - i / 500, 20 - (i / 40) % 12)})
        })
        .collect()
}

/// Scrolls a screenful every eight frames to the end, then says how it went.
fn run_down(page: Entity<GalleryPage>, mut frames: Vec<f32>, last: std::time::Instant, most: (usize, usize), window: &mut Window, _: &mut App) {
    window.on_next_frame(move |window, cx| {
        let now = std::time::Instant::now();
        frames.push((now - last).as_secs_f32() * 1000.0);
        let held = page.read(cx).held();
        let most = (most.0.max(held.0), most.1.max(held.1));
        let step = window.viewport_size().height / 8.0;
        let more = page.update(cx, |page, cx| page.scroll_by(step, cx));
        if more || frames.len() < 30 {
            run_down(page, frames, now, most, window, cx);
        } else {
            frames.sort_by(f32::total_cmp);
            let at = |share: f32| frames[((frames.len() - 1) as f32 * share) as usize];
            eprintln!(
                "frames {} median {:.1} ms p95 {:.1} ms p99 {:.1} ms worst {:.1} ms; most held {} pictures, {:.0} MB",
                frames.len(), at(0.5), at(0.95), at(0.99), at(1.0), most.0, most.1 as f32 / 1_048_576.0
            );
            cx.quit();
        }
    });
    window.refresh();
}

/// An engine whose picture list is still on its way.
struct Slow(Arc<dyn aurora_host::Host>);

#[async_trait::async_trait]
impl aurora_host::Host for Slow {
    async fn call(&self, command: &str, args: Value) -> Result<Value, String> {
        if command == "chat_gallery_list" {
            return std::future::pending().await;
        }
        self.0.call(command, args).await
    }

    fn events(&self, name: &str) -> async_channel::Receiver<Value> {
        self.0.events(name)
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let has = |flag: &str| args.iter().any(|a| a == flag);
    let (images, light, narrow) = (has("--images"), has("--light"), has("--narrow"));
    let (look_only, open, fail) = (has("--look-only"), has("--open"), has("--fail"));
    let menu = has("--menu");
    let has_reference = has("--reference");
    gpui_kit::application()
        .with_assets(ui::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            theme::init(
                cx,
                if light {
                    theme::Appearance::Light
                } else {
                    theme::Appearance::Dark
                },
            );
            let value = |flag: &str| {
                args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1).cloned())
            };
            if args.iter().any(|a| a == "--compact") {
                let mut settings = theme::get(cx).settings.clone();
                settings.mode = if light { theme::Mode::Light } else { theme::Mode::Dark };
                settings.spacing = theme::Density::Compact;
                theme::apply(cx, &settings);
            }
            if args.iter().any(|a| a == "--his") {
                let mut settings = theme::get(cx).settings.clone();
                settings.ui_font = "Arial".into(); // theme-exempt: Alvan's own look, for pictures
                settings.outlines = true;
                theme::apply(cx, &settings);
            }
            let lines: Option<usize> = value("--lines").and_then(|n| n.parse().ok());
            let chosen = value("--model");
            let wide: Option<f32> = value("--width").and_then(|n| n.parse().ok());
            let count = args.iter().position(|a| a == "--many").and_then(|i| args.get(i + 1)?.parse().ok());
            let mut all = count.map_or_else(pictures, many);
            if args.iter().any(|a| a == "--empty") {
                all.clear();
            }
            // Two videos: one finished, one still being made.
            if args.iter().any(|a| a == "--videos") {
                for (job, status, path) in [
                    ("done", "succeeded", "C:\\made-up\\done.mp4"),
                    ("going", "running", ""),
                ] {
                    all.push(json!({"threadId": "t", "name": format!("{job}.mp4"), "path": path,
                        "source": "generated", "mediaType": "video/mp4",
                        "width": 1.7777777777777777_f64, "height": 1,
                        "prompt": "A made-up clip of a lighthouse in a storm, filmed from the rocks below it as the light turns",
                        "createdAt": "2026-12-23T11:00:00Z",
                        "video": {"jobId": job, "taskId": "task", "providerId": "made-up",
                            "duration": 6, "resolution": "768P", "status": status}}));
                }
            }
            let video = value("--video");
            let typed = value("--search");
            let mut db = Db::default();
            if args.iter().any(|a| a == "--no-provider") {
                let off: Vec<Value> = ["a6api", "apikl", "codex", "minimax", "openai", "qwen"]
                    .iter()
                    .map(|name| {
                        json!({"id": format!("img-{name}"), "name": name, "baseUrl": "",
                            "apiFormat": "openai-images", "enabled": false, "models": []})
                    })
                    .collect();
                db.settings.insert("imageProviders".into(), json!(off));
                db.settings.insert("seededImageProviderIds".into(), json!(["img-apikl"]));
            }
            if args.iter().any(|a| a == "--cannot-edit") {
                db.settings.insert(
                    "imageProviders".into(),
                    json!([{"id": "made-up", "name": "Made up", "baseUrl": "https://api.example.test/v1",
                        "apiKey": "made-up-key", "apiFormat": "openai-images", "enabled": true,
                        "models": [{"id": "made-up:plain", "providerId": "made-up", "modelKey": "plain",
                            "label": "Only new pictures", "canEdit": false}]}]),
                );
            }
            let (host, _) = sample::host(db);
            let first = all.first().map_or(Value::Null, |p| p["path"].clone());
            let reference = first.as_str().unwrap_or_default().to_string();
            host.answer(
                "chat_gallery_list",
                json!({"images": all.clone(), "warnings": []}),
            )
            .answer_with("chat_gallery_thumbnail", move |args| {
                let name = args["name"].as_str().unwrap_or_default().to_string();
                Ok(all
                    .iter()
                    .find(|p| p["name"] == name.as_str())
                    .map_or(first.clone(), |p| p["path"].clone()))
            })
            .answer("thread_create", json!({"id": "new-chat"}))
            .fail(
                "image_direct_generate",
                "The provider refused this made-up request.",
            );
            let mut host = host as Arc<dyn aurora_host::Host>;
            // `--loading`: the list never comes back.
            if args.iter().any(|a| a == "--loading") {
                host = Arc::new(Slow(host));
            }
            let models = Models::new(host);
            let width = if let Some(wide) = wide {
                px(wide)
            } else if narrow {
                theme::MENU_WIDTH * 2.2
            } else {
                theme::WINDOW_WIDTH
            };
            let options = WindowOptions {
                focus: false,
                window_bounds: Some(WindowBounds::centered(
                    None,
                    size(width, theme::WINDOW_MIN_HEIGHT),
                    cx,
                )),
                titlebar: Some(TitlebarOptions {
                    title: Some("Aurora gallery".into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, move |window, cx| {
                let mode = if images { Mode::Images } else { Mode::Library };
                let page = cx.new(|cx| GalleryPage::new(models, mode, window, cx));
                if lines.is_some() || chosen.is_some() {
                    // Once the providers are read.
                    let page = page.clone();
                    let chosen = chosen.clone();
                    window
                        .spawn(cx, async move |cx| {
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(600)) // theme-exempt: scripted example
                                .await;
                            let _ = cx.update(|window, cx| {
                                page.update(cx, |page, cx| {
                                    if let Some(id) = &chosen {
                                        page.choose_model(id, cx);
                                    }
                                    if let Some(lines) = lines {
                                        let words = (1..=lines)
                                            .map(|n| format!("Line {n} of a made-up description of a lighthouse"))
                                            .collect::<Vec<_>>()
                                            .join("\n");
                                        page.type_prompt(&words, window, cx);
                                    }
                                })
                            });
                        })
                        .detach();
                }
                if has_reference {
                    page.update(cx, |page, cx| page.take_drop(&[reference.clone().into()], cx));
                }
                if look_only {
                    page.update(cx, |page, cx| {
                        page.set_look_only(
                            "Making and changing pictures is switched off in this window.",
                            cx,
                        )
                    });
                }
                if fail {
                    // Once the providers are read.
                    let page = page.clone();
                    window
                        .spawn(cx, async move |cx| {
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(600)) // theme-exempt: scripted example
                                .await;
                            let _ = cx.update(|window, cx| {
                                page.update(cx, |page, cx| {
                                    page.type_prompt("a made-up lighthouse", window, cx);
                                    page.make(window, cx);
                                })
                            });
                        })
                        .detach();
                }
                if count.is_some() {
                    let page = page.clone();
                    window
                        .spawn(cx, async move |cx| {
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(1500)) // theme-exempt: scripted example
                                .await;
                            let _ = cx.update(|window, cx| {
                                run_down(page, Vec::new(), std::time::Instant::now(), (0, 0), window, cx)
                            });
                        })
                        .detach();
                }
                if menu {
                    window
                        .spawn(cx, async move |cx| {
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(900)) // theme-exempt: scripted example
                                .await;
                            let _ = cx.update(|window, cx| {
                                let scale = window.scale_factor();
                                let position = point(px(180.0 / scale), px(330.0 / scale)); // theme-exempt: where the scripted click lands
                                let button = MouseButton::Right;
                                window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button, position, click_count: 1, ..Default::default() }), cx);
                                window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button, position, ..Default::default() }), cx);
                            });
                        })
                        .detach();
                }
                if open {
                    page.update(cx, |page, cx| page.show_first("t/1.png", window, cx));
                }
                if video.is_some() || typed.is_some() {
                    // Once the list is read.
                    let page = page.clone();
                    let (video, typed) = (video.clone(), typed.clone());
                    window
                        .spawn(cx, async move |cx| {
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(600)) // theme-exempt: scripted example
                                .await;
                            let _ = cx.update(|window, cx| {
                                page.update(cx, |page, cx| {
                                    if let Some(job) = &video {
                                        page.show_first(&format!("t/{job}.mp4"), window, cx);
                                    }
                                    if let Some(words) = &typed {
                                        page.search_for(words, window, cx);
                                    }
                                })
                            });
                        })
                        .detach();
                }
                cx.new(|_| InWindow(page))
            })
            .detach();
        });
}

/// The page under a strip as tall as the app's own title bar, which is what a
/// picture opened large leaves uncovered.
struct InWindow(Entity<GalleryPage>);

impl Render for InWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let color = theme::get(cx).color;
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(color.rail)
            .child(div().flex_none().h(theme::TITLEBAR_HEIGHT))
            .child(div().flex_1().min_h_0().child(self.0.clone()))
    }
}
