//! The phone toolset: four tools that drive an Android emulator, and the
//! guide that teaches them.
//!
//! - `phone_device`: which phones exist, start and stop, apps, links, logs,
//!   device settings, a shell.
//! - `phone_screen`: look (a screenshot, the elements on screen, a wait).
//! - `phone_touch`: tap, hold, swipe, drag, scroll, pinch.
//! - `phone_keys`: type, press keys.
//! - `phone_guidelines`: how to use the four.
//!
//! Each tool works out what to do from the arguments it was given, the way
//! `terminal` does. There is no `action` field to forget: `{"target":
//! "Save"}` is a tap and `{"scroll": "down"}` a scroll.
//!
//! All five are optional tools (`tool_policy::is_deferrable`, the `phone_`
//! prefix): they wait behind `tool_search`, so they never enter the cached
//! tool list, and switching the phone on or off, or which phone runs, never
//! changes what a provider caches. They exist in a turn only when the user
//! switched Phone control on (Settings → Agent).
//!
//! The engine underneath is [`crate::phone`].

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};

use crate::agent_runtime::api_client::ToolSchema;
use crate::agent_runtime::tool_executor::{ToolContext, ToolError, ToolExecutor, ToolRegistry};
use crate::phone::device::{Device, Geometry, Shot};
use crate::phone::ui::Element;

mod device_tool;
pub mod guide;
mod keys_tool;
mod screen_tool;
mod touch_tool;

pub const TOOL_NAMES: &[&str] = &["phone_guidelines", "phone_device", "phone_screen", "phone_touch", "phone_keys"];

pub fn register(reg: &mut ToolRegistry) {
    reg.register(Arc::new(PhoneGuidelinesTool));
    reg.register(Arc::new(device_tool::PhoneDeviceTool));
    reg.register(Arc::new(screen_tool::PhoneScreenTool));
    reg.register(Arc::new(touch_tool::PhoneTouchTool));
    reg.register(Arc::new(keys_tool::PhoneKeysTool));
}

pub struct PhoneGuidelinesTool;

#[async_trait]
impl ToolExecutor for PhoneGuidelinesTool {
    fn name(&self) -> &str {
        "phone_guidelines"
    }

    fn concurrency_safe(&self) -> bool {
        true
    }

    fn schema(&self) -> ToolSchema {
        ToolSchema {
            name: self.name().into(),
            description: "Load the guide to driving the Android phone (an emulator Aurora runs on this machine): what each phone tool does, the coordinate space, tapping by name, waiting for screens, apps, logs and Flutter. Call it before your first phone interaction in a conversation.".into(),
            input_schema: json!({"type": "object", "properties": {}}),
        }
    }

    async fn execute(&self, _input: Value, _ctx: &ToolContext) -> Result<String, ToolError> {
        Ok(guide::PHONE_GUIDE.to_string())
    }
}

// ── Shared by the four tools ───────────────────────────────────────────────

fn fail(message: impl Into<String>) -> ToolError {
    ToolError::Execution(message.into())
}

/// A string argument, trimmed; blank is absent.
fn text_arg<'a>(input: &'a Value, key: &str) -> Option<&'a str> {
    input.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

/// A number argument. A number sent as a string (`"412"`) is read too: some
/// gateways stringify every argument.
fn number_arg(input: &Value, key: &str) -> Result<Option<f64>, ToolError> {
    match input.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => Ok(n.as_f64()),
        Some(Value::String(s)) => s
            .trim()
            .parse::<f64>()
            .map(Some)
            .map_err(|_| ToolError::InvalidInput(format!("`{key}` must be a number; you sent \"{s}\""))),
        Some(other) => Err(ToolError::InvalidInput(format!("`{key}` must be a number; you sent {other}"))),
    }
}

/// A true/false argument (`"true"` read as true).
fn flag_arg(input: &Value, key: &str) -> bool {
    match input.get(key) {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => s.eq_ignore_ascii_case("true"),
        _ => false,
    }
}

/// A millisecond argument, clamped.
fn ms_arg(input: &Value, key: &str, default: u64, max: u64) -> Result<Duration, ToolError> {
    Ok(Duration::from_millis(
        number_arg(input, key)?.map_or(default, |v| v.max(0.0) as u64).min(max),
    ))
}

/// The phone a call acts on, connected, plus a note when it was a guess.
/// Shows the Phone tab, so the person watching sees what the agent does.
async fn connect(input: &Value) -> Result<(Device, Option<String>), ToolError> {
    let connected = crate::phone::manager::device(text_arg(input, "device")).await.map_err(fail)?;
    crate::phone::events::open_panel();
    Ok(connected)
}

