//! What each strip should show right now. Pure: signals and time in, one
//! look per strip out, so every rule here is tested without a strip.
//!
//! Per strip, the first active moment in priority order wins
//! ([`MOMENT_ORDER`]); with none, a live reading (context gauge, then
//! background work); with none of those, the strip's own scene. Quiet hours
//! keep only Needs you, at half brightness.

use std::collections::HashMap;

use super::settings::{parse_clock, parse_colour, Effect, LightsSettings, MomentKind, MOMENT_ORDER};
use super::signals::{is_command_tool, Outcome, Signal};

/// How long the timed moments show.
pub const DONE_MS: u64 = 3_000;
pub const ERROR_MS: u64 = 4_000;
pub const COMMAND_MS: u64 = 4_000;
pub const TEST_MS: u64 = 3_000;
pub const IDENTIFY_MS: u64 = 2_000;
/// A command counts once it ran this long.
pub const LONG_COMMAND_MS: u64 = 30_000;
/// A turn that has said nothing for this long, with no end and nobody waited
/// on, is assumed gone (a host that died mid-turn never sends the end).
pub const STALE_TURN_MS: u64 = 30 * 60_000;
/// The window over which reply speed is measured.
const TEXT_WINDOW_MS: u64 = 1_500;
/// One breath.
const BREATHE_MS: u64 = 3_200;
/// Flash: on/off this fast for the first `FLASH_FOR_MS`, then steady.
const FLASH_STEP_MS: u64 = 250;
const FLASH_FOR_MS: u64 = 1_500;

const GAUGE_LOW: [u8; 3] = [0x4f, 0xd1, 0x8b];
const GAUGE_MID: [u8; 3] = [0xff, 0xb3, 0x40];
const GAUGE_HIGH: [u8; 3] = [0xff, 0x5a, 0x52];
const BACKGROUND: [u8; 3] = [0x2f, 0xd0, 0xc7];
const IDENTIFY: [u8; 3] = [0xf2, 0xef, 0xe6];

/// One strip's look. `level` is the brightest it gets (0–255).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Look {
    pub rgb: [u8; 3],
    pub effect: Effect,
    pub level: u8,
    /// What it is, for the page: "Working", "Needs you", "Context 64%".
    pub label: String,
    /// When this look started (ms), so a flash or breath starts at its top.
    pub since: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Show {
    /// The strip's own scene: Aurora is not using it.
    Scene,
    Look(Look),
}

impl Look {
    /// The level to send at `now`, for the driver's animation ticks.
    pub fn level_at(&self, now: u64) -> u8 {
        let t = now.saturating_sub(self.since);
        let full = f64::from(self.level);
        match self.effect {
            Effect::Solid => self.level,
            Effect::Breathe => {
                // Starts at the top, down to a quarter, back up.
                let phase = (t % BREATHE_MS) as f64 / BREATHE_MS as f64;
                let wave = 0.5 + 0.5 * (phase * std::f64::consts::TAU).cos();
                (full * (0.25 + 0.75 * wave)).round() as u8
            }
            Effect::Flash => {
                if t < FLASH_FOR_MS && (t / FLASH_STEP_MS) % 2 == 1 {
                    0
                } else {
                    self.level
                }
            }
        }
    }

    /// Whether this look changes over time (the driver ticks only then).
    pub fn animates(&self, now: u64) -> bool {
        match self.effect {
            Effect::Solid => false,
            Effect::Breathe => true,
            Effect::Flash => now.saturating_sub(self.since) < FLASH_FOR_MS,
        }
    }
}

#[derive(Debug, Clone)]
struct Timed {
    kind: MomentKind,
    until: u64,
    since: u64,
    /// Command finished: it failed (shown in the fail colour).
    failed: bool,
}

/// Everything the lights know about what Aurora is doing.
#[derive(Debug, Default)]
pub struct Moments {
    /// Running turns and when each last said something.
    turns: HashMap<String, u64>,
    /// Waiting on the reader: (turn, tool call) → since.
    needs: HashMap<(String, String), u64>,
    /// Command tools running: tool call → (turn, started).
    commands: HashMap<String, (String, u64)>,
    timed: Vec<Timed>,
    recording: Option<u64>,
    context: Option<f64>,
    text: Vec<(u64, usize)>,
    test: Option<(MomentKind, u64, u64)>,
    identify: Option<(String, u64, u64)>,
    working_since: Option<u64>,
}

