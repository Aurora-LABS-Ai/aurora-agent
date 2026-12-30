//! `phone_device`: the phone itself. One action per call, read from which
//! argument is present; `{}` lists.

use std::path::PathBuf;
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};

use super::{connect, fail, flag_arg, number_arg, phone_name, text_arg};
use crate::agent_runtime::api_client::ToolSchema;
use crate::agent_runtime::tool_executor::{ToolContext, ToolError, ToolExecutor};
use crate::phone::{launch, manager, running, sdk};

/// The arguments that are actions. Exactly one per call (or none: list).
const ACTIONS: &[&str] = &[
    "start", "stop", "device", "apps", "install", "open", "close", "clear", "url", "logs", "rotate", "dark",
    "battery", "location", "shell", "adb",
];

/// Shell output past this is cut, with a note.
const MAX_OUTPUT: usize = 12_000;

pub struct PhoneDeviceTool;

#[async_trait]
impl ToolExecutor for PhoneDeviceTool {
    fn name(&self) -> &str {
        "phone_device"
    }

    fn requires_permission(&self) -> bool {
        true
    }

    fn schema(&self) -> ToolSchema {
        ToolSchema {
            name: self.name().into(),
            description: "Manage the Android phone (emulators on this machine). One action per call: `{}` lists the virtual phones, which run, which is current, the adb path, and anything missing from the Android setup; `start` (\"default\" or a phone name) starts one with no window and waits for boot; `stop` (\"current\" or a name) stops one; `device` makes a running phone current; `apps` lists installed apps; `install` an APK path; `open` / `close` / `clear` an app by package; `url` opens a link or deep link; `logs` reads recent log lines (\"all\", or a word to filter by); `rotate`, `dark`, `battery`, `location` change the phone for testing; `shell` runs a command on the phone; `adb` runs any adb command for this phone (reverse, push, pull, forward, emu) when nothing else covers it.".into(),
            input_schema: json!({"type": "object", "properties": {
                "start": {"type": "string", "description": "\"default\" for the default phone, or a phone's name from the list."},
                "cold_boot": {"type": "boolean", "description": "With start: boot from scratch, not the saved state."},
                "stop": {"type": "string", "description": "\"current\" for the current phone, or a running phone's name."},
                "device": {"type": "string", "description": "Make this running phone (name or serial) the current one."},
                "apps": {"type": "boolean", "description": "List installed apps (not the system's)."},
                "install": {"type": "string", "description": "Install or update this APK (path relative to the project)."},
                "open": {"type": "string", "description": "Launch an app: a package, or package/activity."},
                "close": {"type": "string", "description": "Force-stop an app by package."},
                "clear": {"type": "string", "description": "Wipe an app's data by package (signs the user out)."},
                "url": {"type": "string", "description": "Open a link, or an app's deep link."},
                "logs": {"type": "string", "description": "\"all\" for recent log lines, or a word: only lines containing it (flutter, an error, a tag)."},
                "lines": {"type": "integer", "minimum": 1, "maximum": 500, "description": "With logs: how many. Default 80."},
                "rotate": {"type": "string", "enum": ["portrait", "landscape", "auto"]},
                "dark": {"type": "boolean", "description": "Turn the phone's dark theme on or off."},
                "battery": {"type": "string", "description": "Pretend the battery is at this percent (\"15\"); \"reset\" ends it."},
                "location": {"type": "object", "properties": {"lat": {"type": "number"}, "lng": {"type": "number"}}, "description": "Set the GPS position."},
                "shell": {"type": "string", "description": "Run this ON the phone (adb shell) and return its output."},
                "adb": {"type": "string", "description": "Run any adb command for this phone, on the computer side: `reverse tcp:8080 tcp:8080` (the phone reaches your localhost server), `push a.png /sdcard/`, `pull …`, `forward …`, `emu …`. The escape hatch for anything the other actions do not cover."}
            }}),
        }
    }

