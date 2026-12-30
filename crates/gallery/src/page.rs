//! One page, two faces: the Library, and Images with its prompt box.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use aurora_models::Models;
use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::*;
use serde_json::json;

use crate::data::{self, Picture, Section};
use crate::make::{Job, Maker};
use crate::rows;
use crate::thumbs::{self, Shot, Shots};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Images,
    Library,
}

/// What the page asks of the window.
#[derive(Clone, Debug, PartialEq)]
pub enum GalleryEvent {
    /// No image provider is ready and the person asked to set one up.
    OpenProviders,
    /// Show the conversation a picture came from.
    OpenChat(String),
    /// Library only: put this picture in the Images page's prompt box.
    EditImage(PathBuf),
    /// Open a finished video in the person's video player. Only ever a video
    /// file (`Picture::playable`).
    PlayVideo(PathBuf),
    Visibility(String, bool),
}

/// The longest side a tile's small picture is decoded at.
const TILE_EDGE: u32 = 768;

pub struct GalleryPage {
    pub(crate) mode: Mode,
    pub(crate) models: Arc<Models>,
    pub(crate) pictures: Vec<Picture>,
    pub(crate) warnings: Vec<String>,
    pub(crate) loaded: bool,
    pub(crate) error: Option<String>,
    /// Why something a person asked for did not happen.
    pub(crate) failed: Option<String>,
    pub(crate) section: Section,
    pub(crate) query: Entity<ui::InputState>,
    pub(crate) shots: Shots,
    /// The picture open large, and its pixels once read.
    pub(crate) open: Option<String>,
    pub(crate) large: Option<(String, Shot)>,
    /// The tile the arrow keys are on.
    pub(crate) cursor: Option<String>,
    pub(crate) hovered_tile: Option<String>,
    /// Where every tile of the last draw sits, listed order.
    pub(crate) placed: Vec<(String, rows::Box_)>,
    /// Why nothing can be made or changed in this window.
    pub(crate) look_only: Option<SharedString>,
    pub(crate) maker: Maker,
    pub(crate) jobs: Vec<Job>,
    /// The video being asked about.
    pub(crate) checking: Option<String>,
    pub(crate) scroll: ScrollHandle,
    pub(crate) focus: FocusHandle,
    /// Drawn since the wall last read itself again, so it is on screen.
    drawn: bool,
    listing: u64,
    _subscriptions: Vec<Subscription>,
    _listener: Task<()>,
    _refresh: Task<()>,
}

/// How often the Images wall reads itself again (today's ten seconds).
const REREAD: std::time::Duration = std::time::Duration::from_secs(10); // theme-exempt: a re-read, not motion

impl EventEmitter<GalleryEvent> for GalleryPage {}

