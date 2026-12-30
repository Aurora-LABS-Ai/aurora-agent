//! The tiles. Every box comes from the picture's own size, so nothing moves
//! when its pixels arrive; only what is near the screen is drawn, asked for or
//! kept in memory.

use std::collections::HashSet;

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use aurora_ui::menu::{self, ContextMenuExt as _};
use chrono::Local;
use gpui_kit::*;

use crate::data::Picture;
use crate::page::{GalleryEvent, GalleryPage, Mode};
use crate::rows;
use crate::thumbs::Shot;

enum Cell {
    Picture(Picture),
    Job(usize),
}

impl GalleryPage {
    pub(crate) fn wall(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let t = theme::get(cx);
        let (space, color) = (t.space, t.color);
        let listed: Vec<Picture> = self.listed(cx).into_iter().cloned().collect();
        let jobs = if self.mode == Mode::Images {
            self.jobs.len()
        } else {
            0
        };
        let outer = div().flex_1().min_h_0().pb(space.s4);
        let note = |words: String| {
            div()
                .p(space.s6)
                .text_center()
                .text_color(color.text_subtle)
                .child(words)
        };
        self.placed.clear();
        if !self.loaded {
            return outer.child(note("Reading your pictures…".into()));
        }
        if listed.is_empty() && jobs == 0 {
            let searching = !self.query.read(cx).value().trim().is_empty();
            let words = match self.mode {
                Mode::Library if searching => "Nothing matches this search.".to_string(),
                Mode::Library => self.section.empty().to_string(),
                Mode::Images if self.maker.ready => {
                    "Nothing made yet. Describe a picture above.".into()
                }
                Mode::Images => "Nothing made yet.".into(),
            };
            return outer.child(note(words));
        }

        let bounds = self.scroll.bounds();
        // The pictures fill the page's column; the scrollbar stays at the edge.
        let width = f32::from(bounds.size.width - space.s6 * 2.0)
            .min(f32::from(theme::WALL_WIDTH));
        if bounds.size.width <= px(0.) {
            // Measured by this frame; drawn by the next.
            window.request_animation_frame();
        }
        // Days, each a heading and its rows.
        let today = Local::now().date_naive();
        let mut days: Vec<(String, Vec<(f32, Cell)>)> = Vec::new();
        if jobs > 0 {
            days.push((
                "Today".into(),
                self.jobs
                    .iter()
                    .enumerate()
                    .map(|(i, job)| (job.ratio(), Cell::Job(i)))
                    .collect(),
            ));
        }
        for picture in listed {
            let label = rows::day_label(&picture.created_at, today);
            let cell = (picture.ratio(), Cell::Picture(picture));
            match days.last_mut() {
                Some((day, cells)) if *day == label => cells.push(cell),
                _ => days.push((label, vec![cell])),
            }
        }

        let target = f32::from(theme::MENU_WIDTH) * 0.9;
        let gap = f32::from(space.s2);
        let heading = f32::from(space.s6) + gap;
        let seen_from = -f32::from(self.scroll.offset().y) - target;
        let seen_to = seen_from + f32::from(bounds.size.height) + target * 2.0;
        let mut y = 0.0;
        let mut placed: Vec<AnyElement> = Vec::new();
        let mut near: HashSet<String> = HashSet::new();
        for (label, cells) in days {
            let ratios: Vec<f32> = cells.iter().map(|c| c.0).collect();
            let (boxes, height) = rows::layout(&ratios, width, target, gap);
            if y + heading >= seen_from && y <= seen_to {
                placed.push(
                    div()
                        .absolute()
                        .top(px(y))
                        .left_0()
                        .h(px(heading))
                        .flex()
                        .items_center()
                        .gap(space.s2)
                        .text_role(Role::Label, cx)
                        .text_color(color.text_subtle)
                        .child(label)
                        .child(cells.len().to_string())
                        .into_any_element(),
                );
            }
            y += heading;
            for ((_, cell), mut at) in cells.into_iter().zip(boxes) {
                at.y += y;
                if let Cell::Picture(picture) = &cell {
                    self.placed.push((picture.id(), at));
                }
                if at.y + at.height < seen_from || at.y > seen_to {
                    continue;
                }
                placed.push(match cell {
                    Cell::Picture(picture) => {
                        near.insert(picture.thumbnail_key());
                        self.tile(picture, at, cx)
                    }
                    Cell::Job(index) => self.job_tile(index, at, window, cx),
                });
            }
            y += height + f32::from(space.s4);
        }
        // What left the screen gives its memory back.
        self.shots.keep(&near, window, cx);
        outer.child(
            div()
                .id("gallery-wall")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .child(
                    div().w_full().flex().justify_center().child(
                        div()
                            .debug_selector(|| "wall-column".into())
                            .relative()
                            .flex_none()
                            .w(px(width.max(0.0)))
                            .h(px(y))
                            .children(placed),
                    ),
                ),
        )
    }

