//! The engine's own `browser_*` tools, through its own registry, on this
//! browser (`--agent`): two conversations at once, pages nobody draws.
use super::address;
use crate::agent::{Ask, NativeBrowser};
use aurora_lib::native::{ToolContext, ToolRegistry};
use aurora_lib::tools::register_builtin_tools;
use aurora_lib::tools::shell_editor_todo::NoopIdeEventSink;
use serde_json::{json, Value};
use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

pub(super) struct Run {
    tools: ToolRegistry,
    /// The project folder uploads and downloads stay inside.
    root: std::path::PathBuf,
    log: String,
}

impl Run {
    pub(super) async fn call(&self, conversation: &str, tool: &str, input: Value) -> String {
        let context = ToolContext {
            turn_id: "lab".into(),
            tool_call_id: tool.into(),
            thread_id: conversation.into(),
            workspace_root: Some(self.root.clone()),
            workspace_access: Default::default(),
            cancel_token: Default::default(),
            spill_dir: None,
        };
        let started = std::time::Instant::now();
        trace(&self.root, format!("-> {conversation} {tool} {input}"));
        let answer = match self.tools.get(tool) {
            Some(tool) => tool.execute(input, &context).await.unwrap_or_else(|e| format!("ERROR {e}")),
            None => format!("ERROR no tool {tool}"),
        };
        let ms = started.elapsed().as_millis();
        let said = if ms > 5_000 { answer.chars().take(150).collect() } else { String::new() };
        trace(&self.root, format!("<- {conversation} {tool} {ms} ms {said}"));
        answer
    }

    /// PASS when the answer holds every `wanted` and none of `unwanted`.
    pub(super) fn check(&mut self, what: &str, answer: &str, wanted: &[&str], unwanted: &[&str]) {
        let passed = wanted.iter().all(|w| answer.contains(w)) && !unwanted.iter().any(|w| answer.contains(w));
        // A screenshot's bytes would drown the report.
        let text = answer.rsplit("</aurora_image>").next().unwrap_or(answer);
        let shown: String = text.chars().take(if passed { 90 } else { 600 }).collect();
        let line = format!("{} {what}: {}", if passed { "PASS" } else { "FAIL" }, shown.replace('\n', " | "));
        // The report is written at the end; a run that hangs first still says
        // what had already failed.
        if !passed {
            trace(&self.root, line.clone());
        }
        let _ = writeln!(self.log, "{line}");
    }
}

/// The colours down the middle of a screenshot answer, each named once in a row.
fn bands(answer: &str) -> Result<Vec<String>, String> {
    use base64::Engine as _;
    let body = answer.split_once("<aurora_image").and_then(|(_, rest)| rest.split_once('>')).ok_or("no picture")?.1;
    let body = body.split("</aurora_image>").next().unwrap_or(body);
    let bytes = base64::engine::general_purpose::STANDARD.decode(body.trim()).map_err(|e| e.to_string())?;
    let picture = image::load_from_memory(&bytes).map_err(|e| e.to_string())?.to_rgb8();
    let mut names: Vec<String> = Vec::new();
    for y in 0..picture.height() {
        let [r, g, b] = picture.get_pixel(picture.width() / 2, y).0;
        let on = |part: u8| part > 160;
        let off = |part: u8| part < 40;
        // Between two bands the JPEG mixes them: that is no band.
        let name = match (r, g, b) {
            _ if off(r) && off(g) && off(b) => "black",
            _ if on(r) && on(g) && b > 235 => "white",
            _ if on(r) && off(g) && off(b) => "red",
            _ if off(r) && on(g) && off(b) => "green",
            _ if off(r) && off(g) && on(b) => "blue",
            _ if on(r) && on(g) && off(b) => "yellow",
            _ if off(r) && on(g) && on(b) => "cyan",
            _ if (90..150).contains(&r) && off(g) && (90..150).contains(&b) => "purple",
            _ => continue,
        };
        if names.last().is_none_or(|last| last != name) {
            names.push(name.into());
        }
    }
    Ok(names)
}

