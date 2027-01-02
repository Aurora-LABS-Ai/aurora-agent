//! Words selected in a chat go to the message box under that chat, from the
//! right-click menu the transcript draws.

use aurora_composer::Composer;
use aurora_transcript::{Selected, TranscriptView};
use gpui_kit::{App, Entity};

pub fn offer(transcript: &Entity<TranscriptView>, composer: &Entity<Composer>, cx: &mut App) {
    let composer = composer.downgrade();
    transcript.update(cx, |view, cx| {
        view.offer_selected(
            move |selected, window, cx| {
                let (words, quote) = match selected {
                    Selected::Words(words) => (words, false),
                    Selected::Quote(words) => (words, true),
                };
                let added = composer
                    .update(cx, |composer, cx| composer.add_chat_words(&words, quote, window, cx));
                if let Err(error) = added {
                    crate::app_log::warn(&format!("the selected words were not added: {error}"));
                }
            },
            cx,
        );
    });
}
