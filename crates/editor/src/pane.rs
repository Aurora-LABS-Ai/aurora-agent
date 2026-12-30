//! What a file tab shows: the path, any warning, the text (or picture) and the
//! line at the bottom. Thrown away when the tab is hidden.

use aurora_theme::{Role, TextRole};
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::component::input::{Editor, Redo, Undo};
use gpui_kit::component::Disableable as _;
use gpui_kit::component::input::RopeExt as _;
use gpui_kit::component::text::TextView;
use gpui_kit::component::Sizable as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::document::{Content, Document, Place, Problem, Text};
use crate::highlight::Highlights;
use crate::store::{AutoSave, Editors, EditorsEvent};
use crate::{occurrence, paths};
use crate::{GoToLine, Save, SaveAll, SelectNext, ToggleWrap};

/// Rows kept above the line that was asked for.
const ROWS_ABOVE: usize = 8;

mod compare;
mod menu;
mod picture;

struct GoTo {
    input: Entity<ui::InputState>,
    _events: Subscription,
}

pub struct Pane {
    store: Entity<Editors>,
    pub document: Entity<Document>,
    focus: FocusHandle,
    go_to: Option<GoTo>,
    occurrences: occurrence::Run,
    highlights: Highlights,
    highlighted: Option<EntityId>,
    /// A picture at its own size rather than fitted.
    actual_size: bool,
    /// Give the text the keyboard once it is drawn.
    pub(crate) wants_focus: bool,
    compare: Option<compare::Compare>,
    /// Redraw the line and column when the cursor moves.
    cursor: Option<(EntityId, Subscription)>,
    _observe: Subscription,
    _release: Subscription,
}

impl Pane {
    pub fn new(store: Entity<Editors>, path: &str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let document = store.update(cx, |store, cx| store.open(path, window, cx));
        document.update(cx, |document, cx| document.show(window, cx));
        let observe = cx.observe(&document, |_, _, cx| cx.notify());
        let release = cx.on_release_in(window, |this: &mut Pane, window, cx| {
            this.save_on_leaving(window, cx);
            this.document.update(cx, |document, cx| document.hide(cx));
        });
        Self {
            store,
            document,
            focus: cx.focus_handle(),
            go_to: None,
            occurrences: Default::default(),
            highlights: Default::default(),
            highlighted: None,
            actual_size: false,
            wants_focus: false,
            compare: None,
            cursor: None,
            _observe: observe,
            _release: release,
        }
    }

    /// The tab is being left. Not when it was closed: then its file is gone
    /// from the store, and "Close without saving" means it.
    fn save_on_leaving(&mut self, window: &mut Window, cx: &mut App) {
        let store = self.store.read(cx);
        let open = store.find(&self.document.read(cx).path).as_ref() == Some(&self.document);
        if open && store.auto_save == AutoSave::OnFocusChange {
            self.document
                .update(cx, |document, cx| document.auto_save_now(window, cx));
        }
    }

    fn save(&mut self, _: &Save, window: &mut Window, cx: &mut Context<Self>) {
        self.document
            .update(cx, |document, cx| document.save(window, cx))
            .detach();
    }

    fn save_all(&mut self, _: &SaveAll, window: &mut Window, cx: &mut Context<Self>) {
        self.store.update(cx, |store, cx| store.save_all(self.document.entity_id(), window, cx));
    }

    fn toggle_wrap(&mut self, _: &ToggleWrap, window: &mut Window, cx: &mut Context<Self>) {
        let wrap = !self.document.read(cx).wrap;
        self.store.update(cx, |store, _| store.wrap = wrap);
        self.document
            .update(cx, |document, cx| document.set_wrap(wrap, window, cx));
    }

    /// The header's Undo and Redo.
    fn history(&mut self, redo: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.document.read(cx).editor() else {
            return;
        };
        editor.update(cx, |state, cx| state.focus(window, cx));
        let action: Box<dyn Action> = if redo {
            Box::new(Redo)
        } else {
            Box::new(Undo)
        };
        window.dispatch_action(action, cx);
    }

    fn select_next(&mut self, _: &SelectNext, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.document.read(cx).editor() else {
            return;
        };
        let run = &mut self.occurrences;
        editor.update(cx, |state, cx| occurrence::select_next(state, run, window, cx));
    }

    #[cfg(test)]
    pub(crate) fn framed(&self, cx: &App) -> Vec<std::ops::Range<usize>> {
        self.highlights.ranges(cx)
    }

