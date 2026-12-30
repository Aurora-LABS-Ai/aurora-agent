//! Antigravity provider: Gemini, Claude and GPT-OSS models on a Google
//! account's Antigravity plan.
//!
//! Antigravity is Google's agent IDE. Its models are served by the Cloud Code
//! backend (`daily-cloudcode-pa.googleapis.com/v1internal`) to whoever holds
//! a Google OAuth token issued to the Antigravity client, metered against that
//! account's Antigravity quota. Aurora signs in with the same client.
//!
//! ## How it fits together
//!
//! - [`accounts`]: Aurora's own list of Google accounts at
//!   `<root>/auth/antigravity-accounts.json`. One of them (main) serves
//!   requests, the same model as the Claude Code and Codex lists.
//! - [`auth`]: token lifecycle. Sign-in is Google's browser flow with a
//!   loopback callback on a random local port. Import copies the refresh token
//!   Antigravity IDE keeps in its own state database; that database is only
//!   read. Google refresh tokens are reusable, so Aurora and the IDE refreshing
//!   the same sign-in never log each other out.
//! - [`wire`]: Aurora's conversation as a Cloud Code request envelope
//!   (`{project, model, request: {contents, tools, …}}`, Gemini's shape).
//! - [`stream`]: the SSE reply back into Aurora's events and blocks.
//! - [`adapter`]: [`adapter::AntigravityAdapter`], the
//!   [`StreamingApiClient`] that ties them together.
//!
//! Measured against the live backend on 2026-10-12 (free tier):
//! - Every reply event is `{response, traceId, metadata}`; `response` is a
//!   Gemini `GenerateContentResponse`.
//! - A tool call arrives whole in one part, never as argument deltas.
//! - A Gemini tool call carries a `thoughtSignature`. Replaying the call
//!   without it is answered `400 Function call is missing a thought_signature`;
//!   replaying it with Google's documented placeholder works. Claude models
//!   through Antigravity accept the call either way.
//! - Both model families end with `finishReason: STOP`, even after a tool call.
//! - None of 9router's disguises (decoy tools, `_ide` suffixes, prompt
//!   rewrites) were needed, so none are used.
//!
//! [`StreamingApiClient`]: crate::agent_runtime::api_client::StreamingApiClient

pub mod accounts;
pub mod adapter;
pub mod auth;
pub mod commands;
pub mod models;
pub mod quota;
pub mod schema;
pub mod stream;
pub mod wire;

#[cfg(test)]
mod live_tests;

/// The provider type the frontend stores on the row, and the row id of the
/// built-in preset.
pub const ANTIGRAVITY_PROVIDER_TYPE: &str = "antigravity";

/// Antigravity's OAuth client. A desktop ("installed app") client, so its
/// secret is not a secret: it ships inside every Antigravity install, and
/// Google's token endpoint still requires it.
pub const ANTIGRAVITY_CLIENT_ID: &str =
    "1071006060591-tmhssin2h21lcre235vtolojh4g403ep.apps.googleusercontent.com";
pub const ANTIGRAVITY_CLIENT_SECRET: &str = env!("AURORA_ANTIGRAVITY_CLIENT_SECRET");

pub const GOOGLE_AUTHORIZE_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
pub const GOOGLE_TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
pub const GOOGLE_USERINFO_URL: &str = "https://www.googleapis.com/oauth2/v1/userinfo?alt=json";

/// The scopes Antigravity itself asks for. `cloud-platform` is the one the
/// model endpoints check; the rest match the consent screen the user knows.
pub const LOGIN_SCOPES: &[&str] = &[
    "https://www.googleapis.com/auth/cloud-platform",
    "https://www.googleapis.com/auth/userinfo.email",
    "https://www.googleapis.com/auth/userinfo.profile",
    "https://www.googleapis.com/auth/cclog",
    "https://www.googleapis.com/auth/experimentsandconfigs",
];

