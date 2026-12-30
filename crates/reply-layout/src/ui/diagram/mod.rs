//! A diagram: layers of cards with lines between them.
//!
//! Two or three light layers stand side by side. Otherwise each layer is a row
//! of its own with its name beside it, which keeps every card wide enough to
//! read. Cards are as tall as their words; the lines are drawn from where the
//! cards came to lie, in the same frame (`route.rs`).

mod route;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use aurora_theme::{self as theme, Role};
use aurora_ui as ui;
use gpui_kit::base::Button;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use self::route::{Curve, Flow};
use super::words::{bare, card, dot, framed, tag, tone_color, Field};
use super::Draw;
use crate::lang::model::{Column, DiagramNode, Edge, NodeAt};
use crate::lang::trace;

/// Where the cards came to lie, and the lines worked out from it.
#[derive(Default)]
struct Laid {
    cards: HashMap<NodeAt, Bounds<Pixels>>,
    lines: Vec<Option<Curve>>,
}

type Shared = Rc<RefCell<Laid>>;

/// The measures of one diagram.
struct Plan {
    flow: Flow,
    /// Beside its layer, a name's width; none when names stand above.
    names: Option<Pixels>,
    /// A card's width and how many stand in one row, by layer.
    layers: Vec<(Pixels, usize)>,
    /// Between two cards of a layer.
    gap: Pixels,
    /// Between two layers.
    between: Pixels,
}

fn title_of(node: &DiagramNode, cx: &App) -> Field {
    let t = theme::get(cx);
    Field::new(&node.title, Role::Name, t.roles.get(Role::Section).weight, t.color.text, cx)
}

fn caption_of(caption: &str, cx: &App) -> Field {
    let t = theme::get(cx);
    Field::new(caption, Role::Quiet, t.roles.get(Role::Quiet).weight, t.color.text_muted, cx)
}

fn name_of(column: &Column, cx: &App) -> Field {
    let t = theme::get(cx);
    Field::new(&column.label, Role::Label, t.roles.get(Role::Label).weight, t.color.text_muted, cx)
}

fn label_of(edge: &Edge, cx: &App) -> Option<Field> {
    let t = theme::get(cx);
    edge.label
        .as_deref()
        .map(|label| Field::new(label, Role::Quiet, t.roles.get(Role::Quiet).weight, t.color.text_muted, cx))
}

/// What a card needs so that no word in it is broken.
fn least(node: &DiagramNode, window: &Window, cx: &App) -> Pixels {
    let t = theme::get(cx);
    let words = title_of(node, cx).widest(window);
    let caption = node.caption.as_deref().map_or(Pixels::ZERO, |c| caption_of(c, cx).widest(window));
    words.max(caption) + t.space.s3 * 2.0 + theme::stroke::HAIRLINE * 2.0
}

