//! The moments that light the strips, and the live effects.

use super::*;

impl Lights {
    pub(super) fn moments_block(&self, settings: &Value, list: &[Value], cx: &mut Context<Self>) -> Block {
        let t = theme::get(cx).clone();
        let mut block =
            Block::new("Moments").description("Higher rows win when two want the same strip.");
        for moment in settings["moments"].as_array().into_iter().flatten() {
            let Some(&(kind, label, hint)) = MOMENTS.iter().find(|m| moment["kind"] == m.0) else {
                continue;
            };
            let on = moment["enabled"] == true;
            let page = cx.entity();
            let target = self.target_control(
                kind,
                &moment["target"],
                list,
                move |s, value| {
                    if let Some(moments) = s["moments"].as_array_mut() {
                        for m in moments.iter_mut().filter(|m| m["kind"] == kind) {
                            m["target"] = value.clone();
                        }
                    }
                },
                cx,
            );
            let picker = |field: &str, words: &'static str| {
                self.pickers
                    .get(&format!("{kind}.{field}"))
                    .map(|state| ColorPicker::new(state).accessibility_label(words))
            };
            let test = {
                let page = page.clone();
                ui::button(
                    SharedString::from(format!("test-{kind}")),
                    "Test",
                    ui::ButtonKind::Secondary,
                    cx,
                )
                .disabled(list.is_empty())
                .on_click(move |_, _, cx| {
                    page.update(cx, |this, cx| this.ask("test", kind.to_string(), cx));
                })
            };
            let enabled = {
                let page = page.clone();
                ui::switch(SharedString::from(format!("moment-{kind}")), on, label).on_change(
                    move |on, _, cx| {
                        page.update(cx, |this, cx| {
                            this.change_moment(kind, "enabled", json!(on), cx)
                        });
                    },
                )
            };
            let controls = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(t.space.s2)
                .children(target)
                .children(picker("colour", "Colour"))
                .children(picker("failColour", "Failed command colour"))
                .children(
                    self.effects
                        .get(kind)
                        .map(|state| ui::select(state).width(theme::MENU_WIDTH * 0.6)),
                )
                .child(test)
                .child(enabled);
            block = block.row(
                setting(label)
                    .words("moment colour effect breathe flash test")
                    .hint(hint)
                    // Under the words at the card's width, so it can wrap.
                    .below(controls),
                cx,
            );
        }
        block
    }

    pub(super) fn live_block(&self, settings: &Value, list: &[Value], cx: &mut Context<Self>) -> Block {
        let t = theme::get(cx).clone();
        let mut block = Block::new("Live").description("Shown while no moment uses the strip.");
        let rows: [(&str, &str, &str, &str, &str); 3] = [
            ("streamBreathe", "streamStrips", "Breathe with the reply", "Brightness follows how fast the reply arrives.", "stream streaming brightness"),
            ("background", "backgroundStrips", "Background work", "Brighter the more chats work at once.", "sub-agents background running"),
            ("contextGauge", "contextStrips", "Context gauge", "Green to red as the open chat fills up.", "context window tokens fill"),
        ];
        for (switch, strips_key, label, hint, words) in rows {
            let on = settings["live"][switch] == true;
            let target = self.target_control(
                strips_key,
                &settings["live"][strips_key],
                list,
                move |s, value| s["live"][strips_key] = value,
                cx,
            );
            let page = cx.entity();
            let toggle = ui::switch(SharedString::from(format!("live-{switch}")), on, label)
                .on_change(move |on, _, cx| {
                    page.update(cx, |this, cx| {
                        this.change(|s| s["live"][switch] = json!(on), cx)
                    });
                });
            block = block.row(
                setting(label)
                    .words(words)
                    .hint(hint)
                    .control(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.space.s2)
                            .children(target)
                            .child(toggle),
                    ),
                cx,
            );
        }
        block
    }
}
