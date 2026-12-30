//! The Images page's prompt box, and the pictures on their way
//! (`ImagePromptBox.tsx`, `useAgentImagesStore.ts`).

use std::collections::HashMap;
use std::path::PathBuf;

use aurora_models::images::{ImageModel, ImageProvider};
use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use aurora_ui::brand::{self, AvatarSize};
use base64::Engine as _;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::{Side, Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use aurora_ui::menu::DropdownMenu as _;
use serde_json::{json, Value};

use crate::page::{GalleryEvent, GalleryPage};
use crate::rows;

pub const PROMPT_LIMIT: usize = 4_000;
/// Lines before the words scroll inside the box (today's 220 px).
const PROMPT_ROWS: usize = 10;
const COUNTER_FROM: usize = 3_600;

/// A choice that opens a list, built exactly as the chat box builds its model
/// button (`ModelPicker`), so the two boxes are one family.
fn chip(
    id: &'static str,
    logo: Option<&ImageProvider>,
    label: String,
    cx: &App,
) -> gpui_kit::component::button::Button {
    let button = match logo {
        None => ui::button(id, label, ui::ButtonKind::Ghost, cx),
        Some(provider) => {
            // The Kit writes its label before anything else, and the logo
            // stands before the name: so both are a child, and the gap the
            // empty label leaves is taken back.
            ui::button(id, "", ui::ButtonKind::Ghost, cx)
                .accessibility_label(label.clone())
                .child(
                    named(
                        "image-model-chosen",
                        brand::avatar(who(provider), AvatarSize::Inline, cx),
                        label,
                        cx,
                    )
                    .ml_neg_2(),
                )
        }
    };
    button.child(ui::icon(ui::Name::ChevronDown).size(theme::icon::SM))
}

fn who(provider: &ImageProvider) -> brand::Who<'_> {
    brand::Who {
        id: &provider.id,
        name: &provider.name,
        nickname: "",
        base_url: &provider.base_url,
    }
}

/// A provider's logo and a model's name.
fn named(id: impl Into<SharedString>, logo: Div, name: String, cx: &App) -> Div {
    let id: SharedString = id.into();
    let (of_logo, of_name) = (id.clone(), id);
    div()
        .flex()
        .items_center()
        .gap(theme::get(cx).space.s2)
        .min_w_0()
        .child(
            logo.debug_selector(move || format!("{of_logo}-mark")),
        )
        .child(
            div()
                .debug_selector(move || format!("{of_name}-name"))
                .min_w_0()
                .truncate()
                .child(name),
        )
}

pub(crate) struct Maker {
    pub prompt: Entity<ui::TextareaState>,
    /// The chosen model (`providerId:modelKey`), and each model's size.
    model: Option<String>,
    sizes: HashMap<String, String>,
    /// A picture to change instead of making a new one.
    reference: Option<PathBuf>,
    note: Option<String>,
    /// The box asks for the change to a picture, not for a new one.
    asks_for_change: bool,
    /// A model is ready to make pictures.
    pub ready: bool,
    next_job: usize,
}

impl Maker {
    pub fn new(
        window: &mut Window,
        cx: &mut Context<GalleryPage>,
        subscriptions: &mut Vec<Subscription>,
    ) -> Self {
        let prompt = cx.new(|cx| {
            ui::TextareaState::new(window, cx)
                .auto_grow(1, PROMPT_ROWS)
                .submit_on_enter(true)
                .placeholder("Describe a new image")
        });
        subscriptions.push(cx.subscribe_in(
            &prompt,
            window,
            |page, _, event: &ui::InputEvent, window, cx| match event {
                ui::InputEvent::PressEnter { shift: false, .. } => page.make(window, cx),
                ui::InputEvent::Change => cx.notify(),
                _ => {}
            },
        ));
        Self {
            prompt,
            model: None,
            sizes: HashMap::new(),
            reference: None,
            note: None,
            asks_for_change: false,
            ready: false,
            next_job: 0,
        }
    }
}

