//! The marks drawn on a picture, kept in the picture's own pixels, and put
//! into the picture when the person is done.

use std::io::Cursor;

use image::{ImageFormat, Rgba, RgbaImage};

/// The marker colours, as today's. They are ink in the picture, not window
/// colours.
pub(crate) const COLORS: [(u32, &str); 6] = [
    (0xff4d4f, "Red"), // theme-exempt: ink
    (0xffd60a, "Yellow"), // theme-exempt: ink
    (0x34c759, "Green"), // theme-exempt: ink
    (0x3994bc, "Blue"), // theme-exempt: ink
    (0xffffff, "White"), // theme-exempt: ink
    (0x0a0a0a, "Black"), // theme-exempt: ink
];

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Stroke {
    pub color: u32,
    pub boxed: bool,
    pub points: Vec<(f32, f32)>,
}

impl Stroke {
    /// The line segments it draws: the pen's path, or the box's four sides.
    pub fn lines(&self) -> Vec<(f32, f32)> {
        match (self.boxed, self.points.first(), self.points.last()) {
            (true, Some(&(x0, y0)), Some(&(x1, y1))) => {
                vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1), (x0, y0)]
            }
            _ => self.points.clone(),
        }
    }
}

/// How wide a mark is on a picture of this size.
pub(crate) fn width(size: (u32, u32)) -> f32 {
    (size.0.max(size.1) as f32 / 300.0).round().max(2.0)
}

fn dot(picture: &mut RgbaImage, (x, y): (f32, f32), radius: f32, ink: Rgba<u8>) {
    let (w, h) = picture.dimensions();
    let edge = |v: f32, max: u32| (v.max(0.0) as u32).min(max);
    for py in edge(y - radius, h)..edge(y + radius + 1.0, h) {
        for px in edge(x - radius, w)..edge(x + radius + 1.0, w) {
            let (dx, dy) = (px as f32 - x, py as f32 - y);
            if dx * dx + dy * dy <= radius * radius {
                picture.put_pixel(px, py, ink);
            }
        }
    }
}

/// The picture with its marks, as a PNG.
pub(crate) fn flatten(source: &[u8], strokes: &[Stroke]) -> Result<Vec<u8>, image::ImageError> {
    let mut picture = image::load_from_memory(source)?.to_rgba8();
    let radius = width(picture.dimensions()) / 2.0;
    for stroke in strokes {
        let [_, r, g, b] = stroke.color.to_be_bytes();
        let ink = Rgba([r, g, b, 255]);
        let points = stroke.lines();
        if let [only] = points[..] {
            dot(&mut picture, only, radius, ink);
        }
        for pair in points.windows(2) {
            let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
            // Dots half a radius apart read as one round line.
            let steps = ((x1 - x0).hypot(y1 - y0) / (radius / 2.0).max(1.0)).ceil().max(1.0);
            for step in 0..=steps as u32 {
                let t = step as f32 / steps;
                dot(&mut picture, (x0 + (x1 - x0) * t, y0 + (y1 - y0) * t), radius, ink);
            }
        }
    }
    let mut png = Cursor::new(Vec::new());
    picture.write_to(&mut png, ImageFormat::Png)?;
    Ok(png.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_marks_its_sides_and_leaves_the_middle() {
        let mut blank = Cursor::new(Vec::new());
        RgbaImage::from_pixel(100, 60, Rgba([0, 0, 0, 255]))
            .write_to(&mut blank, ImageFormat::Png)
            .unwrap();
        let stroke = Stroke {
            color: COLORS[0].0,
            boxed: true,
            points: vec![(10.0, 10.0), (50.0, 30.0), (90.0, 50.0)],
        };
        let out = flatten(&blank.into_inner(), &[stroke]).unwrap();
        let out = image::load_from_memory(&out).unwrap().to_rgba8();
        assert_eq!(out.dimensions(), (100, 60));
        assert_eq!(out.get_pixel(50, 10).0, [255, 0x4d, 0x4f, 255]);
        assert_eq!(out.get_pixel(90, 30).0, [255, 0x4d, 0x4f, 255]);
        assert_eq!(out.get_pixel(50, 30).0, [0, 0, 0, 255]);
    }
}