    async fn execute(&self, input: Value, ctx: &ToolContext) -> Result<String, ToolError> {
        ctx.bail_if_cancelled()?;
        match asked_actions(&input).as_slice() {
            [] => list().await,
            [action] => act(action, &input, ctx).await,
            many => Err(ToolError::InvalidInput(format!(
                "One action per call; this one has {}. Send them as separate calls.",
                many.join(", ")
            ))),
        }
    }
}

/// The actions a call asks for. Absent, null or `false` asks for nothing,
/// except `dark: false`, which is a real request (turn it off).
fn asked_actions(input: &Value) -> Vec<&'static str> {
    ACTIONS
        .iter()
        .copied()
        .filter(|key| match input.get(*key) {
            None | Some(Value::Null) => false,
            Some(Value::Bool(false)) => *key == "dark",
            Some(_) => true,
        })
        .collect()
}

async fn list() -> Result<String, ToolError> {
    let report = tokio::task::spawn_blocking(sdk::setup_report).await.map_err(|e| fail(e.to_string()))?;
    let adb = report.adb.as_deref().map(PathBuf::from);
    let running = running::list_all(adb.as_deref()).await;
    let current = manager::current_serial();
    let mut lines = Vec::new();
    if report.phones.is_empty() {
        lines.push("No virtual phones are set up on this machine.".to_string());
    } else {
        lines.push("Phones on this machine:".to_string());
        for phone in &report.phones {
            let size = match (phone.width, phone.height) {
                (Some(w), Some(h)) => format!(" {w}×{h}"),
                _ => String::new(),
            };
            let shown = if phone.display_name != phone.name { format!(" \"{}\"", phone.display_name) } else { String::new() };
            let state = match running.iter().find(|e| e.avd_name == phone.name) {
                Some(e) => {
                    let is_current = current.as_deref() == Some(e.serial.as_str());
                    let channel = if e.grpc_port.is_some() { "" } else { ", adb only: no control channel" };
                    format!(" · RUNNING as {}{}{channel}", e.serial, if is_current { ", current" } else { "" })
                }
                None if !phone.runnable => " · its files are missing; cannot start".into(),
                None => String::new(),
            };
            let target = phone.target.as_deref().map(|t| format!(" {t}")).unwrap_or_default();
            lines.push(format!("- {}{shown} ({}{size}{target}){state}", phone.name, phone.kind));
        }
    }
    for e in running.iter().filter(|e| !report.phones.iter().any(|p| p.name == e.avd_name)) {
        lines.push(format!("- {} · RUNNING as {} (not in this machine's phone list)", e.avd_name, e.serial));
    }
    let default = crate::phone::config::load().default_phone;
    if !default.is_empty() {
        lines.push(format!("Default phone: {default}."));
    }
    if let Some(adb) = &report.adb {
        // So a shell command can use adb on a machine whose PATH lacks it.
        lines.push(format!("adb: {adb} (for anything else: phone_device {{\"adb\": \"…\"}}, or run it from the shell)."));
    }
    if report.missing.is_empty() {
        lines.push(format!("Android SDK: {}.", report.sdk_root.unwrap_or_default()));
    } else {
        lines.push("Missing from the Android setup (tell the user):".into());
        for missing in &report.missing {
            lines.push(format!("- {}: {}", missing.title, missing.fix));
        }
    }
    Ok(lines.join("\n"))
}

async fn act(action: &str, input: &Value, ctx: &ToolContext) -> Result<String, ToolError> {
    match action {
        "start" => start(input, ctx).await,
        "stop" => stop(input).await,
        _ => {
            // Every other action works on a running phone. `device` on its
            // own is the choice of one; elsewhere it names the target.
            let (device, picked) = connect(input).await?;
            let mut out = run(action, input, ctx, &device).await?;
            if let Some(picked) = picked {
                out = format!("{picked}\n{out}");
            }
            Ok(out)
        }
    }
}