/// "The agent is using the phone" for the length of one tool call. The
/// `false` half is sent on drop, so an error or a cancel still ends it.
struct Activity(&'static str);

impl Activity {
    fn start(tool: &'static str) -> Self {
        crate::phone::events::agent_activity(tool, true);
        Self(tool)
    }
}

impl Drop for Activity {
    fn drop(&mut self) {
        crate::phone::events::agent_activity(self.0, false);
    }
}

/// Tell the panel where a touch landed (screen coordinates → fractions).
fn report_touch(device: &Device, geometry: &Geometry, x: f64, y: f64, gesture: &str, label: Option<&str>) {
    crate::phone::events::agent_touch(crate::phone::events::AgentTouch {
        serial: &device.emulator.serial,
        x: (x / f64::from(geometry.screen_w)).clamp(0.0, 1.0),
        y: (y / f64::from(geometry.screen_h)).clamp(0.0, 1.0),
        gesture,
        label,
    });
}

/// "Pixel9_API36 (emulator-5554)".
fn phone_name(device: &Device) -> String {
    format!("{} ({})", device.emulator.avd_name, device.emulator.serial)
}

/// One element as a line the model can act on: kind, label, centre in
/// screen coordinates, and what is unusual about it.
fn element_line(index: usize, element: &Element, geometry: &Geometry) -> String {
    let (cx, cy) = element.center();
    let (x, y) = geometry.to_screen(cx, cy);
    let mut flags = Vec::new();
    if !element.enabled {
        flags.push("disabled".to_string());
    }
    if element.focused {
        flags.push("focused".into());
    }
    if let Some(checked) = element.checked {
        flags.push(if checked { "on" } else { "off" }.into());
    }
    if element.selected {
        flags.push("selected".into());
    }
    if element.scrollable {
        flags.push("scrolls".into());
    }
    if element.long_clickable && !element.clickable {
        flags.push("hold".into());
    }
    let id = element.id.as_deref().map(|id| format!(" id={id}")).unwrap_or_default();
    let label = if element.label.is_empty() {
        String::new()
    } else {
        let short: String = element.label.chars().take(80).collect();
        format!(" \"{short}{}\"", if element.label.chars().count() > 80 { "…" } else { "" })
    };
    let flags = if flags.is_empty() { String::new() } else { format!(" [{}]", flags.join(", ")) };
    format!("{index}. {}{label} @ {x},{y}{id}{flags}", element.kind)
}

/// At most this many elements in one result.
const MAX_ELEMENTS: usize = 80;

fn element_block(elements: &[&Element], geometry: &Geometry, heading: &str) -> String {
    let mut lines = vec![format!("{heading} ({}):", elements.len())];
    for (i, element) in elements.iter().take(MAX_ELEMENTS).enumerate() {
        lines.push(element_line(i + 1, element, geometry));
    }
    if elements.len() > MAX_ELEMENTS {
        lines.push(format!("…and {} more; use \"find\" to narrow.", elements.len() - MAX_ELEMENTS));
    }
    lines.join("\n")
}

/// Write the picture beside the conversation, like browser screenshots.
fn save_shot(ctx: &ToolContext, jpeg: &[u8]) -> Result<String, String> {
    let dir = ctx.screenshots_dir().ok_or("this conversation has no folder on disk")?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    let file = dir.join(format!("phone-{}.jpg", uuid::Uuid::new_v4()));
    std::fs::write(&file, jpeg).map_err(|e| format!("could not write {}: {e}", file.display()))?;
    Ok(file.to_string_lossy().to_string())
}

/// A screenshot as a tool result: the `<aurora_image>` marker every
/// provider adapter turns into a picture, then a caption that names the
/// phone, the app in front and the coordinate space.
async fn picture(device: &Device, shot: Shot, ctx: &ToolContext, tail: &str) -> String {
    use base64::Engine;
    let geometry = shot.geometry;
    let (jpeg, w, h) = crate::api::aurora_image::encode_for_vision(shot.png);
    let (media_type, w, h) = if w == 0 { ("image/png", geometry.screen_w, geometry.screen_h) } else { ("image/jpeg", w, h) };
    let (src, saved) = match save_shot(ctx, &jpeg) {
        Ok(path) => (format!(" src=\"{}\"", crate::api::aurora_image::escape_attr(&path)), format!("\nSaved to {path}")),
        Err(reason) => (String::new(), format!("\nNot saved to disk: {reason}")),
    };
    let app = device.foreground().await.map(|a| format!(" · {a}")).unwrap_or_default();
    let turned = if shot.rotation % 2 == 1 { " · turned sideways" } else { "" };
    format!(
        "<aurora_image media_type=\"{media_type}\" width=\"{w}\" height=\"{h}\"{src}>{b64}</aurora_image>\n{name}{app}{turned} · screen {sw}×{sh} (x, y for phone_touch are these pixels){saved}{tail}",
        b64 = base64::engine::general_purpose::STANDARD.encode(&jpeg),
        name = phone_name(device),
        sw = geometry.screen_w,
        sh = geometry.screen_h,
    )
}

/// After an action: either a screenshot once the screen settles (`see`), or
/// nothing.
async fn maybe_see(device: &Device, input: &Value, ctx: &ToolContext, said: &str) -> Result<String, ToolError> {
    if !flag_arg(input, "see") {
        return Ok(said.to_string());
    }
    tokio::time::sleep(ms_arg(input, "settle_ms", 400, 5_000)?).await;
    let shot = device.screenshot().await.map_err(fail)?;
    Ok(picture(device, shot, ctx, &format!("\n\n{said}")).await)
}

/// The `see` / `settle_ms` / `device` properties every acting tool shares.
fn common_properties() -> serde_json::Map<String, Value> {
    let mut props = serde_json::Map::new();
    props.insert("see".into(), json!({"type": "boolean", "description": "Return a screenshot after the screen settles."}));
    props.insert("settle_ms".into(), json!({"type": "integer", "minimum": 0, "maximum": 5000, "description": "With see: how long to wait first. Default 400."}));
    props.insert("device".into(), json!({"type": "string", "description": "Which running phone (name or serial). Default: the current one."}));
    props
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Drives a REAL running phone through the real tools and prints what each
    /// returned (pictures shortened). Touches the phone: run it only when the
    /// user said so. `AURORA_PHONE_STEPS` is a JSON list of
    /// `[tool, arguments]` pairs; `AURORA_PHONE_SHOTS` a folder for pictures.
    /// `cargo test --lib tools::phone::tests::live_drive -- --ignored --nocapture`
    #[tokio::test]
    #[ignore]
    async fn live_drive() {
        let steps: Vec<(String, Value)> =
            serde_json::from_str(&std::env::var("AURORA_PHONE_STEPS").unwrap_or_else(|_| "[[\"phone_device\", {}]]".into()))
                .expect("AURORA_PHONE_STEPS is a JSON list of [tool, args]");
        let shots = std::env::var("AURORA_PHONE_SHOTS").map(std::path::PathBuf::from).ok();
        let ctx = ToolContext {
            workspace_access: Default::default(),
            turn_id: "live".into(),
            tool_call_id: "live".into(),
            thread_id: "live".into(),
            workspace_root: None,
            cancel_token: tokio_util::sync::CancellationToken::new(),
            spill_dir: shots.map(|dir| dir.join("tool-results")),
        };
        let mut reg = ToolRegistry::new();
        register(&mut reg);
        for (tool, args) in steps {
            let started = std::time::Instant::now();
            let result = reg.get(&tool).expect("tool").execute(args.clone(), &ctx).await;
            let shown = match &result {
                Ok(text) => match (text.find("\">"), text.find("</aurora_image>")) {
                    (Some(open), Some(close)) if open < close => format!("{}[picture]{}", &text[..open + 2], &text[close..]),
                    _ => text.clone(),
                },
                Err(error) => format!("ERROR: {error}"),
            };
            eprintln!("\n=== {tool} {args} ({:.2} s)\n{shown}", started.elapsed().as_secs_f32());
        }
    }

    #[test]
    fn numbers_arrive_as_numbers_or_strings_and_nonsense_is_named() {
        let input = json!({"x": 12.5, "y": "300", "z": "left", "w": true});
        assert_eq!(number_arg(&input, "x").unwrap(), Some(12.5));
        assert_eq!(number_arg(&input, "y").unwrap(), Some(300.0));
        assert_eq!(number_arg(&input, "missing").unwrap(), None);
        let err = number_arg(&input, "z").unwrap_err().to_string();
        assert!(err.contains("\"left\""), "{err}");
        assert!(number_arg(&input, "w").is_err());
    }

    #[test]
    fn an_element_line_is_in_screen_coordinates_and_says_what_is_unusual() {
        let geometry = Geometry::new((1080, 2424), 0);
        let element = Element {
            label: "Place order".into(),
            id: Some("place".into()),
            kind: "button".into(),
            bounds: [40, 2300, 1040, 2400],
            clickable: true,
            long_clickable: false,
            scrollable: false,
            editable: false,
            enabled: false,
            focused: false,
            checked: None,
            selected: false,
        };
        // In the picture the model sees: 1568 px on its long edge (`aurora_image::MAX_EDGE`).
        assert_eq!(element_line(3, &element, &geometry), "3. button \"Place order\" @ 350,1520 id=place [disabled]");
    }

    #[test]
    fn the_roster_names_match_the_executors() {
        let mut reg = ToolRegistry::new();
        register(&mut reg);
        let mut names = reg.names();
        names.sort();
        let mut expected: Vec<String> = TOOL_NAMES.iter().map(|s| s.to_string()).collect();
        expected.sort();
        assert_eq!(names, expected);
        for name in TOOL_NAMES {
            assert!(name.starts_with("phone_"), "{name} must carry the prefix the turn policy defers and gates on");
            let schema = reg.get(name).unwrap().schema();
            assert_eq!(schema.name, *name);
            assert_eq!(schema.input_schema["type"], "object");
        }
    }
}
