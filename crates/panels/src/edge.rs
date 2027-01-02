use crate::Dock;
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::*;

/// Mount immediately left of the right-aligned panel, outside its clipping box.
pub fn resize_edge(dock: &Entity<Dock>, width: Pixels, cx: &App) -> impl IntoElement {
    let weak = dock.downgrade();
    let strip = theme::get(cx).space.s1;
    ui::drag_edge::<Dock>("resize-edge", ui::CardSide::Left, move |left, _, cx| {
        if width <= theme::RAIL_MIN_WIDTH + theme::ICON_RAIL_WIDTH { return; }
        let pixels = (width - left - strip).clamp(width * theme::DOCK_MIN_SHARE, width * theme::DOCK_MAX_SHARE);
        let _ = weak.update(cx, |dock, cx| dock.set_width_share(pixels / width, cx));
    }, cx)
}
