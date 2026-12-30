//! Phone control (today's `PhoneControlSettings.tsx`): the switch, what the
//! computer's Android setup holds or lacks, and the SDK folder.

use aurora_theme as theme;
use aurora_ui as ui;
use aurora_ui::Disableable as _;
use gpui_kit::*;

use super::Agent;
use crate::block::{setting, Block};
use crate::commands::{self, PhoneReport, PhoneSetup};
use crate::controls;
use crate::store::{Loc, Store};

const PHONE: Loc = Loc::App("phoneTools");

fn summary(report: &PhoneReport) -> String {
    if report.ready {
        let names: Vec<&str> = report
            .phones
            .iter()
            .filter(|p| p.runnable)
            .map(|p| p.display_name.as_str())
            .collect();
        match names.as_slice() {
            [one] => format!("1 virtual phone: {one}."),
            many => format!("{} virtual phones.", many.len()),
        }
    } else {
        report
            .missing
            .iter()
            .map(|m| format!("{}. {}", m.title, m.fix))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

pub(super) struct Phone {
    setup: Option<Result<PhoneSetup, String>>,
    checking: bool,
    folder: Entity<ui::InputState>,
    /// The saved folder and its placeholder, waiting to be shown.
    arrived: Option<(String, String)>,
}

impl Phone {
    pub fn new(window: &mut Window, cx: &mut Context<Agent>) -> Self {
        let folder =
            cx.new(|cx| ui::InputState::new(window, cx).placeholder("Found automatically"));
        cx.subscribe(&folder, |this, folder, event: &ui::InputEvent, cx| {
            if matches!(
                event,
                ui::InputEvent::Blur | ui::InputEvent::PressEnter { .. }
            ) {
                let typed = folder.read(cx).value().trim().to_string();
                let changed = matches!(&this.phone.setup, Some(Ok(s)) if s.config.sdk_path != typed);
                if changed {
                    this.phone.save(typed, cx);
                }
            }
        })
        .detach();
        Self {
            setup: None,
            checking: false,
            folder,
            arrived: None,
        }
    }

    /// Put the saved folder in the field once a read brings it; it is set on
    /// the next frame, where there is a window.
    fn show_folder(&mut self, saved: &str, report: &PhoneReport, cx: &mut Context<Agent>) {
        let placeholder = report
            .default_folder
            .clone()
            .unwrap_or_else(|| "Found automatically".to_string());
        self.arrived = Some((saved.to_string(), placeholder));
        cx.notify();
    }

    pub fn sync(&mut self, window: &mut Window, cx: &mut Context<Agent>) {
        if let Some((saved, placeholder)) = self.arrived.take() {
            self.folder.update(cx, |state, cx| {
                state.set_placeholder(placeholder, window, cx);
                state.set_value(saved, window, cx);
            });
        }
    }

    fn check(&mut self, cx: &mut Context<Agent>) {
        self.read(None, cx);
    }

    fn save(&mut self, folder: String, cx: &mut Context<Agent>) {
        self.read(Some(folder), cx);
    }

    fn read(&mut self, save: Option<String>, cx: &mut Context<Agent>) {
        if self.checking {
            return;
        }
        self.checking = true;
        let default_phone = match &self.setup {
            Some(Ok(setup)) => setup.config.default_phone.clone(),
            _ => String::new(),
        };
        cx.spawn(async move |this, cx| {
            let Ok(host) = this.update(cx, |this, cx| this.store.read(cx).host.clone()) else {
                return;
            };
            let found = match &save {
                Some(folder) => commands::save_phone_setup(&*host, folder, &default_phone).await,
                None => commands::phone_setup(&*host).await,
            };
            let _ = this.update(cx, |this, cx| {
                this.phone.checking = false;
                if let Ok(setup) = &found {
                    this.phone.show_folder(&setup.config.sdk_path, &setup.report, cx);
                }
                this.phone.setup = Some(found);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn block(&mut self, store: &Entity<Store>, cx: &mut Context<Agent>) -> Block {
        let s = store.read(cx);
        let on = s.flag(&PHONE, false);
        let problem = s.failure(&[PHONE]);
        if on && self.setup.is_none() {
            self.check(cx);
        }
        let mut block = Block::new("Phone control")
            .tab("general")
            .row(
                setting("Give the agent the phone toolset")
                    .words("phone android emulator mobile device adb flutter avd tap swipe screenshot sdk")
                    .hint("It can run and use your app on an Android emulator.")
                    .control(controls::toggle(store, "phone-tools", "Give the agent the phone toolset", PHONE, on, false))
                    .problem(problem),
                cx,
            );
        if !on {
            return block;
        }

        let t = theme::get(cx).clone();
        let report = match &self.setup {
            Some(Ok(setup)) => Some(setup.report.clone()),
            _ => None,
        };
        let failed = match &self.setup {
            Some(Err(error)) => Some(format!("Couldn't check: {error}")),
            _ => None,
        };
        let page = cx.entity();
        let again = ui::button("phone-check", "Check again", ui::ButtonKind::Secondary, cx)
            .loading(self.checking)
            .on_click(move |_, _, cx| page.update(cx, |this, cx| this.phone.check(cx)));
        let badge = report.as_ref().map(|r| {
            let (words, tone): (SharedString, _) = if r.ready {
                ("Ready".into(), ui::Tone::Success)
            } else {
                (format!("{} missing", r.missing.len()).into(), ui::Tone::Warning)
            };
            ui::badge(words, tone, cx)
        });
        let hint = report
            .as_ref()
            .map(summary)
            .unwrap_or_else(|| "Checking…".to_string());
        let mut row = setting("Android setup")
            .words("android sdk setup missing install emulator platform-tools adb")
            .control(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space.s2)
                    .children(badge)
                    .child(again),
            )
            .nested()
            .problem(failed);
        if self.setup.as_ref().is_none_or(|s| s.is_ok()) {
            row = row.hint(hint);
        }
        block = block.row(row, cx);

        let folder = self.folder.clone();
        let page = cx.entity();
        let browse = ui::button("phone-browse", "Browse", ui::ButtonKind::Secondary, cx)
            .icon(ui::menu::icon(ui::Name::Folder))
            .disabled(self.checking)
            .on_click(move |_, window, cx| {
                let paths = cx.prompt_for_paths(PathPromptOptions {
                    files: false,
                    directories: true,
                    multiple: false,
                    prompt: Some("Choose the Android SDK folder".into()),
                });
                let page = page.clone();
                window
                    .spawn(cx, async move |cx| {
                        if let Ok(Ok(Some(paths))) = paths.await {
                            if let Some(path) = paths.first() {
                                let path = path.to_string_lossy().to_string();
                                page.update(cx, |this, cx| this.phone.save(path, cx));
                            }
                        }
                    })
                    .detach();
            });
        block.row(
            setting("Android SDK folder")
                .words("android sdk folder path android_home location")
                .hint("Leave empty and Aurora finds it.")
                .control(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space.s2)
                        .child(ui::field(&folder).width(theme::MENU_WIDTH * 1.4))
                        .child(browse),
                )
                .nested()
                .stacked(),
            cx,
        )
    }
}
