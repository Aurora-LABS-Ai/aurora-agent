//! GalleryViewer: the same fitted picture and close button as a chat preview.
//! The thumbnail menu owns the actions. Arrow keys follow the wall's order.

use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::*;

use crate::data::Picture;
use crate::page::GalleryPage;
use crate::thumbs::{self, Shot};

const LARGE_EDGE: u32 = 2048;

impl GalleryPage {
    pub(crate) fn show(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.open = Some(id);
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn close_preview(&mut self, cx: &mut Context<Self>) {
        self.open = None;
        cx.notify();
    }

    pub fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(open) = self.open.as_deref() else { return };
        let listed = self.listed(cx);
        let Some(at) = listed.iter().position(|p| p.id() == open) else { return };
        if let Some(next) = at.checked_add_signed(by).and_then(|i| listed.get(i)) {
            self.open = Some(next.id());
            cx.notify();
        }
    }

    pub(crate) fn keys(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        if self.open.is_some() {
            match key {
                "escape" => self.close_preview(cx),
                "left" => self.step(-1, cx),
                "right" => self.step(1, cx),
                _ => return,
            }
        } else if key == "enter" {
            match self.cursor.clone() {
                Some(id) if self.placed.iter().any(|(p, _)| *p == id) => self.show(id, window, cx),
                _ => return,
            }
        } else if event.keystroke.modifiers.modified() || !self.move_cursor(key, cx) {
            return;
        }
        cx.stop_propagation();
    }

    /// Release the previous texture even when the viewer has just closed.
    fn large_shot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = self.open.clone();
        if self.large.as_ref().map(|l| &l.0) == wanted.as_ref() {
            return;
        }
        if let Some((_, Shot::Ready(old))) = self.large.take() {
            cx.drop_image(old, Some(window));
        }
        let Some(picture) = wanted
            .as_ref()
            .and_then(|id| self.pictures.iter().find(|p| p.id() == *id))
            .filter(|p| p.video.is_none())
        else {
            return;
        };
        let (id, path) = (picture.id(), std::path::PathBuf::from(&picture.path));
        self.large = Some((id.clone(), Shot::Asked));
        cx.spawn(async move |this, cx| {
            let read = cx.background_executor()
                .spawn(async move { thumbs::decode(&path, LARGE_EDGE) }).await;
            let _ = this.update(cx, |page, cx| {
                // Another may have been opened meanwhile.
                if let Some(large) = page.large.as_mut().filter(|l| l.0 == id) {
                    large.1 = read.map_or_else(Shot::Failed, Shot::Ready);
                    cx.notify();
                }
            });
        }).detach();
    }

    pub(crate) fn copy_picture(&mut self, picture: &Picture, cx: &mut Context<Self>) {
        let format = match picture.media_type.as_str() {
            "image/jpeg" => ImageFormat::Jpeg,
            "image/webp" => ImageFormat::Webp,
            "image/gif" => ImageFormat::Gif,
            _ => ImageFormat::Png,
        };
        let path = picture.path.clone();
        cx.spawn(async move |this, cx| {
            let bytes = cx.background_executor().spawn(async move { std::fs::read(path) }).await;
            let _ = this.update(cx, |page, cx| {
                match bytes {
                    Ok(bytes) => cx.write_to_clipboard(ClipboardItem::new_image(
                        &Image::from_bytes(format, bytes),
                    )),
                    Err(error) => page.failed = Some(format!("The picture could not be copied: {error}")),
                }
                cx.notify();
            });
        }).detach();
    }

    pub(crate) fn viewer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.large_shot(window, cx);
        let open = self.open.as_deref()?;
        let picture = self.listed(cx).into_iter().find(|p| p.id() == open)?;
        let backdrop = ui::picture_backdrop(window, cx)?;
        let t = theme::get(cx);
        let message = |text: String| {
            div().size_full().flex().items_center().justify_center()
                .child(div().rounded(t.radius.md).bg(t.color.popover).text_color(t.color.text)
                    .p(t.space.s3).child(text)).into_any_element()
        };
        let (body, own) = match &self.large {
            Some((_, Shot::Ready(image))) => {
                let pixels = image.size(0);
                let own = size(i32::from(pixels.width) as f32, i32::from(pixels.height) as f32);
                let image = img(ImageSource::Render(image.clone())).size_full()
                    .rounded(t.radius.md).object_fit(ObjectFit::Contain);
                (image.into_any_element(), Some(own))
            }
            Some((_, Shot::Failed(reason))) => (message(format!("Could not open this picture: {reason}")), None),
            _ if picture.video.is_some() => {
                let picture = picture.clone();
                (self.video_card(&picture, cx), None)
            }
            _ => (message("Opening…".into()), None),
        };
        let page = cx.weak_entity();
        let frame = ui::picture_frame(body, own, window, cx, move |_, cx| {
            let _ = page.update(cx, |page, cx| page.close_preview(cx));
        });
        let view = window.viewport_size();
        let bar = theme::TITLEBAR_HEIGHT;
        let stage = div().id("gallery-preview").debug_selector(|| "gallery-preview".into())
            .aria_label("Image preview").relative().overflow_hidden().occlude()
            .w(view.width).h(view.height - bar)
            .flex().items_center().justify_center()
            .on_click(cx.listener(|page, _, _, cx| page.close_preview(cx)))
            .child(backdrop).child(frame);
        Some(deferred(anchored().position(point(px(0.), bar)).child(stage)).into_any_element())
    }

    pub fn show_first(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.show(id.to_string(), window, cx);
    }

    /// Type in the Library's search box.
    pub fn search_for(&mut self, words: &str, window: &mut Window, cx: &mut Context<Self>) {
        let words = words.to_string();
        self.query.update(cx, |query, cx| query.set_value(words, window, cx));
        cx.notify();
    }

    pub fn opened(&self) -> Option<&str> {
        self.open.as_deref()
    }

    pub fn on_tile(&self) -> Option<&str> {
        self.cursor.as_deref()
    }

    pub fn focus_wall(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
    }

    pub fn hide_picture(&mut self, id: &str, cx: &mut Context<Self>) {
        self.set_hidden(id, true, cx);
    }

    pub fn scroll_by(&mut self, pixels: Pixels, cx: &mut Context<Self>) -> bool {
        let offset = self.scroll.offset();
        let end = self.scroll.max_offset().y;
        let next = (offset.y - pixels).max(-end);
        self.scroll.set_offset(point(offset.x, next));
        cx.notify();
        next > -end
    }

    pub fn problems(&self) -> (Option<String>, Vec<String>) {
        (self.error.clone(), self.warnings.clone())
    }
}
