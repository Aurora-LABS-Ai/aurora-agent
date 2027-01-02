//! What fills the window to the right of the icon rail: Home (the chat list and
//! the conversation), Providers, Plugins or Settings. Those three save through
//! one gate (`aurora-save-gate`): only while today's Aurora is closed, and after
//! a copy of the settings that day. Until then they say so and only show, and
//! unlock by themselves when it closes. The native look is the window's own
//! (`native-theme.json`) and always saves.

use std::sync::Arc;
use std::time::Duration;

use aurora_host::{FakeHost, Host};
use aurora_models::Models;
use aurora_plugins::{PluginsEvent, PluginsPage, Tab};
use aurora_providers::ProvidersPage;
use aurora_gallery::Mode;
use aurora_settings::{Destination, SettingsEvent, SettingsPage};
use gpui_kit::{AppContext as _, Context, SharedString, Window};

use crate::{
    app_log,
    session::Engine,
    guarded_host::{Guarded, REFUSED},
    look,
    shell::Shell,
};

/// How often a locked page asks whether today's Aurora is still running.
const ASK_AGAIN: Duration = Duration::from_secs(2); // theme-exempt: a check, not motion

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Home,
    Images,
    Library,
    Providers,
    Plugins,
    Settings,
}

impl Shell {
    pub fn show_page(&mut self, page: Page, cx: &mut Context<Self>) {
        let left = std::mem::replace(&mut self.page, page);
        if left != page {
            self.take_in_changes(left, cx);
            // Settings can index the project or switch its index off.
            if let Some(index) = self.code_index.as_ref().filter(|_| left == Page::Settings) {
                index.update(cx, |index, cx| index.look_again(cx));
            }
        }
        // The web page is a native view: it must be hidden, not just left out.
        self.show_web_page(self.web_shown && page == Page::Home, cx);
        cx.notify();
    }

    /// What was saved on a page that is left is what the chats use from now on.
    fn take_in_changes(&mut self, left: Page, cx: &mut Context<Self>) {
        match left {
            Page::Providers => {
                let Some(models) = self.models.clone() else {
                    return;
                };
                cx.spawn(async move |_, _| {
                    if let Err(error) = models.load().await {
                        app_log::warn(&format!("the models were not read again: {error}"));
                    }
                })
                .detach();
            }
            Page::Settings if self.engine.link().is_some() => self.read_saved(cx),
            _ => {}
        }
    }

    /// The host of the three pages that save, and of the header's index button.
    /// `None` while the engine starts.
    pub fn page_host(&mut self) -> Option<Arc<dyn Host>> {
        if matches!(self.engine, Engine::Sample) {
            return Some(Arc::new(FakeHost::new()));
        }
        let link = self.engine.link()?;
        let log = self.options.log_commands;
        if self.save_gate.is_none() {
            self.save_gate = Guarded::saving(link.clone(), log, self.options.data.is_some());
        }
        Some(match &self.save_gate {
            Some(gate) => gate.clone(),
            None => Guarded::reading(link, log),
        })
    }

    /// Why the pages can only show at this moment, for their band.
    fn why_look_only(&self) -> Option<SharedString> {
        match &self.save_gate {
            Some(gate) => gate.why_not().map(Into::into),
            None => self.engine.link().map(|_| REFUSED.into()),
        }
    }

