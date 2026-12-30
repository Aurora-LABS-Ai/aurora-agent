//! Draws its child only between its edges moved in by `left` and `right`, both
//! read after layout. Nothing moves and nothing is painted over, so it works on
//! any background.

use gpui_kit::*;

pub(crate) struct Clip<F: Fn() -> (Pixels, Pixels) + 'static> {
    pub child: AnyElement,
    pub insets: F,
}

impl<F: Fn() -> (Pixels, Pixels) + 'static> Element for Clip<F> {
    type RequestLayoutState = ();
    type PrepaintState = ();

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
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let (left, right) = (self.insets)();
        let shown = Bounds::from_corners(
            point(bounds.left() + left, bounds.top()),
            point(bounds.right() - right, bounds.bottom()),
        );
        window.with_content_mask(Some(ContentMask { bounds: shown }), |window| {
            self.child.paint(window, cx)
        });
    }
}
