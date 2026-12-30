//! Imported icon packs (`customIconPacks`, today's `aurora-icon-pack.ts`): read
//! by today's rules, matched in today's order, and drawn.
//!
//! The pictures come from a file somebody made. They are only drawn: an SVG
//! that names anything outside itself is refused, so nothing is read from disk
//! or fetched because a picture says so.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::private::serde_json::{self, Value};
use gpui_kit::*;

/// A picture's text is at most this much; a real icon is a few kilobytes.
const MOST_BYTES: usize = 1 << 20;

#[derive(Default)]
pub(super) struct CustomPack {
    pub id: String,
    pub name: String,
    /// The one copy of the pictures, as saved (`data:` addresses or `<svg`).
    icons: HashMap<String, String>,
    default_file: Option<String>,
    default_folder: Option<String>,
    default_folder_expanded: Option<String>,
    file_names: HashMap<String, String>,
    file_extensions: HashMap<String, String>,
    folder_names: HashMap<String, String>,
    folder_names_expanded: HashMap<String, String>,
    language_ids: HashMap<String, String>,
}

/// The packs that read well, and a line for each that does not. The saved text
/// is let go as it is read.
pub(super) fn parse(json: String) -> (Vec<CustomPack>, Vec<String>) {
    let read = serde_json::from_str::<Value>(&json);
    drop(json);
    let bundles = match read {
        Ok(Value::Array(bundles)) => bundles,
        Ok(_) => return (Vec::new(), vec!["the imported icon packs are not a list".into()]),
        Err(error) => return (Vec::new(), vec![format!("the imported icon packs were not read: {error}")]),
    };
    let (mut packs, mut problems) = (Vec::new(), Vec::new());
    for bundle in bundles {
        let id = bundle["manifest"]["id"].as_str().unwrap_or("without an id").to_string();
        match pack(bundle) {
            Ok(pack) => packs.push(pack),
            Err(error) => problems.push(format!("the imported icon pack {id} was not read: {error}")),
        }
    }
    (packs, problems)
}

fn text(value: &Value, what: &str) -> Result<String, String> {
    value
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
        .ok_or_else(|| format!("{what} must be a non-empty string"))
}

fn table(value: Value, what: &str) -> Result<HashMap<String, String>, String> {
    match value {
        Value::Null => Ok(HashMap::new()),
        Value::Object(entries) => entries
            .into_iter()
            .map(|(key, value)| {
                let value = text(&value, &format!("mappings.{what}.{key}"))?;
                Ok((key, value))
            })
            .collect(),
        _ => Err(format!("mappings.{what} must be an object")),
    }
}

/// `validateBundleShape`.
fn pack(mut bundle: Value) -> Result<CustomPack, String> {
    if bundle["format"] != "aurora-pack" || bundle["packageType"] != "icon-pack" || bundle["schemaVersion"] != 1 {
        return Err("not an Aurora icon pack of a kind that is known".into());
    }
    let id = text(&bundle["manifest"]["id"], "manifest.id")?;
    let name = text(&bundle["manifest"]["name"], "manifest.name")?;
    text(&bundle["manifest"]["version"], "manifest.version")?;
    let Value::Object(icons) = bundle["icons"].take() else {
        return Err("icons must be a string map".into());
    };
    let icons = icons
        .into_iter()
        .map(|(key, value)| match value {
            Value::String(source) if !source.trim().is_empty() => Ok((key, source)),
            _ => Err(format!("icon \"{key}\" must be a non-empty string")),
        })
        .collect::<Result<HashMap<_, _>, _>>()?;
    let Value::Object(mut mappings) = bundle["mappings"].take() else {
        return Err("mappings must be an object".into());
    };
    let mut take = |key: &str| mappings.remove(key).unwrap_or(Value::Null);
    let plain = |value: Value| value.as_str().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let pack = CustomPack {
        default_file: plain(take("defaultFile")),
        default_folder: plain(take("defaultFolder")),
        default_folder_expanded: plain(take("defaultFolderExpanded")),
        file_names: table(take("fileNames"), "fileNames")?,
        file_extensions: table(take("fileExtensions"), "fileExtensions")?,
        folder_names: table(take("folderNames"), "folderNames")?,
        folder_names_expanded: table(take("folderNamesExpanded"), "folderNamesExpanded")?,
        language_ids: table(take("languageIds"), "languageIds")?,
        id,
        name,
        icons,
    };
    let named = [&pack.default_file, &pack.default_folder, &pack.default_folder_expanded]
        .into_iter()
        .flatten()
        .chain(
            [
                &pack.file_names,
                &pack.file_extensions,
                &pack.folder_names,
                &pack.folder_names_expanded,
                &pack.language_ids,
            ]
            .into_iter()
            .flat_map(HashMap::values),
        );
    for icon in named {
        if !pack.icons.contains_key(icon) {
            return Err(format!("it names a picture it does not have, \"{icon}\""));
        }
    }
    Ok(pack)
}

fn language(extension: &str) -> &'static str {
    match extension {
        "ts" => "typescript",
        "tsx" => "typescriptreact",
        "js" => "javascript",
        "jsx" => "javascriptreact",
        "py" => "python",
        "rs" => "rust",
        "go" => "go",
        "rb" => "ruby",
        "java" => "java",
        "c" | "h" => "c",
        "cpp" | "hpp" => "cpp",
        "cs" => "csharp",
        "php" => "php",
        "swift" => "swift",
        "kt" => "kotlin",
        "scala" => "scala",
        "lua" => "lua",
        "pl" => "perl",
        "sh" | "bash" | "zsh" => "shell",
        "ps1" => "powershell",
        "sql" => "database",
        "graphql" | "gql" => "graphql",
        "md" => "markdown",
        "json" => "json",
        "html" => "html",
        "css" => "css",
        "scss" => "scss",
        _ => "",
    }
}

