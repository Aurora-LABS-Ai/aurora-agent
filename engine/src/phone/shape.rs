//! Android's own screen shape (rounded corners, a camera hole) against the
//! skin the Phone tab draws.
//!
//! An emulator image carries "emulation" overlays that draw a device's
//! rounded corners and punch-hole INTO the screen, and the emulator switches
//! on the pair for the AVD's device (`hw.device.name`) a few seconds after
//! every boot. The control channel's picture includes them (`adb screencap`
//! does not). When the Phone tab puts that picture inside its Galaxy skin,
//! which has its own corners and camera hole, the person sees both: black
//! rounded corners inside the glass and a second, off-centre dot (Alvan,
//! 2026-11-24: a Pixel 9 AVD with a 1440 × 3120 Galaxy screen).
//!
//! So after Aurora starts a phone whose screen has the skin's shape, those
//! overlays are switched off and SystemUI is restarted once (it only redraws
//! the corners when it starts). This is the procedure Alvan's device manager
//! already uses (`DEVICE-SKIN-EMULATOR/device-manager/core/postboot.py`):
//! keep correcting until the state holds for two checks, because the emulator
//! turns them back on.
//!
//! A phone drawn WITHOUT the skin (any other screen shape) keeps Android's
//! own corners and camera hole: there they are the only ones.

use std::time::{Duration, Instant};

use super::adb::Adb;

/// The Galaxy skin's screen as the Phone tab draws it
/// (`src/apps/agent/lib/browser/devices.ts`, the `android` preset).
const SKIN_SCREEN: (u32, u32) = (1440, 3120);
/// How close a screen's shape must be to wear the skin: the tab's own rule
/// (`lib/phone/phone-layout.ts`, `near`).
const SHAPE_TOLERANCE: f64 = 0.03;

const CHECK_EVERY: Duration = Duration::from_secs(5);
const GIVE_UP_AFTER: Duration = Duration::from_secs(60);

/// Does the Phone tab draw this upright screen inside its Galaxy skin?
#[must_use]
pub fn wears_the_skin(natural: (u32, u32)) -> bool {
    if natural.0 == 0 || natural.1 == 0 || natural.0 >= natural.1 {
        return false;
    }
    let skin = f64::from(SKIN_SCREEN.0) / f64::from(SKIN_SCREEN.1);
    let shape = f64::from(natural.0) / f64::from(natural.1);
    (shape - skin).abs() / skin < SHAPE_TOLERANCE
}

/// The screen-shape overlays that are switched on, from `cmd overlay list`
/// (`[x] com.android.systemui.emulation.pixel_9`). Only the two families that
/// draw a device's corners and camera hole: the developer-option cutouts
/// (`com.android.internal.display.cutout.emulation.*`) are the person's own
/// choice and are left alone.
#[must_use]
pub fn shape_overlays_on(list: &str) -> Vec<String> {
    list.lines()
        .filter_map(|line| line.trim().strip_prefix("[x]"))
        .map(str::trim)
        .filter(|name| {
            name.starts_with("com.android.internal.emulation.") || name.starts_with("com.android.systemui.emulation.")
        })
        .map(str::to_string)
        .collect()
}

/// Switch off Android's own corners and camera hole on a phone that wears the
/// skin. Runs after a start, in the background: it takes up to a minute
/// because the emulator switches them back on once, a few seconds after boot.
/// Failures are logged, never shown: the phone works either way.
pub async fn match_skin(adb: Adb, natural: (u32, u32)) {
    if !wears_the_skin(natural) {
        return;
    }
    let deadline = Instant::now() + GIVE_UP_AFTER;
    let (mut changed, mut stable) = (false, 0u32);
    while stable < 2 && Instant::now() < deadline {
        tokio::time::sleep(CHECK_EVERY).await;
        let list = match adb.shell("cmd overlay list", Duration::from_secs(10)).await {
            Ok(list) => list,
            // The phone went away (stopped during the minute): nothing to do.
            Err(_) => return,
        };
        let on = shape_overlays_on(&list);
        if on.is_empty() {
            stable += 1;
            continue;
        }
        stable = 0;
        for name in on {
            // The names come from the phone's own list and hold only package
            // characters; anything else is skipped rather than sent to a shell.
            if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_') {
                continue;
            }
            match adb.shell(&format!("cmd overlay disable --user 0 {name}"), Duration::from_secs(10)).await {
                Ok(_) => changed = true,
                Err(reason) => crate::logging::log_warn("phone", &format!("could not switch off {name}: {reason}")),
            }
        }
    }
    if changed {
        // SystemUI draws the corners once, when it starts.
        tokio::time::sleep(Duration::from_secs(3)).await;
        let _ = adb.shell_any("am crash com.android.systemui", Duration::from_secs(10)).await;
        crate::logging::log_info(
            "phone",
            &format!("{}: switched off Android's own screen corners and camera hole (the skin draws them)", adb.serial()),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_screen_of_the_skins_shape_wears_it() {
        assert!(wears_the_skin((1440, 3120)));
        assert!(wears_the_skin((1080, 2340)), "the same shape at another size");
        assert!(!wears_the_skin((1080, 2424)), "a Pixel 9's own screen is narrower");
        assert!(!wears_the_skin((1920, 1080)), "a TV");
        assert!(!wears_the_skin((0, 0)));
    }

    /// The list is the one read off Alvan's phone on 2026-11-24.
    #[test]
    fn only_the_device_shape_overlays_that_are_on_are_named() {
        let list = "\
com.android.internal.display.cutout.emulation.hole
[ ] com.android.internal.display.cutout.emulation.corner
[x] com.android.internal.display.cutout.emulation.double
[x] com.google.android.networkstack.tethering.emulator
[x] com.android.internal.ranchu.commonoverlay
[x] com.android.internal.emulation.pixel_9
[ ] com.android.internal.emulation.pixel_9_pro
[x] com.android.systemui.emulation.pixel_9
";
        assert_eq!(
            shape_overlays_on(list),
            ["com.android.internal.emulation.pixel_9", "com.android.systemui.emulation.pixel_9"]
        );
        assert!(shape_overlays_on("[ ] com.android.systemui.emulation.pixel_9\n").is_empty());
    }
}
