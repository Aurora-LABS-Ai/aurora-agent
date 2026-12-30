//! Drawing on a waiting picture (today's annotate dialog): a pen or a box in
//! six inks, Undo, Clear, and Done puts the marks into the picture.

mod ink;

use std::io::Cursor;
use std::sync::Arc;

use aurora_theme::{self as theme, Role, TextRole as _};
use aurora_ui as ui;
use gpui_kit::component::input::Escape;
use gpui_kit::{
    anchored, canvas, deferred, div, img, point, px, relative, rgb, AppContext as _, Context,
    FocusHandle, Image, ImageFormat, InteractiveElement as _, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, ParentElement as _, PathBuilder, StatefulInteractiveElement as _,
    Styled as _, Task, Window,
};

use crate::Composer;
use ink::{Stroke, COLORS};

pub(crate) struct Annotator {
    /// Which card, and the picture as it was: a card removed or replaced
    /// meanwhile is left alone.
    at: usize,
    image: Arc<Image>,
    size: (u32, u32),
    strokes: Vec<Stroke>,
    drawing: Option<Stroke>,
    boxed: bool,
    color: u32,
    focus: FocusHandle,
    saving: Option<Task<()>>,
}

fn size_of(bytes: &[u8]) -> Option<(u32, u32)> {
    image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .into_dimensions()
        .ok()
        .filter(|(w, h)| *w > 0 && *h > 0)
}

impl Composer {
    /// A click on card `at` (public for pictures of the window).
    #[doc(hidden)]
    pub fn annotate(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(image) = self.tray.staged.get(at).cloned() else { return };
        let Some(size) = size_of(&image.bytes) else {
            self.warn("This picture cannot be drawn on.", cx);
            return;
        };
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        self.annotator = Some(Annotator {
            at,
            image,
            size,
            strokes: Vec::new(),
            drawing: None,
            boxed: false,
            color: COLORS[0].0,
            focus,
            saving: None,
        });
        cx.notify();
    }

    fn close_annotator(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.annotator = None;
        self.focus(window, cx);
        cx.notify();
    }

    /// Put the marks into the picture, off the drawing thread.
    fn finish_annotating(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(annotator) = self.annotator.as_mut() else { return };
        if annotator.saving.is_some() {
            return;
        }
        if annotator.strokes.is_empty() {
            return self.close_annotator(window, cx);
        }
        let (at, image, strokes) = (annotator.at, annotator.image.clone(), annotator.strokes.clone());
        annotator.saving = Some(cx.spawn_in(window, async move |this, cx| {
            let source = image.clone();
            let drawn = cx
                .background_spawn(async move { ink::flatten(&source.bytes, &strokes) })
                .await;
            // Fails only once the window is gone.
            let _ = this.update_in(cx, |this, window, cx| {
                match drawn {
                    Ok(png) => {
                        if let Some(card) =
                            this.tray.staged.get_mut(at).filter(|c| Arc::ptr_eq(c, &image))
                        {
                            *card = Arc::new(Image::from_bytes(ImageFormat::Png, png));
                        }
                    }
                    Err(error) => this.warn(&format!("The marks could not be saved: {error}"), cx),
                }
                this.close_annotator(window, cx);
            });
        }));
    }

