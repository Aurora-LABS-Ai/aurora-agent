//! What a message looks like in the chat before it has been sent: its pictures
//! as they were added and its pills. Quick, so the window can show the message
//! the moment it leaves the message box; the engine's own version replaces it.

use std::sync::Arc;

use aurora_chat_model::Picture;

use crate::saved::{element_pill, slash_pills, Pill};
use crate::Attachments;

impl Attachments {
    /// The pictures as the files are. Nothing is decoded or shrunk here.
    pub fn pictures_at_once(&self) -> Vec<Picture> {
        self.pictures
            .iter()
            .map(|file| Picture {
                media_type: image::guess_format(file)
                    .map_or_else(|_| String::new(), |format| format.to_mime_type().to_string()),
                width: 0,
                height: 0,
                data: Arc::from(file.as_slice()),
            })
            .collect()
    }

    pub fn pills_at_once(&self) -> Vec<Pill> {
        let word = |value: &serde_json::Value, key: &str| value[key].as_str().map(str::to_string);
        let slash: Vec<(String, String)> = self
            .chips
            .iter()
            .filter_map(|chip| Some((word(chip, "kind")?, word(chip, "title")?)))
            .collect();
        let mut pills = slash_pills(slash.iter().map(|(kind, title)| (kind.as_str(), title.as_str())));
        let picked = self.context.as_ref().and_then(|context| context["pickedElements"].as_array());
        pills.extend(picked.into_iter().flatten().filter_map(|entry| {
            let element = &entry["element"];
            Some(element_pill(
                entry["index"].as_i64()?,
                element["tagName"].as_str()?,
                element["text"].as_str(),
                element["component"].as_str(),
                element["path"].as_str(),
                element["selector"].as_str().unwrap_or_default(),
                element["url"].as_str(),
            ))
        }));
        pills
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_message_is_whole_before_it_is_sent() {
        let sent = Attachments {
            pictures: vec![b"\x89PNG\r\n\x1a\n....".to_vec(), b"no picture".to_vec()],
            chips: vec![json!({"kind": "skill", "title": "review"}), json!({"kind": "other", "title": "x"})],
            context: Some(json!({"pickedElements": [{"index": 1, "element":
                {"tagName": "button", "text": " Save ", "selector": "#save"}}]})),
            ..Attachments::default()
        };
        let kinds: Vec<_> = sent.pictures_at_once().into_iter().map(|p| p.media_type).collect();
        assert_eq!(kinds, ["image/png", ""], "one that is no picture says so in its tile");
        let pills = sent.pills_at_once();
        let said: Vec<_> = pills.iter().map(|p| (p.title.as_str(), p.marker.as_deref())).collect();
        assert_eq!(said, [("review", None), ("<button> Save", Some("@element:1"))]);
    }
}
