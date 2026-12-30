//! Today's three notification tones (`services/notifications/sound.ts`), made
//! here as a small WAV: a few sine and triangle notes with a soft start and a
//! fading end. No sound files.

use crate::saved::Tone;

const RATE: u32 = 44_100;
/// Loudest a tone gets at 100%, under full scale so it is not harsh.
const MAX_GAIN: f32 = 0.45;
/// The start of a note rises over this long, so it does not click.
const ATTACK: f32 = 0.012;
const FLOOR: f32 = 0.0001;

struct Note {
    at: f32,
    hz: f32,
    seconds: f32,
    triangle: bool,
    level: f32,
}

fn notes(tone: Tone) -> Vec<Note> {
    let note = |at, hz, seconds, triangle, level| Note { at, hz, seconds, triangle, level };
    match tone {
        Tone::Chime => vec![
            note(0., 659.25, 0.55, false, 0.9),
            note(0.12, 987.77, 0.75, false, 0.75),
        ],
        Tone::Soft => vec![
            note(0., 523.25, 0.7, false, 0.8),
            note(0., 261.63, 0.7, false, 0.35),
        ],
        Tone::Ping => vec![note(0., 1318.51, 0.28, true, 0.8)],
    }
}

/// How loud a note is `t` seconds after it starts: an exponential rise, then an
/// exponential fall to silence.
fn envelope(t: f32, seconds: f32, peak: f32) -> f32 {
    if t < 0. || t > seconds || peak <= FLOOR {
        0.
    } else if t < ATTACK {
        FLOOR * (peak / FLOOR).powf(t / ATTACK)
    } else {
        peak * (FLOOR / peak).powf((t - ATTACK) / (seconds - ATTACK))
    }
}

/// The tone at `volume` (0 to 100) as a mono 16-bit WAV file in memory, or
/// `None` when it would be silent.
pub fn wav(tone: Tone, volume: u8) -> Option<Vec<u8>> {
    let gain = f32::from(volume.min(100)) / 100. * MAX_GAIN;
    if gain <= 0. {
        return None;
    }
    let notes = notes(tone);
    let length = notes.iter().map(|n| n.at + n.seconds).fold(0., f32::max) + 0.05;
    let samples = (length * RATE as f32) as u32;
    let mut out = Vec::with_capacity(44 + samples as usize * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + samples * 2).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    for part in [16u32.to_le_bytes(), [1, 0, 1, 0], RATE.to_le_bytes(), (RATE * 2).to_le_bytes(), [2, 0, 16, 0]] {
        out.extend_from_slice(&part);
    }
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(samples * 2).to_le_bytes());
    for index in 0..samples {
        let at = index as f32 / RATE as f32;
        let mixed: f32 = notes
            .iter()
            .map(|note| {
                let t = at - note.at;
                let phase = (t * note.hz).rem_euclid(1.);
                let wave = if note.triangle {
                    1. - 4. * (phase - 0.5).abs()
                } else {
                    (phase * std::f32::consts::TAU).sin()
                };
                wave * envelope(t, note.seconds, gain * note.level)
            })
            .sum();
        out.extend_from_slice(&((mixed.clamp(-1., 1.) * f32::from(i16::MAX)) as i16).to_le_bytes());
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peak(wav: &[u8]) -> i16 {
        wav[44..]
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]).saturating_abs())
            .max()
            .unwrap_or(0)
    }

    #[test]
    fn a_tone_is_a_whole_wav_that_ends_quietly_and_follows_the_volume() {
        let loud = wav(Tone::Chime, 100).expect("sound");
        assert_eq!(&loud[..4], b"RIFF");
        let data = u32::from_le_bytes(loud[40..44].try_into().expect("size")) as usize;
        assert_eq!(data, loud.len() - 44);
        let half = wav(Tone::Chime, 50).expect("sound");
        assert!(peak(&half) < peak(&loud) && peak(&half) > 0);
        assert!(loud[loud.len() - 400..].iter().all(|b| *b == 0 || *b == 255), "it fades out");
        assert_eq!(wav(Tone::Ping, 0), None);
    }
}
