//! Pictures waiting to be sent: pasted or dropped, shown as cards above the
//! words, taken off with ×. A model that cannot read pictures is said so.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::component::input::Paste;
use gpui_kit::{
    div, img, AppContext as _, ClipboardEntry, Context, ExternalPaths, Image, ImageFormat,
    InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Task, Window,
};

use crate::Composer;

pub(crate) const NO_VISION: &str =
    "This model can't see images. Switch to a vision model to attach images.";
const CHAT_ONLY_IMAGES: &str =
    "Aurora Chat accepts images here. Use Aurora Build for files and folders.";

/// How long a warning under the box stays, as today's attachment error.
const WARNING_STAYS: std::time::Duration = std::time::Duration::from_secs(8); // theme-exempt: reading time, not motion

#[derive(Default)]
pub struct Tray {
    /// Off until the window says it sends pictures.
    on: bool,
    pub(crate) staged: Vec<Arc<Image>>,
    warning: Option<String>,
    fade: Option<Task<()>>,
    reading: Option<Task<()>>,
}

impl Tray {
    /// The window takes pictures.
    pub(crate) fn enabled(&self) -> bool {
        self.on
    }

    pub fn warning(&self) -> Option<String> {
        self.warning.clone()
    }

    pub(crate) fn quiet(&mut self) {
        self.warning = None;
        self.fade = None;
    }
}

/// A picture file by its name, in a form the engine reads.
fn format_of(path: &Path) -> Option<ImageFormat> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some(ImageFormat::Png),
        "jpg" | "jpeg" => Some(ImageFormat::Jpeg),
        "gif" => Some(ImageFormat::Gif),
        "webp" => Some(ImageFormat::Webp),
        "bmp" => Some(ImageFormat::Bmp),
        _ => None,
    }
}

impl Composer {
    /// Take pictures. The window must then send [`Composer::attached`]'s
    /// pictures with each message.
    pub fn accept_pictures(&mut self, cx: &mut Context<Self>) {
        self.tray.on = true;
        cx.notify();
    }

    /// A PNG card without a paste, for pictures of the window.
    #[doc(hidden)]
    pub fn stage_picture(&mut self, png: Vec<u8>, cx: &mut Context<Self>) {
        self.stage(Image::from_bytes(ImageFormat::Png, png), cx);
    }

    /// Whether the chosen model reads pictures. With no model button there is
    /// nothing to say no.
    pub(crate) fn sees_pictures(&self, cx: &gpui_kit::App) -> bool {
        self.model.as_ref().is_none_or(|m| m.read(cx).sees_pictures())
    }

