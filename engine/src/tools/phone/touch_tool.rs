//! `phone_touch`: the finger. The gesture is read from the arguments:
//!
//! - `{"target": "Save"}` / `{"x", "y"}`: tap; `"taps": 2` double-taps;
//!   `"hold_ms"` presses and holds.
//! - `+ "to_x", "to_y"` (or `"to_target"`): swipe or drag there; with
//!   `"hold_ms"`, press first, then drag.
//! - `{"scroll": "down"}`: scroll the content, on `target` or mid-screen.
//! - `{"pinch": "out" | "in"}`: two fingers, around `target` or x, y.

use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};

use super::{common_properties, connect, fail, maybe_see, ms_arg, number_arg, report_touch, text_arg, Activity};
use crate::agent_runtime::api_client::ToolSchema;
use crate::agent_runtime::tool_executor::{ToolContext, ToolError, ToolExecutor};
use crate::phone::device::{Device, Geometry};
use crate::phone::ui;

pub struct PhoneTouchTool;

/// A point to touch, in screen coordinates, and how to name it.
struct Point {
    x: f64,
    y: f64,
    said: String,
    note: Option<String>,
    /// The element's own words, when aimed by name: the panel's label.
    label: Option<String>,
}

/// Where `target`, or `x` and `y`, point. `None` when neither was given.
async fn point(
    device: &Device,
    input: &Value,
    geometry: &Geometry,
    target_key: &str,
    x_key: &str,
    y_key: &str,
    elements: &mut Option<Vec<ui::Element>>,
) -> Result<Option<Point>, ToolError> {
    if let Some(wanted) = text_arg(input, target_key) {
        if elements.is_none() {
            *elements = Some(device.elements().await.map_err(fail)?);
        }
        let list = elements.as_deref().unwrap_or_default();
        let hits = ui::find(list, wanted);
        let Some(best) = hits.first() else {
            let named: Vec<String> = list.iter().filter(|e| !e.label.is_empty()).take(25).map(|e| format!("\"{}\"", e.label)).collect();
            return Err(fail(format!(
                "Nothing on screen matches \"{wanted}\". Named elements on screen: {}. Scroll to it, or use x, y from a screenshot.",
                if named.is_empty() { "none".to_string() } else { named.join(", ") }
            )));
        };
        let (cx, cy) = best.center();
        let (x, y) = geometry.to_screen(cx, cy);
        let label = if best.label.is_empty() { best.id.clone().unwrap_or_else(|| best.kind.clone()) } else { best.label.clone() };
        let mut notes = Vec::new();
        if hits.len() > 1 {
            notes.push(format!("{} elements matched \"{wanted}\"; used the best one.", hits.len()));
        }
        if !best.enabled {
            notes.push(format!("\"{label}\" is disabled, so the app may ignore the touch."));
        }
        let short: String = label.chars().take(24).collect();
        return Ok(Some(Point {
            x: f64::from(x),
            y: f64::from(y),
            said: format!("{} \"{label}\" at {x},{y}", best.kind),
            note: (!notes.is_empty()).then(|| notes.join(" ")),
            label: Some(short),
        }));
    }
    match (number_arg(input, x_key)?, number_arg(input, y_key)?) {
        (Some(x), Some(y)) => {
            if !geometry.contains(x, y) {
                return Err(ToolError::InvalidInput(format!(
                    "{x},{y} is off the screen, which is {}×{} in screen coordinates (the screenshot's pixels).",
                    geometry.screen_w, geometry.screen_h
                )));
            }
            Ok(Some(Point { x, y, said: format!("{},{}", x.round(), y.round()), note: None, label: None }))
        }
        (None, None) => Ok(None),
        _ => Err(ToolError::InvalidInput(format!("`{x_key}` and `{y_key}` go together; send both."))),
    }
}

#[async_trait]
impl ToolExecutor for PhoneTouchTool {
    fn name(&self) -> &str {
        "phone_touch"
    }

    fn requires_permission(&self) -> bool {
        true
    }

