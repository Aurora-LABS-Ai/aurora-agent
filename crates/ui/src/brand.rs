//! Company logos: which one a provider wears and how it is drawn
//! (`provider-brands.ts`, `provider-marks.ts`, `ProviderAvatar.tsx`).
//!
//! The artwork is in `assets/brands/`, written by `generate.mjs` there from
//! `@lobehub/icons` (MIT) and the three companies' own marks.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use aurora_theme::{self as theme, Role, TextRole as _};
use gpui_kit::*;

/// How a mark is painted.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Art {
    /// The company's own colours.
    Colour(&'static [u8]),
    /// One colour: the text's, so it reads on dark and light.
    Ink(&'static [u8]),
    /// A square picture that fills its tile.
    Picture(ImageFormat, &'static [u8]),
}

macro_rules! brands {
    ($($key:literal => $art:ident($file:literal $(, $format:ident)?),)*) => {
        const BRANDS: &[(&str, Art)] = &[
            $(($key, Art::$art($(ImageFormat::$format,)? include_bytes!(concat!("../assets/brands/", $file)))),)*
        ];
    };
}

brands! {
    "anthropic" => Colour("anthropic.svg"),
    "openai" => Ink("openai.svg"),
    "antigravity" => Colour("antigravity.svg"),
    "codex" => Colour("codex.svg"),
    "cursor" => Ink("cursor.svg"),
    "opencode" => Ink("opencode.svg"),
    "commandcode" => Ink("commandcode.svg"),
    "deepseek" => Colour("deepseek.svg"),
    "kenari" => Picture("kenari.png", Png),
    "modal" => Picture("modal.svg", Svg),
    "zai" => Ink("zai.svg"),
    "zhipu" => Colour("zhipu.svg"),
    "minimax" => Colour("minimax.svg"),
    "fireworks" => Colour("fireworks.svg"),
    "lmstudio" => Ink("lmstudio.svg"),
    "ollama" => Ink("ollama.svg"),
    "openrouter" => Colour("openrouter.svg"),
    "groq" => Ink("groq.svg"),
    "together" => Colour("together.svg"),
    "mistral" => Colour("mistral.svg"),
    "cohere" => Colour("cohere.svg"),
    "perplexity" => Colour("perplexity.svg"),
    "xai" => Ink("xai.svg"),
    "google" => Colour("google.svg"),
    "qwen" => Colour("qwen.svg"),
    "moonshot" => Ink("moonshot.svg"),
    "siliconcloud" => Colour("siliconcloud.svg"),
    "novita" => Colour("novita.svg"),
    "deepinfra" => Colour("deepinfra.svg"),
    "hyperbolic" => Colour("hyperbolic.svg"),
    "cerebras" => Colour("cerebras.svg"),
    "sambanova" => Colour("sambanova.svg"),
    "nvidia" => Colour("nvidia.svg"),
    "azure" => Ink("azure.svg"),
    "bedrock" => Colour("bedrock.svg"),
    "vertex" => Ink("vertex.svg"),
    "huggingface" => Colour("huggingface.svg"),
    "replicate" => Ink("replicate.svg"),
    "meta" => Colour("meta.svg"),
    "doubao" => Colour("doubao.svg"),
    "stepfun" => Ink("stepfun.svg"),
    "nebius" => Ink("nebius.svg"),
    "vllm" => Ink("vllm.svg"),
    "xinference" => Ink("xinference.svg"),
    "verda" => Picture("verda.svg", Svg),
}

/// The provider ids Aurora ships with.
const BY_ID: &[(&str, &str)] = &[
    ("anthropic", "anthropic"),
    ("claude-code", "anthropic"),
    ("antigravity", "antigravity"),
    ("openai", "openai"),
    ("openai-responses", "openai"),
    ("codex", "codex"),
    ("cursor", "cursor"),
    ("opencode-go", "opencode"),
    ("commandcode", "commandcode"),
    ("deepseek", "deepseek"),
    ("kenari", "kenari"),
    ("ark", "doubao"),
    ("modal", "modal"),
    ("verda", "verda"),
    ("glm", "zai"),
    ("minimax", "minimax"),
    ("fireworks", "fireworks"),
    ("lmstudio", "lmstudio"),
    ("ollama", "ollama"),
    ("img-openai", "openai"),
    ("img-codex", "codex"),
    ("img-minimax", "minimax"),
    ("img-qwen", "qwen"),
];

/// Words in a name or address, most specific first.
const WORDS: &[(&str, &[&str])] = &[
    ("kenari", &["kenari"]),
    ("commandcode", &["commandcode", "command code"]),
    ("modal", &["modal direct", "modal"]),
    ("verda", &["verda", "datacrunch"]),
    ("openrouter", &["openrouter"]),
    ("azure", &["azure"]),
    ("bedrock", &["bedrock", "amazonaws"]),
    ("vertex", &["vertex", "vertexai", "aiplatform"]),
    ("codex", &["codex"]),
    ("antigravity", &["antigravity"]),
    ("cursor", &["cursor"]),
    ("opencode", &["opencode", "open code"]),
    ("anthropic", &["anthropic", "claude"]),
    ("openai", &["openai", "chatgpt"]),
    ("deepseek", &["deepseek"]),
    ("zai", &["z ai", "zai", "bigmodel", "glm"]),
    ("zhipu", &["zhipu", "chatglm"]),
    ("minimax", &["minimax", "minimaxi"]),
    ("fireworks", &["fireworks"]),
    ("lmstudio", &["lmstudio", "lm studio"]),
    ("ollama", &["ollama"]),
    ("groq", &["groq"]),
    ("together", &["together", "togetherai"]),
    ("mistral", &["mistral", "codestral"]),
    ("cohere", &["cohere"]),
    ("perplexity", &["perplexity", "pplx"]),
    ("xai", &["xai", "x ai", "grok"]),
    ("google", &["googleapis", "google", "gemini", "generativelanguage"]),
    ("qwen", &["qwen", "dashscope", "aliyuncs"]),
    ("moonshot", &["moonshot", "kimi"]),
    ("siliconcloud", &["siliconflow", "siliconcloud"]),
    ("novita", &["novita"]),
    ("deepinfra", &["deepinfra"]),
    ("hyperbolic", &["hyperbolic"]),
    ("cerebras", &["cerebras"]),
    ("sambanova", &["sambanova"]),
    ("nvidia", &["nvidia", "nim ", "build nvidia"]),
    ("huggingface", &["huggingface", "hugging face"]),
    ("replicate", &["replicate"]),
    ("meta", &["llama", "meta ai"]),
    ("doubao", &["doubao", "volcengine", "volces"]),
    ("stepfun", &["stepfun"]),
    ("nebius", &["nebius"]),
    ("vllm", &["vllm"]),
    ("xinference", &["xinference", "xorbits"]),
];

/// Shortest word that may match inside a run of letters.
const MIN_LOOSE_WORD: usize = 4;

/// What is known about a provider. Leave a part empty when there is none.
#[derive(Clone, Copy, Debug, Default)]
pub struct Who<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub nickname: &'a str,
    pub base_url: &'a str,
}

/// A brand with a logo, by its key (`anthropic`, `openai`, ...).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Brand(&'static str);

impl Brand {
    pub fn key(self) -> &'static str {
        self.0
    }
}

