//! Prompt refine and the composer assists that share its model.

use super::*;
use aurora_theme::TextRole as _;

impl Composer {
    pub(super) fn refine_block(&self, store: &Entity<Store>, cx: &mut Context<Preferences>) -> Block {
        let s = store.read(cx);
        let locked = s.prefs_locked();
        let on = s.flag(&REFINE_ON, false);
        let model = s.text(&REFINE_MODEL);
        let paths = refine_paths_set(s);
        let device = or(&s.text(&REFINE_DEVICE), "gpu").to_string();
        let p_on = s.failure(&[REFINE_ON]);
        let p_model = s.failure(&[REFINE_MODEL]);
        let p_dir = s.failure(&[LLAMA_DIR]);
        let p_gguf = s.failure(&[GGUF]);
        let p_format = s.failure(&[CHAT_FORMAT]);
        let p_device = s.failure(&[REFINE_DEVICE]);

        let mut block = Block::new("Prompt refine")
            .tab(TAB)
            .row(
                setting("Enable prompt refine")
                    .hint("A ✦ button that rewrites your draft more clearly.")
                    .control(controls::toggle(store, "refine-on", "Enable prompt refine", REFINE_ON, on, locked.is_some()))
                    .locked(locked)
                    .problem(p_on),
                cx,
            );
        if !on || locked.is_some() {
            // Chat titles and the assists share the local model, so its setup
            // stays reachable through the composer assists below.
            return block;
        }
        block = block.row(
            setting("Refine model")
                .hint(if model.is_empty() {
                    "Runs on this PC."
                } else {
                    "One small paid request each time you use it."
                })
                .control(ui::select(&self.selects[S_REFINE_MODEL].state))
                .problem(p_model),
            cx,
        );
        if !model.is_empty() {
            return block;
        }

        let checking = self.checking;
        let (badge, message) = match &self.checked {
            None => (None, None),
            Some(Ok(found)) => (Some(found.ready), Some((found.ready, found.message.clone()))),
            Some(Err(error)) => (Some(false), Some((false, error.clone()))),
        };
        let target = cx.entity();
        let validate_store = store.clone();
        let validate = ui::button(
            "refine-validate",
            if checking { "Checking…" } else { "Validate" },
            ui::ButtonKind::Primary,
            cx,
        )
        .loading(checking)
        .disabled(!paths)
        .on_click(move |_, _, cx| {
            target.update(cx, |this, cx| this.composer.validate(&validate_store, cx));
        });
        let gap = aurora_theme::get(cx).space.s2;
        let mut check = setting("Check setup")
            .words("validate ready")
            .hint("Looks for the program and the model.")
            .control(
                div()
                    .flex()
                    .items_center()
                    .gap(gap)
                    .children(badge.map(|ready| {
                        if ready {
                            ui::badge("Ready", ui::Tone::Success, cx)
                        } else {
                            ui::badge("Not ready", ui::Tone::Warning, cx)
                        }
                    }))
                    .child(validate),
            );
        if let Some((ready, message)) = message {
            check = if ready {
                let t = aurora_theme::get(cx);
                check.below(
                    div()
                        .text_role(aurora_theme::Role::Help, cx)
                        .text_color(t.color.text_subtle)
                        .child(message),
                )
            } else {
                check.problem(Some(message))
            };
        }

        block
            .row(
                setting("llama.cpp folder")
                    .hint("Contains llama-completion.exe.")
                    .control(self.path(store, F_LLAMA, "browse-llama", Pick::Folder, "Select the llama.cpp folder (with llama-completion.exe)", LLAMA_DIR, false, cx))
                    .problem(p_dir)
                    .stacked(),
                cx,
            )
            .row(
                setting("Model (.gguf)")
                    .hint("A small one works best, like Qwen2.5-0.5B-Instruct.")
                    .control(self.path(store, F_GGUF, "browse-gguf", Pick::File, "Select a GGUF model", GGUF, false, cx))
                    .problem(p_gguf)
                    .stacked(),
                cx,
            )
            .row(
                setting("Chat format")
                    .hint(CHAT_FORMAT_HINT)
                    .control(ui::select(&self.selects[S_FORMAT].state))
                    .problem(p_format),
                cx,
            )
            .row(
                setting("Device")
                    .words("GPU CPU")
                    .hint("GPU needs a CUDA build of llama.cpp.")
                    .control(controls::choice(
                        store,
                        "refine-device",
                        "Refine device",
                        &[("gpu", "GPU"), ("cpu", "CPU")],
                        &device,
                        false,
                        |v| vec![(REFINE_DEVICE, json!(v))],
                    ))
                    .problem(p_device),
                cx,
            )
            .row(check, cx)
    }

    pub(super) fn assists_block(&self, store: &Entity<Store>, cx: &mut Context<Preferences>) -> Block {
        let s = store.read(cx);
        let locked = s.prefs_locked();
        let paths = refine_paths_set(s);
        let model = s.text(&SUGGEST_MODEL);
        let ready = !model.is_empty() || paths;
        let polish = s.flag(&POLISH, false);
        let suggest = s.flag(&SUGGEST, false);
        let p_polish = s.failure(&[POLISH]);
        let p_suggest = s.failure(&[SUGGEST]);
        let p_model = s.failure(&[SUGGEST_MODEL]);
        Block::new("Composer assists")
            .tab(TAB)
            .row(
                setting("Polish voice dictation")
                    .hint(if paths {
                        "Adds punctuation and drops filler words."
                    } else {
                        "Set the llama.cpp folder and model above first."
                    })
                    .control(controls::toggle(store, "polish", "Polish voice dictation with the local model", POLISH, polish, !paths || locked.is_some()))
                    .locked(locked)
                    .problem(p_polish),
                cx,
            )
            .row(
                setting("Suggest quick replies")
                    .hint("A few short answers to click after each reply.")
                    .control(controls::toggle(store, "suggest", "Suggest quick replies after each response", SUGGEST, suggest, !ready || locked.is_some()))
                    .locked(locked)
                    .problem(p_suggest),
                cx,
            )
            .row(
                setting("Quick reply model")
                    .hint(if !model.is_empty() {
                        "One small paid request after every reply."
                    } else if paths {
                        "Runs on this PC, with the model from Prompt refine."
                    } else {
                        "Choose a model to turn this on."
                    })
                    .control(ui::select(&self.selects[S_SUGGEST_MODEL].state).disabled(locked.is_some()))
                    .locked(locked)
                    .problem(p_model),
                cx,
            )
    }
}
