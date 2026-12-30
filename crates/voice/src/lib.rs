//! Voice for the native window: dictation into the message box and replies
//! read aloud. The logic of today's `useAgentSpeech.ts`, `speech-stream.ts`
//! and `read-aloud.ts`, with no GPUI in it: the message box drives it and
//! draws it.
//!
//! The engine does the speech (`engine/src/speech*`, `read_aloud`); this
//! crate captures the microphone and plays the sound.

pub mod audio;
pub mod dictation;
mod device;
pub mod reader;
pub mod sentence;
pub mod settings;
pub mod spoken;

pub use device::{CpalMicrophone, CpalSpeaker, Microphone, Recording, Speaker};
pub use dictation::{Dictation, Do, Input, Notice, Phase, StreamEvent, StreamKind};
pub use reader::{Reader, Say};
pub use settings::{ReadAloudSettings, SpeechSettings};
