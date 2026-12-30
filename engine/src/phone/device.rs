//! One phone Aurora is connected to: its screen, its touch, its keys.
//!
//! ## Screen coordinates
//!
//! The agent never works in device pixels. A Pixel 9 is 1080 × 2424, its
//! screenshot is sent at most [`SCREEN_MAX_EDGE`] on the long side, and asking
//! a model to multiply by 2.37 before every tap is asking for taps in the
//! wrong place. So there is ONE coordinate space, SCREEN coordinates: the
//! pixels of the screenshot `phone_screen` returns. Elements are reported in
//! it, touches are given in it, and [`Geometry`] converts at the edge.
//!
//! ## Touch
//!
//! Touches go over the control channel as real multi-touch (one id per
//! finger, pressure down, moves, pressure 0 to lift): the input a finger
//! makes, which is what scroll physics, long-press timers and pinch gestures
//! listen to. The channel takes UPRIGHT device pixels whichever way the phone
//! is turned, so a point on a turned picture is turned back first
//! ([`Geometry::to_natural`], the mapping Android Studio uses; checked live
//! on both sideways orientations, 2026-11-24).
//!
//! ## Keys and typing
//!
//! Always `adb shell input`. The control channel's key calls reach nothing on
//! a phone set up without a hardware keyboard (see [`super::grpc`]), and
//! `input keyevent` measured about 40 ms for Back, Home and Recents on a
//! healthy phone, with no special cases: Home is KEYCODE_HOME and Recents is
//! KEYCODE_APP_SWITCH on every launcher tried.
//!
//! ## Rotation
//!
//! The emulator has two rotations: the virtual device's physical one (which
//! the picture and the touch mapping follow) and Android's display rotation
//! (which element coordinates and `adb input` follow). [`Device::rotate_to`]
//! sets both, so they never disagree after Aurora turns the phone.
//!
//! ## Without the control channel
//!
//! An emulator started without `-grpc` has no control channel
//! ([`Device::control`] is `None`). Everything still works over `adb`, more
//! slowly: `screencap` for the screen, `input` for touch, keys and text. Two
//! things do not: a two-finger pinch, and typing text outside printable
//! ASCII (there is no clipboard to paste from). Both say so and name the fix,
//! which is starting the phone from Aurora.

use std::time::Duration;

use super::adb::{sh_quote, Adb};
use super::grpc::{EmulatorControl, Touch, TouchEvent};
use super::running::RunningEmulator;

/// The long side of a screenshot, and so of the screen coordinate space.
/// The same cap every picture Aurora sends a model already has
/// (`api::aurora_image::MAX_EDGE`).
pub const SCREEN_MAX_EDGE: u32 = crate::api::aurora_image::MAX_EDGE;

/// Converts between screen coordinates and device pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Geometry {
    /// Device pixels in the CURRENT orientation.
    pub device_w: u32,
    pub device_h: u32,
    /// Screen coordinates (the screenshot's pixels).
    pub screen_w: u32,
    pub screen_h: u32,
    /// Which way the phone is turned: 0 upright, 1 on its left side, 2
    /// upside down, 3 on its right side.
    pub quadrant: i32,
}

impl Geometry {
    /// `natural` is the device's upright size; `rotation` the emulator's
    /// (0 upright, 1 landscape, 2 upside down, 3 reverse landscape).
    #[must_use]
    pub fn new(natural: (u32, u32), rotation: i32) -> Self {
        let quadrant = rotation.rem_euclid(4);
        let (w, h) = if quadrant % 2 == 1 { (natural.1, natural.0) } else { natural };
        let (w, h) = (w.max(1), h.max(1));
        let long = w.max(h);
        let (screen_w, screen_h) = if long <= SCREEN_MAX_EDGE {
            (w, h)
        } else {
            let fit = |v: u32| ((f64::from(v) * f64::from(SCREEN_MAX_EDGE) / f64::from(long)).round() as u32).max(1);
            (fit(w), fit(h))
        };
        Self { device_w: w, device_h: h, screen_w, screen_h, quadrant }
    }

