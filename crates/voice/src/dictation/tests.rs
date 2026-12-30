//! Each path of a recording, with made-up events and audio.

use serde_json::{json, Map, Value};

use super::*;
use crate::sentence;

/// The message box as a string with the caret at its end.
#[derive(Default)]
struct Box_(String);

impl MessageBox for Box_ {
    fn append(&mut self, words: &str) {
        self.0.push_str(words);
    }
    fn replace(&mut self, previous: &str, next: &str) -> String {
        let change = sentence::replace(&self.0, previous, next);
        self.0.truncate(self.0.len() - change.remove);
        self.0.push_str(&change.insert);
        change.shown
    }
}

fn settings(value: Value) -> SpeechSettings {
    let map: Map<String, Value> = value.as_object().cloned().unwrap_or_default();
    SpeechSettings::from_app(&map)
}

fn phonon() -> SpeechSettings {
    settings(json!({
        "speechEnabled": true, "speechMode": "live", "speechRuntimePath": "C:/made-up",
        "speechLive": { "phononModelPath": "C:/made-up/p.gguf" },
    }))
}

fn on_stop() -> SpeechSettings {
    settings(json!({ "speechEnabled": true, "speechModelPath": "C:/made-up/m.gguf",
        "speechDevicePreference": "gpu" }))
}

fn event(session: &str, kind: StreamKind, text: &str) -> Input {
    Input::Stream(StreamEvent { session: session.into(), kind, text: text.into() })
}

/// A quarter second and a bit of a made-up tone.
fn tone() -> Vec<f32> {
    (0..4_800).map(|i| (i as f32 * 0.2).sin() * 0.3).collect()
}

fn notices(out: &[Do]) -> Vec<&str> {
    out.iter()
        .filter_map(|d| match d {
            Do::Notice(n) => Some(n.text.as_str()),
            _ => None,
        })
        .collect()
}

#[test]
fn the_first_click_asks_before_the_microphone_opens() {
    let (mut d, mut b) = (Dictation::new(phonon(), false), Box_::default());
    d.handle(Input::Click, &mut b);
    assert_eq!(d.phase(), Phase::Asking);
    d.handle(Input::Refuse, &mut b);
    assert_eq!(d.phase(), Phase::Idle);
    d.handle(Input::Click, &mut b);
    let out = d.handle(Input::Allow { remember: true }, &mut b);
    assert_eq!(out[0], Do::RememberPermission);
    assert!(matches!(out[1], Do::Arm(_)));
    assert!(!out.contains(&Do::OpenMic), "not before the program is started");
}

#[test]
fn phonon_holds_audio_until_ready_and_rewrites_the_open_sentence() {
    let mut d = Dictation::new(phonon(), true);
    let mut b = Box_("Note:".into());
    d.handle(Input::Click, &mut b);
    let out = d.handle(Input::Armed(Ok("s1".into())), &mut b);
    assert_eq!(out, [Do::Silence, Do::OpenMic]);
    d.handle(Input::Mic(Ok(())), &mut b);
    assert_eq!(d.phase(), Phase::Recording);
    assert!(d.handle(Input::Audio(tone()), &mut b).is_empty(), "held");
    let out = d.handle(event("s1", StreamKind::Ready, ""), &mut b);
    assert!(matches!(&out[0], Do::Write { session, .. } if session == "s1"));
    d.handle(event("s1", StreamKind::Revise, "settings for the"), &mut b);
    d.handle(event("s1", StreamKind::Revise, "settings file and"), &mut b);
    d.handle(event("other", StreamKind::Commit, "not ours"), &mut b);
    d.handle(event("s1", StreamKind::Commit, "Settings file and run."), &mut b);
    d.handle(event("s1", StreamKind::Revise, "Then stop"), &mut b);
    assert_eq!(b.0, "Note: Settings file and run. Then stop");
    let out = d.handle(Input::Click, &mut b);
    assert_eq!(out, [Do::CloseMic, Do::Stop("s1".into())]);
    assert_eq!(d.phase(), Phase::Transcribing);
    // The program exits; "Keep model loaded" starts the next one.
    let out = d.handle(event("s1", StreamKind::Final, ""), &mut b);
    assert!(matches!(out[..], [Do::Arm(_)]));
    assert_eq!(d.phase(), Phase::Idle);
}

#[test]
fn a_stop_before_the_model_is_ready_still_sends_what_was_said() {
    let (mut d, mut b) = (Dictation::new(phonon(), true), Box_::default());
    d.handle(Input::Click, &mut b);
    d.handle(Input::Armed(Ok("s1".into())), &mut b);
    d.handle(Input::Mic(Ok(())), &mut b);
    d.handle(Input::Audio(tone()), &mut b);
    assert_eq!(d.handle(Input::Click, &mut b), [Do::CloseMic]);
    let out = d.handle(event("s1", StreamKind::Ready, ""), &mut b);
    assert!(matches!(out[..], [Do::Write { .. }, Do::Stop(_)]));
}

