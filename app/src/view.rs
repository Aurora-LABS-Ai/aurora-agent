//! The window's layout: title bar, icon rail, then the page.

use aurora_panels::{
    chips::{BackgroundRuns, CodeIndex},
    resize_edge, Kind, Tab,
};
use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use chrono::Utc;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::Sizable as _;
use gpui_kit::{
    div, prelude::FluentBuilder as _, AnyElement, App, Context, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window,
};

use crate::{
    command::{CommandCenter, Dismiss, NewChat, NewPanelTab},
    icon_rail::icon_rail,
    pages::Page,
    rail::View,
    saved::LiveStatus,
    shell::Shell,
    sidebar::{sidebar, Sidebar},
    titlebar::{titlebar, window_title},
};

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.first_frame) {
            let started = self.started;
            window.on_next_frame(move |_, _| {
                println!("first frame after {} ms", started.elapsed().as_millis());
            });
        }
        if let Some(frames) = &mut self.frames {
            frames.tick(window, cx);
        }
        if let Some((models, host)) = self.picker_to_join.take() {
            self.ring = self.composer.update(cx, |composer, cx| {
                composer.set_models(models.clone(), host.clone(), window, cx);
                composer.context_ring(models, host, cx)
            });
            self.show_pick(cx);
        }
        if let Some((chat, text)) = self.unsent.take() {
            let open = self.selected.as_ref() == Some(&chat);
            self.composer.update(cx, |composer, cx| {
                // The words, pills and pictures go back to the chat they came
                // from, shown or not.
                if !composer.send_failed(&chat, window, cx) && open {
                    composer.set_text(&text, window, cx);
                }
            });
        }
        // `--command-center`: once there is a list to show in it.
        if self.options.command_center && self.selected.is_some() {
            self.options.command_center = false;
            self.toggle_palette(window, cx);
        }
        if self.options.page.is_some() {
            self.open_asked_page(window, cx);
        }
        self.make_panel(window, cx);
        self.follow_chat_in_panel(window, cx);
        self.follow_sub_agents(window, cx);
        self.follow_chat_in_composer(window, cx);
        if let Some(tab) = self.asked_artifact.take() {
            self.open_tab_in_panel(tab, window, cx);
        }

        // Aurora Chat has no project to name.
        let project_name = self.project_name().filter(|_| !self.chat_surface());
        window.set_window_title(&window_title(self.surface.name(), project_name.as_deref()));
        if self.page != Page::Home || !self.at_home() {
            self.home.mark = None;
        }
        let page = match self.page {
            Page::Home => self.home(window, cx),
            Page::Images => self.sheet_only(self.images.clone(), cx),
            Page::Library => self.sheet_only(self.library.clone(), cx),
            Page::Providers => self.sheet_only(self.providers.clone(), cx),
            Page::Plugins => bare(self.plugins.clone()),
            Page::Settings => bare(self.settings.clone()),
        };
        self.remember_layout(cx);
        let strip = icon_rail(
            self.chats_open,
            self.page,
            self.chat_surface(),
            self.agent_rail.clone(),
            self.account_shown(cx),
            cx,
        );
        let t = theme::get(cx);

        let (rail_color, text_color, font) = (t.color.rail, t.color.text, t.ui_font.clone());

        ui::quiet_after_press(div())
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(rail_color)
            .text_color(text_color)
            .font_family(font)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &CommandCenter, window, cx| {
                this.toggle_palette(window, cx)
            }))
            .on_action(cx.listener(|this, _: &Dismiss, window, cx| {
                if !this.dismiss(window, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &NewChat, _, cx| this.new_chat_here(cx)))
            .on_action(cx.listener(|this, _: &NewPanelTab, window, cx| {
                this.open_tab_in_panel(Tab::panel(Kind::New), window, cx);
            }))
            .child(titlebar(self.surface.name(), project_name, window, cx))
            .child(div().flex().flex_1().min_h_0().child(strip).child(page))
            .children(self.palette.clone().map(|palette| {
                let shell = cx.weak_entity();
                ui::floating("command-center", move |window, cx| {
                    if let Err(error) =
                        shell.update(cx, |shell, cx| shell.close_palette(window, cx))
                    {
                        eprintln!("the command center could not be closed: {error}");
                    }
                })
                .absolute()
                .inset_0()
                .child(palette)
            }))
    }
}