fn plan(columns: &[Column], edges: &[Edge], room: Pixels, window: &Window, cx: &App) -> Plan {
    let t = theme::get(cx);
    let quiet = t.roles.get(Role::Quiet);
    let least: Vec<Pixels> = columns
        .iter()
        .map(|c| c.nodes.iter().map(|n| least(n, window, cx)).fold(theme::MENU_WIDTH * 0.5, Pixels::max))
        .collect();
    let labelled = edges.iter().any(|e| e.label.is_some());

    // Side by side: only with room to read every card, and for the lines.
    let across = if labelled { theme::MENU_WIDTH * 0.45 } else { t.space.s6 * 2.0 };
    let gaps = across * (columns.len() as f32 - 1.0);
    let share = (room - gaps) / columns.len() as f32;
    let widest = least.iter().copied().fold(theme::MENU_WIDTH * 0.7, Pixels::max);
    if columns.len() < 4 && share >= widest {
        return Plan {
            flow: Flow::Across,
            names: None,
            layers: columns.iter().map(|c| (share, c.nodes.len())).collect(),
            gap: t.space.s3,
            between: across,
        };
    }

    let gap = t.space.s3;
    let names = (room >= theme::COLUMN_WIDTH * 0.7 && columns.iter().any(|c| !c.label.is_empty())).then(|| {
        columns
            .iter()
            .map(|c| name_of(c, cx).widest(window))
            .fold(theme::MENU_WIDTH * 0.35, Pixels::max)
            .min(theme::MENU_WIDTH * 0.6)
    });
    let row = room - names.map_or(Pixels::ZERO, |w| w + t.space.s4);
    let layers = columns
        .iter()
        .zip(least)
        .map(|(column, least)| {
            let count = column.nodes.len();
            let fit = ((row + gap) / (least.min(row) + gap)).floor() as usize;
            let rows = count.div_ceil(fit.clamp(1, count.max(1)));
            let per = count.div_ceil(rows.max(1)).max(1);
            let width = (row - gap * (per as f32 - 1.0)) / per as f32;
            (width, per)
        })
        .collect();
    // A label stands clear of the cards over and under it, and a line that goes
    // far to the side has the height to bend.
    let label = quiet.size * quiet.line + t.space.half * 2.0;
    let between = if labelled { label + t.space.s6 * 2.0 } else { t.space.s6 + t.space.s2 };
    Plan { flow: Flow::Down, names, layers, gap, between }
}

/// What a picked card does to the rest of the diagram.
struct Path {
    picked: Option<NodeAt>,
    nodes: HashSet<NodeAt>,
    edges: HashSet<usize>,
}

impl Path {
    fn aside(&self, node: NodeAt) -> bool {
        self.picked.is_some() && !self.nodes.contains(&node)
    }
}

