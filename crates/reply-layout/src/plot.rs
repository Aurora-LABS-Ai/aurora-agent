//! Where a plot's curves, ticks and marks go (today's `plot.ts`). Everything
//! is a share of the plot area, so nothing here measures the window.

use crate::live::Point;

#[derive(Debug, PartialEq)]
pub struct Frame {
    pub x_min: f64,
    pub x_max: f64,
    pub y_min: f64,
    pub y_max: f64,
    pub x_ticks: Vec<f64>,
    pub y_ticks: Vec<f64>,
}

impl Frame {
    /// 0 to 1 from the left edge.
    pub fn x_share(&self, x: f64) -> f64 {
        (x - self.x_min) / (self.x_max - self.x_min)
    }

    /// 0 to 1 from the top edge.
    pub fn y_share(&self, y: f64) -> f64 {
        1.0 - (y - self.y_min) / (self.y_max - self.y_min)
    }
}

/// 1, 2 or 5 times a power of ten: the step a person would pick.
fn nice_step(rough: f64) -> f64 {
    if !(rough > 0.0 && rough.is_finite()) {
        return 1.0;
    }
    let magnitude = 10f64.powf(rough.log10().floor());
    let lead = rough / magnitude;
    magnitude
        * if lead > 5.0 {
            10.0
        } else if lead > 2.0 {
            5.0
        } else if lead > 1.0 {
            2.0
        } else {
            1.0
        }
}

/// Round ticks covering `min..=max`, about `target` of them.
pub fn nice_ticks(min: f64, max: f64, target: f64) -> Vec<f64> {
    if !(max > min) {
        return vec![min];
    }
    let step = nice_step((max - min) / target);
    let mut ticks = Vec::new();
    let mut tick = (min / step - 1e-9).ceil() * step;
    while tick <= max + step * 1e-9 {
        // Keep 0.30000000000000004 from reaching a label.
        ticks.push(format!("{tick:.11e}").parse().unwrap_or(tick) + 0.0);
        if ticks.len() > 24 {
            break;
        }
        tick += step;
    }
    ticks
}

/// The range a plot shows: round numbers around the curves, not around a pole.
pub fn frame(
    series: &[&[Point]],
    marks: &[(f64, f64)],
    axis: (f64, f64),
    whole: bool,
) -> Frame {
    let mut values: Vec<f64> = series
        .iter()
        .flat_map(|points| points.iter().filter_map(|p| p.y))
        .collect();
    values.sort_by(f64::total_cmp);
    let mut low = values.first().copied().unwrap_or(0.0);
    let mut high = values.last().copied().unwrap_or(1.0);
    if values.len() >= 20 {
        let at = |share: f64| values[(share * values.len() as f64) as usize % values.len()];
        let (inner, outer) = (at(0.95) - at(0.05), high - low);
        if inner > 0.0 && outer > 12.0 * inner {
            low = at(0.05) - inner * 0.25;
            high = at(0.95) + inner * 0.25;
        }
    }
    for (_, y) in marks {
        low = low.min(*y);
        high = high.max(*y);
    }
    if low > 0.0 && low <= high * 0.5 {
        low = 0.0;
    }
    if high < 0.0 && high >= low * 0.5 {
        high = 0.0;
    }
    if high == low {
        high += if high == 0.0 { 1.0 } else { high.abs() };
        low -= if low == 0.0 { 1.0 } else { low.abs() };
    }
    let step = nice_step((high - low) / 4.0);
    let y_min = (low / step + 1e-9).floor() * step;
    let y_max = (high / step - 1e-9).ceil() * step;
    let (from, to) = axis;
    let x_ticks = if whole {
        let mut ticks = nice_ticks(from, to, (to - from).min(8.0));
        ticks.retain(|t| t.fract() == 0.0);
        ticks
    } else {
        nice_ticks(from, to, 6.0)
    };
    Frame {
        x_min: from,
        x_max: to,
        y_min,
        y_max,
        x_ticks,
        y_ticks: nice_ticks(y_min, y_max, 4.0),
    }
}

/// A curve as lines of `(x share, y share)`. It breaks where the formula has no
/// value and across a pole, so no line is drawn over a gap.
pub fn curve_paths(points: &[Point], frame: &Frame) -> Vec<Vec<(f64, f64)>> {
    let mut paths = Vec::new();
    let mut current: Vec<(f64, f64)> = Vec::new();
    let mut last: Option<f64> = None;
    fn end(current: &mut Vec<(f64, f64)>, paths: &mut Vec<Vec<(f64, f64)>>) {
        if current.len() > 1 {
            paths.push(std::mem::take(current));
        }
        current.clear();
    }
    for point in points {
        let Some(y) = point.y else {
            end(&mut current, &mut paths);
            last = None;
            continue;
        };
        let share = frame.y_share(y);
        if last.is_some_and(|l| (l < -0.5 && share > 1.5) || (l > 1.5 && share < -0.5)) {
            end(&mut current, &mut paths);
        }
        current.push((frame.x_share(point.x), share.clamp(-4.0, 5.0)));
        last = Some(share);
    }
    end(&mut current, &mut paths);
    paths
}

/// The sample nearest a position across the plot, 0 to 1 from the left.
pub fn nearest_index(points: &[Point], share: f64) -> usize {
    let last = points.len().saturating_sub(1);
    crate::formula::round_half_up(share * last as f64).clamp(0.0, last as f64) as usize
}