async fn start(input: &Value, ctx: &ToolContext) -> Result<String, ToolError> {
    let (sdk, _) = manager::sdk_with_adb().map_err(fail)?;
    let phones = crate::phone::avd::list();
    let name = match input.get("start") {
        // `"default"` (or `true`, from a model that guessed a boolean) is the
        // default phone; any other text names one.
        Some(Value::String(name)) if !name.trim().is_empty() && !name.trim().eq_ignore_ascii_case("default") => {
            let name = name.trim();
            phones
                .iter()
                .find(|p| p.name.eq_ignore_ascii_case(name) || p.display_name.eq_ignore_ascii_case(name))
                .map(|p| p.name.clone())
                .ok_or_else(|| {
                    fail(format!(
                        "No phone called `{name}` is set up. Phones: {}.",
                        phones.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ")
                    ))
                })?
        }
        _ => {
            let default = crate::phone::config::load().default_phone;
            phones
                .iter()
                .find(|p| !default.is_empty() && p.name == default && p.runnable)
                .or_else(|| phones.iter().find(|p| p.runnable && p.kind == "phone"))
                .or_else(|| phones.iter().find(|p| p.runnable))
                .map(|p| p.name.clone())
                .ok_or_else(|| fail("No virtual phone is set up. Ask the user to create one: Android Studio → Device Manager → Create Virtual Device."))?
        }
    };
    let started = std::time::Instant::now();
    let boot = if flag_arg(input, "cold_boot") { launch::Boot::Cold } else { launch::Boot::Quick };
    let options = launch::StartOptions { boot };
    let emulator = launch::start(&sdk, &name, options, &ctx.cancel_token).await.map_err(fail)?;
    manager::choose(&emulator.serial);
    crate::phone::events::phones_changed();
    crate::phone::events::open_panel();
    let channel = if emulator.grpc_port.is_some() {
        ""
    } else {
        " It was already running without its control channel, so it is driven through adb: slower, no pinch, plain-ASCII typing only."
    };
    Ok(format!(
        "{} is running as {} ({:.0} s) and is now the current phone.{channel} Look at it with phone_screen {{}}.",
        name,
        emulator.serial,
        started.elapsed().as_secs_f32()
    ))
}

async fn stop(input: &Value) -> Result<String, ToolError> {
    let (sdk, adb) = manager::sdk_with_adb().map_err(fail)?;
    let running = running::list_all(Some(&adb)).await;
    let wanted = match input.get("stop") {
        Some(Value::String(name)) if !name.trim().is_empty() && !name.trim().eq_ignore_ascii_case("current") => {
            Some(name.trim())
        }
        _ => None,
    };
    let (emulator, _) = manager::pick(&running, wanted, manager::current_serial().as_deref()).map_err(fail)?;
    manager::forget(&emulator.serial);
    launch::stop(&sdk, &emulator).await.map_err(fail)?;
    crate::phone::events::phones_changed();
    Ok(format!("Stopped {} ({}).", emulator.avd_name, emulator.serial))
}

fn cap(text: &str) -> String {
    let text = text.trim_end();
    if text.len() <= MAX_OUTPUT {
        return text.to_string();
    }
    let mut cut = MAX_OUTPUT;
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}\n… cut at {MAX_OUTPUT} characters of {}", &text[..cut], text.len())
}

/// Split an `adb` argument line into words, honouring "double" and 'single'
/// quotes, so a path with spaces stays one argument. No shell is involved:
/// each word goes to adb as it is.
fn split_args(line: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut started = false;
    for c in line.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => current.push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                started = true;
            }
            (None, c) if c.is_whitespace() => {
                if started {
                    words.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            (None, c) => {
                current.push(c);
                started = true;
            }
        }
    }
    if quote.is_some() {
        return Err("a quote in the `adb` command is not closed".into());
    }
    if started {
        words.push(current);
    }
    Ok(words)
}

