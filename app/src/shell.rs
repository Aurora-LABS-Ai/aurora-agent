//! The state of what is open. Drawing is in `view.rs`, what the engine does is
//! in `session.rs`, `chat_open.rs` and `send.rs`, the pages in `pages.rs`, what
//! the chat list holds in `rail.rs`.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use aurora_chat_model::Project;
use aurora_composer::{Composer, ComposerEvent, ContextRing};
use aurora_editor::PanelEditor;
use aurora_engine_link::ModelChoice;
use aurora_host::Host;
use aurora_models::Models;
use aurora_panels::{
    chips::{BackgroundRuns, Checklist, CodeIndex, SubAgents, SubagentRail},
    Dock, Kind, Tab,
};
use crate::wake::Wakes;
use aurora_chat_surface::{Surface, Switch, SurfaceSwitcher};
use aurora_gallery::GalleryPage;
use aurora_plugins::PluginsPage;
use aurora_providers::ProvidersPage;
use aurora_save_gate::SaveGate;
use aurora_settings::SettingsPage;
use aurora_transcript::{PromptAnswer, PromptDock, TranscriptEvent, TranscriptView};
use aurora_ui as ui;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Context, Entity, FocusHandle, SharedString, Subscription, Task,
    UniformListScrollHandle, Window,
};

use crate::{
    chat_actions::Renaming,
    command::Palette,
    frames::Frames,
    home::Home,
    live::Activity,
    saved::Saved,
    layout_memory::{self, Memory},
    look,
    memory_check::MemoryCheck,
    notices::Notice,
    options::Options,
    pages::Page,
    pick::ChatPick,
    rail::Rail,
    sample,
    session::{project_at, Engine},
    web_panel::WebPanel,
};