async fn steps(run: &mut Run, data: &Path) {
    let url = |name: &str| address(&data.join(name));
    let (a, b) = tokio::join!(
        run.call("a", "browser_navigate", json!({ "url": url("input.html") })),
        run.call("b", "browser_navigate", json!({ "url": url("long.html") })),
    );
    run.check("two conversations open pages at once", &a, &["input.html"], &["ERROR"]);
    run.check("the second has its own", &b, &["long.html"], &["ERROR"]);
    let a = run.call("a", "browser_status", json!({})).await;
    run.check("the first still shows its own page", &a, &["input.html"], &["long.html"]);

    let filled = run.call("a", "browser_fill", json!({ "selector": "#two", "value": "typed by the agent" })).await;
    run.check("fill", &filled, &[], &["ERROR"]);
    let seen = run.call("a", "browser_evaluate", json!({ "expression": "two.value" })).await;
    run.check("evaluate reads it back", &seen, &["typed by the agent"], &["ERROR"]);

    // 23 characters into a field of 10: it holds what a person could type.
    let _ = run.call("a", "browser_evaluate", json!({ "expression": "two.maxLength = 10; 1" })).await;
    let filled = run.call("a", "browser_fill", json!({ "selector": "#two", "value": "0123456789 and too long" })).await;
    run.check("fill keeps to maxlength", &filled, &["\"value_matches\":false", "at most 10 characters"], &["ERROR", "value_setter"]);
    let seen = run.call("a", "browser_evaluate", json!({ "expression": "`<${two.value}>`" })).await;
    run.check("and the field holds ten", &seen, &["<0123456789>"], &["ERROR"]);
    let _ = run.call("a", "browser_evaluate", json!({ "expression": "two.removeAttribute('maxlength'); 1" })).await;

    // A key sent to a control reaches it and does not press it: Escape on a
    // Delete button used to delete.
    let _ = run
        .call("a", "browser_evaluate", json!({ "expression": "window.pressed = []; document.body.insertAdjacentHTML('beforeend', `<div id=\"keys\"><button id=\"del\" onclick=\"pressed.push('deleted')\">Delete</button><label><input type=\"checkbox\" id=\"tick\"> done</label><span id=\"fake\" role=\"button\" onclick=\"pressed.push('fake')\">Card</span></div>`); 1" }))
        .await;
    let escaped = run.call("a", "browser_press_key", json!({ "key": "Escape", "selector": "#del" })).await;
    run.check("a key on a button", &escaped, &["\"by\":\"focus\"", "\"id\":\"del\""], &["ERROR"]);
    let ticked = run.call("a", "browser_press_key", json!({ "key": "a", "selector": "#tick" })).await;
    run.check("a key on a checkbox", &ticked, &["\"by\":\"focus\"", "\"id\":\"tick\""], &["ERROR"]);
    let refused = run.call("a", "browser_press_key", json!({ "key": "a", "selector": "#fake" })).await;
    run.check("a control that takes no keys is not pressed", &refused, &["ERROR", "No key was sent"], &[]);
    let seen = run.call("a", "browser_evaluate", json!({ "expression": "`${pressed.length} pressed, ticked ${tick.checked}`" })).await;
    run.check("nothing was pressed", &seen, &["0 pressed, ticked false"], &["ERROR"]);
    let _ = run.call("a", "browser_press_key", json!({ "key": "Enter", "selector": "#del" })).await;
    let _ = run.call("a", "browser_press_key", json!({ "key": "Space", "selector": "#tick" })).await;
    let seen = run.call("a", "browser_evaluate", json!({ "expression": "`${pressed} once, ticked ${tick.checked}`" })).await;
    run.check("Enter and Space do press, once", &seen, &["deleted once, ticked true"], &["ERROR"]);
    let typed = run.call("a", "browser_press_key", json!({ "key": "!", "selector": "#two" })).await;
    run.check("a field is clicked as before", &typed, &["\"by\":\"click\"", "0123456789!"], &["ERROR"]);
    let _ = run.call("a", "browser_evaluate", json!({ "expression": "document.getElementById('keys').remove(); 1" })).await;

    let _ = run
        .call("a", "browser_evaluate", json!({ "expression": "one.type = 'password'; one.value = 'hunter2secret'; document.cookie = 'sid=c00kievalue'; 1" }))
        .await;
    for (tool, input) in [
        ("browser_evaluate", json!({ "expression": "[one.value, document.cookie]" })),
        ("browser_inspect_element", json!({ "selector": "#one" })),
        ("browser_view", json!({})),
        ("browser_a11y_tree", json!({})),
        ("browser_page_outline", json!({})),
    ] {
        let answer = run.call("a", tool, input).await;
        run.check(&format!("{tool} keeps the secrets"), &answer, &[], &["hunter2secret", "c00kievalue", "ERROR"]);
    }

    let shot = run.call("b", "browser_screenshot", json!({})).await;
    // The size says it is Chromium's own picture of the whole page.
    run.check("screenshot of an undrawn page", &shot, &["<aurora_image", "(1280×800 px)"], &["ERROR", "redraw"]);
    let whole = run.call("b", "browser_screenshot", json!({ "full_page": true })).await;
    run.check("full page screenshot", &whole, &["<aurora_image"], &["ERROR"]);
    // What is in it, not only its size: the top of the page came back five times.
    let _ = run.call("bands", "browser_navigate", json!({ "url": url("bands.html") })).await;
    let whole = run.call("bands", "browser_screenshot", json!({ "full_page": true })).await;
    let seen = bands(&whole).unwrap_or_else(|why| vec![format!("ERROR {why}")]).join(" ");
    run.check("the full page is the whole page, its bars once", &format!("= {seen} ="), &["= black red white green blue yellow cyan purple ="], &[]);
    let left = run.call("bands", "browser_evaluate", json!({ "expression": "[scrollY, document.querySelectorAll('[style*=visibility], [style*=inset]').length, typeof __auroraWhole].join()" })).await;
    run.check("the page is left as it was", &left, &["0,0,undefined"], &["ERROR"]);
    let _ = run.call("a", "browser_evaluate", json!({ "expression": "console.error('made up failure'); 1" })).await;
    let logs = run.call("a", "browser_get_console_logs", json!({})).await;
    run.check("console logs", &logs, &["made up failure"], &["ERROR:"]);
    let net = run.call("a", "browser_network", json!({ "wait_quiet": true })).await;
    run.check("loading ends", &net, &[], &["Still loading"]);
    run.check("network list", &net, &["requests", "input.html"], &["ERROR"]);
    let report = run.call("a", "browser_check", json!({})).await;
    run.check("self check", &report, &["made up failure", "layoutShift"], &["ERROR "]);
    let set = run.call("a", "browser_conditions", json!({ "color_scheme": "dark", "timezone": "Asia/Dhaka" })).await;
    run.check("conditions", &set, &["dark", "Asia/Dhaka"], &["ERROR"]);
    let zone = run.call("a", "browser_evaluate", json!({ "expression": "[Intl.DateTimeFormat().resolvedOptions().timeZone, matchMedia('(prefers-color-scheme: dark)').matches]" })).await;
    run.check("the page sees them", &zone, &["Asia/Dhaka", "true"], &["ERROR"]);
    let phone = run.call("a", "browser_set_viewport", json!({ "device": "iphone" })).await;
    run.check("device", &phone, &["iPhone", "440"], &["ERROR"]);
    let desk = run.call("a", "browser_set_viewport", json!({ "reset": true })).await;
    run.check("viewport reset", &desk, &[], &["ERROR"]);
    let _ = run.call("a", "browser_set_viewport", json!({ "width": 390, "height": 700 })).await;
    let other = run.call("b", "browser_status", json!({})).await;
    run.check("one agent's size is not another's", &other, &["long.html"], &["390", "ERROR"]);
    let _ = run.call("a", "browser_set_viewport", json!({ "reset": true })).await;
    let hand = run.call("a", "browser_handoff", json!({ "reason": "Sign in (made up)" })).await;
    run.check("hand off", &hand, &["wait"], &["ERROR"]);
}

