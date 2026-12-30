//! Imported packs, with a small made-up one.

use super::{
    custom, drawn, icon_packs_read, picture_of, set_custom_icon_packs, set_icon_log, set_icon_pack,
    IconPackList, Picture,
};
use gpui_kit::private::serde_json::{json, Value};
use gpui_kit::{App, TestAppContext};
use std::sync::{Arc, Mutex};

static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// A red square, as markup, as a percent-encoded address and as a PNG.
const SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 2 2"><path fill="red" d="M0 0h2v2H0z"/></svg>"#;
const ENCODED: &str = "data:image/svg+xml;utf8,%3Csvg%20xmlns%3D%22http%3A%2F%2Fwww.w3.org%2F2000%2Fsvg%22%20viewBox%3D%220%200%202%202%22%3E%3Cpath%20fill%3D%22blue%22%20d%3D%22M0%200h2v2H0z%22%2F%3E%3C%2Fsvg%3E";
const PNG: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8DwHwAFBQIAX8jx0gAAAABJRU5ErkJggg==";
/// Points at a file on this PC.
const PRYING: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:x="http://www.w3.org/1999/xlink" viewBox="0 0 2 2"><image x:href="C:/Windows/win.png" width="2" height="2"/></svg>"#;

fn saved() -> String {
    let pack = json!({
        "format": "aurora-pack", "schemaVersion": 1, "packageType": "icon-pack",
        "manifest": {"id": "made-up", "name": "Made-up Icons", "version": "1"},
        "icons": {"file": SVG, "dir": PNG, "open": ENCODED, "named": SVG, "compound": SVG,
                  "ext": SVG, "lang": SVG, "src": SVG, "prying": PRYING, "broken": "data:image/svg+xml;base64,@@@"},
        "mappings": {
            "defaultFile": "file", "defaultFolder": "dir", "defaultFolderExpanded": "open",
            "fileNames": {"package.json": "named", "evil.txt": "prying"},
            "fileExtensions": {"test.ts": "compound", "rs": "ext", "bad": "broken"},
            "folderNames": {"src": "src"}, "folderNamesExpanded": {"src": "open"},
            "languageIds": {"typescriptreact": "lang"}
        }
    });
    let mut hollow: Value = pack.clone();
    hollow["manifest"]["id"] = json!("hollow");
    hollow["mappings"]["defaultFile"] = json!("not-there");
    json!([pack, hollow]).to_string()
}

fn named(name: &str) -> Option<Picture> {
    Some(Picture::Imported(name.into()))
}

fn color(path: &str, folder: Option<bool>, cx: &mut App) -> [u8; 3] {
    let image = drawn(path, folder, 16, cx).unwrap_or_else(|| panic!("{path} is not drawn"));
    let bytes = image.as_bytes(0).unwrap();
    let middle = bytes.len() / 2 + 32;
    [bytes[middle + 2], bytes[middle + 1], bytes[middle]]
}