enum State {
    Making,
    Failed(String),
    /// Made; its picture is in the next list read.
    Made(String),
}

pub(crate) struct Job {
    id: usize,
    prompt: String,
    caption: String,
    size: Option<String>,
    request: Value,
    thread: Option<String>,
    state: State,
}

impl Job {
    pub fn made(&self) -> Option<&str> {
        match &self.state {
            State::Made(id) => Some(id),
            _ => None,
        }
    }

    pub fn ratio(&self) -> f32 {
        self.size
            .as_deref()
            .and_then(|s| s.split_once('x'))
            .and_then(|(w, h)| Some(w.trim().parse::<f32>().ok()? / h.trim().parse::<f32>().ok()?))
            .filter(|r| r.is_finite() && *r > 0.0)
            .unwrap_or(1.0)
    }
}

impl GalleryPage {
    /// Every model a ready image provider offers.
    fn ready_models(&self) -> Vec<(ImageProvider, ImageModel)> {
        self.models.read(|s| {
            s.images
                .iter()
                .filter(|p| p.is_ready())
                .flat_map(|p| p.models.iter().map(move |m| (p.clone(), m.clone())))
                .collect()
        })
    }

    fn picked(&self) -> Option<(ImageProvider, ImageModel)> {
        let mut all = self.ready_models();
        let at = all
            .iter()
            .position(|(_, m)| Some(&m.id) == self.maker.model.as_ref())
            .unwrap_or(0);
        (at < all.len()).then(|| all.swap_remove(at))
    }

    fn size_of(&self, model: &ImageModel) -> Option<String> {
        let sizes = model.sizes.clone().unwrap_or_default();
        self.maker
            .sizes
            .get(&model.id)
            .filter(|s| sizes.contains(s))
            .cloned()
            .or_else(|| model.default_size.clone())
            .or_else(|| sizes.first().cloned())
    }

    /// Why the Make button cannot be pressed, when there is something to say.
    fn blocked(&self, typed: &str) -> Option<String> {
        let (provider, model) = self.picked()?;
        if typed.chars().count() > PROMPT_LIMIT {
            return Some("Shorten the prompt to 4,000 characters.".into());
        }
        if self.maker.reference.is_some() && !provider.can_edit_with(&model) {
            let label = model.label.clone().unwrap_or(model.model_key.clone());
            return Some(format!(
                "{label} cannot edit pictures. Pick another model, or remove the picture to make a new one."
            ));
        }
        None
    }

    /// Asks for one picture. It costs money, so only a person's press gets here.
    pub fn make(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.look_only.is_some() {
            return;
        }
        let typed = self.maker.prompt.read(cx).value().trim().to_string();
        if typed.is_empty() || self.blocked(&typed).is_some() {
            return;
        }
        let Some((provider, model)) = self.picked() else {
            return;
        };
        let size = self.size_of(&model);
        let reference = self.maker.reference.take();
        self.maker.note = None;
        self.maker
            .prompt
            .update(cx, |input, cx| input.set_value("", window, cx));
        let id = self.maker.next_job;
        self.maker.next_job += 1;
        let request = json!({
            "prompt": typed, "provider": provider, "model": model.model_key,
            "size": size, "modelSelection": format!("{}:{}", provider.id, model.model_key),
        });
        self.jobs.insert(
            0,
            Job {
                id,
                caption: format!("{} · {}",
                    model.label.as_deref().unwrap_or(&model.model_key),
                    typed.split_whitespace().collect::<Vec<_>>().join(" ")),
                prompt: typed,
                size,
                request,
                thread: None,
                state: State::Making,
            },
        );
        self.run(id, reference, false, cx);
        cx.notify();
    }

