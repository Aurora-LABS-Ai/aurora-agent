//! Looks at the moments right around each one, channel by channel. Two filters
//! run side by side: one sees only the past, the other both sides.

use super::InOut;
use crate::math::{add, add_weighted, share, sigmoid, swoosh_r, transpose};
use crate::model_file::{ModelFile, Result};

/// Moments handed to a thread at once.
const ROWS_TOGETHER: usize = 16;

pub struct Convolution {
    step: InOut,
    past: Filter,
    both: Filter,
    /// Corrections for the two-sided filter where the recording begins and ends, one row per moment.
    at_start: Vec<f32>,
    at_end: Vec<f32>,
    channels: usize,
    kernel: usize,
}

/// One row of channel weights per moment looked at.
struct Filter {
    weight: Vec<f32>,
    bias: Vec<f32>,
}

impl Filter {
    fn load(file: &mut ModelFile, name: &str, channels: usize, length: usize) -> Result<Filter> {
        let weight = file.values(&format!("{name}.weight"), channels * length)?;
        Ok(Filter { weight: transpose(&weight, channels, length), bias: file.values(&format!("{name}.bias"), channels)? })
    }

    /// The filter with its first weight `back` moments before `at`; moments outside the recording are silent.
    fn apply(&self, out: &mut [f32], rows: &[f32], at: usize, back: usize) {
        let channels = self.bias.len();
        let weights = self.weight.chunks_exact(channels).skip(back.saturating_sub(at));
        let pairs: Vec<_> = weights.zip(rows[at.saturating_sub(back) * channels..].chunks_exact(channels)).collect();
        out.copy_from_slice(&self.bias);
        add_weighted(out, &pairs);
    }
}

impl Convolution {
    pub fn load(file: &mut ModelFile, name: &str, stack: usize, channels: usize) -> Result<Convolution> {
        let kernel = file.number(&format!("cnn_module_kernel.{stack}"))?;
        let deep = format!("{name}.depthwise_conv");
        let edges = file.values(&format!("{deep}.chunkwise_conv_scale"), 2 * channels * kernel)?;
        let (start, end) = edges.split_at(channels * kernel);
        Ok(Convolution {
            step: InOut::load(file, name, channels, |entered| entered / 2)?,
            past: Filter::load(file, &format!("{deep}.causal_conv"), channels, kernel / 2 + 1)?,
            both: Filter::load(file, &format!("{deep}.chunkwise_conv"), channels, kernel)?,
            at_start: transpose(start, channels, kernel),
            at_end: transpose(end, channels, kernel),
            channels,
            kernel,
        })
    }

    pub fn add_to(&self, rows: &mut [f32]) {
        let channels = self.channels;
        let entered = self.step.enter.apply(rows);
        let mut gated = vec![0.0; rows.len()];
        for (out, row) in gated.chunks_exact_mut(channels).zip(entered.chunks_exact(2 * channels)) {
            let (values, gates) = row.split_at(channels);
            out.iter_mut().zip(values).zip(gates).for_each(|((out, value), gate)| *out = value * sigmoid(*gate));
        }
        let count = gated.len() / channels;
        let back = self.kernel / 2;
        let mut filtered = vec![0.0; gated.len()];
        share(&mut filtered, ROWS_TOGETHER * channels, gated.len() * self.kernel * 3 / 2, |part, out| {
            let (mut both, mut scale) = (vec![0.0; channels], vec![0.0; channels]);
            for (row, out) in out.chunks_exact_mut(channels).enumerate() {
                let at = part * ROWS_TOGETHER + row;
                self.past.apply(out, &gated, at, back);
                self.both.apply(&mut both, &gated, at, back);
                scale.fill(1.0);
                if at < self.kernel {
                    add(&mut scale, &self.at_start[at * channels..(at + 1) * channels]);
                }
                // The last row of the end correction belongs to the last moment.
                if at + self.kernel >= count {
                    let row = (at + self.kernel - count) * channels;
                    add(&mut scale, &self.at_end[row..row + channels]);
                }
                add_weighted(out, &[(&scale, &both)]);
            }
        });
        swoosh_r(&mut filtered);
        add(rows, &self.step.leave.apply(&filtered));
    }
}
