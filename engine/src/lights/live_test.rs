//! A turn played on real strips. Ignored unless asked for, because it needs
//! the strips in range and changes what they show for about 25 s:
//!
//! ```text
//! $env:AURORA_LIGHTS_LIVE = "FF:FF:11:7A:AF:53,FF:FF:11:51:19:51"
//! cargo test --lib lights::live_test -- --ignored --nocapture
//! ```
//!
//! First address = the main strip (`strip-1`, Working), second = the side
//! strip (`strip-2`, Needs you). Checks that both connect, show the moments,
//! and end on their own scene again.

use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use tokio::sync::mpsc;

use super::bridge::Bridge;
use super::settings::{LightsSettings, Strip};
use super::signals::{Outcome, Signal};
use super::{driver, Msg, Status};
use crate::host_events::{EventSink, Events};

struct Quiet;
impl EventSink for Quiet {
    fn emit_value(&self, _event: &str, _payload: serde_json::Value) {}
}

fn addresses() -> Option<Vec<String>> {
    let raw = std::env::var("AURORA_LIGHTS_LIVE").ok()?;
    let list: Vec<String> = raw.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    (!list.is_empty()).then_some(list)
}

fn print_status(when: &str, status: &Arc<Mutex<Status>>) {
    let s = status.lock().clone();
    let strips: Vec<String> = s
        .strips
        .iter()
        .map(|x| format!("{} {} [{}]", x.name, x.state, x.showing.as_ref().map_or("scene".into(), |w| format!("{} {}", w.label, w.colour))))
        .collect();
    println!("{when:>22}: {}", strips.join(" | "));
}

/// Connect only: no moment, no colour sent. Times how long until every
/// strip is connected (one at a time since 2026-11-05).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs the real strips; set AURORA_LIGHTS_LIVE"]
async fn every_strip_connects_without_changing_anything() {
    let Some(addresses) = addresses() else {
        println!("AURORA_LIGHTS_LIVE not set; nothing to do");
        return;
    };
    let mut settings = LightsSettings::default();
    settings.strips = addresses
        .iter()
        .enumerate()
        .map(|(i, a)| Strip { id: format!("strip-{}", i + 1), name: format!("Strip {}", i + 1), address: a.clone() })
        .collect();
    let status = Arc::new(Mutex::new(Status { available: true, problem: None, strips: Vec::new() }));
    let (tx, rx) = mpsc::unbounded_channel();
    let events: Events = Arc::new(Quiet);
    let started = std::time::Instant::now();
    tokio::spawn(driver::run(rx, settings, status.clone(), events));
    let mut connected_at: Vec<Option<f64>> = vec![None; addresses.len()];
    while started.elapsed() < Duration::from_secs(60) {
        let s = status.lock().clone();
        for (i, strip) in s.strips.iter().enumerate() {
            if strip.state == "connected" && connected_at[i].is_none() {
                connected_at[i] = Some(started.elapsed().as_secs_f64());
            }
        }
        if connected_at.iter().all(Option::is_some) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    print_status("end", &status);
    for (a, at) in addresses.iter().zip(&connected_at) {
        println!("{a}: {}", at.map_or("never connected".into(), |s| format!("connected after {s:.1} s")));
    }
    assert!(status.lock().strips.iter().all(|s| s.showing.is_none()), "nothing was shown");
    let mut off = LightsSettings::default();
    off.enabled = false;
    tx.send(Msg::Settings(off)).ok();
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(connected_at.iter().all(Option::is_some), "every strip connects within a minute");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs the real strips; set AURORA_LIGHTS_LIVE"]
async fn a_turn_plays_on_the_real_strips_and_their_scene_comes_back() {
    let Some(addresses) = addresses() else {
        println!("AURORA_LIGHTS_LIVE not set; nothing to do");
        return;
    };

    // The scenes before, read directly, to compare at the end.
    let bridge = Bridge::open().await.expect("Bluetooth");
    let mut before = Vec::new();
    for a in &addresses {
        let link = bridge.connect(a, Duration::from_secs(25)).await.expect("connect to read the scene");
        before.push(link.read_state().await.expect("read the scene"));
        link.disconnect().await;
    }
    println!("scenes before: {before:?}");
    drop(bridge);

    let mut settings = LightsSettings::default();
    settings.quiet_hours.enabled = false;
    settings.strips = addresses
        .iter()
        .enumerate()
        .map(|(i, a)| Strip { id: format!("strip-{}", i + 1), name: format!("Strip {}", i + 1), address: a.clone() })
        .collect();
    let status = Arc::new(Mutex::new(Status { available: true, problem: None, strips: Vec::new() }));
    let (tx, rx) = mpsc::unbounded_channel();
    let events: Events = Arc::new(Quiet);
    tokio::spawn(driver::run(rx, settings, status.clone(), events));

    // Wait for both to connect.
    for _ in 0..60 {
        if status.lock().strips.iter().all(|s| s.state == "connected") && status.lock().strips.len() == addresses.len() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    print_status("connected", &status);
    assert!(status.lock().strips.iter().all(|s| s.state == "connected"), "every strip connects");

    let sig = |s: Signal| tx.send(Msg::Signal(s)).ok();
    sig(Signal::TurnActive { turn: "live".into() });
    tokio::time::sleep(Duration::from_secs(6)).await;
    print_status("working (breathing)", &status);
    assert_eq!(status.lock().strips[0].showing.as_ref().map(|s| s.label.as_str()), Some("Working"));

    sig(Signal::NeedsYou { turn: "live".into(), tool_use: "q".into() });
    tokio::time::sleep(Duration::from_secs(5)).await;
    print_status("needs you", &status);
    if addresses.len() > 1 {
        assert_eq!(status.lock().strips[1].showing.as_ref().map(|s| s.label.as_str()), Some("Needs you"));
    }

    sig(Signal::ToolFinished { turn: "live".into(), tool_use: "q".into(), name: "ask_question".into(), failed: false });
    tokio::time::sleep(Duration::from_secs(3)).await;
    print_status("answered", &status);

    sig(Signal::TurnEnded { turn: "live".into(), outcome: Outcome::Completed });
    tokio::time::sleep(Duration::from_millis(1500)).await;
    print_status("done", &status);
    assert_eq!(status.lock().strips[0].showing.as_ref().map(|s| s.label.as_str()), Some("Done"));

    tokio::time::sleep(Duration::from_secs(4)).await;
    print_status("back to the scene", &status);
    assert!(status.lock().strips.iter().all(|s| s.showing.is_none()), "every strip is back on its own scene");

    // Let go, then read each strip directly: its scene must be what it was.
    let mut off = LightsSettings::default();
    off.enabled = false;
    tx.send(Msg::Settings(off)).ok();
    tokio::time::sleep(Duration::from_secs(2)).await;
    let bridge = Bridge::open().await.expect("Bluetooth");
    for (a, was) in addresses.iter().zip(&before) {
        let link = bridge.connect(a, Duration::from_secs(25)).await.expect("reconnect to check");
        let now = link.read_state().await.expect("read the scene after");
        link.disconnect().await;
        println!("{a}: before {was:?}, after {now:?}");
        assert_eq!((now.power, now.effect, now.rgb), (was.power, was.effect, was.rgb), "{a} is back on its own scene");
    }
}
