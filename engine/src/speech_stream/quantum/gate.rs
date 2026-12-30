//! Finds where one spoken sentence starts and ends in an open microphone.
//!
//! The Rust form of Agent Studio's `utterance-gate.ts` and `loudness.ts`, with
//! the same numbers. Loudness is judged against the room, so a fan or a humming
//! microphone does not count as talking. The pause that ends a sentence is
//! short after a finished one and longer in the middle of one, because people
//! stop to think.

use std::collections::VecDeque;

pub const RATE: usize = 16_000;

/// Shorter sounds are clicks and coughs.
const START_MS: f32 = 120.0;
/// Sound from just before the start, so the first syllable is never cut.
const BEFORE_START_MS: f32 = 450.0;
const PAUSE_AFTER_SENTENCE_MS: f32 = 750.0;
const PAUSE_MID_SENTENCE_MS: f32 = 1_300.0;
/// Steady sound that gives no words this long is the room, not a person.
const NO_WORDS_MS: f32 = 6_000.0;
const LONGEST_MS: f32 = 120_000.0;

/// Mains hum and rumble below this can be as loud as quiet speech.
const BELOW_VOICE_HZ: f32 = 200.0;
const ROOM_MEMORY_MS: f32 = 3_000.0;
/// Assumed until the room has been heard, so words spoken right after opening count.
const QUIET_ROOM: f32 = 0.002;
const QUIETEST_SPEECH: f32 = 0.006;
const OVER_ROOM: f32 = 2.5;

#[derive(Debug, PartialEq)]
pub enum GateEvent {
    /// A sentence began; this is its sound so far.
    Start(Vec<f32>),
    /// More sound of the open sentence.
    Sound(Vec<f32>),
    /// The sentence is over.
    End,
    /// It was the room, not a person. Forget the sentence.
    Drop,
}

fn duration_ms(samples: usize) -> f32 {
    samples as f32 * 1000.0 / RATE as f32
}

/// How loud the microphone is where voices are, against the quietest moment of
/// the last seconds. Speech has gaps, so talking never becomes "the room",
/// while a fan that starts does within that time.
struct Loudness {
    /// Two gentle filter steps, each its last input and output.
    steps: [(f32, f32); 2],
    /// Level and length of the recent pieces.
    recent: VecDeque<(f32, f32)>,
}

impl Loudness {
    fn new() -> Self {
        Self {
            steps: [(0.0, 0.0); 2],
            recent: VecDeque::from([(QUIET_ROOM, ROOM_MEMORY_MS)]),
        }
    }

    fn is_voice(&mut self, piece: &[f32]) -> bool {
        let level = self.measure(piece);
        self.recent.push_back((level, duration_ms(piece.len())));
        let mut total: f32 = self.recent.iter().map(|(_, ms)| ms).sum();
        while self.recent.len() > 1 && total - self.recent[0].1 >= ROOM_MEMORY_MS {
            total -= self.recent.pop_front().map_or(0.0, |(_, ms)| ms);
        }
        let room = self.recent.iter().map(|(level, _)| *level).fold(f32::INFINITY, f32::min);
        level > QUIETEST_SPEECH.max(room * OVER_ROOM)
    }

    fn measure(&mut self, piece: &[f32]) -> f32 {
        if piece.is_empty() {
            return 0.0;
        }
        let keep = 1.0 / (1.0 + 2.0 * std::f32::consts::PI * BELOW_VOICE_HZ / RATE as f32);
        let mut sum = 0.0;
        for sample in piece {
            let mut value = if sample.is_finite() { *sample } else { 0.0 };
            for (input, output) in &mut self.steps {
                *output = keep * (*output + value - *input);
                *input = value;
                value = *output;
            }
            sum += value * value;
        }
        (sum / piece.len() as f32).sqrt()
    }
}

pub struct Gate {
    loudness: Loudness,
    speaking: bool,
    loud_ms: f32,
    quiet_ms: f32,
    spoken_ms: f32,
    words: String,
    before: VecDeque<Vec<f32>>,
}

impl Gate {
    pub fn new() -> Self {
        Self {
            loudness: Loudness::new(),
            speaking: false,
            loud_ms: 0.0,
            quiet_ms: 0.0,
            spoken_ms: 0.0,
            words: String::new(),
            before: VecDeque::new(),
        }
    }

    /// The live words so far; they decide how long a pause may be.
    pub fn heard(&mut self, words: &str) {
        self.words = words.to_string();
    }