// ── What every request says about the client ────────────────────────────────
//
// DO NOT CHANGE the five things below (the two setup hosts, the version, the
// user-agent shape, the setup metadata) or the chat envelope in `wire.rs`
// without Alvan's say. They are what Aurora sent from 2026-10-12 to
// 2026-12-03: 2,338 requests on two Google AI Pro accounts, no trouble.
//
// On 2026-12-02 they were all rewritten to copy the desktop app 2.37.0
// (user agent `antigravity/hub/2.37.0 (aidev_client; …; cl=1033035865)`, setup
// on `daily-`, metadata `{"ideType":"ANTIGRAVITY"}`, and in the envelope
// `requestType: "agent"`, no `toolConfig`, `thinkingLevel`, `output` tool
// results, 262,144 max output). That build went live 2026-12-03T23:13Z. It
// sent 86 chat requests in 82 minutes (2026-12-04 18:24Z–19:46Z); the next
// request, 2026-12-05T02:15Z, was refused with HTTP 403 `TOS_VIOLATION` and
// the account is disabled. The same account had sent 234 requests on the old
// shape in the 32 hours before with no trouble. One account is not proof, but
// it is the only thing that changed, so all of it was put back on 2026-12-06,
// `wire.rs` byte for byte from commit `50be91ee`.
//
// Claiming to be the app's agent path (`requestType: "agent"`, a current
// version and build number) while not being it is worse than claiming less:
// the request then has to match the app everywhere, and it did not (no
// `labels`, Aurora's own tools and system prompt).

/// Account setup lives on the production host; generation on `daily-`.
pub const LOAD_CODE_ASSIST_URL: &str =
    "https://cloudcode-pa.googleapis.com/v1internal:loadCodeAssist";
pub const ONBOARD_USER_URL: &str = "https://cloudcode-pa.googleapis.com/v1internal:onboardUser";
pub const API_BASE: &str = "https://daily-cloudcode-pa.googleapis.com/v1internal";

/// The client version requests carry: the Antigravity desktop app's release
/// of 2026-10-16.
pub const ANTIGRAVITY_CLIENT_VERSION: &str = "2.23.1";

/// `antigravity/hub/<version> <os>/<arch>`, the Antigravity desktop app's
/// format at 2.23.1.
///
/// The backend picks the model list and the quota groups from this header,
/// not from the account. Probed 2026-10-16 on one Google AI Pro account:
/// `antigravity/ide/<any version>` gets 26 models and two quota groups;
/// `antigravity/hub/2.15.1` and later also gets the newest Gemini models and
/// their own quota group, where the `ide` agent got 404. Gemini 4 Neon
/// answered on this header from 2026-11-25.
#[must_use]
pub fn user_agent() -> String {
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        other => other,
    };
    let arch = match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        other => other,
    };
    format!("antigravity/hub/{ANTIGRAVITY_CLIENT_VERSION} {os}/{arch}")
}

/// `ClientMetadata` for `loadCodeAssist` / `onboardUser`: ideType 9 is
/// Antigravity, pluginType 2 the agent, platform the IDE's own OS enum.
#[must_use]
pub fn client_metadata() -> serde_json::Value {
    let platform = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => 2,
        ("macos", _) => 1,
        ("linux", "aarch64") => 4,
        ("linux", _) => 3,
        ("windows", _) => 5,
        _ => 0,
    };
    serde_json::json!({ "ideType": 9, "platform": platform, "pluginType": 2 })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `ide` loses the newest Gemini models whatever the version; see
    /// [`user_agent`].
    #[test]
    fn requests_present_as_the_desktop_app() {
        let ua = user_agent();
        assert!(ua.starts_with("antigravity/hub/2.23.1 "), "{ua}");
        assert_eq!(ua.split(' ').count(), 2, "{ua}");
    }

    /// The identity that ran from 2026-10-12 to 2026-12-03 with no trouble,
    /// spelled out so a change to any part of it fails here and is a decision.
    /// See the note above [`LOAD_CODE_ASSIST_URL`] for what the last change cost.
    #[test]
    fn the_client_identity_is_the_one_with_the_clean_record() {
        if cfg!(all(windows, target_arch = "x86_64")) {
            assert_eq!(user_agent(), "antigravity/hub/2.23.1 windows/amd64");
            assert_eq!(
                client_metadata(),
                serde_json::json!({ "ideType": 9, "platform": 5, "pluginType": 2 })
            );
        }
        assert_eq!(
            LOAD_CODE_ASSIST_URL,
            "https://cloudcode-pa.googleapis.com/v1internal:loadCodeAssist"
        );
        assert_eq!(
            ONBOARD_USER_URL,
            "https://cloudcode-pa.googleapis.com/v1internal:onboardUser"
        );
        assert_eq!(API_BASE, "https://daily-cloudcode-pa.googleapis.com/v1internal");
    }
}
