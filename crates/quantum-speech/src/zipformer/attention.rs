//! Which moments matter to which. The weights are worked out once per layer and
//! used three times: twice on the values, once with a gate.

use super::InOut;
use crate::linear::Linear;
use crate::math::{View, add, multiply, share, softmax, tanh};
use crate::model_file::{ModelFile, Result};

pub struct Attention {
    ask: Linear,
    position: Linear,
    heads: usize,
    key: usize,
    place: usize,
}

/// For each head, a table: every moment by every moment it may look at.
pub struct Weights {
    values: Vec<f32>,
    heads: usize,
    count: usize,
}

/// How far apart two moments are, from the earliest to the latest, as wave values.
/// Far distances are squeezed together: 5 s away and 6 s away mean about the same.
pub fn positions(count: usize, size: usize) -> Vec<f32> {
    let squeeze = (size as f32).sqrt();
    let spread = size as f32 / std::f32::consts::TAU;
    let mut out = Vec::with_capacity((2 * count - 1) * size);
    for distance in 1 - count as isize..count as isize {
        let distance = distance as f32;
        let near = squeeze * distance.signum() * ((distance.abs() + squeeze) / squeeze).ln();
        let angle = (near / spread).atan();
        for wave in 1..=size / 2 {
            let (sin, cos) = (angle * wave as f32).sin_cos();
            out.extend([cos, sin]);
        }
        *out.last_mut().unwrap() = 1.0;
    }
    out
}

impl Attention {
    pub fn load(file: &mut ModelFile, name: &str, stack: usize, channels: usize, position_size: usize) -> Result<Attention> {
        let ask = Linear::load(file, &format!("{name}.in_proj"), channels)?;
        let position = Linear::load(file, &format!("{name}.linear_pos"), position_size)?;
        let heads = file.number(&format!("num_heads.{stack}"))?;
        let key = file.number(&format!("query_head_dim.{stack}"))?;
        let place = file.number(&format!("pos_head_dim.{stack}"))?;
        if ask.outputs != heads * (2 * key + place) || position.outputs != heads * place {
            return Err(format!("{name} has the wrong shape"));
        }
        Ok(Attention { ask, position, heads, key, place })
    }

    pub fn weights(&self, rows: &[f32], positions: &[f32]) -> Weights {
        let Attention { heads, key, place, .. } = *self;
        let asked = self.ask.apply(rows);
        let width = self.ask.outputs;
        let count = asked.len() / width;
        let distances = self.position.apply(positions);
        let mut values = vec![0.0; heads * count * count];
        let work = values.len() * (key + place + 8);
        share(&mut values, count * count, work, |head, table| {
            let queries = View { data: &asked[head * key..], row: width, column: 1 };
            let keys = View { data: &asked[(heads + head) * key..], row: 1, column: width };
            multiply(table, count, count, key, queries, keys);
            let from = 2 * heads * key + head * place;
            for (at, scores) in table.chunks_exact_mut(count).enumerate() {
                let query = &asked[at * width + from..][..place];
                // From here, the other moments lie at distances -at ..= count - 1 - at.
                let nearby = &distances[(count - 1 - at) * heads * place..];
                for (score, distance) in scores.iter_mut().zip(nearby.chunks_exact(heads * place)) {
                    *score += query.iter().zip(&distance[head * place..]).map(|(a, b)| a * b).sum::<f32>();
                }
                softmax(scores);
            }
        });
        Weights { values, heads, count }
    }
}

impl Weights {
    /// Each head mixes its own share of the columns of `rows`.
    fn mix(&self, rows: &[f32], heads: usize) -> Vec<f32> {
        let width = rows.len() / self.count;
        let part = width / heads;
        let mut mixed = vec![0.0; rows.len()];
        share(&mut mixed, self.count * part, rows.len() * self.count, |head, out| {
            let table = View { data: &self.values[head * self.count * self.count..], row: self.count, column: 1 };
            multiply(out, self.count, part, self.count, table, View { data: &rows[head * part..], row: width, column: 1 });
        });
        if heads == 1 {
            return mixed;
        }
        let mut out = vec![0.0; rows.len()];
        for (head, mixed) in mixed.chunks_exact(self.count * part).enumerate() {
            for (out, mixed) in out.chunks_exact_mut(width).zip(mixed.chunks_exact(part)) {
                out[head * part..(head + 1) * part].copy_from_slice(mixed);
            }
        }
        out
    }

    pub fn add_values(&self, rows: &mut [f32], step: &InOut) {
        let mixed = self.mix(&step.enter.apply(rows), self.heads);
        add(rows, &step.leave.apply(&mixed));
    }

    /// Uses the first head only. Of the three parts going in, one switches the second on and
    /// off before mixing, and the third scales the result.
    pub fn add_gated(&self, rows: &mut [f32], step: &InOut) {
        let parts = step.enter.apply(rows);
        let size = step.leave.inputs;
        let mut values = Vec::with_capacity(self.count * size);
        for row in parts.chunks_exact(3 * size) {
            values.extend(row[..size].iter().zip(&row[size..2 * size]).map(|(gate, value)| tanh(*gate) * value));
        }
        let mut mixed = self.mix(&values, 1);
        for (out, row) in mixed.chunks_exact_mut(size).zip(parts.chunks_exact(3 * size)) {
            out.iter_mut().zip(&row[2 * size..]).for_each(|(out, scale)| *out *= scale);
        }
        add(rows, &step.leave.apply(&mixed));
    }
}
