//! Work sent from outside (`aurora agent`, `aurora mcp`, Claude Code) as this
//! window shows it: the task's project is listed, its chat opened and its turn
//! run, one task at a time, as today's window does (`useCliTask.ts`). From there
//! it is a chat like any other: it can be watched, steered and stopped.

use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use aurora_chat_model::ChatSummary;
use aurora_chat_surface::Surface;
use aurora_engine_link::{EngineLink, OutsideWindow, OutsideWork, Shown, TaskRequest};
use chrono::Utc;
use gpui_kit::{AsyncApp, Context, WeakEntity};

use crate::{
    app_log, chat_open::NEW_CHAT, pages::Page, session::project_at, shell::Shell,
    single_start::Asked,
};

/// The running watcher, for the window's own commands (`guarded_host`), which
/// are answered off the window's thread.
static WORK: Mutex<Option<OutsideWork>> = Mutex::new(None);

fn work() -> Option<OutsideWork> {
    WORK.lock().unwrap_or_else(|p| p.into_inner()).clone()
}

/// What Settings says about outside work now.
fn status() -> &'static str {
    match work() {
        None => "Nowhere yet.",
        Some(work) if work.is_taking() => {
            "In this window."
        }
        Some(_) => {
            "In the other Aurora, until you close it."
        }
    }
}

/// On made-up data nothing is shared with today's Aurora, so it is never
/// waited for.
fn nobody_else() -> bool {
    false
}

