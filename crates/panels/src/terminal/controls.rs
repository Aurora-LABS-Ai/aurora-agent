use aurora_theme::{Role, TextRole};
use super::*;
use aurora_theme as theme;
use aurora_ui::{
    self as ui,
    menu::{self, DropdownMenu as _},
    Disableable as _,
};
use gpui_kit::prelude::FluentBuilder as _;

impl Terminal {
    fn toolbar(&self, cx: &Context<Self>) -> AnyElement {
        let t = theme::get(cx);
        let c = t.color;
        let choices = self.profiles.clone();
        let loading = self.loading;
        let weak = cx.weak_entity();
        let add = ui::icon_button(
            "create-shell",
            ui::Name::Plus,
            "New terminal",
            t.control.sm,
            cx,
        )
        .dropdown_menu(move |mut m, _, _| {
            if choices.is_empty() {
                m = m.item(
                    menu::item(if loading {
                        "Looking for shells…"
                    } else {
                        "No shells found — scan in Settings → Tools."
                    })
                    .disabled(true),
                );
            }
            for p in &choices {
                let owner = weak.clone();
                let p = p.clone();
                let (label, exe) = (p.label.clone(), p.exe.clone());
                m = m.item(
                    menu::PopupMenuItem::element(move |_, _| {
                        div()
                            .id("shell-choice")
                            .w_full()
                            .tooltip(ui::tooltip(exe.clone()))
                            .child(label.clone())
                    })
                    .icon(menu::mark(ui::Name::Terminal))
                    .on_click(move |_, window, cx| {
                        let _ = owner.update(cx, |t, cx| {
                            t.create(&p.id, &p.label, cx);
                            t.focus(window, cx);
                        });
                    }),
                );
            }
            let owner = weak.clone();
            m.separator()
                .item(menu::act(ui::Name::Retry, "Refresh shells").on_click(move |_, _, cx| {
                    let _ = owner.update(cx, |t, cx| t.reload(cx));
                }))
        });
        // Read again as the pointer reaches the button: the menu shows the shells as they are now.
        let add = div()
            .id("new-shell-area")
            .debug_selector(|| "new-shell-area".into())
            .on_hover(cx.listener(|t, over: &bool, _, cx| {
                if *over {
                    t.reload(cx)
                }
            }))
            .child(add);
        let row = ui::scroll_row("shells")
            .gap(t.space.half)
            .on(c.conversation)
            .track(&self.strip)
            .show(self.active, self.shells.len())
            .children_drag()
            .children(self.shells.iter().enumerate().map(|(i, s)| {
                let key = s.key;
                let title = if let Some(code) = s.exit {
                    format!("{} · exit {code}", s.spec.title)
                } else {
                    s.spec.title.clone()
                };
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .rounded(t.radius.md)
                    .when(i == self.active, |d| d.bg(c.selected))
                    .child(
                        ui::nav_item(
                            ("shell", key),
                            if s.spec.agent {
                                ui::Name::TerminalWatch
                            } else {
                                ui::Name::Terminal
                            },
                            title,
                            i == self.active,
                            cx,
                        )
                        .w_auto()
                        .max_w(theme::DOCK_TAB_MAX_WIDTH)
                        .px(t.space.s2)
                        .gap(t.space.s1h)
                        .h(t.control.md.height)
                        .text_role(Role::Quiet, cx)
                        .bg(c.transparent)
                        .border_color(c.transparent)
                        .on_click(cx.listener(move |t, _, w, cx| {
                            t.activate(i, cx);
                            t.focus(w, cx);
                        })),
                    )
                    .child(
                        ui::icon_button(
                            ("kill", key),
                            ui::Name::Close,
                            format!("Close {}", s.spec.title),
                            t.control.xs,
                            cx,
                        )
                        .disabled(s.checking)
                        .on_click(cx.listener(move |t, _, w, cx| t.request_close(key, w, cx))),
                    )
            }));
        div()
            .flex_none()
            .flex()
            .items_center()
            .w_full()
            .gap(t.space.s1)
            .p(t.space.s1)
            .child(div().flex_1().min_w_0().child(row))
            .child(add)
            .into_any_element()
    }
}
impl Render for Terminal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        let c = t.color;
        let mut root = div()
            .size_full()
            .flex()
            .flex_col()
            .min_w_0()
            .overflow_hidden()
            .bg(c.conversation)
            .text_color(c.text)
            .text_role(Role::Name, cx)
            .child(self.toolbar(cx));
        if let Some(e) = &self.profile_error {
            root = root.child(
                div()
                    .flex_none()
                    .px(t.space.s2)
                    .child(ui::inline_error(e.clone(), cx)),
            );
        }
        let Some(s) = self.current() else {
            let button = ui::button("new-shell", "New terminal", ui::ButtonKind::Secondary, cx)
                .on_click(cx.listener(|t, _, w, cx| {
                    t.create("pwsh", "PowerShell", cx);
                    t.focus(w, cx);
                }));
            return root.child(ui::empty_state("No terminal open","Terminals start in this chat’s project folder and keep running while you work elsewhere in the window.",Some(button.into_any_element()),cx));
        };
        let mut body = div()
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            // Today's terminal sits 16px in from the left.
            .pl(t.space.s4)
            .pr(t.space.s2)
            .py(t.space.s1)
            .overflow_hidden()
            .child(self.surface(window, cx));
        if !s.printed && s.exit.is_none() && s.error.is_none() {
            let where_at = s
                .spec
                .cwd
                .as_ref()
                .map(|f| format!(" in {f}"))
                .unwrap_or_default();
            body = body.child(
                div()
                    .absolute()
                    .top(t.space.s2)
                    .left(t.space.s2)
                    .text_color(c.text_muted)
                    .child(format!("Starting {}{where_at}…", s.spec.title)),
            );
        }
        root = root.child(body);
        if let Some(e) = &s.error {
            root = root.child(
                div()
                    .flex_none()
                    .px(t.space.s2)
                    .pb(t.space.s1)
                    .debug_selector(|| "terminal-error".into())
                    .child(ui::inline_error(e.clone(), cx)),
            );
        }
        let missed = self.with_screen(|s| s.missed()).unwrap_or_default();
        let mut footer = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(t.space.s2)
            .px(t.space.s2)
            .py(t.space.s1)
            .flex_none()
            .border_t(theme::stroke::HAIRLINE)
            .border_color(c.border)
            .text_role(Role::Quiet, cx)
            .text_color(c.text_muted);
        if let Some(note) = self.exit_note() {
            footer = footer.child(note);
        }
        if s.exit.is_some() || s.error.is_some() {
            let key = s.key;
            footer = footer.child(
                ui::button("restart-shell", "Restart", ui::ButtonKind::Secondary, cx).on_click(
                    cx.listener(move |t, _, w, cx| {
                        let Some(s) = t.find(key) else {
                            return;
                        };
                        if s.id.is_some() && s.exit.is_none() {
                            s.error = None;
                            t.connect(t.active, cx);
                        } else {
                            let mut spec = s.spec.clone();
                            spec.agent = false;
                            t.remove(key, cx);
                            t.add(spec, None, cx);
                        }
                        t.focus(w, cx);
                    }),
                ),
            );
        }
        if missed > 0 {
            let label = if missed == 1 {
                "1 new line".into()
            } else {
                format!("{missed} new lines")
            };
            footer = footer.child(
                ui::button("jump-shell", label, ui::ButtonKind::Secondary, cx)
                    .tooltip("Jump to the newest line (Ctrl+Shift+End)")
                    .on_click(cx.listener(|t, _, w, cx| {
                        if let Some(g) = t.grid() {
                            g.lock().end();
                        }
                        t.focus(w, cx);
                        cx.notify();
                    })),
            );
        }
        root.child(
            footer.child(div().flex_1()).child(
                div()
                    .id("limit")
                    .tooltip(ui::tooltip(
                        "Ctrl+click opens links · Ctrl++ / − changes text size · Ctrl+0 resets",
                    ))
                    .child("Scrollback: 10,000 lines"),
            ),
        )
    }
}