    /// Device pixels as the phone is turned now → UPRIGHT device pixels, which
    /// is what the control channel's touch takes.
    #[must_use]
    pub fn to_natural(&self, x: i32, y: i32) -> (i32, i32) {
        // Upright width and height: the current ones, swapped back if turned.
        let (w, h) = if self.quadrant % 2 == 1 {
            (self.device_h as i32, self.device_w as i32)
        } else {
            (self.device_w as i32, self.device_h as i32)
        };
        let (nx, ny) = match self.quadrant {
            1 => (w - 1 - y, x),
            2 => (w - 1 - x, h - 1 - y),
            3 => (y, h - 1 - x),
            _ => (x, y),
        };
        (nx.clamp(0, w - 1), ny.clamp(0, h - 1))
    }

    /// The reverse of [`Self::to_natural`]: upright device pixels → device
    /// pixels as the phone is turned now.
    #[must_use]
    pub fn from_natural(&self, nx: i32, ny: i32) -> (i32, i32) {
        let (w, h) = if self.quadrant % 2 == 1 {
            (self.device_h as i32, self.device_w as i32)
        } else {
            (self.device_w as i32, self.device_h as i32)
        };
        match self.quadrant {
            1 => (ny, w - 1 - nx),
            2 => (w - 1 - nx, h - 1 - ny),
            3 => (h - 1 - ny, nx),
            _ => (nx, ny),
        }
    }

    /// A screen point to device pixels, clamped onto the display.
    #[must_use]
    pub fn to_device(&self, x: f64, y: f64) -> (i32, i32) {
        let dx = (x * f64::from(self.device_w) / f64::from(self.screen_w)).round();
        let dy = (y * f64::from(self.device_h) / f64::from(self.screen_h)).round();
        (
            (dx as i32).clamp(0, self.device_w as i32 - 1),
            (dy as i32).clamp(0, self.device_h as i32 - 1),
        )
    }

    /// Device pixels to a screen point.
    #[must_use]
    pub fn to_screen(&self, x: i32, y: i32) -> (i32, i32) {
        (
            (f64::from(x) * f64::from(self.screen_w) / f64::from(self.device_w)).round() as i32,
            (f64::from(y) * f64::from(self.screen_h) / f64::from(self.device_h)).round() as i32,
        )
    }

    /// Is this screen point on the screen?
    #[must_use]
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= 0.0 && y >= 0.0 && x < f64::from(self.screen_w) && y < f64::from(self.screen_h)
    }
}

/// One screenshot.
#[derive(Debug, Clone)]
pub struct Shot {
    pub png: Vec<u8>,
    pub rotation: i32,
    pub geometry: Geometry,
}

/// A connected phone.
#[derive(Clone)]
pub struct Device {
    pub emulator: RunningEmulator,
    pub adb: Adb,
    /// The emulator's control channel; `None` when it was started without
    /// one, and everything goes over `adb`.
    pub control: Option<EmulatorControl>,
    /// Upright size in device pixels.
    pub natural: (u32, u32),
}

/// What only the control channel can do, said with the way to get it.
fn needs_control(what: &str, avd: &str) -> String {
    format!(
        "{what} needs the emulator's control channel, and {avd} was started without one. Stop it and start it from Aurora (phone_device {{\"stop\": \"current\"}}, then {{\"start\": \"{avd}\"}})."
    )
}

const FINGER_A: i32 = 1;
const FINGER_B: i32 = 2;
/// The gap between touch samples in a moving gesture: about one frame.
const STEP: Duration = Duration::from_millis(12);

impl Device {
    /// The orientation right now: read off a one-pixel screenshot, which the
    /// emulator answers in a few milliseconds.
    pub async fn rotation(&self) -> Result<i32, String> {
        if let Some(control) = &self.control {
            let image = control.screenshot(1, 1).await?;
            return Ok(image.format.and_then(|f| f.rotation).map_or(0, |r| r.rotation));
        }
        self.display_rotation().await
    }