    #[cfg(test)]
    pub(crate) fn actual_size(&self) -> bool {
        self.actual_size
    }

    #[cfg(test)]
    pub(crate) fn comparing(&self) -> bool {
        self.compare.is_some()
    }

    fn open_go_to(&mut self, _: &GoToLine, window: &mut Window, cx: &mut Context<Self>) {
        if self.document.read(cx).editor().is_none() {
            return;
        }
        let input = cx.new(|cx| ui::InputState::new(window, cx).placeholder("Line, or line:column"));
        let events = cx.subscribe_in(&input, window, |this, input, event, window, cx| match event {
            ui::InputEvent::PressEnter { .. } => {
                if let Some(place) = Place::parse(&input.read(cx).value()) {
                    this.close_go_to(window, cx);
                    this.document.update(cx, |document, cx| {
                        document.pending = Some(place);
                        cx.notify();
                    });
                }
            }
            ui::InputEvent::Change => cx.notify(),
            _ => {}
        });
        input.focus_handle(cx).focus(window, cx);
        self.go_to = Some(GoTo {
            input,
            _events: events,
        });
        cx.notify();
    }

    fn close_go_to(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.go_to.take().is_some() {
            match self.document.read(cx).editor() {
                Some(editor) => editor.update(cx, |state, cx| state.focus(window, cx)),
                None => self.focus.focus(window, cx),
            }
            cx.notify();
        }
    }

