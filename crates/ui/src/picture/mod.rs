//! One picture, whole and in the middle, over the softened window
//! (`AgentImageModal.tsx`, "preview"). Escape, a click beside it or the × close
//! it. The Kit's dialog carries it (keys, focus, one over the other); nothing
//! of the dialog itself is seen.

mod behind;

use std::cell::Cell;
use std::io::Cursor;
use std::rc::Rc;
use std::sync::Arc;

use aurora_theme as theme;
use gpui_kit::component::WindowExt as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::{icon, Name};

pub fn show_picture(window: &mut Window, cx: &mut App, picture: Arc<Image>) {
    capture(window, cx, move |window, cx, still| present(window, cx, picture.clone(), still));
}

/// A gallery keeps one backdrop across arrow-key navigation. While the capture
/// is pending paint only the underlying page, never the viewer into itself.
pub fn picture_backdrop(window: &mut Window, cx: &mut App) -> Option<Div> {
    let overlay = theme::get(cx).color.overlay;
    let base = div().absolute().inset_0();
    if behind::handle(window).is_none() { return Some(base.bg(overlay)); }
    let state = window.use_keyed_state("gallery-backdrop", cx, |window, cx| {
        let weak = cx.weak_entity();
        capture(window, cx, move |_, cx, image| {
            let _ = weak.update(cx, |state, cx| { *state = Some(image); cx.notify(); });
        });
        cx.on_release(|state: &mut Option<Option<Arc<RenderImage>>>, cx| {
            if let Some(Some(image)) = state.take() { cx.drop_image(image, None); }
        }).detach();
        None
    });
    Some(match state.read(cx).as_ref()? {
        Some(image) => base.child(img(image.clone()).absolute().left_0().top(-theme::TITLEBAR_HEIGHT)
            .w(window.viewport_size().width).h(window.viewport_size().height).object_fit(ObjectFit::Fill))
            .child(div().absolute().inset_0().bg(overlay.opacity(theme::opacity::DIM))),
        None => base.bg(overlay),
    })
}

fn capture(window: &mut Window, cx: &mut App, ready: impl Fn(&mut Window, &mut App, Option<Arc<RenderImage>>) + 'static) {
    let Some(handle) = behind::handle(window) else {
        ready(window, cx, None);
        return;
    };
    let picture = Rc::new(ready);
    // Whichever comes first: the still, or the time it may take. A click must
    // open the picture either way.
    let open = Rc::new(Cell::new(false));
    let still = cx.background_executor().spawn(async move { behind::still(handle) });
    let (first, late) = (open.clone(), picture.clone());
    window
        .spawn(cx, async move |cx| {
            let still = match still.await {
                Ok(still) => Some(still),
                Err(error) => {
                    eprintln!("the window behind the picture was not softened: {error}");
                    None
                }
            };
            // Fails only once the window is gone.
            let _ = cx.update(|window, cx| {
                if !first.replace(true) {
                    picture(window, cx, still);
                }
            });
        })
        .detach();
    let wait = cx.background_executor().timer(theme::motion::SLOW);
    window
        .spawn(cx, async move |cx| {
            wait.await;
            let _ = cx.update(|window, cx| {
                if !open.replace(true) {
                    late(window, cx, None);
                }
            });
        })
        .detach();
}

/// The picture's own size, or `None` for one that cannot be read.
fn own_size(picture: &Image) -> Option<Size<f32>> {
    let (width, height) = image::ImageReader::new(Cursor::new(picture.bytes()))
        .with_guessed_format()
        .ok()?
        .into_dimensions()
        .ok()?;
    (width > 0 && height > 0).then(|| size(width as f32, height as f32))
}

/// As large as fits, never larger than it is.
fn fit(own: Size<f32>, room: Size<Pixels>) -> Size<Pixels> {
    let share = (f32::from(room.width) / own.width)
        .min(f32::from(room.height) / own.height)
        .min(1.0);
    size(px(own.width * share), px(own.height * share))
}

fn present(window: &mut Window, cx: &mut App, picture: Arc<Image>, still: Option<Arc<RenderImage>>) {
    let own = own_size(&picture);
    window.open_dialog(cx, move |dialog, window, cx| {
        let layer = layer(&picture, own, still.clone(), window, cx);
        dialog
            .overlay(false)
            .close_button(false)
            .bg(transparent_black())
            .border_0()
            .shadow(Vec::new())
            // Drawn over the window, not inside the dialog.
            .child(deferred(anchored().position(point(px(0.), px(0.))).child(layer)).with_priority(1))
    });
}

