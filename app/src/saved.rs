//! The saved settings the window itself obeys, read and never written: from
//! `get_app_settings` and from today's window preferences the engine holds
//! (`client_prefs_get`, blob `aurora-agent-window-theme`). What is obeyed and
//! what is not is listed in `../FEATURES.md`.

use aurora_host::Host;
use aurora_transcript::{Options, TextPace};
use aurora_ui::ToolIconSet;
use serde_json::{json, Value};

/// Where the running turn is narrated (`Preferences → Chat → Live status`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LiveStatus {
    #[default]
    Title,
    Composer,
    Off,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Chime,
    Soft,
    Ping,
}

/// How one moment is announced (`store/settings/notifications.ts`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moment {
    pub taskbar: bool,
    pub sound: bool,
    pub tone: Tone,
    /// 0 to 100.
    pub volume: u8,
    pub only_in_background: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Saved {
    pub live_status: LiveStatus,
    /// The header flashes when a turn ends.
    pub header_flash: bool,
    pub finished: Moment,
    pub question: Moment,
    /// The model button over the words instead of under them.
    pub model_at_top: bool,
    /// Preferences → Transcript, as the chat takes it.
    pub transcript: Options,
    /// Appearance → Tool icons.
    pub tool_icons: ToolIconSet,
}

/// Today's window with nothing saved (`theme/appearance-prefs.ts`).
pub const TRANSCRIPT: Options = Options {
    spine: false,
    hide_reasoning: false,
    reasoning_live: true,
    actions_visible: false,
    work_cards: false,
    sticky_user: false,
    runs_open: false,
    glide_ms: Some(aurora_transcript::GLIDE_MS),
    timestamps: false,
    turn_summary: false,
    reply_layout: false,
    smooth_tools: true,
    live_line: false,
    text_pace: TextPace::Eased,
};

impl Default for Saved {
    fn default() -> Self {
        let moment = |tone| Moment {
            taskbar: true,
            sound: true,
            tone,
            volume: 60,
            only_in_background: true,
        };
        Self {
            live_status: LiveStatus::Title,
            header_flash: true,
            finished: moment(Tone::Chime),
            question: moment(Tone::Ping),
            model_at_top: false,
            transcript: TRANSCRIPT,
            tool_icons: ToolIconSet::default(),
        }
    }
}

fn moment(saved: &Value, fallback: Moment) -> Moment {
    let flag = |key: &str, default: bool| saved[key].as_bool().unwrap_or(default);
    Moment {
        taskbar: flag("taskbar", fallback.taskbar),
        sound: flag("sound", fallback.sound),
        tone: match saved["tone"].as_str() {
            Some("chime") => Tone::Chime,
            Some("soft") => Tone::Soft,
            Some("ping") => Tone::Ping,
            _ => fallback.tone,
        },
        volume: saved["volume"]
            .as_f64()
            .map_or(fallback.volume, |v| v.clamp(0., 100.).round() as u8),
        only_in_background: flag("soundOnlyInBackground", fallback.only_in_background),
    }
}

/// Anything missing or of the wrong kind keeps its own default.
pub fn parse(settings: &Value) -> Saved {
    let default = Saved::default();
    Saved {
        live_status: match settings["liveStatusPlace"].as_str() {
            Some("title") => LiveStatus::Title,
            Some("composer") => LiveStatus::Composer,
            Some("off") => LiveStatus::Off,
            // An old switch that had been turned off stays off.
            _ if settings["showActivityInTitle"] == false => LiveStatus::Off,
            _ => LiveStatus::Title,
        },
        header_flash: settings["notifyOnTurnComplete"]
            .as_bool()
            .unwrap_or(default.header_flash),
        finished: moment(&settings["notifications"]["finished"], default.finished),
        question: moment(&settings["notifications"]["question"], default.question),
        model_at_top: default.model_at_top,
        transcript: default.transcript,
        tool_icons: default.tool_icons,
    }
}

/// The chosen file icon pack's id (`explorerIconPack`): a shipped one or an
/// imported one; empty when none was chosen.
pub fn icon_pack(settings: &Value) -> String {
    settings["explorerIconPack"].as_str().unwrap_or_default().to_string()
}

/// The window keeps its own look choices as one saved text.
pub fn look_choices(saved: &mut Saved, prefs: &Value) {
    let Some(theme) = prefs["values"]["aurora-agent-window-theme"]
        .as_str()
        .and_then(|text| serde_json::from_str::<Value>(text).ok())
    else {
        return;
    };
    let state = &theme["state"];
    saved.model_at_top = state["modelSelectorPosition"] == "top";
    // One this build does not know is drawn as Classic, and stays saved.
    saved.tool_icons = ToolIconSet::from_id(state["toolIconSet"].as_str().unwrap_or_default());
    let flag = |key: &str, default: bool| state[key].as_bool().unwrap_or(default);
    let was = saved.transcript;
    // Today: "off" jumps, the two others glide over the saved length.
    let glide_ms = match state["transcriptWorkCardGlide"].as_str() {
        Some("off") => None,
        _ => Some(
            state["transcriptWorkCardGlideMs"]
                .as_f64()
                .map_or(aurora_transcript::GLIDE_MS, |ms| ms.clamp(150., 1000.).round() as u16),
        ),
    };
    saved.transcript = Options {
        spine: flag("transcriptSpine", was.spine),
        hide_reasoning: state["transcriptReasoning"] == "hidden",
        reasoning_live: !matches!(state["transcriptReasoning"].as_str(), Some("folded" | "hidden")),
        actions_visible: flag("transcriptActionsVisible", was.actions_visible),
        work_cards: flag("transcriptWorkCards", was.work_cards),
        sticky_user: flag("transcriptStickyUser", was.sticky_user),
        runs_open: flag("transcriptToolRunsOpen", was.runs_open),
        glide_ms,
        timestamps: flag("transcriptTimestamps", was.timestamps),
        turn_summary: flag("transcriptTurnSummary", was.turn_summary),
        reply_layout: flag("transcriptReplyLayout", was.reply_layout),
        smooth_tools: flag("transcriptSmoothTools", was.smooth_tools),
        live_line: flag("transcriptLiveLine", was.live_line),
        text_pace: match state["transcriptTextPace"].as_str() {
            Some("steady") => TextPace::Steady,
            Some("instant") => TextPace::Instant,
            Some("eased") => TextPace::Eased,
            _ => was.text_pace,
        },
    };
}

