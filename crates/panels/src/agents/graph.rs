//! The main agent in the middle, its agents on a ring, a curved line each way
//! a message has gone: thicker for more, numbered. While the replay runs, a
//! message just sent travels its line as a dot.
use aurora_theme::{Role, TextRole};
use super::list::status_mark;
use super::messages::kind_colour;
use super::model::{clock, moment, State};
use super::replay::Moment;
use super::Agents;
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::*;

/// How long a message takes to travel its line, in real time.
const FLIGHT: i64 = 900;

/// The bend's control point: off the straight line, to its left.
fn bend(a: Point<Pixels>, b: Point<Pixels>, by: Pixels) -> Point<Pixels> {
    let (dx, dy) = (f32::from(b.x - a.x), f32::from(b.y - a.y));
    let length = dx.hypot(dy).max(1.);
    point(
        (a.x + b.x) / 2. - by * (dy / length),
        (a.y + b.y) / 2. + by * (dx / length),
    )
}

/// A point `p` of the way along the curve.
fn along(a: Point<Pixels>, q: Point<Pixels>, b: Point<Pixels>, p: f32) -> Point<Pixels> {
    let (u, v, w) = ((1. - p) * (1. - p), 2. * (1. - p) * p, p * p);
    point(a.x * u + q.x * v + b.x * w, a.y * u + q.y * v + b.y * w)
}

struct Edge {
    from: Point<Pixels>,
    control: Point<Pixels>,
    to: Point<Pixels>,
    count: usize,
}

/// Where everyone stands, in the stage's own pixels (box centres).
struct Plan {
    /// Today's ring round the main agent. Otherwise two columns either side of
    /// one trunk line, the main agent half way down, growing downward.
    ring: bool,
    node: (f32, f32),
    height: f32,
    main: (f32, f32),
    agents: Vec<(f32, f32)>,
}

fn touching(a: (f32, f32), b: (f32, f32), node: (f32, f32), gap: f32) -> bool {
    (a.0 - b.0).abs() < node.0 + gap && (a.1 - b.1).abs() < node.1 + gap
}

/// The ring while no two boxes on it touch; then the columns, which cannot.
/// `gap` is the least room between boxes, `gutter` the trunk's.
fn plan(n: usize, width: f32, node: (f32, f32), ring_height: f32, gap: f32, gutter: f32) -> Plan {
    let main = (width / 2., ring_height / 2.);
    let radius = ((width - node.0) / 2., (ring_height - node.1) / 2.);
    let agents: Vec<_> = (0..n)
        .map(|i| {
            let angle = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::TAU / n as f32;
            (main.0 + radius.0 * angle.cos(), main.1 + radius.1 * angle.sin())
        })
        .collect();
    let clear = agents.iter().enumerate().all(|(i, a)| {
        !touching(*a, main, node, gap) && agents[..i].iter().all(|b| !touching(*a, *b, node, gap))
    });
    if clear {
        return Plan { ring: true, node, height: ring_height, main, agents };
    }
    // Each column takes its half, up to twice a ring box.
    let node = (((width - gutter) / 2.).min(node.0 * 2.), node.1);
    let pitch = node.1 + gap;
    let rows = n.div_ceil(2);
    let above = rows / 2;
    let row_y = |row: usize| (row as f32 + 0.5) * pitch;
    let agents = (0..n)
        .map(|i| {
            let side = if i % 2 == 0 { -1. } else { 1. };
            let row = i / 2 + usize::from(i / 2 >= above);
            (width / 2. + side * (gutter + node.0) / 2., row_y(row))
        })
        .collect();
    Plan { ring: false, node, height: (rows + 1) as f32 * pitch, main: (width / 2., row_y(above)), agents }
}

/// The way from the main agent to a box in the columns: along the trunk to its
/// row, then across to its near side.
fn trunk_path(main: (f32, f32), agent: (f32, f32), node_width: f32) -> [Point<Pixels>; 3] {
    let side = if agent.0 < main.0 { node_width / 2. } else { -node_width / 2. };
    [point(px(main.0), px(main.1)), point(px(main.0), px(agent.1)), point(px(agent.0 + side), px(agent.1))]
}

