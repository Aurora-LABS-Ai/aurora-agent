//! The gallery as the engine lists it (`services/gallery/gallery-service.ts`).

use serde::Deserialize;
use serde_json::Value;

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Picture {
    pub thread_id: String,
    pub thread_title: String,
    pub name: String,
    pub path: String,
    /// `generated`, `edited` or `attached`.
    pub source: String,
    pub media_type: String,
    /// Pixels for a picture. A video gives its shape instead (aspect ratio
    /// over 1), which is not a whole number.
    pub width: f32,
    pub height: f32,
    pub prompt: Option<String>,
    pub model: Option<String>,
    pub created_at: String,
    pub hidden: bool,
    /// Present on a video.
    pub video: Option<Value>,
}

impl Picture {
    // A late clear decode must never be drawn in a hidden tile (or vice versa).
    pub(crate) fn thumbnail_key(&self) -> String {
        format!("{}:{}", self.hidden, self.id())
    }

    pub fn id(&self) -> String {
        format!("{}/{}", self.thread_id, self.name)
    }

    pub fn title(&self) -> &str {
        self.prompt
            .as_deref()
            .filter(|p| !p.trim().is_empty())
            .unwrap_or(&self.name)
    }

    /// Width over height, for its box before any pixel is read.
    pub fn ratio(&self) -> f32 {
        if self.width <= 0.0 || self.height <= 0.0 {
            1.0
        } else {
            self.width / self.height
        }
    }

    /// A video still on its way: nothing to play yet, and not failed.
    pub fn waiting(&self) -> bool {
        self.video.as_ref().is_some_and(|video| {
            self.path.is_empty()
                && !matches!(video["status"].as_str(), Some("failed" | "cancelled" | "unknown"))
        })
    }

    /// Whether the file is one a video player opens. Only such a file is ever
    /// handed to Windows.
    pub fn playable(&self) -> bool {
        self.video.is_some()
            && std::path::Path::new(&self.path)
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| {
                    ["mp4", "webm", "mov"].iter().any(|known| ext.eq_ignore_ascii_case(known))
                })
    }

    pub fn is_generated(&self) -> bool {
        self.source != "attached" && self.video.is_none()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Section {
    #[default]
    All,
    Generated,
    Attached,
    Videos,
}

impl Section {
    pub const ALL: [(Section, &'static str, &'static str); 4] = [
        (Section::All, "all", "All"),
        (Section::Generated, "generated", "Generated"),
        (Section::Attached, "attached", "Pasted & uploaded"),
        (Section::Videos, "videos", "Videos"),
    ];

    pub fn holds(self, picture: &Picture) -> bool {
        match self {
            Section::All => true,
            Section::Generated => picture.is_generated(),
            Section::Attached => picture.source == "attached",
            Section::Videos => picture.video.is_some(),
        }
    }

    pub fn empty(self) -> &'static str {
        match self {
            Section::All => "No images or videos yet.",
            Section::Generated => "No generated images yet.",
            Section::Attached => "No pasted or uploaded images yet.",
            Section::Videos => "No videos yet.",
        }
    }
}

/// Every word of the query is somewhere in the prompt, chat, model or name.
pub fn matches(picture: &Picture, query: &str) -> bool {
    let text = format!(
        "{} {} {} {}",
        picture.prompt.as_deref().unwrap_or_default(),
        picture.thread_title,
        picture.model.as_deref().unwrap_or_default(),
        picture.name
    )
    .to_lowercase();
    query
        .to_lowercase()
        .split_whitespace()
        .all(|word| text.contains(word))
}

/// `chat_gallery_list`: pictures and videos together, newest first, and what
/// could not be read.
pub fn read_list(answer: Value) -> Result<(Vec<Picture>, Vec<String>), String> {
    let mut pictures: Vec<Picture> = Vec::new();
    for key in ["images", "videos"] {
        for row in answer[key].as_array().into_iter().flatten() {
            pictures.push(
                serde_json::from_value(row.clone())
                    .map_err(|e| format!("A picture could not be read: {e}"))?,
            );
        }
    }
    pictures.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    let warnings = answer["warnings"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|w| w.as_str().map(str::to_string))
        .collect();
    Ok((pictures, warnings))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn videos_join_the_pictures_newest_first_and_filters_hold() {
        let (all, warnings) = read_list(json!({
            "images": [{"threadId": "t", "name": "a.png", "source": "attached", "createdAt": "2026-01-01", "width": 200, "height": 100}],
            "videos": [{"threadId": "t", "name": "v", "video": {}, "createdAt": "2026-02-01", "prompt": "A Blue Fox"}],
            "warnings": ["one file is missing"]
        }))
        .unwrap();
        assert_eq!(all[0].name, "v");
        assert_eq!(warnings.len(), 1);
        assert_eq!(all[1].ratio(), 2.0);
        assert!(Section::Attached.holds(&all[1]) && !Section::Generated.holds(&all[0]));
        assert!(matches(&all[0], "fox blue") && !matches(&all[0], "red"));
    }

    /// The engine gives a video its shape as `width` (16:9 is 1.77…) and 1:
    /// one video in any chat used to make the whole list unreadable.
    #[test]
    fn a_videos_shape_is_read_and_says_whether_it_can_play() {
        let row = |status: &str, path: &str| {
            json!({"threadId": "t", "name": "j.mp4", "path": path, "width": 1.7777777777777777,
                "height": 1, "video": {"status": status, "aspectRatio": 1.7777777777777777}})
        };
        let (all, _) = read_list(json!({ "videos": [
            row("succeeded", r"C:\chat\assets\videos\j.mp4"),
            row("running", ""),
            row("failed", ""),
            row("succeeded", r"C:\chat\assets\videos\j.exe"),
        ] }))
        .expect("videos are read");
        assert!((all[0].ratio() - 16.0 / 9.0).abs() < 0.01);
        assert!(all[0].playable() && !all[0].waiting());
        assert!(all[1].waiting() && !all[1].playable());
        assert!(!all[2].waiting());
        assert!(!all[3].playable(), "only a video file is handed to Windows");
    }
}
