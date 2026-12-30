//! `--agent --long --minutes N`: two agents at work on local pages for hours,
//! one line each minute in `lab-data\long.txt` (calls, errors, time per call).
//! Memory and process count are read from outside, by `target/long.sh`.
use super::agents::Run;
use super::address;
use crate::agent::NativeBrowser;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::Path;
use std::time::{Duration, Instant};

/// Between rounds, so the run stays light beside other work.
const REST: Duration = Duration::from_secs(3); // theme-exempt: the test's own wait
const MINUTE: Duration = Duration::from_secs(60); // theme-exempt: the test's own report
/// Rounds between closing an agent's page and opening a new one.
const REOPEN: u64 = 15;

#[derive(Default)]
struct Minute {
    calls: u64,
    errors: u64,
    total: Duration,
    /// The slowest call of each tool.
    worst: BTreeMap<String, Duration>,
    first_error: Option<String>,
}

async fn call(run: &Run, minute: &std::sync::Mutex<Minute>, who: &str, tool: &str, input: Value) {
    let started = Instant::now();
    let answer = run.call(who, tool, input).await;
    let took = started.elapsed();
    let mut minute = minute.lock().unwrap();
    minute.calls += 1;
    minute.total += took;
    let worst = minute.worst.entry(tool.into()).or_default();
    *worst = (*worst).max(took);
    if answer.contains("ERROR") {
        minute.errors += 1;
        minute.first_error.get_or_insert_with(|| format!("{tool}: {}", answer.chars().take(200).collect::<String>()));
    }
}

/// One agent's turn over three kinds of page.
async fn round(run: &Run, minute: &std::sync::Mutex<Minute>, who: &str, at: u64, data: &Path, sites: u16) {
    match at % 3 {
        0 => {
            call(run, minute, who, "browser_navigate", json!({ "url": address(&data.join("counter.html")) })).await;
            call(run, minute, who, "browser_evaluate", json!({ "expression": "window.ticks" })).await;
            call(run, minute, who, "browser_screenshot", json!({})).await;
        }
        1 => {
            call(run, minute, who, "browser_navigate", json!({ "url": address(&data.join("act.html")) })).await;
            call(run, minute, who, "browser_do", json!({ "action": "list", "role": "button" })).await;
            call(run, minute, who, "browser_do", json!({ "action": "fill", "role": "textbox", "name": "Email", "value": "made@up.test" })).await;
            call(run, minute, who, "browser_view", json!({})).await;
        }
        _ => {
            call(run, minute, who, "browser_navigate", json!({ "url": format!("http://127.0.0.1:{sites}/") })).await;
            call(run, minute, who, "browser_wait_for", json!({ "text": "Outer page" })).await;
            call(run, minute, who, "browser_do", json!({ "action": "click", "role": "button", "name": "Pay now" })).await;
            call(run, minute, who, "browser_do", json!({ "action": "read" })).await;
            call(run, minute, who, "browser_network", json!({})).await;
        }
    }
}

pub(super) async fn work(run: &Run, browser: &NativeBrowser, data: &Path, minutes: f64) -> String {
    let sites = match super::sites::serve() {
        Ok(port) => port,
        Err(error) => return format!("FAIL local server: {error}\n"),
    };
    let report = data.join("long.txt");
    let _ = std::fs::write(&report, "");
    let minute = std::sync::Mutex::new(Minute::default());
    let started = Instant::now();
    let mut reported = Instant::now();
    let (mut at, mut calls, mut errors) = (0, 0, 0);
    while started.elapsed().as_secs_f64() < minutes * 60. {
        tokio::join!(
            round(run, &minute, "agent-one", at, data, sites),
            round(run, &minute, "agent-two", at + 1, data, sites),
        );
        at += 1;
        if at % REOPEN == 0 {
            browser.close(if at % (REOPEN * 2) == 0 { "agent-two" } else { "agent-one" });
        }
        tokio::time::sleep(REST).await;
        let done = started.elapsed().as_secs_f64() >= minutes * 60.;
        if reported.elapsed() >= MINUTE || done {
            reported = Instant::now();
            let last = std::mem::take(&mut *minute.lock().unwrap());
            calls += last.calls;
            errors += last.errors;
            let worst: Vec<String> = last.worst.iter().map(|(tool, t)| format!("{tool} {}", t.as_millis())).collect();
            let line = format!(
                "minute {:.0}: {} calls, {} errors, average {} ms, slowest ms: {}{}",
                started.elapsed().as_secs_f64() / 60.,
                last.calls,
                last.errors,
                last.total.as_millis() / u128::from(last.calls.max(1)),
                worst.join(", "),
                last.first_error.map(|e| format!(" | first error {e}")).unwrap_or_default(),
            );
            if let Ok(mut file) = std::fs::OpenOptions::new().append(true).open(&report) {
                let _ = writeln!(file, "{line}");
            }
        }
    }
    browser.close("agent-one");
    browser.close("agent-two");
    tokio::time::sleep(REST).await;
    format!("{} long run: {calls} calls, {errors} errors in {minutes} min\n", if errors == 0 { "PASS" } else { "FAIL" })
}
