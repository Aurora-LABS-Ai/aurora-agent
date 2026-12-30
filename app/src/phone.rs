//! What the window does for the side panel's Phone tab (`panels/READY.md`).

use std::path::PathBuf;

use aurora_panels::phone::Hooks;
use aurora_settings::PageId;
use base64::Engine as _;
use gpui_kit::{Context, Window};

use crate::{app_log, pages::Page, shell::Shell};

/// The device pictures: beside the program, else where they are in the source.
fn skins() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|folder| folder.join("devices")))
        .filter(|folder| folder.is_dir())
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../assets/devices"))
}

pub fn hooks(shell: &gpui_kit::WeakEntity<Shell>) -> Hooks {
    let (pictures, settings) = (shell.clone(), shell.clone());
    Hooks {
        watch: Some(Box::new(|serial, width, height, frames| {
            aurora_engine_link::phone_watch(serial.to_string(), width, height, move |frame| {
                // Refused only when the tab has gone, which ends the stream.
                frames.force_send(frame).is_ok()
            })
            .map(|watch| Box::new(watch) as Box<dyn std::any::Any>)
        })),
        skins: Some(skins()),
        screenshot: Box::new(move |_, png, _, cx| {
            let done = pictures.update(cx, |shell, cx| shell.attach_screenshot(&png, cx));
            if let Err(error) = done {
                app_log::warn(&format!("the screenshot was not attached: {error}"));
            }
        }),
        open_settings: Box::new(move |window, cx| {
            let done = settings.update(cx, |shell, cx| shell.show_phone_settings(window, cx));
            if let Err(error) = done {
                app_log::warn(&format!("Phone control was not opened: {error}"));
            }
        }),
    }
}

impl Shell {
    /// The phone's screen as a picture card on the message being written.
    fn attach_screenshot(&mut self, png: &str, cx: &mut Context<Self>) {
        match base64::engine::general_purpose::STANDARD.decode(png) {
            Ok(bytes) => {
                self.show_page(Page::Home, cx);
                self.composer
                    .update(cx, |composer, cx| composer.stage_picture(bytes, cx));
            }
            Err(error) => self.fail(format!("The screenshot could not be read. {error}"), cx),
        }
    }

    fn show_phone_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_settings(window, cx);
        if let Some(page) = &self.settings {
            page.update(cx, |page, cx| {
                page.open(PageId::Agent, window, cx);
                page.show_tab("general", cx);
            });
        }
    }
}
