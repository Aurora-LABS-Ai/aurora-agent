//! The 48px strip on the window's left edge, in today's order: Home, Images,
//! Library and Plugins at the top; Providers, Settings and Account at the foot.
//! Memory belongs to Aurora Chat. Two of today's cells are not here: the
//! browser one (this window has no web interface for a host to serve;
//! `aurora serve` does that) and the machine one (web version only).

use aurora_gallery::Mode;
use aurora_panels::{chips::SubagentRail, Kind, Tab};
use aurora_settings::PageId;
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::{
    div, prelude::FluentBuilder as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window,
};

use crate::{pages::Page, reach, shell::Shell};

pub fn icon_rail(
    chats_open: bool,
    shown: Page,
    chat: bool,
    agents: Option<Entity<SubagentRail>>,
    // Settings is on the profile page, which Account opens.
    account: bool,
    cx: &mut Context<Shell>,
) -> impl IntoElement {
    let t = theme::get(cx);
    let color = t.color;
    let cell = t.control.xl.height;
    let radius = t.radius.md;
    let home_hint = match (shown, chats_open) {
        (Page::Home, true) => "Hide the chat list",
        (Page::Home, false) => "Show the chat list",
        _ => "Home",
    };
    let item = move |id: &'static str, name: ui::Name, current: bool| {
        reach::reachable(div().id(id), color.press)
            .debug_selector(move || id.to_string())
            .flex()
            .items_center()
            .justify_center()
            .size(cell)
            .rounded(radius)
            .active(move |cell| cell.bg(color.press))
            .map(|cell| {
                if current {
                    // It has a hover too: without one it forgets to notice the
                    // pointer leaving, and stays bright on the next page.
                    cell.bg(color.selected)
                        .text_color(color.text)
                        .hover(|cell| cell.bg(color.selected))
                } else {
                    cell.text_color(color.text_muted)
                        .hover(|cell| cell.bg(color.hover).text_color(color.text))
                }
            })
            .child(ui::icon(name).size(theme::icon::XL))
    };
    let home = if shown == Page::Home {
        ui::Name::HomeSolid
    } else {
        ui::Name::Home
    };
    let plugins = if shown == Page::Plugins {
        ui::Name::PuzzleSolid
    } else {
        ui::Name::Puzzle
    };
    let in_settings = shown == Page::Settings && !account;
    let user = if account { ui::Name::UserSolid } else { ui::Name::User };
    let settings = if in_settings {
        ui::Name::SettingsSolid
    } else {
        ui::Name::Settings
    };
    let images = if shown == Page::Images {
        ui::Name::ImagesSolid
    } else {
        ui::Name::Images
    };
    let library = if shown == Page::Library {
        ui::Name::LibrarySolid
    } else {
        ui::Name::Library
    };
    div()
        .flex()
        .flex_none()
        .flex_col()
        .items_center()
        .w(theme::ICON_RAIL_WIDTH)
        .h_full()
        .pt(t.space.s1h)
        .pb(t.space.s2)
        .gap(t.space.half)
        .border_r(theme::stroke::HAIRLINE)
        .border_color(color.border)
        .child(
            item("rail-home", home, shown == Page::Home)
                .tooltip(ui::tooltip(home_hint))
                .on_click(cx.listener(|shell, _, _, cx| shell.toggle_chats(cx))),
        )
        .child(
            item("rail-images", images, shown == Page::Images)
                .tooltip(ui::tooltip("Images"))
                .on_click(cx.listener(|shell, _, window, cx| {
                    shell.show_gallery(Mode::Images, window, cx)
                })),
        )
        .child(
            item("rail-library", library, shown == Page::Library)
                .tooltip(ui::tooltip("Library"))
                .on_click(cx.listener(|shell, _, window, cx| {
                    shell.show_gallery(Mode::Library, window, cx)
                })),
        )
        .child(
            item("rail-plugins", plugins, shown == Page::Plugins)
                .tooltip(ui::tooltip("MCP servers and skills"))
                .on_click(cx.listener(|shell, _, window, cx| shell.show_plugins(None, window, cx))),
        )
        // Aurora Chat only: it opens in the side panel.
        .children(chat.then(|| {
            item("rail-memory", ui::Name::Database, false)
                .tooltip(ui::tooltip("What Aurora remembers about you"))
                .on_click(cx.listener(|shell, _, window, cx| {
                    shell.open_tab_in_panel(Tab::panel(Kind::Memory), window, cx)
                }))
        }))
        .child(div().flex_1())
        // Sub-agents' cards, at the foot of the group; nothing without agents.
        .children(agents)
        .child(
            item("rail-providers", ui::Name::Providers, shown == Page::Providers)
                .tooltip(ui::tooltip("Providers"))
                .on_click(cx.listener(|shell, _, window, cx| shell.show_providers(window, cx))),
        )
        .child(
            item("rail-settings", settings, in_settings)
                .tooltip(ui::tooltip("Settings"))
                .on_click(cx.listener(|shell, _, window, cx| {
                    shell.show_settings(window, cx);
                    // From Account's page, Settings must go somewhere else.
                    if shell.account_shown(cx) {
                        shell.open_settings_page(PageId::Preferences, window, cx);
                    }
                })),
        )
        .child(
            item("rail-account", user, account)
                .tooltip(ui::tooltip("Your profile and usage"))
                .on_click(cx.listener(|shell, _, window, cx| {
                    shell.show_settings(window, cx);
                    shell.open_settings_page(PageId::Profile, window, cx);
                })),
        )
}

impl Shell {
    /// Settings is showing the profile page.
    pub fn account_shown(&self, cx: &gpui_kit::App) -> bool {
        self.page == Page::Settings
            && self.settings.as_ref().is_some_and(|page| page.read(cx).page() == PageId::Profile)
    }

    fn open_settings_page(&mut self, page: PageId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(settings) = self.settings.clone() {
            settings.update(cx, |settings, cx| settings.open(page, window, cx));
            cx.notify();
        }
    }
}