pub struct Shell {
    pub engine: Engine,
    pub options: Options,
    pub rail: Rail,
    pub selected: Option<String>,
    pub title: SharedString,
    /// The model picked with `--model`; `None` leaves it to the engine.
    pub model: Option<ModelChoice>,
    /// Chat id → the turn running in it.
    pub running: HashMap<String, String>,
    /// Chats that finished a reply while another was open.
    pub unseen: HashSet<String>,
    /// A message is on its way to the engine.
    pub sending: bool,
    /// What failed, and the chat it belongs to (`None`: the whole window).
    pub error: Option<(Option<String>, SharedString)>,
    /// Counts chat openings, so a slow read cannot replace a newer pick.
    pub opening: u64,
    pub started: Instant,
    pub chats_open: bool,
    pub search: Entity<ui::InputState>,
    pub chat_scroll: UniformListScrollHandle,
    pub transcript: Entity<TranscriptView>,
    pub composer: Entity<Composer>,
    pub web: Option<Entity<WebPanel>>,
    pub web_shown: bool,
    pub first_frame: bool,
    pub frames: Option<Frames>,
    pub memory_check: Option<MemoryCheck>,
    pub pinned: HashSet<String>,
    pub renaming: Option<Renaming>,
    /// The list row under the pointer, and since when: its buttons show and
    /// its name slides.
    pub hovered_row: Option<(SharedString, Instant)>,
    /// The model list and its engine line, handed to the message box on the
    /// next draw (it needs the window).
    pub picker_to_join: Option<(Arc<Models>, Arc<dyn Host>)>,
    /// The message box's model list, for the chat menu's "Model".
    pub models: Option<Arc<Models>>,
    /// Chat id → its saved model, as the chat list last read it.
    pub chat_models: HashMap<String, String>,
    /// The project the message box's `@` was last given.
    pub composer_project: Option<String>,
    pub images: Option<Entity<GalleryPage>>,
    pub library: Option<Entity<GalleryPage>>,
    pub gallery_events: Vec<Subscription>,
    /// The chat the side panel was last moved to.
    pub panel_chat: Option<String>,
    /// The chat the message box last read its models for.
    pub composer_chat: Option<String>,
    /// A page other than Home was up, so its switches are read again.
    pub away_from_home: bool,
    /// A test's engine for the side panel of a sample window.
    pub panel_sample: Option<std::sync::Arc<dyn aurora_host::Host>>,
    /// The ids of every item on screen.
    pub shown: Vec<String>,
    /// A chat to open once its side's list is there (`surface.rs`).
    pub asked_chat: Option<String>,
    /// Aurora Chat's chats that are deep research.
    pub deep: HashSet<String>,
    /// The files the open chat's calls name, newest first (`at_files.rs`).
    pub chat_files: Vec<String>,
    /// "Open in Canvas" was asked for on a picture in a reply.
    pub asked_artifact: Option<Tab>,
    /// For tests: whether each rename that ended was saved.
    #[cfg(test)]
    pub rename_saves: Vec<bool>,
    pub wakes: Wakes,
    /// The chat list's width as the person dragged it, in pixels.
    pub rail_width: Option<f32>,
    /// What was open, as last written (`layout_memory.rs`), and the writes in
    /// waiting.
    pub remembered: Memory,
    pub layout_write: Option<Task<()>>,
    pub place_write: Option<Task<()>>,
    /// The side panel was open last time and has not been made yet.
    pub reopen_panel: bool,
    /// Build or Aurora Chat, and the switcher over the chat list.
    pub surface: Surface,
    pub switcher: Entity<SurfaceSwitcher>,
    /// Folded day headings of Aurora Chat's list.
    pub folded: HashSet<&'static str>,
    /// The chat each side was left on, by `Surface as usize`.
    pub left_on: [Option<String>; 2],
    /// Chat id → the model its last turn was sent with.
    pub turn_models: HashMap<String, String>,
    /// The open chat's saved model and Plan mode.
    pub pick: ChatPick,
    /// Words that could not be sent, to put back in the box.
    pub unsent: Option<(String, String)>,
    /// How full the open chat's context is, at the header's right.
    pub ring: Option<Entity<ContextRing>>,
    pub page: Page,
    /// Made the first time they are opened.
    pub providers: Option<Entity<ProvidersPage>>,
    pub settings: Option<Entity<SettingsPage>>,
    pub plugins: Option<Entity<PluginsPage>>,
    pub plugins_events: Option<Subscription>,
    pub settings_events: Option<Subscription>,
    /// What Settings, Providers and Plugins save through.
    pub save_gate: Option<Arc<SaveGate>>,
    /// The Providers page was made while saving was refused.
    pub providers_look_only: bool,
    /// Asking, while a page is locked, whether today's Aurora has closed.
    pub unlock_watch: Option<Task<()>>,
    /// The side panel, made the first time it is opened.
    pub dock: Option<Entity<Dock>>,
    /// The chats opened beside this one (`side_chat.rs`).
    pub side_chats: crate::side_chat::SideChats,
    pub editor: Option<Rc<PanelEditor>>,
    /// The person said to close although files are unsaved.
    pub close_confirmed: bool,
    pub panel_watch: Option<Subscription>,
    /// The panel's width and tabs as last written, and the write in waiting.
    pub panel_saved: String,
    pub panel_write: Option<Task<()>>,
    /// Tool approvals and questions, above the message box.
    pub prompts: Entity<PromptDock>,
    /// Chat id → notes for its next turn.
    pub waiting_notices: HashMap<String, Vec<Notice>>,
    /// The checklist chip in the header and the background runs chip.
    pub checklist: Option<Entity<Checklist>>,
    /// The project's code index, in the header while it needs the person.
    pub code_index: Option<Entity<CodeIndex>>,
    /// The sub-agents' cards on the icon rail.
    pub agent_rail: Option<Entity<SubagentRail>>,
    pub agent_rail_events: Option<Subscription>,
    pub sub_agents: Option<Entity<SubAgents>>,
    pub sub_agents_events: Option<Subscription>,
    pub runs: Option<Entity<BackgroundRuns>>,
    pub runs_events: Option<Subscription>,
    /// The command center while it is open.
    pub palette: Option<Entity<Palette>>,
    pub palette_events: Option<Subscription>,
    /// The home screen's own state.
    pub home: Home,
    /// The saved settings the window obeys.
    pub saved: Saved,
    /// Chat id → what its running turn is doing.
    pub activities: HashMap<String, Activity>,
    /// Turns the person stopped, which are not announced.
    pub stopped: HashSet<String>,
    /// The once-a-second redraw while a turn runs.
    pub tick: Option<Task<()>>,
    /// The turn that just ended, for the header's chip; and how many have.
    pub ended: Option<crate::notify::Ended>,
    pub ended_count: usize,
    pub window: AnyWindowHandle,
    /// Where the keyboard rests, so that the window's keys are heard.
    pub focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl Shell {
    pub fn new(options: Options, started: Instant, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let transcript = cx.new(|cx| TranscriptView::new(window, cx));
        aurora_ui::set_icon_log(crate::app_log::warn, cx);
        // Today's defaults until the saved choices are read.
        transcript.update(cx, |view, cx| view.set_options(crate::saved::TRANSCRIPT, cx));
        // Which work cards are open is kept beside the look settings.
        if let Some(folder) = look::folder() {
            transcript.update(cx, |view, _| view.remember_in(&folder));
        }
        let composer = cx.new(|cx| Composer::new(window, cx));
        crate::selected::offer(&transcript, &composer, cx);
        let prompts = cx.new(|cx| PromptDock::new(window, cx));
        prompts.update(cx, |dock, _| dock.follow(transcript.clone()));
        let search =
            cx.new(|cx| ui::InputState::new(window, cx).placeholder("Search chats"));

        // A file link in a reply opens in the side panel's editor.
        let linked = cx.weak_entity();
        ui::on_open_file(cx, move |path, window, cx| {
            // A link is followed from inside whatever shows it, which may be
            // being updated: open the file once that has ended.
            let linked = linked.clone();
            window.defer(cx, move |window, cx| {
                let opened =
                    linked.update(cx, |shell, cx| shell.open_linked_file(&path, window, cx));
                if let Err(error) = opened {
                    crate::app_log::warn(&format!("the linked file was not opened: {error}"));
                }
            });
        });

        let surface = if options.sample {
            Surface::Build
        } else {
            crate::surface::remembered()
        };
        let switcher = cx.new(|cx| SurfaceSwitcher::new(surface, cx));

        let subscriptions = vec![
            cx.subscribe(&switcher, |this, _, Switch(to), cx| this.switch_surface(*to, cx)),
            cx.subscribe(&composer, |this, _, event, cx| match event {
                ComposerEvent::Send(text) => this.send(text.clone(), cx),
                ComposerEvent::Stop => this.stop(cx),
                ComposerEvent::Waiting => crate::waiting::show(&this.composer, &this.transcript, cx),
            }),
            cx.subscribe(&transcript, |this, _, event, cx| match event {
                TranscriptEvent::RunInBackground { tool_use_id } => {
                    this.run_in_background(tool_use_id.clone(), cx)
                }
                TranscriptEvent::Waiting { chat_id, what } => {
                    crate::waiting::ask(&this.composer, chat_id, what, cx)
                }
                TranscriptEvent::StopWaiting { chat_id, tool_use_id } => {
                    this.stop_waiting(chat_id.clone(), tool_use_id.clone(), cx)
                }
                TranscriptEvent::Retry { chat_id, user_item_id, text, pictures } => {
                    let pictures = pictures.iter().map(|p| p.data.to_vec()).collect();
                    this.retry(chat_id.clone(), user_item_id.clone(), text.clone(), pictures, cx)
                }
                TranscriptEvent::ShowArtifact { chat_id, artifact_id, title } => {
                    // A tab needs the window: opened on the next draw.
                    this.asked_artifact = Some(Tab {
                        key: artifact_id.clone(),
                        title: title.clone().into(),
                        parent: Some(chat_id.clone()),
                        ..Tab::panel(Kind::Artifact)
                    });
                    cx.notify();
                }
                _ => {}
            }),
            cx.subscribe(&prompts, |this, _, answer: &PromptAnswer, cx| {
                this.answer_prompt(answer.clone(), cx)
            }),
            cx.subscribe(&search, |this, _, event: &ui::InputEvent, cx| {
                if matches!(event, ui::InputEvent::Change | ui::InputEvent::Focus) {
                    this.leave_rename(cx);
                    cx.notify();
                }
            }),
            cx.observe_window_bounds(window, |this, window, cx| this.remember_place(window, cx)),
            // The title bar dims when another program is in front.
            // Coming back may follow a change made in today's window.
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.read_saved(cx);
                    this.sync_saving(window, cx);
                }
                cx.notify();
            }),
        ];

        let remembered = if options.sample {
            Memory::default()
        } else {
            layout_memory::load()
        };
        let mut options = options;
        if options.page.is_none() && remembered.page != Page::Home {
            options.page = Some(layout_memory::page_name(remembered.page).to_string());
        }

        let engine = if options.sample {
            Engine::Sample
        } else {
            Engine::Starting
        };
        let mut shell = Self {
            engine,
            rail: Rail {
                left_open: remembered.projects.clone(),
                ..Rail::default()
            },
            selected: None,
            title: SharedString::default(),
            model: None,
            running: HashMap::new(),
            unseen: HashSet::new(),
            sending: false,
            error: None,
            opening: 0,
            started,
            chats_open: remembered.chats_open,
            rail_width: remembered.rail_width,
            reopen_panel: remembered.panel_open,
            remembered,
            layout_write: None,
            place_write: None,
            search,
            chat_scroll: UniformListScrollHandle::new(),
            transcript,
            composer,
            web: None,
            web_shown: false,
            first_frame: options.timing,
            frames: options.frames.then(Frames::new),
            memory_check: options.memory_check.then(MemoryCheck::default),
            pinned: HashSet::new(),
            renaming: None,
            hovered_row: None,
            picker_to_join: None,
            models: None,
            chat_models: HashMap::new(),
            composer_project: None,
            images: None,
            library: None,
            gallery_events: Vec::new(),
            panel_chat: None,
            composer_chat: None,
            away_from_home: false,
            panel_sample: None,
            shown: Vec::new(),
            asked_chat: None,
            deep: HashSet::new(),
            chat_files: Vec::new(),
            asked_artifact: None,
            #[cfg(test)]
            rename_saves: Vec::new(),
            wakes: Wakes::default(),
            surface,
            switcher,
            folded: HashSet::new(),
            left_on: [None, None],
            turn_models: HashMap::new(),
            pick: ChatPick::default(),
            unsent: None,
            ring: None,
            page: Page::Home,
            providers: None,
            settings: None,
            plugins: None,
            plugins_events: None,
            settings_events: None,
            save_gate: None,
            providers_look_only: false,
            unlock_watch: None,
            dock: None,
            side_chats: Default::default(),
            editor: None,
            close_confirmed: false,
            panel_watch: None,
            panel_saved: String::new(),
            panel_write: None,
            prompts,
            waiting_notices: HashMap::new(),
            checklist: None,
            code_index: None,
            agent_rail: None,
            agent_rail_events: None,
            sub_agents: None,
            sub_agents_events: None,
            runs: None,
            runs_events: None,
            palette: None,
            palette_events: None,
            home: Home::default(),
            saved: Saved::default(),
            activities: HashMap::new(),
            stopped: HashSet::new(),
            tick: None,
            ended: None,
            ended_count: 0,
            window: window.window_handle(),
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
            options,
        };
        if shell.options.sample {
            let project = sample::project();
            shell.rail.add_projects(vec![project.clone()]);
            shell.rail.set_chats(&project.root, sample::chats());
            if shell.options.home {
                shell.new_chat(&project.root, cx);
            } else if let Some(first) = sample::chats().first() {
                shell.open_chat(&first.id, cx);
            }
        } else {
            if let Some(root) = shell.options.project.clone() {
                shell.rail.add_projects(vec![project_at(&root)]);
            }
            shell.connect(cx);
        }
        shell.listen_to_browser(window, cx);
        crate::canvas_page::offer(cx);
        window.focus(&shell.focus, cx);
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            weak.update(cx, |shell, cx| {
                let may = shell.may_close(window, cx);
                if may {
                    shell.remember_now(window, cx);
                }
                may
            })
            .unwrap_or(true)
        });
        if shell.options.web {
            shell.toggle_web(window, cx);
        }
        if let Some(cycles) = shell.options.web_cycles {
            crate::web_cycles::run(cycles, window, cx);
        }
        if shell.memory_check.is_some() {
            MemoryCheck::schedule(window, cx);
        }
        shell
    }

    pub fn fold(&mut self, root: &str, cx: &mut Context<Self>) {
        self.rail.toggle(root);
        cx.notify();
    }

    pub fn fold_all(&mut self, open: bool, cx: &mut Context<Self>) {
        self.rail.set_all_open(open);
        cx.notify();
    }

    pub fn grow(&mut self, root: &str, cx: &mut Context<Self>) {
        self.rail.grow(root);
        cx.notify();
    }

    pub fn cycle_sort(&mut self, cx: &mut Context<Self>) {
        self.rail.sort = self.rail.sort.next();
        cx.notify();
    }

    /// The web page is a native view: it must be hidden, not just left out.
    pub fn show_web_page(&mut self, shown: bool, cx: &mut Context<Self>) {
        if let Some(web) = &self.web {
            web.update(cx, |web, cx| web.set_shown(shown, cx));
        }
    }

    pub fn toggle_web(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::crash_trace::note("open or close the web panel");
        self.web_shown = !self.web_shown;
        let shown = self.web_shown;
        if shown {
            if let Some(dock) = self.dock.clone() {
                dock.update(cx, |dock, cx| dock.hide(cx));
            }
        }
        match &self.web {
            Some(web) => web.update(cx, |web, cx| web.set_shown(shown, cx)),
            None => {
                let raw_menu = self.options.raw_menu;
                self.web = Some(cx.new(|cx| WebPanel::new(raw_menu, window, cx)));
            }
        }
        cx.notify();
    }

    /// The project of the open chat, else the first one listed.
    fn current_project(&self) -> Option<&Project> {
        let open = self
            .selected
            .as_ref()
            .and_then(|id| self.rail.find(id))
            .map(|(project, _)| project);
        open.or_else(|| self.rail.groups.first().map(|group| &group.project))
    }

    pub fn project_name(&self) -> Option<SharedString> {
        self.current_project().map(|project| project.name.clone().into())
    }

    pub fn project_root(&self) -> Option<String> {
        self.current_project()
            .map(|project| project.root.clone())
            .filter(|root| !root.is_empty())
    }

    /// What fills the sheet when no chat is open.
    pub fn empty_note(&self) -> &'static str {
        match self.engine {
            Engine::Starting => "Starting the engine…",
            Engine::Failed => "The engine did not start. Nothing can be read or sent.",
            Engine::Ready(_) | Engine::Sample => "No chat is open. Pick one, or start a new chat.",
        }
    }
}