    /// A chat for the picture, then the picture.
    fn run(&mut self, id: usize, reference: Option<PathBuf>, retry: bool, cx: &mut Context<Self>) {
        let Some(job) = self.jobs.iter().find(|j| j.id == id) else {
            return;
        };
        let (mut request, thread, title) = (
            job.request.clone(),
            job.thread.clone(),
            job.prompt.chars().take(60).collect::<String>(),
        );
        let retry = retry && thread.is_some();
        let host = self.models.host();
        cx.spawn(async move |this, cx| {
            // The reference goes into the message, the way a chat sends it.
            if let Some(path) = reference {
                let read = cx
                    .background_executor()
                    .spawn(async move { marker(&path) })
                    .await;
                match read {
                    Ok(marker) => {
                        let prompt = request["prompt"].as_str().unwrap_or_default();
                        request["prompt"] = format!("{prompt}\n\n{marker}").into();
                    }
                    Err(error) => {
                        let _ = this.update(cx, |page, cx| page.settle(id, Err(error), cx));
                        return;
                    }
                }
            }
            let thread = match thread {
                Some(thread) => Ok(thread),
                None => host
                    .call(
                        "thread_create",
                        json!({ "title": title, "workspaceRoot": null, "surface": "chat",
                            "deepResearch": false, "model": null, "executionMode": null }),
                    )
                    .await
                    .and_then(|made| {
                        made["id"]
                            .as_str()
                            .map(str::to_string)
                            .ok_or_else(|| "No conversation was made for the picture.".into())
                    }),
            };
            let thread = match thread {
                Ok(thread) => thread,
                Err(error) => {
                    let _ = this.update(cx, |page, cx| page.settle(id, Err(error), cx));
                    return;
                }
            };
            request["threadId"] = thread.clone().into();
            request["retry"] = retry.into();
            // Kept so a retry sends the same message in the same chat.
            let kept = request.clone();
            let _ = this.update(cx, |page, _| {
                if let Some(job) = page.jobs.iter_mut().find(|j| j.id == id) {
                    job.thread = Some(thread.clone());
                    job.request = kept;
                }
            });
            let made = host
                .call("image_direct_generate", json!({ "request": request }))
                .await
                .and_then(|made| {
                    made["asset"]
                        .as_str()
                        .map(|asset| format!("{thread}/{asset}"))
                        .ok_or_else(|| "The picture was not returned.".into())
                });
            let _ = this.update(cx, |page, cx| page.settle(id, made, cx));
        })
        .detach();
    }

    fn settle(&mut self, id: usize, made: Result<String, String>, cx: &mut Context<Self>) {
        let done = made.is_ok();
        if let Some(job) = self.jobs.iter_mut().find(|j| j.id == id) {
            job.state = match made {
                Ok(picture) => State::Made(picture),
                Err(error) => State::Failed(error),
            };
        }
        if done {
            self.read(cx);
        }
        cx.notify();
    }

    /// Where each job stands: `None` while being made.
    pub fn job_errors(&self) -> Vec<Option<String>> {
        self.jobs
            .iter()
            .map(|j| match &j.state {
                State::Failed(error) => Some(error.clone()),
                _ => None,
            })
            .collect()
    }

