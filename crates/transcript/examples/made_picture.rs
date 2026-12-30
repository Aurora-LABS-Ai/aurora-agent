//! `generate_image` steps for a picture: made, and failed. The made-up picture
//! file is the first argument.
//!
//! `cargo run --example made_picture -- picture.png`

use std::sync::Arc;

use aurora_chat_model::{Item, ToolCall, ToolStatus, Transcript};
use aurora_theme as theme;
use aurora_transcript::TranscriptView;
use gpui_kit::*;

fn call(id: &str, args: &str, result: Option<String>, error: Option<&str>) -> Item {
    Item::Tool {
        id: id.into(),
        name: "Make picture".into(),
        summary: "A red kite over a field".into(),
        status: if error.is_some() { ToolStatus::Failed } else { ToolStatus::Done },
        call: Arc::new(ToolCall {
            tool: "generate_image".into(),
            args: args.into(),
            args_complete: true,
            result: result.map(Into::into),
            error: error.map(Into::into),
            ..ToolCall::default()
        }),
    }
}

fn main() {
    let picture = std::env::args()
        .skip(1)
        .find(|a| !a.starts_with("--"))
        .unwrap_or_default();
    gpui_kit::application().with_assets(aurora_ui::Assets).run(move |cx| {
        gpui_kit::init(cx);
        let light = std::env::args().any(|a| a == "--light");
        theme::init(cx, if light { theme::Appearance::Light } else { theme::Appearance::Dark });
        // `--his`: Arial with outlines on, the look Alvan uses.
        if std::env::args().any(|a| a == "--his") {
            let mut settings = theme::get(cx).settings.clone();
            settings.ui_font = "Arial".into(); // theme-exempt: his own look, for pictures
            settings.outlines = true;
            theme::apply(cx, &settings);
        }
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(
                None,
                size(
                    if std::env::args().any(|a| a == "--narrow") {
                        theme::WINDOW_WIDTH * theme::DOCK_MIN_SHARE
                    } else {
                        if std::env::args().any(|a| a == "--wide") {
                            theme::WINDOW_WIDTH * 1.25
                        } else {
                            theme::WINDOW_MIN_WIDTH
                        }
                    },
                    theme::WINDOW_MIN_HEIGHT,
                ),
                cx,
            )),
            focus: std::env::var_os("AURORA_SHOT").is_none(),
            ..Default::default()
        };
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            let view = cx.new(|cx| TranscriptView::new(window, cx));
            let args = r#"{"prompt":"A made-up red kite over a green field, soft morning light","model":"made-up-image","size":"1536x1024","quality":"high"}"#;
            let made = format!(
                r#"<aurora_image media_type="image/png" width="1536" height="1024" src="{picture}" artifact="art-1" name="kite">x</aurora_image> Made with made-up-image via Made-up provider in 7s."#
            );
            view.update(cx, |view, cx| {
                view.offer_canvas(true, cx);
                view.show(
                    Transcript {
                        chat_id: "made".into(),
                        title: "Made".into(),
                        items: {
                            // `--long`: a question above and a reply below, to
                            // scroll the picture under the pinned question.
                            let long = std::env::args().any(|a| a == "--long");
                            let mut items = vec![
                                call("a", args, Some(made), None),
                                call("b", args, None, Some("The provider refused the request.")),
                            ];
                            if long {
                                items.insert(0, Item::User {
                                    id: "u".into(),
                                    text: "Draw a kite, then tell me about it.".into(),
                                    started_at: Some(1),
                                    ended_at: None,
                                    pictures: Vec::new(),
                                });
                                items.push(Item::Assistant {
                                    id: "r".into(),
                                    markdown: "A line about the kite and the field it flies over.\n\n".repeat(30),
                                });
                            }
                            items
                        },
                    },
                    cx,
                );
            });
            view
        });
        cx.spawn(async move |_| {
            if let Err(error) = opened.await {
                eprintln!("the window did not open: {error:#}");
            }
        })
        .detach();
    });
}
