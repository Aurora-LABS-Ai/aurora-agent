//! The `+` menu (`ComposerPlusMenu.tsx`): add files, mention, actions. Today's
//! "Browser" row is the window's side panel and is not here yet.

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui::menu::{DropdownMenu as _, PopupMenuItem};
use aurora_ui::{self as ui, Name};
use gpui_kit::{
    div, Anchor, Context, InteractiveElement as _, IntoElement, ParentElement as _, PathPromptOptions, SharedString,
    Styled as _, Window,
};

use crate::Composer;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Files,
    Mention,
    Commands,
}

/// A label over what it does, as today's two-line rows.
fn row(name: Name, label: &'static str, hint: &'static str) -> PopupMenuItem {
    PopupMenuItem::element(move |_, cx| {
        let t = theme::get(cx);
        div()
            .flex()
            .items_center()
            .gap(t.space.s2h)
            .py(t.space.s1)
            .child(ui::icon(name).size(theme::icon::LG).text_color(t.color.text_muted))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(div().text_role(Role::Name, cx).child(label))
                    .child(
                        div()
                            .text_role(Role::Quiet, cx)
                            .text_color(t.color.text_subtle)
                            .child(hint),
                    ),
            )
    })
}

impl Composer {
    fn in_chat(&self, _: &gpui_kit::App) -> bool {
        self.chat_surface
    }

    /// The rows there are now; with none there is no button.
    fn plus_rows(&self, cx: &gpui_kit::App) -> Vec<Action> {
        let chat = self.in_chat(cx);
        let mut rows = Vec::new();
        if !chat || self.tray.enabled() {
            rows.push(Action::Files);
        }
        if !chat && self.picker.has_project() {
            rows.push(Action::Mention);
        }
        if self.slash.enabled() {
            rows.push(Action::Commands);
        }
        rows
    }

    pub(crate) fn plus_button(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let rows = self.plus_rows(cx);
        if rows.is_empty() {
            return None;
        }
        let chat = self.in_chat(cx);
        let composer = cx.entity().downgrade();
        let size = theme::get(cx).control.sm;
        let button = ui::icon_button("composer-plus", Name::Plus, "Add context", size, cx);
        Some(
            div()
                .debug_selector(|| "composer-plus".into())
                // The box sits low in the window: the menu opens above its button.
                .child(button.dropdown_menu_with_anchor(Anchor::BottomLeft, move |mut popup, _, _| {
                    for action in &rows {
                        let item = match action {
                            Action::Files if chat => row(Name::Upload, "Images", "Pick a picture"),
                            Action::Files => {
                                row(Name::Upload, "Files & images", "Pick from this computer")
                            }
                            Action::Mention => row(Name::At, "Mention", "A workspace file"),
                            Action::Commands if chat => {
                                row(Name::Slash, "Actions", "Skills, MCP and /image")
                            }
                            Action::Commands => {
                                row(Name::Slash, "Actions", "Skills, rules and MCP commands")
                            }
                        };
                        let (composer, action) = (composer.clone(), *action);
                        popup = popup.item(item.on_click(move |_, window, cx| {
                            composer
                                .update(cx, |composer, cx| composer.plus(action, window, cx))
                                .ok();
                        }));
                    }
                    popup
                })),
        )
    }

    fn plus(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            Action::Files => self.pick_files(window, cx),
            Action::Mention => self.open_list("@", window, cx),
            Action::Commands => self.open_list("/", window, cx),
        }
    }

    /// `@` and `/` open their lists only at the start of a line or after a space.
    fn open_list(&mut self, trigger: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.focus(window, cx);
        let needs_space = {
            let state = self.input.read(cx);
            let value = state.value();
            value[..state.cursor().min(value.len())]
                .chars()
                .next_back()
                .is_some_and(|c| !c.is_whitespace())
        };
        let words = if needs_space {
            SharedString::from(format!(" {trigger}"))
        } else {
            SharedString::from(trigger.to_string())
        };
        self.type_in(&words, window, cx);
    }

    /// Windows' own file dialog; what is picked is taken like a drop.
    fn pick_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let paths = match picked.await {
                Ok(Ok(Some(paths))) => paths,
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(error)) => {
                    let _ = this.update(cx, |this, cx| {
                        this.warn(&format!("Couldn't open the file dialog: {error}"), cx)
                    });
                    return;
                }
            };
            // Fails only once the window is gone.
            let _ = this.update_in(cx, |this, window, cx| this.take_paths(&paths, window, cx));
        })
        .detach();
    }
}