#[gpui_kit::test]
fn an_imported_pack_is_matched_as_today_and_only_draws(cx: &mut TestAppContext) {
    cx.update(|cx| {
        set_icon_log(|line| SAID.lock().unwrap().push(line.to_string()), cx);
        // Chosen before the packs are in: Material, as today.
        set_icon_pack("made-up", cx);
        assert_eq!(picture_of("a.rs", None, cx), Some(Picture::Asset("rust".into())));
        set_custom_icon_packs(saved(), cx);
    });
    cx.run_until_parked();
    cx.update(|cx| {
        assert!(icon_packs_read(cx));
        let list = &cx.global::<IconPackList>().0;
        assert_eq!(list.len(), 1, "the hollow pack is left out: {list:?}");
        assert_eq!(list[0].1.as_ref(), "Made-up Icons");
        for (path, folder, picture) in [
            ("D:\\p\\package.json", None, "named"),
            ("PACKAGE.JSON", None, "named"),
            ("a.test.ts", None, "compound"),
            ("lib.RS", None, "ext"),
            ("App.tsx", None, "lang"),
            ("notes.zz", None, "file"),
            ("SRC", Some(false), "src"),
            ("src", Some(true), "open"),
            ("docs", Some(false), "dir"),
            ("docs", Some(true), "open"),
        ] {
            assert_eq!(picture_of(path, folder, cx), named(picture), "{path} {folder:?}");
        }
        assert_eq!(color("lib.rs", None, cx), [255, 0, 0], "markup");
        assert_eq!(color("docs", Some(true), cx), [0, 0, 255], "a percent-encoded address");
        let png = drawn("docs", Some(false), 24, cx).unwrap();
        assert_eq!(png.size(0).width.0, 24, "a raster picture at the size asked");
        assert!(Arc::ptr_eq(&png, &drawn("other", Some(false), 24, cx).unwrap()), "once");

        // A picture that points outside itself, and a broken one: the plain
        // file picture, and one line each.
        let plain = drawn("a.zzz", None, 16, cx).unwrap();
        for path in ["evil.txt", "x.bad", "evil.txt"] {
            assert!(drawn(path, None, 16, cx).is_some(), "{path}");
        }
        assert!(!Arc::ptr_eq(&plain, &drawn("evil.txt", None, 16, cx).unwrap()), "Material's file");

        set_icon_pack("gone", cx);
        assert_eq!(picture_of("a.rs", None, cx), Some(Picture::Asset("rust".into())));
    });
    let said = SAID.lock().unwrap();
    assert_eq!(said.len(), 4, "{said:#?}");
    assert!(said[0].contains("hollow") && said[0].contains("not-there"), "{said:#?}");
    assert!(said.iter().any(|l| l.contains("points outside itself")), "{said:#?}");
    assert!(said.iter().any(|l| l.contains("base64 is broken")), "{said:#?}");
    assert!(said[3].contains("gone"), "{said:#?}");
}

/// Run with `AURORA_PACKS=<a copy of the saved text>` to time a real set and
/// check every name the pack answers draws.
#[gpui_kit::test]
#[ignore]
fn a_saved_set_from_disk(cx: &mut TestAppContext) {
    let file = std::env::var("AURORA_PACKS").expect("AURORA_PACKS");
    let text = std::fs::read_to_string(file).unwrap();
    let start = std::time::Instant::now();
    let (packs, problems) = custom::parse(text.clone());
    println!("read {} packs in {:?}; problems {problems:?}", packs.len(), start.elapsed());
    let chosen = std::env::var("AURORA_PACK").unwrap_or_else(|_| packs[0].id.clone());
    cx.update(|cx| {
        set_icon_log(|line| println!("LOG {line}"), cx);
        set_icon_pack(&chosen, cx);
        set_custom_icon_packs(text, cx);
    });
    cx.run_until_parked();
    let names = ["package.json", ".gitignore", "Cargo.toml", "App.tsx", "app.test.ts", "main.rs", "LICENSE",
        "notes.zzunknown", "README.md", "vite.config.ts", "index.d.ts", "a.PDF", "Dockerfile", "noextension",
        "trailing.", "script.ps1", "x.py", "CMakeLists.txt"];
    let folders = ["src", ".github", "public", "node_modules", "SRC", "zz-unknown"];
    cx.update(|cx| {
        let all = names
            .iter()
            .map(|n| (*n, None))
            .chain(folders.iter().flat_map(|n| [(*n, Some(false)), (*n, Some(true))]));
        let start = std::time::Instant::now();
        for (name, folder) in all {
            let picture = picture_of(name, folder, cx);
            let ok = drawn(name, folder, 24, cx).is_some();
            println!("NAME {name} {folder:?} {picture:?} drawn={ok}");
        }
        println!("first draw of 30 names in {:?}", start.elapsed());
        // Every picture of the chosen pack.
        let own = super::imported(cx).expect("the chosen pack");
        let (mut made, mut failed) = (0, Vec::new());
        let start = std::time::Instant::now();
        for icon in own.names() {
            match own.draw(icon, 24, cx) {
                Ok(_) => made += 1,
                Err(error) => failed.push(format!("{icon}: {error}")),
            }
        }
        println!("all pictures: {made} drawn, {} refused in {:?}: {failed:?}", failed.len(), start.elapsed());
    });
}