impl GalleryPage {
    pub fn new(
        models: Arc<Models>,
        mode: Mode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let query = cx.new(|cx| ui::InputState::new(window, cx).placeholder("Search gallery"));
        let typed = cx.subscribe(&query, |page: &mut Self, _, event: &ui::InputEvent, cx| {
            if matches!(event, ui::InputEvent::Change) {
                page.scroll.set_offset(Point::default());
                cx.notify();
            }
        });
        let mut subscriptions = vec![typed];
        let maker = Maker::new(window, cx, &mut subscriptions);
        let changes = models.subscribe();
        cx.spawn(async move |this, cx| {
            while changes.recv().await.is_ok() {
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        })
        .detach();
        // A turn that ends may have made pictures.
        let ended = models.host().events("agent_turn_complete");
        let listener = cx.spawn(async move |this, cx| {
            while ended.recv().await.is_ok() {
                if this.update(cx, |page, cx| page.read(cx)).is_err() {
                    break;
                }
            }
        });
        // The Images wall reads itself again while it is on screen, and when
        // the window comes back to the front. The Library does so only while a
        // video is still on its way (a turn or a check elsewhere may land it).
        let refresh = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(REREAD).await;
                let read = this.update(cx, |page: &mut Self, cx| {
                    if page.mode == Mode::Images || page.pictures.iter().any(Picture::waiting) {
                        page.read_if_seen(cx);
                    }
                });
                if read.is_err() {
                    break;
                }
            }
        });
        if mode == Mode::Images {
            subscriptions.push(cx.observe_window_activation(window, |page, window, cx| {
                if window.is_window_active() {
                    page.read_if_seen(cx);
                }
            }));
        }
        let mut page = Self {
            mode,
            models,
            pictures: Vec::new(),
            warnings: Vec::new(),
            loaded: false,
            error: None,
            failed: None,
            section: Section::All,
            query,
            shots: Shots::default(),
            open: None,
            large: None,
            cursor: None,
            hovered_tile: None,
            placed: Vec::new(),
            look_only: None,
            maker,
            jobs: Vec::new(),
            checking: None,
            scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
            _listener: listener,
            drawn: false,
            listing: 0,
            _refresh: refresh,
        };
        page.read(cx);
        if mode == Mode::Images {
            page.prepare_maker(cx);
        }
        page
    }

    /// The window refuses changes: offer none, and say why.
    pub fn set_look_only(&mut self, why: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.look_only = Some(why.into());
        cx.notify();
    }

    /// Read again, if the page was drawn since the last time.
    fn read_if_seen(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.drawn) {
            self.read(cx);
            // Drawn again only where it is shown, which marks it seen.
            cx.notify();
        }
    }

    /// Images and Library may both be mounted. Never let a pre-hide read
    /// restore an unblurred tile on either page.
    pub fn visibility(&mut self, id: &str, hidden: bool, cx: &mut Context<Self>) {
        if let Some(row) = self.pictures.iter_mut().find(|p| p.id() == id) {
            row.hidden = hidden;
            cx.notify();
        }
        self.read(cx);
    }

    pub fn read(&mut self, cx: &mut Context<Self>) {
        self.listing += 1;
        let listing = self.listing;
        let host = self.models.host();
        cx.spawn(async move |this, cx| {
            let answer = host
                .call("chat_gallery_list", json!({}))
                .await
                .and_then(data::read_list);
            let _ = this.update(cx, |page, cx| {
                if page.listing != listing { return; }
                page.loaded = true;
                match answer {
                    Ok((pictures, warnings)) => {
                        // A finished job gives way to its picture.
                        page.jobs.retain(|job| {
                            !job.made()
                                .is_some_and(|id| pictures.iter().any(|p| p.id() == id))
                        });
                        page.pictures = pictures;
                        page.warnings = warnings;
                        page.error = None;
                    }
                    Err(error) => page.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The pictures this page lists, after its section and search.
    pub fn listed(&self, cx: &App) -> Vec<&Picture> {
        let query = self.query.read(cx).value();
        self.pictures
            .iter()
            .filter(|p| match self.mode {
                Mode::Images => p.is_generated(),
                Mode::Library => self.section.holds(p) && data::matches(p, query.trim()),
            })
            .collect()
    }

    /// Reads a tile's small picture, once: the engine names the file, and it is
    /// decoded off the window's thread.
    pub(crate) fn ask_shot(&mut self, picture: &Picture, cx: &mut Context<Self>) {
        let id = picture.thumbnail_key();
        let hidden = picture.hidden;
        if self.shots.get(&id).is_some() || picture.video.is_some() {
            return;
        }
        self.shots.put(id.clone(), Shot::Asked);
        let host = self.models.host();
        let args = json!({ "threadId": picture.thread_id, "name": picture.name });
        cx.spawn(async move |this, cx| {
            let answer = host.call("chat_gallery_thumbnail", args).await;
            let shot = match answer.map(|path| path.as_str().map(PathBuf::from)) {
                Ok(Some(path)) => cx
                    .background_executor()
                    .spawn(async move { thumbs::decode_tile(&path, TILE_EDGE, hidden) })
                    .await
                    .map_or_else(Shot::Failed, Shot::Ready),
                Ok(None) => Shot::Failed("No small picture came back.".into()),
                Err(error) => Shot::Failed(error),
            };
            let _ = this.update(cx, |page, cx| {
                page.shots.put(id, shot);
                cx.notify();
            });
        })
        .detach();
    }

    /// Decoded small pictures held right now, and their bytes.
    pub fn held(&self) -> (usize, usize) {
        self.shots.held()
    }

    pub(crate) fn set_hidden(&mut self, id: &str, hidden: bool, cx: &mut Context<Self>) {
        self.change(id, "chat_gallery_set_hidden", Some(hidden), cx);
    }

    fn change(
        &mut self,
        id: &str,
        command: &'static str,
        hidden: Option<bool>,
        cx: &mut Context<Self>,
    ) {
        if self.look_only.is_some() {
            return;
        }
        let Some(picture) = self.pictures.iter().find(|p| p.id() == id) else {
            return;
        };
        let id = id.to_owned();
        let mut args = json!({ "threadId": picture.thread_id, "name": picture.name });
        if let Some(hidden) = hidden {
            args["hidden"] = hidden.into();
        }
        let host = self.models.host();
        self.failed = None;
        cx.spawn(async move |this, cx| {
            let done = host.call(command, args).await;
            let _ = this.update(cx, |page, cx| {
                match done {
                    Ok(_) => match hidden {
                        Some(hidden) => {
                            page.visibility(&id, hidden, cx);
                            cx.emit(GalleryEvent::Visibility(id, hidden));
                        }
                        None => page.read(cx),
                    },
                    Err(error) => page.failed = Some(format!("That did not happen: {error}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Deleting removes the file, so it always asks.
    pub(crate) fn ask_delete(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.look_only.is_some() {
            return;
        }
        let this = cx.entity().downgrade();
        let video = self
            .pictures
            .iter()
            .any(|p| p.id() == id && p.video.is_some());
        let kind = if video { "video" } else { "picture" };
        ui::confirm(
            window,
            cx,
            ui::Confirm {
                title: format!("Delete this {kind}?").into(),
                message: "It's removed from disk and from its chat's Canvas. The chat stays. This can't be undone.".into(),
                action: "Delete".into(),
                destructive: true,
            },
            move |_, cx| {
                let id = id.clone();
                let _ = this.update(cx, |page, cx| page.delete(&id, cx));
            },
        );
    }

    pub(crate) fn delete(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.open.as_deref() == Some(id) {
            self.open = None;
        }
        self.change(id, "chat_gallery_delete", None, cx);
    }

    /// The window's own save box, then a copy of the file.
    pub(crate) fn save_as(&mut self, path: &str, cx: &mut Context<Self>) {
        let source = PathBuf::from(path);
        let name = source
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "picture.png".into());
        let folder = std::env::var_os("USERPROFILE")
            .map(|home| Path::new(&home).join("Pictures"))
            .unwrap_or_default();
        let chosen = cx.prompt_for_new_path(&folder, Some(&name));
        self.failed = None;
        cx.spawn(async move |this, cx| {
            let target = match chosen.await {
                Ok(Ok(Some(target))) => target,
                Ok(Err(error)) => {
                    let _ = this.update(cx, |page, cx| {
                        page.failed = Some(format!("The save box could not open: {error}"));
                        cx.notify();
                    });
                    return;
                }
                _ => return,
            };
            let copied = cx
                .background_executor()
                .spawn(async move { std::fs::copy(source, target).map(drop) })
                .await;
            let _ = this.update(cx, |page, cx| {
                if let Err(error) = copied {
                    page.failed = Some(format!("The picture could not be saved: {error}"));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Puts a picture in the prompt box, here or in the Images page.
    pub(crate) fn edit_image(&mut self, path: &str, cx: &mut Context<Self>) {
        match self.mode {
            Mode::Images => {
                self.open = None;
                self.set_reference(PathBuf::from(path), cx);
            }
            Mode::Library => cx.emit(GalleryEvent::EditImage(PathBuf::from(path))),
        }
    }

    fn header(&self, cx: &mut Context<Self>) -> Div {
        let t = theme::get(cx);
        let (space, control) = (t.space, t.control.md);
        let name = match self.mode {
            Mode::Images => "Images",
            Mode::Library => "Library",
        };
        let mut head = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(space.s3)
            .child(
                div()
                    .flex_1()
                    .text_role(Role::Page, cx)
                    .child(name),
            );
        if self.mode == Mode::Library {
            head = head.child(ui::search(&self.query));
        }
        // Images has no button: its wall reads itself again (`ImagesPage.tsx`).
        if self.mode == Mode::Library {
            head = head.child(
                ui::icon_button("gallery-refresh", ui::Name::Retry, "Refresh", control, cx)
                    .on_click(cx.listener(|page, _, _, cx| page.read(cx))),
            );
        }
        let mut out = div().flex().flex_col().gap(space.s3).child(head);
        if self.mode == Mode::Library {
            let chosen = Section::ALL
                .iter()
                .find(|s| s.0 == self.section)
                .map_or("all", |s| s.1);
            let this = cx.entity().downgrade();
            out = out.child(
                div().flex().child(
                    ui::segmented(
                        "gallery-section",
                        "Gallery filter",
                        Section::ALL.map(|s| (s.1, s.2)),
                        chosen,
                    )
                    .on_change(move |next, _, cx| {
                        let next = next.to_string();
                        let _ = this.update(cx, |page, cx| {
                            if let Some(s) = Section::ALL.iter().find(|s| s.1 == next) {
                                page.section = s.0;
                                page.scroll.set_offset(Point::default());
                                cx.notify();
                            }
                        });
                    }),
                ),
            );
        }
        out
    }
}

impl Render for GalleryPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.drawn = true;
        let header = self.header(cx);
        let prompt = (self.mode == Mode::Images).then(|| self.prompt_box(window, cx));
        let t = theme::get(cx);
        let (space, color) = (t.space, t.color);
        // Everything sits in one centred column, shared with the wall.
        let mut top = div()
            .w_full()
            .max_w(theme::WALL_WIDTH + space.s6 * 2.0)
            .flex()
            .flex_col()
            .gap(space.s3)
            .px(space.s6)
            .py(space.s3)
            .child(header)
            .children(prompt.map(|prompt| div().flex().justify_center().child(prompt)));
        if let Some(error) = self.error.clone() {
            top = top.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(space.s2)
                    .child(div().w_full().min_w_0().child(ui::inline_error(error, cx)))
                    .child(
                        div().flex().child(
                            ui::button(
                                "gallery-again",
                                "Try again",
                                ui::ButtonKind::Secondary,
                                cx,
                            )
                            .on_click(cx.listener(|page, _, _, cx| page.read(cx))),
                        ),
                    ),
            );
        }
        if let Some(failed) = self.failed.clone() {
            top = top.child(div().w_full().min_w_0().child(ui::inline_error(failed, cx)));
        }
        if !self.warnings.is_empty() {
            let count = self.warnings.len();
            let noun = if count == 1 { "issue" } else { "issues" };
            let all = self.warnings.join("\n");
            top = top.child(
                div()
                    .id("gallery-warnings")
                    .text_role(Role::Help, cx)
                    .text_color(color.warning)
                    .tooltip(ui::tooltip(all))
                    .child(format!("{count} media {noun}")),
            );
        }
        let wall = self.wall(window, cx);
        let viewer = self.viewer(window, cx);
        let why = self.look_only.clone();
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::keys))
            .bg(color.conversation)
            // The window puts this page in a rounded sheet, which does not clip its corners.
            .rounded(theme::get(cx).radius.lg)
            .text_color(color.text)
            .text_role(Role::Name, cx)
            // The first thing in that sheet, inside its hairline.
            .children(why.map(|why| {
                ui::band(why, cx)
                    .rounded_t(theme::get(cx).radius.lg - theme::stroke::HAIRLINE)
            }))
            .child(div().flex_none().w_full().flex().justify_center().child(top))
            .child(wall)
            .children(viewer)
    }
}