    pub fn push(&mut self, piece: Vec<f32>) -> Vec<GateEvent> {
        let ms = duration_ms(piece.len());
        let loud = self.loudness.is_voice(&piece);

        if !self.speaking {
            self.before.push_back(piece);
            while self.before.len() > 1
                && duration_ms(self.before.iter().skip(1).map(Vec::len).sum()) >= BEFORE_START_MS
            {
                self.before.pop_front();
            }
            self.loud_ms = if loud { self.loud_ms + ms } else { 0.0 };
            if self.loud_ms < START_MS {
                return Vec::new();
            }
            let sound: Vec<f32> = self.before.drain(..).flatten().collect();
            self.speaking = true;
            self.quiet_ms = 0.0;
            self.spoken_ms = duration_ms(sound.len());
            self.words.clear();
            return vec![GateEvent::Start(sound)];
        }

        self.spoken_ms += ms;
        self.quiet_ms = if loud { 0.0 } else { self.quiet_ms + ms };
        let mut events = vec![GateEvent::Sound(piece)];
        if self.words.is_empty() && self.spoken_ms > NO_WORDS_MS {
            self.close();
            events.push(GateEvent::Drop);
            return events;
        }
        let pause = if ends_a_sentence(&self.words) {
            PAUSE_AFTER_SENTENCE_MS
        } else {
            PAUSE_MID_SENTENCE_MS
        };
        if self.quiet_ms >= pause || self.spoken_ms >= LONGEST_MS {
            self.close();
            events.push(GateEvent::End);
        }
        events
    }

    fn close(&mut self) {
        self.speaking = false;
        self.loud_ms = 0.0;
        self.before.clear();
    }
}

/// `.`, `!`, `?` or the Hindi `।`, with or without a closing quote or bracket.
fn ends_a_sentence(words: &str) -> bool {
    words
        .strip_suffix(['"', '\'', ')', ']'])
        .unwrap_or(words)
        .ends_with(['.', '!', '?', '।'])
}

#[cfg(test)]
mod tests {
    use super::*;

    const PIECE: usize = 1024;

    /// A 400 Hz tone, in the range of a voice.
    fn voice(pieces: usize) -> Vec<Vec<f32>> {
        tone(400.0, 0.1, pieces)
    }

    fn tone(hz: f32, level: f32, pieces: usize) -> Vec<Vec<f32>> {
        let wave: Vec<f32> = (0..pieces * PIECE)
            .map(|at| level * (2.0 * std::f32::consts::PI * hz * at as f32 / RATE as f32).sin())
            .collect();
        wave.chunks(PIECE).map(<[f32]>::to_vec).collect()
    }

    fn silence(pieces: usize) -> Vec<Vec<f32>> {
        vec![vec![0.0; PIECE]; pieces]
    }

    fn push_all(gate: &mut Gate, pieces: Vec<Vec<f32>>) -> Vec<GateEvent> {
        pieces.into_iter().flat_map(|piece| gate.push(piece)).collect()
    }

    /// Pieces of silence until the sentence ends.
    fn pause_length(words: &str) -> usize {
        let mut gate = Gate::new();
        push_all(&mut gate, voice(10));
        gate.heard(words);
        (1..100)
            .find(|_| gate.push(vec![0.0; PIECE]).contains(&GateEvent::End))
            .expect("silence ends the sentence")
    }

    #[test]
    fn silence_and_a_click_start_nothing() {
        let mut gate = Gate::new();
        assert!(push_all(&mut gate, silence(50)).is_empty());
        assert!(push_all(&mut gate, voice(1)).is_empty());
        assert!(push_all(&mut gate, silence(50)).is_empty());
    }

    #[test]
    fn low_hum_is_not_a_voice() {
        assert!(push_all(&mut Gate::new(), tone(50.0, 0.05, 60)).is_empty());
    }

    #[test]
    fn a_sentence_starts_with_the_sound_from_just_before_it() {
        let mut gate = Gate::new();
        push_all(&mut gate, silence(20));
        let events = push_all(&mut gate, voice(2));
        let [GateEvent::Start(sound)] = &events[..] else {
            panic!("expected one start, got {} events", events.len());
        };
        assert!(sound.len() > 2 * PIECE, "the lead-in is missing");
        assert!(duration_ms(sound.len()) < BEFORE_START_MS + 2.0 * duration_ms(PIECE));
    }

    #[test]
    fn a_finished_sentence_ends_sooner_than_an_unfinished_one() {
        let finished = duration_ms(pause_length("Open the file.") * PIECE);
        let unfinished = duration_ms(pause_length("Open the") * PIECE);
        assert!((750.0..900.0).contains(&finished), "{finished}");
        assert!((1_300.0..1_450.0).contains(&unfinished), "{unfinished}");
        assert_eq!(pause_length("He said \"go.\""), pause_length("Go!"));
    }

    #[test]
    fn steady_sound_without_words_is_dropped() {
        let mut gate = Gate::new();
        // Swelling, so it never becomes the room.
        let events: Vec<GateEvent> = (0..110)
            .flat_map(|at| gate.push(if at % 4 == 3 { vec![0.0; PIECE] } else { voice(1).remove(0) }))
            .collect();
        assert!(events.contains(&GateEvent::Drop));
        assert!(!events.contains(&GateEvent::End));
    }
}