impl Moments {
    pub fn apply(&mut self, signal: &Signal, now: u64) {
        match signal {
            Signal::TurnActive { turn } => {
                if self.turns.is_empty() {
                    self.working_since = Some(now);
                }
                self.turns.insert(turn.clone(), now);
            }
            Signal::TurnEnded { turn, outcome } => {
                self.turns.remove(turn);
                self.needs.retain(|(t, _), _| t != turn);
                self.commands.retain(|_, (t, _)| t != turn);
                match outcome {
                    Outcome::Failed => self.push(MomentKind::Error, now, ERROR_MS, false),
                    Outcome::Completed if self.turns.is_empty() => {
                        self.push(MomentKind::Done, now, DONE_MS, false);
                    }
                    _ => {}
                }
                if self.turns.is_empty() {
                    self.working_since = None;
                }
            }
            Signal::NeedsYou { turn, tool_use } => {
                self.needs.insert((turn.clone(), tool_use.clone()), now);
            }
            Signal::ToolStarted { turn, tool_use, name } => {
                if is_command_tool(name) {
                    self.commands.insert(tool_use.clone(), (turn.clone(), now));
                }
            }
            Signal::ToolFinished { turn, tool_use, failed, .. } => {
                self.needs.remove(&(turn.clone(), tool_use.clone()));
                if let Some((_, started)) = self.commands.remove(tool_use) {
                    if now.saturating_sub(started) >= LONG_COMMAND_MS {
                        self.push(MomentKind::CommandFinished, now, COMMAND_MS, *failed);
                    }
                }
            }
            Signal::Text { chars } => {
                self.text.push((now, *chars));
                self.text.retain(|(at, _)| now.saturating_sub(*at) <= TEXT_WINDOW_MS);
            }
        }
    }

    fn push(&mut self, kind: MomentKind, now: u64, for_ms: u64, failed: bool) {
        self.timed.retain(|t| t.kind != kind);
        self.timed.push(Timed { kind, until: now + for_ms, since: now, failed });
    }

    pub fn set_recording(&mut self, on: bool, now: u64) {
        self.recording = on.then_some(self.recording.unwrap_or(now));
    }

    /// The open chat's share of its context window, 0–1; `None` clears it.
    pub fn set_context(&mut self, fraction: Option<f64>) {
        self.context = fraction.filter(|f| f.is_finite()).map(|f| f.clamp(0.0, 1.0));
    }

    pub fn test(&mut self, kind: MomentKind, now: u64) {
        self.test = Some((kind, now, now + TEST_MS));
    }

    pub fn identify(&mut self, strip: &str, now: u64) {
        self.identify = Some((strip.to_string(), now, now + IDENTIFY_MS));
    }

    /// Drop what has run out. Returns whether anything did, so the driver
    /// knows to recompute.
    pub fn expire(&mut self, now: u64) -> bool {
        let before = (self.timed.len(), self.turns.len(), self.test.is_some(), self.identify.is_some());
        self.timed.retain(|t| t.until > now);
        let waiting: Vec<String> = self.needs.keys().map(|(t, _)| t.clone()).collect();
        self.turns
            .retain(|turn, seen| now.saturating_sub(*seen) < STALE_TURN_MS || waiting.contains(turn));
        if self.turns.is_empty() {
            self.working_since = None;
        }
        if self.test.as_ref().is_some_and(|(_, _, until)| *until <= now) {
            self.test = None;
        }
        if self.identify.as_ref().is_some_and(|(_, _, until)| *until <= now) {
            self.identify = None;
        }
        self.text.retain(|(at, _)| now.saturating_sub(*at) <= TEXT_WINDOW_MS);
        before != (self.timed.len(), self.turns.len(), self.test.is_some(), self.identify.is_some())
    }

    /// The soonest moment something times out, for the driver's sleep.
    pub fn next_deadline(&self) -> Option<u64> {
        let timed = self.timed.iter().map(|t| t.until);
        let test = self.test.iter().map(|(_, _, until)| *until);
        let identify = self.identify.iter().map(|(_, _, until)| *until);
        timed.chain(test).chain(identify).min()
    }

