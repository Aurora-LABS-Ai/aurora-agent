//! The video models a service serves off the same key (`VideoModels.tsx`). The
//! list is the engine's own, the one `generate_video` accepts.

use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::*;
use serde_json::{json, Value};

use super::ImagePage;
use crate::parts;

/// The video vendor behind an image API format.
fn vendor(format: &str) -> Option<&'static str> {
    match format {
        "minimax-native" => Some("MiniMax"),
        "qwen-dashscope" => Some("Qwen"),
        _ => None,
    }
}

#[derive(Default)]
pub(super) enum Catalog {
    #[default]
    Unread,
    Reading,
    Read(Result<Value, String>),
}

/// "4-8s" for a run of whole seconds, "6 / 10s" otherwise.
fn durations(values: &[u64]) -> String {
    let run = values.len() > 2 && values.windows(2).all(|w| w[1] == w[0] + 1);
    match (run, values.first(), values.last()) {
        (true, Some(first), Some(last)) => format!("{first}-{last}s"),
        _ => {
            let all: Vec<String> = values.iter().map(u64::to_string).collect();
            format!("{}s", all.join(" / "))
        }
    }
}

impl ImagePage {
    fn read_videos(&mut self, cx: &mut Context<Self>) {
        let host = self.models.host();
        self.videos = Catalog::Reading;
        cx.spawn(async move |this, cx| {
            let answer = host.call("video_model_catalog", json!({})).await;
            let _ = this.update(cx, |page, cx| {
                page.videos = Catalog::Read(answer);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn video_list(&mut self, format: &str, cx: &mut Context<Self>) -> Option<Div> {
        let vendor = vendor(format)?;
        if matches!(self.videos, Catalog::Unread) {
            self.read_videos(cx);
        }
        let t = theme::get(cx);
        let (space, color) = (t.space, t.color);
        let mut out = div().flex().flex_col().items_start().gap(space.s2);
        let catalog = match &self.videos {
            Catalog::Read(Ok(catalog)) => catalog,
            Catalog::Read(Err(reason)) => {
                return Some(
                    out.child(ui::inline_error(
                        format!("Could not load video models: {reason}"),
                        cx,
                    ))
                    .child(
                        ui::button("video-retry", "Retry", ui::ButtonKind::Secondary, cx)
                            .on_click(cx.listener(|page, _, _, cx| page.read_videos(cx))),
                    ),
                );
            }
            _ => return Some(out.child(parts::muted("Loading video models…", cx))),
        };
        let rows: Vec<&Value> = catalog["models"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|m| m["vendor"] == vendor)
            .collect();
        out = out.child(div().child(format!("Video models {}", rows.len())));
        if rows.is_empty() {
            return Some(out.child(parts::muted("This provider serves no video models.", cx)));
        }
        out = out.child(parts::muted(
            "Built-in models. Shared provider key. Quota not checked.",
            cx,
        ));
        for model in rows {
            let text = |key: &str| model[key].as_str().unwrap_or_default().to_string();
            let seconds: Vec<u64> = model["duration"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_u64)
                .collect();
            let sizes: Vec<&str> = model["resolutions"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            let mut name = text("label");
            if model["model"] == catalog["defaultModel"] {
                name.push_str(" · Default");
            }
            out = out.child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .py(space.s1)
                    .border_t(theme::stroke::HAIRLINE)
                    .border_color(color.border)
                    .child(div().child(name))
                    .child(parts::muted(
                        format!("{} · {}", text("model"), text("api")),
                        cx,
                    ))
                    .child(parts::muted(
                        format!(
                            "{} · {} · {}",
                            text("input"),
                            durations(&seconds),
                            sizes.join(" / ")
                        ),
                        cx,
                    ))
                    .child(parts::muted(
                        format!("{} · {}", text("access"), text("note")),
                        cx,
                    )),
            );
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::durations;

    #[test]
    fn a_run_of_seconds_is_a_range() {
        assert_eq!(durations(&[4, 5, 6, 7]), "4-7s");
        assert_eq!(durations(&[6, 10]), "6 / 10s");
    }
}
