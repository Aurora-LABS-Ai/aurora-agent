//! What a page asks the person for: files, and leave to save a download.
use super::Surface;
use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::WindowExt as _;
use gpui_kit::*;

impl Surface {
    pub(super) fn choose_files(&mut self, id: u64, many: bool, folder: bool, cx: &mut Context<Self>) {
        let chosen = (self.chooser)(many, folder, cx);
        let page = self.page.clone();
        cx.spawn(async move |_, _| page.answer_files(id, chosen.await)).detach();
    }

    /// Nothing is written until the person says yes.
    pub(super) fn ask_download(&mut self, id: u64, name: String, url: String, window: &mut Window, cx: &mut Context<Self>) {
        // The name is the server's: only its last part is used.
        let name = name.rsplit(['/', '\\']).next().filter(|n| !n.is_empty() && *n != "..").unwrap_or("download").to_owned();
        let to = self.downloads.join(&name);
        let page = self.page.clone();
        window.open_dialog(cx, move |dialog, _, cx| {
            let t = theme::get(cx);
            let (yes, no, path) = (page.clone(), page.clone(), to.clone());
            dialog
                .title(format!("Download {name}?"))
                .close_button(false)
                .keyboard(false)
                .overlay_closable(false)
                .centered()
                .child(div().text_role(Role::Help, cx).text_color(t.color.text_muted).child(format!("From {url}\nSaved to {}", to.display())))
                .footer(
                    DialogFooter::new()
                        .child(ui::button("download-no", "Cancel", ui::ButtonKind::Secondary, cx).on_click(move |_, window, cx| {
                            window.close_dialog(cx);
                            no.answer_download(id, None);
                        }))
                        .child(ui::button("download-yes", "Download", ui::ButtonKind::Primary, cx).on_click(move |_, window, cx| {
                            window.close_dialog(cx);
                            yes.answer_download(id, Some(path.clone()));
                        })),
                )
        });
    }
}
