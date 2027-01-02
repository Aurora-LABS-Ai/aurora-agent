//! A message sent while a reply runs: the message box keeps it, the chat shows
//! it among the steps. This carries word between the two, for the window's chat
//! and the side panel's.

use aurora_composer::Composer;
use aurora_engine_link::Attachments;
use aurora_transcript::{Chip, TranscriptView, Waiting, WaitingAsk};
use gpui_kit::{App, Entity};

/// What a message carries, as the chat draws it.
pub(crate) fn pills(attached: &Attachments) -> Vec<Chip> {
    let chip = |pill: aurora_engine_link::Pill| Chip {
        kind: pill.kind,
        title: pill.title,
        marker: pill.marker,
        hint: pill.hint,
    };
    attached.pills_at_once().into_iter().map(chip).collect()
}

/// Show what waits in the chat the message box is for.
pub(crate) fn show(composer: &Entity<Composer>, transcript: &Entity<TranscriptView>, cx: &mut App) {
    let Some((chat, waiting)) = composer.read(cx).waiting() else {
        return;
    };
    let waiting = waiting.map(|waiting| {
        let attached = Attachments {
            pictures: waiting.attached.pictures,
            chips: waiting.attached.chips,
            context: waiting.attached.context,
            ..Attachments::default()
        };
        Waiting {
            text: waiting.text,
            pictures: attached.pictures_at_once(),
            chips: pills(&attached),
            held: waiting.held,
        }
    });
    transcript.update(cx, |view, cx| view.set_waiting(&chat, waiting, cx));
}

/// What the person did with the line.
pub(crate) fn ask(composer: &Entity<Composer>, chat: &str, what: &WaitingAsk, cx: &mut App) {
    composer.update(cx, |composer, cx| {
        // The line of a chat that was just left.
        if composer.waiting().is_none_or(|(open, _)| open != chat) {
            return;
        }
        match what {
            WaitingAsk::Edit => composer.hold_waiting(cx),
            WaitingAsk::Send(text) => composer.send_waiting(Some(text.clone()), cx),
            WaitingAsk::Keep => composer.send_waiting(None, cx),
            WaitingAsk::TakeBack => composer.drop_waiting(cx),
        }
    });
}
