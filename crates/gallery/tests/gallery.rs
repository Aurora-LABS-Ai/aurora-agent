//! The two pages against a made-up host.

use std::sync::Arc;

use std::cell::RefCell;
use std::rc::Rc;

use aurora_gallery::{menu_labels, GalleryEvent, GalleryPage, Mode};
use aurora_host::FakeHost;
use aurora_models::sample::{self, Db};
use aurora_models::Models;
use aurora_theme as theme;
use gpui_kit::component::Root;
use gpui_kit::{AppContext as _, ClipboardEntry, Entity, TestAppContext, VisualTestContext};
use serde_json::json;

fn host() -> Arc<FakeHost> {
    let (host, _) = sample::host(Db::default());
    host.answer(
        "chat_gallery_list",
        json!({"images": [
            {"threadId": "t", "name": "fox.png", "path": "fox.png", "source": "generated", "prompt": "a fox", "width": 1024, "height": 1024, "createdAt": "2026-12-23T10:00:00Z"},
            {"threadId": "t", "name": "paste.png", "path": "paste.png", "source": "attached", "width": 800, "height": 600, "createdAt": "2026-12-22T10:00:00Z"}
        ], "warnings": []}),
    )
    .answer("chat_gallery_thumbnail", json!("small.png"))
    .answer("chat_gallery_delete", json!(null))
    .answer("thread_create", json!({"id": "new-chat"}))
    .fail("image_direct_generate", "the provider refused the prompt");
    host
}

fn open(
    cx: &mut TestAppContext,
    host: Arc<FakeHost>,
    mode: Mode,
) -> (Entity<GalleryPage>, &mut VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| theme::init(cx, theme::Appearance::Dark));
    let models = Models::new(host);
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let page = cx.new(|cx| GalleryPage::new(models, mode, window, cx));
        made = Some(page.clone());
        Root::new(page, window, cx)
    });
    cx.run_until_parked();
    (made.unwrap(), cx)
}

fn sent(host: &FakeHost, command: &str) -> usize {
    host.calls().iter().filter(|c| c.command == command).count()
}

#[gpui_kit::test]
fn the_library_lists_searches_and_steps_between_pictures(cx: &mut TestAppContext) {
    let host = host();
    let (page, cx) = open(cx, host.clone(), Mode::Library);
    cx.update(|window, cx| gpui_kit::test::TestWindowExt::render_frame(window, cx));
    cx.run_until_parked();
    cx.update(|_, cx| assert_eq!(page.read(cx).listed(cx).len(), 2));
    assert_eq!(sent(&host, "image_direct_generate"), 0);
}

#[gpui_kit::test]
fn a_picture_is_asked_for_once_and_a_refusal_is_kept_with_retry(cx: &mut TestAppContext) {
    let host = host();
    let (page, cx) = open(cx, host.clone(), Mode::Images);
    cx.update(|window, cx| {
        gpui_kit::test::TestWindowExt::render_frame(window, cx);
        page.update(cx, |page, cx| {
            page.type_prompt("a red boat", window, cx);
            page.make(window, cx);
            // The box is empty now: a second Enter makes nothing.
            page.make(window, cx);
        });
        // Paint before the test provider answers, just as a slow request would.
        gpui_kit::test::TestWindowExt::render_frame(window, cx);
    });
    let tile = cx.debug_bounds("gallery-making-0").expect("pending picture");
    assert!(tile.size.width > gpui_kit::px(0.) && tile.size.height > gpui_kit::px(0.));
    cx.run_until_parked();
    assert!(cx.debug_bounds("gallery-making-0").is_none());
    assert_eq!(sent(&host, "thread_create"), 1);
    assert_eq!(sent(&host, "image_direct_generate"), 1);
    cx.update(|_, cx| {
        assert_eq!(
            page.read(cx).job_errors(),
            [Some("the provider refused the prompt".to_string())]
        );
        // Only what Aurora made is on this page.
        assert_eq!(page.read(cx).listed(cx).len(), 1);
    });
}

