//! Where a diagram's lines run and where their words sit, worked out from the
//! cards as they were laid out. Nothing is drawn here.

use std::collections::HashMap;

use gpui_kit::{point, size, Bounds, Pixels, Point, Size};

use crate::lang::model::{Edge, NodeAt};

/// The way the layers follow each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Flow {
    /// Side by side, read left to right.
    Across,
    /// One under another, read top to bottom.
    Down,
}

/// One line: a cubic curve and the way it arrives.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Curve {
    pub from: Point<Pixels>,
    pub leave: Point<Pixels>,
    pub arrive: Point<Pixels>,
    pub to: Point<Pixels>,
    /// A unit step in the direction of the arrow's tip.
    pub heading: Point<f32>,
}

impl Curve {
    pub fn at(&self, t: f32) -> Point<Pixels> {
        let s = 1.0 - t;
        let (a, b, c, d) = (s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t);
        point(
            self.from.x * a + self.leave.x * b + self.arrive.x * c + self.to.x * d,
            self.from.y * a + self.leave.y * b + self.arrive.y * c + self.to.y * d,
        )
    }
}

/// A card's edge, the way the layers run: the one a line towards a later layer
/// leaves by, or the one facing back.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Side {
    Ahead,
    Back,
}

/// How much of a card's edge its lines are spread over.
const SPREAD: f32 = 0.6;

/// The sides a line leaves and arrives by. Within one layer it loops out ahead.
fn sides(edge: &Edge) -> (Side, Side) {
    match edge.to.0.cmp(&edge.from.0) {
        std::cmp::Ordering::Greater => (Side::Ahead, Side::Back),
        std::cmp::Ordering::Less => (Side::Back, Side::Ahead),
        std::cmp::Ordering::Equal => (Side::Ahead, Side::Ahead),
    }
}

/// Every line, in the order of `edges`; `None` where a card was not laid out.
/// `tip` is the arrow's length: the line stops where the arrow begins.
pub(super) fn route(
    flow: Flow,
    cards: &HashMap<NodeAt, Bounds<Pixels>>,
    edges: &[Edge],
    tip: Pixels,
) -> Vec<Option<Curve>> {
    // Along the layer, and across from one to the next.
    let along = |p: Point<Pixels>| match flow {
        Flow::Down => p.x,
        Flow::Across => p.y,
    };
    let make = |along: Pixels, across: Pixels| match flow {
        Flow::Down => point(along, across),
        Flow::Across => point(across, along),
    };
    let span = |card: &Bounds<Pixels>| match flow {
        Flow::Down => (card.left(), card.size.width),
        Flow::Across => (card.top(), card.size.height),
    };
    let edge_of = |card: &Bounds<Pixels>, side: Side| match (flow, side) {
        (Flow::Down, Side::Ahead) => card.bottom(),
        (Flow::Down, Side::Back) => card.top(),
        (Flow::Across, Side::Ahead) => card.right(),
        (Flow::Across, Side::Back) => card.left(),
    };

    // Lines on one edge of a card share it, in the order of what they lead to,
    // so they fan out and do not cross right at the card.
    let mut shared: HashMap<(NodeAt, Side), Vec<(Pixels, usize, bool)>> = HashMap::new();
    for (i, edge) in edges.iter().enumerate() {
        let (Some(from), Some(to)) = (cards.get(&edge.from), cards.get(&edge.to)) else {
            continue;
        };
        let (leaves, arrives) = sides(edge);
        shared.entry((edge.from, leaves)).or_default().push((along(to.center()), i, true));
        shared.entry((edge.to, arrives)).or_default().push((along(from.center()), i, false));
    }
    let mut ports: HashMap<(usize, bool), Pixels> = HashMap::new();
    for ((at, _), mut lines) in shared {
        lines.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal).then(a.1.cmp(&b.1)));
        let (start, length) = span(&cards[&at]);
        let count = lines.len() as f32;
        for (k, (_, i, leaving)) in lines.into_iter().enumerate() {
            let share = (1.0 - SPREAD) / 2.0 + SPREAD * (k as f32 + 0.5) / count;
            ports.insert((i, leaving), start + length * share);
        }
    }

    edges
        .iter()
        .enumerate()
        .map(|(i, edge)| {
            let (from, to) = (cards.get(&edge.from)?, cards.get(&edge.to)?);
            let (leaves, arrives) = sides(edge);
            let sign = |side: Side| if side == Side::Ahead { 1.0 } else { -1.0 };
            let (a, b) = (ports[&(i, true)], ports[&(i, false)]);
            let start = edge_of(from, leaves);
            let touch = edge_of(to, arrives);
            // The arrow stands outside the card and points at it.
            let end = touch + tip * sign(arrives);
            let pull = if edge.from.0 == edge.to.0 {
                tip * 3.0
            } else {
                ((end - start).abs() * 0.5).max(tip)
            };
            let step = -sign(arrives);
            Some(Curve {
                from: make(a, start),
                leave: make(a, start + pull * sign(leaves)),
                arrive: make(b, end + pull * sign(arrives)),
                to: make(b, end),
                heading: match flow {
                    Flow::Down => point(0.0, step),
                    Flow::Across => point(step, 0.0),
                },
            })
        })
        .collect()
}

