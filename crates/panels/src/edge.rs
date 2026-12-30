use crate::Dock;
use aurora_theme as theme;
use gpui_kit::*;

struct Edge;
impl Render for Edge {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement { div() }
}

/// Mount immediately left of the right-aligned panel, outside its clipping box.
pub fn resize_edge(dock: &Entity<Dock>, width: Pixels, cx: &App) -> impl IntoElement {
    let weak = dock.downgrade();
    let t = theme::get(cx);
    let hover = t.color.border_strong;
    div().id("dock-edge").debug_selector(|| "resize-edge".into()).h_full().flex_none()
        .w(t.space.s1).cursor_col_resize().hover(move |d| d.bg(hover))
        .on_drag((), |_, _, _, cx| cx.new(|_| Edge))
        .on_drag_move::<()>(move |ev, _, cx| {
            if width <= theme::RAIL_MIN_WIDTH + theme::ICON_RAIL_WIDTH { return; }
            let pixels = (width - ev.event.position.x).clamp(width * theme::DOCK_MIN_SHARE, width * theme::DOCK_MAX_SHARE);
            let _ = weak.update(cx, |dock, cx| dock.set_width_share(pixels / width, cx));
        })
}
