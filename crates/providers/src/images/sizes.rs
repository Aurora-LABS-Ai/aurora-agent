//! The sizes a picture model accepts (`lib/images/image-sizes.ts`).

pub const PRESETS: [&str; 9] = [
    "1024x1024",
    "1536x1024",
    "1024x1536",
    "1792x1024",
    "1024x1792",
    "1280x720",
    "720x1280",
    "2048x2048",
    "512x512",
];

/// `WIDTHxHEIGHT` or `auto`, tidied; `None` for anything else.
pub fn normalize(raw: &str) -> Option<String> {
    let text: String = raw.to_lowercase().split_whitespace().collect();
    if text == "auto" {
        return Some(text);
    }
    let (width, height) = text.split_once(['x', '×', '*'])?;
    let edge = |part: &str| {
        part.parse::<u32>()
            .ok()
            .filter(|n| (16..=16384).contains(n))
    };
    Some(format!("{}x{}", edge(width)?, edge(height)?))
}

/// "16:9" and the like, within 3%; empty for `auto`.
pub fn ratio(size: &str) -> String {
    let Some((width, height)) = size.split_once('x') else {
        return String::new();
    };
    let (Ok(width), Ok(height)) = (width.parse::<f64>(), height.parse::<f64>()) else {
        return String::new();
    };
    let ratio = width / height;
    let named = [
        (1.0, "1:1"),
        (4.0 / 3.0, "4:3"),
        (1.5, "3:2"),
        (16.0 / 9.0, "16:9"),
        (1.75, "7:4"),
        (21.0 / 9.0, "21:9"),
        (0.75, "3:4"),
        (2.0 / 3.0, "2:3"),
        (9.0 / 16.0, "9:16"),
        (4.0 / 7.0, "4:7"),
    ];
    if let Some((_, label)) = named.iter().find(|(v, _)| (ratio - v).abs() / v <= 0.03) {
        return label.to_string();
    }
    if ratio >= 1.0 {
        format!("{ratio:.2}:1")
    } else {
        format!("1:{:.2}", 1.0 / ratio)
    }
}

pub fn add(sizes: &mut Vec<String>, default: &mut Option<String>, size: &str) {
    let Some(size) = normalize(size).filter(|s| !sizes.contains(s)) else {
        return;
    };
    sizes.push(size);
    if !default.as_ref().is_some_and(|d| sizes.contains(d)) {
        *default = sizes.first().cloned();
    }
}

pub fn remove(sizes: &mut Vec<String>, default: &mut Option<String>, size: &str) {
    sizes.retain(|s| s != size);
    if default.as_deref().is_none_or(|d| d == size) {
        *default = sizes.first().cloned();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_size_is_tidied_or_refused() {
        assert_eq!(normalize(" 1280 X 720 ").as_deref(), Some("1280x720"));
        assert_eq!(normalize("Auto").as_deref(), Some("auto"));
        assert_eq!(normalize("8x8"), None);
        assert_eq!(normalize("1280"), None);
        assert_eq!(ratio("1280x720"), "16:9");
    }

    #[test]
    fn the_default_stays_a_listed_size() {
        let (mut sizes, mut default) = (Vec::new(), None);
        add(&mut sizes, &mut default, "1024x1024");
        add(&mut sizes, &mut default, "1280x720");
        assert_eq!(default.as_deref(), Some("1024x1024"));
        remove(&mut sizes, &mut default, "1024x1024");
        assert_eq!(default.as_deref(), Some("1280x720"));
    }
}