    /// Put the cursor on the asked-for place, once the text has been laid out.
    fn reveal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let document = self.document.read(cx);
        let (Some(place), Some(editor)) = (document.pending, document.editor()) else {
            return;
        };
        if document.rendered {
            // The page has no lines: "just open" stays on it, a place in the
            // file shows the text.
            if place == Place::line(1) || (place.line, place.column) == (1, Some(1)) {
                self.document.update(cx, |document, _| document.pending = None);
                self.focus.focus(window, cx);
                return;
            }
            self.document.update(cx, |document, _| document.rendered = false);
        }
        let state = editor.read(cx);
        let (Some(line_height), Some(_)) = (state.line_height(), state.text_origin_offset()) else {
            // Not measured yet: the next frame has it.
            // Weak: a tab left before the next frame must still be let go.
            let pane = cx.weak_entity();
            window.on_next_frame(move |_, cx| {
                let _ = pane.update(cx, |_, cx| cx.notify());
            });
            return;
        };
        self.document.update(cx, |document, _| document.pending = None);
        editor.update(cx, |state, cx| {
            let range = place.range(state.text());
            let row = state.text().offset_to_position(range.start).line as usize;
            let visible = state.row_bounds(row).is_some();
            state.focus(window, cx);
            state.set_selected_range(range, cx);
            if !visible {
                let display = state
                    .display_map()
                    .buffer_line_to_display_row_range(row)
                    .map_or(row, |rows| rows.start);
                let mut scroll = state.scroll_offset();
                scroll.y = -(line_height * display.saturating_sub(ROWS_ABOVE) as f32);
                state.set_scroll_offset(scroll, cx);
            }
        });
    }

    fn take_keyboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let document = self.document.read(cx);
        if !self.wants_focus || document.pending.is_some() {
            return;
        }
        match document.editor() {
            Some(editor) if !document.rendered => {
                editor.update(cx, |state, cx| state.focus(window, cx))
            }
            Some(_) => self.focus.focus(window, cx),
            None => return,
        }
        self.wants_focus = false;
    }

    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        let document = self.document.read(cx);
        let store = self.store.read(cx);
        let folder = paths::folder_shown(&document.path, store.root.as_deref());
        let name = paths::file_name(&document.path).to_string();
        let (dirty, saving, wrap) = (document.dirty(), document.saving, document.wrap);
        let text = document.text();
        let readonly = text.is_some_and(|t| t.readonly);
        let mut bar = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(t.space.s2)
            .h(t.control.lg.height)
            .px(t.space.s3)
            .border_b_1()
            .border_color(t.color.border)
            .child(ui::file_icon(document.path.clone()).size(theme::icon::MD))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .text_role(Role::Help, cx)
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(t.color.text_subtle)
                            .child(folder),
                    )
                    .child(div().flex_none().text_color(t.color.text).child(name)),
            );
        if text.is_some() && paths::is_markdown(&document.path) {
            let chosen = if document.rendered { "preview" } else { "raw" };
            let target = self.document.clone();
            bar = bar.child(
                ui::segmented(
                    "view",
                    "View",
                    [("preview", "Preview"), ("raw", "Raw")],
                    chosen,
                )
                .on_change(move |value, _, cx| {
                    target.update(cx, |document, cx| {
                        document.rendered = value == "preview";
                        cx.notify();
                    });
                }),
            );
        }
        if text.is_some() && !document.rendered {
            for (id, name, words, redo) in [
                ("undo", ui::Name::Undo, "Undo (Ctrl+Z)", false),
                ("redo", ui::Name::Redo, "Redo (Ctrl+Y)", true),
            ] {
                bar = bar.child(
                    ui::icon_button(id, name, words, t.control.sm, cx)
                        .disabled(readonly)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.history(redo, window, cx)
                        })),
                );
            }
            bar = bar.child(
                ui::icon_button("wrap", ui::Name::Wrap, "Word wrap (Alt+Z)", t.control.sm, cx)
                    .when(wrap, |b| b.text_color(t.color.accent))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_wrap(&ToggleWrap, window, cx)
                    })),
            );
        }
        // While a question is open above the text, its buttons are the way to save.
        let asking = matches!(
            document.problem,
            Some(Problem::Conflict { .. } | Problem::Unreadable(_))
        );
        if dirty && !readonly && !asking {
            bar = bar.child(
                ui::button("save", "Save", ui::ButtonKind::Primary, cx)
                    .xsmall()
                    .loading(saving)
                    .on_click(cx.listener(|this, _, window, cx| this.save(&Save, window, cx))),
            );
        }
        bar
    }

    fn banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = theme::get(cx);
        let document = self.document.read(cx);
        let (words, buttons): (String, Vec<AnyElement>) = match document.problem.as_ref()? {
            Problem::SaveFailed(error) => (
                format!("Could not save: {error} Your changes are still here."),
                vec![ui::button("retry", "Try again", ui::ButtonKind::Secondary, cx)
                    .xsmall()
                    .on_click(cx.listener(|this, _, window, cx| this.save(&Save, window, cx)))
                    .into_any_element()],
            ),
            Problem::Deleted => (
                "This file was deleted on disk. Saving creates it again.".into(),
                vec![ui::button("recreate", "Save", ui::ButtonKind::Secondary, cx)
                    .xsmall()
                    .on_click(cx.listener(|this, _, window, cx| this.save(&Save, window, cx)))
                    .into_any_element()],
            ),
            Problem::Unreadable(why) => (
                format!("This file changed on disk and {why}. Your text is still here."),
                vec![ui::button("overwrite", "Save over it", ui::ButtonKind::Secondary, cx)
                    .xsmall()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.document.update(cx, |document, cx| document.keep_mine(cx));
                        this.save(&Save, window, cx);
                    }))
                    .into_any_element()],
            ),
            Problem::Conflict { .. } => (
                "This file changed on disk while you had unsaved changes.".into(),
                vec![
                    ui::button(
                        "compare",
                        if self.compare.is_some() {
                            "Hide comparison"
                        } else {
                            "Compare"
                        },
                        ui::ButtonKind::Secondary,
                        cx,
                    )
                    .xsmall()
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_compare(cx)))
                    .into_any_element(),
                    ui::button("keep", "Keep mine", ui::ButtonKind::Secondary, cx)
                        .xsmall()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.document.update(cx, |document, cx| document.keep_mine(cx));
                        }))
                        .into_any_element(),
                    ui::button("theirs", "Use the file on disk", ui::ButtonKind::Secondary, cx)
                        .xsmall()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.document
                                .update(cx, |document, cx| document.take_theirs(window, cx));
                        }))
                        .into_any_element(),
                ],
            ),
        };
        Some(
            div()
                .flex()
                .flex_none()
                .flex_wrap()
                .items_center()
                .gap(t.space.s2)
                .px(t.space.s3)
                .py(t.space.s1h)
                .bg(t.color.warning_soft)
                .border_b_1()
                .border_color(t.color.warning_line)
                .text_role(Role::Help, cx)
                // Narrow tabs: the buttons go below rather than squeezing the words.
                .child(div().flex_1().min_w(theme::MENU_WIDTH).child(words))
                .children(buttons)
                .into_any_element(),
        )
    }

    fn status(&self, text: &Text, cx: &App) -> impl IntoElement {
        let t = theme::get(cx);
        let state = text.editor.read(cx);
        let at = state.cursor_position();
        let selections = state.selections();
        let mut position = format!("Ln {}, Col {}", at.line + 1, at.character + 1);
        if selections.len() > 1 {
            position = format!("{} cursors", selections.len());
        } else if let Some((range, _)) = selections.first().filter(|(r, _)| !r.is_empty()) {
            let count = state.text().slice(range.clone()).len_chars();
            position = format!("{position} ({count} selected)");
        }
        let item = |words: String| div().flex_none().child(words);
        let mut bar = div()
            .flex()
            .flex_none()
            .items_center()
            .overflow_hidden()
            .gap(t.space.s3)
            .h(t.control.sm.height)
            .px(t.space.s3)
            .border_t_1()
            .border_color(t.color.border)
            .text_role(Role::Quiet, cx)
            .text_color(t.color.text_muted)
            .child(item(position))
            .child(div().flex_1());
        if text.readonly {
            bar = bar.child(item("Read-only".into()).text_color(t.color.warning));
        }
        let path = &self.document.read(cx).path;
        bar.child(item(paths::language(path).1.into()))
            .child(item(text.indent.label()))
            .child(item(text.format.encoding.label().into()))
            .child(item(text.format.line_ending.label().into()))
    }

    /// A file the editor cannot show: why, and the folder it is in. (Today's
    /// app offers "Open in IDE" here; this window is the editor.)
    fn unreadable(&self, title: &'static str, hint: String, cx: &App) -> AnyElement {
        let host = self.store.read(cx).host.clone();
        let path = self.document.read(cx).path.to_string();
        let reveal = ui::button(
            "editor-reveal",
            "Open in File Explorer",
            ui::ButtonKind::Secondary,
            cx,
        )
        .on_click(move |_, window, cx| {
            let (host, path) = (host.clone(), path.clone());
            window
                .spawn(cx, async move |cx| {
                    let asked = host
                        .call("reveal_in_explorer", serde_json::json!({ "path": path }))
                        .await;
                    if let Err(error) = asked {
                        let _ = cx.update(|window, cx| {
                            ui::toast(window, cx, ui::Tone::Danger, error)
                        });
                    }
                })
                .detach();
        });
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p(theme::get(cx).space.s6)
            .child(ui::empty_state(
                title,
                hint,
                Some(
                    div()
                        .debug_selector(|| "editor-reveal".into())
                        .child(reveal)
                        .into_any_element(),
                ),
                cx,
            ))
            .into_any_element()
    }

    fn body(&self, cx: &App) -> AnyElement {
        let t = theme::get(cx);
        let document = self.document.read(cx);
        let plain = |title: &str, hint: String, cx: &App| {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .p(theme::get(cx).space.s6)
                .child(ui::empty_state(title.to_string(), hint, None, cx))
                .into_any_element()
        };
        match &document.content {
            // Reading takes a few milliseconds; nothing flashes in for that.
            Content::Loading | Content::Unloaded { .. } => div().size_full().into_any_element(),
            Content::Failed(error) => plain("Couldn't open this file", error.clone(), cx),
            Content::Binary { bytes } => self.unreadable(
                "This file is not text",
                format!("Binary file, {}.", size_words(*bytes)),
                cx,
            ),
            Content::TooLarge { bytes } => self.unreadable(
                "This file is too large to open",
                format!(
                    "{}. The editor opens files up to {}.",
                    size_words(*bytes),
                    size_words(crate::disk::MAX_BYTES)
                ),
                cx,
            ),
            // Needs to hear clicks: drawn by `picture_body`.
            Content::Picture { .. } => div().into_any_element(),
            Content::Text(text) if document.rendered => {
                let editor = document
                    .agent
                    .preview
                    .as_ref()
                    .map_or(&text.editor, |preview| &preview.editor);
                let (store, from) = (self.store.downgrade(), document.path.clone());
                div()
                    .size_full()
                    .px(t.space.s4)
                    .py(t.space.s3)
                    .line_height(relative(theme::LINE_BODY))
                    .child(
                        TextView::markdown(
                            SharedString::from(format!("page:{}", document.path)),
                            editor.read(cx).value(),
                        )
                        .selectable(true)
                        .scrollable(true)
                        .on_link_click(move |href, _, _, cx| {
                            let (from, href) = (from.clone(), href.clone());
                            let _ = store.update(cx, |_, cx| {
                                cx.emit(EditorsEvent::Link { from, href })
                            });
                        }),
                    )
                    .into_any_element()
            }
            // While the agent writes, its coming text covers the file's own.
            Content::Text(text) => {
                let editor = document
                    .agent
                    .preview
                    .as_ref()
                    .map_or(&text.editor, |preview| &preview.editor)
                    .clone();
                let readonly = text.readonly || document.agent.preview.is_some();
                let body = Editor::new(&editor)
                    .readonly(readonly)
                    .appearance(false)
                    .bordered(false)
                    .h(relative(1.))
                    .into_any_element();
                menu::around(editor, readonly, body)
            }
        }
    }

    fn picture_body(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Content::Picture { image, size, bytes } = &self.document.read(cx).content else {
            return None;
        };
        let (image, size, bytes) = (image.clone(), *size, *bytes);
        Some(picture::view(image, size, bytes, self.actual_size, cx))
    }

    /// The comparison lasts only as long as the question it helps to answer.
    fn comparison(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !matches!(
            self.document.read(cx).problem,
            Some(Problem::Conflict { .. })
        ) {
            self.compare = None;
        }
        self.compare.as_ref().map(|compare| compare.view(cx))
    }

    pub fn toggle_compare(&mut self, cx: &mut Context<Self>) {
        if self.compare.take().is_none() {
            let document = self.document.read(cx);
            let (Some(Problem::Conflict { theirs, .. }), Some(editor)) =
                (&document.problem, document.editor())
            else {
                return;
            };
            let (name, theirs) = (paths::file_name(&document.path).to_string(), theirs.clone());
            let mine = editor.read(cx).value().to_string();
            self.compare = compare::Compare::new(&name, &theirs, &mine, cx);
        }
        cx.notify();
    }

    /// The editor is made when the file arrives (and again after a reload):
    /// follow whichever one there is.
    fn watch_cursor(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.document.read(cx).editor() else {
            return;
        };
        if self.cursor.as_ref().is_none_or(|(id, _)| *id != editor.entity_id()) {
            let watch = cx.observe(&editor, |_, _, cx| cx.notify());
            self.cursor = Some((editor.entity_id(), watch));
        }
    }
}

