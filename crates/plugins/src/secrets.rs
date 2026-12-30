//! Keys and tokens never reach the screen. Variables and headers are always
//! masked; arguments and addresses are masked where they look like a secret.
//! A form that is saved with a mask still in it keeps the saved value.

use std::collections::BTreeMap;

use crate::model::ServerConfig;

pub(crate) const MASK: &str = "••••••";

const SECRET_WORDS: [&str; 10] = [
    "token",
    "key",
    "secret",
    "password",
    "passwd",
    "auth",
    "credential",
    "cookie",
    "bearer",
    "pwd",
];
/// How a token itself often begins.
const SECRET_STARTS: [&str; 8] = [
    "sk-", "sk_", "ghp_", "gho_", "github_", "xox", "hf_", "eyJ",
];

fn secret_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    SECRET_WORDS.iter().any(|w| name.contains(w))
}

fn secret_value(text: &str) -> bool {
    SECRET_STARTS.iter().any(|s| text.starts_with(s)) && text.len() > 8
}

/// An address with its password and secret query values masked.
pub(crate) fn mask_url(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_string();
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(end);
    let authority = match authority.rsplit_once('@') {
        Some((user, host)) => match user.split_once(':') {
            Some((name, _)) => format!("{name}:{MASK}@{host}"),
            None => format!("{MASK}@{host}"),
        },
        None => authority.to_string(),
    };
    let tail = match tail.split_once('?') {
        Some((path, query)) => {
            let query: Vec<String> = query
                .split('&')
                .map(|pair| match pair.split_once('=') {
                    Some((name, value)) if secret_name(name) || secret_value(value) => {
                        format!("{name}={MASK}")
                    }
                    _ => pair.to_string(),
                })
                .collect();
            format!("{path}?{}", query.join("&"))
        }
        None => tail.to_string(),
    };
    format!("{scheme}://{authority}{tail}")
}

fn mask_arg(previous: Option<&str>, arg: &str) -> String {
    // `--api-key=abc`, `TOKEN=abc`
    if let Some((name, value)) = arg.split_once('=') {
        if !name.contains("://") && !value.is_empty() && (secret_name(name) || secret_value(value)) {
            return format!("{name}={MASK}");
        }
    }
    // `--access-token abc`
    if previous.is_some_and(|p| p.starts_with('-') && !p.contains('=') && secret_name(p))
        && !arg.starts_with('-')
    {
        return MASK.to_string();
    }
    if arg.contains("://") {
        return mask_url(arg);
    }
    if secret_value(arg) {
        return MASK.to_string();
    }
    arg.to_string()
}

pub(crate) fn mask_args(args: &[String]) -> Vec<String> {
    args.iter()
        .enumerate()
        .map(|(at, arg)| mask_arg(at.checked_sub(1).map(|p| args[p].as_str()), arg))
        .collect()
}

/// The command line or address as it may be shown.
pub(crate) fn endpoint(config: &ServerConfig) -> String {
    if config.transport == crate::model::Transport::Stdio {
        let mut words = vec![config.command.clone().unwrap_or_default()];
        words.extend(mask_args(&config.args));
        words.join(" ").trim().to_string()
    } else {
        mask_url(config.url.as_deref().unwrap_or_default().trim())
    }
}

const RETYPE: &str = "Part of this still shows ••••••. Type that value again in full.";

/// Typed arguments, with each masked one swapped back for the saved one.
pub(crate) fn restore_args(typed: &[String], saved: &[String]) -> Result<Vec<String>, String> {
    let shown = mask_args(saved);
    typed
        .iter()
        .map(|arg| {
            if !arg.contains(MASK) {
                return Ok(arg.clone());
            }
            let at = shown.iter().position(|s| s == arg).ok_or(RETYPE)?;
            Ok(saved[at].clone())
        })
        .collect()
}

pub(crate) fn restore_url(typed: &str, saved: &str) -> Result<String, String> {
    if !typed.contains(MASK) {
        Ok(typed.to_string())
    } else if typed == mask_url(saved) {
        Ok(saved.to_string())
    } else {
        Err(RETYPE.to_string())
    }
}

/// `KEY=••••••` lines for the edit box.
pub(crate) fn masked_lines(pairs: &BTreeMap<String, String>) -> String {
    pairs
        .iter()
        .map(|(k, v)| format!("{k}={}", if v.is_empty() { "" } else { MASK }))
        .collect::<Vec<_>>()
        .join("\n")
}

pub(crate) fn restore_pairs(
    typed: BTreeMap<String, String>,
    saved: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, String> {
    typed
        .into_iter()
        .map(|(key, value)| {
            if value != MASK {
                return Ok((key, value));
            }
            match saved.get(&key) {
                Some(old) => Ok((key, old.clone())),
                None => Err(format!("{key} is new, so type its value in full.")),
            }
        })
        .collect()
}

/// Text from a server or the engine, with this server's secrets taken out.
pub(crate) fn scrub(text: &str, config: &ServerConfig) -> String {
    let mut secrets: Vec<&str> = config
        .env
        .values()
        .chain(config.headers.values())
        .map(String::as_str)
        .collect();
    // `Bearer abc`: the token alone may be echoed back.
    let words: Vec<&str> = secrets.iter().flat_map(|s| s.split_whitespace()).collect();
    secrets.extend(words);
    for (arg, shown) in config.args.iter().zip(mask_args(&config.args)) {
        if *arg != shown {
            secrets.push(arg);
            secrets.extend(arg.split_once('=').map(|(_, v)| v));
        }
    }
    let mut out = text.to_string();
    if let Some(url) = &config.url {
        out = out.replace(url.as_str(), &mask_url(url));
    }
    // Longest first, so a whole value goes before a word inside it.
    secrets.sort_by_key(|s| std::cmp::Reverse(s.len()));
    for secret in secrets {
        // Short values ("1", "true") are settings, not keys.
        if secret.len() >= 8 {
            out = out.replace(secret, MASK);
        }
    }
    out
}
