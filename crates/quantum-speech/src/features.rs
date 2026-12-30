//! Sound to log-mel features, as Kaldi computes them: 25 ms windows every 10 ms,
//! 80 bands from 20 to 7600 Hz. The model was trained on exactly this.

use crate::math::share;
use std::f64::consts::PI;

pub const BANDS: usize = 80;
pub const RATE: usize = 16_000;
const WINDOW: usize = 400;
const STEP: usize = 160;
const FFT: usize = 512;
const LOWEST_HZ: f64 = 20.0;
const HIGHEST_HZ: f64 = 7_600.0;
const PRE_EMPHASIS: f32 = 0.97;

pub struct Features {
    window: Vec<f32>,
    /// For each band: its first frequency bin and the weights from there.
    bands: Vec<(usize, Vec<f32>)>,
    turns: Vec<(f32, f32)>,
}

impl Features {
    pub fn new() -> Features {
        let window = (0..WINDOW).map(|i| (0.5 - 0.5 * (2.0 * PI * i as f64 / (WINDOW - 1) as f64).cos()).powf(0.85) as f32).collect();
        let mel = |hz: f64| 1127.0 * (1.0 + hz / 700.0).ln();
        let width = (mel(HIGHEST_HZ) - mel(LOWEST_HZ)) / (BANDS + 1) as f64;
        let bands = (0..BANDS)
            .map(|band| {
                let left = mel(LOWEST_HZ) + band as f64 * width;
                let weight = |bin: usize| {
                    let place = (mel((bin * RATE) as f64 / FFT as f64) - left) / width;
                    (if place <= 1.0 { place } else { 2.0 - place }) as f32
                };
                let inside: Vec<usize> = (0..FFT / 2).filter(|&bin| weight(bin) > 0.0).collect();
                (inside.first().copied().unwrap_or(0), inside.into_iter().map(weight).collect())
            })
            .collect();
        let turns = (0..FFT / 2).map(|i| (2.0 * PI * i as f64 / FFT as f64).sin_cos()).map(|(sin, cos)| (cos as f32, -sin as f32)).collect();
        Features { window, bands, turns }
    }

    /// One row of `BANDS` values per 10 ms.
    pub fn of(&self, sound: &[f32]) -> Vec<f32> {
        let mut out = vec![0.0; (sound.len() + STEP / 2) / STEP * BANDS];
        let work = out.len() * FFT / 2;
        share(&mut out, 32 * BANDS, work, |at, rows| {
            rows.chunks_exact_mut(BANDS).enumerate().for_each(|(row, out)| out.copy_from_slice(&self.row(sound, at * 32 + row)));
        });
        out
    }

    fn row(&self, sound: &[f32], row: usize) -> Vec<f32> {
        // Windows are centred on their step; past either end the sound is mirrored.
        let start = (row * STEP + STEP / 2) as isize - (WINDOW / 2) as isize;
        let mut frame: Vec<f32> = (0..WINDOW as isize).map(|i| sound[mirrored(start + i, sound.len() as isize)]).collect();
        let mean = frame.iter().sum::<f32>() / WINDOW as f32;
        frame.iter_mut().for_each(|value| *value -= mean);
        for i in (1..WINDOW).rev() {
            frame[i] -= PRE_EMPHASIS * frame[i - 1];
        }
        frame[0] -= PRE_EMPHASIS * frame[0];

        let mut wave = [(0f32, 0f32); FFT];
        for (i, (value, window)) in frame.iter().zip(&self.window).enumerate() {
            wave[i.reverse_bits() >> (usize::BITS - FFT.ilog2())].0 = value * window;
        }
        self.transform(&mut wave);
        let power: Vec<f32> = wave[..FFT / 2].iter().map(|(re, im)| re * re + im * im).collect();
        let band = |(first, weights): &(usize, Vec<f32>)| {
            let energy: f32 = weights.iter().zip(&power[*first..]).map(|(weight, power)| weight * power).sum();
            energy.max(f32::EPSILON).ln()
        };
        self.bands.iter().map(band).collect()
    }

    /// Fast Fourier transform in place; the input is already in bit-reversed order.
    fn transform(&self, wave: &mut [(f32, f32); FFT]) {
        let mut half = 1;
        while half < FFT {
            for block in wave.chunks_exact_mut(half * 2) {
                let (low, high) = block.split_at_mut(half);
                for (i, (a, b)) in low.iter_mut().zip(high).enumerate() {
                    let (cos, sin) = self.turns[i * (FFT / 2 / half)];
                    let turned = (b.0 * cos - b.1 * sin, b.0 * sin + b.1 * cos);
                    *b = (a.0 - turned.0, a.1 - turned.1);
                    *a = (a.0 + turned.0, a.1 + turned.1);
                }
            }
            half *= 2;
        }
    }
}

fn mirrored(mut at: isize, length: isize) -> usize {
    while at < 0 || at >= length {
        at = if at < 0 { -at - 1 } else { 2 * length - 1 - at };
    }
    at as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_lights_its_own_band() {
        let tone: Vec<f32> = (0..RATE).map(|i| (2.0 * PI * 1000.0 * i as f64 / RATE as f64).sin() as f32).collect();
        let rows = Features::new().of(&tone);
        assert_eq!(rows.len(), 100 * BANDS);
        let middle = &rows[50 * BANDS..51 * BANDS];
        let loudest = crate::math::largest(middle);
        // 1000 Hz is 1000 mel, by definition of the scale.
        let band = ((1000.0 - 31.7) / ((2787.0 - 31.7) / 81.0)) as usize;
        assert!(loudest.abs_diff(band) <= 1, "band {loudest}, expected {band}");
    }

    #[test]
    fn edges_are_mirrored() {
        assert_eq!([-1, -2, 5, 6].map(|at| mirrored(at, 5)), [0, 1, 4, 3]);
    }
}
