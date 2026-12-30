//! The context ring's face as today's (`ContextRing.tsx`): a thin circle filled
//! from the top, the number inside. Drawn here because the Kit's circle takes
//! three quarters of the size it is given and a line half as thick again,
//! which cut into the number.

use aurora_theme as theme;
use gpui_kit::{
    canvas, div, point, px, relative, Bounds, Hsla, IntoElement, LineCap, ParentElement as _,
    PathBuilder, PathStyle, Pixels, Point, SharedString, StrokeOptions, Styled as _, Window,
};

/// `full` of 0..=100, and the number to write.
pub(crate) fn face(t: &theme::Theme, full: f32, number: u64, band: Hsla) -> impl IntoElement {
    let track = t.color.text.opacity(theme::opacity::RING_TRACK);
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .text_size(if number >= 100 {
            theme::RING_NUMBER_WIDE
        } else {
            theme::RING_NUMBER
        })
        .line_height(relative(1.))
        .font_weight(t.roles.get(theme::Role::Section).weight)
        .text_color(t.color.text_muted)
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    arc(bounds, 1.0, track, window);
                    arc(bounds, full / 100.0, band, window);
                },
            )
            .absolute()
            .inset_0(),
        )
        .child(SharedString::from(number.to_string()))
}

/// Part of the circle, clockwise from the top. In quarters at most: an arc
/// whose ends meet has no direction.
fn arc(bounds: Bounds<Pixels>, share: f32, color: Hsla, window: &mut Window) {
    let share = share.clamp(0.0, 1.0);
    if share <= 0.0 {
        return;
    }
    let line = f32::from(theme::stroke::RING);
    let radius = (f32::from(bounds.size.width) - line) / 2.0;
    let at = |share: f32| -> Point<Pixels> {
        let angle = share * std::f32::consts::TAU;
        bounds.center() + point(px(radius * angle.sin()), px(-radius * angle.cos()))
    };
    let mut path = PathBuilder::stroke(theme::stroke::RING);
    path.style = PathStyle::Stroke(StrokeOptions {
        line_width: line,
        line_cap: LineCap::Round,
        ..Default::default()
    });
    path.move_to(at(0.0));
    let parts = (share * 4.0).ceil().max(1.0) as usize;
    for part in 1..=parts {
        let to = at(share * part as f32 / parts as f32);
        path.arc_to(point(px(radius), px(radius)), px(0.0), false, true, to);
    }
    match path.build() {
        Ok(path) => window.paint_path(path, color),
        Err(error) => eprintln!("composer: could not draw the context ring: {error}"),
    }
}
