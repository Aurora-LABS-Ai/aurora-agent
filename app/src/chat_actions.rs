//! What the right-click menu does to a chat, through the engine's own named
//! commands. Each one is followed by reading the project's list again, so the
//! rail shows what the engine saved, not what was asked for.

use aurora_host::Host;
use aurora_ui as ui;
use gpui_kit::{
    AppContext as _, ClipboardItem, Context, Entity, PathPromptOptions, Subscription, Window,
};
use serde_json::{json, Value};
use gpui_kit::component::input::SelectAll;

use crate::{
    archive::markdown,
    desktop::{open_folder, Desktop, TERMINAL},
    shell::Shell,
};

/// The chat whose name is being typed over its row.
pub struct Renaming {
    pub id: String,
    pub input: Entity<ui::InputState>,
    _subscription: Subscription,
}

impl Shell {
    /// Run one command on a chat, then read its project (and `also`) again.
    fn chat_command(
        &mut self,
        chat_id: &str,
        command: &'static str,
        args: Value,
        also: Option<String>,
        cx: &mut Context<Self>,
    ) {
        crate::crash_trace::note("chat menu");
        let (Some(link), Some(root)) = (
            self.engine.link(),
            self.rail.find(chat_id).map(|(project, _)| project.root.clone()),
        ) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let done = link.call(command, args).await;
            let _ = this.update(cx, |this, cx| match done {
                Ok(_) => {
                    this.load_chats(root, false, cx);
                    if let Some(also) = also {
                        this.load_chats(also, false, cx);
                    }
                }
                Err(error) => this.fail(format!("That did not work. {error}"), cx),
            });
        })
        .detach();
    }

    pub fn set_pinned(&mut self, id: &str, pinned: bool, cx: &mut Context<Self>) {
        let args = json!({ "threadId": id, "pinned": pinned });
        self.chat_command(id, "thread_set_pinned", args, None, cx);
    }

    /// Archiving the open chat leaves the home screen; restoring brings the
    /// chat back under its project.
    pub fn set_archived(&mut self, id: &str, archived: bool, cx: &mut Context<Self>) {
        if archived && self.running.contains_key(id) {
            self.fail("Stop this chat before archiving it.".into(), cx);
            return;
        }
        let was_open = archived && self.selected.as_deref() == Some(id);
        if was_open {
            self.close_if_open(id, cx);
        }
        if archived {
            self.unseen.remove(id);
        }
        let args = json!({ "threadId": id, "archived": archived });
        self.chat_command(id, "thread_set_archived", args, None, cx);
        if was_open {
            self.new_chat_here(cx);
        }
    }

    pub fn copy_markdown(&mut self, id: &str, cx: &mut Context<Self>) {
        let (Some(link), Some(root)) = (
            self.engine.link(),
            self.rail.find(id).map(|(project, _)| project.root.clone()),
        ) else {
            return;
        };
        let id = id.to_string();
        cx.spawn(async move |this, cx| {
            let chat = link.open_chat(&root, &id).await;
            let _ = this.update(cx, |this, cx| match chat {
                Ok(chat) => {
                    cx.write_to_clipboard(ClipboardItem::new_string(markdown(&chat)));
                }
                Err(error) => this.fail(format!("Couldn't copy this chat. {error:#}"), cx),
            });
        })
        .detach();
    }

    /// A terminal of the person's own, in the project's folder.
    pub fn open_terminal(&mut self, folder: String, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let host = Desktop(std::sync::Arc::new(aurora_host::FakeHost::new()));
            if let Err(error) = host.call(TERMINAL, json!({ "path": folder })).await {
                let _ = this.update(cx, |this, cx| this.fail(error, cx));
            }
        })
        .detach();
    }

    pub fn duplicate_chat(&mut self, id: &str, cx: &mut Context<Self>) {
        let args = json!({ "threadId": id });
        self.chat_command(id, "thread_duplicate", args, None, cx);
    }

    /// The title maker names a chat from its first message: on a new chat's
    /// first send (`Some`), and from the chat menu (`None`), which says when
    /// it cannot.
    pub fn make_title(&mut self, id: String, message: Option<String>, cx: &mut Context<Self>) {
        let (Some(link), Some(root)) = (
            self.engine.link(),
            self.rail.find(&id).map(|(project, _)| project.root.clone()),
        ) else {
            return;
        };
        let asked = message.is_none();
        cx.spawn(async move |this, cx| {
            let made = link.make_title(&id, message).await;
            let _ = this.update(cx, |this, cx| match made {
                Ok(Some(_)) => this.load_chats(root, false, cx),
                Ok(None) if asked => this.fail_for(
                    Some(id),
                    "Turn on Chat titles in Preferences to generate titles.".into(),
                    cx,
                ),
                Ok(None) => {}
                Err(error) if asked => {
                    this.fail_for(Some(id), format!("No new title. {error}"), cx)
                }
                // The name taken from the message stands.
                Err(error) => crate::app_log::warn(&format!("the title maker failed: {error}")),
            });
        })
        .detach();
    }

    /// Ask first; deleting cannot be undone.
    pub fn ask_delete(&mut self, id: String, title: String, window: &mut Window, cx: &mut Context<Self>) {
        crate::crash_trace::note("delete chat");
        let shell = cx.entity();
        // An Aurora Chat takes its pictures with it; what was remembered stays.
        let more = if self.rail.is_aurora(&id) {
            " Its pictures go too. What Aurora remembers about you is kept."
        } else {
            ""
        };
        ui::confirm(
            window,
            cx,
            ui::Confirm {
                title: "Delete this chat?".into(),
                message: format!("\"{title}\" will be deleted. This cannot be undone.{more}")
                    .into(),
                action: "Delete".into(),
                destructive: true,
            },
            move |_, cx| {
                shell.update(cx, |shell, cx| {
                    let was_open = shell.selected.as_deref() == Some(&id);
                    shell.close_if_open(&id, cx);
                    let args = json!({ "threadId": id });
                    shell.chat_command(&id, "thread_delete", args, None, cx);
                    crate::browser_tab::forget(&id, cx);
                    // Home, so the window is never left on nothing.
                    if was_open {
                        shell.new_chat_here(cx);
                    }
                });
            },
        );
    }

    pub fn move_chat(&mut self, id: &str, to: String, cx: &mut Context<Self>) {
        if self.running.contains_key(id) {
            self.fail("Stop this chat before moving it.".into(), cx);
            return;
        }
        self.close_if_open(id, cx);
        let args = json!({ "threadId": id, "workspaceRoot": to });
        self.chat_command(id, "thread_move_to_project", args, Some(to), cx);
    }

    /// Pick a folder, then move the chat there.
    pub fn move_chat_to_folder(&mut self, id: String, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Move here".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let Some(path) = paths.first() else {
                return;
            };
            let root = path.to_string_lossy().into_owned();
            let _ = this.update(cx, |this, cx| {
                this.rail.add_projects(vec![crate::session::project_at(&root)]);
                this.move_chat(&id, root, cx);
            });
        })
        .detach();
    }

    /// Open the folder the chat is saved in.
    pub fn show_chat_folder(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(link) = self.engine.link() else {
            return;
        };
        let args = json!({ "threadId": id });
        cx.spawn(async move |this, cx| {
            let folder = link.call("thread_folder", args).await;
            let _ = this.update(cx, |this, cx| match folder {
                Ok(Value::String(path)) => {
                    if let Err(error) = open_folder(std::path::Path::new(&path)) {
                        this.fail(error, cx);
                    }
                }
                Ok(_) => this.fail("This chat has no folder yet.".into(), cx),
                Err(error) => this.fail(format!("The folder could not be opened. {error}"), cx),
            });
        })
        .detach();
    }

    pub fn toggle_unread(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.unseen.remove(id) {
            self.unseen.insert(id.to_string());
        }
        cx.notify();
    }

    pub fn start_rename(&mut self, id: String, title: String, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| {
            let mut state = ui::InputState::new(window, cx);
            state.set_value(title, window, cx);
            state
        });
        let subscription = cx.subscribe(&input, |this, _, event: &ui::InputEvent, cx| {
            match event {
                ui::InputEvent::PressEnter { .. } => this.finish_rename(true, cx),
                ui::InputEvent::Blur => this.finish_rename(true, cx),
                _ => {}
            }
        });
        let handle = gpui_kit::Focusable::focus_handle(input.read(cx), cx);
        window.focus(&handle, cx);
        // The whole name selected, so typing replaces it. The field takes the
        // key only once it has been drawn.
        cx.on_next_frame(window, |_, window, cx| {
            cx.on_next_frame(window, |_, window, cx| {
                window.dispatch_action(Box::new(SelectAll), cx);
            });
        });
        self.renaming = Some(Renaming {
            id,
            input,
            _subscription: subscription,
        });
        cx.notify();
    }

    /// Escape: the name stays as it was.
    pub fn cancel_rename(&mut self, cx: &mut Context<Self>) {
        self.finish_rename(false, cx);
    }

    /// As today, leaving the field saves what was typed: a click elsewhere,
    /// the search box, another chat. A click on a row does not take the
    /// keyboard from the field, so this cannot be left to `Blur`.
    pub fn leave_rename(&mut self, cx: &mut Context<Self>) {
        self.finish_rename(true, cx);
    }

    fn finish_rename(&mut self, save: bool, cx: &mut Context<Self>) {
        let Some(renaming) = self.renaming.take() else {
            return;
        };
        let title = renaming.input.read(cx).value().trim().to_string();
        #[cfg(test)]
        self.rename_saves.push(save && !title.is_empty());
        if save && !title.is_empty() {
            let args = json!({ "threadId": renaming.id, "title": title });
            self.chat_command(&renaming.id, "thread_update_title", args, None, cx);
        }
        cx.notify();
    }

    /// The open chat is going away: leave the sheet empty.
    fn close_if_open(&mut self, id: &str, cx: &mut Context<Self>) {
        // What the chat was still asking is refused with it.
        if let Some(link) = self.engine.link() {
            link.refuse_chat(id);
        }
        if self.selected.as_deref() == Some(id) {
            self.prompts.update(cx, |dock, cx| dock.set_chat(None, cx));
            self.selected = None;
            self.title = Default::default();
            self.sync_composer(cx);
            cx.notify();
        }
    }
}
