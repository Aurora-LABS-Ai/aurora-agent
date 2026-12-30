//! [`Web`] on Chromium: the [`Surface`] and its page.
use super::devices::Device;
use super::web::{HandAct, Web, WebEvent};
use crate::engine::{Page, PageEvent};
use crate::surface::Surface;
use gpui_kit::*;
use serde_json::{json, Value};

pub struct Chromium {
    pub page: Page,
    pub surface: Entity<Surface>,
}

fn translate(event: &PageEvent) -> Option<WebEvent> {
    Some(match event {
        PageEvent::Address(url) => WebEvent::Address(url.clone()),
        PageEvent::Title(title) => WebEvent::Title(title.clone()),
        PageEvent::Loading { loading, back, forward } => {
            WebEvent::Loading { loading: *loading, back: *back, forward: *forward }
        }
        PageEvent::LoadError { url, reason } => WebEvent::Failed { url: url.clone(), reason: reason.clone() },
        PageEvent::NewWindow(url) => WebEvent::NewWindow(url.clone()),
        PageEvent::Picked(element) => WebEvent::Picked(element.clone()),
        PageEvent::InspectEnded => WebEvent::InspectEnded,
        _ => return None,
    })
}

/// A theme colour as the page's style reads it.
fn css(color: Hsla) -> String {
    let rgb = Rgba::from(color);
    let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    format!("#{:02x}{:02x}{:02x}", byte(rgb.r), byte(rgb.g), byte(rgb.b))
}

impl Chromium {
    fn tell(&self, calls: Vec<(&'static str, Value)>, cx: &mut App) {
        let page = self.page.clone();
        cx.spawn(async move |_| {
            for (method, params) in calls {
                if let Err(error) = page.devtools(method, params).await {
                    eprintln!("browser: {method}: {error}");
                }
            }
        })
        .detach();
    }
}

impl Web for Chromium {
    fn view(&self) -> AnyView {
        self.surface.clone().into()
    }

    fn hand(&self, act: HandAct, cx: &mut App) {
        self.surface.update(cx, |surface, cx| surface.hand_act(act, cx));
    }

    fn navigate(&self, url: &str) {
        self.page.navigate(url);
    }

    fn focus(&self, window: &mut Window, cx: &mut App) {
        self.surface.read(cx).focus_handle(cx).focus(window, cx);
    }

    fn back(&self) {
        self.page.back();
    }

    fn forward(&self) {
        self.page.forward();
    }

    fn reload(&self) {
        self.page.reload(false);
    }

    fn stop(&self) {
        self.page.stop();
    }

    fn show_as(&self, device: Option<&Device>, corner: Pixels, cx: &mut App) {
        let size = device.map(Device::page_size);
        // Called from every frame the tab draws, so the page is only told
        // when the device really changes.
        let changed = self.surface.update(cx, |surface, cx| {
            let rounded = device.map(|_| corner);
            let changed = surface.device != size;
            if changed || surface.corner != rounded {
                surface.device = size;
                surface.corner = rounded;
                cx.notify();
            }
            changed
        });
        if !changed {
            return;
        }
        // Said on the page itself, so the agent's tools see a device the person
        // picked as well as one of their own.
        self.page.set_device(device.map(|device| device.id));
        let calls = match device {
            Some(device) => {
                let (width, height) = device.page_size();
                vec![
                    ("Emulation.setDeviceMetricsOverride", json!({ "width": width, "height": height, "deviceScaleFactor": device.density, "mobile": true })),
                    ("Emulation.setTouchEmulationEnabled", json!({ "enabled": true })),
                    ("Emulation.setUserAgentOverride", json!({ "userAgent": device.user_agent })),
                ]
            }
            None => vec![
                ("Emulation.clearDeviceMetricsOverride", json!({})),
                ("Emulation.setTouchEmulationEnabled", json!({ "enabled": false })),
                // An empty one gives the browser's own back.
                ("Emulation.setUserAgentOverride", json!({ "userAgent": "" })),
            ],
        };
        self.tell(calls, cx);
    }

    fn room(&self, width: i32, height: i32, scale: f32) {
        self.page.set_panel(width, height, scale);
    }

    fn inspect(&self, on: bool, accent: Hsla, on_accent: Hsla, cx: &mut App) {
        let page = self.page.clone();
        let (accent, on_accent) = (css(accent), css(on_accent));
        cx.spawn(async move |_| {
            if let Err(error) = page.inspect(on, &accent, &on_accent).await {
                eprintln!("browser: the inspector: {error}");
            }
        })
        .detach();
    }

    fn status_color(&self, cx: &mut App) -> Task<Option<[u8; 3]>> {
        let page = self.page.clone();
        cx.spawn(async move |_| match page.status_color().await {
            Ok(color) => Some(color),
            // Mid-navigation; the next look reads it again.
            Err(error) => {
                eprintln!("browser: the status bar's colour: {error}");
                None
            }
        })
    }

    fn zoom(&self, factor: f64) {
        self.page.zoom(factor);
    }

    fn find(&self, text: &str, forward: bool, again: bool) {
        self.page.find(text, forward, again);
    }

    fn stop_find(&self) {
        self.page.stop_find();
    }

    fn screenshot(&self, cx: &mut App) -> Task<Result<Vec<u8>, String>> {
        let page = self.page.clone();
        cx.spawn(async move |_| page.screenshot().await)
    }

    fn watch(&self, on: Box<dyn Fn(&WebEvent, &mut App)>, cx: &mut App) -> Subscription {
        cx.subscribe(&self.surface, move |_, event: &PageEvent, cx| {
            if let Some(event) = translate(event) {
                on(&event, cx);
            }
        })
    }
}
