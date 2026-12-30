//! The Images and Library pages (`aurora-gallery`). They make, hide and delete
//! pictures; none of that touches a setting shared with today's Aurora.

use std::sync::Arc;

use aurora_gallery::{GalleryEvent, GalleryPage, Mode};
use aurora_host::{FakeHost, Host};
use aurora_models::Models;
use gpui_kit::{AppContext as _, Context, Window};

use crate::{
    guarded_host::Guarded,
    pages::Page,
    session::Engine,
    shell::Shell,
};

impl Shell {
    pub fn show_gallery(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        crate::crash_trace::note("open pictures");
        if self.gallery(mode).is_none() {
            let host: Arc<dyn Host> = match &self.engine {
                Engine::Sample => Arc::new(FakeHost::new()),
                engine => match engine.link() {
                    Some(link) => Guarded::open(link, self.options.log_commands),
                    None => return,
                },
            };
            let models = Models::new(host);
            let page = cx.new(|cx| GalleryPage::new(models, mode, window, cx));
            let events = cx.subscribe_in(&page, window, move |this, _, event, window, cx| {
                this.from_gallery(mode, event, window, cx)
            });
            self.gallery_events.push(events);
            match mode {
                Mode::Images => self.images = Some(page),
                Mode::Library => self.library = Some(page),
            }
        }
        let page = match mode {
            Mode::Images => Page::Images,
            Mode::Library => Page::Library,
        };
        self.show_page(page, cx);
    }

    pub fn gallery(&self, mode: Mode) -> Option<gpui_kit::Entity<GalleryPage>> {
        match mode {
            Mode::Images => self.images.clone(),
            Mode::Library => self.library.clone(),
        }
    }

    fn from_gallery(&mut self, mode: Mode, event: &GalleryEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            GalleryEvent::Visibility(id, hidden) => {
                let other = if mode == Mode::Images { &self.library } else { &self.images };
                if let Some(page) = other {
                    page.update(cx, |page, cx| page.visibility(id, *hidden, cx));
                }
            }
            GalleryEvent::OpenProviders => self.show_providers(window, cx),
            GalleryEvent::OpenChat(chat) => self.open_picture_chat(chat, cx),
            GalleryEvent::PlayVideo(path) => aurora_ui::open_video(path, window, cx),
            GalleryEvent::EditImage(path) => {
                self.show_gallery(Mode::Images, window, cx);
                if let Some(images) = self.images.clone() {
                    let path = path.clone();
                    images.update(cx, |page, cx| page.set_reference(path, cx));
                }
            }
        }
    }
}