    fn choose_reference(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Add a picture to edit".into()),
        });
        cx.spawn(async move |this, cx| {
            let answer = chosen.await;
            let _ = this.update(cx, |page, cx| match answer {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.into_iter().next() {
                        page.set_reference(path, cx);
                    }
                }
                Ok(Ok(None)) | Err(_) => {}
                Ok(Err(error)) => {
                    page.maker.note = Some(format!("The file picker could not open: {error}"));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn set_reference(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if media_type(&path).is_some() {
            self.maker.reference = Some(path);
            self.maker.note = None;
        } else {
            self.maker.note = Some("Choose a picture: PNG, JPEG, WebP or GIF.".into());
        }
        cx.notify();
    }

    /// The model as a chip; its list groups by provider and marks with a
    /// pencil the models that can change a picture.
    fn model_chip(
        &self,
        models: &[(ImageProvider, ImageModel)],
        model: &ImageModel,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = |m: &ImageModel| m.label.clone().unwrap_or_else(|| m.model_key.clone());
        let several = models.iter().any(|(p, _)| p.id != models[0].0.id);
        let rows: Vec<(ImageProvider, String, String, bool)> = models
            .iter()
            .map(|(p, m)| (p.clone(), m.id.clone(), name(m), p.can_edit_with(m)))
            .collect();
        let chosen = model.id.clone();
        let chosen_provider = models
            .iter()
            .find(|(_, m)| m.id == model.id)
            .map(|(p, _)| p);
        let page = cx.entity().downgrade();
        chip("image-model", chosen_provider, name(model), cx)
            .dropdown_menu(move |mut menu, _, _| {
                let mut group = "";
                for (at, (provider, id, label, edits)) in rows.iter().enumerate() {
                    if several && group != provider.name {
                        group = &provider.name;
                        menu = menu.label(provider.name.clone());
                    }
                    let (provider, words, edits) = (provider.clone(), label.clone(), *edits);
                    let item = ui::menu::PopupMenuItem::element(move |_, cx| {
                        let logo = brand::avatar(who(&provider), AvatarSize::Inline, cx);
                        let row = format!("image-model-{at}");
                        let t = theme::get(cx);
                        let (gap, subtle) = (t.space.s3, t.color.text_subtle);
                        div()
                            .flex()
                            .flex_1()
                            .items_center()
                            .justify_between()
                            .gap(gap)
                            .min_w_0()
                            .child(named(row, logo, words.clone(), cx))
                            .when(edits, |d| {
                                d.child(
                                    ui::icon(ui::Name::Pencil)
                                        .size(theme::icon::SM)
                                        .text_color(subtle),
                                )
                            })
                    })
                    .accessibility_label(label.clone())
                    .checked(*id == chosen);
                    let (page, id) = (page.clone(), id.clone());
                    menu = menu.item(item.on_click(move |_, _, cx| {
                        let _ = page.update(cx, |page, cx| page.choose_model(&id, cx));
                    }));
                }
                // The logo leads, the pencil closes; the one in use is ticked.
                menu.check_side(Side::Right)
                    .scrollable(true)
                    .max_h(theme::BLOCK_MAX_HEIGHT)
            })
            .into_any_element()
    }

    fn size_chip(&self, sizes: Vec<String>, now: String, cx: &mut Context<Self>) -> AnyElement {
        let page = cx.entity().downgrade();
        let label = now.clone();
        chip("image-size", None, label, cx)
            .dropdown_menu(move |mut menu, _, _| {
                for size in &sizes {
                    let (page, value) = (page.clone(), size.clone());
                    let item = ui::menu::item(size.clone()).checked(*size == now);
                    menu = menu.item(item.on_click(move |_, _, cx| {
                        let _ = page.update(cx, |page, cx| page.choose_size(&value, cx));
                    }));
                }
                menu
            })
            .into_any_element()
    }

    /// Chooses a size for the model in use, and remembers it for that model.
    pub fn choose_size(&mut self, size: &str, cx: &mut Context<Self>) {
        if let Some((_, model)) = self.picked() {
            self.maker.sizes.insert(model.id, size.to_string());
            self.remember(cx);
            cx.notify();
        }
    }

    /// The picture to edit: its thumbnail alone, the name as a tooltip, a small
    /// remove button on its corner.
    fn reference_thumb(&self, path: PathBuf, cx: &mut Context<Self>) -> AnyElement {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let t = theme::get(cx);
        let (color, space, radius) = (t.color, t.space, t.radius);
        let remove = div()
            .id("reference-remove")
            .debug_selector(|| "reference-remove".into())
            .absolute()
            .top(-theme::BOX_REMOVE_OUT)
            .right(-theme::BOX_REMOVE_OUT)
            .size(theme::BOX_REMOVE)
            .flex()
            .items_center()
            .justify_center()
            .rounded(radius.pill)
            .border(theme::stroke::HAIRLINE)
            .border_color(color.outline_strong)
            .bg(color.surface_elevated)
            .text_color(color.text_muted)
            .cursor_pointer()
            .hover(|s| s.bg(color.hover).text_color(color.text))
            .tab_index(0)
            .focus_visible(|s| s.border_color(color.focus))
            .tooltip(ui::tooltip("Remove the picture"))
            .child(ui::icon(ui::Name::Close).size(theme::icon::SM))
            .on_click(cx.listener(|page, _, _, cx| {
                page.maker.reference = None;
                page.maker.note = None;
                cx.notify();
            }));
        div()
            .relative()
            .flex_none()
            .size(theme::BOX_PICTURE)
            .mb(space.s2h)
            .child(
                div()
                    .id("reference-picture")
                    .debug_selector(|| "reference-picture".into())
                    .size_full()
                    .rounded(radius.md)
                    .overflow_hidden()
                    .border(theme::stroke::HAIRLINE)
                    .border_color(color.border)
                    .tooltip(ui::tooltip(name))
                    .child(img(path).size_full().rounded(radius.md).object_fit(ObjectFit::Cover)),
            )
            .child(remove)
            .into_any_element()
    }

    /// One surface, the chat box's own: the words bare, one row under them.
    pub(crate) fn prompt_box(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        // The words asked for follow the picture, however it was attached.
        let change = self.maker.reference.is_some();
        if change != self.maker.asks_for_change {
            self.maker.asks_for_change = change;
            let words = if change {
                "Describe the change"
            } else {
                "Describe a new image"
            };
            self.maker
                .prompt
                .update(cx, |input, cx| input.set_placeholder(words, window, cx));
        }
        let models = self.ready_models();
        let picked = self.picked();
        self.maker.ready = picked.is_some();
        let t = theme::get(cx);
        let (space, color, radius) = (t.space, t.color, t.radius);
        let md = t.control.md;
        let Some((provider, model)) = picked else {
            return div()
                .w_full()
                .max_w(theme::IMAGE_BOX_WIDTH)
                .flex()
                .flex_col()
                .items_start()
                .rounded(radius.composer)
                .border(theme::stroke::HAIRLINE)
                .gap(space.s2)
                .p(space.s4)
                .border_color(color.border)
                .bg(color.quiet)
                .child("No image provider is ready.")
                .child(
                    div()
                        .text_role(Role::Help, cx)
                        .text_color(color.text_muted)
                        .child("Add a provider and its key under Providers, and the prompt box appears here."),
                )
                .child(
                    ui::button(
                        "open-providers",
                        "Open provider settings",
                        ui::ButtonKind::Secondary,
                        cx,
                    )
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(GalleryEvent::OpenProviders))),
                )
                .into_any_element();
        };
        let typed = self.maker.prompt.read(cx).value().to_string();
        let length = typed.chars().count();
        let blocked = self.blocked(&typed);
        let can = self.look_only.is_none() && blocked.is_none() && !typed.trim().is_empty();
        let cannot_edit = self.maker.reference.is_some() && !provider.can_edit_with(&model);
        let sizes = model.sizes.clone().unwrap_or_default();
        let size_now = self.size_of(&model).unwrap_or_default();
        let model_chip = self.model_chip(&models, &model, cx);
        let size_chip = (sizes.len() > 1).then(|| self.size_chip(sizes, size_now, cx));
        let thumb = self
            .maker
            .reference
            .clone()
            .map(|path| self.reference_thumb(path, cx));
        let note = blocked.or_else(|| self.maker.note.clone());
        let send = aurora_composer::send_button(
            "make",
            if self.maker.reference.is_some() {
                "Edit the picture (Enter)"
            } else {
                "Make the picture (Enter)"
            },
            can,
            cx,
        )
        .debug_selector(|| "make".into())
        .on_click(cx.listener(|page, _, window, cx| page.make(window, cx)));
        let add = ui::icon_button("reference-add", ui::Name::Plus, "Add a picture to edit", md, cx)
            .on_click(cx.listener(|page, _, _, cx| page.choose_reference(cx)));
        let row = div()
            .flex()
            .items_center()
            .gap(space.s2)
            .mt(space.s2h)
            .child(add)
            .child(div().min_w_0().child(model_chip))
            .children(size_chip)
            .child(div().flex_1())
            .children((length >= COUNTER_FROM).then(|| {
                div()
                    .flex_none()
                    .text_role(Role::Quiet, cx)
                    .text_color(if length > PROMPT_LIMIT {
                        color.removed
                    } else {
                        color.text_subtle
                    })
                    .child(format!("{length} / {PROMPT_LIMIT}"))
            }))
            .child(send);
        // The chat box's own surface.
        aurora_composer::box_surface(cx)
            .w_full()
            .max_w(theme::IMAGE_BOX_WIDTH)
            .flex()
            .flex_col()
            .id("prompt-box")
            .debug_selector(|| "prompt-box".into())
            .px(space.s3)
            .pt(space.s3)
            .pb(space.s2h)
            .cursor_text()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|page, _, window, cx| {
                    let handle = page.maker.prompt.focus_handle(cx);
                    window.focus(&handle, cx);
                }),
            )
            .drag_over::<ui::DragPaths>(move |style, _, _, _| style.border_color(color.accent))
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.border_color(color.accent))
            .on_drop(cx.listener(|page, drag: &ui::DragPaths, _, cx| page.take_drop(&drag.paths, cx)))
            .on_drop(cx.listener(|page, drag: &ExternalPaths, _, cx| page.take_drop(drag.paths(), cx)))
            .children(thumb)
            .children(note.map(|n| {
                div()
                    .mb(space.s2h)
                    .text_role(Role::Help, cx)
                    .text_color(if cannot_edit {
                        color.warning
                    } else {
                        color.text_subtle
                    })
                    .child(n)
            }))
            .child(
                div().w_full().child(
                    Textarea::new(&self.maker.prompt)
                        .appearance(false)
                        .with_size(Size::XSmall)
                        // As the chat's message box; the Kit's own would be smaller.
                        .text_role(Role::Own, cx)
                        .aria_label(if self.maker.reference.is_some() {
                            "Describe the change"
                        } else {
                            "Describe a new image"
                        }),
                ),
            )
            .child(row)
            .into_any_element()
    }

    pub(crate) fn job_tile(
        &mut self,
        index: usize,
        at: rows::Box_,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = theme::get(cx);
        let (space, color, radius) = (t.space, t.color, t.radius.lg);
        let job = &self.jobs[index];
        let id = job.id;
        let tile = div()
            .absolute()
            .left(px(at.x))
            .top(px(at.y))
            .w(px(at.width))
            .h(px(at.height))
            .rounded(radius)
            .overflow_hidden();
        let State::Failed(error) = &job.state else {
            return tile
                .id(("gallery-making", id))
                .debug_selector(|| format!("gallery-making-{id}"))
                .aria_label(format!("Making: {}", job.prompt))
                .bg(color.accent)
                .child(ui::silk::surface(("gallery-silk", id), window, cx))
                .child(div()
                    .absolute().left_0().bottom_0().w_full().min_w_0()
                    .px(space.s2).pb(space.s1h)
                    .text_role(Role::Quiet, cx).text_color(white())
                    .truncate().child(job.caption.clone()))
                .into_any_element();
        };
        tile.border(theme::stroke::HAIRLINE)
            .border_color(color.border)
            .bg(color.field)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(space.s2)
            .p(space.s2)
            .text_center()
            .text_role(Role::Quiet, cx)
            .text_color(color.text_subtle)
            .child(div().w_full().min_w_0().child(ui::inline_error(error.clone(), cx)))
            .child(
                    div()
                        .flex()
                        .gap(space.s2)
                        .child(
                            ui::button(("job-retry", id), "Retry", ui::ButtonKind::Secondary, cx)
                                .on_click(cx.listener(move |page, _, _, cx| {
                                    if let Some(job) = page.jobs.iter_mut().find(|j| j.id == id) {
                                        job.state = State::Making;
                                    }
                                    page.run(id, None, true, cx);
                                    cx.notify();
                                })),
                        )
                        .child(
                            ui::button(("job-dismiss", id), "Dismiss", ui::ButtonKind::Ghost, cx)
                                .on_click(cx.listener(move |page, _, _, cx| {
                                    page.jobs.retain(|j| j.id != id);
                                    cx.notify();
                                })),
                        ),
            )
            .into_any_element()
    }
}