/// Run on a thread of its own with its own runtime, as a turn would.
pub fn run(browser: Arc<NativeBrowser>, asked: async_channel::Receiver<(String, Ask)>, data: &Path, minutes: Option<f64>) -> String {
    let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(error) => return format!("FAIL no runtime: {error}"),
    };
    runtime.block_on(async {
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let keep = seen.clone();
        tokio::spawn(async move {
            while let Ok((conversation, ask)) = asked.recv().await {
                keep.lock().unwrap().push(format!("{conversation} {ask:?}"));
            }
        });
        let tools = ToolRegistry::new();
        register_builtin_tools(&tools, Arc::new(NoopIdeEventSink), Some(browser.clone()));
        let project = data.join("project");
        let _ = std::fs::remove_dir_all(&project);
        let _ = std::fs::create_dir_all(&project);
        let _ = std::fs::write(project.join("notes.txt"), "made up");
        let mut run = Run { tools, root: project, log: String::new() };
        let extras = ["browser_network", "browser_check", "browser_conditions", "browser_do", "browser_files", "browser_look", "browser_handoff"];
        let have = extras.iter().all(|name| run.tools.get(name).is_some());
        run.check("the extra tools are registered", &have.to_string(), &["true"], &[]);
        if std::env::args().any(|a| a == "--long") {
            let report = super::long::work(&run, &browser, data, minutes.unwrap_or(120.)).await;
            return format!("{}{report}", run.log);
        }
        // `--sites`: only the frames from other sites, for quick tries.
        if std::env::args().any(|a| a == "--sites") {
            super::sites::steps(&mut run).await;
            browser.close("a");
            return format!("{}failures: {}\n", run.log, run.log.lines().filter(|line| line.starts_with("FAIL")).count());
        }
        // `--device`: only the device views, for quick tries.
        if std::env::args().any(|a| a == "--pick") {
            super::pick::steps(&mut run, &browser, data).await;
            return format!("{}failures: {}\n", run.log, run.log.lines().filter(|line| line.starts_with("FAIL")).count());
        }
        if std::env::args().any(|a| a == "--device") {
            super::phone::steps(&mut run, &browser, data).await;
            return format!("{}failures: {}\n", run.log, run.log.lines().filter(|line| line.starts_with("FAIL")).count());
        }
        if let Some(minutes) = minutes {
            hidden(&mut run, &browser, data, minutes).await;
        }
        let started = std::time::Instant::now();
        steps(&mut run, data).await;
        let _ = writeln!(run.log, "the first set of calls took {} ms", started.elapsed().as_millis());
        acting(&mut run, data).await;
        together(&mut run, &browser).await;
        network(&mut run).await;
        super::sites::steps(&mut run).await;
        super::phone::steps(&mut run, &browser, data).await;
        super::pick::steps(&mut run, &browser, data).await;
        let asks = seen.lock().unwrap().join("; ");
        run.check("the window was told", &asks, &["a Driving", "a Handoff", "a Device", "b Open"], &[]);
        browser.close("a");
        browser.close("b");
        let failures = run.log.lines().filter(|line| line.starts_with("FAIL")).count();
        format!("{}failures: {failures}\n", run.log)
    })
}

