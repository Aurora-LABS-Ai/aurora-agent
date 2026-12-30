//! The devices a page can be shown as, and where everything goes. The numbers
//! are today's (`lib/browser/devices.ts`), measured from the same skins.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Box2 {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, PartialEq)]
pub struct Device {
    pub id: &'static str,
    pub label: &'static str,
    /// Frame and screen-mask pictures under the app's `devices/` folder.
    pub skin: Option<(&'static str, &'static str)>,
    /// The whole frame at 1:1.
    pub frame: (f32, f32),
    /// The screen inside it, and its corner radius.
    pub screen: Box2,
    pub corner: f32,
    /// Height of the status bar above the page. 0 for a full-screen phone,
    /// whose island or camera hides what is under it.
    pub status: f32,
    pub viewport_width: f32,
    pub density: f64,
    pub user_agent: &'static str,
}

pub const DEVICES: [Device; 3] = [
    Device {
        id: "iphone",
        label: "iPhone",
        skin: Some(("iphone-18-pro-max/frame-black.png", "iphone-18-pro-max/screen-mask.png")),
        frame: (1437. / 3., 2967. / 3.),
        screen: Box2 { x: 58. / 3., y: 51. / 3., width: 1320. / 3., height: 2868. / 3. },
        corner: 174. / 3.,
        status: 0.,
        viewport_width: 440.,
        density: 3.,
        user_agent: "Mozilla/5.0 (iPhone; CPU iPhone OS 18_6 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Mobile/15E148 Safari/604.1",
    },
    Device {
        id: "android",
        label: "Android",
        skin: Some(("galaxy-s24-ultra/frame-titanium-black.png", "galaxy-s24-ultra/screen-mask.png")),
        frame: (1593. / 3.75, 3250. / 3.75),
        screen: Box2 { x: 71. / 3.75, y: 60. / 3.75, width: 1440. / 3.75, height: 3120. / 3.75 },
        corner: 16. / 3.75,
        status: 0.,
        viewport_width: 384.,
        density: 3.75,
        user_agent: "Mozilla/5.0 (Linux; Android 14; SM-S928B) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Mobile Safari/537.36",
    },
    // Today's tablet is drawn with devices.css: `tablet.rs` draws it here.
    Device {
        id: "tablet",
        label: "Tablet",
        skin: None,
        frame: (560., 778.),
        screen: Box2 { x: 29., y: 29., width: 502., height: 720. },
        corner: 9.,
        status: 24.,
        viewport_width: 834.,
        density: 2.,
        user_agent: "Mozilla/5.0 (iPad; CPU OS 17_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.5 Mobile/15E148 Safari/604.1",
    },
];

/// Room between the frame and the area's edges, and the smallest it shrinks.
const PAD: f32 = 16.;
const SMALLEST: f32 = 0.25;

pub struct Layout {
    pub scale: f32,
    pub frame: Box2,
    /// The whole screen: the status bar and the page.
    pub screen: Box2,
    /// Where the page goes.
    pub page: Box2,
}

impl Device {
    pub fn by_id(id: &str) -> Option<&'static Device> {
        DEVICES.iter().find(|d| d.id == id)
    }

    /// The page's own size in CSS pixels.
    pub fn page_size(&self) -> (i32, i32) {
        let height = (self.screen.height - self.status) * self.viewport_width / self.screen.width;
        (self.viewport_width.round() as i32, height.round() as i32)
    }

    /// Fit the frame into the area, centred, never larger than 1:1.
    pub fn layout(&self, width: f32, height: f32) -> Layout {
        let fit = ((width - PAD * 2.) / self.frame.0).min((height - PAD * 2.) / self.frame.1).min(1.);
        let scale = if fit.is_finite() { fit.max(SMALLEST) } else { SMALLEST };
        let frame = Box2 {
            x: (width - self.frame.0 * scale) / 2.,
            y: (height - self.frame.1 * scale) / 2.,
            width: self.frame.0 * scale,
            height: self.frame.1 * scale,
        };
        let screen = Box2 {
            x: frame.x + self.screen.x * scale,
            y: frame.y + self.screen.y * scale,
            width: self.screen.width * scale,
            height: self.screen.height * scale,
        };
        // The page starts under the status bar, where there is one.
        let bar = self.status * scale;
        let page = Box2 { y: screen.y + bar, height: screen.height - bar, ..screen };
        Layout { scale, frame, screen, page }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_is_centred_and_its_page_keeps_the_devices_shape() {
        let phone = Device::by_id("iphone").expect("listed");
        assert_eq!(phone.page_size(), (440, 956));
        let layout = phone.layout(800., 600.);
        assert!((layout.frame.x - (800. - layout.frame.width) / 2.).abs() < 0.01);
        assert!(layout.frame.height <= 568.01);
        assert!((layout.page.width / layout.page.height - 440. / 956.).abs() < 0.001);
        assert_eq!(phone.layout(4000., 4000.).scale, 1.);
        assert_eq!(phone.layout(10., 10.).scale, 0.25);
    }
}