    fn schema(&self) -> ToolSchema {
        let mut props = common_properties();
        for (key, schema) in [
            ("target", json!({"type": "string", "description": "Touch the element with this text, description or id (from phone_screen). Preferred over x, y."})),
            ("x", json!({"type": "number", "description": "Screen x: a pixel of the phone_screen screenshot."})),
            ("y", json!({"type": "number", "description": "Screen y."})),
            ("taps", json!({"type": "integer", "minimum": 1, "maximum": 3, "description": "2 for a double tap."})),
            ("hold_ms", json!({"type": "integer", "minimum": 1, "maximum": 10000, "description": "Press and hold this long. With to_x/to_y: hold, then drag."})),
            ("to_x", json!({"type": "number", "description": "Swipe or drag to this screen x."})),
            ("to_y", json!({"type": "number", "description": "Swipe or drag to this screen y."})),
            ("to_target", json!({"type": "string", "description": "Swipe or drag onto this element instead of to_x/to_y."})),
            ("duration_ms", json!({"type": "integer", "minimum": 50, "maximum": 5000, "description": "How long a swipe takes. Default 300; short is a fling."})),
            ("scroll", json!({"type": "string", "enum": ["up", "down", "left", "right"], "description": "Scroll the content this way (down shows what is further down), on target or mid-screen."})),
            ("distance", json!({"type": "number", "description": "With scroll: how far, in screen pixels. Default 60% of the screen; at most 80%, since a scroll stays clear of the screen edges (an edge swipe opens the notification shade, goes home or goes back)."})),
            ("pinch", json!({"type": "string", "enum": ["in", "out"], "description": "Two-finger pinch: out zooms in, in zooms out. Around target or x, y; mid-screen otherwise."})),
        ] {
            props.insert(key.into(), schema);
        }
        ToolSchema {
            name: self.name().into(),
            description: "Touch the Android phone's screen. The gesture follows from the arguments: `target` (an element's text, from phone_screen) or `x`, `y` (screenshot pixels) taps; `taps: 2` double-taps; `hold_ms` presses and holds; `to_x`/`to_y` or `to_target` swipes or drags there (with hold_ms: hold, then drag); `scroll: \"down\"` scrolls the content; `pinch: \"out\"` zooms in. `see: true` returns a screenshot after.".into(),
            input_schema: json!({"type": "object", "properties": Value::Object(props)}),
        }
    }

