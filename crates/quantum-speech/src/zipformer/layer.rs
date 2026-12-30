//! One layer: three plain steps, with attention and convolution between them.

use super::attention::Attention;
use super::convolution::Convolution;
use super::{InOut, Norm, blend};
use crate::math::{add, swoosh_l};
use crate::model_file::{ModelFile, Result};

pub struct Layer {
    attention: Attention,
    gated: InOut,
    values: [InOut; 2],
    convolutions: [Convolution; 2],
    plain: [InOut; 3],
    norm: Norm,
    keep_middle: Vec<f32>,
    keep_end: Vec<f32>,
    channels: usize,
}

impl Layer {
    pub fn load(file: &mut ModelFile, name: &str, stack: usize, channels: usize, position_size: usize) -> Result<Layer> {
        let same = |entered: usize| entered;
        let mut plain = |at: usize| InOut::load(file, &format!("{name}.feed_forward{at}"), channels, same);
        let plain = [plain(1)?, plain(2)?, plain(3)?];
        let mut values = |at: usize| InOut::load(file, &format!("{name}.self_attn{at}"), channels, same);
        let values = [values(1)?, values(2)?];
        let mut convolution = |at: usize| Convolution::load(file, &format!("{name}.conv_module{at}"), stack, channels);
        let convolutions = [convolution(1)?, convolution(2)?];
        Ok(Layer {
            attention: Attention::load(file, &format!("{name}.self_attn_weights"), stack, channels, position_size)?,
            gated: InOut::load(file, &format!("{name}.nonlin_attention"), channels, |entered| entered / 3)?,
            values,
            convolutions,
            plain,
            norm: Norm::load(file, &format!("{name}.norm"), channels)?,
            keep_middle: file.values(&format!("{name}.bypass_mid.bypass_scale"), channels)?,
            keep_end: file.values(&format!("{name}.bypass.bypass_scale"), channels)?,
            channels,
        })
    }

    pub fn apply(&self, rows: &mut Vec<f32>, positions: &[f32]) {
        let before = rows.clone();
        let weights = self.attention.weights(rows, positions);
        self.plain_step(rows, 0);
        weights.add_gated(rows, &self.gated);
        weights.add_values(rows, &self.values[0]);
        self.convolutions[0].add_to(rows);
        self.plain_step(rows, 1);
        self.keep(&before, rows, &self.keep_middle);
        weights.add_values(rows, &self.values[1]);
        self.convolutions[1].add_to(rows);
        self.plain_step(rows, 2);
        self.norm.apply(rows);
        self.keep(&before, rows, &self.keep_end);
    }

    fn plain_step(&self, rows: &mut [f32], at: usize) {
        let mut inner = self.plain[at].enter.apply(rows);
        swoosh_l(&mut inner);
        add(rows, &self.plain[at].leave.apply(&inner));
    }

    /// Only a share of the work done since `before` is kept.
    fn keep(&self, before: &[f32], rows: &mut Vec<f32>, share: &[f32]) {
        let mut out = before.to_vec();
        for (out, row) in out.chunks_exact_mut(self.channels).zip(rows.chunks_exact(self.channels)) {
            blend(out, row, share);
        }
        *rows = out;
    }
}
