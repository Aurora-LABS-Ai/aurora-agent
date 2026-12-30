//! The lights thread: keeps every strip connected, turns each strip's look
//! into commands, and puts the strip's own scene back when Aurora is done
//! with it.
//!
//! Connections are made in their own tasks (finding a strip can take 20 s on
//! a weak signal) and reported back, so the loop keeps answering. A failed
//! send drops the link; the next attempt follows a backoff (5 s, 15 s, 30 s,
//! then every minute) so a strip that is off does not keep the radio busy.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::Timelike;
use parking_lot::Mutex;
use tokio::sync::mpsc;

use super::bridge::{same_address, Bridge, Link};
use super::moments::{Look, Moments, Show};
use super::protocol::{self, StripState};
use super::settings::{LightsSettings, Strip};
use super::{Msg, Scene, Showing, Status, StripStatus, CHANGED_EVENT};
use crate::host_events::{EventSink, Events};
use crate::logging;

/// How long a connection attempt may look for its strip.
const FIND_FOR: Duration = Duration::from_secs(20);
/// The most one whole attempt (find, connect, read services, read scene) may take.
const ATTEMPT_LIMIT: Duration = Duration::from_secs(50);
/// While something breathes or flashes: about 8 updates a second.
const ANIMATE_EVERY: Duration = Duration::from_millis(120);
/// Otherwise, a slow beat for timeouts and reconnects.
const IDLE_EVERY: Duration = Duration::from_millis(500);
/// Don't send a level change smaller than this (the eye can't see it and
/// the radio has better things to do).
const LEVEL_STEP: i16 = 4;
const SCAN_FOR: Duration = Duration::from_secs(6);

/// Seconds to wait after the nth failed attempt.
fn backoff(failures: u32) -> u64 {
    match failures {
        0 => 0,
        1 => 5,
        2 => 15,
        3 => 30,
        _ => 60,
    }
}

#[derive(Default)]
struct StripLink {
    link: Option<Link>,
    connecting: bool,
    failures: u32,
    next_try_ms: u64,
    detail: Option<String>,
    /// The strip's own state, read while Aurora was not using it.
    scene: Option<StripState>,
    /// Aurora changed the strip and has not put its scene back yet.
    using: bool,
    sent_rgb: Option<[u8; 3]>,
    sent_level: Option<u8>,
    showing: Option<Showing>,
}

type Connected = (String, String, Result<(Link, Option<StripState>), String>);

