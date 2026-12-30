//! The settings: nothing set looks as before, every value stays inside its
//! limits, and no file can stop the window from starting.

use std::fs;
use std::path::PathBuf;

use aurora_theme::{
    hex, Appearance, ColorChoice, Density, Mode, ReduceMotion, Setting, Settings, Theme,
    CHAT_LINE_LIMITS, CHAT_SIZE_LIMITS, CODE_SIZE_LIMITS, SETTINGS_FILE, SETTINGS_FILE_BEFORE,
    SETTINGS_VERSION, UI_SIZE_LIMITS, Windows,
};
use gpui_kit::px;

/// Windows as it ships: the given colours, animations on.
fn windows(appearance: Appearance) -> Windows {
    Windows {
        appearance,
        reduce_motion: false,
    }
}

fn folder(name: &str) -> PathBuf {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    folder
}

fn changed() -> Settings {
    Settings {
        mode: Mode::System,
        ui_font: "Calibri".into(),
        ui_size: 15.0,
        code_font: "Cascadia Mono".into(),
        code_size: 14.0,
        chat_size: 17.0,
        chat_line: 1.7,
        roundness: 0.5,
        spacing: Density::Roomy,
        inline_code_box: false,
        outlines: true,
        reduce_motion: ReduceMotion::On,
        version: SETTINGS_VERSION,
        dark: ColorChoice {
            background: hex(0x101418),
            text: hex(0xd0d0d0),
            accent: hex(0xe0a030),
            contrast: 70.0,
        },
        light: ColorChoice {
            background: hex(0xfaf6ee),
            ..ColorChoice::stock(Appearance::Light)
        },
    }
}

#[test]
fn with_nothing_set_the_window_looks_as_before() {
    let t = Theme::build(&Settings::default(), windows(Appearance::Light));
    assert_eq!(t.appearance, Appearance::Dark);
    assert_eq!(t.inputs, aurora_theme::aurora_inputs(Appearance::Dark));
    assert_eq!(
        (
            t.roles.get(aurora_theme::Role::Name).size,
            t.roles.get(aurora_theme::Role::Reply).size,
            t.roles.get(aurora_theme::Role::Own).size,
            t.roles.get(aurora_theme::Role::Code).size,
        ),
        (px(14.), px(15.), px(15.), px(12.))
    );
    assert_eq!((t.font.message_line, t.font.message_user_line), (1.75, 1.625));
    assert_eq!(t.display_font.as_ref(), "Geist");
    let s = t.space;
    assert_eq!(
        [s.half, s.s1, s.s1h, s.s2, s.s2h, s.s3, s.s4, s.s5, s.s6],
        [2., 4., 6., 8., 10., 12., 16., 20., 24.].map(px)
    );
    let c = t.control;
    assert_eq!(
        [c.xs, c.sm, c.md, c.lg, c.xl].map(|size| size.height),
        [20., 28., 36., 36., 40.].map(px)
    );
    let r = t.radius;
    assert_eq!(
        [r.xxs, r.xs, r.sm, r.md, r.lg, r.xl, r.bubble, r.composer, r.pill],
        [2., 3., 4., 8., 12., 16., 14., 16., 999.].map(px)
    );
    assert_eq!((t.ui_font.as_ref(), t.code_font.as_ref()), ("Inter", "JetBrains Mono"));
    assert!(!t.settings.inline_code_box);

    let light = Settings {
        mode: Mode::Light,
        ..Settings::default()
    };
    let t = Theme::build(&light, windows(Appearance::Dark));
    assert_eq!(t.inputs, aurora_theme::aurora_inputs(Appearance::Light));
    // Following Windows takes what Windows says.
    let system = Settings {
        mode: Mode::System,
        ..Settings::default()
    };
    assert_eq!(Theme::build(&system, windows(Appearance::Light)).appearance, Appearance::Light);
}

