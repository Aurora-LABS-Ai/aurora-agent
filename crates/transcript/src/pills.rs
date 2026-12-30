//! The pills inside a sent message, drawn behind its words. The words are one
//! piece of selectable text, and that part gives nobody its line positions, so
//! this lays the same words out once more, unseen, and draws a pill where each
//! mark falls. One that wraps is drawn in a piece per line.

use std::ops::Range;

use aurora_theme as theme;
use aurora_ui::{self as ui, Name};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::mentions::{Chip, Mark, Stands};

/// The icon a chip of this kind wears, in the words and over them.
pub(crate) fn chip_icon(kind: &str) -> Name {
    match kind {
        "rule" => Name::Shield,
        "mcp" => Name::Plug,
        "image" => Name::Images,
        "element" => Name::BrowserClick,
        _ => Name::Book,
    }
}

/// One pill in the words.
struct Pill {
    range: Range<usize>,
    stands: Stands,
    kind: String,
    title: String,
    hint: Option<SharedString>,
}

pub(crate) struct Pills {
    id: ElementId,
    key: String,
    words: StyledText,
    pills: Vec<Pill>,
}

impl Pills {
    pub fn new(key: &str, words: &str, marks: &[Mark], chips: &[Chip]) -> Self {
        let pills = marks.iter().map(|mark| {
            let chip = match mark.stands {
                Stands::Chip(n) => chips.get(n),
                _ => None,
            };
            Pill {
                range: mark.range.clone(),
                stands: mark.stands.clone(),
                kind: chip.map(|chip| chip.kind.clone()).unwrap_or_default(),
                title: chip.map(|chip| chip.title.clone()).unwrap_or_default(),
                hint: chip.and_then(|chip| chip.hint.clone()).map(SharedString::from),
            }
        });
        Self {
            id: SharedString::from(format!("pills:{key}")).into(),
            key: key.to_string(),
            pills: pills.collect(),
            words: StyledText::new(words.to_string()),
        }
    }
}

/// Where `range` stands, a piece per line: a letter is on the line its end is on.
fn pieces(layout: &TextLayout, text: &str, range: &Range<usize>, left: Pixels) -> Vec<(Point<Pixels>, Pixels)> {
    let mut found: Vec<(Point<Pixels>, Pixels)> = Vec::new();
    let Some(mut at) = layout.position_for_index(range.start) else {
        return found;
    };
    for (offset, letter) in text[range.clone()].char_indices() {
        let Some(end) = layout.position_for_index(range.start + offset + letter.len_utf8()) else {
            break;
        };
        let start = if end.y > at.y { point(left, end.y) } else { at };
        match found.last_mut() {
            Some((from, width)) if from.y == end.y => *width = end.x - from.x,
            _ => found.push((start, end.x - start.x)),
        }
        at = end;
    }
    found
}

impl Element for Pills {
    type RequestLayoutState = ();
    type PrepaintState = Vec<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        self.words.request_layout(id, inspector, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<AnyElement> {
        self.words.prepaint(id, inspector, bounds, &mut (), window, cx);
        let layout = self.words.layout().clone();
        let text = layout.text();
        // A hair of the line stays free, so two lines of pills do not touch.
        let height = layout.line_height() - theme::stroke::HAIRLINE * 2.0;
        let mut drawn = Vec::new();
        for (n, pill) in self.pills.iter().enumerate() {
            for (part, (at, width)) in pieces(&layout, &text, &pill.range, bounds.left()).into_iter().enumerate() {
                let icon = (part == 0).then(|| match &pill.stands {
                    Stands::Path(path) if path.ends_with(['/', '\\']) => {
                        ui::folder_icon(path.clone(), false).size(theme::icon::SM).into_any_element()
                    }
                    Stands::Path(path) => ui::file_icon(path.clone()).size(theme::icon::SM).into_any_element(),
                    Stands::Terminal => ui::icon(Name::Terminal).size(theme::icon::SM).into_any_element(),
                    Stands::Element => ui::icon(Name::BrowserClick).size(theme::icon::SM).into_any_element(),
                    Stands::Chip(_) => ui::icon(chip_icon(&pill.kind)).size(theme::icon::SM).into_any_element(),
                });
                let t = theme::get(cx);
                let selector = format!("pill-{}-{n}", self.key);
                let mut element = ui::pill(false, cx)
                    .id(ElementId::NamedInteger("pill".into(), (n * 16 + part) as u64))
                    .debug_selector(move || selector.clone())
                    .w(width)
                    .h(height)
                    .flex()
                    .items_center()
                    .pl(t.space.s1)
                    .text_color(t.color.text_subtle)
                    .children(icon)
                    .when_some(pill.hint.clone(), |this, hint| {
                        this.tooltip(ui::element_tooltip(pill.title.clone(), hint))
                    })
                    .into_any_element();
                element.layout_as_root(size(width, height).map(AvailableSpace::Definite), window, cx);
                element.prepaint_at(point(at.x, at.y + theme::stroke::HAIRLINE), window, cx);
                drawn.push(element);
            }
        }
        drawn
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        drawn: &mut Vec<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        for pill in drawn {
            pill.paint(window, cx);
        }
    }
}
