//! The Phone tab with a made-up engine and picture, in an off-focus window.
//! `--picture <png>` puts that picture on the running phone, `--off` shows the
//! list of phones to start, `--light` and `--narrow` as they say.
use std::sync::Arc;

use aurora_host::FakeHost;
use aurora_panels::phone::{Hooks, Phone};
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::*;
use serde_json::{json, Value};

/// A picture file as the engine packs a frame.
fn packed(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let picture = image::load_from_memory(bytes).map_err(|e| e.to_string())?.into_rgb8();
    let mut jpeg = std::io::Cursor::new(Vec::new());
    picture
        .write_to(&mut jpeg, image::ImageFormat::Jpeg)
        .map_err(|e| e.to_string())?;
    let mut out = picture.width().to_le_bytes().to_vec();
    out.extend_from_slice(&picture.height().to_le_bytes());
    out.extend(jpeg.into_inner());
    Ok(out)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let has = |flag: &str| args.iter().any(|a| a == flag);
    let (light, narrow, off) = (has("--light"), has("--narrow"), has("--off"));
    let picture = args
        .iter()
        .position(|a| a == "--picture")
        .and_then(|i| args.get(i + 1))
        .and_then(|path| std::fs::read(path).ok());
    gpui_kit::application().with_assets(ui::Assets).run(move |cx| {
        gpui_kit::init(cx);
        theme::init(cx, if light { theme::Appearance::Light } else { theme::Appearance::Dark });
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let width = if narrow { theme::RAIL_MIN_WIDTH * 1.4 } else { theme::COLUMN_WIDTH };
        let options = WindowOptions {
            focus: false,
            window_bounds: Some(WindowBounds::centered(None, size(width, theme::WINDOW_HEIGHT), cx)),
            titlebar: Some(TitlebarOptions {
                title: Some("Aurora panels — phone example".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        let picture = picture.clone();
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            let host = Arc::new(FakeHost::new());
            let running = if off {
                json!([])
            } else {
                json!([{"serial": "emulator-5554", "avdName": "Made-up Pixel", "fast": true}])
            };
            host.answer(
                "phone_panel_state",
                json!({
                    "ready": true, "missing": [], "starting": [],
                    "phones": [
                        {"name": "pixel", "displayName": "Made-up Pixel", "kind": "Phone",
                         "target": "Android 16", "width": 1080, "height": 2340, "runnable": true},
                        {"name": "tablet", "displayName": "Made-up Tablet", "kind": "Tablet",
                         "target": "Android 15", "width": 1600, "height": 2560, "runnable": true}
                    ],
                    "running": running,
                    "current": if off { Value::Null } else { json!("emulator-5554") },
                }),
            );
            // The picture stands in for the live stream: one frame of it.
            let frame = picture.clone();
            let hooks = std::rc::Rc::new(Hooks {
                watch: Some(Box::new(move |_, _, _, frames| {
                    if let Some(bytes) = &frame {
                        let _ = frames.force_send(packed(bytes)?);
                    }
                    // The sender is kept, or the stream would read as closed.
                    Ok(Box::new(frames) as Box<dyn std::any::Any>)
                })),
                skins: Some(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/devices").into()),
                screenshot: Box::new(|_, _, _, _| {}),
                open_settings: Box::new(|_, _| {}),
            });
            cx.new(|cx| Phone::new(host, hooks, window, cx))
        });
        cx.spawn(async move |cx| {
            if let Err(error) = opened.await {
                eprintln!("Could not open the phone example: {error:#}");
                let _ = cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
}