    /// Android's own display rotation. `mCurrentOrientation` is what Android
    /// 16 prints (`SurfaceOrientation`, which older versions print, came back
    /// empty there); both are tried.
    async fn display_rotation(&self) -> Result<i32, String> {
        let out = self
            .adb
            .shell_any(
                "dumpsys display | grep -m 1 mCurrentOrientation=; dumpsys input | grep -m 1 SurfaceOrientation",
                Duration::from_secs(8),
            )
            .await?
            .text();
        Ok(parse_rotation(&out).unwrap_or(0))
    }

    /// Android's display rotation, for the live checks that compare it with
    /// the picture's.
    #[cfg(test)]
    pub(crate) async fn display_rotation_for_test(&self) -> Result<i32, String> {
        self.display_rotation().await
    }

    /// Turn the phone to `quadrant` (0 upright, 1 on its left side, 2 upside
    /// down, 3 on its right side).
    ///
    /// With the control channel the virtual device is turned (the picture
    /// follows), and Android's display is set to match so element positions
    /// and the picture agree even when auto-rotate is off. Without it only
    /// Android's display can be turned.
    pub async fn rotate_to(&self, quadrant: i32) -> Result<(), String> {
        let quadrant = quadrant.rem_euclid(4);
        if let Some(control) = &self.control {
            control.set_rotation(quadrant).await?;
        }
        // `user_rotation` only applies while auto-rotate is off, so auto-rotate
        // is left as the user has it; with it on, the display follows the
        // device's sensors, which `set_rotation` just turned.
        let command = if self.control.is_some() {
            format!("settings put system user_rotation {quadrant}")
        } else {
            format!("settings put system accelerometer_rotation 0 && settings put system user_rotation {quadrant}")
        };
        self.adb.shell(&command, Duration::from_secs(10)).await.map(|_| ())
    }

    pub async fn geometry(&self) -> Result<Geometry, String> {
        Ok(Geometry::new(self.natural, self.rotation().await?))
    }

    /// The screen as PNG: from the control channel at [`SCREEN_MAX_EDGE`] on
    /// its long side, or full size from `screencap` (the picture is scaled
    /// down when it is prepared for the model either way).
    pub async fn screenshot(&self) -> Result<Shot, String> {
        let Some(control) = &self.control else {
            let out = self.adb.run(&["exec-out", "screencap", "-p"], Duration::from_secs(15)).await?;
            if !out.success || out.stdout.len() < 8 || !out.stdout.starts_with(b"\x89PNG") {
                return Err(format!("the phone did not return a screenshot{}", if out.stderr.is_empty() { String::new() } else { format!(": {}", out.stderr) }));
            }
            let (w, h) = png_size(&out.stdout).ok_or("the phone's screenshot could not be read")?;
            let rotation = i32::from((w > h) != (self.natural.0 > self.natural.1));
            return Ok(Shot { png: out.stdout, rotation, geometry: Geometry::new(self.natural, rotation) });
        };
        let image = control.screenshot(SCREEN_MAX_EDGE, SCREEN_MAX_EDGE).await?;
        let rotation = image.format.as_ref().and_then(|f| f.rotation.as_ref()).map_or(0, |r| r.rotation);
        if image.image.is_empty() {
            return Err("the emulator sent an empty screenshot".into());
        }
        Ok(Shot { png: image.image, rotation, geometry: Geometry::new(self.natural, rotation) })
    }

    /// Fingers down/moving (`pressure` 1) or lifted (`pressure` 0):
    /// `(finger id, x, y)` in device pixels as the phone is turned now
    /// (`geometry`'s). They are turned back to upright pixels here, in one
    /// place, so no caller can forget to.
    pub(crate) async fn fingers(&self, geometry: &Geometry, points: &[(i32, i32, i32)], down: bool) -> Result<(), String> {
        let Some(control) = &self.control else {
            return Err(needs_control("Multi-finger touch", &self.emulator.avd_name));
        };
        let touches = points
            .iter()
            .map(|&(id, x, y)| {
                let (x, y) = geometry.to_natural(x, y);
                Touch {
                    x,
                    y,
                    identifier: id,
                    pressure: i32::from(down),
                    touch_major: if down { 6 } else { 0 },
                    touch_minor: if down { 6 } else { 0 },
                }
            })
            .collect();
        control.touch(TouchEvent { touches, display: 0 }).await
    }