#[test]
fn no_value_can_leave_its_limits() {
    let wild = Settings {
        ui_size: 400.0,
        code_size: -3.0,
        chat_size: f32::NAN,
        chat_line: 0.0,
        roundness: f32::INFINITY,
        ui_font: "   ".into(),
        code_font: "x".repeat(500),
        dark: ColorChoice {
            // White background in dark mode, text and accent on top of it.
            background: hex(0xffffff),
            text: hex(0x121212),
            accent: hex(0x141414),
            contrast: 900.0,
        },
        light: ColorChoice {
            background: hex(0x000000),
            text: hex(0xfefefe),
            accent: hex(0xffffff),
            contrast: -5.0,
        },
        ..Settings::default()
    }
    .limited();
    let stock = Settings::default();
    assert_eq!(wild.ui_size, UI_SIZE_LIMITS.1);
    assert_eq!(wild.code_size, CODE_SIZE_LIMITS.0);
    assert_eq!(wild.chat_size, stock.chat_size);
    assert_eq!(wild.chat_line, CHAT_LINE_LIMITS.0);
    assert_eq!(wild.roundness, stock.roundness);
    assert_eq!((wild.ui_font, wild.code_font), (stock.ui_font, stock.code_font));
    assert_eq!(wild.dark.background, stock.dark.background);
    assert_eq!(wild.dark.text, stock.dark.text);
    assert_eq!(wild.dark.accent, stock.dark.accent);
    assert_eq!(wild.dark.contrast, 100.0);
    assert_eq!(wild.light.background, stock.light.background);
    assert_eq!(wild.light.text, stock.light.text);
    assert_eq!(wild.light.accent, stock.light.accent);
    assert_eq!(wild.light.contrast, 0.0);
    assert!(CHAT_SIZE_LIMITS.0 < stock.chat_size && stock.chat_size < CHAT_SIZE_LIMITS.1);
}

#[test]
fn limits_leave_good_values_alone() {
    assert_eq!(changed().limited(), changed());
    assert_eq!(Settings::default().limited(), Settings::default());
}

#[test]
fn each_setting_resets_alone_and_all_together() {
    let all = [
        Setting::Mode,
        Setting::DarkColors,
        Setting::LightColors,
        Setting::UiFont,
        Setting::UiSize,
        Setting::CodeFont,
        Setting::CodeSize,
        Setting::ChatSize,
        Setting::ChatLine,
        Setting::Roundness,
        Setting::Spacing,
        Setting::Motion,
        Setting::InlineCode,
        Setting::Outlines,
    ];
    let mut settings = changed();
    settings.reset(Setting::UiSize);
    assert_eq!(settings.ui_size, 14.0);
    assert_eq!(settings.chat_size, 17.0);
    for setting in all {
        settings.reset(setting);
    }
    assert_eq!(settings, Settings::default());
}

#[test]
fn settings_come_back_from_their_file() {
    let folder = folder("theme-save");
    assert_eq!(Settings::load(&folder), Settings::default());
    changed().save(&folder).unwrap();
    assert_eq!(Settings::load(&folder), changed());
    Settings::default().save(&folder).unwrap();
    assert_eq!(Settings::load(&folder), Settings::default());
}

