use aurora_theme::{Role, TextRole};
use super::{Dock, Id, Kind, Tab};
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::component::{spinner::Spinner, Sizable as _};
use gpui_kit::*;
use super::Mark;

impl Kind {
    pub(crate) fn icon(self) -> ui::Name {
        use ui::Name;
        match self {
            Self::New | Self::Browser => Name::Browser,
            Self::Files => Name::Files,
            Self::Terminal => Name::Terminal,
            Self::Canvas | Self::Artifact => Name::PanelRight,
            Self::Review => Name::Review,
            Self::Agents | Self::Agent => Name::Users,
            Self::Phone => Name::Phone,
            Self::Memory => Name::Database,
            Self::File => Name::FileRead,
            Self::Project => Name::Folder,
            Self::Session => Name::Sliders,
            Self::Chat => Name::Chat,
        }
    }
}

#[derive(Clone)]
struct DragTab {
    id: Id,
    owner: EntityId,
    label: SharedString,
}

impl Render for DragTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        ui::card(cx).max_w(theme::MENU_WIDTH).p(t.space.s2)
            .text_role(Role::Strong, cx).text_color(t.color.text).truncate().child(self.label.clone())
    }
}

impl Dock {
    fn on_strip_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let m = e.keystroke.modifiers;
        if m.alt || m.control || m.platform { return; }
        if self.layout.navigate(&e.keystroke.key, m.shift) {
            self.sync(window, cx);
            self.focus.focus(window, cx);
            cx.stop_propagation();
        }
    }

    fn pill(&self, id: Id, tab: &Tab, selected: bool, window: &mut Window, cx: &Context<Self>) -> AnyElement {
        let t = theme::get(cx);
        let c = t.color;
        let doc = self.documents.get(&id);
        let icon = doc.map_or(tab.kind.icon(), |d| d.icon);
        let label: SharedString = if doc.is_some_and(|d| d.dirty) {
            format!("● {}",tab.title).into()
        } else { tab.title.clone().into() };
        let owner = cx.entity_id();
        let tab_kind = tab.kind;
        let mark = matches!(tab.kind, Kind::Agent | Kind::Chat).then(|| self.marked(&tab.key)).flatten();
        // In a narrow panel the chosen tab's name gives way, so the tab itself
        // stays whole between the row's arrows.
        let room = self.strip.bounds().size.width;
        let at = self.tabs().position(|(of, _)| *of == id).unwrap_or(0);
        let arrows = usize::from(at > 0) + usize::from(self.tabs().nth(at + 1).is_some());
        let cap = (selected && room > px(0.) && arrows > 0)
            // Less the space between it and the arrow's side.
            .then(|| ui::scroll_row_room(room, arrows, cx) - t.space.half);
        // A tooltip only for a name that does not fit: what is left of the
        // widest a tab may be after its padding, icon and gap.
        let cut = {
            let text = t.roles.get(Role::Strong);
            let mut face = window.text_style().font();
            face.family = text.font.clone();
            face.weight = text.weight;
            let run = TextRun {
                len: label.len(),
                font: face,
                color: c.text,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let wide = window.text_system().shape_line(label.clone(), text.size, &[run], None).width;
            // The chosen tab of a narrow row is narrower still: its close
            // button and mark share the width it is cut to.
            let button = cap.map_or(theme::DOCK_TAB_MAX_WIDTH, |cap| {
                let marked = mark.map_or(px(0.), |_| theme::icon::MD + t.space.s1);
                (cap - t.control.xs.height - t.space.s1 - marked).min(theme::DOCK_TAB_MAX_WIDTH)
            });
            wide > button - t.space.s2 * 2. - theme::icon::LG - t.space.s1h - theme::stroke::HAIRLINE * 2.
        };
        // A file's tab wears its own icon.
        let main = match tab.kind {
            Kind::File => crate::file_row::file_button(
                ("panel", id),
                ui::file_icon(tab.key.clone()),
                label.clone(),
                selected,
                cx,
            ),
            _ => ui::nav_item(("panel", id), icon, label.clone(), selected, cx),
        }
            .flex_shrink(1.).min_w_0()
            .w_auto().max_w(theme::DOCK_TAB_MAX_WIDTH).px(t.space.s2).gap(t.space.s1h)
            .border_color(c.transparent).rounded(t.radius.pill).text_role(Role::Strong, cx)
            .tab_stop(selected)
            .when(selected, |button| button.bg(c.transparent).track_focus(&self.focus))
            .on_click(cx.listener(move |dock, _, window, cx| dock.select(id, window, cx)));
        // Several browser tabs are told apart by their page's key.
        let page = (tab.kind == Kind::Browser && !tab.key.is_empty()).then(|| tab.key.clone());
        div().id(("panel-pill", id))
            .debug_selector(move || match &page {
                Some(page) => format!("{}:{page}", tab_kind.label()),
                None => tab_kind.label().into(),
            })
            .flex().flex_none().items_center()
            .rounded(t.radius.pill).pr(t.space.s1)
            .when_some(cap, |p, cap| p.max_w(cap))
            .when(selected, |p| p.bg(c.selected))
            .drag_over::<DragTab>(move |s, _, _, _| s.bg(c.field_on))
            .on_drop(cx.listener(move |dock, drag: &DragTab, window, cx| {
                if drag.owner == owner && drag.id != id {
                    dock.layout.move_to(drag.id, id);
                    dock.sync(window, cx);
                }
            }))
            .child(div().id(("panel-drag", id)).flex().min_w_0()
                .on_drag(DragTab { id, owner, label: label.clone() }, |drag, _, _, cx| cx.new(|_| drag.clone()))
                .when(cut, |d| d.tooltip(ui::tooltip(label)))
                .child(main))
            .children(mark.map(|mark| {
                let slot = div().flex_none().pr(t.space.s1);
                match mark {
                    Mark::Running => slot.child(Spinner::new().xsmall().color(c.accent)),
                    Mark::Done => slot.child(div().size(t.space.s1h).rounded(t.radius.pill).bg(c.added)),
                    Mark::Failed => slot.child(div().size(t.space.s1h).rounded(t.radius.pill).bg(c.removed)),
                }
            }))
            .child(ui::icon_button(("panel-close", id), ui::Name::Close, format!("Close {}", tab.title), t.control.xs, cx)
                .on_click(cx.listener(move |dock, _, window, cx| dock.close(id, window, cx))))
            .into_any_element()
    }

    pub(super) fn header(&self, window: &mut Window, cx: &Context<Self>) -> AnyElement {
        let t = theme::get(cx);
        let button_size = t.control.sm;
        let active = self.active();
        // The shared row: arrows where there is more, the plain wheel, the chosen
        // tab brought into view. Tabs are dragged to reorder, not to scroll.
        let at = self.tabs().position(|(i, _)| active == Some(*i)).unwrap_or(0);
        let titles: Vec<String> = self.tabs().map(|(_, tab)| tab.title.clone()).collect();
        let strip = ui::scroll_row("panel-tabs")
            .gap(t.space.half)
            .on(t.color.rail)
            .track(&self.strip)
            // The width too: the chosen tab is cut to it, a frame after it.
            .show(at, (titles, f32::from(self.strip.bounds().size.width) as u32))
            .children_drag()
            .children({
                let mut pills: Vec<AnyElement> = self
                    .tabs()
                    .map(|(i, tab)| self.pill(*i, tab, active == Some(*i), window, cx).into_any_element())
                    .collect();
                // A closing tab folds where it stood, so its neighbours do not jump.
                for (ghost, icon, title, place) in &self.leaving {
                    let folding = div()
                        .debug_selector(|| "leaving".into())
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(t.space.s1h)
                    .px(t.space.s2)
                    .overflow_hidden()
                    .text_role(Role::Strong, cx)
                    .child(ui::icon(*icon).size(theme::icon::SM))
                    .child(div().truncate().child(title.clone()))
                    .with_animation(("panel-leaving", *ghost), Animation::new(theme::motion::EXIT), |d, gone| {
                        d.opacity(1. - gone).max_w(theme::DOCK_TAB_MAX_WIDTH * (1. - gone))
                    });
                    pills.insert((*place).min(pills.len()), folding.into_any_element());
                }
                pills
            });
        let expand = if self.expanded() { "Restore panel width" } else { "Expand panel" };
        let buttons = div().flex().flex_none().items_center().gap(t.space.s1).ml_auto()
            .child(ui::icon_button("panel-new", ui::Name::Plus, "New tab (Ctrl+T)", button_size, cx)
                .on_click(cx.listener(|dock, _, window, cx| { dock.open(Tab::panel(Kind::New), window, cx); })))
            .child(ui::icon_button("panel-expand", ui::Name::ChevronsLeft, expand, button_size, cx)
                .when(self.expanded(), |b| b.bg(t.color.field_on).text_color(t.color.accent))
                .on_click(cx.listener(|dock, _, _, cx| {
                    dock.layout.expanded = !dock.layout.expanded;
                    cx.notify();
                })))
            .child(ui::icon_button("panel-hide", ui::Name::Close, "Close panel", button_size, cx)
                .on_click(cx.listener(|dock, _, _, cx| dock.hide(cx))));
        // In a narrow panel the buttons take a line of their own, so the row
        // of tabs keeps room for the chosen one.
        div().debug_selector(|| "dock-head".into()).flex().flex_none().flex_wrap().items_center().w_full()
            .py(t.space.s1h).px(t.space.s2).gap(t.space.s1)
            .child(
                div()
                    .debug_selector(|| "strip".into())
                    .flex_basis(theme::MENU_WIDTH * 0.75)
                    .flex_grow(1.0)
                    .min_w_0()
                    .on_key_down(cx.listener(Self::on_strip_key))
                    .child(strip),
            )
            .child(buttons)
            .into_any_element()
    }
}