    /// Moves the arrow keys' tile, and scrolls so it shows.
    pub(crate) fn move_cursor(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        if self.placed.is_empty() {
            return false;
        }
        let at = self
            .cursor
            .as_ref()
            .and_then(|id| self.placed.iter().position(|(p, _)| p == id));
        let next = match (at, key) {
            (None, _) => 0,
            (Some(i), "left") => i.saturating_sub(1),
            (Some(i), "right") => (i + 1).min(self.placed.len() - 1),
            (Some(i), "up" | "down") => {
                let here = self.placed[i].1;
                let middle = here.x + here.width / 2.0;
                let other = |b: &rows::Box_| {
                    if key == "up" {
                        b.y < here.y - 1.0
                    } else {
                        b.y > here.y + 1.0
                    }
                };
                // The nearest row that way, then the tile under or over this one.
                self.placed
                    .iter()
                    .enumerate()
                    .filter(|(_, (_, b))| other(b))
                    .min_by(|(_, (_, a)), (_, (_, b))| {
                        let distance = |b: &rows::Box_| {
                            (
                                (b.y - here.y).abs() as i64,
                                (b.x + b.width / 2.0 - middle).abs() as i64,
                            )
                        };
                        distance(a).cmp(&distance(b))
                    })
                    .map_or(i, |(j, _)| j)
            }
            _ => return false,
        };
        let (id, place) = self.placed[next].clone();
        self.cursor = Some(id);
        let offset = self.scroll.offset();
        let top = -f32::from(offset.y);
        let view = f32::from(self.scroll.bounds().size.height);
        let new_top = if place.y < top {
            place.y
        } else if place.y + place.height > top + view {
            place.y + place.height - view
        } else {
            top
        };
        self.scroll.set_offset(point(offset.x, px(-new_top.max(0.0))));
        cx.notify();
        true
    }

    fn tile(&mut self, picture: Picture, at: rows::Box_, cx: &mut Context<Self>) -> AnyElement {
        self.ask_shot(&picture, cx);
        let t = theme::get(cx);
        let (space, color, radius) = (t.space, t.color, t.radius.lg);
        let id = picture.id();
        let words = |text: String| {
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(space.s1)
                .p(space.s2)
                .text_center()
                .text_role(Role::Quiet, cx)
                .text_color(color.text_subtle)
                .child(text)
        };
        let key = picture.thumbnail_key();
        let inside: AnyElement = if picture.hidden && picture.video.is_some() {
            words("Hidden video".into()).into_any_element()
        } else if picture.video.is_some() {
            crate::video::tile(&picture, cx)
        } else {
            match self.shots.get(&key) {
                Some(Shot::Ready(image)) => img(ImageSource::Render(image.clone()))
                    .size_full()
                    .rounded(radius)
                    .object_fit(ObjectFit::Cover)
                    .into_any_element(),
                Some(Shot::Failed(reason)) => {
                    let again = key;
                    let reason = if picture.hidden { "Thumbnail unavailable".into() } else { reason.clone() };
                    words("Cannot be shown".into())
                        .id(SharedString::from(format!("again-{id}")))
                        .tooltip(ui::tooltip(reason))
                        .child(
                            ui::button(
                                SharedString::from(format!("retry-shot-{id}")),
                                "Try again",
                                ui::ButtonKind::Ghost,
                                cx,
                            )
                            .on_click(cx.listener(move |page, _, window, cx| {
                                cx.stop_propagation();
                                page.shots.release(&again, window, cx);
                                cx.notify();
                            })),
                        )
                        .into_any_element()
                }
                _ => div().into_any_element(),
            }
        };
        let open = id.clone();
        let label = if picture.hidden {
            "Hidden picture".to_string()
        } else {
            picture.title().to_string()
        };
        let on = self.cursor.as_deref() == Some(id.as_str());
        let writes = self.look_only.is_none();
        let this = cx.entity().downgrade();
        let row = picture.clone();
        let hovered = id.clone();
        let show_action = self.hovered_tile.as_deref().map_or(on, |over| over == id);
        let eye = (writes && picture.video.is_none() && show_action).then(|| {
            let hidden = picture.hidden;
            let (icon, action) = if hidden {
                (ui::Name::EyeOff, "Unblur")
            } else {
                (ui::Name::Eye, "Blur")
            };
            let target = id.clone();
            let button = ui::icon_button(
                SharedString::from(format!("visibility-{id}")), icon, action, t.control.sm, cx,
            )
            .on_click(cx.listener(move |page, _, _, cx| {
                cx.stop_propagation();
                page.set_hidden(&target, !hidden, cx);
            }));
            let selector = format!("{action}-{id}");
            div().absolute().top(space.s1h).right(space.s1h)
                .debug_selector(move || selector.clone())
                .rounded(t.control.sm.radius).bg(color.popover)
                .child(button)
        });
        div()
            .id(SharedString::from(format!("picture-{id}")))
            .debug_selector(move || format!("picture-{id}"))
            .on_hover(cx.listener(move |page, over: &bool, _, cx| {
                if *over {
                    page.hovered_tile = Some(hovered.clone());
                } else if page.hovered_tile.as_ref() == Some(&hovered) {
                    page.hovered_tile = None;
                } else {
                    return;
                }
                cx.notify();
            }))
            .absolute()
            .left(px(at.x))
            .top(px(at.y))
            .w(px(at.width))
            .h(px(at.height))
            .rounded(radius)
            .border(if on {
                theme::stroke::THICK
            } else {
                theme::stroke::HAIRLINE
            })
            .border_color(if on { color.focus } else { color.border })
            .bg(color.field)
            .overflow_hidden()
            .cursor_pointer()
            // The accessible name may be a multi-paragraph prompt. Read it in
            // the viewer rather than laying it over adjacent thumbnails.
            .aria_label(label)
            .hover(move |s| s.border_color(color.outline_strong))
            .on_click(cx.listener(move |page, _, window, cx| page.show(open.clone(), window, cx)))
            .child(inside)
            .children(eye)
            .context_menu(move |mut menu, _, _| {
                type Run = fn(&mut GalleryPage, &Picture, &mut Window, &mut Context<GalleryPage>);
                menu = menu::roomy(menu);
                for (label, run) in menu_items(&row, writes) {
                    let (this, row) = (this.clone(), row.clone());
                    let run: Run = run;
                    let (icon, first) = mark(label);
                    if first {
                        menu = menu.separator();
                    }
                    let entry = if label == DELETE { menu::danger_item(label) } else { menu::act(icon, label) };
                    menu = menu.item(entry.on_click(move |_, window, cx| {
                        let _ = this.update(cx, |page, cx| run(page, &row, window, cx));
                    }));
                }
                menu
            })
            .into_any_element()
    }
}

