//! The few operations every layer is made of. Data is rows of channels: a table
//! of `rows` moments, each with the same number of values.

use crate::model_file::Result;
use rayon::prelude::*;

pub fn use_threads(count: usize) -> Result<()> {
    rayon::ThreadPoolBuilder::new().num_threads(count.max(1)).build_global().map_err(|error| error.to_string())
}

/// Work with fewer multiplications than this is done before a second thread has woken up.
const WORTH_SHARING: usize = 150_000;

/// Fills `out` in pieces of `size`, on several threads when `work` (multiplications in all) is worth it.
pub fn share(out: &mut [f32], size: usize, work: usize, fill: impl Fn(usize, &mut [f32]) + Sync) {
    if work > WORTH_SHARING {
        out.par_chunks_mut(size).enumerate().for_each(|(at, piece)| fill(at, piece));
    } else {
        out.chunks_mut(size).enumerate().for_each(|(at, piece)| fill(at, piece));
    }
}

/// A table inside a slice: where it starts, and the steps to the next row and column.
#[derive(Clone, Copy)]
pub struct View<'a> {
    pub data: &'a [f32],
    pub row: usize,
    pub column: usize,
}

/// out (rows x columns) = left (rows x inner) * right (inner x columns).
pub fn multiply(out: &mut [f32], rows: usize, columns: usize, inner: usize, left: View, right: View) {
    if rows == 0 || columns == 0 || inner == 0 {
        return;
    }
    let last = |view: View, rows: usize, columns: usize| (rows - 1) * view.row + (columns - 1) * view.column;
    assert!(out.len() >= rows * columns && last(left, rows, inner) < left.data.len() && last(right, inner, columns) < right.data.len());
    let parallel = if rows * columns * inner > 4 * WORTH_SHARING { gemm::Parallelism::Rayon(0) } else { gemm::Parallelism::None };
    // SAFETY: the assertion above keeps every index inside its slice, and `out` is borrowed alone.
    unsafe {
        gemm::gemm(
            rows, columns, inner,
            out.as_mut_ptr(), 1, columns as isize, false,
            left.data.as_ptr(), left.column as isize, left.row as isize,
            right.data.as_ptr(), right.column as isize, right.row as isize,
            0.0, 1.0, false, false, false, parallel,
        );
    }
}

pub fn add(out: &mut [f32], other: &[f32]) {
    out.iter_mut().zip(other).for_each(|(a, b)| *a += b);
}

/// Adds weight * row for each pair, channel by channel. A few channels at a time go through all
/// pairs, so the sums stay in the processor's registers.
pub fn add_weighted(out: &mut [f32], pairs: &[(&[f32], &[f32])]) {
    const WIDE: usize = 32;
    let mut blocks = out.chunks_exact_mut(WIDE);
    let mut from = 0;
    for block in blocks.by_ref() {
        let mut sums: [f32; WIDE] = (&*block).try_into().unwrap();
        for (weight, row) in pairs {
            let (weight, row) = (&weight[from..from + WIDE], &row[from..from + WIDE]);
            for at in 0..WIDE {
                sums[at] = weight[at].mul_add(row[at], sums[at]);
            }
        }
        block.copy_from_slice(&sums);
        from += WIDE;
    }
    for (at, out) in blocks.into_remainder().iter_mut().enumerate() {
        *out += pairs.iter().map(|(weight, row)| weight[from + at] * row[from + at]).sum::<f32>();
    }
}

/// Rows and columns swapped.
pub fn transpose(values: &[f32], rows: usize, columns: usize) -> Vec<f32> {
    (0..columns).flat_map(|column| (0..rows).map(move |row| values[row * columns + column])).collect()
}

/// e^x without branches, so the compiler runs eight at a time. Within 2e-7 of the exact value, relative.
#[inline(always)]
pub fn exp(x: f32) -> f32 {
    let x = x.clamp(-87.0, 88.0);
    let steps = (x * std::f32::consts::LOG2_E + 0.5).floor();
    let rest = x - steps * 0.693_359_4 + steps * 2.121_944_4e-4;
    let mut value = 1.987_569_2e-4;
    for term in [1.398_199_9e-3, 8.333_452e-3, 4.166_579_6e-2, 0.166_666_65, 0.5, 1.0, 1.0] {
        value = value * rest + term;
    }
    value * f32::from_bits(((steps as i32 + 127) as u32) << 23)
}

#[inline(always)]
pub fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + exp(-x))
}

#[inline(always)]
pub fn tanh(x: f32) -> f32 {
    let e = exp(-2.0 * x);
    (1.0 - e) / (1.0 + e)
}

/// log(1 + e^x), stable at both ends. The logarithm is of a value in 1..=2.
#[inline(always)]
fn softplus(x: f32) -> f32 {
    x.max(0.0) + ln_1_to_2(1.0 + exp(-x.abs()))
}

/// ln(m) for 1 <= m <= 2, through s = (m-1)/(m+1).
#[inline(always)]
fn ln_1_to_2(m: f32) -> f32 {
    let s = (m - 1.0) / (m + 1.0);
    let q = s * s;
    2.0 * s * (1.0 + q * (1.0 / 3.0 + q * (0.2 + q * (1.0 / 7.0 + q * (1.0 / 9.0 + q * (1.0 / 11.0))))))
}

/// The Zipformer activations: a softplus moved sideways, with a slight slope.
pub fn swoosh_l(values: &mut [f32]) {
    each(values, |x| softplus(x - 4.0) - 0.08 * x - 0.035);
}

pub fn swoosh_r(values: &mut [f32]) {
    each(values, |x| softplus(x - 1.0) - 0.08 * x - 0.313_261_7);
}

/// About this many multiplications go into one activation.
const ACTIVATION: usize = 8;

fn each(values: &mut [f32], change: impl Fn(f32) -> f32 + Sync) {
    let work = values.len() * ACTIVATION;
    share(values, 8192, work, |_, piece| piece.iter_mut().for_each(|x| *x = change(*x)));
}

pub fn softmax(values: &mut [f32]) {
    let top = values.iter().copied().fold(f32::MIN, f32::max);
    values.iter_mut().for_each(|x| *x = exp(*x - top));
    let total: f32 = values.iter().sum();
    values.iter_mut().for_each(|x| *x /= total);
}

#[cfg(test)]
pub fn largest(values: &[f32]) -> usize {
    (1..values.len()).fold(0, |best, at| if values[at] > values[best] { at } else { best })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fast_functions_match_the_exact_ones() {
        for step in -3000..3000 {
            let x = step as f32 / 100.0;
            assert!((exp(x) / x.exp() - 1.0).abs() < 1e-6, "exp {x}");
            assert!((tanh(x) - x.tanh()).abs() < 1e-6, "tanh {x}");
            assert!((softplus(x) - (1.0 + (x as f64).exp()).ln() as f32).abs() < 3e-5, "softplus {x}");
        }
    }

    #[test]
    fn weighted_rows_reach_every_channel() {
        let mut out = vec![1.0; 40];
        let (weight, row) = (vec![2.0; 40], (0..40).map(|at| at as f32).collect::<Vec<_>>());
        add_weighted(&mut out, &[(&weight, &row), (&weight, &row)]);
        assert!(out.iter().enumerate().all(|(at, value)| *value == 1.0 + 4.0 * at as f32));
    }
}