fn media_type(path: &std::path::Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        _ => None,
    }
}

/// The reference picture as the engine reads it out of a message.
fn marker(path: &std::path::Path) -> Result<String, String> {
    let kind = media_type(path).ok_or("That file is not a picture Aurora can send.")?;
    let bytes = std::fs::read(path).map_err(|e| format!("That picture could not be read: {e}"))?;
    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
    Ok(format!(
        "<aurora_image media_type=\"{kind}\">{data}</aurora_image>"
    ))
}

impl GalleryPage {
    /// Puts words in the prompt box, as typing would.
    pub fn type_prompt(&mut self, words: &str, window: &mut Window, cx: &mut Context<Self>) {
        let words = words.to_string();
        self.maker
            .prompt
            .update(cx, |input, cx| input.set_value(words, window, cx));
    }
}

/// Where the model and each model's size are kept.
const CHOICE: &str = "aurora-native.images.choice";

impl GalleryPage {
    /// Reads the providers and what was chosen last time.
    pub(crate) fn prepare_maker(&mut self, cx: &mut Context<Self>) {
        let models = self.models.clone();
        cx.spawn(async move |this, cx| {
            let loaded = if models.read(|s| s.loaded) {
                Ok(())
            } else {
                models.load().await
            };
            let kept = models.host().call("client_prefs_get", json!({})).await;
            let _ = this.update(cx, |page, cx| {
                if let Err(error) = loaded {
                    page.failed = Some(format!("The image providers could not be read: {error}"));
                }
                // Nothing kept yet, or unreadable: the first model is used.
                let choice = kept
                    .ok()
                    .and_then(|p| p["values"][CHOICE].as_str().map(str::to_string))
                    .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                    .unwrap_or_default();
                page.maker.model = choice["model"].as_str().map(str::to_string);
                page.maker.sizes = choice["sizes"]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
                    .collect();
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn remember(&mut self, cx: &mut Context<Self>) {
        if self.look_only.is_some() {
            return;
        }
        let host = self.models.host();
        let text = json!({ "model": self.maker.model, "sizes": self.maker.sizes }).to_string();
        cx.spawn(async move |this, cx| {
            let saved = host
                .call("client_prefs_save", json!({ "entries": [[CHOICE, text]] }))
                .await;
            if let Err(error) = saved {
                let _ = this.update(cx, |page, cx| {
                    page.failed = Some(format!("The choice could not be remembered: {error}"));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Files dropped on the prompt box: one picture to edit.
    pub fn take_drop(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        let Some(picture) = paths.iter().find(|p| media_type(p).is_some()) else {
            self.maker.note = Some("Drop a picture to edit: PNG, JPEG, WebP or GIF.".into());
            cx.notify();
            return;
        };
        self.set_reference(picture.clone(), cx);
        if paths.iter().filter(|p| media_type(p).is_some()).count() > 1 {
            self.maker.note = Some("Edits take one picture at a time: the first is used.".into());
        }
    }

    /// The picture waiting to be edited, and what the box says about it.
    pub fn reference(&self) -> (Option<&std::path::Path>, Option<&str>) {
        (self.maker.reference.as_deref(), self.maker.note.as_deref())
    }

    /// The model and size the next picture would be made with.
    pub fn choice(&self) -> Option<(String, Option<String>)> {
        let (_, model) = self.picked()?;
        let size = self.size_of(&model);
        Some((model.id, size))
    }

    /// Chooses a model, as the list does.
    pub fn choose_model(&mut self, id: &str, cx: &mut Context<Self>) {
        self.maker.model = Some(id.to_string());
        self.remember(cx);
        cx.notify();
    }
}