    /// Tap `taps` times at a screen point, or hold it for `hold`.
    pub async fn tap(&self, x: f64, y: f64, taps: u32, hold: Option<Duration>) -> Result<(), String> {
        let geometry = self.geometry().await?;
        let (dx, dy) = geometry.to_device(x, y);
        if self.by_adb(&geometry) {
            return self.tap_by_adb(dx, dy, taps, hold).await;
        }
        for i in 0..taps.max(1) {
            if i > 0 {
                tokio::time::sleep(Duration::from_millis(90)).await;
            }
            self.fingers(&geometry, &[(FINGER_A, dx, dy)], true).await?;
            tokio::time::sleep(hold.unwrap_or(Duration::from_millis(50))).await;
            self.fingers(&geometry, &[(FINGER_A, dx, dy)], false).await?;
        }
        Ok(())
    }

    /// Drag one finger from one screen point to another over `duration`. With
    /// `settle`, the finger rests at the end before lifting, so the list stops
    /// where it was moved to instead of flinging on. With `hold_first`, it
    /// presses that long before moving: a long-press drag (drag and drop,
    /// reordering).
    pub async fn swipe(
        &self,
        from: (f64, f64),
        to: (f64, f64),
        duration: Duration,
        settle: bool,
        hold_first: Option<Duration>,
    ) -> Result<(), String> {
        let geometry = self.geometry().await?;
        let (x1, y1) = geometry.to_device(from.0, from.1);
        let (x2, y2) = geometry.to_device(to.0, to.1);
        if self.by_adb(&geometry) {
            let ms = duration.as_millis().max(50).to_string();
            let command = if hold_first.is_some() {
                format!("input draganddrop {x1} {y1} {x2} {y2} {ms}")
            } else {
                format!("input swipe {x1} {y1} {x2} {y2} {ms}")
            };
            return self.adb.shell(&command, Duration::from_secs(20)).await.map(|_| ());
        }
        let steps = (duration.as_millis() / STEP.as_millis()).clamp(4, 200) as i32;
        self.fingers(&geometry, &[(FINGER_A, x1, y1)], true).await?;
        // Whatever happens after the finger is down, it is lifted: a finger
        // left pressed keeps every later touch from being read as a new one.
        let moved = async {
            if let Some(hold) = hold_first {
                tokio::time::sleep(hold).await;
            }
            for step in 1..=steps {
                tokio::time::sleep(STEP).await;
                let t = f64::from(step) / f64::from(steps);
                let x = x1 + ((f64::from(x2 - x1)) * t).round() as i32;
                let y = y1 + ((f64::from(y2 - y1)) * t).round() as i32;
                self.fingers(&geometry, &[(FINGER_A, x, y)], true).await?;
            }
            if settle {
                tokio::time::sleep(Duration::from_millis(120)).await;
            }
            Ok::<(), String>(())
        }
        .await;
        let lifted = self.fingers(&geometry, &[(FINGER_A, x2, y2)], false).await;
        moved.and(lifted)
    }

    /// Two fingers moving apart (`out`, zoom in) or together around a point.
    pub async fn pinch(&self, center: (f64, f64), out: bool) -> Result<(), String> {
        if self.control.is_none() {
            return Err(needs_control("A two-finger pinch", &self.emulator.avd_name));
        }
        let geometry = self.geometry().await?;
        let (cx, cy) = geometry.to_device(center.0, center.1);
        let span = (geometry.device_w.min(geometry.device_h) as i32) / 3;
        let (near, far) = (span / 6, span);
        let (start, end) = if out { (near, far) } else { (far, near) };
        let steps = 24;
        let at = |gap: i32| {
            [
                (FINGER_A, (cx - gap).clamp(0, geometry.device_w as i32 - 1), cy),
                (FINGER_B, (cx + gap).clamp(0, geometry.device_w as i32 - 1), cy),
            ]
        };
        self.fingers(&geometry, &at(start), true).await?;
        let moved = async {
            for step in 1..=steps {
                tokio::time::sleep(STEP).await;
                let gap = start + (end - start) * step / steps;
                self.fingers(&geometry, &at(gap), true).await?;
            }
            tokio::time::sleep(Duration::from_millis(80)).await;
            Ok::<(), String>(())
        }
        .await;
        let lifted = self.fingers(&geometry, &at(end), false).await;
        moved.and(lifted)
    }

