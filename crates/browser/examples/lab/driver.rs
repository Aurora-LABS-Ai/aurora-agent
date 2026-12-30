//! A test's hands: events put into our own window from code. The person's
//! keyboard and mouse are never touched.
use crate::engine::{Page, PageEvent};
use crate::surface::Surface;
use gpui_kit::*;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::fmt::Write as _;
use std::rc::Rc;
use std::time::Duration;

pub async fn sleep(cx: &mut AsyncApp, ms: u64) {
    cx.background_executor().timer(Duration::from_millis(ms)).await; // theme-exempt: test pacing
}

pub struct Driver {
    pub window: AnyWindowHandle,
    pub surface: Entity<Surface>,
    pub page: Page,
    /// Everything the surface has said.
    pub events: Rc<RefCell<Vec<PageEvent>>>,
    pub log: String,
}

impl Driver {
    pub fn check(&mut self, what: &str, passed: bool, detail: impl std::fmt::Display) {
        let _ = writeln!(self.log, "{} {what}: {detail}", if passed { "PASS" } else { "FAIL" });
    }

    pub async fn value(&self, expression: &str) -> Value {
        self.page.evaluate(expression).await.unwrap_or_else(|e| json!(e))
    }

    /// Wait until `expression` is true in the page, at most 4 s.
    pub async fn until(&self, cx: &mut AsyncApp, expression: &str) -> bool {
        for _ in 0..160 {
            if self.value(expression).await == json!(true) {
                return true;
            }
            sleep(cx, 25).await;
        }
        false
    }

    pub async fn expect(&mut self, cx: &mut AsyncApp, what: &str, expression: &str, show: &str) {
        let passed = self.until(cx, expression).await;
        let shown = self.value(show).await;
        self.check(what, passed, shown);
    }

    /// Where an element's middle (or a point in it) is, in the window.
    pub async fn at(&self, cx: &mut AsyncApp, id: &str, across: f64) -> Point<Pixels> {
        let code = format!("(() => {{ const r = document.getElementById('{id}').getBoundingClientRect(); return [r.x + r.width * {across}, r.y + Math.min(r.height / 2, 12)]; }})()");
        let at = self.value(&code).await;
        let (x, y) = (at[0].as_f64().unwrap_or(0.) as i32, at[1].as_f64().unwrap_or(0.) as i32);
        cx.update(|cx| self.surface.read(cx).window_point(x, y))
    }

    pub fn send(&self, cx: &mut AsyncApp, input: PlatformInput) {
        let _ = cx.update_window(self.window, |_, window, cx| {
            window.dispatch_event(input, cx);
        });
    }

    /// One keystroke, written as GPUI writes it ("ctrl-a", "enter", "x").
    pub async fn key(&self, cx: &mut AsyncApp, stroke: &'static str) {
        match Keystroke::parse(stroke) {
            Ok(stroke) => self.stroke(cx, stroke).await,
            Err(error) => eprintln!("browser lab: {stroke}: {error}"),
        }
    }

    pub async fn stroke(&self, cx: &mut AsyncApp, stroke: Keystroke) {
        let _ = cx.update_window(self.window, |_, window, cx| {
            window.dispatch_keystroke(stroke.clone(), cx);
            window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke: stroke }), cx);
        });
        sleep(cx, 40).await;
    }

    pub async fn mouse(&self, cx: &mut AsyncApp, button: MouseButton, at: Point<Pixels>, clicks: usize) {
        let modifiers = Modifiers::default();
        self.send(cx, PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers }));
        sleep(cx, 30).await;
        for count in 1..=clicks {
            self.send(cx, PlatformInput::MouseDown(MouseDownEvent { button, position: at, modifiers, click_count: count, first_mouse: false }));
            self.send(cx, PlatformInput::MouseUp(MouseUpEvent { button, position: at, modifiers, click_count: count }));
            sleep(cx, 30).await;
        }
        sleep(cx, 60).await;
    }

    pub async fn click(&self, cx: &mut AsyncApp, id: &str) {
        let at = self.at(cx, id, 0.5).await;
        self.mouse(cx, MouseButton::Left, at, 1).await;
    }

    pub async fn drag(&self, cx: &mut AsyncApp, from: Point<Pixels>, to: Point<Pixels>) {
        let modifiers = Modifiers::default();
        let button = MouseButton::Left;
        self.send(cx, PlatformInput::MouseMove(MouseMoveEvent { position: from, pressed_button: None, modifiers }));
        sleep(cx, 40).await;
        self.send(cx, PlatformInput::MouseDown(MouseDownEvent { button, position: from, modifiers, click_count: 1, first_mouse: false }));
        for step in 1..=12 {
            sleep(cx, 30).await;
            let t = step as f32 / 12.;
            let position = point(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t);
            self.send(cx, PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button: Some(button), modifiers }));
        }
        sleep(cx, 80).await;
        self.send(cx, PlatformInput::MouseUp(MouseUpEvent { button, position: to, modifiers, click_count: 1 }));
        sleep(cx, 120).await;
    }

    pub fn saw(&self, wanted: impl Fn(&PageEvent) -> bool) -> bool {
        self.events.borrow().iter().any(wanted)
    }
}