impl Shell {
    /// Start taking outside work. Called once, when the engine is up.
    pub fn follow_outside(&mut self, link: &EngineLink, cx: &mut Context<Self>) {
        // `--open <folder>`: listed and started here, as the engine is up now.
        if let Some(folder) = self.options.open.take() {
            self.open_asked_folder(folder, cx);
        }
        self.follow_second_starts(cx);
        let made_up = self.options.data.is_some();
        let window = OutsideWindow {
            another_window: if made_up { nobody_else } else { aurora_save_gate::other_aurora_window },
            name_held: if made_up { |_| {} } else { aurora_save_gate::name_is_ours },
        };
        let (work, tasks) = match link.take_outside_work(window) {
            Ok(started) => started,
            Err(error) => {
                self.fail(format!("Work sent from outside will not arrive here. {error:#}"), cx);
                return;
            }
        };
        *WORK.lock().unwrap_or_else(|p| p.into_inner()) = Some(work.clone());
        crate::guarded_host::system::outside_status_from(status);
        // What `aurora_agent_status` reports is what is on screen.
        cx.observe_self(move |this, cx| work.show(this.on_screen(cx))).detach();
        cx.on_app_quit(|_, _| {
            // What had not started goes back in the queue.
            if let Some(work) = WORK.lock().unwrap_or_else(|p| p.into_inner()).take() {
                work.stop();
            }
            async {}
        })
        .detach();
        let link = link.clone();
        cx.spawn(async move |this, cx| {
            // One at a time: opening a chat moves the window's one open chat.
            while let Ok(task) = tasks.recv().await {
                if run(&this, &link, task, cx).await.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// What a second start of the program asked of this window.
    fn follow_second_starts(&mut self, cx: &mut Context<Self>) {
        let Some(asked) = crate::single_start::asked() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            while let Ok(asked) = asked.recv().await {
                if this.update(cx, |this, cx| this.second_start(asked, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    pub(crate) fn second_start(&mut self, asked: Asked, cx: &mut Context<Self>) {
        if asked.front {
            // The second start already asked Windows; this covers the window
            // that was not yet made when it did.
            let front = self.window.update(cx, |_, window, _| window.activate_window());
            if let Err(error) = front {
                app_log::warn(&format!("the window was not brought forward: {error}"));
            }
        }
        if let Some(folder) = asked.folder {
            self.show_page(Page::Home, cx);
            self.open_asked_folder(folder, cx);
        }
    }

    /// List a folder as a project and start a chat in it, on the Build side.
    pub(crate) fn open_asked_folder(&mut self, folder: String, cx: &mut Context<Self>) {
        if !Path::new(&folder).is_dir() {
            self.fail(format!("There is no folder at {folder}."), cx);
            return;
        }
        let root = self.project_for(&folder);
        let Some(link) = self.engine.link() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let chats = link.chats(&root).await;
            let made = link.new_chat(&root).await;
            let shown = this.update(cx, |this, cx| match (chats, made) {
                (Ok(chats), Ok(chat)) => {
                    this.rail.set_chats(&root, chats);
                    this.show_task(&root, &chat, "", true, cx);
                    cx.notify();
                }
                (Err(error), _) | (_, Err(error)) => {
                    this.fail(format!("That folder could not be opened. {error:#}"), cx)
                }
            });
            if shown.is_err() {
                app_log::warn("a folder was not opened: the window closed");
            }
        })
        .detach();
    }

    fn on_screen(&self, cx: &gpui_kit::App) -> Shown {
        Shown {
            workspace: self.project_root(),
            thread_id: self.selected.clone(),
            thread_title: self.selected.as_ref().map(|_| self.title.to_string()),
            model: Some(self.composer.read(cx).model(cx)).filter(|m| m.contains(':')),
        }
    }

    /// The listed project of this folder, however its path was spelled, or the
    /// folder listed now.
    fn project_for(&mut self, folder: &str) -> String {
        let key = |path: &str| path.replace('\\', "/").trim_end_matches('/').to_lowercase();
        let listed = self
            .rail
            .groups
            .iter()
            .map(|group| group.project.root.clone())
            .find(|root| key(root) == key(folder));
        listed.unwrap_or_else(|| {
            self.rail.add_projects(vec![project_at(folder)]);
            folder.to_string()
        })
    }

    /// Put the task's chat in the list and, on Home, on screen. A page the
    /// person is reading stays: the chat shows its running mark.
    pub(crate) fn show_task(&mut self, root: &str, chat: &str, prompt: &str, new: bool, cx: &mut Context<Self>) {
        if new {
            let draft = ChatSummary { id: chat.into(), title: NEW_CHAT.into(), updated_at: String::new() };
            self.rail.add_draft(root, draft);
            if !prompt.is_empty() {
                self.rail.name_draft(chat, prompt);
            }
        }
        if self.page != Page::Home {
            return;
        }
        if self.chat_surface() {
            self.asked_chat = Some(chat.to_string());
            self.switch_surface(Surface::Build, cx);
        } else {
            self.open_chat(chat, cx);
        }
    }
}

/// Open the task's chat and run its turn. `Err` only when the window is gone.
async fn run(
    this: &WeakEntity<Shell>,
    link: &EngineLink,
    task: TaskRequest,
    cx: &mut AsyncApp,
) -> Result<(), ()> {
    let Some(work) = work() else { return Err(()) };
    let gone = |_| ();
    if !Path::new(&task.workspace_path).is_dir() {
        work.refuse(&task.id, &format!("There is no folder at {}.", task.workspace_path));
        return Ok(());
    }
    let root = this.update(cx, |this, _| this.project_for(&task.workspace_path)).map_err(gone)?;
    let chats = match link.chats(&root).await {
        Ok(chats) => chats,
        Err(error) => {
            work.refuse(&task.id, &format!("Aurora could not read that project's chats: {error:#}"));
            return Ok(());
        }
    };
    let new = task.thread_id.is_none();
    let chat = match &task.thread_id {
        Some(chat) => chat.clone(),
        None => match link.new_chat(&root).await {
            Ok(chat) => chat,
            Err(error) => {
                work.refuse(&task.id, &format!("Aurora could not open a conversation: {error:#}"));
                return Ok(());
            }
        },
    };
    let model = match link.task_model(&task, &chat).await {
        Ok(model) => model,
        Err(error) => {
            work.refuse(&task.id, &format!("Aurora could not choose a model: {error:#}"));
            return Ok(());
        }
    };
    let shown = this
        .update(cx, |this, cx| {
            // A reply is running there, or a message of the person's is on its
            // way: the engine decides what the task's delivery means.
            if this.running.contains_key(&chat) || (this.sending && this.selected.as_ref() == Some(&chat)) {
                return false;
            }
            this.rail.set_chats(&root, chats);
            this.show_task(&root, &chat, &task.prompt, new, cx);
            this.turn_models.insert(chat.clone(), model.clone());
            cx.notify();
            true
        })
        .map_err(gone)?;
    if !shown {
        work.busy(task);
        return Ok(());
    }
    // The saved messages first: the reply is added under them.
    if !new {
        for _ in 0..100 {
            let ready = this
                .update(cx, |this, _| this.selected.as_ref() != Some(&chat) || !this.shown.is_empty())
                .map_err(gone)?;
            if ready {
                break;
            }
            cx.background_executor()
                .timer(Duration::from_millis(50)) // theme-exempt: waiting for a read, not motion
                .await;
        }
    }
    let sent = link.run_task(&work, &task, &chat, &model).await;
    this.update(cx, |this, cx| {
        match sent {
            Ok(()) if new => {
                // It has a message: a later task's new chat leaves its row.
                this.rail.written(&chat, Utc::now());
                this.make_title(chat.clone(), Some(task.prompt.clone()), cx);
            }
            Ok(()) => {}
            Err(error) => {
                app_log::warn(&format!("task {} was not started", task.id));
                this.fail_for(Some(chat.clone()), format!("A task sent from outside did not start. {error:#}"), cx);
            }
        }
        cx.notify();
    })
    .map_err(gone)
}