    /// While a page is locked and on screen, look again now and then: closing
    /// today's Aurora may not bring this window to the front. Asked only while
    /// locked, so it cannot get in the way of today's Aurora starting.
    fn watch_for_unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.unlock_watch.is_some() {
            return;
        }
        let Some(gate) = self.save_gate.clone() else {
            return;
        };
        self.unlock_watch = Some(cx.spawn_in(window, async move |this, cx| loop {
            cx.background_executor().timer(ASK_AGAIN).await;
            let done = this.update_in(cx, |this, window, cx| {
                let shown = matches!(this.page, Page::Providers | Page::Plugins | Page::Settings);
                if !shown || gate.why_not().is_some() {
                    return false;
                }
                this.sync_saving(window, cx);
                true
            });
            // An error means the window is gone.
            if done.unwrap_or(true) {
                return;
            }
        }));
    }

    /// The command center's key, as saved.
    pub fn read_shortcut(&mut self, host: Arc<dyn Host>, cx: &mut Context<Self>) {
        cx.spawn(async move |_, cx| {
            match host.call("client_prefs_get", serde_json::json!({})).await {
                Ok(prefs) => cx.update(|cx| crate::command::use_shortcut(&shortcut_in(&prefs), cx)),
                Err(error) => app_log::warn(&format!("the shortcut was not read: {error}")),
            }
        })
        .detach();
    }

    /// Today's Aurora may have been opened or closed since the pages were made.
    pub fn sync_saving(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.is_none() && self.plugins.is_none() && self.providers.is_none() {
            return;
        }
        let why = self.why_look_only();
        if why.is_some() {
            self.watch_for_unlock(window, cx);
        } else {
            self.unlock_watch = None;
        }
        if let Some(page) = &self.settings {
            page.update(cx, |page, cx| page.set_look_only(why.clone(), cx));
        }
        if let Some(page) = &self.plugins {
            page.update(cx, |page, cx| page.set_look_only(why.clone(), cx));
        }
        // This page has no way back from look-only: it is made again.
        if self.providers.is_some() && self.providers_look_only != why.is_some() {
            self.providers = None;
            if self.page == Page::Providers {
                self.show_providers(window, cx);
            }
        }
    }

    /// Home: from another page, go back; from Home, fold the chat list.
    pub fn toggle_chats(&mut self, cx: &mut Context<Self>) {
        crate::crash_trace::note("home or chat list");
        if self.page == Page::Home {
            self.chats_open = !self.chats_open;
            cx.notify();
        } else {
            self.show_page(Page::Home, cx);
        }
    }

    /// `--page`: once the window has what the page needs.
    pub fn open_asked_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ready = matches!(self.engine, Engine::Sample) || self.engine.link().is_some();
        if !ready || self.selected.is_none() {
            return;
        }
        match self.options.page.take().as_deref() {
            Some("settings") => self.show_settings(window, cx),
            Some("plugins") => self.show_plugins(None, window, cx),
            Some("providers") => self.show_providers(window, cx),
            Some("images") => self.show_gallery(Mode::Images, window, cx),
            Some("library") => self.show_gallery(Mode::Library, window, cx),
            Some(other) => self.fail(format!("No page is called \"{other}\"."), cx),
            None => {}
        }
    }

    pub fn show_providers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::crash_trace::note("open providers");
        // A sample run has no engine: the page shows that it could not read.
        let Some(host) = self.page_host() else {
            return;
        };
        let why = self.why_look_only();
        if self.providers.is_none() || self.providers_look_only != why.is_some() {
            let models = Models::new(host);
            let page = cx.new(|cx| ProvidersPage::new(models, window, cx));
            self.providers_look_only = why.is_some();
            // Without a gate nothing may be changed here, and the host answers
            // no account command.
            let accounts_off = self.save_gate.is_none();
            page.update(cx, |page, cx| {
                if accounts_off {
                    page.set_accounts_off(cx);
                }
                if let Some(why) = why {
                    page.set_look_only(why, cx);
                }
            });
            self.providers = Some(page);
        }
        if self.providers_look_only {
            self.watch_for_unlock(window, cx);
        }
        self.show_page(Page::Providers, cx);
    }

    /// MCP servers and skills: nothing is started by opening it.
    /// The project is given for its skills only: giving it to the servers makes
    /// the engine start the project's servers.
    pub fn show_plugins(&mut self, tab: Option<Tab>, window: &mut Window, cx: &mut Context<Self>) {
        crate::crash_trace::note("open plugins");
        if self.plugins.is_none() {
            let host = self.page_host().unwrap_or_else(|| Arc::new(FakeHost::new()));
            let page = cx.new(|cx| PluginsPage::new(host, window, cx));
            self.plugins_events = Some(cx.subscribe(&page, |this, _, event, cx| match event {
                PluginsEvent::Back => this.show_page(Page::Home, cx),
            }));
            self.plugins = Some(page);
        }
        // Skills are listed and equipped for the open project. The page reads
        // them again each time it is shown, as today.
        let root = self.project_root();
        if let Some(page) = &self.plugins {
            page.update(cx, |page, cx| {
                page.set_skills_project(root, cx);
                if let Some(tab) = tab {
                    page.show(tab, cx);
                }
            });
        }
        self.sync_saving(window, cx);
        self.show_page(Page::Plugins, cx);
    }

    pub fn show_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::crash_trace::note("open settings");
        if self.settings.is_none() {
            // The Look page needs no engine; a sample run has none.
            let host = self.page_host().unwrap_or_else(|| Arc::new(FakeHost::new()));
            let page = cx.new(|cx| SettingsPage::new(host, look::folder(), window, cx));
            self.settings_events = Some(cx.subscribe_in(
                &page,
                window,
                |this, _, event: &SettingsEvent, window, cx| match event {
                    SettingsEvent::Back => this.show_page(Page::Home, cx),
                    SettingsEvent::PlayTone { tone, volume } => {
                        if !this.options.quiet {
                            crate::notify::preview(tone, *volume);
                        }
                    }
                    SettingsEvent::Open(Destination::Providers) => this.show_providers(window, cx),
                    SettingsEvent::Open(Destination::Mcp) => {
                        this.show_plugins(Some(Tab::Mcp), window, cx)
                    }
                    SettingsEvent::Open(Destination::Skills) => {
                        this.show_plugins(Some(Tab::Skills), window, cx)
                    }
                },
            ));
            let shell = cx.weak_entity();
            page.update(cx, |page, cx| {
                page.on_send_to_agent(
                    move |text, window, cx| {
                        let sent = shell.update(cx, |shell, cx| {
                            shell.composer.update(cx, |composer, cx| {
                                composer.type_in(&text, window, cx);
                                composer.focus(window, cx);
                            });
                            shell.show_page(Page::Home, cx);
                        });
                        if let Err(error) = sent {
                            app_log::warn(&format!("the text was not put in the message box: {error}"));
                        }
                    },
                    cx,
                );
            });
            self.settings = Some(page);
        }
        let root = self.project_root();
        if let Some(page) = &self.settings {
            page.update(cx, |page, cx| {
                page.set_workspace(root, cx);
                page.refresh(cx);
            });
        }
        self.sync_saving(window, cx);
        self.show_page(Page::Settings, cx);
    }
}