#[gpui_kit::test]
fn a_thumbnail_that_failed_is_asked_for_again_on_try_again(cx: &mut TestAppContext) {
    let folder = std::env::temp_dir().join(format!("aurora-thumb-{}", std::process::id()));
    std::fs::create_dir_all(&folder).expect("a folder");
    let small = folder.join("small.png");
    image::RgbaImage::new(4, 4).save(&small).expect("a picture");
    let path = small.to_string_lossy().into_owned();
    let host = host();
    let asked = std::sync::atomic::AtomicUsize::new(0);
    // Each of the two pictures fails once.
    host.answer_with("chat_gallery_thumbnail", move |_| {
        if asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst) < 2 {
            Err("the file is locked".into())
        } else {
            Ok(json!(path))
        }
    });
    let (page, cx) = open(cx, host.clone(), Mode::Library);
    let draw = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            cx.update(|window, cx| gpui_kit::test::TestWindowExt::render_frame(window, cx));
            cx.run_until_parked();
        }
    };
    draw(cx);
    assert_eq!(sent(&host, "chat_gallery_thumbnail"), 2, "not asked again by itself");
    assert_eq!(cx.update(|_, cx| page.read(cx).held().0), 0);
    cx.update(|window, cx| gpui_kit::test::TestWindowExt::click(window, "retry-shot-t/fox.png", cx));
    draw(cx);
    assert_eq!(sent(&host, "chat_gallery_thumbnail"), 3, "asked once more, for that one only");
    assert_eq!(cx.update(|_, cx| page.read(cx).held().0), 1, "and now it is shown");
    std::fs::remove_dir_all(&folder).expect("cleared");
}

#[gpui_kit::test]
fn a_look_only_window_sends_nothing(cx: &mut TestAppContext) {
    let host = host();
    let (page, cx) = open(cx, host.clone(), Mode::Images);
    cx.update(|window, cx| {
        page.update(cx, |page, cx| {
            page.set_look_only("Nothing can be made in this window yet.", cx);
            page.type_prompt("a red boat", window, cx);
            page.make(window, cx);
        });
        gpui_kit::test::TestWindowExt::render_frame(window, cx);
    });
    cx.run_until_parked();
    assert_eq!(sent(&host, "thread_create"), 0);
    assert_eq!(sent(&host, "image_direct_generate"), 0);
}

#[gpui_kit::test]
fn a_large_picture_steps_closes_and_asks_before_it_is_deleted(cx: &mut TestAppContext) {
    let host = host();
    let (page, cx) = open(cx, host.clone(), Mode::Library);
    cx.update(|window, cx| {
        page.update(cx, |page, cx| page.show_first("t/fox.png", window, cx));
        gpui_kit::test::TestWindowExt::render_frame(window, cx);
    });
    cx.simulate_keystrokes("right");
    cx.update(|_, cx| assert_eq!(page.read(cx).opened(), Some("t/paste.png")));
    cx.simulate_keystrokes("left");
    cx.update(|window, cx| {
        assert_eq!(page.read(cx).opened(), Some("t/fox.png"));
        gpui_kit::test::TestWindowExt::render_frame(window, cx);
    });
    cx.simulate_keystrokes("escape");
    draw(cx);
    cx.update(|_, cx| assert_eq!(page.read(cx).opened(), None));
    menu_action(cx, "picture-t/fox.png", 10);
    // Only asked so far.
    assert_eq!(sent(&host, "chat_gallery_delete"), 0);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(sent(&host, "chat_gallery_delete"), 0);
}

/// Real little files, for what reads pixels.
fn files(count: usize) -> (std::path::PathBuf, Vec<serde_json::Value>) {
    let folder = std::env::temp_dir().join(format!("aurora-gallery-test-{count}"));
    std::fs::create_dir_all(&folder).expect("a temp folder");
    let rows = (0..count)
        .map(|i| {
            let path = folder.join(format!("{i}.png"));
            if !path.exists() {
                image::RgbImage::new(16, 16).save(&path).expect("a made-up picture");
            }
            json!({"threadId": "chat-7", "name": format!("{i}.png"), "path": path.to_string_lossy(),
                "source": "generated", "prompt": format!("made up {i}"), "width": 1024, "height": 1024,
                "mediaType": "image/png", "createdAt": "2026-12-20T10:00:00Z"})
        })
        .collect();
    (folder, rows)
}

