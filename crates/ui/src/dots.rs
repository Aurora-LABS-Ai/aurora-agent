//! Aurora's sign for work under way: nine dots in a square with a wave rolling
//! over them (`agw-dot-matrix`). The message box and the agent's pointer on a
//! page draw the same one.

use aurora_theme as theme;
use gpui_kit::*;

/// Opacity and scale of one dot at `phase` of its loop.
fn pulse(phase: f32) -> (f32, f32) {
    const STOPS: [(f32, f32, f32); 5] = [
        (0.0, 0.24, 0.78),
        (0.35, 0.55, 0.92),
        (0.5, 1.0, 1.18),
        (0.65, 0.62, 0.96),
        (1.0, 0.24, 0.78),
    ];
    let next = STOPS.iter().position(|s| s.0 >= phase).unwrap_or(4).max(1);
    let (a, b) = (STOPS[next - 1], STOPS[next]);
    let k = ((phase - a.0) / (b.0 - a.0)).clamp(0., 1.);
    (a.1 + (b.1 - a.1) * k, a.2 + (b.2 - a.2) * k)
}

/// Each dot starts this much of a loop after the one before (120ms of 1.9s).
const DOT_STEP: f32 = 0.063;

/// The nine dots, each `dot` wide with `gap` between. `still`: no motion.
pub fn dots(id: impl Into<ElementId>, color: Hsla, still: bool, dot: Pixels, gap: Pixels, corner: Pixels) -> AnyElement {
    let grid = div().relative().size(dot + dot + dot + gap + gap);
    let draw = move |grid: Div, t: f32| {
        grid.children((0..9u8).map(move |i| {
            let phase = (t - f32::from(i) * DOT_STEP).rem_euclid(1.);
            let (alpha, scale) = if still { (0.6, 1.0) } else { pulse(phase) };
            let size = dot * scale;
            let cell = dot + gap;
            let inset = (dot - size) / 2.;
            div()
                .absolute()
                .left(cell * f32::from(i % 3) + inset)
                .top(cell * f32::from(i / 3) + inset)
                .size(size)
                .rounded(corner)
                .bg(color.opacity(alpha))
        }))
    };
    if still {
        return draw(grid, 0.).into_any_element();
    }
    grid.with_animation(id, Animation::new(theme::motion::MATRIX).repeat(), draw).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::pulse;

    #[test]
    fn a_dot_is_brightest_half_way_and_quiet_at_both_ends() {
        let near = |phase: f32, alpha: f32, scale: f32| {
            let (a, s) = pulse(phase);
            assert!((a - alpha).abs() < 0.001 && (s - scale).abs() < 0.001, "{phase}: {a}, {s}");
        };
        near(0.0, 0.24, 0.78);
        near(0.5, 1.0, 1.18);
        near(1.0, 0.24, 0.78);
    }
}
