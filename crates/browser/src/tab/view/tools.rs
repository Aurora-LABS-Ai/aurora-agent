//! The row under the toolbar: show as a device, zoom, find, screenshot.
use super::super::devices::{Device, DEVICES};
use super::BrowserTab;
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::component::Disableable as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

impl BrowserTab {
    pub(super) fn tools_row(&self, cx: &mut Context<Self>) -> Div {
        let t = theme::get(cx);
        let (size, color) = (t.control.sm, t.color);
        let (space, label) = (t.space.clone(), t.roles.get(theme::Role::Quiet).size);
        // A device sets the page's size, so zoom would change the device's width.
        let locked = self.device.is_some();
        let percent = format!("{}%", (if locked { 1.0 } else { self.zoom } * 100.).round());
        let options = std::iter::once(("default", "Default")).chain(DEVICES.iter().map(|d| (d.id, d.label)));
        let devices = ui::segmented("device", "Show the page as", options, self.device.map_or("default", |d| d.id))
            .on_change({
                let tab = cx.weak_entity();
                move |id, _, cx| {
                    let _ = tab.update(cx, |tab, cx| tab.show_as(Device::by_id(&id), cx));
                }
            });
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(space.s2)
            .px(space.s2)
            .py(space.s1)
            .border_b(theme::stroke::HAIRLINE)
            .border_color(color.border)
            .child(devices)
            .child(div().flex_1().min_w_0().text_size(label).map(|line| match &self.notice {
                Some((words, tone)) => line
                    .text_color(if matches!(tone, ui::Tone::Danger) { color.removed } else { color.text_muted })
                    .truncate()
                    .child(words.clone()),
                None => line,
            }))
            .child(ui::icon_button("zoom-out", ui::Name::ZoomOut, "Zoom out", size, cx).disabled(locked).on_click(cx.listener(|tab, _, _, cx| tab.zoom_step(false, cx))))
            .child(
                ui::button("zoom-reset", percent, ui::ButtonKind::Ghost, cx)
                    .disabled(locked || self.zoom == 1.0)
                    .on_click(cx.listener(|tab, _, _, cx| tab.set_zoom(1.0, cx))),
            )
            .child(ui::icon_button("zoom-in", ui::Name::ZoomIn, "Zoom in", size, cx).disabled(locked).on_click(cx.listener(|tab, _, _, cx| tab.zoom_step(true, cx))))
            .child(ui::icon_button("find", ui::Name::Search, "Find in page (Ctrl+F)", size, cx).on_click(cx.listener(|tab, _, window, cx| tab.set_find(!tab.find_open, window, cx))))
            .child(
                ui::icon_button("shot", ui::Name::BrowserScreenshot, "Screenshot to your message", size, cx)
                    .disabled(self.at_start())
                    .on_click(cx.listener(|tab, _, _, cx| tab.take_screenshot(cx))),
            )
            .child(
                div().debug_selector(|| "open-outside".into()).child(
                    ui::icon_button("outside", ui::Name::External, "Open in your browser", size, cx)
                        .disabled(self.at_start())
                        // Only web and mail addresses leave the window; the rest says why.
                        .on_click(cx.listener(|tab, _, window, cx| ui::open_link(tab.url(), window, cx))),
                ),
            )
            .when(self.find_open, |row| row.child(div().w_full().child(ui::search(&self.find).full())))
    }
}
