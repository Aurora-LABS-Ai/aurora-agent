//! output = weight * input + bias, which is where nearly all the time goes.
//!
//! The weight is arranged once, when the model loads, in panels of 16 outputs:
//! all 16 values for the first input, then for the second, and so on. The
//! processor then reads it straight through, however few rows there are.

use crate::math::{add, share};
use crate::model_file::{ModelFile, Result};

const PANEL: usize = 16;
/// Rows that go through a panel together: as many as fit in the processor's registers.
const ROWS: usize = 6;
/// Rows handed to a thread at once, a multiple of `ROWS`.
const TASK: usize = 24;

pub struct Linear {
    panels: Vec<f32>,
    bias: Option<Vec<f32>>,
    pub inputs: usize,
    pub outputs: usize,
}

impl Linear {
    /// `weight` lists the values output by output.
    pub fn new(weight: &[f32], bias: Option<Vec<f32>>, inputs: usize) -> Linear {
        let outputs = weight.len() / inputs;
        let mut panels = vec![0.0; outputs.div_ceil(PANEL) * inputs * PANEL];
        for (output, values) in weight.chunks_exact(inputs).enumerate() {
            let panel = &mut panels[output / PANEL * inputs * PANEL..];
            values.iter().enumerate().for_each(|(input, value)| panel[input * PANEL + output % PANEL] = *value);
        }
        Linear { panels, bias, inputs, outputs }
    }

    /// `name.weight` with `inputs` columns, and `name.bias` when there is one.
    pub fn load(file: &mut ModelFile, name: &str, inputs: usize) -> Result<Linear> {
        let weight = file.tensor(&format!("{name}.weight"))?;
        let outputs = weight.dims.first().copied().unwrap_or(0);
        if outputs == 0 || weight.values.len() != outputs * inputs {
            return Err(format!("{name} does not take {inputs} values"));
        }
        let bias = format!("{name}.bias");
        let bias = if file.has(&bias) { Some(file.values(&bias, outputs)?) } else { None };
        Ok(Linear::new(&weight.values, bias, inputs))
    }

    pub fn apply(&self, input: &[f32]) -> Vec<f32> {
        let rows = input.len() / self.inputs;
        let work = rows * self.panels.len();
        let panel_size = self.inputs * PANEL;
        let mut out = vec![0.0; rows * self.outputs];
        if rows <= ROWS {
            // Too few rows to share between threads, so the panels are shared instead.
            let mut parts = vec![0.0; self.panels.len() / self.inputs * rows];
            share(&mut parts, PANEL * rows * 8, work, |task, parts| {
                let panels = self.panels[task * 8 * panel_size..].chunks_exact(panel_size);
                for (part, panel) in parts.chunks_exact_mut(PANEL * rows).zip(panels) {
                    through(panel, input, self.inputs, |row, values| part[row * PANEL..(row + 1) * PANEL].copy_from_slice(values));
                }
            });
            for (at, part) in parts.chunks_exact(PANEL * rows).enumerate() {
                for (out, values) in out.chunks_exact_mut(self.outputs).zip(part.chunks_exact(PANEL)) {
                    put(out, at, values);
                }
            }
        } else {
            share(&mut out, TASK * self.outputs, work, |task, out| {
                let count = out.len() / self.outputs;
                let input = &input[task * TASK * self.inputs..][..count * self.inputs];
                for (at, panel) in self.panels.chunks_exact(panel_size).enumerate() {
                    for (some, input) in input.chunks(ROWS * self.inputs).enumerate() {
                        through(panel, input, self.inputs, |row, values| put(&mut out[(some * ROWS + row) * self.outputs..][..self.outputs], at, values));
                    }
                }
            });
        }
        if let Some(bias) = &self.bias {
            out.chunks_exact_mut(self.outputs).for_each(|row| add(row, bias));
        }
        out
    }
}

/// One panel's values go to their place in an output row; the last panel may be wider than what is left.
fn put(out: &mut [f32], panel: usize, values: &[f32]) {
    let left = &mut out[panel * PANEL..];
    let count = left.len().min(PANEL);
    left[..count].copy_from_slice(&values[..count]);
}

/// Up to `ROWS` rows through one panel.
fn through(panel: &[f32], input: &[f32], inputs: usize, mut done: impl FnMut(usize, &[f32])) {
    let mut run = |values: &[[f32; PANEL]]| values.iter().enumerate().for_each(|(row, values)| done(row, values));
    match input.len() / inputs {
        1 => run(&sums::<1>(panel, input, inputs)),
        2 => run(&sums::<2>(panel, input, inputs)),
        3 => run(&sums::<3>(panel, input, inputs)),
        4 => run(&sums::<4>(panel, input, inputs)),
        5 => run(&sums::<5>(panel, input, inputs)),
        _ => run(&sums::<ROWS>(panel, input, inputs)),
    }
}

fn sums<const COUNT: usize>(panel: &[f32], input: &[f32], inputs: usize) -> [[f32; PANEL]; COUNT] {
    let rows: [&[f32]; COUNT] = std::array::from_fn(|row| &input[row * inputs..(row + 1) * inputs]);
    let mut sums = [[0f32; PANEL]; COUNT];
    for (at, weights) in panel.chunks_exact(PANEL).enumerate() {
        let weights: &[f32; PANEL] = weights.try_into().unwrap();
        for (sums, row) in sums.iter_mut().zip(&rows) {
            let value = row[at];
            for (sum, weight) in sums.iter_mut().zip(weights) {
                *sum = weight.mul_add(value, *sum);
            }
        }
    }
    sums
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weight_times_input_plus_bias() {
        let layer = Linear::new(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], Some(vec![0.5, -0.5]), 3);
        assert_eq!(layer.apply(&[1.0, 0.0, 1.0, 0.0, 1.0, 0.0]), [4.5, 9.5, 2.5, 4.5]);
    }

    #[test]
    fn every_number_of_rows_gives_the_plain_product() {
        let wave = |count: usize, step: f32| (0..count).map(|at| (at as f32 * step).sin()).collect::<Vec<_>>();
        let (inputs, outputs) = (70, 150);
        let (weight, bias) = (wave(outputs * inputs, 0.37), wave(outputs, 0.2));
        let layer = Linear::new(&weight, Some(bias.clone()), inputs);
        for rows in [1, 2, 5, 6, 7, 24, 61] {
            let input = wave(rows * inputs, 0.11);
            let out = layer.apply(&input);
            assert_eq!(out.len(), rows * outputs);
            for (at, value) in out.iter().enumerate() {
                let (row, output) = (at / outputs, at % outputs);
                let plain: f32 = (0..inputs).map(|i| weight[output * inputs + i] * input[row * inputs + i]).sum::<f32>() + bias[output];
                assert!((value - plain).abs() < 1e-3, "{rows} rows, row {row}, output {output}");
            }
        }
    }
}
