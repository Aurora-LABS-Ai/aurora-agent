//! Where the phone, its skin and its picture go in the tab
//! (`lib/phone/phone-layout.ts`). The skin is the Galaxy S24 Ultra the browser
//! panel ships. It is used when the picture has the skin's screen shape, upright
//! or sideways; any other phone gets a plain rounded screen, because a picture
//! stretched into the wrong glass is worse than no glass.

use gpui_kit::{point, px, size, Bounds, Pixels};

/// The frame and the screen inside it, in the frame picture's own pixels.
const FRAME: (f32, f32) = (1593., 3250.);
const SCREEN_AT: (f32, f32) = (71., 60.);
const SCREEN: (f32, f32) = (1440., 3120.);
/// How far a picture's shape may be from the skin's screen and still wear it.
const NEAR: f32 = 0.03;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    /// The whole phone, centred in the room.
    pub device: Bounds<Pixels>,
    /// Where the live picture goes, and where a finger lands.
    pub screen: Bounds<Pixels>,
    pub skin: bool,
    /// Turned a quarter to the left, as Android's ROTATION_90.
    pub landscape: bool,
}

fn centred(room: Bounds<Pixels>, width: Pixels, height: Pixels) -> Bounds<Pixels> {
    let spare = point(room.size.width - width, room.size.height - height);
    Bounds::new(
        room.origin + point(spare.x / 2., spare.y / 2.),
        size(width, height),
    )
}

/// The phone in `room` for a picture of `aspect` (width / height).
pub fn place(room: Bounds<Pixels>, aspect: f32, has_skin: bool) -> Placed {
    let (wide, tall) = (f32::from(room.size.width), f32::from(room.size.height));
    let shape = SCREEN.0 / SCREEN.1;
    let near = |a: f32| (a - shape).abs() / shape < NEAR;
    let landscape = aspect > 1.;
    let skin = has_skin && near(if landscape { 1. / aspect } else { aspect });
    if !skin {
        let s = (wide / aspect).min(tall);
        let device = centred(room, px(s * aspect), px(s));
        return Placed {
            device,
            screen: device,
            skin,
            landscape,
        };
    }
    let (fw, fh) = FRAME;
    let (frame, at, screen) = if landscape {
        // Turning the upright frame -90° takes a point (x, y) to (y, fw - x):
        // the screen's sides swap.
        (
            (fh, fw),
            (SCREEN_AT.1, fw - SCREEN_AT.0 - SCREEN.0),
            (SCREEN.1, SCREEN.0),
        )
    } else {
        (FRAME, SCREEN_AT, SCREEN)
    };
    let s = (wide / frame.0).min(tall / frame.1);
    let device = centred(room, px(frame.0 * s), px(frame.1 * s));
    Placed {
        device,
        screen: Bounds::new(
            device.origin + point(px(at.0 * s), px(at.1 * s)),
            size(px(screen.0 * s), px(screen.1 * s)),
        ),
        skin,
        landscape,
    }
}
