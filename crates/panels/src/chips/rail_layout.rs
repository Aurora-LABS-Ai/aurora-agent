//! Where the rail's cards go and what an agent's mark looks like
//! (`rail-layout.ts`, `54-subagent-rail.css`).
use aurora_theme as theme;
use gpui_kit::*;

/// Keeps cards off the window's edges and apart from each other.
pub const EDGE: f32 = 8.;

/// Top edge for each card. A card ends level with its own cell (a little below
/// its centre), never over the card under it; when the top runs out of room
/// the stack slides down as far as the lowest card can go.
/// `cards` are `(height, cell bottom)`; `top`/`bottom` bound the space.
pub fn stack(cards: &[(f32, f32)], top: f32, bottom: f32) -> Vec<f32> {
    let mut lowest: Vec<usize> = (0..cards.len()).collect();
    lowest.sort_by(|&a, &b| cards[b].1.total_cmp(&cards[a].1));
    let (min_top, max_bottom) = (top + EDGE, bottom - EDGE);
    let mut ceiling = max_bottom;
    let mut placed = vec![0.; cards.len()];
    let mut lowest_end = max_bottom;
    let mut highest = f32::MAX;
    for (n, &i) in lowest.iter().enumerate() {
        let (height, anchor) = cards[i];
        let end = ceiling.min((anchor + 6.).max(min_top + height));
        if n == 0 {
            lowest_end = end;
        }
        placed[i] = end - height;
        highest = highest.min(placed[i]);
        ceiling = placed[i] - EDGE;
    }
    let shift = (min_top - highest).min(max_bottom - lowest_end).max(0.);
    for at in &mut placed {
        *at = (*at + shift).max(min_top);
    }
    placed
}

/// Opacity and size of a running dot at `phase` of its loop.
fn pulse(phase: f32) -> (f32, f32) {
    const STOPS: [(f32, f32, f32); 5] = [
        (0., 0.24, 0.78),
        (0.35, 0.55, 0.92),
        (0.5, 1., 1.18),
        (0.65, 0.62, 0.96),
        (1., 0.24, 0.78),
    ];
    let next = STOPS.iter().position(|s| s.0 >= phase).unwrap_or(4).max(1);
    let (a, b) = (STOPS[next - 1], STOPS[next]);
    let k = ((phase - a.0) / (b.0 - a.0)).clamp(0., 1.);
    (a.1 + (b.1 - a.1) * k, a.2 + (b.2 - a.2) * k)
}

/// The 3x3 mark: rolling in the accent while the agent runs, a still grid
/// tinted by how it ended after.
pub(super) fn mark(index: usize, status: &str, cx: &App) -> AnyElement {
    let t = theme::get(cx);
    let c = t.color;
    let (dot, gap) = (t.space.s1, t.space.half);
    let running = status == "running";
    let color = match status {
        "running" => c.accent,
        "failed" => c.danger,
        "killed" => c.text_subtle,
        _ => c.added_quiet,
    };
    let grid = div()
        .relative()
        .flex_none()
        .size(dot + dot + dot + gap + gap);
    let still = !running || cx.reduce_motion();
    let rest = if running { 0.9 } else { 0.75 };
    let draw = move |grid: Div, at: f32| {
        grid.children((0..9u8).map(move |i| {
            // 120ms of the 1.9s loop behind the dot before it.
            let phase = (at - f32::from(i) * 0.063).rem_euclid(1.);
            let (alpha, scale) = if still { (rest, 1.) } else { pulse(phase) };
            let size = dot * scale;
            let inset = (dot - size) / 2.;
            div()
                .absolute()
                .left((dot + gap) * f32::from(i % 3) + inset)
                .top((dot + gap) * f32::from(i / 3) + inset)
                .size(size)
                .rounded(size / 2.)
                .bg(color.opacity(alpha))
        }))
    };
    if still {
        return draw(grid, 0.).into_any_element();
    }
    grid.with_animation(
        ("rail-matrix", index),
        Animation::new(theme::motion::MATRIX).repeat(),
        draw,
    )
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::stack;

    #[test]
    fn a_card_ends_at_its_cell_and_cards_do_not_cover_each_other() {
        // Alone: its end is 6 below the cell's foot.
        assert_eq!(stack(&[(200., 700.)], 32., 900.), [506.]);
        // Two near cells: the higher one is pushed up above the lower card.
        assert_eq!(stack(&[(200., 650.), (200., 700.)], 32., 900.), [298., 506.]);
        // Far apart: each stands at its own cell.
        assert_eq!(stack(&[(100., 300.), (100., 700.)], 32., 900.), [206., 606.]);
        // No room above: the card starts at the edge and is moved no further.
        assert_eq!(stack(&[(500., 200.)], 32., 900.), [40.]);
    }
}