    /// The dialog, over the whole window.
    pub(crate) fn annotator_layer(&self, window: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let a = self.annotator.as_ref()?;
        let t = theme::get(cx);
        let (color, space, radius, size) = (t.color, t.space, t.radius, t.control);
        let view = window.viewport_size();
        // The picture, fitted above the toolbar and never enlarged.
        let toolbar = size.md.height + space.s4 * 2.0;
        let room = (view.width - space.s6 * 2.0, view.height - toolbar - space.s6 * 2.0);
        let (w, h) = (a.size.0 as f32, a.size.1 as f32);
        let scale = (f32::from(room.0) / w).min(f32::from(room.1) / h).min(1.0).max(0.0);
        let shown = (px(w * scale), px(h * scale));
        let origin = point(
            (view.width - shown.0) / 2.0,
            space.s6 + (room.1 - shown.1) / 2.0,
        );
        let natural = move |p: gpui_kit::Point<gpui_kit::Pixels>| {
            let scale = scale.max(f32::EPSILON);
            (
                (f32::from(p.x - origin.x) / scale).clamp(0.0, w),
                (f32::from(p.y - origin.y) / scale).clamp(0.0, h),
            )
        };

        let strokes: Vec<Stroke> = a.strokes.iter().chain(&a.drawing).cloned().collect();
        let line = ink::width(a.size) * scale;
        let marks = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                for stroke in &strokes {
                    let mut points = stroke.lines();
                    // A click without a drag is a dot.
                    if let [(x, y)] = points[..] {
                        points.push((x + 0.5, y));
                    }
                    let mut path = PathBuilder::stroke(px(line.max(1.0)));
                    for (at, (x, y)) in points.into_iter().enumerate() {
                        let p = bounds.origin + point(px(x * scale), px(y * scale));
                        if at == 0 {
                            path.move_to(p);
                        } else {
                            path.line_to(p);
                        }
                    }
                    // Fails only for an empty path.
                    if let Ok(path) = path.build() {
                        window.paint_path(path, rgb(stroke.color)); // theme-exempt: ink
                    }
                }
            },
        )
        .size_full();
        // Without its own corner it stands where the next thing would: under the
        // picture, and every mark a picture's height below the pointer.
        let marks = div()
            .debug_selector(|| "annotate-marks".into())
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(marks);

        let picture = div()
            .debug_selector(|| "annotate-picture".to_string())
            .absolute()
            .left(origin.x)
            .top(origin.y)
            .w(shown.0)
            .h(shown.1)
            .cursor_crosshair()
            .child(img(a.image.clone()).size_full())
            .child(marks)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    if let Some(a) = this.annotator.as_mut() {
                        a.drawing = Some(Stroke {
                            color: a.color,
                            boxed: a.boxed,
                            points: vec![natural(event.position)],
                        });
                        cx.notify();
                    }
                }),
            );

        let word = |id: &'static str, label: &'static str, on: bool| {
            let look = if on { ui::ButtonKind::Secondary } else { ui::ButtonKind::Ghost };
            ui::button(id, label, look, cx)
        };
        let none = a.strokes.is_empty();
        let inks = COLORS.iter().map(|&(ink, name)| {
            div()
                .id(("ink", ink as usize))
                .debug_selector(move || format!("ink-{name}"))
                .size(size.xs.height)
                .rounded(radius.pill)
                .bg(rgb(ink)) // theme-exempt: ink
                .border(theme::stroke::HAIRLINE * 2.0)
                .border_color(if a.color == ink { color.text } else { color.outline_strong })
                .cursor_pointer()
                .tooltip(ui::tooltip(name))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(a) = this.annotator.as_mut() {
                        a.color = ink;
                        cx.notify();
                    }
                }))
        });
        let tool = |boxed: bool| {
            cx.listener(move |this: &mut Self, _: &gpui_kit::ClickEvent, _: &mut Window, cx| {
                if let Some(a) = this.annotator.as_mut() {
                    a.boxed = boxed;
                    cx.notify();
                }
            })
        };
        let bar = div()
            .absolute()
            .bottom(space.s4)
            .w_full()
            .flex()
            .justify_center()
            .child(
                div()
                    .debug_selector(|| "annotate-bar".to_string())
                    .flex()
                    .items_center()
                    .gap(space.s2)
                    .p(space.s2)
                    .rounded(radius.lg)
                    .border(theme::stroke::HAIRLINE)
                    .border_color(color.outline)
                    .bg(color.popover)
                    .child(div().debug_selector(|| "annotate-pen".into()).child(word("annotate-pen", "Pen", !a.boxed).on_click(tool(false))))
                    .child(div().debug_selector(|| "annotate-box".into()).child(word("annotate-box", "Box", a.boxed).on_click(tool(true))))
                    .children(inks)
                    .child(div().debug_selector(|| "annotate-undo".into()).child(ui::Disableable::disabled(word("annotate-undo", "Undo", false), none).on_click(
                        cx.listener(|this, _, _, cx| {
                            if let Some(a) = this.annotator.as_mut() {
                                a.strokes.pop();
                                cx.notify();
                            }
                        }),
                    )))
                    .child(ui::Disableable::disabled(word("annotate-clear", "Clear", false), none).on_click(
                        cx.listener(|this, _, _, cx| {
                            if let Some(a) = this.annotator.as_mut() {
                                a.strokes.clear();
                                cx.notify();
                            }
                        }),
                    ))
                    .child(div().debug_selector(|| "annotate-done".into()).child(
                        ui::button("annotate-done", "Done", ui::ButtonKind::Primary, cx)
                            .on_click(cx.listener(|this, _, window, cx| this.finish_annotating(window, cx))),
                    ))
                    .child(
                        div().debug_selector(|| "annotate-close".into()).child(
                            ui::icon_button("annotate-close", ui::Name::Close, "Close without saving", size.md, cx)
                                .on_click(cx.listener(|this, _, window, cx| this.close_annotator(window, cx))),
                        ),
                    ),
            );

        let sheet = div()
            .id("annotate")
            .track_focus(&a.focus)
            .occlude()
            .relative()
            .w(view.width)
            .h(view.height)
            .bg(color.overlay)
            .text_role(Role::Name, cx)
            .text_color(color.text)
            .line_height(relative(theme::LINE_WINDOW))
            // Nothing here belongs to the box underneath.
            .on_action(cx.listener(|this, _: &Escape, window, cx| this.close_annotator(window, cx)))
            .on_key_down(cx.listener(|this, event: &gpui_kit::KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    this.close_annotator(window, cx);
                }
                cx.stop_propagation();
            }))
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                if let Some(a) = this.annotator.as_mut() {
                    if event.pressed_button != Some(MouseButton::Left) {
                        // Let go outside the window: the mark ends there.
                        a.strokes.extend(a.drawing.take());
                    } else if let Some(stroke) = a.drawing.as_mut() {
                        stroke.points.push(natural(event.position));
                        cx.notify();
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if let Some(a) = this.annotator.as_mut() {
                        a.strokes.extend(a.drawing.take());
                        cx.notify();
                    }
                }),
            )
            .child(picture)
            .child(bar);
        Some(deferred(anchored().position(point(px(0.), px(0.))).child(sheet)).with_priority(1))
    }
}