/// Where along its line a label is tried, the middle first.
const TRIES: [f32; 9] = [0.5, 0.42, 0.58, 0.34, 0.66, 0.26, 0.74, 0.18, 0.82];

/// How many points of each line are looked at to see what a label would cover.
const SAMPLES: usize = 32;

/// The place of each label: on its line, clear of every card and of the labels
/// placed before it, inside `room`, and over no other line, or a reader could
/// not tell whose it is. `None` where there is no such place; with `anyway` the
/// place over the fewest other lines is taken instead.
/// `labels` come in the order they matter.
pub(super) fn place(
    curves: &[Option<Curve>],
    labels: &[(usize, Size<Pixels>)],
    cards: &HashMap<NodeAt, Bounds<Pixels>>,
    room: Bounds<Pixels>,
    air: Pixels,
    anyway: bool,
) -> Vec<Option<Point<Pixels>>> {
    let runs: Vec<Vec<Point<Pixels>>> = curves
        .iter()
        .map(|curve| {
            curve.map_or_else(Vec::new, |c| (0..=SAMPLES).map(|k| c.at(k as f32 / SAMPLES as f32)).collect())
        })
        .collect();
    let mut taken: Vec<Bounds<Pixels>> = Vec::new();
    labels
        .iter()
        .map(|(i, label)| {
            let curve = curves.get(*i).copied().flatten()?;
            let mut best: Option<(usize, Bounds<Pixels>)> = None;
            for t in TRIES {
                let middle = curve.at(t);
                // A label at the edge moves in; its line still runs through it.
                let left = (middle.x - label.width / 2.0).max(room.left()).min(room.right() - label.width);
                let origin = point(left, middle.y - label.height / 2.0);
                let here = Bounds::new(origin, *label);
                let with_air = Bounds::new(
                    origin - point(air, air),
                    size(label.width + air * 2.0, label.height + air * 2.0),
                );
                let free = left >= room.left()
                    && middle.x >= here.left()
                    && middle.x <= here.right()
                    && !cards.values().any(|card| card.intersects(&here))
                    && !taken.iter().any(|other| other.intersects(&with_air));
                if !free {
                    continue;
                }
                let over = runs
                    .iter()
                    .enumerate()
                    .filter(|(k, run)| k != i && run.iter().any(|p| here.contains(p)))
                    .count();
                if best.is_none_or(|(least, _)| over < least) {
                    best = Some((over, here));
                }
            }
            let (_, here) = best.filter(|(over, _)| anyway || *over == 0)?;
            taken.push(here);
            Some(here.origin)
        })
        .collect()
}

#[cfg(test)]
mod tests;