    /// Touch through `adb input`: only when the phone has no control channel.
    /// (`input` works in the display's current orientation by itself.)
    pub(crate) fn by_adb(&self, _geometry: &Geometry) -> bool {
        self.control.is_none()
    }

    async fn tap_by_adb(&self, x: i32, y: i32, taps: u32, hold: Option<Duration>) -> Result<(), String> {
        let command = match hold {
            Some(hold) => format!("input swipe {x} {y} {x} {y} {}", hold.as_millis().max(1)),
            None => vec![format!("input tap {x} {y}"); taps.max(1) as usize].join(" && "),
        };
        self.adb.shell(&command, Duration::from_secs(15)).await.map(|_| ())
    }

    /// Press one named key (see [`key_value`]).
    pub async fn key(&self, name: &str) -> Result<(), String> {
        self.keys(&[name]).await
    }

    /// Press several named keys in order, in ONE call to the phone, so a held
    /// Backspace or a run of arrow keys costs one round trip, not one each.
    ///
    /// Every key is its plain Android key code. Home and Recents are too:
    /// KEYCODE_HOME and KEYCODE_APP_SWITCH each took about 40 ms and worked
    /// with a third-party launcher and swipe navigation (2026-11-24). An
    /// earlier version sent Home as an intent and followed Recents with a
    /// swipe from the bottom edge; that swipe opened a second recents screen
    /// on a phone already short of memory and ended in "isn't responding".
    pub async fn keys(&self, names: &[&str]) -> Result<(), String> {
        let mut codes = Vec::with_capacity(names.len());
        for name in names {
            let code = key_value(name).ok_or_else(|| {
                format!(
                    "`{name}` is not a key the phone tools know. Known keys: {}.",
                    KEY_NAMES.iter().map(|(n, _)| *n).collect::<Vec<_>>().join(", ")
                )
            })?;
            codes.push(code.to_string());
        }
        if codes.is_empty() {
            return Ok(());
        }
        self.adb
            .shell(&format!("input keyevent {}", codes.join(" ")), Duration::from_secs(10))
            .await
            .map(|_| ())
    }

    /// Type into the focused field.
    ///
    /// Measured on a live Flutter field (2026-11-24): `adb input text` lands;
    /// the control channel's text and per-key events and the paste KEY do not.
    /// So printable ASCII always goes through `input text`, and other text
    /// through ADBKeyBoard, or, when that cannot be installed, the field's own
    /// Paste button ([`super::keyboard`]).
    pub async fn type_text(&self, text: &str) -> Result<TypedVia, String> {
        if text.chars().all(|c| (' '..='~').contains(&c)) {
            // `input text` reads `%s` as a space; the rest is shell-quoted.
            for chunk in text.as_bytes().chunks(200) {
                let chunk = String::from_utf8_lossy(chunk).replace(' ', "%s");
                self.adb.shell(&format!("input text {}", sh_quote(&chunk)), Duration::from_secs(20)).await?;
            }
            return Ok(TypedVia::Keys);
        }
        let keyboard_error = match super::keyboard::type_with_adb_keyboard(&self.adb, text).await {
            Ok(()) => return Ok(TypedVia::AdbKeyboard),
            Err(error) => error,
        };
        crate::logging::log_warn("phone", &format!("ADBKeyBoard unavailable, pasting instead: {keyboard_error}"));
        self.paste_by_hand(text).await.map_err(|paste_error| {
            format!("Could not type that text. ADBKeyBoard: {keyboard_error}. Paste: {paste_error}")
        })?;
        Ok(TypedVia::PasteMenu)
    }

