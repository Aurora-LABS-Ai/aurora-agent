//! What the tree does beyond drawing a row: its keys (as VS Code's explorer),
//! typing to jump to a name, showing a file opened from elsewhere, and which
//! indent guide belongs to the chosen file's folder.

use std::ops::Range;
use std::time::{Duration, Instant};

use gpui_kit::*;

use super::Files;

/// Letters typed closer together than this are one name being typed.
const TYPING: Duration = Duration::from_millis(800); // theme-exempt: a pause between keys, not motion

/// What has been typed to jump with.
#[derive(Default)]
pub(super) struct Typed {
    words: String,
    at: Option<Instant>,
}

/// Paths compared as Windows does: either slash, any letter case.
pub(super) fn plain(path: &str) -> String {
    path.replace('\\', "/").trim_end_matches('/').to_lowercase()
}

impl Files {
    /// The row of `path`, if it is in the list.
    fn row_of(&self, path: Option<&str>) -> Option<usize> {
        let path = path?;
        self.flat.iter().position(|r| r.node.path == path)
    }

    /// The row the keyboard is on.
    pub fn cursor(&self) -> Option<usize> {
        self.row_of(self.bookmark.borrow().cursor.as_deref())
    }

    /// The row of the file last opened or clicked; it stays filled.
    pub fn chosen(&self) -> Option<usize> {
        self.row_of(self.bookmark.borrow().chosen.as_deref())
    }

    /// The rows under the folder that holds the chosen row, and the level of
    /// their guide: that one is drawn a step stronger.
    pub(super) fn holding_guide(&self) -> Option<(Range<usize>, usize)> {
        let at = self.chosen()?;
        let depth = self.flat[at].depth;
        let level = depth.checked_sub(1)?;
        let parent = (0..at).rev().find(|&i| self.flat[i].depth < depth)?;
        let end = (at..self.flat.len())
            .find(|&i| self.flat[i].depth < depth)
            .unwrap_or(self.flat.len());
        Some((parent + 1..end, level))
    }

    /// The guides a row draws, one for each folder above it; `true` for the
    /// stronger one.
    pub fn guides(&self, index: usize) -> Vec<bool> {
        let holding = self.holding_guide();
        let depth = self.flat.get(index).map_or(0, |r| r.depth);
        (0..depth)
            .map(|level| {
                holding
                    .as_ref()
                    .is_some_and(|(rows, strong)| *strong == level && rows.contains(&index))
            })
            .collect()
    }

    pub(super) fn tree_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let stroke = &event.keystroke;
        let key = stroke.key.as_str();
        let held = stroke.modifiers.control || stroke.modifiers.alt || stroke.modifiers.platform;
        if self.flat.is_empty() || held {
            return;
        }
        if !matches!(key, "up" | "down" | "left" | "right" | "enter" | "home" | "end") {
            if let Some(typed) = stroke.key_char.as_deref() {
                if !typed.chars().any(char::is_control) && !typed.trim().is_empty() {
                    cx.stop_propagation();
                    self.jump(typed, cx);
                }
            }
            return;
        }
        cx.stop_propagation();
        // Moving ends the name being typed.
        self.typed = Typed::default();
        let last = self.flat.len() - 1;
        let Some(at) = self.cursor().or_else(|| self.chosen()) else {
            self.move_to(if key == "end" { last } else { 0 }, cx);
            return;
        };
        let node = self.flat[at].node.clone();
        let open = node.is_dir && self.bookmark.borrow().open.contains(&node.path);
        match key {
            "up" => self.move_to(at.saturating_sub(1), cx),
            "down" => self.move_to((at + 1).min(last), cx),
            "home" => self.move_to(0, cx),
            "end" => self.move_to(last, cx),
            "right" if node.is_dir && !open => self.open(node, window, cx),
            "right" if open => self.move_to((at + 1).min(last), cx),
            "left" if open => self.open(node, window, cx),
            "left" => {
                let depth = self.flat[at].depth;
                if let Some(parent) = (0..at).rev().find(|&i| self.flat[i].depth < depth) {
                    self.move_to(parent, cx);
                }
            }
            "enter" => {
                if !node.is_dir {
                    self.bookmark.borrow_mut().chosen = Some(node.path.clone());
                }
                self.open(node, window, cx)
            }
            _ => {}
        }
    }

    fn move_to(&mut self, at: usize, cx: &mut Context<Self>) {
        self.bookmark.borrow_mut().cursor = Some(self.flat[at].node.path.clone());
        self.scroll.scroll_to_item(at, ScrollStrategy::Nearest);
        cx.notify();
    }

    /// To the next row whose name begins with what was typed.
    fn jump(&mut self, typed: &str, cx: &mut Context<Self>) {
        let now = Instant::now();
        if self.typed.at.is_none_or(|at| now - at > TYPING) {
            self.typed.words.clear();
        }
        self.typed.at = Some(now);
        self.typed.words.push_str(&typed.to_lowercase());
        let count = self.flat.len();
        // A first letter moves on from the row it is on; more of the name may
        // stay there.
        let from = match self.cursor() {
            Some(at) if self.typed.words.chars().count() == 1 => at + 1,
            Some(at) => at,
            None => 0,
        };
        let found = (0..count)
            .map(|step| (from + step) % count)
            .find(|&i| {
                self.flat[i]
                    .node
                    .name
                    .to_lowercase()
                    .starts_with(&self.typed.words)
            });
        if let Some(at) = found {
            self.move_to(at, cx);
        }
    }

    /// Unfold down to the file opened from elsewhere and choose it. Goes one
    /// folder further each time a folder's rows arrive.
    pub(super) fn follow_reveal(&mut self, cx: &mut Context<Self>) {
        let Some(wanted) = self.bookmark.borrow().reveal.clone() else {
            return;
        };
        let wanted = plain(&wanted);
        let mut folder = self.project.root.clone();
        loop {
            let Some(rows) = self.tree.get(&folder) else {
                // Not read yet: this is asked again when it arrives.
                return;
            };
            let next = rows.iter().find(|row| {
                let path = plain(&row.path);
                path == wanted || (row.is_dir && wanted.starts_with(&format!("{path}/")))
            });
            let Some(next) = next.cloned() else {
                // Outside the project, or gone.
                self.bookmark.borrow_mut().reveal = None;
                return;
            };
            if plain(&next.path) == wanted {
                let mut state = self.bookmark.borrow_mut();
                state.reveal = None;
                state.chosen = Some(next.path.clone());
                state.cursor = Some(next.path.clone());
                drop(state);
                self.flatten();
                if let Some(at) = self.chosen() {
                    self.restore = false;
                    self.scroll.scroll_to_item(at, ScrollStrategy::Center);
                }
                cx.notify();
                return;
            }
            let newly = self.bookmark.borrow_mut().open.insert(next.path.clone());
            if newly || !self.tree.contains_key(&next.path) {
                if !self.requests.contains_key(&next.path) {
                    self.load(next.path.clone(), cx);
                }
            }
            folder = next.path.clone();
        }
    }
}
