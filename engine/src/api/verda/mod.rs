//! Verda Inference — several Verda accounts behind one provider row.
//!
//! Verda hands out two kinds of credentials per account, and they reach
//! different things (probed 2026-11-16):
//!
//! - an **inference key** (`dc_…`) can only call `inference.verda.com`
//!   (`/v1/chat/completions`, `/v1/responses`, `/v1/models`). Every route on
//!   `api.verda.com` answers it with 401. Every reply carries the minute's
//!   `x-ratelimit-*` headers.
//! - a **Cloud API credential** (Client ID + Secret) signs in to
//!   `api.verda.com` (`POST /v1/oauth2/token`, client credentials, a token that
//!   lives 590 s) and reads the balance, whether inference is active or paused,
//!   the models turned on, rate limits, usage and the catalogue with prices. Its
//!   token also names the account (`email`, `project_id`). Since Verda added
//!   `/v1/inference/api-keys` (seen 2026-11-28) it also lists, makes and
//!   deletes chat keys, so an account added with only this pair gets its own
//!   key. (On 2026-11-16 the only key service was the console's
//!   `containers-auth-api.verda.com`, which needs an MFA browser session.)
//!
//! ## How it fits together
//!
//! - [`accounts`] — Aurora's own list at `<root>/auth/verda-accounts.json`.
//!   **main** is the account the user picked; **active** is where failover
//!   landed. Main wins whenever it can serve.
//! - [`failover`] — which refusals move a request to the next account, and
//!   for how long the refused account sits out. Pure, so it is tested alone.
//! - [`adapter`] — [`adapter::VerdaAdapter`]: picks the account, sends the
//!   request through the ordinary chat-completions adapter with that account's
//!   key, and on a refusal records why and hands the turn to the next account.
//! - [`cloud`] — the Cloud API reads, and the writes the card asks for: a
//!   model on or off, a chat key made or deleted.
//! - [`cli_import`] — reads the Verda CLI's `~/.verda/credentials` so its
//!   profiles can be brought in. That file is only ever read.
//! - [`commands`] — the settings card's IPC surface.

pub mod accounts;
pub mod adapter;
pub mod cli_import;
pub mod cloud;
pub mod commands;
pub mod failover;
#[cfg(test)]
mod live_tests;

/// The provider row's type. `ProviderKind::detect` routes it here.
pub const VERDA_PROVIDER_TYPE: &str = "verda";

/// Every chat request goes here; the row's base URL is not consulted.
pub const INFERENCE_BASE: &str = "https://inference.verda.com/v1";

/// The Cloud API (balance, subscriptions, catalogue).
pub const CLOUD_BASE: &str = "https://api.verda.com/v1";

/// The service tier Aurora subscribes to and reads limits for. The only one
/// offered to inference projects at the time of writing.
pub const SERVICE_TIER: &str = "standard";

/// A short, recognisable form of a secret for the card: never the whole value.
pub fn hint(secret: &str) -> String {
    let s = secret.trim();
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= 10 {
        return "•".repeat(chars.len().max(4));
    }
    let head: String = chars[..6].iter().collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{head}…{tail}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hint_never_shows_the_middle_of_a_key() {
        let key = "dc_c17f49a297343dc9af1c9c22a6cbd3da5daa";
        let shown = hint(key);
        assert_eq!(shown, "dc_c17…5daa");
        assert!(!shown.contains("a297343"));
    }

    #[test]
    fn hint_masks_short_values_entirely() {
        assert_eq!(hint("abc"), "••••");
    }
}
