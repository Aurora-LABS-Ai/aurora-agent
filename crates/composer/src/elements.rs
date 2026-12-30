//! Page elements picked with the Browser's inspector: each a pill where the
//! caret was, sent to the model in full (today's `useAgentSelectionStore.ts`).

use std::collections::BTreeMap;
use std::ops::Range;

use gpui_kit::component::input::{InlineToken, TextareaState};
use gpui_kit::{App, Context, Window};
use serde_json::{json, Value};

use crate::Composer;

const PREFIX: &str = "el:";

/// What has been picked, by the number in its pill's id: the order of picking.
/// Kept after a message is sent, for undo and for a send that fails.
#[derive(Default)]
pub(crate) struct Elements {
    picks: BTreeMap<u64, Value>,
    next: u64,
}

fn text_of<'a>(element: &'a Value, key: &str) -> Option<&'a str> {
    element[key].as_str().filter(|words| !words.is_empty())
}

/// The pill's face: the tag and the start of its words.
fn label(element: &Value) -> String {
    let tag = text_of(element, "tagName").unwrap_or("element");
    let words: String = text_of(element, "text").unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
    let words: String = words.chars().take(24).collect();
    if words.is_empty() {
        format!("<{tag}>")
    } else {
        format!("<{tag}> {words}")
    }
}