/// `commandCenterShortcut` in today's window preferences; empty when unset.
fn shortcut_in(prefs: &serde_json::Value) -> String {
    prefs["values"]["aurora-agent-window-theme"]
        .as_str()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(text).ok())
        .and_then(|blob| blob["state"]["commandCenterShortcut"].as_str().map(str::to_string))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Instant;

    use aurora_save_gate::{Places, SaveGate, CLOSE_THE_OTHER};
    use gpui_kit::component::Root;
    use gpui_kit::{px, size, TestAppContext};
    use serde_json::json;

    use super::*;
    use crate::{command, options::Options};

    #[test]
    fn the_saved_shortcut_is_found() {
        let blob = json!({"state": {"commandCenterShortcut": "Mod+Shift+P"}}).to_string();
        let prefs = json!({"values": {"aurora-agent-window-theme": blob}});
        assert_eq!(shortcut_in(&prefs), "Mod+Shift+P");
        assert_eq!(shortcut_in(&json!({"values": {}})), "");
    }

    fn open(cx: &mut TestAppContext) -> (gpui_kit::Entity<Shell>, &mut gpui_kit::VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            command::bind_keys(cx);
            aurora_editor::init(cx);
            aurora_theme::init(cx, aurora_theme::Appearance::Dark);
        });
        let mut made = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let options = Options { sample: true, ..Options::default() };
            let shell = cx.new(|cx| Shell::new(options, Instant::now(), window, cx));
            made = Some(shell.clone());
            Root::new(shell, window, cx)
        });
        cx.simulate_resize(size(px(1280.), px(800.))); // theme-exempt: test window
        cx.run_until_parked();
        (made.expect("made"), cx)
    }

    /// Today's Aurora closes while Settings is on screen: the line goes without
    /// a click or a change of window.
    #[gpui_kit::test]
    fn a_locked_page_unlocks_by_itself(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        let running = Arc::new(AtomicBool::new(true));
        let asked = running.clone();
        let gate = SaveGate::new(Arc::new(FakeHost::new()), &[], Places::under(&std::env::temp_dir()))
            .with_clock(move || asked.load(Ordering::SeqCst), || chrono::Local::now().date_naive());
        cx.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                shell.save_gate = Some(Arc::new(gate));
                shell.show_settings(window, cx);
            })
        });
        cx.run_until_parked();
        let why = |cx: &mut gpui_kit::VisualTestContext| {
            let page = shell.read_with(cx, |shell, _| shell.settings.clone().expect("settings"));
            page.read_with(cx, |page, _| page.look_only().map(ToString::to_string))
        };
        assert_eq!(why(cx).as_deref(), Some(CLOSE_THE_OTHER));
        cx.executor().advance_clock(ASK_AGAIN * 2);
        cx.run_until_parked();
        assert_eq!(why(cx).as_deref(), Some(CLOSE_THE_OTHER), "still running");
        running.store(false, Ordering::SeqCst);
        cx.executor().advance_clock(ASK_AGAIN * 2);
        cx.run_until_parked();
        assert_eq!(why(cx), None);
    }

    /// The saved key opens the command center, and the old one no longer does.
    #[gpui_kit::test]
    fn the_saved_shortcut_opens_the_command_center(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        let open_now = |cx: &mut gpui_kit::VisualTestContext| {
            shell.read_with(cx, |shell, _| shell.palette.is_some())
        };
        cx.update(|_, cx| command::use_shortcut("Mod+Shift+P", cx));
        cx.simulate_keystrokes("ctrl-k");
        cx.run_until_parked();
        assert!(!open_now(cx), "the old key");
        cx.simulate_keystrokes("ctrl-shift-p");
        cx.run_until_parked();
        assert!(open_now(cx), "the saved key");
    }
}