pub(super) async fn run(
    mut rx: mpsc::UnboundedReceiver<Msg>,
    mut settings: LightsSettings,
    status: Arc<Mutex<Status>>,
    events: Events,
) {
    let started = Instant::now();
    let now_ms = || started.elapsed().as_millis() as u64;
    let bridge = match Bridge::open().await {
        Ok(b) => Some(Arc::new(b)),
        Err(e) => {
            logging::log_warn("lights", &format!("no Bluetooth: {e}"));
            let mut s = status.lock();
            s.available = false;
            s.problem = Some(e);
            None
        }
    };
    let mut moments = Moments::default();
    let mut strips: HashMap<String, StripLink> = HashMap::new();
    let (conn_tx, mut conn_rx) = mpsc::unbounded_channel::<Connected>();
    let mut last_status: Option<Status> = None;
    let mut animating = false;

    loop {
        let wait = if animating {
            ANIMATE_EVERY
        } else {
            let until_deadline = moments
                .next_deadline()
                .map(|d| Duration::from_millis(d.saturating_sub(now_ms()).max(20)))
                .unwrap_or(IDLE_EVERY);
            until_deadline.min(IDLE_EVERY)
        };
        tokio::select! {
            msg = rx.recv() => {
                let Some(msg) = msg else { return };
                if matches!(msg, Msg::Shutdown) {
                    return shutdown(&mut strips, now_ms()).await;
                }
                handle(msg, &mut settings, &mut moments, &mut strips, &bridge, now_ms()).await;
                // Streaming turns send many small events at once; take them
                // all before drawing.
                while let Ok(more) = rx.try_recv() {
                    if matches!(more, Msg::Shutdown) {
                        return shutdown(&mut strips, now_ms()).await;
                    }
                    handle(more, &mut settings, &mut moments, &mut strips, &bridge, now_ms()).await;
                }
            }
            Some((id, address, result)) = conn_rx.recv() => {
                let entry = strips.entry(id.clone()).or_default();
                entry.connecting = false;
                // A strip removed or re-addressed while connecting: drop it.
                let still_wanted = settings.strips.iter().any(|s| s.id == id && same_address(&s.address, &address));
                match result {
                    Ok((link, scene)) if still_wanted && settings.enabled => {
                        logging::log_info("lights", &format!("{id} connected ({address})"));
                        entry.link = Some(link);
                        entry.failures = 0;
                        entry.detail = None;
                        if scene.is_some() {
                            entry.scene = scene;
                        }
                        entry.sent_rgb = None;
                        entry.sent_level = None;
                    }
                    Ok((link, _)) => link.disconnect().await,
                    Err(e) => {
                        entry.failures += 1;
                        entry.next_try_ms = now_ms() + backoff(entry.failures) * 1000;
                        if entry.detail.as_deref() != Some(e.as_str()) {
                            logging::log_warn("lights", &format!("{id} ({address}): {e}"));
                        }
                        entry.detail = Some(e);
                    }
                }
            }
            _ = tokio::time::sleep(wait) => {}
        }

        let now = now_ms();
        moments.expire(now);

        if let Some(bridge) = &bridge {
            if settings.enabled {
                for strip in &settings.strips {
                    strips.entry(strip.id.clone()).or_default();
                }
                if let Some(strip) = next_to_connect(&settings.strips, &strips, now) {
                    if let Some(entry) = strips.get_mut(&strip.id) {
                        entry.connecting = true;
                    }
                    spawn_connect(bridge.clone(), strip.clone(), conn_tx.clone());
                }
            }
        }

        let minute = {
            let t = chrono::Local::now();
            (t.hour() * 60 + t.minute()) as u16
        };
        let shows = if settings.enabled { moments.compute(&settings, now, minute) } else { Vec::new() };
        animating = false;
        for (id, show) in shows {
            let Some(entry) = strips.get_mut(&id) else { continue };
            if let Show::Look(look) = &show {
                animating |= look.animates(now);
            }
            apply(&id, entry, &show, now).await;
        }

        // One lock at a time: parking_lot's mutex is not re-entrant.
        let (available, problem) = {
            let s = status.lock();
            (s.available, s.problem.clone())
        };
        let snapshot = snapshot(&settings, &strips, available, problem);
        if last_status.as_ref() != Some(&snapshot) {
            *status.lock() = snapshot.clone();
            let _ = <dyn EventSink>::emit(events.as_ref(), CHANGED_EVENT, &snapshot);
            last_status = Some(snapshot);
        }
    }
}

/// The feature was turned off: every strip back on its own scene, every
/// connection closed. The thread ends after this.
async fn shutdown(strips: &mut HashMap<String, StripLink>, now: u64) {
    for (id, entry) in strips.iter_mut() {
        apply(id, entry, &Show::Scene, now).await;
        if let Some(link) = entry.link.take() {
            link.disconnect().await;
        }
    }
    logging::log_info("lights", "turned off in Preferences: strips given back, lights stopped");
}

async fn handle(
    msg: Msg,
    settings: &mut LightsSettings,
    moments: &mut Moments,
    strips: &mut HashMap<String, StripLink>,
    bridge: &Option<Arc<Bridge>>,
    now: u64,
) {
    match msg {
        Msg::Signal(signal) => moments.apply(&signal, now),
        Msg::Recording(on) => moments.set_recording(on, now),
        Msg::Context(fraction) => moments.set_context(fraction),
        Msg::Test(kind) => moments.test(kind, now),
        Msg::Identify(strip) => moments.identify(&strip, now),
        // Handled by the loop before it gets here.
        Msg::Shutdown => {}
        Msg::Scan(reply) => {
            let result = match bridge {
                Some(b) => b.scan(SCAN_FOR).await,
                None => Err("this computer's Bluetooth is not available".into()),
            };
            let _ = reply.send(result);
        }
        Msg::Settings(new) => {
            // Strips that are gone, re-addressed, or everything when the
            // lights are switched off: give the scene back and let go.
            let keep = |id: &str| {
                new.enabled
                    && new.strips.iter().any(|s| {
                        s.id == id
                            && settings.strips.iter().any(|old| old.id == id && same_address(&old.address, &s.address))
                    })
            };
            let drop: Vec<String> = strips.keys().filter(|id| !keep(id)).cloned().collect();
            for id in drop {
                if let Some(mut entry) = strips.remove(&id) {
                    apply(&id, &mut entry, &Show::Scene, now).await;
                    if let Some(link) = entry.link.take() {
                        link.disconnect().await;
                    }
                }
            }
            *settings = new;
        }
    }
}