fn node_card(draw: &Draw, key: &str, at: NodeAt, node: &DiagramNode, path: &Path, laid: &Shared, cx: &App) -> Div {
    let t = theme::get(cx);
    let chosen = path.picked == Some(at);
    let (held, owned, seen) = (draw.clone(), key.to_string(), laid.clone());
    let face = div()
        .flex()
        .flex_col()
        .w_full()
        .min_w_0()
        .gap(t.space.half)
        .when(path.aside(at), |d| d.opacity(theme::opacity::DIM))
        .child(
            div()
                .flex()
                .items_center()
                .gap(t.space.s1h)
                .min_w_0()
                .children(node.tone.map(|tone| dot(tone, cx)))
                .child(title_of(node, cx).draw())
                .children(node.badge.as_deref().map(|b| tag(b, cx))),
        )
        .children(node.caption.as_deref().map(|c| caption_of(c, cx).draw()));
    let button = Button::new(SharedString::from(format!("node-{}-{}", at.0, at.1)))
        .accessibility_label(bare(&node.title))
        .selected(chosen)
        .flex()
        .flex_col()
        // From the top, so the titles of a row stand on one line.
        .justify_start()
        .items_start()
        .size_full()
        .px(t.space.s3)
        .py(t.space.s2)
        .rounded(t.radius.md)
        // Solid: a line that skips a layer passes behind it.
        .bg(t.color.surface_elevated)
        .border(theme::stroke::HAIRLINE)
        .border_color(if chosen { t.color.accent } else { t.color.border_strong })
        .cursor_pointer()
        .hover(|s| s.bg(t.color.popover_hover))
        .focus_visible(|s| s.border_color(t.color.focus))
        .on_click(move |_, _, cx| {
            let key = owned.clone();
            held.change(cx, |state| {
                state.node = (state.node != Some((key.clone(), at))).then_some((key, at));
            });
        })
        .child(face);
    div()
        .relative()
        .debug_selector(move || format!("card-{}-{}", at.0, at.1))
        .child(button)
        .child(
            canvas(
                move |bounds, _, _| {
                    seen.borrow_mut().cards.insert(at, bounds);
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
}

/// The colour and width each line is drawn with; a lit one after the others.
struct Look {
    edge: usize,
    color: Hsla,
    width: Pixels,
}

fn looks(edges: &[Edge], path: &Path, cx: &App) -> Vec<Look> {
    let t = theme::get(cx);
    let mut looks: Vec<Look> = edges
        .iter()
        .enumerate()
        .map(|(i, edge)| {
            let lit = path.edges.contains(&i);
            // A tone is the dot on the label; without one the line carries it.
            let own = edge.tone.filter(|_| edge.label.is_none()).map(|tone| tone_color(tone, &t.color));
            let color = match (lit, path.picked) {
                (true, _) => t.color.accent,
                (false, Some(_)) => t.color.border_strong,
                (false, None) => own.unwrap_or(t.color.text_subtle.opacity(theme::opacity::RULE)),
            };
            let width = if lit { theme::stroke::RING } else { theme::stroke::HAIRLINE * 1.25 };
            Look { edge: i, color, width }
        })
        .collect();
    looks.sort_by_key(|look| path.edges.contains(&look.edge));
    looks
}

fn paint_line(curve: &Curve, look: &Look, tip: Pixels, window: &mut Window) {
    let mut line = PathBuilder::stroke(look.width);
    line.move_to(curve.from);
    line.cubic_bezier_to(curve.to, curve.leave, curve.arrive);
    let (ahead, across) = (curve.heading, point(curve.heading.y, curve.heading.x));
    let base = curve.to;
    let half = tip * 0.55;
    let mut head = PathBuilder::fill();
    head.move_to(point(base.x + tip * ahead.x, base.y + tip * ahead.y));
    head.line_to(point(base.x + half * across.x, base.y + half * across.y));
    head.line_to(point(base.x - half * across.x, base.y - half * across.y));
    head.close();
    for path in [line.build(), head.build()] {
        match path {
            Ok(path) => window.paint_path(path, look.color),
            Err(error) => eprintln!("a diagram line could not be drawn: {error}"),
        }
    }
}

/// The lines, under the cards. They read what the last layer of the stage
/// ([`labels`]) worked out: painting starts when all of it has been laid out.
fn lines(looks: Vec<Look>, laid: Shared, tip: Pixels) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |_, _, window, _| {
            let laid = laid.borrow();
            for look in &looks {
                if let Some(Some(curve)) = laid.lines.get(look.edge) {
                    paint_line(curve, look, tip, window);
                }
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// The words on the lines, over everything, each where it covers nothing. One
/// with no such place is left out until its card is picked: then only the
/// picked card's own lines are named, and there is room for them.
fn labels(flow: Flow, edges: &[Edge], path: &Path, laid: Shared, tip: Pixels, cx: &App) -> impl IntoElement {
    let t = theme::get(cx);
    let widest = theme::MENU_WIDTH * if flow == Flow::Across { 0.4 } else { 0.8 };
    let words: Vec<(usize, AnyElement)> = edges
        .iter()
        .enumerate()
        .filter(|(_, edge)| path.picked.is_none_or(|at| edge.from == at || edge.to == at))
        .filter_map(|(i, edge)| {
            let words = label_of(edge, cx)?;
            let label = div()
                .flex()
                .items_center()
                .gap(t.space.s1)
                .max_w(widest)
                .px(t.space.s1h)
                .rounded(t.radius.sm)
                .bg(t.color.card)
                .children(edge.tone.map(|tone| dot(tone, cx)))
                .child(words.draw())
                .into_any_element();
            Some((i, label))
        })
        .collect();
    let (edges, air, anyway) = (edges.to_vec(), t.space.half, path.picked.is_some());
    canvas(
        move |room, window, cx| {
            let mut laid = laid.borrow_mut();
            laid.lines = route::route(flow, &laid.cards, &edges, tip);
            let mut words = words;
            let sizes: Vec<(usize, Size<Pixels>)> = words
                .iter_mut()
                .map(|(i, label)| {
                    let free = size(AvailableSpace::MaxContent, AvailableSpace::MaxContent);
                    (*i, label.layout_as_root(free, window, cx))
                })
                .collect();
            let places = route::place(&laid.lines, &sizes, &laid.cards, room, air, anyway);
            words
                .into_iter()
                .zip(places)
                .filter_map(|((_, mut label), place)| {
                    label.prepaint_at(place?, window, cx);
                    Some(label)
                })
                .collect::<Vec<_>>()
        },
        |_, words, window, cx| {
            for mut label in words {
                label.paint(window, cx);
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// The cards of one layer, in rows of `per`.
fn rows(cards: Vec<Div>, width: Pixels, per: usize, gap: Pixels) -> Div {
    let mut cards = cards.into_iter().peekable();
    let mut list = div().flex().flex_col().flex_1().min_w_0().gap(gap);
    while cards.peek().is_some() {
        list = list.child(
            div()
                .flex()
                .gap(gap)
                .children(cards.by_ref().take(per).map(|card| card.flex_none().w(width))),
        );
    }
    list
}

pub(crate) fn diagram(
    draw: &Draw,
    key: &str,
    title: &str,
    subtitle: Option<&str>,
    columns: &[Column],
    edges: &[Edge],
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let picked = draw
        .state
        .read(cx)
        .node
        .as_ref()
        .filter(|(k, _)| k == key)
        .map(|(_, at)| *at)
        .filter(|at| columns.get(at.0).is_some_and(|c| at.1 < c.nodes.len()));
    let (nodes, lit) = picked.map(|at| trace(at, edges)).unwrap_or_default();
    let path = Path { picked, nodes, edges: lit };
    let t = theme::get(cx).clone();
    let pad = t.space.s4;
    let room = draw.width - pad * 2.0 - theme::stroke::HAIRLINE * 2.0;
    let plan = plan(columns, edges, room, window, cx);
    let laid = Shared::default();
    let tip = t.space.s1h;

    let layers: Vec<Div> = columns
        .iter()
        .enumerate()
        .zip(&plan.layers)
        .map(|((c, column), &(width, per))| {
            let cards: Vec<Div> = column
                .nodes
                .iter()
                .enumerate()
                .map(|(n, node)| node_card(draw, key, (c, n), node, &path, &laid, cx))
                .collect();
            let name = (!column.label.is_empty()).then(|| name_of(column, cx).draw());
            match (plan.flow, plan.names) {
                (Flow::Across, _) => div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .w(width)
                    .gap(t.space.s2)
                    .children(name)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .justify_center()
                            .gap(plan.gap)
                            .children(cards),
                    ),
                (Flow::Down, Some(names)) => div()
                    .flex()
                    .items_center()
                    .gap(t.space.s4)
                    .child(div().flex_none().w(names).children(name))
                    .child(rows(cards, width, per, plan.gap)),
                (Flow::Down, None) => div()
                    .flex()
                    .flex_col()
                    .gap(t.space.s1h)
                    // On the card's own colour: a line may pass behind a name.
                    .children(name.map(|name| div().flex().child(name.w_auto().bg(t.color.card).pr(t.space.s1))))
                    .child(rows(cards, width, per, plan.gap)),
            }
        })
        .collect();
    let stage = div()
        .relative()
        .flex()
        .w_full()
        .gap(plan.between)
        .map(|d| if plan.flow == Flow::Down { d.flex_col() } else { d })
        .child(lines(looks(edges, &path, cx), laid.clone(), tip))
        .children(layers)
        .child(labels(plan.flow, edges, &path, laid, tip, cx));

    let body = card(cx).w_full().p(pad).child(stage);
    let head = framed(draw, title, subtitle, body, window, cx);
    if picked.is_none() {
        return head;
    }
    // Over the title's line, at its end: nothing moves when it comes.
    let held = draw.clone();
    div()
        .relative()
        .w_full()
        .child(head)
        .child(
            div().absolute().top_0().right_0().child(
                ui::button("clear-node", "Show all links", ui::ButtonKind::Ghost, cx)
                    .h(t.control.xs.height)
                    .on_click(move |_, _, cx| held.change(cx, |state| state.node = None)),
            ),
        )
        .into_any_element()
}
