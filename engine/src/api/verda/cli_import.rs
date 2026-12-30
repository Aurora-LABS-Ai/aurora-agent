//! The Verda CLI's saved sign-ins, `~/.verda/credentials`.
//!
//! An INI file, one section per profile:
//!
//! ```ini
//! [aurora-build]
//! verda_base_url      = https://api.verda.com/v1
//! verda_client_id     = …
//! verda_client_secret = …
//! ```
//!
//! Read only, and only when the user asks for the list. Aurora never writes
//! the CLI's file: signing out of an account in Aurora must leave the CLI as it
//! was.

use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliProfile {
    pub profile: String,
    pub client_id: String,
    pub client_secret: String,
}

pub fn credentials_path() -> Option<PathBuf> {
    dirs::home_dir().map(|home| home.join(".verda").join("credentials"))
}

/// Every profile in the file that carries both a Client ID and a Secret.
pub fn parse(raw: &str) -> Vec<CliProfile> {
    let mut out = Vec::new();
    let mut section: Option<String> = None;
    let mut id: Option<String> = None;
    let mut secret: Option<String> = None;

    let mut flush = |section: &Option<String>, id: &mut Option<String>, secret: &mut Option<String>| {
        if let (Some(profile), Some(client_id), Some(client_secret)) =
            (section.clone(), id.take(), secret.take())
        {
            out.push(CliProfile {
                profile,
                client_id,
                client_secret,
            });
        }
        *id = None;
        *secret = None;
    };

    for line in raw.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            flush(&section, &mut id, &mut secret);
            section = Some(name.trim().to_string());
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim().trim_matches('"').to_string();
        if value.is_empty() {
            continue;
        }
        match key.trim() {
            "verda_client_id" => id = Some(value),
            "verda_client_secret" => secret = Some(value),
            _ => {}
        }
    }
    flush(&section, &mut id, &mut secret);
    out
}

/// The profiles on this machine. A missing file is an empty list.
pub fn read_profiles() -> Result<Vec<CliProfile>, String> {
    let Some(path) = credentials_path() else {
        return Ok(Vec::new());
    };
    match std::fs::read_to_string(&path) {
        Ok(raw) => Ok(parse(&raw)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(err) => Err(format!("Could not read {}: {err}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_every_complete_profile_in_order() {
        let raw = "\
[cupdadus@exwa.org]
verda_base_url      = https://api.verda.com/v1
verda_client_id     = id-one
verda_client_secret = secret-one

[half]
verda_client_id = only-an-id

[aurora-build]
verda_client_id     = id-two
verda_client_secret = \"secret-two\"
";
        let profiles = parse(raw);
        assert_eq!(profiles.len(), 2, "a profile without a secret is skipped");
        assert_eq!(profiles[0].profile, "cupdadus@exwa.org");
        assert_eq!(profiles[1].profile, "aurora-build");
        assert_eq!(profiles[1].client_secret, "secret-two");
    }

    #[test]
    fn an_empty_file_has_no_profiles() {
        assert!(parse("").is_empty());
        assert!(parse("# comment only\n").is_empty());
    }
}
