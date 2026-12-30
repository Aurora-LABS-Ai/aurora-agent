//! The New tab page: every tile says its whole name, and the search box is as
//! wide as the rows under it, at both spacings, narrow and wide.

use aurora_host::FakeHost;
use aurora_panels::{Dock, Kind, Registry, Surface, Tab};
use aurora_theme::{self as theme, Density, Role};
use gpui_kit::component::Root;
use gpui_kit::{
    px, size, AppContext as _, Pixels, SharedString, TestAppContext, TextRun, VisualTestContext,
};
use serde_json::json;
use std::sync::Arc;

fn open(cx: &mut TestAppContext, spacing: Density, width: f32) -> &mut VisualTestContext {
    cx.update(gpui_kit::init);
    cx.update(|cx| {
        theme::init(cx, theme::Appearance::Dark);
        let mut settings = theme::get(cx).settings.clone();
        settings.spacing = spacing;
        theme::apply(cx, &settings);
    });
    let host = Arc::new(FakeHost::new());
    host.answer(
        "project_run_scripts",
        json!([{"name": "dev", "command": "pnpm run dev", "source": "package.json"}]),
    );
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let registry = Registry::default()
            .with_terminal(Some("D:\\demo\\orbit".into()))
            .with_files("D:\\demo\\orbit")
            .with_agents("release");
        let dock = cx.new(|cx| Dock::new(host, registry, Surface::Build, cx));
        dock.update(cx, |dock, cx| dock.open(Tab::panel(Kind::New), window, cx));
        Root::new(dock, window, cx)
    });
    cx.simulate_resize(size(px(width), px(700.)));
    for _ in 0..3 {
        cx.run_until_parked();
    }
    cx
}

/// How wide the word is when nothing holds it back.
fn whole(cx: &mut VisualTestContext, word: &str) -> Pixels {
    let word: SharedString = word.to_string().into();
    cx.update(|window, cx| {
        let t = theme::get(cx);
        let spec = t.roles.get(Role::Name);
        let mut face = window.text_style().font();
        face.family = spec.font.clone();
        face.weight = spec.weight;
        let run = TextRun {
            len: word.len(),
            font: face,
            color: t.color.text,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        window
            .text_system()
            .shape_line(word.clone(), spec.size, &[run], None)
            .width
    })
}

fn the_page_holds_its_words(cx: &mut TestAppContext, spacing: Density, width: f32) {
    let cx = open(cx, spacing, width);
    for (label, at) in [
        ("Files", "tile-label-Files"),
        ("Terminal", "tile-label-Terminal"),
        ("Review", "tile-label-Review"),
        ("Agents", "tile-label-Agents"),
    ] {
        let need = whole(cx, label);
        let drawn = cx.debug_bounds(at).unwrap_or_else(|| panic!("{label} is not drawn"));
        let tile = cx.debug_bounds(match label {
            "Files" => "tile-Files",
            "Terminal" => "tile-Terminal",
            "Review" => "tile-Review",
            _ => "tile-Agents",
        });
        let tile = tile.unwrap_or_else(|| panic!("the {label} tile is not drawn"));
        let pad = cx.update(|_, cx| theme::get(cx).space.s2);
        assert!(
            drawn.size.width + px(0.5) >= need
                && drawn.left() + px(0.5) >= tile.left() + pad
                && drawn.right() <= tile.right() - pad + px(0.5),
            "{label} is cut at {spacing:?} {width}: {drawn:?}, {need:?} wide, in {tile:?}"
        );
    }
    let search = cx.debug_bounds("ui-search").expect("the search box");
    let row = cx.debug_bounds("run-script-0").expect("a script row");
    assert!(
        (search.right() - row.right()).abs() < px(1.),
        "the search box stops short at {spacing:?} {width}: {search:?} {row:?}"
    );
}

#[gpui_kit::test]
fn normal_spacing_narrow(cx: &mut TestAppContext) {
    the_page_holds_its_words(cx, Density::Normal, 360.);
}

#[gpui_kit::test]
fn normal_spacing_wide(cx: &mut TestAppContext) {
    the_page_holds_its_words(cx, Density::Normal, 1200.);
}

#[gpui_kit::test]
fn compact_spacing_narrow(cx: &mut TestAppContext) {
    the_page_holds_its_words(cx, Density::Compact, 360.);
}

#[gpui_kit::test]
fn compact_spacing_wide(cx: &mut TestAppContext) {
    the_page_holds_its_words(cx, Density::Compact, 1200.);
}