/// Read what is saved now, and the chosen icon pack's id.
pub async fn read(host: &dyn Host) -> Result<(Saved, String), String> {
    let settings = host.call("get_app_settings", json!({})).await?;
    let mut saved = parse(&settings);
    look_choices(&mut saved, &host.call("client_prefs_get", json!({})).await?);
    Ok((saved, icon_pack(&settings)))
}

/// The saved text of the imported icon packs, if any were imported.
pub async fn icon_packs(host: &dyn Host) -> Result<Option<String>, String> {
    let answer = host.call("get_setting", json!({ "key": "customIconPacks" })).await?;
    Ok(match answer {
        Value::String(text) => Some(text),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_saved_gives_todays_defaults() {
        assert_eq!(parse(&json!({})), Saved::default());
    }

    #[test]
    fn saved_choices_are_read_and_a_wrong_one_falls_back_alone() {
        let saved = parse(&json!({
            "liveStatusPlace": "composer",
            "notifyOnTurnComplete": false,
            "notifications": {
                "finished": {"sound": false, "tone": "soft", "volume": 140},
                "question": {"taskbar": false, "tone": "loud", "soundOnlyInBackground": false}
            }
        }));
        assert_eq!(saved.live_status, LiveStatus::Composer);
        assert!(!saved.header_flash);
        assert_eq!(saved.finished, Moment { sound: false, tone: Tone::Soft, volume: 100, ..Saved::default().finished });
        assert_eq!(saved.question.tone, Tone::Ping, "an unknown tone keeps the question's own");
        assert!(!saved.question.taskbar && !saved.question.only_in_background);
    }

    #[test]
    fn the_look_choices_come_from_the_windows_own_saved_text() {
        let blob = json!({"state": {"modelSelectorPosition": "top", "transcriptSpine": false,
            "transcriptReasoning": "hidden", "transcriptActionsVisible": true}});
        let prefs = json!({"values": {"aurora-agent-window-theme": blob.to_string()}});
        let mut saved = Saved::default();
        look_choices(&mut saved, &prefs);
        let chat = saved.transcript;
        assert!(saved.model_at_top && !chat.spine && chat.hide_reasoning && chat.actions_visible);
        let mut fresh = Saved::default();
        look_choices(&mut fresh, &json!({}));
        assert_eq!(fresh, Saved::default());
    }

    #[test]
    fn the_saved_tool_icons_are_read_and_an_unknown_set_is_classic() {
        let read = |set: &str| {
            let blob = json!({"state": {"toolIconSet": set}});
            let mut saved = Saved::default();
            look_choices(&mut saved, &json!({"values": {"aurora-agent-window-theme": blob.to_string()}}));
            saved.tool_icons
        };
        assert_eq!(read("isometric"), ToolIconSet::Isometric);
        assert_eq!(read("vernier"), ToolIconSet::Vernier);
        assert_eq!(read("a later one"), ToolIconSet::Classic);
    }

    #[test]
    fn the_saved_icon_pack_is_read() {
        assert_eq!(icon_pack(&json!({"explorerIconPack": "vscode"})), "vscode");
        assert_eq!(icon_pack(&json!({"explorerIconPack": "my-own"})), "my-own");
        assert_eq!(icon_pack(&json!({})), "");
    }

    #[test]
    fn every_transcript_choice_is_read() {
        let blob = json!({"state": {"transcriptSpine": true, "transcriptReasoning": "folded",
            "transcriptStickyUser": true, "transcriptWorkCards": true, "transcriptToolRunsOpen": true,
            "transcriptWorkCardGlide": "steady", "transcriptWorkCardGlideMs": 600,
            "transcriptTimestamps": true, "transcriptTurnSummary": true, "transcriptReplyLayout": true,
            "transcriptSmoothTools": false, "transcriptLiveLine": true, "transcriptTextPace": "steady"}});
        let prefs = json!({"values": {"aurora-agent-window-theme": blob.to_string()}});
        let mut saved = Saved::default();
        look_choices(&mut saved, &prefs);
        let wanted = Options {
            spine: true,
            reasoning_live: false,
            sticky_user: true,
            work_cards: true,
            runs_open: true,
            glide_ms: Some(600),
            timestamps: true,
            turn_summary: true,
            reply_layout: true,
            smooth_tools: false,
            live_line: true,
            text_pace: TextPace::Steady,
            ..TRANSCRIPT
        };
        assert_eq!(saved.transcript, wanted);
        let off = json!({"state": {"transcriptWorkCardGlide": "off"}});
        look_choices(&mut saved, &json!({"values": {"aurora-agent-window-theme": off.to_string()}}));
        assert_eq!(saved.transcript.glide_ms, None);
    }

    #[test]
    fn the_old_switch_turned_off_stays_off() {
        assert_eq!(parse(&json!({"showActivityInTitle": false})).live_status, LiveStatus::Off);
    }
}