/// The least the conversation is left with while the panels can give way
/// (`CENTER_MIN_PX` of `AgentShell.tsx`).
const CENTER_MIN: gpui_kit::Pixels = gpui_kit::px(480.0); // theme-exempt: a layout rule of today's shell

/// The chat list's edge, dragged to size it.
fn rail_edge(cx: &mut Context<Shell>) -> impl IntoElement {
    let shell = cx.weak_entity();
    ui::drag_edge::<Shell>(
        "rail-edge",
        ui::CardSide::Right,
        move |left, _, cx| {
            let width = left - theme::ICON_RAIL_WIDTH;
            let width = width.max(theme::RAIL_MIN_WIDTH).min(theme::RAIL_MAX_WIDTH);
            // Only a window that is closing has no shell left to size.
            let _ = shell.update(cx, |shell, cx| {
                shell.rail_width = Some(f32::from(width));
                cx.notify();
            });
        },
        cx,
    )
}

/// A page that draws its own list and sheet.
fn bare<V: Render>(page: Option<gpui_kit::Entity<V>>) -> AnyElement {
    div()
        .flex_1()
        .min_w_0()
        .h_full()
        .children(page)
        .into_any_element()
}

impl Shell {
    /// A page of its own in the rounded sheet.
    fn sheet_only<V: Render>(
        &self,
        page: Option<gpui_kit::Entity<V>>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = theme::get(cx);
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .p(t.space.s2)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .rounded(t.radius.lg)
                    .border(theme::stroke::HAIRLINE)
                    .border_color(t.color.border)
                    .bg(t.color.conversation)
                    .overflow_hidden()
                    .children(page),
            )
            .into_any_element()
    }

    /// The chat list, the conversation and the open side panel.
    fn home(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let width = window.viewport_size().width;
        let dock = self.dock.clone().filter(|dock| dock.read(cx).is_open());
        let expanded = dock.as_ref().is_some_and(|dock| dock.read(cx).expanded());
        // The conversation keeps its room, as today (`AgentShell.tsx`): the
        // chat list and the panel give way first, down to their own smallest.
        let room = width - theme::ICON_RAIL_WIDTH - CENTER_MIN;
        let mut rail_width = self
            .rail_width
            .map_or(width * theme::RAIL_SHARE, gpui_kit::px)
            .max(theme::RAIL_MIN_WIDTH)
            .min(theme::RAIL_MAX_WIDTH);
        if dock.is_some() {
            let dock_least = width * theme::DOCK_MIN_SHARE;
            rail_width = rail_width.min((room - dock_least).max(theme::RAIL_MIN_WIDTH));
        }
        let beside_chats = if self.chats_open { rail_width } else { width * 0. };
        let dock_width = dock.as_ref().map(|dock| {
            (width * dock.read(cx).shown_share())
                .min((room - beside_chats).max(width * theme::DOCK_MIN_SHARE))
        });
        self.home.height = window.viewport_size().height;
        self.home.width = width - theme::ICON_RAIL_WIDTH - beside_chats
            - dock_width.unwrap_or(width * 0.);
        let chat_list = self.chats_open.then(|| {
            let query = self.search.read(cx).value();
            let rows = if self.chat_surface() {
                self.aurora_rows(&query)
            } else {
                self.rail.rows(&View {
                    query: &query,
                    selected: self.selected.as_deref(),
                    running: &self.running,
                    unseen: &self.unseen,
                    pinned: &self.pinned,
                    now: Utc::now(),
                })
            };
            sidebar(
                Sidebar {
                    width: rail_width,
                    rows,
                    sort: self.rail.sort,
                    any_open: self.rail.any_open(),
                    ready: self.engine.link().is_some(),
                    search: &self.search,
                    scroll: &self.chat_scroll,
                    hovered: self.hovered_row.clone(),
                    renaming: self
                        .renaming
                        .as_ref()
                        .map(|r| (r.id.clone(), r.input.clone())),
                    projects: self
                        .rail
                        .groups
                        .iter()
                        .map(|g| (g.project.root.clone(), g.project.name.clone()))
                        .collect(),
                    switcher: self.switcher.clone(),
                    chat: self.chat_surface(),
                },
                cx,
            )
            .into_any_element()
        });
        let conversation = self.conversation(cx);
        let space = theme::get(cx).space;

        let list_edge = (chat_list.is_some() && !expanded).then(|| rail_edge(cx));
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .children(chat_list.filter(|_| !expanded))
            .children(list_edge)
            .when(!expanded, |row| {
                row.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .p(space.s2)
                        .child(conversation),
                )
            })
            .when_some(dock.zip(dock_width), |row, (dock, dock_width)| {
                row.when(!expanded, |row| row.child(resize_edge(&dock, width, cx)))
                    .child(
                        div()
                            .flex_none()
                            .w(dock_width)
                            .when(expanded, |panel| panel.flex_1())
                            .h_full()
                            .min_h_0()
                            // As a column the panel is exactly this wide: a
                            // long row inside it cannot widen it off the
                            // window's edge.
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .overflow_hidden()
                            .child(dock),
                    )
            })
            .when_some(
                self.web.clone().filter(|_| self.web_shown),
                |row, web| {
                    row.child(
                        div()
                            .flex_none()
                            .w(width * theme::DOCK_SHARE)
                            .h_full()
                            .min_h_0()
                            .child(web),
                    )
                },
            )
            .into_any_element()
    }

    fn conversation(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let buttons = self.header_buttons(cx);
        let banner = self.banner(cx);
        let note = self.empty_note();
        let at_home = self.at_home();
        // What waits on the person sits right over the message box.
        let mut above_box: Vec<AnyElement> = banner.into_iter().collect();
        // A long card scrolls in the room left over: the message box under
        // it is never pushed off the window.
        above_box.push(
            ui::with_scroll_bars(
                "prompts-bar",
                div()
                    .id("prompts-room")
                    .flex()
                    .flex_col()
                    .items_center()
                    .w_full()
                    .min_h_0()
                    .flex_shrink(1.0)
                    .overflow_y_scroll()
                    .track_scroll(&self.home.prompts_scroll)
                    .child(self.prompts.clone()),
                &self.home.prompts_scroll,
            )
            .w_full()
            .flex_shrink(1.0)
            .into_any_element(),
        );
        above_box.extend(self.why_not_send(cx).map(|why| {
            let t = theme::get(cx);
            div()
                .w_full()
                .max_w(theme::COLUMN_WIDTH)
                .px(t.space.s2)
                .text_role(Role::Help, cx)
                .text_color(t.color.text_muted)
                .child(why)
                .into_any_element()
        }));
        let (body, footer) = if at_home {
            // Home has no line of its own there: only the runs, when it has any.
            let runs = self.runs_under_box(cx).map(|_| self.line_under_box(None, None, cx));
            (self.home_column(above_box, runs, cx), None)
        } else {
            (self.chat_body(note, cx), Some(above_box))
        };
        let t = theme::get(cx);
        let (space, radius, color) = (t.space, t.radius, t.color);
        let control = t.control.md;
        // Home has no title over it. While the turn runs, "Title" live status
        // says what it is doing in the title's place.
        let narrated = self.live_line(LiveStatus::Title, cx);
        let under_box = self.live_line(LiveStatus::Composer, cx);
        // Otherwise the line under the box is today's (`ComposerRail.tsx`).
        let disclaimer = under_box.is_none().then(|| {
            if self.chat_surface() {
                "AI can make mistakes. Check anything that matters."
            } else {
                "AI can make mistakes. Review generated code."
            }
        });
        let running = self
            .selected
            .as_ref()
            .is_some_and(|id| self.running.contains_key(id));
        let title: SharedString = match &narrated {
            Some(line) => line.clone().into(),
            None if at_home => Default::default(),
            None => self.title.clone(),
        };
        let ended = self.ended_chip(cx);
        let code_index = self.code_index.clone().filter(|index| index.read(cx).is_shown());
        let under = footer.is_some().then(|| self.line_under_box(under_box, disclaimer, cx));

        div()
            .debug_selector(|| "conversation-card".into())
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .rounded(radius.lg)
            .border(theme::stroke::HAIRLINE)
            .border_color(color.border)
            .bg(color.conversation)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(space.s2)
                    .p(space.s2)
                    .rounded_t(radius.lg)
                    // The only way back to a folded chat list that can be seen.
                    .when(!self.chats_open, |header| {
                        header.child(
                            div()
                                .flex_none()
                                .debug_selector(|| "open-rail".into())
                                .child(
                                    ui::icon_button(
                                        "open-rail",
                                        ui::Name::PanelLeft,
                                        "Open rail",
                                        control,
                                        cx,
                                    )
                                    .on_click(
                                        cx.listener(|shell, _, _, cx| shell.toggle_chats(cx)),
                                    ),
                                ),
                        )
                    })
                    .when(running && narrated.is_some(), |header| {
                        header.child(div().pl(space.s2).child(Spinner::new().small().color(color.accent)))
                    })
                    .child(
                        div()
                            .id("chat-title")
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .px(space.s2)
                            .text_role(Role::Strong, cx)
                            // A cut name is read here.
                            .when(!title.is_empty(), |line| {
                                line.tooltip(ui::tooltip(title.clone()))
                            })
                            .child(title),
                    )
                    .children(ended)
                    .when(!at_home, |header| {
                        header
                            .children(self.checklist.clone())
                            .children(self.sub_agents.clone())
                            .children(self.ring.clone())
                    })
                    // It is about the project, so it is there in an empty chat too.
                    .when_some(code_index, |header, index| {
                        header.relative().child(CodeIndex::measure_header(&index)).child(index)
                    })
                    .children(buttons),
            )
            .child(body)
            .children(footer.map(|above_box| {
                div()
                    .flex()
                    .flex_col()
                    // Shrinks only when a card above the box is taller than
                    // the room.
                    .min_h_0()
                    .items_center()
                    .gap(space.s2)
                    .p(space.s3)
                    .children(above_box)
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .flex_col()
                            .items_center()
                            .w_full()
                            .debug_selector(|| "message-box".into())
                            .child(self.composer.clone()),
                    )
                    .children(under)
            }))
            .into_any_element()
    }

    /// The project's background runs, when there are any. Aurora Chat starts
    /// none, so it lists none.
    fn runs_under_box(&self, cx: &App) -> Option<Entity<BackgroundRuns>> {
        let runs = self.runs.clone().filter(|_| !self.chat_surface())?;
        runs.read(cx).counts().is_some().then_some(runs)
    }

    /// The strip under the message box (`ComposerRail.tsx`): what the turn is
    /// doing, else the disclaimer, and the background runs at its right end. Its
    /// height never changes and the words keep the middle, so nothing moves when
    /// a run starts.
    fn line_under_box(
        &self,
        live: Option<String>,
        disclaimer: Option<&'static str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let runs = self.runs_under_box(cx);
        let t = theme::get(cx);
        let (space, color) = (t.space, t.color);
        let clear = t.control.xl.height * 2.;
        div()
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .w_full()
            .max_w(theme::COLUMN_WIDTH)
            .min_h(t.control.sm.height)
            .debug_selector(|| "under-box".into())
            .children(live.map(|line| {
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .pl(space.s2)
                    .pr(clear)
                    .text_role(Role::Name, cx)
                    .text_color(color.text_muted)
                    .child(line)
            }))
            .children(disclaimer.map(|words| {
                div().flex().flex_1().justify_center().min_w_0().px(clear).child(
                    div()
                        .min_w_0()
                        .truncate()
                        .debug_selector(|| "disclaimer".into())
                        .text_role(Role::Quiet, cx)
                        .text_color(color.text_subtle)
                        .child(words),
                )
            }))
            .children(runs.map(|runs| {
                div()
                    .absolute()
                    .right_0()
                    .top_0()
                    .bottom_0()
                    .flex()
                    .items_center()
                    .child(runs)
            }))
            .into_any_element()
    }

    /// The transcript, or why there is none.
    fn chat_body(&self, note: &'static str, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::get(cx);
        div()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .map(|area| {
                if self.selected.is_none() {
                    area.flex()
                        .items_center()
                        .justify_center()
                        .text_role(Role::Help, cx)
                        .text_color(t.color.text_muted)
                        .child(note)
                } else {
                    area.child(self.transcript.clone())
                }
            })
            .into_any_element()
    }

    /// Only what works now is shown. The web panel is a trial and is offered
    /// only when the window was started with `--web`.
    fn header_buttons(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let size = theme::get(cx).control.md;
        let mut buttons = Vec::new();
        // The chat list's pencil, where it can always be reached. Not over an
        // empty new chat, where it would have nothing to do.
        if self.selected.is_some() && !self.at_home() {
            buttons.push(
                div()
                    .flex_none()
                    .debug_selector(|| "header-new-chat".into())
                    .child(
                        ui::icon_button("header-new-chat", ui::Name::Pencil, "New chat", size, cx)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.new_chat_here(cx);
                                this.composer.update(cx, |composer, cx| composer.focus(window, cx));
                            })),
                    )
                    .into_any_element(),
            );
        }
        if self.offers_mini() {
            buttons.push(
                div()
                    .flex_none()
                    .debug_selector(|| "open-mini".into())
                    .child(
                        ui::icon_button("open-mini", ui::Name::Mini, "Open Mini", size, cx)
                            .on_click(cx.listener(|this, _, window, cx| this.open_mini(window, cx))),
                    )
                    .into_any_element(),
            );
        }
        if self.options.web {
            let label = if self.web_shown {
                "Close the web panel"
            } else {
                "Open the web panel"
            };
            buttons.push(
                ui::icon_button("web-toggle", ui::Name::Browser, label, size, cx)
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_web(window, cx)))
                    .into_any_element(),
            );
        }
        if self.panel_possible() {
            let open = self.dock.as_ref().is_some_and(|dock| dock.read(cx).is_open());
            let label = if open {
                "Close the side panel"
            } else {
                "Open the side panel"
            };
            buttons.push(
                ui::icon_button("panel-toggle", ui::Name::PanelRight, label, size, cx)
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_panel(window, cx)))
                    .into_any_element(),
            );
        }
        buttons
    }

    fn banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (chat, error) = self.error.clone()?;
        if chat.is_some() && chat != self.selected {
            return None;
        }
        let t = theme::get(cx);
        let color = t.color;
        Some(
            div()
                .flex()
                .flex_none()
                .gap(t.space.s2)
                .w_full()
                .max_w(theme::COLUMN_WIDTH)
                .p(t.space.s2)
                .rounded(t.radius.md)
                .border(theme::stroke::HAIRLINE)
                .border_color(color.removed_line)
                .bg(color.removed_soft)
                .text_role(Role::Help, cx)
                .child(div().flex_1().min_w_0().child(error))
                .child(
                    div()
                        .id("dismiss-error")
                        .flex_none()
                        .text_color(color.text_muted)
                        .hover(move |style| style.text_color(color.text))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.error = None;
                            cx.notify();
                        }))
                        .child("Dismiss"),
                )
                .into_any_element(),
        )
    }
}