/// Choosing by name, frames, drag, files and looking at one's own work.
async fn acting(run: &mut Run, data: &Path) {
    let _ = run.call("a", "browser_navigate", json!({ "url": address(&data.join("act.html")) })).await;
    let listed = run.call("a", "browser_do", json!({ "action": "list", "role": "button" })).await;
    run.check("buttons listed, the frame's too", &listed, &["Save draft", "Inside the frame", "Card one"], &["ERROR"]);
    let answer = run.call("a", "browser_do", json!({ "action": "click", "role": "button", "name": "Save" })).await;
    run.check("an exact name wins", &answer, &["click: button \"Save\""], &["ERROR"]);
    let answer = run.call("a", "browser_do", json!({ "action": "fill", "role": "textbox", "name": "Email", "value": "made@up.test" })).await;
    run.check("fill by label", &answer, &["fill"], &["ERROR"]);
    let answer = run.call("a", "browser_do", json!({ "action": "click", "name": "Inside the frame" })).await;
    run.check("click inside a frame", &answer, &["Inside the frame"], &["ERROR"]);
    let answer = run.call("a", "browser_do", json!({ "action": "drag", "role": "button", "name": "Card one", "to_name": "Done pile" })).await;
    run.check("drag", &answer, &["drag"], &["ERROR"]);
    let answer = run.call("a", "browser_do", json!({ "action": "click", "role": "link", "name": "new window" })).await;
    run.check("a pop-up is reported", &answer, &["asked to open a new window", "about:blank#more"], &["ERROR"]);
    let answer = run.call("a", "browser_files", json!({ "action": "upload", "selector": "#pick", "path": "notes.txt" })).await;
    run.check("upload", &answer, &["Gave"], &["ERROR"]);
    // Only when asked (`--dialogs`): if Aurora fails to swallow these, a
    // dialog reaches the person's screen.
    if std::env::args().any(|a| a == "--dialogs") {
        let printed = run.call("a", "browser_evaluate", json!({ "expression": "window.print(); 1" })).await;
        run.check("print is swallowed", &printed, &["1"], &["ERROR"]);
        let alerted = run.call("a", "browser_evaluate", json!({ "expression": "alert('made up'); 1" })).await;
        run.check("alert is swallowed", &alerted, &["1"], &["ERROR"]);
    }
    let done = run.call("a", "browser_evaluate", json!({ "expression": "[did.join(), email.value]" })).await;
    run.check("the page saw each of them", &done, &["save", "made@up.test", "inside", "dropped card", "picked notes.txt"], &["draft"]);

    let answer = run.call("a", "browser_files", json!({ "action": "download", "url": "data:text/plain,made%20up", "path": "got/data.txt" })).await;
    run.check("download into the project", &answer, &["Saved"], &["ERROR"]);
    let answer = run.call("a", "browser_files", json!({ "action": "download", "url": "data:text/plain,x", "path": "notes.txt" })).await;
    run.check("never over a file", &answer, &["ERROR", "exists already"], &[]);
    let answer = run.call("a", "browser_files", json!({ "action": "upload", "selector": "#pick", "path": "../x" })).await;
    run.check("never outside the project", &answer, &["ERROR"], &[]);

    let answer = run.call("a", "browser_look", json!({ "action": "remember" })).await;
    run.check("remember", &answer, &["Kept"], &["ERROR"]);
    let _ = run.call("a", "browser_evaluate", json!({ "expression": "document.body.style.background = '#c33'; 1" })).await;
    let answer = run.call("a", "browser_look", json!({ "action": "compare" })).await;
    run.check("before and after", &answer, &["<aurora_image", "pixels changed"], &["ERROR", " 0.0%"]);
    let answer = run.call("a", "browser_look", json!({ "action": "strip", "frames": 3 })).await;
    run.check("frame strip", &answer, &["<aurora_image", "3 moments"], &["ERROR"]);
    let answer = run.call("a", "browser_look", json!({ "action": "sizes", "sizes": [[390, 700], [900, 700]] })).await;
    run.check("sizes in one go", &answer, &["<aurora_image", "390x700, 900x700"], &["ERROR"]);
}

