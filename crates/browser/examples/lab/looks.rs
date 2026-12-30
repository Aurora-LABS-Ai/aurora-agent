//! The looks and the numbers: GPUI drawing on top of the page, rounded
//! corners, several pages at once, which video formats play, and a run of
//! resizing and scrolling to be filmed from outside.
//!
//! `--stay [--overlay] [--pages N] [--film]`
use super::win::Handle;
use crate::engine::Page;
use crate::surface::Surface;
use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::json;
use std::path::Path;
use std::time::Duration;

/// The page with a menu-like card and a tooltip drawn by GPUI over it.
pub struct Stage {
    pub view: Entity<Surface>,
    pub overlay: bool,
    /// A line of the window's own text above the page, with a tooltip button.
    pub header: bool,
    /// The whole browser tab, shown instead of the bare page.
    pub tab: Option<Entity<crate::tab::BrowserTab>>,
}

impl Render for Stage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(tab) = &self.tab {
            return div().size_full().child(tab.clone()).into_any_element();
        }
        let t = theme::get(cx);
        let card = |words: &str| {
            div()
                .px(t.space.s3)
                .py(t.space.s2)
                .rounded(t.radius.md)
                .bg(t.color.popover)
                .border(theme::stroke::HAIRLINE)
                .border_color(t.color.border_strong)
                .text_color(t.color.text)
                .shadow(t.shadow.control.clone())
                .child(words.to_owned())
        };
        div()
            .size_full()
            .p(t.space.s3)
            .bg(t.color.rail)
            .text_role(Role::Name, cx)
            .flex()
            .flex_col()
            .gap(t.space.s2)
            .when(self.header, |stage| {
                stage.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space.s3)
                        .text_color(t.color.text)
                        .child(ui::button("tip", "Hover me", ui::ButtonKind::Secondary, cx).tooltip("A real Kit tooltip over the page"))
                        .child("Aurora's own text: minimum illumination, filled with jittery little letters 1il|"),
                )
            })
            .child(div().flex_1().min_h_0().child(self.view.clone()))
            .when(self.overlay, |stage| {
                stage
                    .child(
                        div()
                            .absolute()
                            .top(t.space.s2)
                            .right(t.space.s5)
                            .flex()
                            .flex_col()
                            .gap(t.space.s1)
                            .child(card("Reload"))
                            .child(card("Open in your browser"))
                            .child(card("Copy address")),
                    )
                    .child(div().absolute().bottom(t.space.s1).left(t.space.s5).child(card("A tooltip over the page")))
            })
            .into_any_element()
    }
}

async fn sleep(cx: &mut AsyncApp, ms: u64) {
    cx.background_executor().timer(Duration::from_millis(ms)).await; // theme-exempt: test pacing
}

/// Open the extra pages and write down which formats play.
pub async fn numbers(page: Page, url: String, pages: usize, data: &Path, cx: &mut AsyncApp) -> Vec<Page> {
    let mut extra = Vec::new();
    for _ in 1..pages {
        let (bell, _ignored) = async_channel::bounded(1);
        let (tell, _events) = async_channel::unbounded();
        extra.push(Page::open(&url, 700, 600, 1.5, bell, tell, Vec::new()));
    }
    while !page.ready() {
        sleep(cx, 50).await;
    }
    sleep(cx, 1_500).await;
    let formats = page
        .evaluate(
            r#"(() => { const v = document.createElement('video'); const t = {
                'H.264 (mp4)': 'video/mp4; codecs="avc1.42E01E"', 'AAC': 'audio/mp4; codecs="mp4a.40.2"',
                'VP9 (webm)': 'video/webm; codecs="vp9"', 'AV1': 'video/mp4; codecs="av01.0.05M.08"',
                'Opus': 'audio/webm; codecs="opus"', 'MP3': 'audio/mpeg' };
                return Object.entries(t).map(([k, c]) => k + ': ' + (v.canPlayType(c) || 'NO')).join('; '); })()"#,
        )
        .await;
    let text = format!("pages open: {pages}\nformats: {}\n", formats.map_or_else(|e| e, |v| v.to_string()));
    let _ = std::fs::write(data.join("numbers.txt"), text);
    extra
}

/// Resize the window and scroll the page for a few seconds, for filming.
pub async fn film(page: Page, window: Handle, data: &Path, cx: &mut AsyncApp) {
    sleep(cx, 2_000).await;
    let _ = std::fs::write(data.join("film.go"), "");
    for step in 0..60 {
        let grow = if step < 30 { step } else { 60 - step };
        window.resize(820 + grow * 14, 620 + grow * 6);
        let _ = page.devtools("Input.dispatchMouseEvent", json!({ "type": "mouseWheel", "x": 200, "y": 300, "deltaX": 0, "deltaY": if step < 30 { 60 } else { -60 } })).await;
        sleep(cx, 50).await;
    }
    let _ = std::fs::write(data.join("film.done"), "");
}
