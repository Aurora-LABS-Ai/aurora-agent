//! Preferences → General: the `aurora` command and Explorer's right-click menu
//! for this window. Each says what it changes on this PC before it does it, and
//! the same row takes it back.

use aurora_ui as ui;
use aurora_ui::Disableable as _;
use gpui_kit::*;

use super::Preferences;
use crate::block::{setting, Block};
use crate::commands::{self, Installed};
use crate::store::Store;

/// The two things a row installs: its command word and its ids.
const COMMAND: &str = "command";
const MENU: &str = "menu";

#[derive(Default)]
struct Row {
    found: Option<Result<Installed, String>>,
    asked: bool,
    busy: bool,
    /// Why the last press did not take.
    failed: Option<String>,
}

#[derive(Default)]
pub(crate) struct System {
    command: Row,
    menu: Row,
}

fn command_words(found: &Installed) -> String {
    match found.state.as_str() {
        "ours" => "A terminal can send work to this window.".into(),
        "other" => "It runs another Aurora now.".into(),
        _ => "Not installed. It lets a terminal send work here.".into(),
    }
}

fn menu_words(found: &Installed) -> String {
    match found.state.as_str() {
        "ours" => "“Open with Aurora” opens folders in this window.".into(),
        "other" => "“Open with Aurora” starts another Aurora now.".into(),
        _ => "Adds “Open with Aurora” to folders and drives.".into(),
    }
}

/// What the person is asked before it is installed.
fn asks(what: &'static str) -> ui::Confirm {
    let (title, message, action) = if what == COMMAND {
        (
            "Install the aurora command?",
            "It writes two small files into your local app data and adds their folder to your PATH. Remove takes them out again.",
            "Install",
        )
    } else {
        (
            "Add Aurora to the right-click menu?",
            "It writes three keys in your own account's part of the registry, for folders, the space inside a folder, and drives. Remove deletes them again.",
            "Add",
        )
    };
    ui::Confirm { title: title.into(), message: message.into(), action: action.into(), destructive: false }
}

impl System {
    fn row(&mut self, what: &str) -> &mut Row {
        if what == COMMAND {
            &mut self.command
        } else {
            &mut self.menu
        }
    }

    fn run(&mut self, what: &'static str, change: Option<bool>, store: &Entity<Store>, cx: &mut Context<Preferences>) {
        let row = self.row(what);
        if row.busy {
            return;
        }
        row.busy = change.is_some();
        row.failed = None;
        cx.notify();
        let host = store.read(cx).host.clone();
        cx.spawn(async move |this, cx| {
            let done = commands::installed(&*host, what, change).await;
            // Fails only once the page is gone.
            let _ = this.update(cx, |this: &mut Preferences, cx| {
                let row = this.general.system.row(what);
                row.busy = false;
                match (change, done) {
                    (None, done) => row.found = Some(done),
                    (Some(_), Ok(found)) => row.found = Some(Ok(found)),
                    // What was shown stays: nothing is known to have changed.
                    (Some(_), Err(why)) => row.failed = Some(format!("Could not change this: {why}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn one(&mut self, what: &'static str, block: Block, store: &Entity<Store>, cx: &mut Context<Preferences>) -> Block {
        if !self.row(what).asked {
            self.row(what).asked = true;
            self.run(what, None, store, cx);
        }
        let (title, search) = if what == COMMAND {
            ("The aurora command", "cli terminal path agw mcp install shell command line")
        } else {
            ("Explorer's right-click menu", "context menu open with aurora folder drive windows install")
        };
        let row = self.row(what);
        let (busy, failed) = (row.busy, row.failed.clone());
        let found = match &row.found {
            None => return block.row(setting(title).words(search).hint("Looking at this PC…"), cx),
            // Said in the engine's own words, e.g. no console program beside.
            Some(Err(why)) => return block.row(setting(title).words(search).problem(Some(why.clone())), cx),
            Some(Ok(found)) => found.clone(),
        };
        let hint = if what == COMMAND { command_words(&found) } else { menu_words(&found) };
        let page = cx.entity();
        let (install_id, remove_id) = if what == COMMAND {
            ("system-command-install", "system-command-remove")
        } else {
            ("system-menu-install", "system-menu-remove")
        };
        let control = if found.state == "ours" {
            let (page, store) = (page, store.clone());
            ui::button(remove_id, if busy { "Working…" } else { "Remove" }, ui::ButtonKind::Secondary, cx)
                .disabled(busy)
                .on_click(move |_, _, cx| {
                    page.update(cx, |this, cx| this.general.system.run(what, Some(false), &store, cx));
                })
                .into_any_element()
        } else {
            let store = store.clone();
            let label = match (busy, what) {
                (true, _) => "Working…",
                (false, COMMAND) => "Install",
                _ => "Add",
            };
            ui::button(install_id, label, ui::ButtonKind::Secondary, cx)
                .disabled(busy)
                .on_click(move |_, window, cx| {
                    let (page, store) = (page.clone(), store.clone());
                    ui::confirm(window, cx, asks(what), move |_, cx| {
                        page.update(cx, |this, cx| this.general.system.run(what, Some(true), &store, cx));
                    });
                })
                .into_any_element()
        };
        block.row(setting(title).words(search).hint(hint).control(control).problem(failed), cx)
    }

    pub fn block(&mut self, store: &Entity<Store>, cx: &mut Context<Preferences>) -> Block {
        let block = Block::new("On this PC")
            .tab("general");
        let block = self.one(COMMAND, block, store, cx);
        self.one(MENU, block, store, cx)
    }
}