type Action = fn(&mut GalleryPage, &Picture, &mut Window, &mut Context<GalleryPage>);

const DELETE: &str = "Delete…";

/// A row's icon, and whether a group of the menu begins with it.
fn mark(label: &str) -> (ui::Name, bool) {
    use ui::Name;
    match label {
        "Open" => (Name::Eye, false),
        "Copy prompt" => (Name::Type, false),
        "Copy picture" => (Name::Copy, false),
        "Copy path" => (Name::At, false),
        "Save as…" => (Name::Save, true),
        "Show in folder" => (Name::Folder, false),
        "Edit in Images" => (Name::Pencil, true),
        "Open conversation" => (Name::Message, false),
        "Show picture" => (Name::Eye, false),
        "Hide picture" => (Name::EyeOff, false),
        _ => (Name::Trash, true),
    }
}

/// The right-click menu of one tile, as data so it can be checked.
pub(crate) fn menu_items(row: &Picture, writes: bool) -> Vec<(&'static str, Action)> {
    let mut items: Vec<(&'static str, Action)> = Vec::new();
    items.push(("Open", |page, p, window, cx| page.show(p.id(), window, cx)));
    if row.prompt.is_some() && !row.hidden {
        items.push(("Copy prompt", |_, p, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(
                p.prompt.clone().unwrap_or_default(),
            ))
        }));
    }
    if row.video.is_none() {
        items.push(("Copy picture", |page, p, _, cx| page.copy_picture(p, cx)));
    }
    items.push(("Copy path", |_, p, _, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(p.path.clone()))
    }));
    items.push(("Save as…", |page, p, _, cx| page.save_as(&p.path, cx)));
    items.push(("Show in folder", |_, p, _, cx| {
        cx.reveal_path(std::path::Path::new(&p.path))
    }));
    if row.video.is_none() {
        items.push(("Edit in Images", |page, p, _, cx| {
            page.edit_image(&p.path, cx)
        }));
    }
    items.push(("Open conversation", |_, p, _, cx| {
        cx.emit(GalleryEvent::OpenChat(p.thread_id.clone()))
    }));
    if writes {
        if row.video.is_none() {
            let label = if row.hidden {
                "Show picture"
            } else {
                "Hide picture"
            };
            items.push((label, |page, p, _, cx| {
                page.set_hidden(&p.id(), !p.hidden, cx)
            }));
        }
        items.push((DELETE, |page, p, window, cx| {
            page.ask_delete(p.id(), window, cx)
        }));
    }
    items
}

/// The menu's words, for a test.
pub fn menu_labels(row: &Picture, writes: bool) -> Vec<&'static str> {
    menu_items(row, writes).into_iter().map(|i| i.0).collect()
}
