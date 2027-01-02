//! The code index button in a chat's header, over an engine that only counts.
//! `--fail` refuses the build, `--light` draws it light, `--narrow` in the
//! narrowest window.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use aurora_host::FakeHost;
use aurora_panels::chips::CodeIndex;
use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::{json, Value};

const FILES: u64 = 1519;

fn engine(fail: bool) -> Arc<FakeHost> {
    let host = Arc::new(FakeHost::new());
    let read = Arc::new(AtomicU64::new(u64::MAX));
    let begun = read.clone();
    host.answer("code_index_probe", json!({ "ready": false, "indexableFiles": FILES }))
        .answer("code_index_cancel_build", Value::Null)
        .answer_with("code_index_start_build", move |_| {
            if fail {
                return Err("The project folder D:\\demo\\orbit is not there.".into());
            }
            begun.store(0, Ordering::SeqCst);
            Ok(json!({}))
        })
        .answer_with("code_index_build_status", move |_| {
            let job = match read.load(Ordering::SeqCst) {
                u64::MAX => Value::Null,
                done => {
                    read.store((done + FILES / 5).min(FILES), Ordering::SeqCst);
                    let phase = if done >= FILES { "complete" } else { "indexing" };
                    json!({ "phase": phase, "completedFiles": done, "totalFiles": FILES })
                }
            };
            Ok(json!({ "index": { "built": false }, "settings": { "autoBuild": true }, "job": job }))
        });
    host
}

struct Chat {
    index: Entity<CodeIndex>,
}

impl Render for Chat {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shown = self.index.read(cx).is_shown();
        let t = theme::get(cx);
        div()
            .size_full()
            .p(t.space.s2)
            .bg(t.color.rail)
            .font_family(t.ui_font.clone())
            .text_color(t.color.text)
            .child(
                div()
                    .size_full()
                    .rounded(t.radius.lg)
                    .border(theme::stroke::HAIRLINE)
                    .border_color(t.color.border)
                    .bg(t.color.conversation)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.space.s2)
                            .p(t.space.s2)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .px(t.space.s2)
                                    .text_role(Role::Strong, cx)
                                    .child("Work cards blink while tools run"),
                            )
                            .when(shown, |header| {
                                header
                                    .relative()
                                    .child(CodeIndex::measure_header(&self.index))
                                    .child(self.index.clone())
                            })
                            .child(ui::icon_button("new", ui::Name::Pencil, "New chat", t.control.md, cx))
                            .child(ui::icon_button("panel", ui::Name::PanelRight, "Open the side panel", t.control.md, cx)),
                    )
                    .child(div().p(t.space.s5).text_color(t.color.text_muted).child("The chat is under the header.")),
            )
    }
}

fn main() {
    let has = |name: &str| std::env::args().any(|word| word == name);
    let (fail, light, narrow) = (has("--fail"), has("--light"), has("--narrow"));
    gpui_kit::application().with_assets(ui::Assets).run(move |cx| {
        gpui_kit::init(cx);
        theme::init(cx, theme::Appearance::Dark);
        // Its motion is what is looked at, also where Windows has it off.
        let look = theme::Settings {
            mode: if light { theme::Mode::Light } else { theme::Mode::Dark },
            reduce_motion: theme::ReduceMotion::Off,
            ..theme::Settings::default()
        };
        theme::apply(cx, &look);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let wide = if narrow { theme::WINDOW_MIN_WIDTH } else { theme::WINDOW_WIDTH };
        let options = WindowOptions {
            focus: false,
            window_bounds: Some(WindowBounds::centered(None, size(wide, theme::WINDOW_MIN_HEIGHT), cx)),
            titlebar: Some(TitlebarOptions { title: Some("Code index example".into()), ..Default::default() }),
            ..Default::default()
        };
        let opened = gpui_kit::open_window(options, cx, move |_, cx| {
            cx.new(|cx| {
                let index = cx.new(|_| CodeIndex::new(engine(fail)));
                index.update(cx, |index, cx| index.set_project(Some("D:\\demo\\orbit".into()), false, cx));
                cx.observe(&index, |_, _, cx| cx.notify()).detach();
                Chat { index }
            })
        });
        cx.spawn(async move |cx| {
            if let Err(error) = opened.await {
                eprintln!("the example's window did not open: {error:#}");
                let _ = cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
}