    #[cfg(test)]
    pub fn running_turns(&self) -> usize {
        self.turns.len()
    }

    /// Characters of reply per second, over the 1.5 s before `now` (so a
    /// stream that stopped reads as zero, not as its last burst).
    fn text_rate(&self, now: u64) -> f64 {
        let chars: usize = self
            .text
            .iter()
            .filter(|(at, _)| now.saturating_sub(*at) <= TEXT_WINDOW_MS)
            .map(|(_, c)| c)
            .sum();
        chars as f64 / (TEXT_WINDOW_MS as f64 / 1000.0)
    }

    /// Whether `kind` is happening, and since when.
    fn active(&self, kind: MomentKind) -> Option<(u64, bool)> {
        match kind {
            MomentKind::NeedsYou => self.needs.values().min().map(|s| (*s, false)),
            MomentKind::Recording => self.recording.map(|s| (s, false)),
            MomentKind::Working => (!self.turns.is_empty()).then(|| (self.working_since.unwrap_or(0), false)),
            timed => self.timed.iter().find(|t| t.kind == timed).map(|t| (t.since, t.failed)),
        }
    }

    /// Each configured strip's look at `now`. `minute_of_day` is local time,
    /// for quiet hours.
    pub fn compute(&self, settings: &LightsSettings, now: u64, minute_of_day: u16) -> Vec<(String, Show)> {
        let quiet = in_quiet_hours(settings, minute_of_day);
        settings
            .strips
            .iter()
            .map(|strip| (strip.id.clone(), self.compute_one(settings, &strip.id, now, quiet)))
            .collect()
    }

    fn compute_one(&self, settings: &LightsSettings, strip: &str, now: u64, quiet: bool) -> Show {
        if let Some((id, since, _)) = &self.identify {
            if id == strip {
                return Show::Look(Look { rgb: IDENTIFY, effect: Effect::Flash, level: 255, label: "Identify".into(), since: *since });
            }
        }
        if let Some((kind, since, _)) = &self.test {
            if let Some(m) = settings.moment(*kind) {
                if m.target.includes(strip) {
                    let rgb = parse_colour(&m.colour).unwrap_or([255, 255, 255]);
                    return Show::Look(Look { rgb, effect: m.effect, level: 255, label: format!("Test: {}", label(*kind)), since: *since });
                }
            }
        }
        for kind in MOMENT_ORDER {
            let Some(m) = settings.moment(kind) else { continue };
            if !m.enabled || !m.target.includes(strip) || (quiet && kind != MomentKind::NeedsYou) {
                continue;
            }
            let Some((since, failed)) = self.active(kind) else { continue };
            let colour = if failed { m.fail_colour.as_deref().unwrap_or(&m.colour) } else { &m.colour };
            let rgb = parse_colour(colour).unwrap_or([255, 255, 255]);
            let mut look = Look { rgb, effect: m.effect, level: if quiet { 128 } else { 255 }, label: label(kind).into(), since };
            if kind == MomentKind::Working && settings.live.stream_breathe && settings.live.stream_strips.includes(strip) {
                // The room breathes with the reply: steady, brighter the faster
                // the words arrive (about 400 characters a second is full).
                let rate = (self.text_rate(now) / 400.0).clamp(0.0, 1.0);
                look.effect = Effect::Solid;
                look.level = (64.0 + 191.0 * rate).round() as u8;
            }
            return Show::Look(look);
        }
        if quiet {
            return Show::Scene;
        }
        let live = &settings.live;
        if live.context_gauge && live.context_strips.includes(strip) {
            if let Some(fraction) = self.context {
                return Show::Look(Look {
                    rgb: gauge_colour(fraction),
                    effect: Effect::Solid,
                    level: 200,
                    label: format!("Context {}%", (fraction * 100.0).round()),
                    since: 0,
                });
            }
        }
        if live.background && live.background_strips.includes(strip) {
            let extra = self.turns.len().saturating_sub(1);
            if extra > 0 {
                let level = match extra {
                    1 => 90,
                    2 => 150,
                    _ => 230,
                };
                return Show::Look(Look {
                    rgb: BACKGROUND,
                    effect: Effect::Solid,
                    level,
                    label: format!("{extra} more running"),
                    since: 0,
                });
            }
        }
        Show::Scene
    }
}