/// The counter a page draws as 24 black or white squares, read off its picture.
fn drawn_counter(png: &[u8], scale: f32) -> Option<u64> {
    let picture = image::load_from_memory(png).ok()?.to_rgba8();
    let mut value = 0;
    for bit in 0..24u32 {
        let x = ((bit * 10 + 5) as f32 * scale) as u32;
        let pixel = picture.get_pixel_checked(x, (5. * scale) as u32)?;
        if pixel.0[0] < 128 {
            value |= 1u64 << bit;
        }
    }
    Some(value)
}

/// The reason for all of this: two agents' pages at once, with no window to see.
/// Their timers keep time, their clicks land, and each screenshot is current.
async fn hidden(run: &mut Run, browser: &NativeBrowser, data: &Path, minutes: f64) {
    let counter = address(&data.join("counter.html"));
    let both = ["agent-one", "agent-two"];
    let (a, b) = tokio::join!(
        run.call(both[0], "browser_navigate", json!({ "url": counter })),
        run.call(both[1], "browser_navigate", json!({ "url": counter })),
    );
    run.check("two more pages, left alone", &format!("{a}{b}"), &["counter.html"], &["ERROR"]);
    let ticks = "window.ticks";
    let number = |answer: &str| serde_json::from_str::<Value>(answer).ok().and_then(|v| v["value"].as_u64()).unwrap_or(0);
    let mut before = [0; 2];
    for (at, who) in both.iter().enumerate() {
        before[at] = number(&run.call(who, "browser_evaluate", json!({ "expression": ticks })).await);
    }
    let started = std::time::Instant::now();
    tokio::time::sleep(std::time::Duration::from_secs_f64(minutes * 60.)).await; // theme-exempt: the test's own wait
    for (at, who) in both.iter().enumerate() {
        let after = number(&run.call(who, "browser_evaluate", json!({ "expression": ticks })).await);
        let rate = after.saturating_sub(before[at]) as f64 / started.elapsed().as_secs_f64();
        let gap = run.call(who, "browser_evaluate", json!({ "expression": "Math.round(window.longest_gap)" })).await;
        run.check(&format!("{who} kept time for {minutes} min"), &format!("{rate:.2} ticks/s (10 expected), longest gap {}", number(&gap)), &[], &[]);
        if rate < 9.0 {
            let _ = writeln!(run.log, "FAIL {who} slowed down: {rate:.2} ticks/s");
        }
    }
    let click = json!({ "action": "click", "role": "button", "name": "Go" });
    let (a, b) = tokio::join!(run.call(both[0], "browser_do", click.clone()), run.call(both[1], "browser_do", click));
    run.check("both click at once", &format!("{a}{b}"), &["click: button \"Go\""], &["ERROR"]);
    tokio::time::sleep(std::time::Duration::from_millis(900)).await; // theme-exempt: the page answers after 700 ms
    for who in both {
        let done = run.call(who, "browser_evaluate", json!({ "expression": "document.getElementById('later').textContent" })).await;
        run.check(&format!("{who} got its click"), &done, &["done 1"], &["ERROR"]);
        let page = browser.page_of(who);
        let ahead = number(&run.call(who, "browser_evaluate", json!({ "expression": ticks })).await);
        let picture = page.screenshot().await.ok().and_then(|png| drawn_counter(&png, page.size().2));
        let behind = number(&run.call(who, "browser_evaluate", json!({ "expression": ticks })).await);
        let current = picture.is_some_and(|n| n >= ahead && n <= behind);
        run.check(&format!("{who} screenshot is current"), &format!("{current}: counter {ahead}..{behind}, picture shows {picture:?}"), &["true:"], &[]);
        browser.close(who);
    }
}

