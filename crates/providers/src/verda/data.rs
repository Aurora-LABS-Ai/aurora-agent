//! What the engine says about the Verda accounts, and the commands that change
//! them (`services/providers/verda.ts`).

use aurora_host::Host;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};

pub const CONSOLE_URL: &str = "https://console.verda.com/";
pub const PROVIDER_ID: &str = "verda";

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Bench {
    pub text: String,
    pub until_ms: Option<i64>,
    /// `rate-limited`, `no-balance`, ...
    pub reason: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModelState {
    On,
    Off,
    Full,
    #[default]
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct AccountModel {
    pub code: String,
    pub state: ModelState,
    pub bench: Option<Bench>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct KeyCheck {
    pub ok: bool,
    pub error: Option<String>,
    pub code: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ApiKey {
    pub id: String,
    pub label: String,
    pub masked_key: String,
    pub created_at: String,
    pub used_by_aurora: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Balance {
    pub amount: f64,
    pub currency: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Status {
    pub status: String,
    pub has_minimum_balance: bool,
    pub suspend_reason: Option<String>,
    pub public_comment: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct RateLimit {
    pub model: String,
    pub rpm: Option<f64>,
    pub tpm: Option<f64>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Tier {
    pub tier: i64,
    #[serde(rename = "rateLimits")]
    pub rate_limits: Vec<RateLimit>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Usage {
    pub requests: f64,
    pub input_tokens: f64,
    pub cache_read_tokens: f64,
    pub output_tokens: f64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Cloud {
    pub balance: Option<Balance>,
    pub status: Option<Status>,
    pub quota_tier: Option<i64>,
    pub rate_limits: Vec<RateLimit>,
    pub usage: Option<Usage>,
    pub api_keys: Option<Vec<ApiKey>>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LiveLimit {
    pub limit_requests: Option<f64>,
    pub remaining_requests: Option<f64>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Account {
    pub id: String,
    pub name: String,
    pub label: String,
    pub email: Option<String>,
    pub is_main: bool,
    pub has_key: bool,
    pub key_hint: Option<String>,
    pub has_cloud: bool,
    pub client_id_hint: Option<String>,
    pub key_check: Option<KeyCheck>,
    pub cloud: Option<Cloud>,
    pub cloud_error: Option<String>,
    pub models: Vec<AccountModel>,
    pub account_benches: Vec<Bench>,
    pub live_limits: Vec<LiveLimit>,
}

impl Account {
    pub fn balance(&self) -> Option<&Balance> {
        self.cloud.as_ref()?.balance.as_ref()
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Route {
    pub model: String,
    pub account_id: Option<String>,
    pub moved: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Total {
    pub currency: String,
    pub amount: f64,
    pub accounts: u32,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CatalogModel {
    pub code: String,
    pub name: String,
    pub input_per_mtok: Option<f64>,
    pub output_per_mtok: Option<f64>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Overview {
    pub accounts: Vec<Account>,
    pub main_id: Option<String>,
    pub routes: Vec<Route>,
    pub totals: Vec<Total>,
    pub not_counted: Vec<String>,
    pub catalog: Vec<CatalogModel>,
    pub tiers: Option<Vec<Tier>>,
    pub read_at_ms: i64,
}

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountInput {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inference_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_secret: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Added {
    pub id: String,
    pub key_made: Option<String>,
    pub key_error: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CliProfile {
    pub profile: String,
    pub client_id_hint: String,
    pub added: bool,
}

async fn call<T: DeserializeOwned>(
    host: &dyn Host,
    command: &str,
    args: Value,
) -> Result<T, String> {
    let value = host.call(command, args).await?;
    serde_json::from_value(value)
        .map_err(|e| format!("`{command}` answered in an unexpected shape: {e}"))
}

async fn run(host: &dyn Host, command: &str, args: Value) -> Result<(), String> {
    host.call(command, args).await.map(drop)
}

/// Something the card asks the engine to do to one account.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Remove { id: String },
    SetMain { id: String },
    Reorder { ids: Vec<String> },
    Retry { id: String },
    EnableModel { id: String, code: String },
    DisableModel { id: String, code: String },
    NewKey { id: String },
    DeleteKey { id: String, key_id: String },
}

impl Action {
    pub async fn run(&self, host: &dyn Host) -> Result<(), String> {
        match self {
            Action::Remove { id } => run(host, "verda_account_remove", json!({ "id": id })).await,
            Action::SetMain { id } => {
                run(host, "verda_account_set_main", json!({ "id": id })).await
            }
            Action::Reorder { ids } => {
                run(host, "verda_account_reorder", json!({ "ids": ids })).await
            }
            Action::Retry { id } => run(host, "verda_account_retry", json!({ "id": id })).await,
            Action::EnableModel { id, code } => {
                run(
                    host,
                    "verda_account_enable_model",
                    json!({ "id": id, "modelCode": code }),
                )
                .await
            }
            Action::DisableModel { id, code } => {
                run(
                    host,
                    "verda_account_disable_model",
                    json!({ "id": id, "modelCode": code }),
                )
                .await
            }
            Action::NewKey { id } => run(host, "verda_account_new_key", json!({ "id": id })).await,
            Action::DeleteKey { id, key_id } => {
                run(
                    host,
                    "verda_account_delete_key",
                    json!({ "id": id, "keyId": key_id }),
                )
                .await
            }
        }
    }
}

pub async fn overview(host: &dyn Host, force: bool) -> Result<Overview, String> {
    call(host, "verda_overview", json!({ "force": force })).await
}

pub async fn add(host: &dyn Host, input: &AccountInput) -> Result<Added, String> {
    call(host, "verda_account_add", json!({ "input": input })).await
}

/// Moves the key of an older custom row in as an account.
pub async fn add_from_row(
    host: &dyn Host,
    provider_id: &str,
    name: &str,
    key: &str,
) -> Result<(), String> {
    run(
        host,
        "verda_account_add_from_row",
        json!({ "providerId": provider_id, "name": name, "inferenceKey": key }),
    )
    .await
}

pub async fn edit(host: &dyn Host, id: &str, input: &AccountInput) -> Result<(), String> {
    run(
        host,
        "verda_account_edit",
        json!({ "id": id, "input": input }),
    )
    .await
}

pub async fn cli_profiles(host: &dyn Host) -> Result<Vec<CliProfile>, String> {
    call(host, "verda_cli_profiles", json!({})).await
}

pub async fn import_cli(host: &dyn Host, profile: &str) -> Result<Added, String> {
    call(
        host,
        "verda_account_import_cli",
        json!({ "profile": profile }),
    )
    .await
}

/// A custom row that points at Verda with a key of its own.
pub fn is_legacy_row(provider: &aurora_models::Provider) -> bool {
    provider.id != PROVIDER_ID
        && provider.is_custom
        && provider
            .base_url
            .to_lowercase()
            .contains("inference.verda.com")
        && !provider.api_key.trim().is_empty()
}
