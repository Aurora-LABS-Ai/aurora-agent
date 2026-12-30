//! The pictures sent with a message, as today's tiles: one size each, cropped to
//! fill, in the bubble above the words.

use std::collections::HashMap;
use std::sync::Arc;

use aurora_chat_model::Picture;
use aurora_theme::{self as theme, Role, TextRole as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

/// Decoded once per picture: the bytes are copied and hashed to make one.
#[derive(Default)]
pub(crate) struct Pictures(HashMap<(String, usize), Arc<Image>>);

impl Pictures {
    pub fn clear(&mut self) {
        self.0.clear();
    }

    fn image(&mut self, message: &str, number: usize, picture: &Picture) -> Option<Arc<Image>> {
        let format = format_of(&picture.media_type)?;
        if picture.data.is_empty() {
            return None;
        }
        let image = self
            .0
            .entry((message.to_string(), number))
            .or_insert_with(|| Arc::new(Image::from_bytes(format, picture.data.to_vec())));
        Some(image.clone())
    }

    /// The row of tiles. A picture that is no longer saved, or of a kind that
    /// cannot be drawn, says so in its tile.
    pub fn tiles(&mut self, message: &str, pictures: &[Picture], cx: &App) -> Div {
        let tiles: Vec<AnyElement> = pictures
            .iter()
            .enumerate()
            .map(|(number, picture)| {
                let image = self.image(message, number, picture);
                let t = theme::get(cx);
                let tile = div()
                    .flex_none()
                    .size(theme::THUMB_SIZE)
                    .overflow_hidden()
                    .rounded(t.radius.md)
                    .border(theme::stroke::HAIRLINE)
                    .border_color(t.color.border)
                    .bg(t.color.surface_elevated);
                let missing = |cx: &App| {
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_center()
                        .text_role(Role::Label, cx)
                        .text_color(t.color.text_subtle)
                        // A box of its own width, so the words wrap in the tile.
                        .child(div().w_full().px(t.space.s1).child("Picture not saved"))
                };
                let full = image.clone();
                let tile = match image {
                    Some(image) => tile.child(
                        img(image)
                            .size_full()
                            .rounded(t.radius.md)
                            .object_fit(ObjectFit::Cover)
                            .with_fallback(move || missing_text().into_any_element()),
                    ),
                    None => tile.child(missing(cx)),
                };
                let name = message.to_string();
                div()
                    .id(SharedString::from(format!("tile-{name}-{number}")))
                    .debug_selector(move || format!("picture-{name}-{number}"))
                    .child(tile)
                    // A tile with nothing to show opens nothing.
                    .when_some(full, |this, full| {
                        this.cursor_pointer().on_click(move |_, window, cx| {
                            aurora_ui::show_picture(window, cx, full.clone())
                        })
                    })
                    .into_any_element()
            })
            .collect();
        let space = theme::get(cx).space;
        div().flex().flex_wrap().gap(space.s1h).children(tiles)
    }
}

/// What a tile shows when its bytes cannot be decoded.
fn missing_text() -> Div {
    div().w_full().text_center().child("Picture unreadable")
}

fn format_of(media_type: &str) -> Option<ImageFormat> {
    match media_type {
        "image/png" => Some(ImageFormat::Png),
        "image/jpeg" | "image/jpg" => Some(ImageFormat::Jpeg),
        "image/gif" => Some(ImageFormat::Gif),
        "image/webp" => Some(ImageFormat::Webp),
        "image/bmp" => Some(ImageFormat::Bmp),
        _ => None,
    }
}