/// A point `p` of the way along a path of two straight runs.
fn walk(path: [Point<Pixels>; 3], p: f32) -> Point<Pixels> {
    let long = |a: Point<Pixels>, b: Point<Pixels>| f32::from(b.x - a.x).hypot(f32::from(b.y - a.y));
    let (first, second) = (long(path[0], path[1]), long(path[1], path[2]));
    let gone = p.clamp(0., 1.) * (first + second);
    let (a, b, t) = if gone < first {
        (path[0], path[1], gone / first.max(1.))
    } else {
        (path[1], path[2], (gone - first) / second.max(1.))
    };
    point(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
}

impl Agents {
    pub(super) fn graph(&self, m: &Moment, cx: &Context<Self>) -> Vec<AnyElement> {
        let t = theme::get(cx);
        let c = t.color;
        let width = if self.replay.stage > px(0.) {
            self.replay.stage
        } else {
            theme::DOCK_TAB_MAX_WIDTH * 2.
        };
        let plan = plan(
            self.rows.len(),
            f32::from(width),
            (f32::from(theme::DOCK_TAB_MAX_WIDTH / 2.), f32::from(t.control.xl.height + t.space.s2)),
            f32::from(theme::BLOCK_MAX_HEIGHT),
            f32::from(t.space.s1h),
            f32::from(t.space.s6),
        );
        let ring = plan.ring;
        let height = px(plan.height);
        let node = size(px(plan.node.0), px(plan.node.1));
        let middle = point(px(plan.main.0), px(plan.main.1));
        let places: Vec<Point<Pixels>> = plan.agents.iter().map(|a| point(px(a.0), px(a.1))).collect();
        let route = |agent: usize| trunk_path(plan.main, plan.agents[agent], plan.node.0);
        let curve = |agent: usize, from_agent: bool| {
            let (a, b) = if from_agent {
                (places[agent], middle)
            } else {
                (middle, places[agent])
            };
            (a, bend(a, b, t.space.s4), b)
        };
        let mut edges = Vec::new();
        // In the columns each agent has one line, and says its count itself.
        let talked = |i: usize| m.sent().filter(|(_, (a, _))| *a == i).count();
        let branches: Vec<_> = (0..self.rows.len())
            .filter(|i| !ring && talked(*i) > 0)
            .map(|i| (route(i), talked(i)))
            .collect();
        for i in 0..self.rows.len() {
            if !ring {
                break;
            }
            for from_agent in [false, true] {
                let count = m
                    .sent()
                    .filter(|(_, (a, x))| *a == i && x.from_agent == from_agent)
                    .count();
                if count > 0 {
                    let (from, control, to) = curve(i, from_agent);
                    edges.push(Edge {
                        from,
                        control,
                        to,
                        count,
                    });
                }
            }
        }
        let counts: Vec<_> = edges
            .iter()
            .map(|e| {
                let at = along(e.from, e.control, e.to, 0.5);
                div()
                    .absolute()
                    .left(at.x - t.space.s2)
                    .top(at.y - t.space.s2)
                    .px(t.space.s1)
                    .rounded(t.radius.xs)
                    .bg(c.rail)
                    .text_role(Role::Quiet, cx)
                    .text_color(c.text_muted)
                    .child(e.count.to_string())
            })
            .collect();
        // Only while the clock runs is anything on its way.
        let window = FLIGHT * self.replay.speed();
        let dots: Vec<_> = if self.replay.play.is_some() && !t.reduce_motion {
            m.sent()
                .filter(|(_, (_, x))| m.at - x.at < window)
                .map(|(_, (agent, x))| {
                    let gone = (m.at - x.at) as f32 / window as f32;
                    let at = if ring {
                        let (a, q, b) = curve(*agent, x.from_agent);
                        along(a, q, b, gone)
                    } else {
                        walk(route(*agent), if x.from_agent { 1. - gone } else { gone })
                    };
                    div()
                        .absolute()
                        .left(at.x - t.space.s1)
                        .top(at.y - t.space.s1)
                        .size(t.space.s2)
                        .rounded(t.radius.pill)
                        .bg(kind_colour(x.kind, cx))
                })
                .collect()
        } else {
            vec![]
        };
        let weak = cx.weak_entity();
        let known = self.replay.stage;
        let line = c.border_strong;
        let drawing = canvas(
            move |bounds, _, cx| {
                if bounds.size.width != known {
                    let (weak, width) = (weak.clone(), bounds.size.width);
                    cx.defer(move |cx| {
                        let _ = weak.update(cx, |s, cx| {
                            s.replay.stage = width;
                            cx.notify();
                        });
                    });
                }
            },
            move |bounds, _, window, _| {
                for edge in &edges {
                    let thick = theme::stroke::HAIRLINE * (edge.count.min(5) as f32);
                    let mut path = PathBuilder::stroke(thick);
                    path.move_to(bounds.origin + edge.from);
                    path.curve_to(bounds.origin + edge.to, bounds.origin + edge.control);
                    match path.build() {
                        Ok(path) => window.paint_path(path, line),
                        Err(error) => eprintln!("Agent graph line: {error}"),
                    }
                }
                for (way, count) in &branches {
                    let mut path = PathBuilder::stroke(theme::stroke::HAIRLINE * ((*count).min(5) as f32));
                    path.move_to(bounds.origin + way[0]);
                    path.line_to(bounds.origin + way[1]);
                    path.line_to(bounds.origin + way[2]);
                    match path.build() {
                        Ok(path) => window.paint_path(path, line),
                        Err(error) => eprintln!("Agent graph line: {error}"),
                    }
                }
            },
        )
        .absolute()
        .size_full();
        let place_node = |at: Point<Pixels>| {
            div()
                .absolute()
                .left(at.x - node.width / 2.)
                .top(at.y - node.height / 2.)
                .w(node.width)
                .h(node.height)
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .px(t.space.s1)
                .rounded(t.radius.md)
                .bg(c.popover)
                .border(theme::stroke::HAIRLINE)
        };
        let words = |mark: Option<AnyElement>, name: String, under: String| {
            [
                div()
                    .flex()
                    .items_center()
                    .gap(t.space.s1)
                    .max_w_full()
                    .children(mark)
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_role(Role::Name, cx)
                                                        .child(name),
                    )
                    .into_any_element(),
                div()
                    .max_w_full()
                    .truncate()
                    .text_role(Role::Quiet, cx)
                    .text_color(c.text_muted)
                    .child(under)
                    .into_any_element(),
            ]
        };
        let running = self
            .rows
            .iter()
            .filter(|a| a.state(m.at) == State::Running)
            .count();
        let mut stage = div()
            .debug_selector(|| "graph".into())
            .relative()
            .flex_none()
            .w_full()
            .h(height)
            .child(drawing)
            .children(counts)
            .child(
                place_node(middle)
                    .border_color(c.border_strong)
                    .children(words(
                        None,
                        "Main agent".into(),
                        format!("{running} running"),
                    )),
            );
        for (i, a) in self.rows.iter().enumerate() {
            let ran = clock((m.at.min(a.ended_at_ms.unwrap_or(m.at)) - a.started_at_ms).max(0));
            let under = match a.state(m.at) {
                State::NotStarted => "not started".into(),
                State::Running => ran,
                State::Completed => format!("{ran} · done"),
                State::Failed => format!("{ran} · failed"),
                State::Stopped => format!("{ran} · stopped"),
            };
            let under: String = match talked(i) {
                0 => under,
                _ if ring => under,
                count => format!("{under} · {count} msg"),
            };
            let picked = self.replay.pick == Some(i);
            stage = stage.child(
                place_node(places[i])
                    .id(("node", i))
                    .debug_selector(move || format!("node-{i}"))
                    .border_color(if picked { c.accent } else { c.border })
                    .cursor_pointer()
                    .tooltip(ui::tooltip(format!("Show {}'s messages", a.label())))
                    .children(words(Some(status_mark(a, cx)), a.label().to_owned(), under))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.replay.pick = if picked { None } else { Some(i) };
                        cx.notify();
                    })),
            );
        }
        stage = stage.children(dots);
        let legend = div()
            .flex()
            .flex_none()
            .flex_wrap()
            .gap(t.space.s3)
            .text_role(Role::Quiet, cx)
            .text_color(c.text_subtle)
            .child("Thicker line: more messages")
            .child("A moving dot: a message on its way");
        let mut out = Vec::new();
        // Said above the graph, so it is read before the graph runs off the page.
        if !ring {
            out.push(
                div()
                    .flex_none()
                    .text_role(Role::Quiet, cx)
                    .text_color(c.text_muted)
                    .child(format!("All {} agents, the main agent half way down: scroll to see them.", self.rows.len()))
                    .into_any_element(),
            );
        }
        out.extend([stage.into_any_element(), legend.into_any_element()]);
        if let Some(i) = self.replay.pick.filter(|i| *i < self.rows.len()) {
            let a = &self.rows[i];
            out.push(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(t.space.s2)
                    .child(status_mark(a, cx))
                    .child(
                        div()
                            .flex_none()
                            .text_role(Role::Strong, cx)
                            .child(a.label().to_owned()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(c.text_muted)
                            .child(a.description.clone()),
                    )
                    .child(
                        ui::button("unpick", "Close", ui::ButtonKind::Ghost, cx).on_click(
                            cx.listener(|s, _, _, cx| {
                                s.replay.pick = None;
                                cx.notify();
                            }),
                        ),
                    )
                    .into_any_element(),
            );
            let mine: Vec<_> = m.sent().filter(|(_, (agent, _))| *agent == i).collect();
            if mine.is_empty() {
                out.push(
                    div()
                        .text_color(c.text_muted)
                        .child("No messages yet.")
                        .into_any_element(),
                );
            }
            out.extend(mine.into_iter().map(|(_, (_, x))| {
                div()
                    .flex()
                    .flex_none()
                    .gap(t.space.s2)
                    .text_role(Role::Name, cx)
                    .child(
                        div()
                            .flex_none()
                            .text_color(c.text_muted)
                            .child(moment(m.start, x.at)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_color(kind_colour(x.kind, cx))
                            .child(x.kind.label()),
                    )
                    .child(div().flex_1().min_w_0().child(x.text.clone()))
                    .into_any_element()
            }));
        } else if let Some((number, (agent, message))) = m.sent().last() {
            out.push(self.card(m, number + 1, *agent, message, cx));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    // Named one by one: `super::*` would bring the kit's own `test` attribute.
    use super::{plan, touching};
    use aurora_theme as theme;

    /// No box on another, none off the sides or past the stage's foot, at
    /// every count and width the panel has.
    #[test]
    fn no_two_boxes_intersect() {
        let node = (f32::from(theme::DOCK_TAB_MAX_WIDTH / 2.), f32::from(theme::BLOCK_MAX_HEIGHT / 6.));
        let widths = [theme::DOCK_MIN_SHARE, theme::DOCK_SHARE, theme::DOCK_EXPANDED_SHARE]
            .map(|share| f32::from(theme::WINDOW_WIDTH * share) * 0.9);
        for n in [1, 4, 15, 40] {
            for width in widths {
                let plan = plan(n, width, node, f32::from(theme::BLOCK_MAX_HEIGHT), 6., f32::from(theme::BLOCK_MAX_HEIGHT / 12.));
                let mut boxes = plan.agents.clone();
                boxes.push(plan.main);
                assert_eq!(boxes.len(), n + 1);
                for (i, a) in boxes.iter().enumerate() {
                    let (half_w, half_h) = (plan.node.0 / 2., plan.node.1 / 2.);
                    assert!(a.0 - half_w >= -0.5 && a.0 + half_w <= width + 0.5, "{n} at {width}: off the side");
                    assert!(a.1 - half_h >= -0.5 && a.1 + half_h <= plan.height + 0.5, "{n} at {width}: off the stage");
                    for b in &boxes[..i] {
                        assert!(!touching(*a, *b, plan.node, -0.5), "{n} at {width}: {a:?} on {b:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_few_agents_keep_todays_ring() {
        let width = f32::from(theme::WINDOW_WIDTH * theme::DOCK_SHARE);
        let node = (f32::from(theme::DOCK_TAB_MAX_WIDTH / 2.), f32::from(theme::BLOCK_MAX_HEIGHT / 6.));
        assert!(plan(4, width, node, f32::from(theme::BLOCK_MAX_HEIGHT), 6., 24.).ring);
        assert!(!plan(40, width, node, f32::from(theme::BLOCK_MAX_HEIGHT), 6., 24.).ring);
    }
}
