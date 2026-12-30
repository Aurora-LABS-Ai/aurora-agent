//! Justified rows by day, worked out from the sizes alone
//! (`lib/gallery/justified-rows.ts`), so the wall never jumps as pixels arrive.

use chrono::{DateTime, Datelike as _, Local, NaiveDate};

const MIN_RATIO: f32 = 0.4;
const MAX_RATIO: f32 = 2.6;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Box_ {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

fn clamp(ratio: f32) -> f32 {
    if ratio.is_finite() && ratio > 0.0 {
        ratio.clamp(MIN_RATIO, MAX_RATIO)
    } else {
        1.0
    }
}

/// One box per ratio, in order, and the height they take.
pub fn layout(ratios: &[f32], width: f32, target: f32, gap: f32) -> (Vec<Box_>, f32) {
    let mut boxes = Vec::with_capacity(ratios.len());
    if width <= 0.0 || ratios.is_empty() {
        return (boxes, 0.0);
    }
    let (mut y, mut start, mut sum) = (0.0, 0, 0.0);
    let mut place = |row: &[f32], height: f32, y: &mut f32| {
        let mut x = 0.0;
        for ratio in row {
            let w = height * clamp(*ratio);
            boxes.push(Box_ {
                x,
                y: *y,
                width: w,
                height,
            });
            x += w + gap;
        }
        *y += height + gap;
    };
    for (index, ratio) in ratios.iter().enumerate() {
        sum += clamp(*ratio);
        let fitted = (width - gap * (index - start) as f32) / sum;
        if fitted <= target {
            place(&ratios[start..=index], fitted, &mut y);
            start = index + 1;
            sum = 0.0;
        }
    }
    if start < ratios.len() {
        let fitted = (width - gap * (ratios.len() - start - 1) as f32) / sum;
        place(&ratios[start..], fitted.min(target), &mut y);
    }
    (boxes, (y - gap).max(0.0))
}

fn day_of(stamp: &str) -> Option<NaiveDate> {
    DateTime::parse_from_rfc3339(stamp)
        .ok()
        .map(|t| t.with_timezone(&Local).date_naive())
}

/// "Today", "Yesterday", "3 December", and the year when it is another one.
pub fn day_label(stamp: &str, today: NaiveDate) -> String {
    let Some(day) = day_of(stamp) else {
        return "Earlier".into();
    };
    match (today - day).num_days() {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        _ if day.year() == today.year() => day.format("%-d %B").to_string(),
        _ => day.format("%-d %B %Y").to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_row_fills_the_width_and_the_last_keeps_its_height() {
        let (boxes, height) = layout(&[1.0, 1.0, 1.0, 1.0], 620.0, 200.0, 10.0);
        assert_eq!(boxes[0].y, boxes[2].y);
        assert!((boxes[2].x + boxes[2].width - 620.0).abs() < 0.01);
        assert_eq!(boxes[3].height, 200.0);
        assert!((height - (boxes[0].height + 10.0 + 200.0)).abs() < 0.01);
        assert!(layout(&[1.0], 0.0, 200.0, 8.0).0.is_empty());
    }

    #[test]
    fn days_are_named() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 23).unwrap();
        assert_eq!(day_label("2026-12-23T12:00:00Z", today), "Today");
        assert_eq!(day_label("2025-01-02T12:00:00Z", today), "2 January 2025");
        assert_eq!(day_label("", today), "Earlier");
    }
}