/// The one strip to start connecting now, if any: the first in the page's
/// order that has no link and is due, and only while no other connection is
/// starting. Two connections started together on Alvan's dongle failed one of
/// them every time ("could not connect: Not connected", 2026-11-05), which
/// left Middle waiting up to 27 s for its retry; one at a time, each attempt
/// has the radio to itself.
fn next_to_connect<'a>(order: &'a [Strip], strips: &HashMap<String, StripLink>, now: u64) -> Option<&'a Strip> {
    if strips.values().any(|e| e.connecting) {
        return None;
    }
    order.iter().find(|s| {
        strips
            .get(&s.id)
            .is_some_and(|e| e.link.is_none() && now >= e.next_try_ms)
    })
}

fn spawn_connect(bridge: Arc<Bridge>, strip: Strip, tx: mpsc::UnboundedSender<Connected>) {
    tokio::spawn(async move {
        let attempt = async {
            let link = bridge.connect(&strip.address, FIND_FOR).await?;
            // The scene to put back later, read before Aurora changes anything.
            // Asked twice: one reply lost on the weak link left Middle with no
            // known scene on 2026-11-05.
            let scene = match link.read_state().await {
                Ok(scene) => Some(scene),
                Err(_) => link.read_state().await.ok(),
            };
            if scene.is_none() {
                logging::log_warn(
                    "lights",
                    &format!("{}: connected, but its own scene could not be read; it is read again before Aurora's first change", strip.id),
                );
            }
            Ok((link, scene))
        };
        // Connections go one at a time, so an attempt that hangs (a step with
        // no limit of its own, like reading the strip's services) must not
        // hold the other strips back forever.
        let result = tokio::time::timeout(ATTEMPT_LIMIT, attempt)
            .await
            .unwrap_or_else(|_| Err(format!("gave up after {} s", ATTEMPT_LIMIT.as_secs())));
        let _ = tx.send((strip.id, strip.address, result));
    });
}

/// Bring one strip to `show`. A send that fails drops the link; the loop
/// reconnects and the next pass applies the look again.
async fn apply(id: &str, entry: &mut StripLink, show: &Show, now: u64) {
    let Some(link) = entry.link.clone() else {
        entry.showing = None;
        return;
    };
    let result: Result<(), String> = async {
        match show {
            Show::Scene => {
                if entry.using {
                    match entry.scene {
                        Some(scene) => {
                            for command in scene.restore_commands() {
                                link.send(&command).await?;
                            }
                        }
                        None => logging::log_warn("lights", &format!("{id}: its own scene was never read, leaving it as it is")),
                    }
                    entry.using = false;
                    entry.sent_rgb = None;
                    entry.sent_level = None;
                }
                entry.showing = None;
            }
            Show::Look(look) => {
                if !entry.using {
                    // The user may have changed the scene with the strip's own
                    // app since it was last read.
                    if let Ok(scene) = link.read_state().await {
                        entry.scene = Some(scene);
                    }
                    link.send(&protocol::power(true)).await?;
                    link.send(&protocol::effect(protocol::EFFECT_SOLID)).await?;
                    link.send(&protocol::brightness(0xFF)).await?;
                    entry.using = true;
                    entry.sent_rgb = None;
                    entry.sent_level = None;
                }
                send_level(&link, entry, look, now).await?;
                entry.showing = Some(showing(look));
            }
        }
        Ok(())
    }
    .await;
    if let Err(e) = result {
        logging::log_warn("lights", &format!("{id}: {e}; reconnecting"));
        entry.link = None;
        entry.detail = Some(e);
        entry.failures = 1;
        entry.next_try_ms = now + backoff(1) * 1000;
        link.disconnect().await;
    }
}

