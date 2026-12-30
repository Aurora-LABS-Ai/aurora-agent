//! The rail's open cards, each level with its own cell.
//!
//! Where a card goes depends on how tall it is and on the cards under it. All of
//! them are laid out first and placed after, in the same frame: placed with the
//! height of the frame before, a card that grew ("Show more") hung down over the
//! message box for a moment and took its button away from under the pointer.
use super::rail::{tops, Measured};
use super::rail_layout::EDGE;
use aurora_theme as theme;
use gpui_kit::*;
use std::{cell::RefCell, rc::Rc};

pub(super) struct Beside {
    /// By the id of the agent, in the order `tops` stacks them.
    cards: Vec<(String, AnyElement)>,
    measured: Rc<RefCell<Measured>>,
}

pub(super) fn beside(cards: Vec<(String, AnyElement)>, measured: Rc<RefCell<Measured>>) -> Beside {
    Beside { cards, measured }
}

impl Element for Beside {
    type RequestLayoutState = Vec<LayoutId>;
    /// Which cards have a cell to stand beside; only those are drawn.
    type PrepaintState = Vec<bool>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Vec<LayoutId>) {
        // Each by itself, so that no card gives way to another.
        let own = || Style { position: Position::Absolute, display: Display::Flex, ..Style::default() };
        let cards: Vec<LayoutId> = self
            .cards
            .iter_mut()
            .map(|(_, card)| {
                let inside = card.request_layout(window, cx);
                window.request_layout(own(), [inside], cx)
            })
            .collect();
        (window.request_layout(own(), cards.iter().copied(), cx), cards)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        layouts: &mut Vec<LayoutId>,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<bool> {
        let laid: Vec<Bounds<Pixels>> = layouts.iter().map(|id| window.layout_bounds(*id)).collect();
        let room = window.viewport_size();
        // The cells are drawn before anything that floats, so these are this frame's.
        let places: Vec<Option<Point<Pixels>>> = {
            let mut measured = self.measured.borrow_mut();
            for ((id, _), bounds) in self.cards.iter().zip(&laid) {
                measured.cards.insert(id.clone(), f32::from(bounds.size.height));
            }
            let ids: Vec<String> = self.cards.iter().map(|(id, _)| id.clone()).collect();
            let tops = tops(&ids, &measured, f32::from(room.height));
            self.cards
                .iter()
                .zip(&laid)
                .map(|((id, _), bounds)| {
                    let top = tops.iter().find(|(card, _)| card == id)?.1;
                    let centre = measured.cell(id)?.0;
                    let left = px(centre + f32::from(theme::ICON_RAIL_WIDTH) / 2. + EDGE);
                    let most = point(room.width - bounds.size.width, room.height - bounds.size.height);
                    Some(point(left.min(most.x).max(Pixels::ZERO), px(top).min(most.y).max(Pixels::ZERO)))
                })
                .collect()
        };
        self.cards
            .iter_mut()
            .zip(&laid)
            .zip(&places)
            .map(|(((_, card), bounds), place)| {
                let Some(place) = place else { return false };
                let by = *place - bounds.origin;
                window.with_element_offset(point(by.x.round(), by.y.round()), |window| card.prepaint(window, cx));
                true
            })
            .collect()
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Vec<LayoutId>,
        placed: &mut Vec<bool>,
        window: &mut Window,
        cx: &mut App,
    ) {
        for ((_, card), _) in self.cards.iter_mut().zip(placed.iter()).filter(|(_, placed)| **placed) {
            card.paint(window, cx);
        }
    }
}