/// Shared preview sizing and close control for chat images and decoded gallery images.
pub fn picture_frame(
    content: impl IntoElement,
    own: Option<Size<f32>>,
    window: &Window,
    cx: &App,
    dismiss: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let t = theme::get(cx);
    let (color, space, control) = (t.color, t.space, t.control);
    let view = window.viewport_size();
    // The title bar stays: the window can still be moved, minimised, closed.
    let bar = theme::TITLEBAR_HEIGHT;
    let area = size(view.width, view.height - bar);
    let room = size(
        (area.width * 0.88).min(area.width - space.s6 * 2.).max(theme::stroke::HAIRLINE),
        (area.height * 0.78).min(area.height - space.s6 * 2.).max(theme::stroke::HAIRLINE),
    );
    // `own` counts the screen's dots.
    let scale = window.scale_factor();
    let shown = own.map_or(room, |own| fit(size(own.width / scale, own.height / scale), room));

    let close = div()
        .id("picture-close")
        .debug_selector(|| "picture-close".into())
        .absolute()
        .top(-control.sm.height / 2.0)
        .right(-control.sm.height / 2.0)
        .size(control.sm.height)
        .flex()
        .items_center()
        .justify_center()
        .rounded(t.radius.pill)
        .border(theme::stroke::HAIRLINE)
        .border_color(color.border_strong)
        .bg(color.surface_elevated)
        .text_color(color.text)
        .cursor_pointer()
        .hover(move |this| this.border_color(color.text_subtle))
        .child(icon(Name::Close).size(theme::icon::MD))
        .aria_label("Close image preview")
        .tooltip(crate::tooltip("Close"))
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            dismiss(window, cx);
        });

    div()
        .id("picture-full")
        .debug_selector(|| "picture-full".into())
        .relative()
        .w(shown.width)
        .h(shown.height)
        // A press on the picture is not a press beside it.
        .occlude()
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(content)
        .child(close)
}

fn layer(
    picture: &Arc<Image>,
    own: Option<Size<f32>>,
    still: Option<Arc<RenderImage>>,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let t = theme::get(cx);
    let color = t.color;
    let view = window.viewport_size();
    let bar = theme::TITLEBAR_HEIGHT;
    let area = size(view.width, view.height - bar);
    let image = img(picture.clone()).size_full().rounded(t.radius.md)
        .object_fit(ObjectFit::Contain)
        .with_fallback(|| div().child("This picture cannot be shown.").into_any_element());
    let whole = picture_frame(image, own, window, cx, |window, cx| window.close_dialog(cx));

    let shade = |over: Hsla| div().absolute().inset_0().bg(over);
    let layer = div()
        .id("picture-layer")
        .debug_selector(|| "picture-layer".into())
        .w(view.width)
        .h(view.height)
        .child(
            div()
                .id("picture-beside")
                .absolute()
                .top(bar)
                .left_0()
                .w(area.width)
                .h(area.height)
                .overflow_hidden()
                .occlude()
                .on_click(|_, window, cx| window.close_dialog(cx))
                .map(|this| match still {
                    // Soft already: a lighter shade over it, or it is not seen.
                    Some(still) => this
                        .child(
                            // The still is of the whole window, the bar included.
                            img(still)
                                .absolute()
                                .top(-bar)
                                .left_0()
                                .w(view.width)
                                .h(view.height)
                                .object_fit(ObjectFit::Fill),
                        )
                        .child(shade(color.overlay.opacity(theme::opacity::DIM))),
                    None => this.child(shade(color.overlay)),
                })
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(whole),
                ),
        );
    if t.reduce_motion {
        return layer.into_any_element();
    }
    layer
        .with_animation(
            "picture-in",
            Animation::new(theme::motion::BASE).with_easing(|t| theme::motion::ENTER.at(t)),
            |layer, t| layer.opacity(t),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::fit;
    use gpui_kit::{px, size};

    #[test]
    fn a_picture_is_whole_and_never_larger_than_it_is() {
        let room = size(px(1000.), px(600.)); // theme-exempt: made-up sizes
        assert_eq!(fit(size(2000., 2000.), room), size(px(600.), px(600.))); // theme-exempt: made-up sizes
        assert_eq!(fit(size(4000., 1000.), room), size(px(1000.), px(250.))); // theme-exempt: made-up sizes
        assert_eq!(fit(size(120., 80.), room), size(px(120.), px(80.))); // theme-exempt: made-up sizes
    }
}