async fn send_level(link: &Link, entry: &mut StripLink, look: &Look, now: u64) -> Result<(), String> {
    let level = look.level_at(now);
    let colour_changed = entry.sent_rgb != Some(look.rgb);
    let level_moved = entry.sent_level.map_or(true, |sent| {
        let d = i16::from(level) - i16::from(sent);
        d.abs() >= LEVEL_STEP || (level != sent && (level == 0 || level == look.level))
    });
    if colour_changed || level_moved {
        link.send(&protocol::colour(look.rgb, level)).await?;
        entry.sent_rgb = Some(look.rgb);
        entry.sent_level = Some(level);
    }
    Ok(())
}

fn showing(look: &Look) -> Showing {
    Showing {
        label: look.label.clone(),
        colour: format!("#{:02x}{:02x}{:02x}", look.rgb[0], look.rgb[1], look.rgb[2]),
        effect: look.effect,
    }
}

fn scene_view(state: StripState) -> Scene {
    Scene {
        on: state.power,
        colour: (state.effect == protocol::EFFECT_SOLID)
            .then(|| format!("#{:02x}{:02x}{:02x}", state.rgb[0], state.rgb[1], state.rgb[2])),
    }
}

fn snapshot(settings: &LightsSettings, strips: &HashMap<String, StripLink>, available: bool, problem: Option<String>) -> Status {
    Status {
        available,
        problem,
        strips: settings
            .strips
            .iter()
            .map(|s| {
                let entry = strips.get(&s.id);
                let state = if !settings.enabled || !available {
                    "off"
                } else if entry.is_some_and(|e| e.link.is_some()) {
                    "connected"
                } else if entry.is_some_and(|e| e.failures > 0 && !e.connecting) {
                    "unreachable"
                } else {
                    "connecting"
                };
                StripStatus {
                    id: s.id.clone(),
                    name: s.name.clone(),
                    address: s.address.clone(),
                    state,
                    detail: entry.and_then(|e| e.detail.clone()),
                    showing: entry.and_then(|e| e.showing.clone()),
                    scene: entry.and_then(|e| e.scene).map(scene_view),
                }
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::{backoff, scene_view, Scene, StripState};

    #[test]
    fn retries_slow_down_to_once_a_minute() {
        assert_eq!((backoff(0), backoff(1), backoff(2), backoff(3), backoff(9)), (0, 5, 15, 30, 60));
    }

    fn strip(id: &str) -> crate::lights::settings::Strip {
        crate::lights::settings::Strip { id: id.into(), name: id.into(), address: id.into() }
    }

    /// Two connections started together failed one of them every time on
    /// Alvan's dongle (2026-11-05): only one may be starting at a time.
    #[test]
    fn strips_connect_one_at_a_time_in_page_order() {
        use super::{next_to_connect, StripLink};
        use std::collections::HashMap;
        let order = vec![strip("strip-1"), strip("strip-2")];
        let mut links: HashMap<String, StripLink> = HashMap::new();
        links.insert("strip-1".into(), StripLink::default());
        links.insert("strip-2".into(), StripLink::default());
        assert_eq!(next_to_connect(&order, &links, 0).map(|s| s.id.as_str()), Some("strip-1"));
        links.get_mut("strip-1").unwrap().connecting = true;
        assert!(next_to_connect(&order, &links, 0).is_none(), "nothing else starts while one connects");
        // strip-1 failed and waits out its backoff: strip-2 goes next.
        let first = links.get_mut("strip-1").unwrap();
        first.connecting = false;
        first.next_try_ms = 5_000;
        assert_eq!(next_to_connect(&order, &links, 100).map(|s| s.id.as_str()), Some("strip-2"));
    }

    /// Middle's real scene (solid blue) and a strip running a built-in effect.
    #[test]
    fn a_scene_is_its_colour_or_an_effect() {
        let solid = StripState { power: true, effect: 0xBE, brightness: 255, speed: 10, rgb: [0, 60, 255] };
        assert_eq!(scene_view(solid), Scene { on: true, colour: Some("#003cff".into()) });
        let rainbow = StripState { effect: 0x01, ..solid };
        assert_eq!(scene_view(rainbow), Scene { on: true, colour: None });
        let off = StripState { power: false, ..solid };
        assert!(!scene_view(off).on);
    }
}
