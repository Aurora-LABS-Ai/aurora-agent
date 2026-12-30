//! A name that does not fit slides left while its row is hovered, so the end
//! of it can be read (today's `ScrollingLabel`): it holds a moment, so that a
//! pointer crossing the list leaves every name still, then moves at one speed.

use std::time::Instant;

use gpui_kit::{
    point, px, relative, App, Bounds, ContentMask, Element, ElementId, GlobalElementId,
    InspectorElementId, LayoutId, Pixels, SharedString, Style, TextAlign, Window,
};

/// Today's pace (`ScrollingLabel.tsx`, `--agw-slide-delay`).
const HOLD_SECONDS: f32 = 1.0; // theme-exempt: today's delay before a name moves
const PIXELS_PER_SECOND: f32 = 45.0; // theme-exempt: slow enough to read while it moves
const LONGEST_SECONDS: f32 = 6.0; // theme-exempt: never a thing one waits out

pub struct Sliding {
    text: SharedString,
    since: Instant,
}

/// `text` on one line in the room left for it, sliding since `since`.
pub fn sliding(text: SharedString, since: Instant) -> Sliding {
    Sliding { text, since }
}

/// How far left the text stands `elapsed` seconds after the hover began.
fn offset(overflow: f32, elapsed: f32) -> f32 {
    if overflow <= 0.0 {
        return 0.0;
    }
    let travel = (overflow / PIXELS_PER_SECOND).min(LONGEST_SECONDS);
    overflow * ((elapsed - HOLD_SECONDS) / travel).clamp(0.0, 1.0)
}

impl Element for Sliding {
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
        let mut style = Style::default();
        style.flex_grow = 1.0;
        style.flex_shrink = 1.0;
        style.flex_basis = relative(0.).into();
        style.min_size.width = px(0.).into(); // theme-exempt: may be narrower than its text
        // As high as the plain text it takes the place of, which is kept to the
        // screen's pixels. `Window::line_height` rounds to whole ones: at 150 %
        // every name dropped by a pixel as the pointer came over its row.
        let text = window.text_style();
        let size = text.font_size.to_pixels(window.rem_size());
        let line = text.line_height.to_pixels(size.into(), window.rem_size());
        style.size.height = window.pixel_snap(line).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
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
        let style = window.text_style();
        let size = style.font_size.to_pixels(window.rem_size());
        let run = style.to_run(self.text.len());
        let line = window
            .text_system()
            .shape_line(self.text.clone(), size, &[run], None);
        let overflow = f32::from(line.width - bounds.size.width);
        let shift = offset(overflow, self.since.elapsed().as_secs_f32());
        let origin = point(bounds.origin.x - px(shift), bounds.origin.y);
        let line_height = bounds.size.height;
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            if let Err(error) = line.paint(origin, line_height, TextAlign::Left, None, window, cx) {
                eprintln!("a row's name was not drawn: {error}");
            }
        });
        // Frames only while there is something left to show.
        if overflow > 0.0 && shift < overflow {
            window.request_animation_frame();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{
        div, size, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
        Styled as _, TestAppContext,
    };

    /// One name twice in rows of one height: at rest, and under the pointer.
    struct Rows;
    const ROW: Pixels = px(32.); // theme-exempt: a test's row

    impl Render for Rows {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            // A line height between two whole pixels, as the real row's.
            let row = || div().flex().items_center().w(px(200.)).h(ROW).text_size(px(13.)).line_height(px(19.5)); // theme-exempt: a test's row
            div()
                .child(row().child(div().debug_selector(|| "rest".into()).flex().flex_1().child("A name")))
                .child(row().child(
                    div().debug_selector(|| "over".into()).flex().flex_1().child(sliding("A name".into(), Instant::now())),
                ))
        }
    }

    /// His recording of 2026-12-28, 21:45: ten names, each a pixel lower while
    /// the pointer was over its row.
    #[gpui_kit::test]
    fn a_name_stands_where_it_stood_when_the_pointer_comes(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (_, cx) = cx.add_window_view(|_, _| Rows);
        cx.simulate_resize(size(ROW * 10., ROW * 6.));
        cx.run_until_parked();
        let (rest, over) = (cx.debug_bounds("rest").unwrap(), cx.debug_bounds("over").unwrap());
        assert_eq!(over.size.height, rest.size.height);
        assert_eq!(over.top() - ROW, rest.top());
    }

    #[test]
    fn a_name_holds_then_slides_to_its_end_and_stays() {
        assert_eq!(offset(0.0, 9.0), 0.0);
        assert_eq!(offset(90.0, 0.5), 0.0);
        assert_eq!(offset(90.0, 2.0), 45.0);
        assert_eq!(offset(90.0, 9.0), 90.0);
        // However long, it is over in six seconds.
        assert_eq!(offset(9000.0, 7.0), 9000.0);
    }
}
