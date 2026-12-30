// Named one by one: the kit's own `test` macro would take `#[test]`.
use super::fit;
use gpui_kit::{point, px, size, Bounds};

#[test]
fn a_chosen_size_is_centred_both_ways_and_never_enlarged() {
    let area = Bounds::new(point(px(100.), px(50.)), size(px(600.), px(800.)));
    // Smaller than the room: actual size, in the middle.
    let (small, shrink) = fit(area, size(px(400.), px(300.)), px(16.));
    assert_eq!((shrink, small.origin), (1., point(px(200.), px(300.))));
    // Wider than the room: shrunk to it, still centred.
    let (wide, shrink) = fit(area, size(px(1440.), px(900.)), px(16.));
    assert!((shrink - 568. / 1440.).abs() < 0.001);
    assert!((wide.origin.x - px(116.)).abs() < px(0.01));
    assert!((wide.center().y - area.center().y).abs() < px(0.01));
}
