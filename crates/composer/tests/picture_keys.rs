//! Pictures: pasted with real keys and clipboard, removed with a real click.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use aurora_composer::{Composer, ComposerEvent};
use aurora_host::Host;
use aurora_models::{sample, Models};
use gpui_kit::{
    div, point, px, size, AppContext as _, ClipboardItem, Context, Entity, ExternalPaths,
    FileDropEvent, Image, ImageFormat,
    InteractiveElement as _, IntoElement, Modifiers, ParentElement as _, Render, Styled as _,
    TestAppContext, VisualTestContext, Window,
};
use serde_json::json;

/// The box at the bottom of the window, as in the app.
struct Stage(Entity<Composer>);

impl Render for Stage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().id("stage").flex().flex_col().justify_end().size_full().child(self.0.clone())
    }
}

type Sent = Rc<RefCell<Vec<(String, Vec<Vec<u8>>)>>>;

fn open(cx: &mut TestAppContext, vision: bool) -> (Entity<Composer>, Sent, &mut VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| aurora_theme::init(cx, aurora_theme::Appearance::Dark));
    let mut db = sample::Db::default();
    db.providers = vec![sample::provider("acme", "Acme", "sk-test", true)];
    let mut model = sample::model("acme", "acme-one", 0);
    model["supportsVision"] = json!(vision);
    db.models = vec![model];
    db.settings.insert("selectedModel".into(), json!("acme:acme-one"));
    let (host, _db) = sample::host(db);
    let mut made = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let composer = cx.new(|cx| {
            let mut composer = Composer::new(window, cx);
            let host: Arc<dyn Host> = host;
            composer.set_models(Models::new(host.clone()), host, window, cx);
            composer.accept_pictures(cx);
            composer.set_state(true, false, cx);
            composer.focus(window, cx);
            composer
        });
        made = Some(composer.clone());
        Stage(composer)
    });
    cx.simulate_resize(size(px(1000.), px(900.)));
    cx.run_until_parked();
    let composer = made.expect("made");
    let sent = Sent::default();
    let into = sent.clone();
    cx.update(|_, cx| {
        cx.subscribe(&composer, move |composer, event: &ComposerEvent, cx| {
            if let ComposerEvent::Send(text) = event {
                into.borrow_mut().push((text.clone(), composer.read(cx).attached().pictures));
            }
        })
        .detach();
    });
    (composer, sent, cx)
}

fn copy_picture(cx: &mut VisualTestContext, bytes: &[u8]) {
    let image = Image::from_bytes(ImageFormat::Png, bytes.to_vec());
    cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_image(&image)));
}

