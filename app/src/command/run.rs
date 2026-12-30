//! Opening the command center with what there is now, and running the choice.

use aurora_panels::{Kind, Tab};
use aurora_ui as ui;
use gpui_kit::{AppContext as _, Context, Window};

use super::{Entry, Palette, PaletteEvent, Run};
use crate::{pages::Page, shell::Shell};

impl Shell {
    pub fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::crash_trace::note("command center");
        if self.palette.is_some() {
            self.close_palette(window, cx);
            return;
        }
        // Nothing of the message box stays open under the box of commands.
        self.composer
            .update(cx, |composer, cx| composer.dismiss_floating(window, cx));
        let entries = self.command_entries(cx);
        let palette = cx.new(|cx| Palette::new(entries, window, cx));
        self.palette_events = Some(cx.subscribe_in(
            &palette,
            window,
            |this, _, event: &PaletteEvent, window, cx| {
                this.close_palette(window, cx);
                if let PaletteEvent::Chosen(run, typed) = event {
                    this.run_command(run.clone(), typed, window, cx);
                }
            },
        ));
        self.palette = Some(palette);
        // A native web page would be drawn over the box.
        self.show_web_page(false, cx);
        cx.notify();
    }

    /// Escape: close what is on top, else refuse what is waiting (today's
    /// approval bar refuses on Escape anywhere). False when there was nothing.
    pub fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.palette.is_some() {
            self.close_palette(window, cx);
        } else if self
            .agent_rail
            .clone()
            .is_some_and(|rail| rail.update(cx, |rail, cx| rail.dismiss(window, cx)))
        {
        } else if self.renaming.is_some() {
            self.cancel_rename(cx);
            window.focus(&self.focus, cx);
        } else if self.page == Page::Home && !self.search.read(cx).value().is_empty() {
            self.search
                .update(cx, |search, cx| search.set_value("", window, cx));
            cx.notify();
        } else if self.home.menu.is_some() {
            self.close_project_menu(window, cx);
        } else {
            return self.page == Page::Home && self.prompts.update(cx, |dock, cx| dock.escape(cx));
        }
        true
    }

    pub fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.palette = None;
        self.palette_events = None;
        self.show_web_page(self.web_shown && self.page == Page::Home, cx);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn command_entries(&self, cx: &gpui_kit::App) -> Vec<Entry> {
        let connected = self.engine.link().is_some();
        // Aurora Chat has no project, so none of the project-shaped commands.
        let chat_side = self.chat_surface();
        let project = self.project_name().filter(|_| !chat_side).unwrap_or_default();
        let mut list = Vec::new();
        if connected {
            list.push(
                Entry::new("Actions", "New chat", Run::NewChat)
                    .icon(ui::Name::Plus)
                    .subtitle(project)
                    .keywords("compose conversation create"),
            );
        }
        if connected && !chat_side {
            list.push(
                Entry::new("Actions", "Open project folder", Run::OpenFolder)
                    .icon(ui::Name::Folder)
                    .keywords("add workspace browse directory"),
            );
        }
        list.push(
            Entry::new("Navigate", "Go home", Run::Home)
                .icon(ui::Name::Home)
                .subtitle(if chat_side { "Your chats" } else { "Your chats and projects" }),
        );
        // Providers, Plugins and Settings first: the box shows only so many
        // rows before it scrolls.
        if connected {
            list.push(
                Entry::new("Navigate", "Go to Providers", Run::Providers)
                    .icon(ui::Name::Providers)
                    .subtitle("Model providers and API keys"),
            );
        }
        list.push(
            Entry::new("Navigate", "Go to Plugins", Run::Plugins)
                .icon(ui::Name::Puzzle)
                .subtitle("MCP servers and skills")
                .keywords("mcp servers skills tools integrations"),
        );
        list.push(
            Entry::new("Navigate", "Go to Settings", Run::Settings)
                .icon(ui::Name::Settings)
                .subtitle("Preferences, appearance, and agent settings")
                .keywords("preferences look theme tools approvals code index shells"),
        );
        if connected {
            list.push(Entry::new("Navigate", "Go to Images", Run::Images).icon(ui::Name::Images));
            list.push(Entry::new("Navigate", "Go to Library", Run::Library).icon(ui::Name::Library));
        }
        if self.panel_possible() {
            let tabs: &[(&str, Kind, ui::Name)] = if chat_side {
                &[
                    ("Open canvas", Kind::Canvas, ui::Name::Image),
                    ("Open memory", Kind::Memory, ui::Name::Database),
                ]
            } else {
                &[
                    ("Open files", Kind::Files, ui::Name::Files),
                    ("Open terminal", Kind::Terminal, ui::Name::Terminal),
                    ("Open review", Kind::Review, ui::Name::Review),
                    ("Open browser", Kind::Browser, ui::Name::Browser),
                ]
            };
            for &(title, kind, icon) in tabs {
                if kind == Kind::Browser && !crate::browser_tab::offered() {
                    continue;
                }
                list.push(
                    Entry::new("Navigate", title, Run::Panel(kind))
                        .icon(icon)
                        .keywords("side panel right dock"),
                );
            }
            list.push(
                Entry::new("Quick switches", "Toggle side panel", Run::TogglePanel)
                    .icon(ui::Name::PanelRight)
                    .keywords("files terminal right dock panel hide show"),
            );
        }
        if self.offers_mini() {
            list.push(
                Entry::new("Quick switches", "Open Mini", Run::Mini)
                    .icon(ui::Name::Mini)
                    .subtitle("This chat, small and always on top")
                    .keywords("window float picture shrink minimize"),
            );
        }
        if !chat_side {
            let plan = self.composer.read(cx).plan(cx);
            list.push(
                Entry::new(
                    "Quick switches",
                    if plan { "Switch to Agent mode" } else { "Switch to Plan mode" },
                    Run::TogglePlan,
                )
                .icon(if plan { ui::Name::Facet } else { ui::Name::BookOpen })
                .keywords("agent plan mode"),
            );
        }
        list.push(
            Entry::new("Quick switches", "Toggle chat list", Run::ToggleChats)
                .icon(ui::Name::PanelLeft)
                .subtitle(if self.chats_open { "On" } else { "Off" })
                .keywords("sidebar projects chats rail hide show"),
        );
        let mut search = Entry::new("Settings", "Search settings", Run::SearchSettings)
            .icon(ui::Name::Search)
            .subtitle("Every page");
        search.always = true;
        list.push(search);
        if chat_side {
            for chat in self.rail.aurora.listed() {
                list.push(
                    Entry::new("Chats", chat.title.clone(), Run::Chat(chat.id.clone()))
                        .icon(ui::Name::Chat),
                );
            }
            return list;
        }
        for group in &self.rail.groups {
            let root = group.project.root.clone();
            list.push(
                Entry::new("Projects", group.project.name.clone(), Run::Project(root.clone()))
                    .icon(ui::Name::Folder)
                    .subtitle(root),
            );
        }
        for group in &self.rail.groups {
            for chat in group.listed() {
                list.push(
                    Entry::new("Chats", chat.title.clone(), Run::Chat(chat.id.clone()))
                        .icon(ui::Name::Chat)
                        .subtitle(group.project.name.clone())
                        .keywords(group.project.root.clone()),
                );
            }
        }
        list
    }

    fn run_command(&mut self, run: Run, typed: &str, window: &mut Window, cx: &mut Context<Self>) {
        match run {
            Run::NewChat => self.new_chat_here(cx),
            Run::OpenFolder => {
                self.show_page(Page::Home, cx);
                self.add_project(window, cx);
            }
            Run::Home => self.show_page(Page::Home, cx),
            Run::Images => self.show_gallery(aurora_gallery::Mode::Images, window, cx),
            Run::Library => self.show_gallery(aurora_gallery::Mode::Library, window, cx),
            Run::Providers => self.show_providers(window, cx),
            Run::Plugins => self.show_plugins(None, window, cx),
            Run::Settings => self.show_settings(window, cx),
            Run::SearchSettings => {
                self.show_settings(window, cx);
                if let Some(page) = &self.settings {
                    page.update(cx, |page, cx| page.set_query(typed, window, cx));
                }
            }
            Run::Panel(kind) => {
                self.open_tab_in_panel(Tab::panel(kind), window, cx);
            }
            Run::TogglePanel => {
                self.show_page(Page::Home, cx);
                self.toggle_panel(window, cx);
            }
            Run::TogglePlan => {
                let changed = self.composer.update(cx, |composer, cx| composer.toggle_plan(cx));
                if !changed {
                    self.fail("The mode cannot change while a reply is running.".into(), cx);
                }
            }
            Run::ToggleChats => {
                self.show_page(Page::Home, cx);
                self.chats_open = !self.chats_open;
                cx.notify();
            }
            Run::Project(root) => self.open_project(&root, cx),
            Run::Chat(id) => self.open_chat(&id, cx),
            Run::Mini => self.open_mini(window, cx),
        }
    }

    /// Ctrl+N: a new chat in the open chat's project, else the first one.
    pub fn new_chat_here(&mut self, cx: &mut Context<Self>) {
        // Aurora Chat has no project: a new chat needs none.
        if self.chat_surface() {
            self.show_page(Page::Home, cx);
            self.new_aurora_chat(cx);
            return;
        }
        let Some(root) = self.project_root() else {
            return;
        };
        self.new_chat(&root, cx);
    }

    /// The project's newest chat, or a new one when it has none.
    fn open_project(&mut self, root: &str, cx: &mut Context<Self>) {
        let newest = self
            .rail
            .groups
            .iter()
            .find(|group| group.project.root == root)
            .and_then(|group| group.listed().next())
            .map(|chat| chat.id.clone());
        match newest {
            Some(id) => self.open_chat(&id, cx),
            None => self.new_chat(root, cx),
        }
    }
}
