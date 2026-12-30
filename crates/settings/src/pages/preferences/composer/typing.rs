//! "Typing assistance" and "Starter rows", as today's tab words them.

use super::*;
use crate::store::{STARTER_PREFS, TYPING_PREFS};

const AUTOCORRECT: Loc = Loc::Pref(TYPING_PREFS, "autocorrect");
const COMPLETION: Loc = Loc::Pref(TYPING_PREFS, "completion");
const NEXT_WORD: Loc = Loc::Pref(TYPING_PREFS, "nextWord");
const LEARN: Loc = Loc::Pref(TYPING_PREFS, "learn");
const STARTERS_ON: Loc = Loc::Pref(STARTER_PREFS, "enabled");
const STARTER_MODEL: Loc = Loc::Pref(STARTER_PREFS, "model");

pub(super) fn starter_model_select(
    store: &Entity<Store>,
    window: &mut Window,
    cx: &mut Context<Preferences>,
) -> BoundSelect {
    BoundSelect::new(
        store,
        true,
        |s| {
            let chosen = s.text(&STARTER_MODEL);
            (
                model_options(s, "No model", "the stock rows stay", &chosen),
                chosen,
            )
        },
        |value| vec![(STARTER_MODEL, json!(value))],
        window,
        cx,
    )
}

impl Composer {
    pub(super) fn typing_block(&self, store: &Entity<Store>, cx: &mut Context<Preferences>) -> Block {
        let rows: [(Loc, &'static str, &'static str, &'static str, &'static str, bool); 4] = [
            (
                AUTOCORRECT,
                "autocorrect",
                "Autocorrect misspellings",
                "autocorrect spelling typos",
                "Backspace right after a fix brings your word back.",
                false,
            ),
            (
                COMPLETION,
                "completion",
                "Inline word completion",
                "typing ghost text complete",
                "The rest of the word in grey. Tab accepts it.",
                false,
            ),
            (
                NEXT_WORD,
                "next-word",
                "Next-word prediction",
                "typing ghost text predict",
                "The likely next word in grey. Tab accepts it.",
                false,
            ),
            (
                LEARN,
                "learn-words",
                "Learn the words I type",
                "typing vocabulary dictionary",
                "Kept only on this PC.",
                true,
            ),
        ];
        let mut block = Block::new("Typing assistance").tab(TAB);
        for (loc, id, label, words, hint, default) in rows {
            let s = store.read(cx);
            let (on, locked) = (s.flag(&loc, default), s.prefs_locked());
            let problem = s.failure(std::slice::from_ref(&loc));
            block = block.row(
                setting(label)
                    .words(words)
                    .hint(hint)
                    .control(controls::toggle(store, id, label, loc, on, locked.is_some()))
                    .locked(locked)
                    .problem(problem),
                cx,
            );
        }
        block
    }

    pub(super) fn starters_block(&self, store: &Entity<Store>, cx: &mut Context<Preferences>) -> Block {
        let s = store.read(cx);
        let locked = s.prefs_locked();
        let chosen = !s.text(&STARTER_MODEL).is_empty();
        let on = chosen && s.flag(&STARTERS_ON, false);
        let p_on = s.failure(&[STARTERS_ON]);
        let p_model = s.failure(&[STARTER_MODEL]);
        Block::new("Starter rows")
            .tab(TAB)
            .description("The suggestions on a project's home screen.")
            .row(
                setting("Write starter rows for each project")
                    .words("home suggestions starters")
                    .hint(if chosen {
                        "One small paid request for each project."
                    } else {
                        "Choose a model below to turn this on."
                    })
                    .control(controls::toggle(store, "starters", "Write starter rows for each project", STARTERS_ON, on, !chosen || locked.is_some()))
                    .locked(locked)
                    .problem(p_on),
                cx,
            )
            .row(
                setting("Starter row model")
                    .words("home starters model")
                    .hint("A fast, cheap one is enough.")
                    .control(ui::select(&self.selects[S_STARTER_MODEL].state).disabled(locked.is_some()))
                    .locked(locked)
                    .problem(p_model),
                cx,
            )
    }
}