    /// The text on the clipboard, a long press on the focused field, then its
    /// own "Paste" button: what a person does.
    async fn paste_by_hand(&self, text: &str) -> Result<(), String> {
        let Some(control) = &self.control else {
            return Err(needs_control("Pasting", &self.emulator.avd_name));
        };
        control.set_clipboard(text).await?;
        let geometry = self.geometry().await?;
        let elements = self.elements().await?;
        let field = super::ui::focused_field(&elements).ok_or("no text field has focus")?;
        let (cx, cy) = field.center();
        let (x, y) = geometry.to_screen(cx, cy);
        self.tap(f64::from(x), f64::from(y), 1, Some(Duration::from_millis(900))).await?;
        tokio::time::sleep(Duration::from_millis(500)).await;
        let menu = self.elements().await?;
        let paste = super::ui::find(&menu, "paste")
            .into_iter()
            .next()
            .ok_or("the field showed no Paste button after a long press")?;
        let (px, py) = paste.center();
        let (x, y) = geometry.to_screen(px, py);
        self.tap(f64::from(x), f64::from(y), 1, None).await
    }

    /// Empty the focused field: jump to its end, then delete back `chars`
    /// characters in one `input` call.
    pub async fn clear_field(&self, chars: usize) -> Result<(), String> {
        let deletes = vec!["67"; chars.clamp(1, 400)].join(" ");
        let command = format!("input keyevent 123 && input keyevent {deletes}");
        self.adb.shell(&command, Duration::from_secs(20)).await.map(|_| ())
    }

    /// The elements on screen, from `uiautomator dump`.
    pub async fn elements(&self) -> Result<Vec<super::ui::Element>, String> {
        let xml = self
            .adb
            .shell_any(
                "uiautomator dump /data/local/tmp/aurora-ui.xml >/dev/null 2>&1; cat /data/local/tmp/aurora-ui.xml 2>/dev/null || echo 'ERROR: no dump'",
                Duration::from_secs(20),
            )
            .await?
            .text();
        let mut elements = super::ui::parse(&xml)?;
        // Android reports elements in ITS display rotation; the picture and
        // the touch channel follow the DEVICE's. They differ on a screen that
        // refuses to rotate (a home screen with the phone on its side: seen
        // live, display 0, picture 1). The positions are turned into the
        // picture's space here, so everything built on them (taps by name,
        // the element list's coordinates) lands where the picture shows it.
        if self.control.is_some() {
            let (display, picture) = (self.display_rotation().await.unwrap_or(0), self.rotation().await?);
            if display != picture {
                let from = Geometry::new(self.natural, display);
                let to = Geometry::new(self.natural, picture);
                for element in &mut elements {
                    element.bounds = turn_bounds(element.bounds, &from, &to);
                }
            }
        }
        Ok(elements)
    }

    /// The app in front, as `package/activity`.
    pub async fn foreground(&self) -> Option<String> {
        let out = self
            .adb
            .shell_any(
                "dumpsys activity activities | grep -m 1 -E 'topResumedActivity|mResumedActivity|ResumedActivity:'",
                Duration::from_secs(8),
            )
            .await
            .ok()?
            .text();
        parse_resumed(&out)
    }

    /// `adb shell am start` on a URL: a web page, or a deep link into an app.
    pub async fn open_url(&self, url: &str) -> Result<String, String> {
        let command = format!("am start -a android.intent.action.VIEW -d {}", sh_quote(url));
        let out = self.adb.shell_any(&command, Duration::from_secs(15)).await?.text();
        if out.contains("Error") {
            Err(format!("the phone could not open {url}: {}", out.trim()))
        } else {
            Ok(out.trim().to_string())
        }
    }
}

/// How [`Device::type_text`] got the text in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypedVia {
    /// `adb input text` (printable ASCII).
    Keys,
    /// ADBKeyBoard, installed on the phone when first needed.
    AdbKeyboard,
    /// The clipboard and the field's own Paste button.
    PasteMenu,
}