/// What the pill's tooltip shows (`selectionTooltip`).
fn tooltip(element: &Value) -> String {
    let id = text_of(element, "id").map(|id| format!("#{id}")).unwrap_or_default();
    let size = element["boundingRect"]["width"]
        .as_f64()
        .zip(element["boundingRect"]["height"].as_f64())
        .map(|(width, height)| format!("size: {}×{}", width.round(), height.round()));
    [
        Some(format!("<{}>{id}", text_of(element, "tagName").unwrap_or("element"))),
        text_of(element, "component").map(|c| format!("component: {c}")),
        text_of(element, "path").map(|p| format!("in: {p}")),
        text_of(element, "className").map(|c| format!("class: {c}")),
        size,
        text_of(element, "url").map(|u| format!("url: {u}")),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join("\n")
}

/// Same node of the same page.
fn same(one: &Value, other: &Value) -> bool {
    one["selector"] == other["selector"] && one["url"] == other["url"]
}

/// The element pills in the box, in the order they were picked: the number
/// in the id, and where the pill's text is.
fn pills(state: &TextareaState) -> Vec<(u64, Range<usize>)> {
    let mut found: Vec<_> = state
        .tokens()
        .iter()
        .filter_map(|t| Some((t.token().id().strip_prefix(PREFIX)?.parse().ok()?, t.range())))
        .collect();
    found.sort_by_key(|(number, _)| *number);
    found
}

impl Composer {
    /// Put a picked element (today's `PickedElement`) into the message. Not in
    /// Aurora Chat, and not twice. Says whether a pill was added.
    pub fn add_element(&mut self, element: Value, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.chat_surface {
            return false;
        }
        self.follow_draft(window, cx);
        let held = pills(self.input.read(cx));
        if held.iter().any(|(number, _)| self.elements.picks.get(number).is_some_and(|p| same(p, &element))) {
            return false;
        }
        let number = self.elements.next + 1;
        // Numbered again when sent; this is what copying the pill gives.
        let token = InlineToken::new(format!("{PREFIX}{number}"), format!("@element:{}", held.len() + 1))
            .with_label(label(&element));
        let space = {
            let state = self.input.read(cx);
            let value = state.value();
            value[..state.cursor()].chars().next_back().is_some_and(|c| !c.is_whitespace())
        };
        let added = self.input.update(cx, |input, cx| {
            if space {
                input.insert(" ", window, cx);
            }
            input.replace_with_token(token, window, cx)?;
            input.insert(" ", window, cx);
            Ok::<_, gpui_kit::component::input::InlineTokenError>(())
        });
        match added {
            Ok(()) => {
                self.elements.next = number;
                self.elements.picks.insert(number, element);
                cx.notify();
                true
            }
            Err(error) => {
                self.warn(&format!("That element cannot be added: {error:?}"), cx);
                false
            }
        }
    }

    /// The words with each element pill reading `@element:N`, N counted over
    /// the pills that are still there.
    pub(crate) fn words_with_element_numbers(&self, cx: &App) -> String {
        let state = self.input.read(cx);
        let mut words = state.value().to_string();
        if self.chat_surface {
            return words;
        }
        let first = self.elements_waiting() + 1;
        let mut numbered: Vec<(Range<usize>, usize)> =
            pills(state).into_iter().enumerate().map(|(at, (_, range))| (range, first + at)).collect();
        // From the end, so the earlier places stay where they are.
        numbered.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
        for (range, index) in numbered {
            words.replace_range(range, &format!("@element:{index}"));
        }
        words
    }

    /// `context.pickedElements` for the pills in the box.
    pub(crate) fn picked_elements(&self, cx: &Context<Self>) -> Vec<Value> {
        if self.chat_surface {
            return Vec::new();
        }
        let first = self.elements_waiting() + 1;
        pills(self.input.read(cx))
            .into_iter()
            .filter_map(|(number, _)| self.elements.picks.get(&number))
            .enumerate()
            .map(|(at, element)| json!({ "index": first + at, "element": element }))
            .collect()
    }

    /// The elements of the message already waiting for this reply: a second
    /// one joins it, so its numbers go on from theirs.
    fn elements_waiting(&self) -> usize {
        self.queue.waiting_elements().len()
    }

    /// Put the pills of a message taken back from the queue where its words
    /// say `@element:N`.
    pub(crate) fn restore_elements(&mut self, entries: &[Value], window: &mut Window, cx: &mut Context<Self>) {
        for entry in entries {
            let Some(index) = entry["index"].as_u64() else { continue };
            let marker = format!("@element:{index}");
            let element = entry["element"].clone();
            let Some(at) = self.input.read(cx).value().find(&marker) else { continue };
            let number = self.elements.next + 1;
            let token = InlineToken::new(format!("{PREFIX}{number}"), marker.clone()).with_label(label(&element));
            let outcome = self
                .input
                .update(cx, |input, cx| input.replace_range_with_token(at..at + marker.len(), token, window, cx));
            match outcome {
                Ok(()) => {
                    self.elements.next = number;
                    self.elements.picks.insert(number, element);
                }
                Err(error) => self.warn(&format!("An element could not be put back: {error:?}"), cx),
            }
        }
    }

    /// The saved message's pill for each element (`kind: "element"`, as
    /// today's queued message carries them).
    pub(crate) fn element_chips(entries: &[Value]) -> Vec<Value> {
        entries
            .iter()
            .map(|entry| {
                let element = &entry["element"];
                json!({
                    "kind": "element",
                    "title": label(element),
                    "value": element["selector"],
                    "path": entry["index"].to_string(),
                })
            })
            .collect()
    }

    /// The tooltip of the pill with this id, when it is an element's.
    pub(crate) fn element_tooltip(&self, id: &str) -> Option<String> {
        self.elements.picks.get(&id.strip_prefix(PREFIX)?.parse().ok()?).map(tooltip)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pill_and_its_tooltip_say_what_was_picked() {
        let element = json!({
            "tagName": "button", "text": "  Save the\n draft of this very long name  ", "id": "save",
            "className": "primary", "path": "main > form", "url": "http://localhost:1/", "component": "SaveBar",
            "boundingRect": { "x": 1, "y": 2, "width": 120.4, "height": 32 },
        });
        assert_eq!(label(&element), "<button> Save the draft of this v");
        assert_eq!(
            tooltip(&element),
            "<button>#save\ncomponent: SaveBar\nin: main > form\nclass: primary\nsize: 120×32\nurl: http://localhost:1/"
        );
        assert_eq!(label(&json!({ "tagName": "img", "text": null })), "<img>");
    }
}