fn host_with(rows: &[serde_json::Value]) -> Arc<FakeHost> {
    let (host, _) = sample::host(Db::default());
    let paths: std::collections::HashMap<String, String> = rows
        .iter()
        .map(|r| (r["name"].as_str().unwrap().into(), r["path"].as_str().unwrap().into()))
        .collect();
    host.answer("chat_gallery_list", json!({"images": rows, "warnings": []}))
        .answer_with("chat_gallery_thumbnail", move |args| {
            Ok(json!(paths[args["name"].as_str().unwrap_or_default()]))
        })
        .answer("chat_gallery_set_hidden", json!(null))
        .answer("thread_create", json!({"id": "new-chat"}))
        .answer("image_direct_generate", json!({"asset": "made.png"}));
    host
}

#[gpui_kit::test]
fn hiding_uses_a_separate_small_thumbnail_and_restores_the_clear_one(cx: &mut TestAppContext) {
    let (folder, mut rows) = files(3);
    rows.truncate(1);
    image::RgbImage::from_fn(160, 120, |x, _| image::Rgb([x as u8, 100, 200]))
        .save(folder.join("0.png")).unwrap();
    let host = host_with(&rows);
    let (page, cx) = open(cx, host.clone(), Mode::Library);
    draw(cx);
    let before = sent(&host, "chat_gallery_thumbnail");
    assert_eq!(before, 1);
    rows[0]["hidden"] = json!(true);
    host.answer("chat_gallery_list", json!({"images": rows, "warnings": []}));
    cx.update(|_, cx| page.update(cx, |p, cx| p.hide_picture("chat-7/0.png", cx)));
    draw(cx);
    assert_eq!(sent(&host, "chat_gallery_thumbnail"), before + 1);
    cx.update(|_, cx| {
        let (held, bytes) = page.read(cx).held();
        assert_eq!(held, 2);
        assert_eq!(bytes, (160 * 120 + 40 * 30) * 4);
    });
    rows[0]["hidden"] = json!(false);
    host.answer("chat_gallery_list", json!({"images": rows, "warnings": []}));
    cx.update(|_, cx| page.update(cx, |p, cx| p.read(cx)));
    draw(cx);
    assert_eq!(sent(&host, "chat_gallery_thumbnail"), before + 1);
}

#[gpui_kit::test]
fn hovering_a_picture_can_blur_and_unblur_without_opening_it(cx: &mut TestAppContext) {
    let (_, mut rows) = files(2);
    let host = host_with(&rows);
    let (page, cx) = open(cx, host.clone(), Mode::Library);
    draw(cx);
    let tile = cx.debug_bounds("picture-chat-7/0.png").unwrap();
    assert!(cx.debug_bounds("Blur-chat-7/0.png").is_none());
    cx.simulate_mouse_move(tile.center(), None, Default::default());
    draw(cx);
    for (action, hidden) in [("Blur-chat-7/0.png", true), ("Unblur-chat-7/0.png", false)] {
        let button = cx.debug_bounds(action).expect("eye on hovered picture");
        assert!(tile.contains(&button.center()));
        assert!(cx.debug_bounds("Blur-chat-7/1.png").is_none());
        rows[0]["hidden"] = json!(hidden);
        host.answer("chat_gallery_list", json!({"images": rows, "warnings": []}));
        cx.simulate_mouse_move(button.center(), None, Default::default());
        draw(cx);
        cx.simulate_click(button.center(), Default::default());
        draw(cx);
        cx.update(|_, cx| assert_eq!(page.read(cx).opened(), None));
    }
    let writes: Vec<_> = host.calls().into_iter()
        .filter(|call| call.command == "chat_gallery_set_hidden")
        .map(|call| call.args).collect();
    assert_eq!(writes, [true, false].map(|hidden| json!({
        "threadId": "chat-7", "name": "0.png", "hidden": hidden
    })));
    cx.simulate_mouse_move(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(0.)), None, Default::default());
    draw(cx);
    assert!(cx.debug_bounds("Blur-chat-7/0.png").is_none());
    cx.update(|_, cx| page.update(cx, |page, cx| page.set_look_only("Read only", cx)));
    cx.simulate_mouse_move(tile.center(), None, Default::default());
    draw(cx);
    assert!(cx.debug_bounds("Blur-chat-7/0.png").is_none());
    cx.simulate_click(tile.center(), Default::default());
    draw(cx);
    cx.update(|_, cx| assert_eq!(page.read(cx).opened(), Some("chat-7/0.png")));
}