/// The key names the tools accept and the Android key code
/// `adb shell input keyevent` takes for each.
pub const KEY_NAMES: &[(&str, u32)] = &[
    ("back", 4),
    ("home", 3),
    ("recents", 187),
    ("enter", 66),
    ("delete", 67),
    ("forward_delete", 112),
    ("tab", 61),
    ("escape", 111),
    ("space", 62),
    ("up", 19),
    ("down", 20),
    ("left", 21),
    ("right", 22),
    ("page_up", 92),
    ("page_down", 93),
    ("move_home", 122),
    ("move_end", 123),
    ("power", 26),
    ("volume_up", 24),
    ("volume_down", 25),
];

/// `back` → 4. Case and `-`/space are forgiven (`Volume-Up`).
#[must_use]
pub fn key_value(name: &str) -> Option<u32> {
    let wanted = name.trim().to_lowercase().replace(['-', ' '], "_");
    let wanted = match wanted.as_str() {
        "backspace" => "delete",
        "return" => "enter",
        "esc" => "escape",
        "app_switch" | "overview" => "recents",
        other => other,
    };
    KEY_NAMES.iter().find(|(n, _)| *n == wanted).map(|(_, code)| *code)
}

/// A box (`[left, top, right, bottom]`) from one rotation's device pixels to
/// another's, through the upright ones.
fn turn_bounds(bounds: [i32; 4], from: &Geometry, to: &Geometry) -> [i32; 4] {
    let corner = |x: i32, y: i32| {
        let (nx, ny) = from.to_natural(x, y);
        to.from_natural(nx, ny)
    };
    let (ax, ay) = corner(bounds[0], bounds[1]);
    let (bx, by) = corner(bounds[2], bounds[3]);
    [ax.min(bx), ay.min(by), ax.max(bx), ay.max(by)]
}

/// The display rotation out of `dumpsys`: `mCurrentOrientation=1` (Android
/// 16) or `SurfaceOrientation: 1` (older versions).
fn parse_rotation(out: &str) -> Option<i32> {
    out.lines().find_map(|line| {
        let line = line.trim();
        let value = line
            .strip_prefix("mCurrentOrientation=")
            .or_else(|| line.split_once("SurfaceOrientation:").map(|(_, rest)| rest))?;
        let digits: String = value.trim().chars().take_while(char::is_ascii_digit).collect();
        digits.parse::<i32>().ok().filter(|r| (0..4).contains(r))
    })
}

/// Width and height from a PNG's header, without decoding it.
fn png_size(png: &[u8]) -> Option<(u32, u32)> {
    let header = png.get(16..24)?;
    let w = u32::from_be_bytes(header[0..4].try_into().ok()?);
    let h = u32::from_be_bytes(header[4..8].try_into().ok()?);
    (w > 0 && h > 0).then_some((w, h))
}