fn brand(key: &str) -> Option<Brand> {
    BRANDS.iter().find(|(k, _)| *k == key).map(|(k, _)| Brand(k))
}

fn host_of(base_url: &str) -> &str {
    let url = base_url.trim();
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or(host);
    host.split(':').next().unwrap_or(host)
}

/// `(words between spaces, letters run together)`.
fn prepare(raw: &str) -> (String, String) {
    let words: Vec<String> = raw
        .to_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect();
    (format!(" {} ", words.join(" ")), words.concat())
}

fn holds(word: &str, (spaced, squashed): &(String, String)) -> bool {
    let word = prepare(word).0;
    let word = word.trim();
    if word.is_empty() {
        return false;
    }
    let tight = word.replace(' ', "");
    spaced.contains(&format!(" {word} ")) || (tight.len() >= MIN_LOOSE_WORD && squashed.contains(&tight))
}

/// The provider's brand, or `None`: a wrong logo is worse than a letter.
pub fn detect(who: Who) -> Option<Brand> {
    if let Some((_, key)) = BY_ID.iter().find(|(id, _)| *id == who.id) {
        return brand(key);
    }
    let named = format!("{} {}", who.nickname, who.name);
    // The host first: it says who the key goes to.
    [host_of(who.base_url), who.base_url].into_iter().find_map(|address| {
        let hay = prepare(&format!("{named} {address}"));
        let found = WORDS.iter().find(|(_, words)| words.iter().any(|w| holds(w, &hay)))?;
        brand(found.0)
    })
}

/// The letter drawn when no brand is known.
pub fn initial(who: Who) -> String {
    let shown = if who.nickname.is_empty() { who.name } else { who.nickname };
    shown.trim().chars().next().map_or_else(|| "?".to_string(), |c| c.to_uppercase().collect())
}

thread_local! {
    static IMAGES: RefCell<HashMap<(&'static str, String), Arc<Image>>> = RefCell::default();
}

fn hex(color: Hsla) -> String {
    let c: Rgba = color.into();
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}{:02x}", byte(c.r), byte(c.g), byte(c.b), byte(c.a))
}

fn picture(brand: Brand, ink: Hsla) -> Arc<Image> {
    let art = BRANDS.iter().find(|(k, _)| *k == brand.0).map_or(BRANDS[0].1, |(_, art)| *art);
    let (format, bytes) = match art {
        Art::Colour(svg) | Art::Ink(svg) => (ImageFormat::Svg, svg),
        Art::Picture(format, bytes) => (format, bytes),
    };
    // Some coloured marks also paint a part in the text's colour.
    let inked = format == ImageFormat::Svg && String::from_utf8_lossy(bytes).contains("currentColor");
    let tint = if inked { hex(ink) } else { String::new() };
    IMAGES.with_borrow_mut(|images| {
        images
            .entry((brand.0, tint.clone()))
            .or_insert_with(|| {
                let bytes = if inked {
                    String::from_utf8_lossy(bytes).replace("currentColor", &tint).into_bytes()
                } else {
                    bytes.to_vec()
                };
                Arc::new(Image::from_bytes(format, bytes))
            })
            .clone()
    })
}

