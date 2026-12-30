//! What the Lights page saves: `lights.json` in Aurora's data folder.
//!
//! Owned here, not in the settings database, so the lights thread reads it
//! without the window and both hosts see the same file. Defaults are the
//! picked probe (`Documents/aurora-lights-settings-designs.html`, 01).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The six moments, in priority order: when two want the same strip, the
/// earlier one wins.
pub const MOMENT_ORDER: [MomentKind; 6] = [
    MomentKind::NeedsYou,
    MomentKind::Error,
    MomentKind::CommandFinished,
    MomentKind::Done,
    MomentKind::Recording,
    MomentKind::Working,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MomentKind {
    NeedsYou,
    Error,
    CommandFinished,
    Done,
    Recording,
    Working,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Effect {
    Solid,
    Breathe,
    Flash,
}

/// Where a moment shows: the strips by id, or every strip.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind", content = "ids")]
pub enum Target {
    All,
    Strips(Vec<String>),
}

impl Target {
    pub fn includes(&self, strip_id: &str) -> bool {
        match self {
            Target::All => true,
            Target::Strips(ids) => ids.iter().any(|id| id == strip_id),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Moment {
    pub kind: MomentKind,
    pub enabled: bool,
    pub target: Target,
    /// `#rrggbb`.
    pub colour: String,
    pub effect: Effect,
    /// Command finished only: the colour when the command failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fail_colour: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Strip {
    /// Stable id the moments point at.
    pub id: String,
    pub name: String,
    /// Bluetooth address, `AA:BB:CC:DD:EE:FF`.
    pub address: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuietHours {
    pub enabled: bool,
    /// `HH:MM`, local time.
    pub start: String,
    pub end: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Live {
    /// Brightness follows how fast the reply's words arrive.
    pub stream_breathe: bool,
    pub stream_strips: Target,
    /// Brightness rises with the turns running beyond the first.
    pub background: bool,
    pub background_strips: Target,
    /// Green to red as the open chat fills its context window.
    pub context_gauge: bool,
    pub context_strips: Target,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LightsSettings {
    /// Preferences → General → Lights: the whole feature. Off: no lights
    /// thread, no Bluetooth at start, no Lights page (Alvan, 2026-11-05).
    /// Off for a fresh install; a `lights.json` written before this existed
    /// belongs to someone who set lights up, so it reads as on.
    #[serde(default = "feature_on_for_existing_files")]
    pub feature_enabled: bool,
    /// The Lights page's own switch: the feature stays loaded, the strips are
    /// let go. Off: Aurora never touches the strips and holds no connection.
    pub enabled: bool,
    pub strips: Vec<Strip>,
    pub quiet_hours: QuietHours,
    /// One per kind, in [`MOMENT_ORDER`].
    pub moments: Vec<Moment>,
    pub live: Live,
}

fn feature_on_for_existing_files() -> bool {
    true
}

fn moment(kind: MomentKind, target: Target, colour: &str, effect: Effect) -> Moment {
    Moment { kind, enabled: true, target, colour: colour.to_string(), effect, fail_colour: None }
}

impl Default for LightsSettings {
    fn default() -> Self {
        // Probe 01's defaults. With no strips yet, "the side strip" is the
        // second one found and "the main strip" the first; until then the
        // ids simply match nothing.
        let main = || Target::Strips(vec!["strip-1".into()]);
        let side = || Target::Strips(vec!["strip-2".into()]);
        Self {
            feature_enabled: false,
            enabled: true,
            strips: Vec::new(),
            quiet_hours: QuietHours { enabled: true, start: "00:00".into(), end: "08:00".into() },
            moments: vec![
                moment(MomentKind::NeedsYou, side(), "#ffb340", Effect::Breathe),
                moment(MomentKind::Error, Target::All, "#ff5a52", Effect::Solid),
                Moment {
                    fail_colour: Some("#ff5a52".into()),
                    ..moment(MomentKind::CommandFinished, side(), "#4fd18b", Effect::Flash)
                },
                moment(MomentKind::Done, Target::All, "#4fd18b", Effect::Solid),
                moment(MomentKind::Recording, Target::All, "#a77bff", Effect::Solid),
                moment(MomentKind::Working, main(), "#3c7dff", Effect::Breathe),
            ],
            live: Live {
                stream_breathe: false,
                stream_strips: main(),
                background: false,
                background_strips: side(),
                context_gauge: false,
                context_strips: side(),
            },
        }
    }
}

impl LightsSettings {
    /// Every moment present once, in priority order; unknown or doubled ones
    /// dropped and missing ones filled from the defaults. A file edited by
    /// hand, or written by an older Aurora, still reads as a whole page.
    pub fn normalised(mut self) -> Self {
        let defaults = LightsSettings::default();
        let mut moments = Vec::with_capacity(MOMENT_ORDER.len());
        for kind in MOMENT_ORDER {
            let found = self.moments.iter().find(|m| m.kind == kind).cloned();
            let fallback = defaults.moments.iter().find(|m| m.kind == kind).cloned();
            if let Some(m) = found.or(fallback) {
                moments.push(m);
            }
        }
        self.moments = moments;
        self
    }

    pub fn moment(&self, kind: MomentKind) -> Option<&Moment> {
        self.moments.iter().find(|m| m.kind == kind)
    }
}

pub fn settings_file() -> PathBuf {
    crate::paths::config_dir().join("lights.json")
}

/// The saved settings, or the defaults when there is no file yet. A file that
/// cannot be read is an error, never silently replaced by defaults: that
/// would wipe the user's strips on the next save.
pub fn load_from(path: &Path) -> Result<LightsSettings, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str::<LightsSettings>(&text)
            .map(LightsSettings::normalised)
            .map_err(|e| format!("{} could not be read: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(LightsSettings::default()),
        Err(e) => Err(format!("{} could not be opened: {e}", path.display())),
    }
}

/// Write-then-rename, so a crash mid-save leaves the old file whole.
pub fn save_to(path: &Path, settings: &LightsSettings) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let text = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
}

/// `#rrggbb` → RGB. `None` for anything else.
pub fn parse_colour(text: &str) -> Option<[u8; 3]> {
    let hex = text.trim().strip_prefix('#')?;
    if hex.len() != 6 {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}

/// Minutes past midnight for `HH:MM`.
pub fn parse_clock(text: &str) -> Option<u16> {
    let (h, m) = text.trim().split_once(':')?;
    let (h, m): (u16, u16) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_have_every_moment_in_priority_order() {
        let kinds: Vec<_> = LightsSettings::default().moments.iter().map(|m| m.kind).collect();
        assert_eq!(kinds, MOMENT_ORDER.to_vec());
    }

    #[test]
    fn normalising_fills_missing_moments_and_drops_doubles() {
        let mut s = LightsSettings::default();
        s.moments.retain(|m| m.kind != MomentKind::Done);
        let first_error = s.moments[1].clone();
        s.moments.push(Moment { colour: "#000000".into(), ..first_error.clone() });
        s.moments.reverse();
        let n = s.normalised();
        assert_eq!(n.moments.iter().map(|m| m.kind).collect::<Vec<_>>(), MOMENT_ORDER.to_vec());
        assert_eq!(n.moment(MomentKind::Error).map(|m| m.colour.as_str()), Some("#000000"));
    }

    #[test]
    fn round_trips_through_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lights.json");
        assert_eq!(load_from(&path).unwrap(), LightsSettings::default());
        let mut s = LightsSettings::default();
        s.strips.push(Strip { id: "strip-1".into(), name: "Middle".into(), address: "FF:FF:11:7A:AF:53".into() });
        save_to(&path, &s).unwrap();
        assert_eq!(load_from(&path).unwrap(), s);
    }

    /// Off for a fresh install; a file from before the switch existed (Alvan's,
    /// with his strips in it) keeps the feature on.
    #[test]
    fn the_feature_is_off_fresh_and_on_for_an_older_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lights.json");
        assert!(!load_from(&path).unwrap().feature_enabled);
        let mut older = serde_json::to_value(LightsSettings::default()).unwrap();
        older.as_object_mut().unwrap().remove("featureEnabled");
        std::fs::write(&path, older.to_string()).unwrap();
        assert!(load_from(&path).unwrap().feature_enabled);
    }

    #[test]
    fn a_broken_file_is_an_error_not_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lights.json");
        std::fs::write(&path, "{ not json").unwrap();
        assert!(load_from(&path).is_err());
    }

    #[test]
    fn parses_colours_and_clock_times() {
        assert_eq!(parse_colour("#3c7dff"), Some([0x3c, 0x7d, 0xff]));
        assert_eq!(parse_colour("3c7dff"), None);
        assert_eq!(parse_colour("#3c7d"), None);
        assert_eq!(parse_clock("08:30"), Some(510));
        assert_eq!(parse_clock("24:00"), None);
    }

    #[test]
    fn targets_name_strips_or_all() {
        assert!(Target::All.includes("x"));
        assert!(Target::Strips(vec!["a".into()]).includes("a"));
        assert!(!Target::Strips(vec!["a".into()]).includes("b"));
    }
}
