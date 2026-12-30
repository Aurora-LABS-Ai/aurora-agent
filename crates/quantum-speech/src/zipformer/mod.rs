//! The Zipformer 2 encoder (Yao et al. 2023, the icefall project): turns sound
//! features into 25 rows per second that the decoder reads words from.
//!
//! It is a row of stacks. Each works at its own pace, from 50 down to 6 rows per
//! second, so distant words are compared cheaply. The whole recording is read
//! at once: every moment sees what came after it, which is what makes the text
//! accurate.

mod attention;
mod convolution;
mod front;
mod layer;

use crate::linear::Linear;
use crate::math::{add, softmax};
use crate::model_file::{ModelFile, Result};
use front::Front;
use layer::Layer;

pub struct Zipformer {
    front: Front,
    stacks: Vec<Stack>,
    /// How two rows of the output become one.
    join_output: Vec<f32>,
    position_size: usize,
    pub outputs: usize,
}

struct Stack {
    layers: Vec<Layer>,
    channels: usize,
    /// How neighbouring rows are joined for this stack's slower pace. One value: no change of pace.
    join: Vec<f32>,
    /// Per channel, how much of the stack's work replaces its input.
    keep: Vec<f32>,
}

impl Zipformer {
    pub fn load(file: &mut ModelFile) -> Result<Zipformer> {
        let position_size = file.number("pos_dim")?;
        let stacks = (0..file.number("n_stacks")?).map(|at| Stack::load(file, at, position_size)).collect::<Result<Vec<_>>>()?;
        let first = stacks.first().ok_or("the speech model has no layers")?;
        let mut join_output = file.tensor("encoder.downsample_output.bias")?.values;
        softmax(&mut join_output);
        Ok(Zipformer {
            front: Front::load(file, first.channels)?,
            join_output,
            position_size,
            outputs: stacks.iter().map(|stack| stack.channels).max().unwrap_or(0),
            stacks,
        })
    }

    /// Channels of the row that says which language is spoken.
    pub fn language_size(&self) -> usize {
        self.stacks[0].channels
    }

    pub fn encode(&self, features: &[f32], language: &[f32]) -> Vec<f32> {
        let mut rows = self.front.apply(features);
        rows.chunks_exact_mut(language.len()).for_each(|row| add(row, language));
        let mut channels = language.len();
        let count = rows.len() / channels;
        let mut output = vec![0.0; count * self.outputs];
        for stack in &self.stacks {
            rows = with_channels(&rows, channels, stack.channels);
            channels = stack.channels;
            stack.apply(&mut rows, self.position_size);
            // Each channel of the output comes from the last stack wide enough to have it.
            for (out, row) in output.chunks_exact_mut(self.outputs).zip(rows.chunks_exact(channels)) {
                out[..channels].copy_from_slice(row);
            }
        }
        join_rows(&output, self.outputs, &self.join_output)
    }
}

impl Stack {
    fn load(file: &mut ModelFile, at: usize, position_size: usize) -> Result<Stack> {
        let channels = file.number(&format!("encoder_dim.{at}"))?;
        let pace = file.number(&format!("downsampling_factor.{at}"))?;
        let base = format!("encoder.encoders.{at}");
        let inner = if pace == 1 { base.clone() } else { format!("{base}.encoder") };
        let layers = (0..file.number(&format!("num_encoder_layers.{at}"))?)
            .map(|layer| Layer::load(file, &format!("{inner}.layers.{layer}"), at, channels, position_size))
            .collect::<Result<_>>()?;
        let (mut join, mut keep) = (vec![1.0], Vec::new());
        if pace > 1 {
            join = file.values(&format!("{base}.downsample.bias"), pace)?;
            softmax(&mut join);
            keep = file.values(&format!("{base}.out_combiner.bypass_scale"), channels)?;
        }
        Ok(Stack { layers, channels, join, keep })
    }

    fn apply(&self, rows: &mut Vec<f32>, position_size: usize) {
        let pace = self.join.len();
        if pace == 1 {
            self.run(rows, position_size);
            return;
        }
        let mut slow = join_rows(rows, self.channels, &self.join);
        self.run(&mut slow, position_size);
        for (at, row) in rows.chunks_exact_mut(self.channels).enumerate() {
            let from = at / pace * self.channels;
            blend(row, &slow[from..from + self.channels], &self.keep);
        }
    }

    fn run(&self, rows: &mut Vec<f32>, position_size: usize) {
        let positions = attention::positions(rows.len() / self.channels, position_size);
        self.layers.iter().for_each(|layer| layer.apply(rows, &positions));
    }
}

/// Channels cut off, or filled with zeros.
fn with_channels(rows: &[f32], from: usize, to: usize) -> Vec<f32> {
    let mut out = vec![0.0; rows.len() / from * to];
    let same = from.min(to);
    for (out, row) in out.chunks_exact_mut(to).zip(rows.chunks_exact(from)) {
        out[..same].copy_from_slice(&row[..same]);
    }
    out
}

/// Every `weights.len()` rows become one, weighted. The last row is repeated to fill the last group.
fn join_rows(rows: &[f32], channels: usize, weights: &[f32]) -> Vec<f32> {
    let count = rows.len() / channels;
    let mut out = vec![0.0; count.div_ceil(weights.len()) * channels];
    for (group, out) in out.chunks_exact_mut(channels).enumerate() {
        for (at, weight) in weights.iter().enumerate() {
            let row = (group * weights.len() + at).min(count - 1) * channels;
            out.iter_mut().zip(&rows[row..row + channels]).for_each(|(out, value)| *out += weight * value);
        }
    }
    out
}

/// Moves `row` towards `other`, by `share` of the way in each channel.
fn blend(row: &mut [f32], other: &[f32], share: &[f32]) {
    for ((value, other), share) in row.iter_mut().zip(other).zip(share) {
        *value += (other - *value) * share;
    }
}

/// Scales each row to the same loudness, measured around a learned centre.
struct Norm {
    centre: Vec<f32>,
    scale: f32,
}

impl Norm {
    fn load(file: &mut ModelFile, name: &str, channels: usize) -> Result<Norm> {
        let scale = file.values(&format!("{name}.log_scale"), 1)?[0].exp();
        Ok(Norm { centre: file.values(&format!("{name}.bias"), channels)?, scale })
    }

    fn apply(&self, rows: &mut [f32]) {
        for row in rows.chunks_exact_mut(self.centre.len()) {
            let mut away = [0f32; 8];
            for (values, centre) in row.chunks(8).zip(self.centre.chunks(8)) {
                for ((sum, value), centre) in away.iter_mut().zip(values).zip(centre) {
                    *sum += (value - centre) * (value - centre);
                }
            }
            let scale = self.scale / (away.iter().sum::<f32>() / row.len() as f32).sqrt();
            row.iter_mut().for_each(|value| *value *= scale);
        }
    }
}

/// A linear step in and one out, which is how every part of a layer is wrapped.
struct InOut {
    enter: Linear,
    leave: Linear,
}

impl InOut {
    fn load(file: &mut ModelFile, name: &str, channels: usize, leaving: impl Fn(usize) -> usize) -> Result<InOut> {
        let enter = Linear::load(file, &format!("{name}.in_proj"), channels)?;
        let leave = Linear::load(file, &format!("{name}.out_proj"), leaving(enter.outputs))?;
        if leave.outputs != channels {
            return Err(format!("{name} has the wrong shape"));
        }
        Ok(InOut { enter, leave })
    }
}