/// `mResumedActivity: ActivityRecord{… u0 com.app/.MainActivity t12}` →
/// `com.app/.MainActivity`.
fn parse_resumed(line: &str) -> Option<String> {
    line.split_whitespace()
        .find(|word| word.contains('/') && word.chars().next().is_some_and(char::is_alphabetic))
        .map(|word| word.trim_end_matches('}').to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tall_phone_maps_to_a_1568_screen_and_back() {
        let g = Geometry::new((1080, 2424), 0);
        assert_eq!((g.screen_w, g.screen_h), (699, 1568));
        assert_eq!(g.to_device(349.5, 784.0), (540, 1212));
        assert_eq!(g.to_screen(540, 1212), (350, 784));
        // Off the edge clamps onto the display rather than missing it.
        assert_eq!(g.to_device(9999.0, -5.0), (1079, 0));
    }

    #[test]
    fn turned_sideways_the_long_side_runs_across() {
        let g = Geometry::new((1080, 2424), 1);
        assert_eq!((g.device_w, g.device_h), (2424, 1080));
        assert_eq!((g.screen_w, g.screen_h), (1568, 699));
        // A small screen is not blown up.
        let small = Geometry::new((480, 800), 0);
        assert_eq!((small.screen_w, small.screen_h), (480, 800));
    }

    #[test]
    fn key_names_are_forgiving_and_unknown_ones_are_refused() {
        assert_eq!(key_value("Back"), Some(4));
        assert_eq!(key_value("backspace"), Some(67));
        assert_eq!(key_value("Volume-Up"), Some(24));
        assert_eq!(key_value("recents"), Some(187));
        assert_eq!(key_value("home"), Some(3));
        assert_eq!(key_value("hyper"), None);
    }

    /// The numbers are the ones checked on a live phone (2026-11-24): an
    /// element at (717, 1218) of a 3120 × 1440 sideways screen was opened by a
    /// touch at these upright pixels, on its left side and on its right.
    #[test]
    fn a_point_on_a_turned_screen_is_turned_back_for_the_touch_channel() {
        let upright = Geometry::new((1440, 3120), 0);
        assert_eq!(upright.to_natural(100, 200), (100, 200));
        let left = Geometry::new((1440, 3120), 1);
        assert_eq!((left.device_w, left.device_h), (3120, 1440));
        assert_eq!(left.to_natural(717, 1218), (1440 - 1 - 1218, 717));
        let right = Geometry::new((1440, 3120), 3);
        assert_eq!(right.to_natural(575, 1218), (1218, 3120 - 1 - 575));
        let flipped = Geometry::new((1440, 3120), 2);
        assert_eq!(flipped.to_natural(0, 0), (1439, 3119));
        // The far corner of a turned screen stays on the display.
        assert_eq!(left.to_natural(3119, 1439), (0, 3119));
    }

    #[test]
    fn turning_there_and_back_is_the_same_point_in_every_orientation() {
        for quadrant in 0..4 {
            let g = Geometry::new((1440, 3120), quadrant);
            for (x, y) in [(0, 0), (10, 20), (g.device_w as i32 - 1, g.device_h as i32 - 1), (700, 900)] {
                let (nx, ny) = g.to_natural(x, y);
                assert_eq!(g.from_natural(nx, ny), (x, y), "quadrant {quadrant}, point {x},{y}");
            }
        }
    }

    /// A home screen that stays upright while the phone lies on its left
    /// side: Android reports a button near the TOP of its upright screen; in
    /// the sideways picture that is near the LEFT edge.
    #[test]
    fn an_element_of_an_unrotated_screen_is_placed_in_the_turned_picture() {
        let display = Geometry::new((1440, 3120), 0);
        let picture = Geometry::new((1440, 3120), 1);
        // 200 px wide, 100 px tall, at the top-left of the upright screen.
        let turned = turn_bounds([100, 50, 300, 150], &display, &picture);
        // Top of the phone → left of the picture; left of the phone → bottom.
        assert_eq!(turned, [50, 1440 - 1 - 300, 150, 1440 - 1 - 100]);
        // Same rotation on both sides changes nothing.
        assert_eq!(turn_bounds([100, 50, 300, 150], &display, &display), [100, 50, 300, 150]);
    }

    #[test]
    fn the_display_rotation_is_read_from_either_android_spelling() {
        assert_eq!(parse_rotation("    mCurrentOrientation=1\n"), Some(1));
        assert_eq!(parse_rotation("      SurfaceOrientation: 3\n"), Some(3));
        assert_eq!(parse_rotation("mCurrentOrientation=0\n  SurfaceOrientation: 1"), Some(0), "the first line wins");
        assert_eq!(parse_rotation(""), None);
        assert_eq!(parse_rotation("mCurrentOrientation=9"), None);
    }

    #[test]
    fn a_png_header_gives_its_size() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend(1080u32.to_be_bytes());
        png.extend(2424u32.to_be_bytes());
        assert_eq!(png_size(&png), Some((1080, 2424)));
        assert_eq!(png_size(b"short"), None);
    }

    #[test]
    fn the_app_in_front_is_read_off_dumpsys() {
        assert_eq!(
            parse_resumed("  topResumedActivity=ActivityRecord{2b1 u0 shop.gadgetandpower.mobile/.MainActivity t42}"),
            Some("shop.gadgetandpower.mobile/.MainActivity".into())
        );
        assert_eq!(parse_resumed("nothing here"), None);
    }
}