    async fn execute(&self, input: Value, ctx: &ToolContext) -> Result<String, ToolError> {
        ctx.bail_if_cancelled()?;
        let (device, picked) = connect(&input).await?;
        let _activity = Activity::start("phone_touch");
        let geometry = device.geometry().await.map_err(fail)?;
        let mut elements = None;
        let origin = point(&device, &input, &geometry, "target", "x", "y", &mut elements).await?;
        let mid = Point {
            x: f64::from(geometry.screen_w) / 2.0,
            y: f64::from(geometry.screen_h) / 2.0,
            said: "mid-screen".into(),
            note: None,
            label: None,
        };
        let hold = number_arg(&input, "hold_ms")?.map(|ms| Duration::from_millis(ms.clamp(1.0, 10_000.0) as u64));

        let (said, note) = if let Some(direction) = text_arg(&input, "pinch") {
            let out = match direction {
                "out" => true,
                "in" => false,
                other => return Err(ToolError::InvalidInput(format!("`pinch` is \"in\" or \"out\", not \"{other}\""))),
            };
            let at = origin.unwrap_or(mid);
            report_touch(&device, &geometry, at.x, at.y, "pinch", at.label.as_deref());
            device.pinch((at.x, at.y), out).await.map_err(fail)?;
            (format!("Pinched {direction} around {}.", at.said), at.note)
        } else if let Some(direction) = text_arg(&input, "scroll") {
            let at = origin.unwrap_or(mid);
            let along_y = matches!(direction, "up" | "down");
            let span = if along_y { geometry.screen_h } else { geometry.screen_w };
            let (w, h) = (f64::from(geometry.screen_w), f64::from(geometry.screen_h));
            // A scroll never starts or ends on a screen edge: a finger from the
            // top edge pulls the notification shade down (seen live: a long
            // "scroll up" opened it and the next tap landed on it), from the
            // bottom edge it is the home gesture, from a side edge "back".
            let (x_lo, x_hi, y_lo, y_hi) = (w * 0.08, w * 0.92, h * 0.10, h * 0.90);
            let room = if along_y { y_hi - y_lo } else { x_hi - x_lo };
            let distance = number_arg(&input, "distance")?
                .unwrap_or(f64::from(span) * 0.6)
                .clamp(10.0, room);
            let half = distance / 2.0;
            // Centre the stroke on `at`, slid back inside the safe band.
            let at_x = at.x.clamp(x_lo + if along_y { 0.0 } else { half }, x_hi - if along_y { 0.0 } else { half });
            let at_y = at.y.clamp(y_lo + if along_y { half } else { 0.0 }, y_hi - if along_y { half } else { 0.0 });
            let at = Point { x: at_x, y: at_y, ..at };
            // Content moves the way it is asked to; the finger moves against it.
            let (from, to) = match direction {
                "down" => ((at.x, at.y + half), (at.x, at.y - half)),
                "up" => ((at.x, at.y - half), (at.x, at.y + half)),
                "right" => ((at.x + half, at.y), (at.x - half, at.y)),
                "left" => ((at.x - half, at.y), (at.x + half, at.y)),
                other => return Err(ToolError::InvalidInput(format!("`scroll` is up, down, left or right, not \"{other}\""))),
            };
            report_touch(&device, &geometry, from.0, from.1, "scroll", at.label.as_deref());
            device
                .swipe(from, to, ms_arg(&input, "duration_ms", 450, 5_000)?, true, None)
                .await
                .map_err(fail)?;
            (format!("Scrolled {direction} by {} on {}.", distance.round(), at.said), at.note)
        } else if let Some(end) = point(&device, &input, &geometry, "to_target", "to_x", "to_y", &mut elements).await? {
            let start = origin.ok_or_else(|| {
                ToolError::InvalidInput("A swipe needs a start: `target` or `x`, `y`, then `to_x`, `to_y` or `to_target`.".into())
            })?;
            let duration = ms_arg(&input, "duration_ms", 300, 5_000)?.max(Duration::from_millis(50));
            report_touch(&device, &geometry, start.x, start.y, "swipe", start.label.as_deref());
            device.swipe((start.x, start.y), (end.x, end.y), duration, false, hold).await.map_err(fail)?;
            let verb = if hold.is_some() { "Dragged" } else { "Swiped" };
            let note = [start.note, end.note].into_iter().flatten().collect::<Vec<_>>().join(" ");
            (format!("{verb} from {} to {} in {} ms.", start.said, end.said, duration.as_millis()), (!note.is_empty()).then_some(note))
        } else {
            let at = origin.ok_or_else(|| {
                ToolError::InvalidInput(
                    "Say where: `target` (an element's text) or `x`, `y`; or `scroll`, or `pinch`. Nothing was touched.".into(),
                )
            })?;
            let taps = number_arg(&input, "taps")?.map_or(1, |n| n.clamp(1.0, 3.0) as u32);
            report_touch(&device, &geometry, at.x, at.y, if hold.is_some() { "hold" } else { "tap" }, at.label.as_deref());
            device.tap(at.x, at.y, taps, hold).await.map_err(fail)?;
            let verb = match (hold, taps) {
                (Some(h), _) => format!("Held {} ms on", h.as_millis()),
                (None, 2) => "Double-tapped".into(),
                (None, 3) => "Triple-tapped".into(),
                _ => "Tapped".into(),
            };
            (format!("{verb} {}.", at.said), at.note)
        };

        let said = [picked, Some(said), note].into_iter().flatten().collect::<Vec<_>>().join(" ");
        maybe_see(&device, &input, ctx, &said).await
    }
}
