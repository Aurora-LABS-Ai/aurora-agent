//! Sample handling, as today's capture and playback do it.

use base64::{engine::general_purpose::STANDARD, Engine as _};

/// What the speech engines hear.
pub const HEARD_RATE: u32 = 16_000;
/// What `read_aloud_speak` returns.
pub const SPOKEN_RATE: u32 = 24_000;

/// Interleaved frames to one channel.
pub fn to_mono(samples: &[f32], channels: usize) -> Vec<f32> {
    if channels <= 1 {
        return samples.to_vec();
    }
    samples
        .chunks_exact(channels)
        .map(|frame| frame.iter().sum::<f32>() / channels as f32)
        .collect()
}

/// Linear resampling, the same as today's `resampleLinear`.
pub fn resample(samples: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || samples.is_empty() {
        return samples.to_vec();
    }
    let ratio = f64::from(from) / f64::from(to);
    let length = ((samples.len() as f64 / ratio).round() as usize).max(1);
    (0..length)
        .map(|i| {
            let at = i as f64 * ratio;
            let before = (at.floor() as usize).min(samples.len() - 1);
            let after = (before + 1).min(samples.len() - 1);
            let weight = (at - before as f64) as f32;
            samples[before] * (1.0 - weight) + samples[after] * weight
        })
        .collect()
}

/// The meter's next value: loudness amplified into a visible range, up fast on
/// a syllable and down gently.
pub fn level(previous: f32, block: &[f32]) -> f32 {
    if block.is_empty() {
        return previous;
    }
    let rms = (block.iter().map(|s| s * s).sum::<f32>() / block.len() as f32).sqrt();
    let target = (rms * 3.4).min(1.0);
    let k = if target > previous { 0.4 } else { 0.12 };
    previous + (target - previous) * k
}

/// Little-endian `f32` samples as the base64 the speech commands take.
pub fn to_base64(samples: &[f32]) -> String {
    let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
    STANDARD.encode(bytes)
}

/// The spoken sound (`read_aloud_speak`): base64 of 16-bit mono samples.
pub fn from_spoken(encoded: &str) -> Result<Vec<f32>, String> {
    let bytes = STANDARD
        .decode(encoded)
        .map_err(|error| format!("The spoken sound could not be read: {error}"))?;
    Ok(bytes
        .chunks_exact(2)
        .map(|pair| f32::from(i16::from_le_bytes([pair[0], pair[1]])) / 32_768.0)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stereo_recording_at_48k_becomes_16k_mono() {
        // One second of a made-up tone, the same on both sides.
        let tone: Vec<f32> = (0..48_000)
            .flat_map(|i| {
                let s = (i as f32 * 0.05).sin();
                [s, s]
            })
            .collect();
        let mono = to_mono(&tone, 2);
        assert_eq!(mono.len(), 48_000);
        let heard = resample(&mono, 48_000, HEARD_RATE);
        assert_eq!(heard.len(), 16_000);
        assert!((heard[100] - mono[300]).abs() < 1e-6);
    }

    #[test]
    fn the_meter_rises_fast_and_falls_gently() {
        let loud = vec![0.5; 512];
        let up = level(0.0, &loud);
        assert!((up - 0.4).abs() < 1e-6);
        let down = level(up, &[0.0; 512]);
        assert!(down < up && down > up * 0.8);
    }

    #[test]
    fn spoken_samples_come_back_from_the_wire() {
        let wire = STANDARD.encode([0u8, 0x40, 0, 0xC0]);
        assert_eq!(from_spoken(&wire).unwrap(), vec![0.5, -0.5]);
        assert!(from_spoken("not base64!").is_err());
    }
}