#[test]
fn a_program_that_dies_while_recording_says_so_and_is_not_restarted() {
    let (mut d, mut b) = (Dictation::new(phonon(), true), Box_::default());
    d.handle(Input::Click, &mut b);
    d.handle(Input::Armed(Ok("s1".into())), &mut b);
    d.handle(Input::Mic(Ok(())), &mut b);
    // Never ready: a wrong model file would otherwise restart for ever.
    let out = d.handle(event("s1", StreamKind::Final, ""), &mut b);
    assert_eq!(out[0], Do::CloseMic);
    assert!(notices(&out)[0].contains("stopped unexpectedly"));
    assert!(!out.iter().any(|d| matches!(d, Do::Arm(_))));
    assert_eq!(d.phase(), Phase::Idle);
}

#[test]
fn r2t2_waits_for_its_model_and_adds_only_the_held_back_words() {
    let s = settings(json!({
        "speechEnabled": true, "speechMode": "live",
        "speechLive": { "engine": "r2t2", "runtimePath": "C:/made-up", "modelPath": "C:/made-up/m" },
    }));
    let (mut d, mut b) = (Dictation::new(s, true), Box_::default());
    d.handle(Input::Click, &mut b);
    d.handle(Input::Armed(Ok("s1".into())), &mut b);
    assert_eq!(d.phase(), Phase::Loading);
    assert_eq!(d.handle(event("s1", StreamKind::Ready, ""), &mut b), [Do::Silence, Do::OpenMic]);
    d.handle(Input::Mic(Ok(())), &mut b);
    assert!(matches!(d.handle(Input::Audio(tone()), &mut b)[..], [Do::Write { .. }]));
    d.handle(event("s1", StreamKind::Words, "Some call"), &mut b);
    d.handle(event("s1", StreamKind::Words, " me"), &mut b);
    d.handle(Input::Click, &mut b);
    let out = d.handle(event("s1", StreamKind::Final, "Some call me nature."), &mut b);
    assert_eq!(b.0, "Some call me nature.");
    assert!(matches!(out[..], [Do::Arm(_)]));
    // The next one, waiting, is let go after the idle time.
    let out = d.handle(Input::Armed(Ok("s2".into())), &mut b);
    let Some(&Do::Idle { timer, .. }) = out.first() else { panic!("{out:?}") };
    assert_eq!(d.handle(Input::IdleOver { timer }, &mut b), [Do::Cancel("s2".into())]);
}

#[test]
fn on_stop_checks_the_setup_falls_back_from_a_missing_gpu_and_inserts() {
    let (mut d, mut b) = (Dictation::new(on_stop(), true), Box_::default());
    let out = d.handle(Input::Click, &mut b);
    assert!(matches!(&out[1], Do::Validate(r) if r["devicePreference"] == "gpu"));
    let out = d.handle(Input::Validated(Ok(json!({ "ready": false, "gpuAvailable": false }))), &mut b);
    assert!(matches!(&out[0], Do::Validate(r) if r["devicePreference"] == "auto"));
    let out = d.handle(Input::Validated(Ok(json!({ "ready": true }))), &mut b);
    assert_eq!(out, [Do::Silence, Do::OpenMic]);
    d.handle(Input::Mic(Ok(())), &mut b);
    d.handle(Input::Audio(tone()), &mut b);
    let out = d.handle(Input::Click, &mut b);
    assert!(matches!(&out[2], Do::Transcribe(r) if r["language"] == "auto"));
    let out = d.handle(Input::Transcribed(Ok("  Hello.  ".into())), &mut b);
    assert_eq!(out, [Do::Insert("Hello.".into())]);
}

#[test]
fn a_short_recording_and_a_refused_microphone_say_why() {
    let (mut d, mut b) = (Dictation::new(on_stop(), true), Box_::default());
    d.handle(Input::Click, &mut b);
    d.handle(Input::Validated(Ok(json!({ "ready": true }))), &mut b);
    d.handle(Input::Mic(Ok(())), &mut b);
    d.handle(Input::Audio(vec![0.0; 100]), &mut b);
    let out = d.handle(Input::Click, &mut b);
    assert_eq!(notices(&out), ["Recording was too short."]);
    d.handle(Input::Click, &mut b);
    d.handle(Input::Validated(Ok(json!({ "ready": true }))), &mut b);
    let out = d.handle(Input::Mic(Err("Microphone access was blocked.".into())), &mut b);
    assert_eq!(out[0], Do::CloseMic);
    assert_eq!(d.phase(), Phase::Idle);
}

#[test]
fn turning_voice_off_lets_the_waiting_program_go() {
    let (mut d, mut b) = (Dictation::new(phonon(), true), Box_::default());
    d.handle(Input::Click, &mut b);
    d.handle(Input::Armed(Ok("s1".into())), &mut b);
    d.handle(Input::Mic(Ok(())), &mut b);
    d.handle(Input::Click, &mut b);
    d.handle(event("s1", StreamKind::Final, ""), &mut b);
    let mut out = Vec::new();
    d.set_settings(on_stop(), &mut out);
    assert!(out.is_empty(), "the re-armed one had not answered yet");
    // Its answer, arriving late, is cancelled.
    assert_eq!(d.handle(Input::Armed(Ok("s2".into())), &mut b), [Do::Cancel("s2".into())]);
}