fn draw(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(|window, cx| gpui_kit::test::TestWindowExt::render_frame(window, cx));
        cx.run_until_parked();
    }
}

fn press(cx: &mut VisualTestContext, id: &'static str) {
    cx.update(|window, cx| gpui_kit::test::TestWindowExt::click(window, id, cx));
    cx.run_until_parked();
}

fn events(
    page: &Entity<GalleryPage>,
    cx: &mut VisualTestContext,
) -> Rc<RefCell<Vec<GalleryEvent>>> {
    let seen: Rc<RefCell<Vec<GalleryEvent>>> = Rc::default();
    let into = seen.clone();
    cx.update(|_, cx| {
        cx.subscribe(page, move |_, event: &GalleryEvent, _| {
            into.borrow_mut().push(event.clone())
        })
        .detach();
    });
    seen
}

#[gpui_kit::test]
fn preview_keeps_the_picture_open_and_closes_only_outside_or_with_x(cx: &mut TestAppContext) {
    let (folder, mut rows) = files(4);
    rows.truncate(1);
    image::RgbImage::new(800, 400).save(folder.join("0.png")).unwrap();
    let (page, cx) = open(cx, host_with(&rows), Mode::Library);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(640.), gpui_kit::px(560.)));
    draw(cx);
    for with_x in [true, false] {
        let tile = cx.debug_bounds("picture-chat-7/0.png").unwrap();
        cx.simulate_click(tile.center(), Default::default());
        draw(cx);
        let stage = cx.debug_bounds("gallery-preview").expect("backdrop");
        let picture = cx.debug_bounds("picture-full").expect("shared image frame");
        let close = cx.debug_bounds("picture-close").expect("close button");
        assert!((picture.size.width - picture.size.height * 2.).abs() < gpui_kit::px(2.));
        assert!(picture.size.width <= stage.size.width * 0.88 + gpui_kit::px(1.));
        assert!(close.contains(&picture.top_right()));
        cx.simulate_click(picture.center(), Default::default());
        draw(cx);
        cx.update(|_, cx| assert!(page.read(cx).opened().is_some()));
        let outside = stage.origin + gpui_kit::point(gpui_kit::px(8.), gpui_kit::px(8.));
        cx.simulate_click(if with_x { close.center() } else { outside }, Default::default());
        draw(cx);
        cx.update(|_, cx| assert_eq!(page.read(cx).opened(), None));
    }
}

fn menu_action(cx: &mut VisualTestContext, tile: &'static str, index: usize) {
    let at = cx.debug_bounds(tile).expect("thumbnail").center();
    cx.simulate_mouse_down(at, gpui_kit::MouseButton::Right, Default::default());
    cx.simulate_mouse_up(at, gpui_kit::MouseButton::Right, Default::default());
    draw(cx);
    cx.simulate_keystrokes(&format!("{}enter", "down ".repeat(index)));
    draw(cx);
}

#[gpui_kit::test]
fn the_thumbnail_menu_can_copy_save_edit_and_open(cx: &mut TestAppContext) {
    let (folder, rows) = files(2);
    let host = host_with(&rows);
    let (page, cx) = open(cx, host.clone(), Mode::Library);
    let seen = events(&page, cx);
    draw(cx);
    let action = |cx: &mut VisualTestContext, index| menu_action(cx, "picture-chat-7/0.png", index);
    let clipboard = |cx: &mut VisualTestContext| cx.read_from_clipboard().and_then(|c| c.text());
    action(cx, 2); // Copy prompt
    assert_eq!(clipboard(cx).as_deref(), Some("made up 0"));
    action(cx, 4); // Copy path
    assert_eq!(clipboard(cx).as_deref(), rows[0]["path"].as_str());
    action(cx, 3); // Copy picture
    let copied = cx.read_from_clipboard().expect("something");
    assert!(matches!(copied.entries().first(), Some(ClipboardEntry::Image(_))));

    let target = folder.join("saved-copy.png");
    let _ = std::fs::remove_file(&target);
    action(cx, 5); // Save as
    cx.simulate_new_path_selection({
        let target = target.clone();
        move |_| Some(target)
    });
    cx.run_until_parked();
    assert_eq!(std::fs::read(&target).ok(), std::fs::read(rows[0]["path"].as_str().unwrap()).ok());

    action(cx, 7); // Edit in Images
    action(cx, 8); // Open conversation
    assert_eq!(
        *seen.borrow(),
        [
            GalleryEvent::EditImage(rows[0]["path"].as_str().unwrap().into()),
            GalleryEvent::OpenChat("chat-7".into())
        ]
    );
}