fn keys(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

fn click(cx: &mut VisualTestContext, name: &'static str) {
    let at = cx.debug_bounds(name).unwrap_or_else(|| panic!("{name} is not on screen")).center();
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_card_is_drawn_on_and_the_marked_picture_is_what_goes(cx: &mut TestAppContext) {
    let (_composer, sent, cx) = open(cx, true);
    let mut white = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(400, 300, image::Rgba([255, 255, 255, 255]))
        .write_to(&mut white, image::ImageFormat::Png)
        .expect("a picture");
    copy_picture(cx, &white.into_inner());
    keys(cx, "ctrl-v");
    click(cx, "picture-0");
    assert!(cx.debug_bounds("annotate-bar").is_some());
    // Escape leaves the picture alone.
    keys(cx, "escape");
    assert!(cx.debug_bounds("annotate-bar").is_none());

    click(cx, "picture-0");
    click(cx, "annotate-box");
    let shown = cx.debug_bounds("annotate-picture").expect("the picture");
    // The marks lie on the picture. They lay under it, a picture's height below
    // the pointer, while the saved one was right (recording of 2026-12-28, 21:56).
    assert_eq!(cx.debug_bounds("annotate-marks"), Some(shown));
    let inside = |x: f32, y: f32| shown.origin + point(shown.size.width * x, shown.size.height * y);
    cx.simulate_mouse_down(inside(0.25, 0.25), gpui_kit::MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(inside(0.75, 0.75), Some(gpui_kit::MouseButton::Left), Modifiers::default());
    cx.simulate_mouse_up(inside(0.75, 0.75), gpui_kit::MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    click(cx, "annotate-done");
    assert!(cx.debug_bounds("annotate-bar").is_none(), "Done closes it");
    keys(cx, "enter");
    let picture = image::load_from_memory(&sent.borrow()[0].1[0]).expect("a picture").to_rgba8();
    assert_eq!(picture.dimensions(), (400, 300));
    assert_eq!(picture.get_pixel(200, 75).0, [255, 0x4d, 0x4f, 255], "the box's top side");
    assert_eq!(picture.get_pixel(200, 150).0, [255, 255, 255, 255], "not its middle");
}

/// What a chat waits for before it is woken: a picture in the box counts, one
/// that has been sent does not.
#[gpui_kit::test]
fn a_sent_picture_is_no_longer_being_written(cx: &mut TestAppContext) {
    let (composer, sent, cx) = open(cx, true);
    let writing = |cx: &mut VisualTestContext| composer.read_with(cx, |c, cx| c.is_writing(cx));
    assert!(!writing(cx));
    copy_picture(cx, b"made-up");
    keys(cx, "ctrl-v");
    assert!(writing(cx), "a picture waits in the box");
    keys(cx, "enter");
    assert_eq!(sent.borrow().len(), 1);
    assert!(!writing(cx), "it has gone");
}

#[gpui_kit::test]
fn pasted_pictures_show_as_cards_and_go_with_the_message(cx: &mut TestAppContext) {
    let (_composer, sent, cx) = open(cx, true);
    copy_picture(cx, b"first");
    keys(cx, "ctrl-v");
    copy_picture(cx, b"second");
    keys(cx, "ctrl-v");
    assert!(cx.debug_bounds("picture-0").is_some() && cx.debug_bounds("picture-1").is_some());
    click(cx, "picture-remove-0");
    assert!(cx.debug_bounds("picture-1").is_none(), "one card is left");
    // Pictures alone send.
    keys(cx, "enter");
    assert_eq!(*sent.borrow(), [(String::new(), vec![b"second".to_vec()])]);
    assert!(cx.debug_bounds("picture-0").is_none(), "the cards go with the message");
}

#[gpui_kit::test]
fn pasted_words_are_still_words(cx: &mut TestAppContext) {
    let (_composer, sent, cx) = open(cx, true);
    cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("hello".into())));
    keys(cx, "ctrl-v enter");
    assert_eq!(*sent.borrow(), [("hello".to_string(), Vec::new())]);
}

#[gpui_kit::test]
fn a_model_that_cannot_read_pictures_says_so(cx: &mut TestAppContext) {
    let (composer, sent, cx) = open(cx, false);
    copy_picture(cx, b"first");
    keys(cx, "ctrl-v");
    assert!(cx.debug_bounds("picture-0").is_none());
    let warning = composer.read_with(cx, |c, _| c.problem());
    assert!(warning.is_some_and(|w| w.contains("can't see images")));
    keys(cx, "enter");
    assert!(sent.borrow().is_empty());
    // The warning leaves by itself.
    cx.executor().advance_clock(std::time::Duration::from_secs(60));
    cx.run_until_parked();
    assert_eq!(composer.read_with(cx, |c, _| c.problem()), None);
}

fn drop_on(cx: &mut VisualTestContext, paths: Vec<std::path::PathBuf>) {
    // The box sits at the bottom of a 1000 x 900 window.
    let position = point(px(500.), px(850.));
    cx.simulate_event(FileDropEvent::Entered { position, paths: ExternalPaths(paths.into_iter().collect()) });
    cx.simulate_event(FileDropEvent::Submit { position });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_dropped_picture_is_a_card_and_another_file_a_pill(cx: &mut TestAppContext) {
    let (_composer, sent, cx) = open(cx, true);
    let folder = std::env::temp_dir().join(format!("aurora-drop-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let (picture, notes) = (folder.join("shot.png"), folder.join("notes.md"));
    std::fs::write(&picture, b"png bytes").unwrap();
    std::fs::write(&notes, b"words").unwrap();
    drop_on(cx, vec![picture, notes.clone()]);
    cx.run_until_parked();
    assert!(cx.debug_bounds("picture-0").is_some());
    keys(cx, "enter");
    std::fs::remove_dir_all(&folder).unwrap();
    let sent = sent.borrow();
    assert_eq!(sent[0].0, format!("@{}", notes.display()));
    assert_eq!(sent[0].1, [b"png bytes".to_vec()]);
}