pub fn label(kind: MomentKind) -> &'static str {
    match kind {
        MomentKind::NeedsYou => "Needs you",
        MomentKind::Error => "Error",
        MomentKind::CommandFinished => "Command finished",
        MomentKind::Done => "Done",
        MomentKind::Recording => "Recording",
        MomentKind::Working => "Working",
    }
}

fn in_quiet_hours(settings: &LightsSettings, minute: u16) -> bool {
    let q = &settings.quiet_hours;
    let (Some(start), Some(end)) = (parse_clock(&q.start), parse_clock(&q.end)) else {
        return false;
    };
    if !q.enabled || start == end {
        return false;
    }
    if start < end {
        (start..end).contains(&minute)
    } else {
        // Over midnight: 22:00 – 07:00.
        minute >= start || minute < end
    }
}

/// Green under half, through amber, to red when full.
fn gauge_colour(fraction: f64) -> [u8; 3] {
    let mix = |a: [u8; 3], b: [u8; 3], t: f64| {
        let ch = |i: usize| (f64::from(a[i]) + (f64::from(b[i]) - f64::from(a[i])) * t).round() as u8;
        [ch(0), ch(1), ch(2)]
    };
    if fraction <= 0.5 {
        GAUGE_LOW
    } else if fraction <= 0.8 {
        mix(GAUGE_LOW, GAUGE_MID, (fraction - 0.5) / 0.3)
    } else {
        mix(GAUGE_MID, GAUGE_HIGH, ((fraction - 0.8) / 0.2).min(1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lights::settings::{Strip, Target};

    const NOON: u16 = 12 * 60;

    fn settings() -> LightsSettings {
        let mut s = LightsSettings::default();
        s.strips = vec![
            Strip { id: "strip-1".into(), name: "Middle".into(), address: "A".into() },
            Strip { id: "strip-2".into(), name: "Side Panel".into(), address: "B".into() },
        ];
        s
    }

    fn label_of(shows: &[(String, Show)], strip: &str) -> String {
        match &shows.iter().find(|(id, _)| id == strip).unwrap().1 {
            Show::Scene => "scene".into(),
            Show::Look(l) => l.label.clone(),
        }
    }

    fn active(turn: &str) -> Signal {
        Signal::TurnActive { turn: turn.into() }
    }
    fn ended(turn: &str, outcome: Outcome) -> Signal {
        Signal::TurnEnded { turn: turn.into(), outcome }
    }

    #[test]
    fn idle_strips_show_their_own_scene() {
        let shows = Moments::default().compute(&settings(), 0, NOON);
        assert_eq!(label_of(&shows, "strip-1"), "scene");
        assert_eq!(label_of(&shows, "strip-2"), "scene");
    }

    #[test]
    fn a_turn_works_on_the_main_strip_then_glows_done_on_both() {
        let s = settings();
        let mut m = Moments::default();
        m.apply(&active("t"), 0);
        let shows = m.compute(&s, 100, NOON);
        assert_eq!(label_of(&shows, "strip-1"), "Working");
        assert_eq!(label_of(&shows, "strip-2"), "scene");
        m.apply(&ended("t", Outcome::Completed), 5_000);
        let shows = m.compute(&s, 5_100, NOON);
        assert_eq!(label_of(&shows, "strip-1"), "Done");
        assert_eq!(label_of(&shows, "strip-2"), "Done");
        assert!(m.expire(5_000 + DONE_MS));
        assert_eq!(label_of(&m.compute(&s, 8_100, NOON), "strip-1"), "scene");
    }

    #[test]
    fn a_cancelled_turn_neither_fails_nor_glows() {
        let s = settings();
        let mut m = Moments::default();
        m.apply(&active("t"), 0);
        m.apply(&ended("t", Outcome::Cancelled), 10);
        assert_eq!(label_of(&m.compute(&s, 20, NOON), "strip-1"), "scene");
    }

    #[test]
    fn done_waits_for_the_last_running_turn() {
        let s = settings();
        let mut m = Moments::default();
        m.apply(&active("parent"), 0);
        m.apply(&active("child"), 10);
        m.apply(&ended("child", Outcome::Completed), 20);
        assert_eq!(label_of(&m.compute(&s, 30, NOON), "strip-1"), "Working");
        m.apply(&ended("parent", Outcome::Completed), 40);
        assert_eq!(label_of(&m.compute(&s, 50, NOON), "strip-1"), "Done");
    }

    #[test]
    fn needs_you_wins_over_working_and_clears_when_answered() {
        let s = settings();
        let mut m = Moments::default();
        m.apply(&active("t"), 0);
        m.apply(&Signal::NeedsYou { turn: "t".into(), tool_use: "q".into() }, 10);
        let shows = m.compute(&s, 20, NOON);
        assert_eq!(label_of(&shows, "strip-2"), "Needs you");
        assert_eq!(label_of(&shows, "strip-1"), "Working");
        m.apply(
            &Signal::ToolFinished { turn: "t".into(), tool_use: "q".into(), name: "ask_question".into(), failed: false },
            30,
        );
        assert_eq!(label_of(&m.compute(&s, 40, NOON), "strip-2"), "scene");
    }

    #[test]
    fn an_error_beats_everything_but_needs_you() {
        let s = settings();
        let mut m = Moments::default();
        m.apply(&active("a"), 0);
        m.apply(&active("b"), 0);
        m.apply(&Signal::NeedsYou { turn: "a".into(), tool_use: "q".into() }, 5);
        m.apply(&ended("b", Outcome::Failed), 10);
        let shows = m.compute(&s, 20, NOON);
        assert_eq!(label_of(&shows, "strip-1"), "Error");
        assert_eq!(label_of(&shows, "strip-2"), "Needs you");
    }

    #[test]
    fn only_long_commands_light_up_in_their_result_colour() {
        let s = settings();
        let mut m = Moments::default();
        let start = |id: &str| Signal::ToolStarted { turn: "t".into(), tool_use: id.into(), name: "shell_execute".into() };
        let finish = |id: &str, failed| Signal::ToolFinished { turn: "t".into(), tool_use: id.into(), name: "shell_execute".into(), failed };
        m.apply(&start("quick"), 0);
        m.apply(&finish("quick", false), 5_000);
        assert_eq!(label_of(&m.compute(&s, 5_001, NOON), "strip-2"), "scene");
        m.apply(&start("build"), 10_000);
        m.apply(&finish("build", true), 10_000 + LONG_COMMAND_MS);
        match &m.compute(&s, 40_001, NOON)[1].1 {
            Show::Look(l) => {
                assert_eq!(l.label, "Command finished");
                assert_eq!(l.rgb, [0xff, 0x5a, 0x52], "a failed command shows the fail colour");
            }
            Show::Scene => panic!("a 30 s command should light up"),
        }
    }

    #[test]
    fn quiet_hours_keep_only_needs_you_at_half_brightness() {
        let s = settings();
        let mut m = Moments::default();
        m.apply(&active("t"), 0);
        m.apply(&Signal::NeedsYou { turn: "t".into(), tool_use: "q".into() }, 0);
        let night = 2 * 60;
        let shows = m.compute(&s, 10, night);
        assert_eq!(label_of(&shows, "strip-1"), "scene");
        match &shows[1].1 {
            Show::Look(l) => assert_eq!((l.label.as_str(), l.level), ("Needs you", 128)),
            Show::Scene => panic!("needs you shows in quiet hours"),
        }
    }

    #[test]
    fn quiet_hours_can_run_over_midnight() {
        let mut s = settings();
        s.quiet_hours.start = "22:00".into();
        s.quiet_hours.end = "07:00".into();
        assert!(in_quiet_hours(&s, 23 * 60));
        assert!(in_quiet_hours(&s, 60));
        assert!(!in_quiet_hours(&s, NOON));
        s.quiet_hours.enabled = false;
        assert!(!in_quiet_hours(&s, 60));
    }

    #[test]
    fn a_disabled_moment_or_another_strip_shows_nothing() {
        let mut s = settings();
        s.moments.iter_mut().find(|m| m.kind == MomentKind::Working).unwrap().enabled = false;
        let mut m = Moments::default();
        m.apply(&active("t"), 0);
        assert_eq!(label_of(&m.compute(&s, 1, NOON), "strip-1"), "scene");
        s.moments.iter_mut().find(|m| m.kind == MomentKind::Working).unwrap().enabled = true;
        s.moments.iter_mut().find(|m| m.kind == MomentKind::Working).unwrap().target = Target::Strips(vec!["strip-2".into()]);
        let shows = m.compute(&s, 1, NOON);
        assert_eq!(label_of(&shows, "strip-1"), "scene");
        assert_eq!(label_of(&shows, "strip-2"), "Working");
    }

    #[test]
    fn live_readings_show_only_where_no_moment_does() {
        let mut s = settings();
        s.live.context_gauge = true;
        s.live.background = true;
        let mut m = Moments::default();
        m.set_context(Some(0.9));
        assert_eq!(label_of(&m.compute(&s, 0, NOON), "strip-2"), "Context 90%");
        m.set_context(None);
        m.apply(&active("a"), 0);
        m.apply(&active("b"), 0);
        let shows = m.compute(&s, 1, NOON);
        assert_eq!(label_of(&shows, "strip-1"), "Working");
        assert_eq!(label_of(&shows, "strip-2"), "1 more running");
    }

    #[test]
    fn the_room_breathes_with_the_reply() {
        let mut s = settings();
        s.live.stream_breathe = true;
        let mut m = Moments::default();
        m.apply(&active("t"), 0);
        let quiet = match &m.compute(&s, 10, NOON)[0].1 {
            Show::Look(l) => l.level,
            Show::Scene => panic!(),
        };
        for i in 0..30 {
            m.apply(&Signal::Text { chars: 40 }, 1_000 + i * 50);
        }
        let busy = match &m.compute(&s, 2_500, NOON)[0].1 {
            Show::Look(l) => l.level,
            Show::Scene => panic!(),
        };
        assert!(busy > quiet, "{busy} should be brighter than {quiet}");
    }

    #[test]
    fn test_and_identify_win_and_run_out() {
        let s = settings();
        let mut m = Moments::default();
        m.apply(&active("t"), 0);
        m.test(MomentKind::Error, 0);
        m.identify("strip-2", 0);
        let shows = m.compute(&s, 1, NOON);
        assert_eq!(label_of(&shows, "strip-1"), "Test: Error");
        assert_eq!(label_of(&shows, "strip-2"), "Identify");
        assert_eq!(m.next_deadline(), Some(IDENTIFY_MS));
        m.expire(TEST_MS);
        assert_eq!(label_of(&m.compute(&s, TEST_MS, NOON), "strip-1"), "Working");
    }

    #[test]
    fn a_silent_turn_goes_stale_unless_it_waits_on_the_reader() {
        let s = settings();
        let mut m = Moments::default();
        m.apply(&active("gone"), 0);
        m.apply(&active("asking"), 0);
        m.apply(&Signal::NeedsYou { turn: "asking".into(), tool_use: "q".into() }, 0);
        m.expire(STALE_TURN_MS);
        assert_eq!(m.running_turns(), 1);
        assert_eq!(label_of(&m.compute(&s, STALE_TURN_MS, NOON), "strip-1"), "Working");
    }

    #[test]
    fn breathing_starts_at_the_top_and_flash_settles() {
        let breathe = Look { rgb: [0; 3], effect: Effect::Breathe, level: 200, label: String::new(), since: 1_000 };
        assert_eq!(breathe.level_at(1_000), 200);
        assert_eq!(breathe.level_at(1_000 + BREATHE_MS / 2), 50);
        let flash = Look { effect: Effect::Flash, ..breathe };
        assert_eq!(flash.level_at(1_000), 200);
        assert_eq!(flash.level_at(1_000 + FLASH_STEP_MS), 0);
        assert_eq!(flash.level_at(1_000 + FLASH_FOR_MS + 10), 200);
        assert!(!flash.animates(1_000 + FLASH_FOR_MS));
    }

    #[test]
    fn the_gauge_goes_green_amber_red() {
        assert_eq!(gauge_colour(0.2), GAUGE_LOW);
        assert_eq!(gauge_colour(0.8), GAUGE_MID);
        assert_eq!(gauge_colour(1.0), GAUGE_HIGH);
    }
}