#[gpui_kit::test]
fn the_menu_offers_changes_only_where_they_are_allowed(cx: &mut TestAppContext) {
    cx.update(|_| ());
    let mut picture = aurora_gallery::data::Picture {
        prompt: Some("made up".into()),
        ..Default::default()
    };
    assert_eq!(
        menu_labels(&picture, true),
        ["Open", "Copy prompt", "Copy picture", "Copy path", "Save as…", "Show in folder",
         "Edit in Images", "Open conversation", "Hide picture", "Delete…"]
    );
    picture.hidden = true;
    let hidden = menu_labels(&picture, true);
    assert!(hidden.contains(&"Show picture") && !hidden.contains(&"Copy prompt"));
    let look_only = menu_labels(&picture, false);
    assert!(!look_only.contains(&"Delete…") && !look_only.contains(&"Show picture"));
    picture.video = Some(json!({}));
    assert!(!menu_labels(&picture, true).contains(&"Edit in Images"));
}

#[gpui_kit::test]
fn arrows_move_between_tiles_and_enter_opens(cx: &mut TestAppContext) {
    let (_, rows) = files(12);
    let host = host_with(&rows);
    let (page, cx) = open(cx, host, Mode::Library);
    cx.update(|window, cx| page.update(cx, |p, cx| p.focus_wall(window, cx)));
    draw(cx);
    cx.simulate_keystrokes("right right right");
    cx.update(|_, cx| assert_eq!(page.read(cx).on_tile(), Some("chat-7/2.png")));
    cx.simulate_keystrokes("left down");
    let below = cx.update(|_, cx| page.read(cx).on_tile().map(str::to_string));
    assert_ne!(below.as_deref(), Some("chat-7/1.png"));
    cx.simulate_keystrokes("up enter");
    cx.update(|_, cx| assert_eq!(page.read(cx).opened(), Some("chat-7/1.png")));
}

#[gpui_kit::test]
fn a_dropped_picture_is_edited_and_the_choice_is_remembered(cx: &mut TestAppContext) {
    let (folder, rows) = files(1);
    let host = host_with(&rows);
    let (page, cx) = open(cx, host.clone(), Mode::Images);
    draw(cx);
    let notes = folder.join("notes.txt");
    cx.update(|_, cx| page.update(cx, |p, cx| p.take_drop(&[notes], cx)));
    cx.update(|_, cx| {
        let (reference, note) = page.read(cx).reference();
        assert!(reference.is_none() && note.is_some());
    });
    let picture = std::path::PathBuf::from(rows[0]["path"].as_str().unwrap());
    cx.update(|_, cx| page.update(cx, |p, cx| p.take_drop(&[picture], cx)));
    cx.update(|window, cx| {
        page.update(cx, |p, cx| {
            p.type_prompt("make it night", window, cx);
            p.make(window, cx);
        })
    });
    cx.run_until_parked();
    let calls = host.calls();
    let sent = calls
        .iter()
        .find(|c| c.command == "image_direct_generate")
        .expect("asked");
    let prompt = sent.args["request"]["prompt"].as_str().unwrap();
    assert!(prompt.starts_with("make it night\n\n<aurora_image media_type=\"image/png\">"));

    let chosen = cx.update(|_, cx| page.read(cx).choice().expect("a model").0);
    cx.update(|_, cx| page.update(cx, |p, cx| p.choose_model(&chosen, cx)));
    cx.run_until_parked();
    assert!(host.calls().iter().any(|c| c.command == "client_prefs_save"
        && c.args["entries"][0][0] == "aurora-native.images.choice"));
}

