//! Keeps secrets from reaching the model **by accident**: cookies, tokens and
//! passwords are blanked in what the tools hand back.
//!
//! What this does not stop: a script run through `browser_evaluate` can read a
//! value and change its shape (reverse it, split it, encode it) before
//! returning it, and a secret in an unexpected field with an ordinary look is
//! not recognised. The limit on that is the approval `browser_evaluate` asks
//! for, not this file.
use serde_json::Value;

const HIDDEN: &str = "[hidden]";

/// A field or parameter name that holds a secret.
fn secret_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase().replace(['-', '_'], "");
    ["password", "passwd", "secret", "token", "cookie", "authorization", "apikey", "privatekey", "session", "credential", "csrf", "otp", "signature"]
        .iter()
        .any(|word| name.contains(word))
        || matches!(name.as_str(), "key" | "code" | "auth" | "sig" | "pin" | "pwd")
}

/// A value that looks like a key or token whatever it is called: long, one
/// word, letters and digits both.
fn looks_secret(value: &str) -> bool {
    let jwt = value.starts_with("eyJ") && value.matches('.').count() == 2;
    let opaque = value.len() >= 32
        && value.chars().all(|c| c.is_ascii_alphanumeric() || "-_+/=".contains(c))
        && value.chars().any(|c| c.is_ascii_digit())
        && value.chars().any(|c| c.is_ascii_alphabetic());
    jwt || opaque || value.starts_with("sk-") || value.starts_with("Bearer ")
}

/// Blank secret query parameters, and the user and password of an address.
pub fn url(address: &str) -> String {
    let (address, fragment) = address.split_once('#').map_or((address, None), |(a, f)| (a, Some(f)));
    let (base, query) = address.split_once('?').map_or((address, None), |(b, q)| (b, Some(q)));
    let mut out = match base.split_once("://") {
        Some((scheme, rest)) => {
            let (host, path) = rest.split_once('/').map_or((rest, None), |(h, p)| (h, Some(p)));
            let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
            format!("{scheme}://{host}{}", path.map_or(String::new(), |p| format!("/{p}")))
        }
        None => base.to_owned(),
    };
    if let Some(query) = query {
        out.push('?');
        out.push_str(&form(query));
    }
    // A fragment is where sign-ins hand tokens back.
    if let Some(fragment) = fragment {
        out.push('#');
        out.push_str(&if fragment.contains('=') { form(fragment) } else { fragment.to_owned() });
    }
    out
}

fn form(pairs: &str) -> String {
    pairs
        .split('&')
        .map(|pair| match pair.split_once('=') {
            Some((name, value)) if secret_name(name) || looks_secret(value) => format!("{name}={HIDDEN}"),
            _ => pair.to_owned(),
        })
        .collect::<Vec<_>>()
        .join("&")
}

fn walk(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for (name, item) in map.iter_mut() {
                if secret_name(name) && (item.is_string() || item.is_number()) {
                    *item = HIDDEN.into();
                } else {
                    walk(item);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(walk),
        Value::String(text) if looks_secret(text) => *text = HIDDEN.into(),
        _ => {}
    }
}

/// A request or response body with its secrets blanked.
pub fn body(text: &str) -> String {
    if let Ok(mut json) = serde_json::from_str::<Value>(text) {
        walk(&mut json);
        return json.to_string();
    }
    if !text.contains(char::is_whitespace) && text.contains('=') {
        return form(text);
    }
    text.split_inclusive(|c: char| c.is_whitespace() || "\"'<>;,".contains(c))
        .map(|part| {
            let word = part.trim_end_matches(|c: char| c.is_whitespace() || "\"'<>;,".contains(c));
            let secret = looks_secret(word) || word.split_once('=').is_some_and(|(n, v)| !v.is_empty() && (secret_name(n) || looks_secret(v)));
            if secret {
                format!("{HIDDEN}{}", &part[word.len()..])
            } else {
                part.to_owned()
            }
        })
        .collect()
}

/// Blank every string that carries one of the page's own secrets.
pub fn hide(value: &mut Value, secrets: &[String]) {
    match value {
        Value::Object(map) => map.values_mut().for_each(|item| hide(item, secrets)),
        Value::Array(items) => items.iter_mut().for_each(|item| hide(item, secrets)),
        Value::String(text) => {
            for secret in secrets {
                if text.contains(secret.as_str()) {
                    *text = text.replace(secret.as_str(), HIDDEN);
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_blanked_and_ordinary_words_are_kept() {
        assert_eq!(
            url("https://ann:pw@a.example/p?q=cats&access_token=abc&code=9#id_token=x&tab=2"),
            "https://a.example/p?q=cats&access_token=[hidden]&code=[hidden]#id_token=[hidden]&tab=2"
        );
        let masked = body(r#"{"user":"ann","password":"hunter2","items":[{"apiKey":"k"},"eyJa.bb.cc"]}"#);
        // Compared as values: whether key order is kept depends on the build.
        assert_eq!(
            serde_json::from_str::<Value>(&masked).expect("still JSON"),
            serde_json::json!({ "user": "ann", "password": "[hidden]", "items": [{ "apiKey": "[hidden]" }, "[hidden]"] })
        );
        let mut seen = serde_json::json!({ "value": "hunter2", "list": ["id=s3ss10n; theme=dark"] });
        hide(&mut seen, &["hunter2".into(), "s3ss10n".into()]);
        assert_eq!(seen, serde_json::json!({ "value": "[hidden]", "list": ["id=[hidden]; theme=dark"] }));
        assert_eq!(body("a=1&password=x"), "a=1&password=[hidden]");
        assert_eq!(body("the quick brown fox sk-abc123"), "the quick brown fox [hidden]");
        assert_eq!(url("https://a.example/docs/getting-started"), "https://a.example/docs/getting-started");
    }
}
