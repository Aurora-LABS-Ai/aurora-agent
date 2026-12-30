use super::*;
use gpui_kit::px;

fn card(x: f32, y: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(120.0), px(50.0)))
}

fn edge(from: NodeAt, to: NodeAt) -> Edge {
    Edge { from, to, label: Some("words".into()), tone: None }
}

/// Two layers: three cards over one.
fn cards() -> HashMap<NodeAt, Bounds<Pixels>> {
    HashMap::from([
        ((0, 0), card(0.0, 0.0)),
        ((0, 1), card(140.0, 0.0)),
        ((0, 2), card(280.0, 0.0)),
        ((1, 0), card(140.0, 100.0)),
    ])
}

#[test]
fn lines_into_one_card_arrive_apart_and_in_order() {
    let edges = [edge((0, 2), (1, 0)), edge((0, 0), (1, 0)), edge((0, 1), (1, 0))];
    let lines: Vec<Curve> = route(Flow::Down, &cards(), &edges, px(6.0)).into_iter().flatten().collect();
    assert_eq!(lines.len(), 3);
    // From the left, the middle and the right, whatever order they came in.
    assert!(lines[1].to.x < lines[2].to.x && lines[2].to.x < lines[0].to.x);
    for line in &lines {
        assert_eq!(line.from.y, px(50.0));
        assert_eq!(line.to.y, px(94.0), "the arrow's length above the card");
        assert_eq!(line.heading, point(0.0, 1.0));
    }
}

#[test]
fn a_line_back_and_one_within_a_layer_point_at_their_card() {
    let edges = [edge((1, 0), (0, 0)), edge((0, 0), (0, 1))];
    let lines: Vec<Curve> = route(Flow::Down, &cards(), &edges, px(6.0)).into_iter().flatten().collect();
    assert_eq!((lines[0].from.y, lines[0].to.y), (px(100.0), px(56.0)));
    assert_eq!(lines[0].heading, point(0.0, -1.0));
    assert_eq!((lines[1].from.y, lines[1].to.y), (px(50.0), px(56.0)));
    assert_eq!(lines[1].heading, point(0.0, -1.0));
}

#[test]
fn side_by_side_the_same_rules_turn() {
    let across = HashMap::from([((0, 0), card(0.0, 0.0)), ((1, 0), card(200.0, 0.0))]);
    let lines = route(Flow::Across, &across, &[edge((0, 0), (1, 0))], px(6.0));
    let line = lines[0].unwrap();
    assert_eq!((line.from.x, line.to.x), (px(120.0), px(194.0)));
    assert_eq!(line.heading, point(1.0, 0.0));
}

#[test]
fn labels_never_cover_a_card_or_each_other() {
    let edges = [edge((0, 0), (1, 0)), edge((0, 1), (1, 0)), edge((0, 2), (1, 0))];
    let cards = cards();
    let curves = route(Flow::Down, &cards, &edges, px(6.0));
    let room = Bounds::new(point(px(0.0), px(0.0)), size(px(400.0), px(150.0)));
    let label = size(px(70.0), px(18.0));
    let labels: Vec<_> = (0..3).map(|i| (i, label)).collect();
    let placed = place(&curves, &labels, &cards, room, px(2.0), false);
    assert!(placed.iter().flatten().count() >= 2, "{placed:?}");
    let boxes: Vec<_> = placed.iter().flatten().map(|at| Bounds::new(*at, label)).collect();
    for (i, a) in boxes.iter().enumerate() {
        assert!(!cards.values().any(|card| card.intersects(a)), "{a:?}");
        assert!(boxes.iter().skip(i + 1).all(|b| !a.intersects(b)), "{boxes:?}");
    }
    // One too tall for the gap has no place at all.
    let tall = [(0, size(px(70.0), px(60.0)))];
    assert_eq!(place(&curves, &tall, &cards, room, px(2.0), false), vec![None]);
}

#[test]
fn a_label_does_not_stand_on_another_line() {
    // Two lines that cross in the middle of the gap.
    let edges = [edge((0, 0), (1, 1)), edge((0, 1), (1, 0))];
    let cards = HashMap::from([
        ((0, 0), card(0.0, 0.0)),
        ((0, 1), card(300.0, 0.0)),
        ((1, 0), card(0.0, 150.0)),
        ((1, 1), card(300.0, 150.0)),
    ]);
    let curves = route(Flow::Down, &cards, &edges, px(6.0));
    let room = Bounds::new(point(px(0.0), px(0.0)), size(px(420.0), px(200.0)));
    let label = size(px(40.0), px(16.0));
    let placed = place(&curves, &[(0, label), (1, label)], &cards, room, px(2.0), false);
    for (i, at) in placed.iter().enumerate() {
        let at = Bounds::new(at.expect("room beside the crossing"), label);
        let other = curves[1 - i].unwrap();
        assert!((0..=100).all(|k| !at.contains(&other.at(k as f32 / 100.0))), "label {i}: {at:?}");
    }
}
