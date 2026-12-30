//! The first step: features are treated as a picture (time x 80 bands), reduced
//! by small convolutions to 50 rows per second and 19 bands.
//!
//! Pictures are stored by time, then band, then channel.

use super::Norm;
use crate::linear::Linear;
use crate::math::{add, add_weighted, share, swoosh_l, swoosh_r, transpose};
use crate::model_file::{ModelFile, Result};

const BANDS_OUT: usize = 19;
const CHANNELS: usize = 128;
/// The wide convolution looks this far to every side.
const REACH: usize = 3;
const WIDE: usize = 2 * REACH + 1;

pub struct Front {
    steps: [Small; 3],
    wide: Vec<f32>,
    wide_bias: Vec<f32>,
    grow: Linear,
    shrink: Linear,
    out: Linear,
    norm: Norm,
}

/// A 3x3 convolution without padding in time.
struct Small {
    weight: Linear,
    channels: usize,
    time_step: usize,
    band_step: usize,
    band_padding: usize,
}

impl Front {
    pub fn load(file: &mut ModelFile, outputs: usize) -> Result<Front> {
        let steps = [
            Small::load(file, "encoder_embed.conv.0", 1, (1, 1, 1))?,
            Small::load(file, "encoder_embed.conv.4", 8, (2, 2, 0))?,
            Small::load(file, "encoder_embed.conv.7", 32, (1, 2, 0))?,
        ];
        let wide = file.values("encoder_embed.convnext.depthwise_conv.weight", CHANNELS * WIDE * WIDE)?;
        let grow = Linear::load(file, "encoder_embed.convnext.pointwise_conv1", CHANNELS)?;
        let shrink = Linear::load(file, "encoder_embed.convnext.pointwise_conv2", grow.outputs)?;
        // The file lists every band of a channel together; our pictures keep the channels of a band together.
        let size = BANDS_OUT * CHANNELS;
        let out = file.values("encoder_embed.out.weight", outputs * size)?;
        let out: Vec<f32> = out.chunks_exact(size).flat_map(|row| transpose(row, CHANNELS, BANDS_OUT)).collect();
        Ok(Front {
            steps,
            wide: transpose(&wide, CHANNELS, WIDE * WIDE),
            wide_bias: file.values("encoder_embed.convnext.depthwise_conv.bias", CHANNELS)?,
            grow,
            shrink,
            out: Linear::new(&out,Some(file.values("encoder_embed.out.bias", outputs)?), size),
            norm: Norm::load(file, "encoder_embed.out_norm", outputs)?,
        })
    }

    pub fn apply(&self, features: &[f32]) -> Vec<f32> {
        let mut picture = features.to_vec();
        let mut bands = crate::features::BANDS;
        for step in &self.steps {
            (picture, bands) = step.apply(&picture, bands);
        }
        let mut around = self.look_around(&picture);
        around = self.grow.apply(&around);
        swoosh_l(&mut around);
        add(&mut picture, &self.shrink.apply(&around));
        let mut rows = self.out.apply(&picture);
        self.norm.apply(&mut rows);
        rows
    }

    /// Each channel on its own, over 7 moments and 7 bands. Outside the picture is silence.
    fn look_around(&self, picture: &[f32]) -> Vec<f32> {
        let times = picture.len() / (BANDS_OUT * CHANNELS);
        let mut out = vec![0.0; picture.len()];
        share(&mut out, BANDS_OUT * CHANNELS, picture.len() * WIDE * WIDE, |time, row| {
            let mut pairs = Vec::with_capacity(WIDE * WIDE);
            for (band, out) in row.chunks_exact_mut(CHANNELS).enumerate() {
                pairs.clear();
                for near_time in time.saturating_sub(REACH)..(time + REACH + 1).min(times) {
                    for near_band in band.saturating_sub(REACH)..(band + REACH + 1).min(BANDS_OUT) {
                        let tap = ((near_time + REACH - time) * WIDE + near_band + REACH - band) * CHANNELS;
                        let from = (near_time * BANDS_OUT + near_band) * CHANNELS;
                        pairs.push((&self.wide[tap..tap + CHANNELS], &picture[from..from + CHANNELS]));
                    }
                }
                out.copy_from_slice(&self.wide_bias);
                add_weighted(out, &pairs);
            }
        });
        out
    }
}

impl Small {
    fn load(file: &mut ModelFile, name: &str, channels: usize, (time_step, band_step, band_padding): (usize, usize, usize)) -> Result<Small> {
        let weight = file.tensor(&format!("{name}.weight"))?;
        let outputs = weight.dims.first().copied().unwrap_or(0);
        if outputs == 0 || weight.values.len() != outputs * channels * 9 {
            return Err(format!("{name} has the wrong shape"));
        }
        let rows: Vec<f32> = weight.values.chunks_exact(channels * 9).flat_map(|row| transpose(row, channels, 9)).collect();
        let bias = file.values(&format!("{name}.bias"), outputs)?;
        Ok(Small { weight: Linear::new(&rows, Some(bias), channels * 9), channels, time_step, band_step, band_padding })
    }

    /// The new picture and its number of bands.
    fn apply(&self, picture: &[f32], bands: usize) -> (Vec<f32>, usize) {
        let row = bands * self.channels;
        let times = (picture.len() / row - 3) / self.time_step + 1;
        let bands_out = (bands + 2 * self.band_padding - 3) / self.band_step + 1;
        // Every 3x3 patch laid out in a row, so the convolution is one matrix product.
        let mut patches = vec![0.0; times * bands_out * 9 * self.channels];
        for (at, tap) in patches.chunks_exact_mut(self.channels).enumerate() {
            let (patch, time, band) = (at / 9, at % 9 / 3, at % 3);
            let band = patch % bands_out * self.band_step + band;
            if band >= self.band_padding && band - self.band_padding < bands {
                let from = (patch / bands_out * self.time_step + time) * row + (band - self.band_padding) * self.channels;
                tap.copy_from_slice(&picture[from..from + self.channels]);
            }
        }
        let mut out = self.weight.apply(&patches);
        swoosh_r(&mut out);
        (out, bands_out)
    }
}