/// A package name argument, checked so it cannot carry a second command.
fn package(input: &Value, key: &str) -> Result<String, ToolError> {
    let value = text_arg(input, key).ok_or_else(|| ToolError::InvalidInput(format!("`{key}` needs a package name.")))?;
    let ok = value.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '/' | '$'));
    if !ok || value.starts_with('.') {
        return Err(ToolError::InvalidInput(format!("`{value}` is not a package name (like com.example.app).")));
    }
    Ok(value.to_string())
}

async fn run(action: &str, input: &Value, ctx: &ToolContext, device: &crate::phone::device::Device) -> Result<String, ToolError> {
    let adb = &device.adb;
    let short = Duration::from_secs(20);
    match action {
        "device" => Ok(format!("{} is now the current phone.", phone_name(device))),
        "apps" => {
            let out = adb.shell("pm list packages -3", short).await.map_err(fail)?;
            let mut apps: Vec<&str> = out.lines().filter_map(|l| l.trim().strip_prefix("package:")).collect();
            apps.sort_unstable();
            Ok(if apps.is_empty() {
                "No apps are installed besides the system's.".into()
            } else {
                format!("Installed apps ({}):\n{}", apps.len(), apps.join("\n"))
            })
        }
        "install" => {
            let raw = text_arg(input, "install").unwrap_or_default();
            let path = PathBuf::from(raw);
            let path = if path.is_absolute() {
                path
            } else {
                ctx.workspace_root.as_ref().map_or(path.clone(), |root| root.join(&path))
            };
            if !path.is_file() {
                return Err(fail(format!("No file at {}.", path.display())));
            }
            let shown = path.to_string_lossy().to_string();
            let out = adb
                .run(&["install", "-r", "-t", &shown], Duration::from_secs(300))
                .await
                .map_err(fail)?;
            let printed = format!("{}{}", out.text(), out.stderr);
            if out.success && printed.contains("Success") {
                Ok(format!("Installed {}.", path.display()))
            } else {
                Err(fail(format!("The install failed: {}", printed.trim())))
            }
        }
        "open" => {
            let target = package(input, "open")?;
            let command = if target.contains('/') {
                format!("am start -n {target}")
            } else {
                format!("monkey -p {target} -c android.intent.category.LAUNCHER 1")
            };
            let out = adb.shell_any(&command, short).await.map_err(fail)?;
            let printed = format!("{}{}", out.text(), out.stderr);
            if printed.contains("No activities found") || printed.contains("Error") || printed.contains("aborted") {
                return Err(fail(format!("{target} did not open: {}", printed.trim())));
            }
            // The launch command printing no error is not the app being in
            // front: on a live phone it answered in 0.08 s, this said
            // "Opened", and the home screen was still showing 15 s later
            // (2026-11-24). So the screen is asked, and the answer reported.
            let app = target.split('/').next().unwrap_or(&target).to_string();
            let deadline = std::time::Instant::now() + Duration::from_secs(4);
            loop {
                let front = device.foreground().await;
                if front.as_deref().is_some_and(|f| f.split('/').next() == Some(app.as_str())) {
                    return Ok(format!("Opened {target}."));
                }
                if std::time::Instant::now() >= deadline {
                    let front = front.unwrap_or_else(|| "something Aurora could not read".into());
                    return Ok(format!(
                        "Asked the phone to open {target}, but {front} is in front. Look with phone_screen {{}}: a dialog may be covering it, or the app closed again."
                    ));
                }
                tokio::time::sleep(Duration::from_millis(300)).await;
            }
        }
        "close" => {
            let target = package(input, "close")?;
            adb.shell(&format!("am force-stop {target}"), short).await.map_err(fail)?;
            Ok(format!("Force-stopped {target}."))
        }
        "clear" => {
            let target = package(input, "clear")?;
            let out = adb.shell(&format!("pm clear {target}"), short).await.map_err(fail)?;
            Ok(format!("Wiped the data of {target}: {}", out.trim()))
        }
        "url" => {
            let url = text_arg(input, "url").unwrap_or_default();
            device.open_url(url).await.map_err(fail)?;
            Ok(format!("Opened {url}."))
        }
        "logs" => {
            let lines = number_arg(input, "lines")?.map_or(80, |n| n.clamp(1.0, 500.0) as usize);
            let filter = match input.get("logs") {
                Some(Value::String(word)) if !word.trim().is_empty() && !word.trim().eq_ignore_ascii_case("all") => {
                    Some(word.trim().to_lowercase())
                }
                _ => None,
            };
            let out = adb.run(&["logcat", "-d", "-v", "time", "-t", "3000"], Duration::from_secs(30)).await.map_err(fail)?;
            let text = out.text();
            let kept: Vec<&str> = text
                .lines()
                .filter(|l| filter.as_deref().is_none_or(|word| l.to_lowercase().contains(word)))
                .collect();
            let shown = &kept[kept.len().saturating_sub(lines)..];
            Ok(if shown.is_empty() {
                format!("No recent log lines{}.", filter.map(|w| format!(" contain \"{w}\"")).unwrap_or_default())
            } else {
                cap(&format!("Last {} log lines{}:\n{}", shown.len(), filter.map(|w| format!(" containing \"{w}\"")).unwrap_or_default(), shown.join("\n")))
            })
        }
        "rotate" => {
            // Portrait and landscape turn the virtual device itself (the
            // picture, touch and Android's display all follow); changing only
            // Android's setting left the picture upright with sideways content.
            match text_arg(input, "rotate") {
                Some("portrait") => device.rotate_to(0).await.map_err(fail)?,
                Some("landscape") => device.rotate_to(1).await.map_err(fail)?,
                Some("auto") => {
                    adb.shell("settings put system accelerometer_rotation 1", short).await.map_err(fail)?;
                }
                _ => return Err(ToolError::InvalidInput("`rotate` is portrait, landscape or auto.".into())),
            }
            Ok(format!("Rotation set to {}.", text_arg(input, "rotate").unwrap_or_default()))
        }
        "dark" => {
            let on = flag_arg(input, "dark");
            adb.shell(&format!("cmd uimode night {}", if on { "yes" } else { "no" }), short).await.map_err(fail)?;
            Ok(format!(
                "Dark theme {}. An app that read the theme at start may need reopening to follow.",
                if on { "on" } else { "off" }
            ))
        }
        "battery" => {
            let command = match input.get("battery") {
                Some(Value::String(s)) if s.eq_ignore_ascii_case("reset") => "dumpsys battery reset".to_string(),
                _ => {
                    let level = number_arg(input, "battery")?.unwrap_or(100.0).clamp(0.0, 100.0) as u32;
                    format!("dumpsys battery unplug && dumpsys battery set level {level}")
                }
            };
            adb.shell(&command, short).await.map_err(fail)?;
            Ok(format!("Battery: {command}."))
        }
        "location" => {
            let place = input.get("location").cloned().unwrap_or_default();
            let lat = number_arg(&place, "lat")?;
            let lng = number_arg(&place, "lng")?;
            let (Some(lat), Some(lng)) = (lat, lng) else {
                return Err(ToolError::InvalidInput("`location` needs {\"lat\": …, \"lng\": …}.".into()));
            };
            // The console wants longitude first.
            let out = adb
                .run(&["emu", "geo", "fix", &lng.to_string(), &lat.to_string()], short)
                .await
                .map_err(fail)?;
            if out.success {
                Ok(format!("GPS set to {lat}, {lng}."))
            } else {
                Err(fail(format!("The location was not set: {}", out.stderr)))
            }
        }
        "adb" => {
            let line = text_arg(input, "adb").unwrap_or_default();
            let words = split_args(line).map_err(ToolError::InvalidInput)?;
            // The serial is Aurora's to set: a second `-s` would aim at
            // another device than the one this call says it acts on.
            let words: Vec<&str> = words.iter().map(String::as_str).skip_while(|w| *w == "adb").collect();
            if words.first().is_some_and(|w| *w == "-s" || *w == "-d" || *w == "-e") {
                return Err(ToolError::InvalidInput(
                    "Leave out -s/-d/-e: this runs on the current phone. Pass \"device\" to choose another.".into(),
                ));
            }
            if words.is_empty() {
                return Err(ToolError::InvalidInput("`adb` needs a command, like \"reverse tcp:8080 tcp:8080\".".into()));
            }
            let out = adb.run(&words, Duration::from_secs(120)).await.map_err(fail)?;
            let printed = format!("{}{}", out.text(), if out.stderr.is_empty() { String::new() } else { format!("\n{}", out.stderr) });
            let status = if out.success { "" } else { " (it reported a failure)" };
            Ok(cap(&format!("$ adb -s {} {line}{status}\n{}", adb.serial(), printed.trim_end())))
        }
        "shell" => {
            let command = text_arg(input, "shell").unwrap_or_default();
            let out = adb.shell_any(command, Duration::from_secs(60)).await.map_err(fail)?;
            let printed = format!("{}{}", out.text(), if out.stderr.is_empty() { String::new() } else { format!("\n{}", out.stderr) });
            let status = if out.success { "" } else { " (it reported a failure)" };
            Ok(cap(&format!("$ {command}{status}\n{}", printed.trim_end())))
        }
        other => Err(ToolError::InvalidInput(format!("`{other}` is not a phone_device action."))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each action is one JSON type in the schema (gateways mangle unions;
    /// `tools::tests::no_tool_parameter_declares_a_union_type`), so a model
    /// that still sends `true` must be read the same as the word.
    #[tokio::test]
    async fn the_words_and_a_guessed_true_mean_the_same() {
        let ctx = ToolContext {
            workspace_access: Default::default(),
            turn_id: "t".into(),
            tool_call_id: "c".into(),
            thread_id: "s".into(),
            workspace_root: None,
            cancel_token: tokio_util::sync::CancellationToken::new(),
            spill_dir: None,
        };
        let tool = PhoneDeviceTool;
        let both = tool.execute(json!({"logs": "all", "stop": "current"}), &ctx).await.unwrap_err().to_string();
        assert!(both.contains("One action per call"), "{both}");
        assert!(both.contains("stop, logs"), "{both}");
        assert_eq!(asked_actions(&json!({"apps": false, "dark": false})), ["dark"], "dark: false is a request");
        assert_eq!(asked_actions(&json!({"start": true})), ["start"], "a guessed true still starts");
        assert!(asked_actions(&json!({"cold_boot": true, "lines": 5})).is_empty(), "options are not actions");
    }

    #[test]
    fn adb_words_keep_quoted_paths_whole() {
        assert_eq!(split_args("reverse tcp:8080 tcp:8080").unwrap(), ["reverse", "tcp:8080", "tcp:8080"]);
        assert_eq!(
            split_args(r#"push "C:\My Files\a.png" /sdcard/"#).unwrap(),
            ["push", r"C:\My Files\a.png", "/sdcard/"]
        );
        assert_eq!(split_args("emu geo fix '' 1").unwrap(), ["emu", "geo", "fix", "", "1"]);
        assert!(split_args("push \"open").is_err());
    }

    #[test]
    fn a_package_cannot_smuggle_a_second_command() {
        assert_eq!(package(&json!({"open": "com.app/.Main"}), "open").unwrap(), "com.app/.Main");
        assert!(package(&json!({"open": "com.app; rm -rf /"}), "open").is_err());
        assert!(package(&json!({"open": ""}), "open").is_err());
    }

    #[test]
    fn long_output_is_cut_with_a_note() {
        let long = "é".repeat(MAX_OUTPUT);
        let cut = cap(&long);
        assert!(cut.ends_with(&format!("of {}", long.len())), "the note says how much there was");
    }
}