/// The logo alone, `size` square. One-colour marks take `ink`.
pub fn mark(brand: Brand, size: Pixels, ink: Hsla) -> Img {
    img(picture(brand, ink)).size(size).flex_none()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AvatarSize {
    /// A provider's tile and page.
    #[default]
    Regular,
    Small,
    /// Before a provider's name in a line of text: no tile.
    Inline,
}

/// The logo in its tile, or the provider's first letter.
pub fn avatar(who: Who, size: AvatarSize, cx: &App) -> Div {
    let t = theme::get(cx);
    let (side, glyph, radius, letter) = match size {
        AvatarSize::Regular => (t.control.lg.height, theme::icon::XL, t.radius.md, Role::Strong),
        AvatarSize::Small => (t.control.sm.height, theme::icon::MD, t.radius.sm, Role::Label),
        AvatarSize::Inline => (theme::icon::MD, theme::icon::SM, t.radius.xs, Role::Label),
    };
    let tile = div().flex().flex_none().items_center().justify_center().size(side).rounded(radius);
    let found = detect(who);
    let filled = found.is_some_and(|b| {
        BRANDS.iter().any(|(k, art)| *k == b.0 && matches!(art, Art::Picture(..)))
    });
    // A picture brings its own background; anything else sits on the tile.
    let tile = if filled || (size == AvatarSize::Inline && found.is_some()) {
        tile
    } else {
        let tile = tile.bg(t.color.surface_elevated);
        if size == AvatarSize::Inline {
            tile
        } else {
            tile.border(theme::stroke::HAIRLINE).border_color(t.color.outline)
        }
    };
    match found {
        Some(found) if filled => tile.child(mark(found, side, t.color.text).rounded(radius)),
        Some(found) => {
            let glyph = if size == AvatarSize::Inline { side } else { glyph };
            tile.child(mark(found, glyph, t.color.text))
        }
        None => tile
            .text_role(letter, cx)
            .text_color(t.color.text)
            .child(initial(who)),
    }
}

#[cfg(test)]
mod tests {
    use super::{brand, detect, initial, Art, Brand, Who, BRANDS, BY_ID, WORDS};

    fn found(id: &str, name: &str, base_url: &str) -> Option<&'static str> {
        detect(Who { id, name, nickname: "", base_url }).map(Brand::key)
    }

    #[test]
    fn shipped_providers_are_known_by_id() {
        for (id, key) in BY_ID {
            assert_eq!(found(id, "", ""), Some(*key), "{id}");
        }
        assert_eq!(found("img-a6api", "a6api", "https://api.a6api.com/v1"), None);
    }

    #[test]
    fn custom_providers_by_address_or_name() {
        assert_eq!(found("x", "work key", "https://openrouter.ai/api/v1"), Some("openrouter"));
        assert_eq!(found("x", "spare", "https://api.groq.com/openai/v1"), Some("groq"));
        assert_eq!(found("x", "", "https://api.mistral.ai/v1"), Some("mistral"));
        assert_eq!(found("x", "Perplexity", "http://10.0.0.4:8080/v1"), Some("perplexity"));
        for name in ["LM Studio", "lmstudio", "lm-studio"] {
            assert_eq!(found("x", name, ""), Some("lmstudio"));
        }
        assert_eq!(found("x", "Azure OpenAI", "https://x.openai.azure.com"), Some("azure"));
        assert_eq!(found("x", "", "https://api.openai.com/v1"), Some("openai"));
        assert_eq!(found("x", "gateway", "https://kenari.id/v1"), Some("kenari"));
    }

    #[test]
    fn says_it_does_not_know_rather_than_guessing() {
        assert_eq!(found("x", "My proxy", "https://llm.internal.corp/v1"), None);
        assert_eq!(found("x", "", "http://localhost:8000/v1"), None);
        assert_eq!(found("", "", ""), None);
        assert_eq!(found("x", "", "https://api.someai.example/v1"), None);
        assert_eq!(found("x", "AI Gateway", ""), None);
        let who = |name, nickname| Who { name, nickname, ..Who::default() };
        assert_eq!(initial(who("Anthropic", "Claude")), "C");
        assert_eq!(initial(who("deepseek", "")), "D");
        assert_eq!(initial(who("   ", "")), "?");
    }

    #[test]
    fn every_word_and_id_has_artwork_and_ink_marks_can_be_tinted() {
        for (key, _) in WORDS {
            assert!(brand(key).is_some(), "{key}");
        }
        for (key, art) in BRANDS {
            match art {
                Art::Colour(svg) => assert!(svg.starts_with(b"<svg"), "{key}"),
                Art::Ink(svg) => assert!(String::from_utf8_lossy(svg).contains("currentColor"), "{key}"),
                Art::Picture(_, bytes) => assert!(!bytes.is_empty(), "{key}"),
            }
        }
    }
}