impl CustomPack {
    /// `getIconNameFromMappings`; `None` when the pack has nothing for it.
    pub fn choose(&self, name: &str, lower: &str, folder: Option<bool>) -> Option<&str> {
        if let Some(open) = folder {
            let by_name = if open { &self.folder_names_expanded } else { &self.folder_names };
            let usual = || {
                if open {
                    self.default_folder_expanded.as_ref().or(self.default_folder.as_ref())
                } else {
                    self.default_folder.as_ref()
                }
            };
            return by_name.get(lower).or_else(usual).map(String::as_str);
        }
        if let Some(found) = self.file_names.get(name).or_else(|| self.file_names.get(lower)) {
            return Some(found);
        }
        let parts: Vec<&str> = name.split('.').collect();
        if parts.len() > 2 {
            let compound = parts[parts.len() - 2..].join(".").to_lowercase();
            if let Some(found) = self.file_extensions.get(&compound) {
                return Some(found);
            }
        }
        let extension = parts.last().copied().unwrap_or_default().to_lowercase();
        if !extension.is_empty() {
            if let Some(found) = self
                .file_extensions
                .get(&extension)
                .or_else(|| self.language_ids.get(language(&extension)))
            {
                return Some(found);
            }
        }
        self.default_file.as_deref()
    }

    #[cfg(test)]
    pub fn names(&self) -> impl Iterator<Item = &String> {
        self.icons.keys()
    }

    /// One of the pack's pictures, `side` screen pixels wide.
    pub fn draw(&self, icon: &str, side: u32, cx: &App) -> Result<Arc<RenderImage>, String> {
        let source = self.icons.get(icon).ok_or("the pack does not have it")?.trim();
        let (kind, bytes) = decode(source)?;
        if kind == "image/svg+xml" {
            let words = std::str::from_utf8(&bytes).map_err(|_| "its SVG is not plain text")?;
            only_itself(words)?;
            let renderer = cx.svg_renderer();
            let svg = renderer.parse_svg(&bytes).map_err(|e| e.to_string())?;
            let side = DevicePixels(side as i32);
            return renderer
                .render_parsed(&svg, SvgSize::Size(size(side, side)))
                .map_err(|e| e.to_string());
        }
        let format = match kind.as_str() {
            "image/png" => image::ImageFormat::Png,
            "image/jpeg" => image::ImageFormat::Jpeg,
            "image/gif" => image::ImageFormat::Gif,
            "image/webp" => image::ImageFormat::WebP,
            "image/bmp" => image::ImageFormat::Bmp,
            _ => return Err(format!("pictures of the kind {kind} are not drawn")),
        };
        let mut reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), format);
        // A few bytes can claim a picture of any size.
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(4096);
        limits.max_image_height = Some(4096);
        reader.limits(limits);
        let mut pixels = reader
            .decode()
            .map_err(|e| e.to_string())?
            .resize(side, side, image::imageops::FilterType::Lanczos3)
            .into_rgba8();
        for pixel in pixels.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        Ok(Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])))
    }
}

/// The kind and bytes of a saved picture: a `data:` address, or SVG markup.
fn decode(source: &str) -> Result<(String, Vec<u8>), String> {
    if source.len() > MOST_BYTES {
        return Err("it is too large for an icon".into());
    }
    let Some(rest) = source.strip_prefix("data:") else {
        return Ok(("image/svg+xml".into(), source.as_bytes().to_vec()));
    };
    let (head, body) = rest.split_once(',').ok_or("its data address has no data")?;
    let mut said = head.split(';');
    let kind = said.next().unwrap_or_default().trim().to_ascii_lowercase();
    let bytes = if said.any(|word| word.trim().eq_ignore_ascii_case("base64")) {
        from_base64(body)?
    } else {
        from_percent(body)
    };
    Ok((kind, bytes))
}

fn from_base64(text: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut held, mut bits) = (0u32, 0);
    for byte in text.bytes() {
        let six = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            _ if byte.is_ascii_whitespace() => continue,
            _ => return Err("its base64 is broken".into()),
        };
        held = (held << 6) | u32::from(six);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((held >> bits) as u8);
        }
    }
    Ok(out)
}

fn from_percent(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let pair = bytes
            .get(at + 1..at + 3)
            .filter(|_| bytes[at] == b'%')
            .and_then(|pair| std::str::from_utf8(pair).ok())
            .and_then(|pair| u8::from_str_radix(pair, 16).ok());
        match pair {
            Some(byte) => {
                out.push(byte);
                at += 3;
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    out
}

/// Refuse an SVG that points outside itself: a link may name a part of the same
/// file or carry a raster picture, nothing else. The renderer would read a file
/// path from this PC otherwise.
fn only_itself(svg: &str) -> Result<(), String> {
    if svg.contains("<!ENTITY") || svg.contains('\0') {
        return Err("its SVG defines its own entities".into());
    }
    for (at, _) in svg.match_indices("href") {
        let Some(value) = svg[at + 4..].trim_start().strip_prefix('=') else {
            continue;
        };
        let value = value.trim_start().trim_start_matches(['"', '\'']);
        let inside = value.starts_with('#')
            || ["data:image/png", "data:image/jpeg", "data:image/jpg", "data:image/gif", "data:image/webp"]
                .iter()
                .any(|raster| value.starts_with(raster));
        if !inside {
            return Err("its SVG points outside itself".into());
        }
    }
    Ok(())
}
