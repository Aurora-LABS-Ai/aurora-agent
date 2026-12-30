//! Readable names for model ids (`kernel/lib/llm/provider-display.ts`) and
//! token and price figures as the picker prints them.

const FIREWORKS_PREFIX: &str = "accounts/fireworks/models/";

fn token_override(lower: &str) -> Option<&'static str> {
    Some(match lower {
        "api" => "API",
        "asr" => "ASR",
        "coder" => "Coder",
        "deepseek" => "DeepSeek",
        "flash" => "Flash",
        "glm" => "GLM",
        "gpt" => "GPT",
        "haiku" => "Haiku",
        "instruct" => "Instruct",
        "kimi" => "Kimi",
        "llama" => "Llama",
        "mini" => "Mini",
        "minimax" => "MiniMax",
        "o1" => "O1",
        "ollama" => "Ollama",
        "openai" => "OpenAI",
        "opus" => "Opus",
        "qwen" => "Qwen",
        "reasoner" => "Reasoner",
        "sonnet" => "Sonnet",
        "studio" => "Studio",
        "thinking" => "Thinking",
        "turbo" => "Turbo",
        "vision" => "Vision",
        "z" => "Z",
        _ => return None,
    })
}

fn capitalise(token: &str) -> String {
    let mut chars = token.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

fn format_token(token: &str) -> String {
    let lower = token.to_ascii_lowercase();
    if let Some(fixed) = token_override(&lower) {
        return fixed.to_string();
    }
    if digits(token) {
        return token.to_string();
    }
    if let Some((a, b)) = lower.split_once('p') {
        if digits(a) && digits(b) {
            return format!("{a}.{b}");
        }
    }
    if let Some(head) = lower.strip_suffix(['b', 'k']) {
        if digits(head) {
            return token.to_ascii_uppercase();
        }
    }
    capitalise(token)
}

pub fn model_display_name(model_id: &str) -> String {
    let id = model_id.strip_prefix(FIREWORKS_PREFIX).unwrap_or(model_id);
    let base = id.rsplit('/').find(|s| !s.is_empty()).unwrap_or(id);
    base.split([':', '_', '-'])
        .filter(|s| !s.is_empty())
        .map(format_token)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The provider names the picker shortens.
pub fn provider_nickname(name: &str, nickname: Option<&str>) -> String {
    if let Some(nickname) = nickname.map(str::trim).filter(|n| !n.is_empty()) {
        return nickname.to_string();
    }
    match name {
        "Anthropic" => "Claude",
        "Fireworks AI" => "Fireworks",
        "GLM-4.7 (Z.AI)" => "GLM",
        "MiniMax M2.1" => "MiniMax",
        other => other,
    }
    .to_string()
}

fn one_decimal(value: f64) -> String {
    let text = format!("{value:.1}");
    text.strip_suffix(".0").map(str::to_string).unwrap_or(text)
}

/// `200K`, `1M`, `1.5M`: the picker's size words. Powers of two read in 1024s.
pub fn token_size(tokens: i64) -> String {
    if tokens <= 0 {
        return String::new();
    }
    if tokens >= 1_000_000 {
        if tokens < 1_100_000 {
            return "1M".into();
        }
        return format!("{}M", (tokens as f64 / 100_000.0).round() / 10.0);
    }
    let base = if tokens & (tokens - 1) == 0 { 1024.0 } else { 1000.0 };
    let thousands = (tokens as f64 / base).round() as i64;
    if thousands > 0 {
        format!("{thousands}K")
    } else {
        tokens.to_string()
    }
}

/// `1K`, `1.5M`, `2B`: counts in the usage figures.
pub fn format_tokens(n: f64) -> String {
    if n >= 1e9 {
        format!("{}B", one_decimal(n / 1e9))
    } else if n >= 1e6 {
        format!("{}M", one_decimal(n / 1e6))
    } else if n >= 1e3 {
        format!("{}K", one_decimal(n / 1e3))
    } else {
        format!("{n}")
    }
}

fn amount(value: f64) -> String {
    let text = format!("{value:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    text.to_string()
}

/// `$3 / $15 per 1M`, empty when either side has no price.
pub fn price_line(input: Option<f64>, output: Option<f64>, currency: Option<&str>) -> String {
    let (Some(input), Some(output)) = (input.filter(|v| *v > 0.0), output.filter(|v| *v > 0.0)) else {
        return String::new();
    };
    match currency.unwrap_or("USD").to_uppercase().as_str() {
        "USD" => format!("${} / ${} per 1M", amount(input), amount(output)),
        other => format!("{} / {} {other} per 1M", amount(input), amount(output)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_ids_read_as_names() {
        assert_eq!(model_display_name("claude-sonnet-5"), "Claude Sonnet 5");
        assert_eq!(model_display_name("accounts/fireworks/models/kimi-k2p6-turbo"), "Kimi K2p6 Turbo");
        assert_eq!(model_display_name("glm-5p2"), "GLM 5.2");
        assert_eq!(model_display_name("zai-org/GLM-5.2"), "GLM 5.2");
        assert_eq!(model_display_name("llama_3:70b"), "Llama 3 70B");
    }

    #[test]
    fn sizes_and_prices() {
        assert_eq!(token_size(262_144), "256K");
        assert_eq!(token_size(200_000), "200K");
        assert_eq!(token_size(1_048_576), "1M");
        assert_eq!(token_size(1_500_000), "1.5M");
        assert_eq!(token_size(0), "");
        assert_eq!(price_line(Some(0.15), Some(0.6), None), "$0.15 / $0.6 per 1M");
        assert_eq!(price_line(Some(3.0), None, None), "");
        assert_eq!(price_line(Some(0.0), Some(1.0), None), "");
        assert_eq!(format_tokens(1_500_000.0), "1.5M");
    }
}