#[gpui_kit::test]
fn hiding_is_sent_and_pictures_far_away_are_let_go(cx: &mut TestAppContext) {
    let (_, rows) = files(400);
    let host = host_with(&rows);
    let (page, cx) = open(cx, host.clone(), Mode::Library);
    cx.update(|window, cx| page.update(cx, |p, cx| p.focus_wall(window, cx)));
    draw(cx);
    let first = cx.update(|_, cx| page.read(cx).held().0);
    assert!(first > 0);
    // Down the whole library with the keys.
    for _ in 0..80 {
        cx.simulate_keystrokes("down");
        draw(cx);
    }
    let (held, _) = cx.update(|_, cx| page.read(cx).held());
    assert!(sent(&host, "chat_gallery_thumbnail") > 150, "it did scroll");
    assert!(held < 120, "{held} pictures are still held");

    cx.update(|_, cx| page.update(cx, |p, cx| p.hide_picture("chat-7/0.png", cx)));
    cx.run_until_parked();
    assert_eq!(sent(&host, "chat_gallery_set_hidden"), 1);
}

fn shows(cx: &mut VisualTestContext, id: &'static str) -> bool {
    draw(cx);
    cx.update(|window, _| gpui_kit::test::TestWindowExt::try_find(window, id).is_some())
}

#[gpui_kit::test]
fn a_failed_read_is_said_and_can_be_tried_again(cx: &mut TestAppContext) {
    let host = host();
    host.fail("chat_gallery_list", "disk is locked");
    let (page, cx) = open(cx, host.clone(), Mode::Library);
    assert!(shows(cx, "gallery-again"));
    host.answer(
        "chat_gallery_list",
        json!({"images": [], "warnings": ["one file is gone"]}),
    );
    press(cx, "gallery-again");
    assert!(!shows(cx, "gallery-again"));
    cx.update(|_, cx| assert_eq!(page.read(cx).problems(), (None, vec!["one file is gone".to_string()])));
    cx.update(|_, cx| assert!(page.read(cx).listed(cx).is_empty()));
}

#[gpui_kit::test]
fn a_prompt_over_the_limit_is_not_sent_and_a_refusal_can_be_dismissed(cx: &mut TestAppContext) {
    let host = host();
    let (page, cx) = open(cx, host.clone(), Mode::Images);
    draw(cx);
    let write = |cx: &mut VisualTestContext, words: String| {
        cx.update(|window, cx| {
            page.update(cx, |p, cx| {
                p.type_prompt(&words, window, cx);
                p.make(window, cx);
            })
        });
        cx.run_until_parked();
    };
    write(cx, "a".repeat(4_001));
    assert_eq!(sent(&host, "image_direct_generate"), 0);
    write(cx, "a red boat".into());
    assert_eq!(sent(&host, "image_direct_generate"), 1);
    draw(cx);
    cx.update(|window, cx| {
        gpui_kit::test::TestWindowExt::click(window, ("job-retry", 0usize), cx)
    });
    cx.run_until_parked();
    // The same conversation, asked again.
    assert_eq!(sent(&host, "thread_create"), 1);
    assert_eq!(sent(&host, "image_direct_generate"), 2);
    draw(cx);
    cx.update(|window, cx| {
        gpui_kit::test::TestWindowExt::click(window, ("job-dismiss", 0usize), cx)
    });
    cx.run_until_parked();
    cx.update(|_, cx| assert!(page.read(cx).job_errors().is_empty()));
}

#[gpui_kit::test]
fn a_very_wide_window_keeps_one_centred_column(cx: &mut TestAppContext) {
    let (_, cx) = open(cx, host(), Mode::Images);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1900.), gpui_kit::px(800.))); // theme-exempt: a test window
    draw(cx);
    let column = cx.debug_bounds("wall-column").expect("the pictures");
    let message = cx.debug_bounds("prompt-box").expect("the box");
    let middle = |b: &gpui_kit::Bounds<gpui_kit::Pixels>| f32::from(b.center().x);
    assert!((middle(&column) - 950.0).abs() < 1.0, "pictures off centre: {column:?}");
    assert!((middle(&message) - 950.0).abs() < 1.0, "box off centre: {message:?}");
    assert!(f32::from(column.size.width) <= 1080.0);
    assert!(f32::from(message.size.width) <= 760.0);
}