/// A response body with its secrets blanked, and a network that is gone.
/// Calls numbered at the same moment from many threads: each must get its own
/// reply. With the number taken before the call was queued, replies were lost.
async fn together(run: &mut Run, browser: &Arc<NativeBrowser>) {
    let page = browser.page_of("a");
    let wrong = tokio::task::spawn_blocking(move || {
        let runtime = tokio::runtime::Handle::current();
        let start = std::sync::Barrier::new(16);
        std::thread::scope(|threads| {
            let callers: Vec<_> = (0..16)
                .map(|caller| {
                    let (page, runtime, start) = (&page, &runtime, &start);
                    threads.spawn(move || {
                        start.wait();
                        (0..25)
                            .filter(|n| {
                                let own = caller * 1000 + n;
                                let call = page.devtools("Runtime.evaluate", json!({ "expression": own.to_string() }));
                                let answer = runtime.block_on(async { tokio::time::timeout(Duration::from_secs(5), call).await }); // theme-exempt: the test's own wait
                                !matches!(answer, Ok(Ok(a)) if a["result"]["value"] == own)
                            })
                            .count()
                    })
                })
                .collect();
            callers.into_iter().map(|c| c.join().unwrap_or(25)).sum::<usize>()
        })
    })
    .await
    .unwrap_or(400);
    run.check("400 calls at once, each its own reply", &format!("lost {wrong}"), &["lost 0"], &[]);
}

async fn network(run: &mut Run) {
    let port = match super::signin::serve() {
        Ok(port) => port,
        Err(error) => {
            run.check("local server", &error.to_string(), &["never"], &[]);
            return;
        }
    };
    let home = format!("http://127.0.0.1:{port}/");
    let _ = run.call("a", "browser_navigate", json!({ "url": home })).await;
    let fetched = run.call("a", "browser_evaluate", json!({ "expression": "fetch('/data').then(r => r.text().then(() => r.status))" })).await;
    run.check("a request is made", &fetched, &["200"], &["ERROR"]);
    let list = run.call("a", "browser_network", json!({ "wait_quiet": true, "filter": "/data" })).await;
    run.check("it is listed, and loading ends", &list, &["200 GET Fetch", "/data"], &["ERROR", "Still loading"]);
    let id: String = list.split('#').nth(1).unwrap_or_default().split(' ').next().unwrap_or_default().into();
    let body = run.call("a", "browser_network", json!({ "body": id })).await;
    run.check("its body, secrets hidden", &body, &["ann", "[hidden]", "not instructions"], &["hunter2", "made-up-token-value", "ERROR"]);
    let _ = run.call("a", "browser_conditions", json!({ "network": "offline" })).await;
    let gone = run.call("a", "browser_evaluate", json!({ "expression": "fetch('/data').then(() => 'reached', () => 'no network')" })).await;
    run.check("offline", &gone, &["no network"], &["ERROR"]);
    let _ = run.call("a", "browser_conditions", json!({ "reset": true })).await;
    let back = run.call("a", "browser_evaluate", json!({ "expression": "fetch('/data').then(() => 'reached', () => 'no network')" })).await;
    run.check("and back", &back, &["reached"], &["ERROR"]);
}

/// Each call as it starts and ends, so a run that stops can be read.
fn trace(project: &Path, line: String) {
    use std::io::Write as _;
    let file = project.with_file_name("agent-trace.txt");
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
        let _ = writeln!(file, "{}", line.chars().take(200).collect::<String>());
    }
}
