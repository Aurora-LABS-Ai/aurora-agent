//! Pictures sent with a message. They travel inside the message text as
//! `<aurora_image>` blocks, which is what the engine reads; the chat shows the
//! words and the pictures apart.

use std::io::Cursor;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use aurora_chat_model::Picture;
use aurora_lib::native::{encode_for_vision, find_marker, strip_aurora_image_blocks};
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;

/// A message's words and its pictures.
pub fn split(content: &str) -> (String, Vec<Picture>) {
    let mut pictures = Vec::new();
    let mut from = 0;
    while let Some(marker) = find_marker(content, from) {
        from = marker.end;
        let data = marker.payload().and_then(|body| STANDARD.decode(body).ok()).unwrap_or_default();
        pictures.push(picture(marker.media_type().to_string(), data));
    }
    let words = strip_aurora_image_blocks(content).trim().to_string();
    (words, pictures)
}

/// The words with each file's picture block after them, as the window writes
/// them, and the same pictures for the chat. Shrinks with the engine's own
/// rules. Slow for a large picture: call off the async threads.
pub fn attach(words: &str, files: Vec<Vec<u8>>) -> Result<(String, Vec<Picture>)> {
    let mut content = words.to_string();
    let mut pictures = Vec::new();
    for (n, file) in files.into_iter().enumerate() {
        let (jpeg, width, _) = encode_for_vision(file);
        // What could not be read comes back as it was, with no size.
        anyhow::ensure!(
            width != 0 && jpeg.starts_with(&[0xFF, 0xD8]),
            "picture {} could not be read, so nothing was sent",
            n + 1
        );
        let body = STANDARD.encode(&jpeg);
        content.push_str(if n == 0 && !words.is_empty() { "\n\n" } else if n > 0 { "\n" } else { "" });
        content.push_str(&format!(
            "<aurora_image media_type=\"image/jpeg\">{body}</aurora_image>"
        ));
        pictures.push(picture("image/jpeg".to_string(), jpeg));
    }
    Ok((content, pictures))
}

/// The size is read from the file's header; nothing is decoded.
fn picture(media_type: String, data: Vec<u8>) -> Picture {
    let (width, height) = size(&data).unwrap_or_default();
    Picture { media_type, width, height, data: Arc::from(data) }
}

fn size(data: &[u8]) -> Result<(u32, u32)> {
    image::ImageReader::new(Cursor::new(data))
        .with_guessed_format()?
        .into_dimensions()
        .context("no size")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(width, height)
            .write_to(&mut out, image::ImageFormat::Png)
            .unwrap();
        out.into_inner()
    }

    #[test]
    fn what_is_sent_comes_back_as_words_and_pictures() {
        let (content, sent) = attach("look", vec![png(40, 20), png(3000, 100)]).unwrap();
        assert!(content.starts_with("look\n\n<aurora_image "), "{}", &content[..40]);
        assert_eq!((sent[0].width, sent[0].height), (40, 20));
        assert_eq!(sent[1].width, 1568, "shrunk by the engine's rule");
        let (words, read) = split(&content);
        assert_eq!(words, "look");
        assert_eq!(read, sent);

        let (content, _) = attach("", vec![png(2, 2)]).unwrap();
        assert!(content.starts_with("<aurora_image "));
        assert_eq!(split(&content).0, "");
    }

    #[test]
    fn a_file_that_is_no_picture_stops_the_send() {
        let error = attach("x", vec![b"not a picture".to_vec()]).unwrap_err().to_string();
        assert!(error.contains("picture 1"), "{error}");
    }

    #[test]
    fn a_block_without_bytes_still_counts_as_a_picture() {
        let (words, pictures) = split("hi\n\n<aurora_image media_type=\"image/png\" src=\"001.png\"></aurora_image>");
        assert_eq!(words, "hi");
        assert_eq!((pictures.len(), pictures[0].width, pictures[0].data.len()), (1, 0, 0));
    }
}