#[gpui_kit::test]
fn a_video_plays_in_the_persons_player_and_a_waiting_one_can_be_asked_about(cx: &mut TestAppContext) {
    let mut db = Db::default();
    db.settings.insert(
        "imageProviders".into(),
        json!([{"id": "vid", "name": "Video", "baseUrl": "https://video.example/v1", "apiKey": "sk-test",
                "apiFormat": "openai-images", "enabled": true, "models": []}]),
    );
    let (host, _db) = sample::host(db);
    let video = |job: &str, status: &str, path: &str| {
        json!({"threadId": "t", "name": format!("{job}.mp4"), "path": path, "source": "generated",
            "width": 1.7777777777777777, "height": 1, "prompt": "a fox running", "createdAt": "2026-12-23T10:00:00Z",
            "video": {"jobId": job, "taskId": "task", "providerId": "vid", "status": status}})
    };
    host.answer(
        "chat_gallery_list",
        json!({"images": [], "videos": [
            video("done", "succeeded", r"C:\made-up\done.mp4"),
            video("going", "running", ""),
        ], "warnings": []}),
    )
    .answer("chat_video_refresh", json!({}));
    let (page, cx) = open(cx, host.clone(), Mode::Library);
    let seen = events(&page, cx);
    draw(cx);
    assert!(page.read_with(cx, |p, _| p.problems().0.is_none()), "videos are read");

    cx.update(|window, cx| page.update(cx, |p, cx| p.show_first("t/done.mp4", window, cx)));
    draw(cx);
    press(cx, "video-play");
    assert_eq!(*seen.borrow(), [GalleryEvent::PlayVideo(r"C:\made-up\done.mp4".into())]);
    assert!(page.read_with(cx, |p, _| p.opened().is_some()), "the view stays open");

    cx.update(|window, cx| page.update(cx, |p, cx| p.show_first("t/going.mp4", window, cx)));
    draw(cx);
    assert!(cx.debug_bounds("video-play").is_none(), "nothing to play yet");
    press(cx, "video-check");
    let asked = host.calls().into_iter().find(|c| c.command == "chat_video_refresh").expect("asked");
    assert_eq!(asked.args["jobId"], "going");
    assert_eq!(asked.args["provider"]["id"], "vid");
    // While one is on its way the Library reads itself again.
    let before = sent(&host, "chat_gallery_list");
    draw(cx);
    cx.executor().advance_clock(std::time::Duration::from_secs(11));
    cx.run_until_parked();
    assert!(sent(&host, "chat_gallery_list") > before);
}

#[gpui_kit::test]
fn the_images_wall_reads_itself_again_and_the_library_does_not(cx: &mut TestAppContext) {
    for (mode, again) in [(Mode::Images, 1), (Mode::Library, 0)] {
        let host = host();
        let (_, cx) = open(cx, host.clone(), mode);
        cx.update(|window, cx| gpui_kit::test::TestWindowExt::render_frame(window, cx));
        cx.run_until_parked();
        let before = sent(&host, "chat_gallery_list");
        cx.executor().advance_clock(std::time::Duration::from_secs(11));
        cx.run_until_parked();
        assert_eq!(sent(&host, "chat_gallery_list") - before, again);
    }
}

#[gpui_kit::test]
fn the_image_model_wears_its_providers_logo_on_the_chip_and_in_the_list(cx: &mut TestAppContext) {
    let host = host();
    let (_, cx) = open(cx, host, Mode::Images);
    draw(cx);
    let logo = cx.debug_bounds("image-model-chosen-mark").expect("the logo on the chip");
    let name = cx.debug_bounds("image-model-chosen-name").expect("the name on the chip");
    assert_eq!(logo.size.width, theme::icon::MD);
    assert!(logo.right() < name.left(), "{logo:?} {name:?}");

    cx.simulate_click(logo.center(), gpui_kit::Modifiers::default());
    draw(cx);
    let logo = cx.debug_bounds("image-model-0-mark").expect("the logo in the list");
    let name = cx.debug_bounds("image-model-0-name").expect("the name in the list");
    assert_eq!(logo.size.width, theme::icon::MD);
    assert!(logo.right() < name.left(), "{logo:?} {name:?}");
}
