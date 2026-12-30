//! A chat row's right-click menu: what opens it, what changes it, what copies
//! it, and what puts it away.

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui::brand::{avatar, AvatarSize, Who};
use aurora_ui::menu::{self, PopupMenu, PopupMenuItem};
use aurora_ui::Name;
use gpui_kit::{div, ClipboardItem, Context, Entity, ParentElement as _, Styled as _, Window};

use crate::chat_model::ModelRow;
use crate::shell::Shell;

/// A model to choose: its provider's logo, its name and, quieter, the provider.
fn model_item(row: &ModelRow) -> PopupMenuItem {
    let (label, provider, id) = (row.label.clone(), row.provider.clone(), row.provider_id.clone());
    let read = format!("{label}, {provider}");
    PopupMenuItem::element(move |_, cx| {
        let t = theme::get(cx);
        let who = Who { id: &id, name: &provider, ..Who::default() };
        div()
            .flex()
            .items_center()
            .gap(t.space.s2)
            .child(avatar(who, AvatarSize::Inline, cx))
            .child(div().whitespace_nowrap().child(label.clone()))
            .child(
                div()
                    .whitespace_nowrap()
                    .text_role(Role::Quiet, cx)
                    .text_color(t.color.text_subtle)
                    .child(provider.clone()),
            )
    })
    .accessibility_label(read)
}

/// How many projects "Move to" lists before "Another folder…".
const MOVE_PROJECTS_MAX: usize = 8;

pub struct ChatMenu {
    pub id: String,
    pub title: String,
    pub pinned: bool,
    pub unread: bool,
    /// (folder, name)
    pub projects: Vec<(String, String)>,
}

impl ChatMenu {
    pub fn build(
        &self,
        menu_in: PopupMenu,
        shell: &Entity<Shell>,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        let own = shell
            .read(cx)
            .rail
            .find(&self.id)
            .map(|(project, _)| project.root.clone());
        let others: Vec<(String, String)> = self
            .projects
            .iter()
            .filter(|(root, _)| Some(root) != own.as_ref())
            .take(MOVE_PROJECTS_MAX)
            .cloned()
            .collect();

        // One clickable row that hands the chat's id to the shell.
        let act = |icon: Name, label: &str, run: fn(&mut Shell, &str, &mut Context<Shell>)| {
            let (shell, id) = (shell.clone(), self.id.clone());
            menu::act(icon, label.to_string()).on_click(move |_, _, cx| {
                shell.update(cx, |shell, cx| run(shell, &id, cx));
            })
        };

        let pin = {
            let (shell, id, pinned) = (shell.clone(), self.id.clone(), self.pinned);
            menu::act(Name::Pin, if pinned { "Unpin" } else { "Pin" }).on_click(move |_, _, cx| {
                shell.update(cx, |shell, cx| shell.set_pinned(&id, !pinned, cx));
            })
        };
        let rename = {
            let (shell, id, title) = (shell.clone(), self.id.clone(), self.title.clone());
            menu::act(Name::Pencil, "Rename").on_click(move |_, window, cx| {
                shell.update(cx, |shell, cx| {
                    shell.start_rename(id.clone(), title.clone(), window, cx)
                });
            })
        };
        let delete = {
            let (shell, id, title) = (shell.clone(), self.id.clone(), self.title.clone());
            menu::danger_item("Delete…").on_click(move |_, window, cx| {
                shell.update(cx, |shell, cx| {
                    shell.ask_delete(id.clone(), title.clone(), window, cx)
                });
            })
        };
        let details = {
            let (shell, id) = (shell.clone(), self.id.clone());
            menu::act(Name::Info, "Conversation details").on_click(move |_, window, cx| {
                shell.update(cx, |shell, cx| shell.show_chat_details(&id, window, cx));
            })
        };
        let copy_id = {
            let id = self.id.clone();
            menu::act(Name::At, "Copy chat id").on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(id.clone()));
            })
        };

        let move_shell = shell.clone();
        let move_id = self.id.clone();
        let models = shell.read(cx).menu_models(&self.id);
        let model_shell = shell.clone();
        let model_id = self.id.clone();
        // An Aurora Chat belongs to no project: nowhere to move it.
        let aurora = shell.read(cx).rail.is_aurora(&self.id);
        let beside = {
            let (shell, id) = (shell.clone(), self.id.clone());
            menu::act(Name::PanelRight, "Open in side panel").on_click(move |_, window, cx| {
                shell.update(cx, |shell, cx| shell.open_in_side_panel(&id, window, cx));
            })
        };
        // First, as today: the entry that opens something.
        let menu_in = menu::roomy(menu_in)
            .item(beside)
            .separator()
            .item(pin)
            .item(if self.unread {
                act(Name::Check, "Mark as read", |shell, id, cx| shell.toggle_unread(id, cx))
            } else {
                act(Name::Unread, "Mark as unread", |shell, id, cx| shell.toggle_unread(id, cx))
            })
            .item(rename)
            .item(act(Name::Refine, "Regenerate title", |shell, id, cx| {
                shell.make_title(id.to_string(), None, cx)
            }))
            .item(act(Name::Duplicate, "Duplicate", |shell, id, cx| shell.duplicate_chat(id, cx)));
        let menu_in = if aurora {
            menu_in
        } else {
            let icon = Some(menu::mark(Name::FileMove));
            menu_in.submenu_with_icon(icon, "Move to", window, cx, move |sub, _, _| {
                let mut sub = sub;
                for (root, name) in &others {
                    let (shell, id, root) = (move_shell.clone(), move_id.clone(), root.clone());
                    sub = sub.item(menu::act(Name::Folder, name.clone()).on_click(move |_, _, cx| {
                        shell.update(cx, |shell, cx| shell.move_chat(&id, root.clone(), cx));
                    }));
                }
                if !others.is_empty() {
                    sub = sub.separator();
                }
                let (shell, id) = (move_shell.clone(), move_id.clone());
                sub.item(menu::act(Name::Plus, "Another folder…").on_click(move |_, _, cx| {
                    shell.update(cx, |shell, cx| shell.move_chat_to_folder(id.clone(), cx));
                }))
            })
        };
        // With no model configured there is nothing to offer.
        let menu_in = if models.is_empty() {
            menu_in
        } else {
            let icon = Some(menu::mark(Name::Cpu));
            menu_in.submenu_with_icon(icon, "Model", window, cx, move |sub, _, _| {
                let mut sub = sub;
                for row in &models {
                    let (shell, chat, pick) =
                        (model_shell.clone(), model_id.clone(), row.selection.clone());
                    sub = sub.item(model_item(row).checked(row.current).on_click(
                        move |_, _, cx| {
                            shell.update(cx, |shell, cx| {
                                shell.set_model_of(chat.clone(), pick.clone(), cx)
                            });
                        },
                    ));
                }
                sub
            })
        };
        menu_in
            .separator()
            .item(details)
            .item(act(Name::Folder, "Show in folder", |shell, id, cx| shell.show_chat_folder(id, cx)))
            .item(act(Name::Copy, "Copy as Markdown", |shell, id, cx| shell.copy_markdown(id, cx)))
            .item(copy_id)
            .separator()
            .item(act(Name::Archive, "Archive", |shell, id, cx| shell.set_archived(id, true, cx)))
            .item(delete)
    }
}