#[test]
fn a_damaged_file_gives_the_defaults() {
    let folder = folder("theme-damaged");
    for text in [
        "",
        "{ not json",
        "[1, 2]",
        r#"{"ui_size": "big"}"#,
        r##"{"dark": {"background": "#zzz"}}"##,
    ] {
        fs::write(folder.join(SETTINGS_FILE), text).unwrap();
        assert_eq!(Settings::load(&folder), Settings::default(), "{text:?}");
    }
    // A file from before a setting existed keeps what it has.
    fs::write(folder.join(SETTINGS_FILE), r#"{"version": 2, "chat_size": 18, "other": 1}"#).unwrap();
    let loaded = Settings::load(&folder);
    assert_eq!(loaded.chat_size, 18.0);
    assert_eq!(loaded.dark, Settings::default().dark);
}

/// A file written before the new stock: fonts, sizes and line height move to it
/// once, the rest stays, the old file is kept, and later choices win again.
#[test]
fn an_older_file_takes_the_new_fonts_once() {
    let folder = folder("theme-older");
    // As the window wrote it before: every field, no version.
    let mut before = serde_json::to_value(changed()).unwrap();
    before.as_object_mut().unwrap().remove("version");
    let old = before.to_string();
    fs::write(folder.join(SETTINGS_FILE), &old).unwrap();
    let loaded = Settings::load(&folder);
    let stock = Settings::default();
    assert_eq!(
        (&loaded.ui_font, loaded.ui_size, &loaded.code_font, loaded.code_size, loaded.chat_size, loaded.chat_line),
        (&stock.ui_font, stock.ui_size, &stock.code_font, stock.code_size, stock.chat_size, stock.chat_line)
    );
    let mine = changed();
    assert_eq!(
        (loaded.mode, loaded.dark, loaded.light, loaded.roundness, loaded.outlines, loaded.spacing),
        (mine.mode, mine.dark, mine.light, mine.roundness, mine.outlines, mine.spacing)
    );
    assert_eq!(loaded.reduce_motion, mine.reduce_motion);
    assert_eq!(fs::read_to_string(folder.join(SETTINGS_FILE_BEFORE)).unwrap(), old);

    // Chosen again afterwards: kept, and the kept old file is not written over.
    let mine = Settings { ui_font: "Arial".into(), chat_size: 18.0, ..loaded };
    mine.save(&folder).unwrap();
    assert_eq!(Settings::load(&folder), mine);
    assert_eq!(fs::read_to_string(folder.join(SETTINGS_FILE_BEFORE)).unwrap(), old);
}

/// A file from when Consolas was the stock names it whether it was chosen or
/// not: it takes the new code face, keeps all that was set and is not written.
/// Consolas chosen from now on stays.
#[test]
fn the_old_code_face_gives_way_and_nothing_else_does() {
    let folder = folder("theme-code-face");
    let file = |settings: &Settings| {
        let text = serde_json::to_string(settings).unwrap();
        fs::write(folder.join(SETTINGS_FILE), &text).unwrap();
        text
    };
    let set = Settings { code_font: "Consolas".into(), version: 2, ..changed() };
    let text = file(&set);
    assert_eq!(
        Settings::load(&folder),
        Settings { code_font: Settings::default().code_font, version: SETTINGS_VERSION, ..set }
    );
    assert_eq!(fs::read_to_string(folder.join(SETTINGS_FILE)).unwrap(), text);

    let chosen = Settings { code_font: "Fira Code".into(), version: 2, ..changed() };
    file(&chosen);
    assert_eq!(Settings::load(&folder).code_font, "Fira Code");

    let now = Settings { code_font: "Consolas".into(), ..changed() };
    now.save(&folder).unwrap();
    assert_eq!(Settings::load(&folder), now);
}

#[test]
fn following_windows_takes_its_dark_light_and_animation_switches() {
    for appearance in [Appearance::Dark, Appearance::Light] {
        for reduce_motion in [false, true] {
            let windows = Windows {
                appearance,
                reduce_motion,
            };
            let follow = Settings {
                mode: Mode::System,
                reduce_motion: ReduceMotion::System,
                ..Settings::default()
            };
            let t = Theme::build(&follow, windows);
            assert_eq!(t.appearance, appearance);
            assert_eq!(t.reduce_motion, reduce_motion);

            // A choice of one's own wins over Windows.
            for (mode, motion, shown, reduced) in [
                (Mode::Dark, ReduceMotion::On, Appearance::Dark, true),
                (Mode::Light, ReduceMotion::Off, Appearance::Light, false),
            ] {
                let own = Settings {
                    mode,
                    reduce_motion: motion,
                    ..Settings::default()
                };
                let t = Theme::build(&own, windows);
                assert_eq!((t.appearance, t.reduce_motion), (shown, reduced));
            }
        }
    }
}
