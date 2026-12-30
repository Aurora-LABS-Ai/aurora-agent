//! A video opened large (`GalleryVideoModal.tsx`, `VideoResultView.tsx`). This
//! window draws no video itself: a finished one opens in the person's video
//! player. One still on its way can be asked about.

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::*;
use serde_json::{json, Value};

use crate::data::Picture;
use crate::page::{GalleryEvent, GalleryPage};

/// What has happened to a video, in today's words.
pub(crate) fn status(picture: &Picture) -> String {
    if !picture.path.is_empty() {
        return "Ready".into();
    }
    let status = picture.video.as_ref().and_then(|v| v["status"].as_str()).unwrap_or_default();
    match status {
        "submitting" => "Submission pending",
        "queued" => "Queued",
        "running" => "Generating",
        "succeeded" => "Ready to download",
        "failed" => "Generation failed",
        "cancelled" => "Cancelled",
        "unknown" => "Submission unconfirmed",
        other => other,
    }
    .to_string()
}

/// "0:06 · 768P", as far as the video says.
fn length(picture: &Picture) -> String {
    let video = picture.video.as_ref();
    let mut facts = Vec::new();
    if let Some(seconds) = video.and_then(|v| v["duration"].as_u64()) {
        facts.push(format!("{}:{:02}", seconds / 60, seconds % 60));
    }
    if let Some(size) = video.and_then(|v| v["resolution"].as_str()).filter(|s| !s.is_empty()) {
        facts.push(size.to_string());
    }
    facts.join(" · ")
}

/// A video on the wall. No frame of it is decoded here, so it says what it is
/// with a mark: play when it is ready, turning while it is on its way. Its
/// length is in the top corner, its words along the foot.
pub(crate) fn tile(picture: &Picture, cx: &App) -> AnyElement {
    let t = theme::get(cx);
    let (space, color, radius) = (t.space, t.color, t.radius);
    let ready = !picture.path.is_empty();
    let waiting = picture.waiting();
    let mark = div()
        .flex()
        .items_center()
        .justify_center()
        .size(t.control.xl.height)
        .rounded(radius.pill)
        .bg(color.popover)
        .border(theme::stroke::HAIRLINE)
        .border_color(color.border_strong)
        .text_color(color.text)
        .child(if waiting {
            Spinner::new().color(color.accent).into_any_element()
        } else {
            let name = if ready { ui::Name::Play } else { ui::Name::Alert };
            ui::icon(name).size(theme::icon::XL).into_any_element()
        });
    let length = length(picture);
    div()
        .relative()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .child(mark)
        .children((!ready).then(|| {
            let tone = if waiting { ui::Tone::Neutral } else { ui::Tone::Danger };
            div()
                .absolute()
                .top(space.s1h)
                .left(space.s1h)
                .child(ui::badge(status(picture), tone, cx))
        }))
        .children((!length.is_empty()).then(|| {
            div()
                .absolute()
                .top(space.s1h)
                .right(space.s1h)
                .child(ui::badge(length, ui::Tone::Neutral, cx))
        }))
        .child(
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .w_full()
                .px(space.s2)
                .py(space.s1h)
                .truncate()
                .text_role(Role::Quiet, cx)
                .text_color(color.text_muted)
                .child(picture.title().to_string()),
        )
        .into_any_element()
}

impl GalleryPage {
    /// Ask the video's service how it stands. Only a person's press gets here:
    /// it uses their key.
    pub(crate) fn check_video(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(picture) = self.pictures.iter().find(|p| p.id() == id) else {
            return;
        };
        let video = picture.video.clone().unwrap_or(Value::Null);
        let thread = picture.thread_id.clone();
        let (models, host) = (self.models.clone(), self.models.host());
        self.failed = None;
        self.checking = Some(id.to_string());
        cx.notify();
        cx.spawn(async move |this, cx| {
            // The Library has not read the providers; a key may also be new.
            let done = async {
                models.load().await?;
                let provider = video["providerId"]
                    .as_str()
                    .and_then(|id| models.read(|s| s.images.iter().find(|p| p.id == id).cloned()))
                    .filter(|p| p.is_ready())
                    .ok_or("add this provider's key under Providers.")?;
                let args = json!({ "threadId": thread, "jobId": video["jobId"], "provider": provider });
                host.call("chat_video_refresh", args).await
            }
            .await;
            let _ = this.update(cx, |page, cx| {
                page.checking = None;
                match done {
                    Ok(_) => page.read(cx),
                    Err(error) => page.failed = Some(format!("The video could not be checked: {error}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// What the large view shows for a video.
    pub(crate) fn video_card(&self, picture: &Picture, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::get(cx);
        let (space, color, radius) = (t.space, t.color, t.radius);
        let video = picture.video.as_ref();
        let error = video.and_then(|v| v["error"].as_str()).map(str::to_string);
        let asks = picture.waiting() && video.is_some_and(|v| v["taskId"].as_str().is_some());
        let id = picture.id();
        let checking = self.checking.as_deref() == Some(id.as_str());
        let path = picture.path.clone();

        let mut actions = div().flex().flex_wrap().justify_center().gap(space.s2);
        if picture.playable() {
            let play = path.clone();
            actions = actions.child(
                div().debug_selector(|| "video-play".into()).child(
                    ui::button("video-play", "Play in video player", ui::ButtonKind::Primary, cx)
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.stop_propagation();
                            cx.emit(GalleryEvent::PlayVideo(play.clone().into()));
                        })),
                ),
            );
        }
        if !path.is_empty() {
            actions = actions.child(
                ui::button("video-folder", "Show in folder", ui::ButtonKind::Secondary, cx)
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.stop_propagation();
                        cx.reveal_path(std::path::Path::new(&path));
                    })),
            );
        }
        if asks {
            let check = id.clone();
            actions = actions.child(
                div().debug_selector(|| "video-check".into()).child(
                    ui::button(
                        "video-check",
                        if checking { "Checking…" } else { "Check status" },
                        ui::ButtonKind::Secondary,
                        cx,
                    )
                    .on_click(cx.listener(move |page, _, _, cx| {
                        cx.stop_propagation();
                        if page.checking.is_none() {
                            page.check_video(&check, cx);
                        }
                    })),
                ),
            );
        }
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p(space.s4)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(space.s3)
                    .max_w(theme::IMAGE_BOX_WIDTH)
                    .rounded(radius.lg)
                    .bg(color.popover)
                    .text_color(color.text)
                    .p(space.s4)
                    .text_center()
                    .child(div().text_role(Role::Strong, cx).child(status(picture)))
                    .child(
                        div()
                            .max_w_full()
                            .line_clamp(3)
                            .text_role(Role::Help, cx)
                            .text_color(color.text_muted)
                            .child(picture.title().to_string()),
                    )
                    .children(error.map(|error| ui::inline_error(error, cx)))
                    .children(self.failed.clone().map(|failed| ui::inline_error(failed, cx)))
                    .child(actions),
            )
            .into_any_element()
    }
}