    /// Say something under the box for a little while.
    pub(crate) fn warn(&mut self, words: &str, cx: &mut Context<Self>) {
        self.tray.warning = Some(words.to_string());
        let wait = cx.background_executor().timer(WARNING_STAYS);
        self.tray.fade = Some(cx.spawn(async move |this, cx| {
            wait.await;
            // Fails only once the window is gone.
            let _ = this.update(cx, |this, cx| {
                this.tray.warning = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn stage(&mut self, image: Image, cx: &mut Context<Self>) {
        self.tray.staged.push(Arc::new(image));
        cx.notify();
    }

    fn remove_picture(&mut self, at: usize, cx: &mut Context<Self>) {
        if at < self.tray.staged.len() {
            self.tray.staged.remove(at);
            cx.notify();
        }
    }

    /// Paste: a picture, or picture files, become cards. Anything else is left
    /// to the text field.
    pub(crate) fn paste_pictures(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        if !self.tray.on {
            return;
        }
        let Some(clipboard) = cx.read_from_clipboard() else { return };
        let mut images = Vec::new();
        let mut files = Vec::new();
        for entry in clipboard.entries() {
            match entry {
                ClipboardEntry::Image(image) => images.push(image.clone()),
                ClipboardEntry::ExternalPaths(paths) => {
                    files.extend(paths.paths().iter().filter(|p| format_of(p).is_some()).cloned());
                }
                ClipboardEntry::String(_) => {}
            }
        }
        if images.is_empty() && files.is_empty() {
            return;
        }
        cx.stop_propagation();
        if !self.sees_pictures(cx) {
            self.warn(NO_VISION, cx);
            return;
        }
        for image in images {
            self.stage(image, cx);
        }
        self.read_pictures(files, cx);
    }

    /// Files dropped on the box: pictures become cards, other files and
    /// folders the same pills `@` makes.
    pub(crate) fn drop_paths(&mut self, dropped: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
        self.take_paths(dropped.paths(), window, cx);
    }

    /// A Files row dragged here from inside the window.
    pub(crate) fn drop_rows(&mut self, dropped: &ui::DragPaths, window: &mut Window, cx: &mut Context<Self>) {
        self.drop_dragged(dropped, window, cx);
    }

    /// What a drop of Files rows does, for the window to call itself too.
    pub fn drop_dragged(&mut self, dropped: &ui::DragPaths, window: &mut Window, cx: &mut Context<Self>) {
        self.take_paths(&dropped.paths, window, cx);
    }

    pub(crate) fn take_paths(&mut self, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        let chat = self.chat_surface;
        let mut pictures = Vec::new();
        for path in paths {
            if self.tray.on && format_of(path).is_some() && !path.is_dir() {
                pictures.push(path.clone());
            } else if chat {
                self.warn(CHAT_ONLY_IMAGES, cx);
            } else {
                self.path_pill(path, window, cx);
            }
        }
        if !pictures.is_empty() {
            if self.sees_pictures(cx) {
                self.read_pictures(pictures, cx);
            } else {
                self.warn(NO_VISION, cx);
            }
        }
        self.focus(window, cx);
    }

    /// Inside the project a path is written from its root; outside, whole.
    fn path_pill(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let root = self.picker.root().map(PathBuf::from);
        let inside = root.as_deref().and_then(|root| path.strip_prefix(root).ok());
        let written = inside.unwrap_or(path).to_string_lossy().into_owned();
        let name = path.file_name().map_or_else(|| written.clone(), |n| n.to_string_lossy().into_owned());
        let kind = if path.is_dir() { "dir" } else { "file" };
        let added = self
            .insert_pill(&format!("{kind}:{written}"), &format!("@{written}"), &name, window, cx)
            .is_ok();
        if added {
            self.type_in(" ", window, cx);
        } else {
            self.warn(&format!("{name} cannot be added as a path."), cx);
        }
    }

    /// Read picture files off the drawing thread, in order.
    fn read_pictures(&mut self, files: Vec<PathBuf>, cx: &mut Context<Self>) {
        if files.is_empty() {
            return;
        }
        self.tray.reading = Some(cx.spawn(async move |this, cx| {
            let read = cx
                .background_spawn(async move {
                    files
                        .into_iter()
                        .map(|path| (std::fs::read(&path), path))
                        .collect::<Vec<_>>()
                })
                .await;
            // Fails only once the window is gone.
            let _ = this.update(cx, |this, cx| {
                for (bytes, path) in read {
                    match (bytes, format_of(&path)) {
                        (Ok(bytes), Some(format)) => this.stage(Image::from_bytes(format, bytes), cx),
                        _ => {
                            let name = path.file_name().unwrap_or_default().to_string_lossy();
                            this.warn(&format!("Couldn't attach {name}."), cx);
                        }
                    }
                }
            });
        }));
    }

    /// The cards, above the words.
    pub(crate) fn picture_cards(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if self.tray.staged.is_empty() {
            return None;
        }
        let t = theme::get(cx);
        let (color, space, radius, size) = (t.color, t.space, t.radius, t.control.xs);
        // Theme request: a tile size of its own (today's card is 56 px).
        let side = space.s6 + space.s6 + space.s2;
        let mut row = div().flex().flex_wrap().gap(space.s2).px(space.s3).pt(space.s3);
        for (at, image) in self.tray.staged.iter().enumerate() {
            let remove = ui::icon_button(("picture-remove", at), ui::Name::Close, "Remove image", size, cx)
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.remove_picture(at, cx);
                }));
            row = row.child(
                div()
                    .debug_selector(move || format!("picture-{at}"))
                    .relative()
                    .flex_none()
                    .size(side)
                    .rounded(radius.md)
                    .overflow_hidden()
                    .border(theme::stroke::HAIRLINE)
                    .border_color(color.outline_strong)
                    .bg(color.popover)
                    .child(
                        div()
                            .id(("picture-draw", at))
                            .size_full()
                            .cursor_pointer()
                            .tooltip(ui::tooltip("Click to annotate"))
                            .on_click(cx.listener(move |this, _, window, cx| this.annotate(at, window, cx)))
                            .child(img(image.clone()).size_full().object_fit(ObjectFit::Cover)),
                    )
                    .child(
                        div()
                            .debug_selector(move || format!("picture-remove-{at}"))
                            .absolute()
                            .top_0()
                            .right_0()
                            .rounded(radius.sm)
                            .bg(color.popover)
                            .child(remove),
                    ),
            );
        }
        Some(row)
    }
}