fn size_words(bytes: u64) -> String {
    match bytes {
        0..=1023 => format!("{bytes} bytes"),
        1024..=1_048_575 => format!("{:.0} KB", bytes as f64 / 1024.0),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}

impl Focusable for Pane {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Pane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.watch_cursor(cx);
        if let Some(editor) = self.document.read(cx).editor() {
            if self.highlighted != Some(editor.entity_id()) {
                self.highlighted = Some(editor.entity_id());
                self.highlights = Default::default();
            }
            self.highlights.update(&editor, cx);
        }
        self.reveal(window, cx);
        self.take_keyboard(window, cx);
        let header = self.header(cx).into_any_element();
        let banner = self.banner(cx);
        let body = match self.comparison(cx).or_else(|| self.picture_body(cx)) {
            Some(body) => body,
            None => self.body(cx),
        };
        let status = self
            .document
            .read(cx)
            .text()
            .filter(|_| !self.document.read(cx).rendered)
            .map(|text| self.status(text, cx).into_any_element());
        let t = theme::get(cx);
        let writing = self.document.read(cx).agent.preview.as_ref().map(|_| {
            div()
                .flex_none()
                .px(t.space.s3)
                .py(t.space.s1)
                .border_b_1()
                .border_color(t.color.border)
                .text_role(Role::Help, cx)
                .text_color(t.color.text_muted)
                .child("The agent is writing this file…")
        });
        let go_to = self.go_to.as_ref().map(|go_to| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(t.space.s2)
                .px(t.space.s3)
                .py(t.space.s1)
                .border_b_1()
                .border_color(t.color.border)
                .text_role(Role::Help, cx)
                .text_color(t.color.text_muted)
                .child("Go to line")
                .child(div().flex_1().child(ui::field(&go_to.input)))
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        this.close_go_to(window, cx);
                        cx.stop_propagation();
                    }
                }))
        });
        div()
            .key_context(crate::CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::save))
            .on_action(cx.listener(Self::save_all))
            .on_action(cx.listener(Self::toggle_wrap))
            .on_action(cx.listener(Self::open_go_to))
            .on_action(cx.listener(Self::select_next))
            .size_full()
            .flex()
            .flex_col()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .text_role(Role::Name, cx)
            .text_color(t.color.text)
            .child(header)
            .children(banner)
            .children(writing)
            .children(go_to)
            .child(div().flex_1().min_h_0().overflow_hidden().child(body))
            .children(status)
    }
}
