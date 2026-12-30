//! What the drawn sets hold, and that every drawing shows something.

use super::{art, ToolIconSet};
use crate::Name;

#[test]
fn every_drawing_is_framed_and_takes_only_the_text_colour() {
    for (name, svg) in art::ISOMETRIC.iter().chain(art::VERNIER) {
        assert!(svg.starts_with("<svg "), "{name:?}");
        assert!(svg.contains(r#"width="24" height="24""#), "{name:?}");
        assert!(svg.contains("currentColor"), "{name:?}");
        assert!(!svg.contains("=\"#"), "{name:?} has a colour of its own");
    }
}

#[test]
fn what_a_set_leaves_out_and_every_mcp_mark_stay_classic() {
    assert_eq!(ToolIconSet::from_id("from-a-newer-build"), ToolIconSet::Classic);
    assert_eq!(ToolIconSet::from_id("vernier"), ToolIconSet::Vernier);
    assert!(ToolIconSet::Classic.drawing(Name::FileRead).is_none());
    assert!(ToolIconSet::Isometric.drawing(Name::FileMove).is_none());
    for set in ToolIconSet::ALL {
        assert!(set.drawing(Name::Mcp).is_none());
    }
    assert_eq!(
        ToolIconSet::Vernier.drawing(Name::ShellPwsh),
        ToolIconSet::Vernier.drawing(Name::Terminal)
    );
}

/// Every drawing is a picture GPUI can draw, and none is blank.
#[gpui_kit::test]
fn every_drawing_rasterises_to_something_visible(cx: &mut gpui_kit::TestAppContext) {
    let renderer = cx.update(|cx| cx.svg_renderer());
    for (name, svg) in art::ISOMETRIC.iter().chain(art::VERNIER) {
        let picture = super::picture(svg, gpui_kit::white(), gpui_kit::px(32.));
        let drawn = picture
            .to_image_data(renderer.clone())
            .unwrap_or_else(|why| panic!("{name:?}: {why}"));
        let pixels = drawn.as_bytes(0).expect("a frame");
        let shown = pixels.chunks(4).filter(|p| p[3] > 0).count();
        assert!(shown > pixels.len() / 4 / 50, "{name:?} is nearly blank: {shown}");
    }
}
