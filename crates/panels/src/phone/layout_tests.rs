use super::layout::place;
use gpui_kit::{point, px, size, Bounds, Pixels};

fn room() -> Bounds<Pixels> {
    Bounds::new(point(px(0.), px(0.)), size(px(400.), px(800.)))
}

#[test]
fn the_skin_fits_upright_and_turned_and_only_its_own_shape() {
    let up = place(room(), 1440. / 3120., true);
    assert!(up.skin && !up.landscape);
    assert!(up.device.size.height <= px(800.) && up.device.size.width <= px(400.));
    assert!(up.device.contains(&up.screen.origin));
    assert!(up.screen.size.width < up.screen.size.height);

    let turned = place(room(), 3120. / 1440., true);
    assert!(turned.skin && turned.landscape);
    assert!((f32::from(turned.device.size.width) - 400.).abs() < 0.01);
    assert!(turned.screen.size.width > turned.screen.size.height);
    assert!(turned.screen.right() <= turned.device.right());

    // A tablet's shape, or no skin pictures: a plain screen of its own shape.
    for plain in [place(room(), 0.75, true), place(room(), 1440. / 3120., false)] {
        assert!(!plain.skin);
        assert_eq!(plain.screen, plain.device);
    }
}
