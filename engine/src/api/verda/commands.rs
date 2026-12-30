//! Commands for the Verda provider card: `#[tauri::command]`s with `desktop`,
//! served to other hosts by `host_commands::sign_ins`.
//!
//! Secrets never leave Rust: the card gets a short hint of each key and
//! Client ID ([`super::hint`]), and sends a new value only when the user types
//! one.

use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde::Serialize;

use super::accounts::{self, AccountInput, AccountSource, Bench, Learned, StoredAccount};
use super::adapter::{self, LiveLimit};
use super::cli_import;
use super::cloud::{self, CatalogModel, CloudOverview, KeyCheck, Tier};
use super::failover::Reason;
use super::hint;

/// The models Verda served when this was written, used to lay out the card
/// when no account can read the live catalogue (no Client ID anywhere).
/// Prices come from the live catalogue; these carry none.
const KNOWN_MODELS: &[(&str, &str)] = &[
    ("kimi-k3-1-pro", "Kimi K3.1 Pro"),
    ("deepseek-4-1-flash-1017", "DeepSeek V4.1 Flash 1017"),
];

/// How long a card read is reused. The card refreshes on open; a second open
/// within this window should not cost every account five requests again.
const OVERVIEW_TTL: Duration = Duration::from_secs(45);

static LAST_OVERVIEW: Mutex<Option<(Instant, VerdaOverview)>> = Mutex::new(None);

fn invalidate() {
    *LAST_OVERVIEW.lock() = None;
}

// ---------------------------------------------------------------------------
// What the card reads
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BenchView {
    pub model: Option<String>,
    pub reason: Reason,
    /// Plain words, the same the chat uses.
    pub text: &'static str,
    pub until_ms: Option<i64>,
    pub at_ms: i64,
    pub message: String,
}

impl BenchView {
    fn from(b: &Bench) -> Self {
        Self {
            model: b.model.clone(),
            reason: b.reason,
            text: b.reason.describe(),
            until_ms: b.until_ms,
            at_ms: b.at_ms,
            message: b.message.clone(),
        }
    }
}

/// Where one model stands on one account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ModelState {
    /// Turned on for the project.
    On,
    /// Off, and Verda will turn it on (needs $1 in the account).
    Off,
    /// Off, and Verda is not taking new projects for it ("Out of capacity").
    Full,
    /// Nothing could be read (no Client ID, and the key did not answer).
    Unknown,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountModel {
    pub code: String,
    pub state: ModelState,
    /// Set when this model is sitting out on this account.
    pub bench: Option<BenchView>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountRow {
    pub id: String,
    pub name: String,
    /// What the chat and the log call it: the name, else the email.
    pub label: String,
    pub email: Option<String>,
    pub source: AccountSource,
    pub added_at: String,
    pub is_main: bool,
    pub has_key: bool,
    pub key_hint: Option<String>,
    pub has_cloud: bool,
    pub client_id_hint: Option<String>,
    pub key_check: Option<KeyCheck>,
    pub cloud: Option<CloudOverview>,
    /// The Cloud API sign-in failed; why.
    pub cloud_error: Option<String>,
    pub models: Vec<AccountModel>,
    /// Benches on the whole account.
    pub account_benches: Vec<BenchView>,
    pub live_limits: Vec<LiveLimit>,
}

/// Which account a request for each model goes to right now.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Route {
    pub model: String,
    pub account_id: Option<String>,
    /// `true` when it is not main (failover moved it).
    pub moved: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CurrencyTotal {
    pub currency: String,
    pub amount: f64,
    /// Accounts whose balance went into this total.
    pub accounts: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VerdaOverview {
    pub accounts: Vec<AccountRow>,
    pub main_id: Option<String>,
    pub routes: Vec<Route>,
    /// One total per currency; never summed across currencies.
    pub totals: Vec<CurrencyTotal>,
    /// Accounts whose balance is not in the total, and why each.
    pub not_counted: Vec<String>,
    pub catalog: Vec<CatalogModel>,
    /// `true` when the catalogue came from Verda, `false` for the built-in list.
    pub catalog_live: bool,
    /// The limits of every quota tier; empty when no account could read them.
    pub tiers: Vec<Tier>,
    pub read_at_ms: i64,
}

struct Polled {
    key_check: Option<KeyCheck>,
    cloud: Option<CloudOverview>,
    cloud_error: Option<String>,
    catalog: Option<Vec<CatalogModel>>,
    tiers: Option<Vec<Tier>>,
    identity: Option<cloud::Identity>,
}

async fn poll(account: &StoredAccount, want_catalog: bool) -> Polled {
    let key_check = async {
        match account.inference_key.as_deref() {
            Some(key) if !key.trim().is_empty() => Some(cloud::check_key(key).await),
            _ => None,
        }
    };
    let cloud_read = async {
        let (Some(id), Some(secret)) = (account.client_id.as_deref(), account.client_secret.as_deref())
        else {
            return (None, None, None, None, None);
        };
        match cloud::token(id, secret).await {
            Ok((token, identity)) => {
                let (mut overview, catalog, tiers) = tokio::join!(
                    cloud::overview(&token),
                    async {
                        if want_catalog {
                            cloud::catalog(&token).await.ok()
                        } else {
                            None
                        }
                    },
                    async {
                        if want_catalog {
                            cloud::tiers(&token).await.ok()
                        } else {
                            None
                        }
                    }
                );
                mark_aurora_key(&mut overview, account.inference_key.as_deref());
                (Some(overview), None, catalog, tiers, Some(identity))
            }
            Err(err) => (None, Some(err), None, None, None),
        }
    };
    let (key_check, (cloud, cloud_error, catalog, tiers, identity)) = tokio::join!(key_check, cloud_read);
    Polled {
        key_check,
        cloud,
        cloud_error,
        catalog,
        tiers,
        identity,
    }
}

/// Mark the listed key that is the one Aurora holds for this account.
fn mark_aurora_key(overview: &mut CloudOverview, held: Option<&str>) {
    let Some(held) = held.filter(|k| !k.trim().is_empty()) else {
        return;
    };
    if let Some(keys) = overview.api_keys.as_mut() {
        for key in keys {
            key.used_by_aurora = cloud::masked_matches(&key.masked_key, held);
        }
    }
}

fn model_state(code: &str, polled: &Polled, catalog: &[CatalogModel]) -> ModelState {
    if let Some(on) = polled.cloud.as_ref().and_then(|c| c.models_on.as_ref()) {
        if on.iter().any(|m| m == code) {
            return ModelState::On;
        }
        let open = catalog
            .iter()
            .find(|m| m.code == code)
            .is_none_or(|m| m.accepts_new);
        return if open { ModelState::Off } else { ModelState::Full };
    }
    match polled.key_check.as_ref() {
        Some(check) if check.ok => {
            if check.models.iter().any(|m| m == code) {
                ModelState::On
            } else {
                ModelState::Off
            }
        }
        _ => ModelState::Unknown,
    }
}

async fn build_overview() -> Result<VerdaOverview, String> {
    let store = tokio::task::spawn_blocking(accounts::load)
        .await
        .map_err(|err| format!("Could not read the Verda accounts: {err}"))?;
    let first_cloud = store.accounts.iter().position(StoredAccount::has_cloud);
    let polls = store
        .accounts
        .iter()
        .enumerate()
        .map(|(i, a)| poll(a, Some(i) == first_cloud));
    let polled: Vec<Polled> = futures_util::future::join_all(polls).await;

    // Write back what the reads proved: identities, and benches the account
    // has recovered from.
    for (account, p) in store.accounts.iter().zip(&polled) {
        let learned = Learned {
            email: p.identity.as_ref().and_then(|i| i.email.clone()),
            project_id: p.identity.as_ref().and_then(|i| i.project_id.clone()),
            key_ok: p.key_check.as_ref().is_some_and(|k| k.ok),
            inference_active: p
                .cloud
                .as_ref()
                .and_then(|c| c.status.as_ref())
                .is_some_and(|s| s.status == "active" && s.has_minimum_balance),
            models_on: p
                .cloud
                .as_ref()
                .and_then(|c| c.models_on.clone())
                .or_else(|| {
                    p.key_check
                        .as_ref()
                        .filter(|k| k.ok)
                        .map(|k| k.models.clone())
                }),
        };
        let id = account.id.clone();
        if let Err(err) = tokio::task::spawn_blocking(move || accounts::apply_learned(&id, learned))
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r)
        {
            crate::logging::log_warn("verda", &format!("could not save what a refresh learned: {err}"));
        }
    }
    // Re-read so the rows show the benches as they are after that.
    let store = tokio::task::spawn_blocking(accounts::load)
        .await
        .map_err(|err| format!("Could not read the Verda accounts: {err}"))?;

    let tiers = polled.iter().find_map(|p| p.tiers.clone()).unwrap_or_default();
    let live_catalog = polled.iter().find_map(|p| p.catalog.clone()).filter(|c| !c.is_empty());
    let catalog_live = live_catalog.is_some();
    let catalog = live_catalog.unwrap_or_else(|| {
        KNOWN_MODELS
            .iter()
            .map(|(code, name)| CatalogModel {
                code: (*code).to_string(),
                name: (*name).to_string(),
                status: "available".into(),
                accepts_new: true,
                input_per_mtok: None,
                cache_read_per_mtok: None,
                output_per_mtok: None,
                deprecation_date: None,
                replacement_code: None,
            })
            .collect()
    });

    let now = accounts::now_ms();
    let mut totals: Vec<CurrencyTotal> = Vec::new();
    let mut not_counted = Vec::new();
    let mut rows = Vec::with_capacity(store.accounts.len());

    for (account, p) in store.accounts.iter().zip(polled) {
        let balance = p.cloud.as_ref().and_then(|c| c.balance.clone());
        match &balance {
            Some(b) => match totals.iter_mut().find(|t| t.currency == b.currency) {
                Some(t) => {
                    t.amount += b.amount;
                    t.accounts += 1;
                }
                None => totals.push(CurrencyTotal {
                    currency: b.currency.clone(),
                    amount: b.amount,
                    accounts: 1,
                }),
            },
            None if !account.has_cloud() => not_counted.push(format!(
                "\u{201c}{}\u{201d} has no Client ID and Secret",
                account.label()
            )),
            None => not_counted.push(format!(
                "\u{201c}{}\u{201d} could not be read",
                account.label()
            )),
        }

        let models = catalog
            .iter()
            .map(|m| AccountModel {
                code: m.code.clone(),
                state: model_state(&m.code, &p, &catalog),
                bench: account
                    .benches
                    .iter()
                    .find(|b| b.is_live(now) && b.model.as_deref() == Some(m.code.as_str()))
                    .map(BenchView::from),
            })
            .collect();

        rows.push(AccountRow {
            id: account.id.clone(),
            name: account.name.clone(),
            label: account.label().to_string(),
            email: account.email.clone(),
            source: account.source.clone(),
            added_at: account.added_at.clone(),
            is_main: store.main_id.as_deref() == Some(account.id.as_str()),
            has_key: account.has_key(),
            key_hint: account.inference_key.as_deref().filter(|k| !k.is_empty()).map(hint),
            has_cloud: account.has_cloud(),
            client_id_hint: account.client_id.as_deref().filter(|k| !k.is_empty()).map(hint),
            key_check: p.key_check,
            cloud: p.cloud,
            cloud_error: p.cloud_error,
            models,
            account_benches: account
                .benches
                .iter()
                .filter(|b| b.is_live(now) && b.model.is_none())
                .map(BenchView::from)
                .collect(),
            live_limits: adapter::live_limits_for(&account.id),
        });
    }
    // Round away float noise from the sum (83.97999 + 35.0).
    for t in &mut totals {
        t.amount = (t.amount * 100_000.0).round() / 100_000.0;
    }

    let routes = catalog
        .iter()
        .map(|m| {
            let picked = store.pick(&m.code, now).map(|a| a.id.clone());
            Route {
                model: m.code.clone(),
                moved: picked.is_some() && picked != store.main_id,
                account_id: picked,
            }
        })
        .collect();

    Ok(VerdaOverview {
        accounts: rows,
        main_id: store.main_id.clone(),
        routes,
        totals,
        not_counted,
        catalog,
        catalog_live,
        tiers,
        read_at_ms: now,
    })
}

/// Everything the Verda card shows. Reads every account at once.
#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn verda_overview(force: Option<bool>) -> Result<VerdaOverview, String> {
    if !force.unwrap_or(false) {
        if let Some((at, cached)) = LAST_OVERVIEW.lock().as_ref() {
            if at.elapsed() < OVERVIEW_TTL {
                return Ok(cached.clone());
            }
        }
    }
    let fresh = build_overview().await?;
    *LAST_OVERVIEW.lock() = Some((Instant::now(), fresh.clone()));
    Ok(fresh)
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|err| format!("Verda accounts task failed: {err}"))?
}

/// What adding an account did.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Added {
    pub id: String,
    /// The label of the chat key Aurora made for it, when it came without one.
    pub key_made: Option<String>,
    /// Why Aurora could not make that key. The account is added either way.
    pub key_error: Option<String>,
}

/// An account that arrived with only its Client ID and Secret gets its own
/// chat key, so it can take chats without a trip to the console.
async fn finish_add(id: String) -> Added {
    let account = blocking({
        let id = id.clone();
        move || Ok(accounts::load().get(&id).cloned())
    })
    .await
    .ok()
    .flatten();
    let mut added = Added {
        id: id.clone(),
        key_made: None,
        key_error: None,
    };
    if let Some(account) = account.filter(|a| !a.has_key() && a.has_cloud()) {
        match make_key(&account).await {
            Ok(label) => added.key_made = Some(label),
            Err(err) => {
                crate::logging::log_warn(
                    "verda",
                    &format!("could not make a chat key for \u{201c}{}\u{201d}: {err}", account.label()),
                );
                added.key_error = Some(err);
            }
        }
    }
    invalidate();
    added
}

/// Add an account typed into the card.
#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn verda_account_add(input: AccountInput) -> Result<Added, String> {
    let id = blocking(move || accounts::add(input, AccountSource::Manual)).await?;
    Ok(finish_add(id).await)
}

/// Bring in the key of a provider row the user had made for Verda by hand.
/// The card removes the old row afterwards, through the settings store.
#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn verda_account_add_from_row(
    provider_id: String,
    name: String,
    inference_key: String,
) -> Result<String, String> {
    let input = AccountInput {
        name: Some(name),
        inference_key: Some(inference_key),
        ..AccountInput::default()
    };
    let id = blocking(move || accounts::add(input, AccountSource::ProviderRow { provider_id })).await?;
    invalidate();
    Ok(id)
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn verda_account_edit(id: String, input: AccountInput) -> Result<(), String> {
    let old_client = blocking({
        let id = id.clone();
        move || Ok(accounts::load().get(&id).and_then(|a| a.client_id.clone()))
    })
    .await?;
    blocking(move || accounts::edit(&id, input)).await?;
    if let Some(client_id) = old_client {
        cloud::forget_token(&client_id);
    }
    invalidate();
    Ok(())
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn verda_account_remove(id: String) -> Result<(), String> {
    blocking(move || accounts::remove(&id)).await?;
    invalidate();
    Ok(())
}

#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn verda_account_set_main(id: String) -> Result<(), String> {
    blocking(move || accounts::set_main(&id)).await?;
    invalidate();
    Ok(())
}

/// The failover order: the ids, first to last.
#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn verda_account_reorder(ids: Vec<String>) -> Result<(), String> {
    blocking(move || accounts::reorder(&ids)).await?;
    invalidate();
    Ok(())
}

/// Let an account that sat out serve again now.
#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn verda_account_retry(id: String) -> Result<(), String> {
    blocking(move || accounts::clear_benches(&id)).await?;
    invalidate();
    Ok(())
}

/// The account and a Cloud API token for it. `needs` finishes the sentence
/// "Add this account's Client ID and Secret to …".
async fn signed_in(id: &str, needs: &str) -> Result<(StoredAccount, String), String> {
    let account = blocking({
        let id = id.to_string();
        move || {
            accounts::load()
                .get(&id)
                .cloned()
                .ok_or_else(|| "That Verda account is no longer listed.".to_string())
        }
    })
    .await?;
    let (Some(client_id), Some(secret)) = (account.client_id.as_deref(), account.client_secret.as_deref())
    else {
        return Err(format!("Add this account's Client ID and Secret to {needs}."));
    };
    let (token, _) = cloud::token(client_id, secret).await?;
    Ok((account, token))
}

/// Make a chat key on Verda and keep it as this account's key. The key it
/// replaces stays on Verda (it may serve other apps); the card lists it with
/// a Delete. Returns the new key's label.
async fn make_key(account: &StoredAccount) -> Result<String, String> {
    let (Some(client_id), Some(secret)) = (account.client_id.as_deref(), account.client_secret.as_deref())
    else {
        return Err("Add this account's Client ID and Secret to make a chat key.".into());
    };
    let (token, _) = cloud::token(client_id, secret).await?;
    let label = format!("aurora-{}", chrono::Local::now().format("%Y-%m-%d-%H%M"));
    let created = cloud::create_key(&token, &label).await?;
    let id = account.id.clone();
    let key = created.key;
    blocking(move || {
        accounts::edit(
            &id,
            AccountInput {
                inference_key: Some(key),
                ..AccountInput::default()
            },
        )
    })
    .await
    .map_err(|err| {
        format!(
            "Verda made the key {} but Aurora could not save it ({err}). Delete it in Verda and try again.",
            created.masked_key
        )
    })?;
    crate::logging::log_info(
        "verda",
        &format!("made chat key {label} ({}) for \u{201c}{}\u{201d}", created.masked_key, account.label()),
    );
    Ok(label)
}

/// Make a new chat key for an account and switch Aurora to it.
#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn verda_account_new_key(id: String) -> Result<String, String> {
    let (account, _) = signed_in(&id, "make a chat key").await?;
    let label = make_key(&account).await?;
    invalidate();
    Ok(label)
}

/// Delete one of an account's chat keys on Verda. The key Aurora runs chats
/// on is refused: deleting it would stop the account mid-chat.
#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn verda_account_delete_key(id: String, key_id: String) -> Result<(), String> {
    let (account, token) = signed_in(&id, "delete chat keys").await?;
    if let Some(held) = account.inference_key.as_deref().filter(|k| !k.trim().is_empty()) {
        let keys = cloud::api_keys(&token).await.map_err(|err| {
            format!("Could not read this account's keys from Verda, so nothing was deleted ({err}).")
        })?;
        if keys
            .iter()
            .any(|k| k.id == key_id && cloud::masked_matches(&k.masked_key, held))
        {
            return Err("Aurora runs chats on this key. Make a new key first, then delete this one.".into());
        }
    }
    cloud::delete_key(&token, &key_id).await?;
    crate::logging::log_info(
        "verda",
        &format!("deleted chat key {key_id} of \u{201c}{}\u{201d}", account.label()),
    );
    invalidate();
    Ok(())
}

/// Turn a model off for one account's project. The card asks first.
#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn verda_account_disable_model(id: String, model_code: String) -> Result<(), String> {
    let (account, token) = signed_in(&id, "turn models off from Aurora").await?;
    cloud::disable_model(&token, &model_code).await?;
    crate::logging::log_info(
        "verda",
        &format!("turned {model_code} off for account \u{201c}{}\u{201d}", account.label()),
    );
    invalidate();
    Ok(())
}

/// Turn a model on for one account's project. The card asks first.
#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn verda_account_enable_model(id: String, model_code: String) -> Result<(), String> {
    let (account, token) = signed_in(&id, "turn models on from Aurora").await?;
    cloud::enable_model(&token, &model_code).await?;
    crate::logging::log_info(
        "verda",
        &format!("turned {model_code} on for account \u{201c}{}\u{201d}", account.label()),
    );
    let learned_models = vec![model_code];
    blocking(move || {
        accounts::apply_learned(
            &id,
            Learned {
                models_on: Some(learned_models),
                ..Learned::default()
            },
        )
    })
    .await?;
    invalidate();
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CliProfileRow {
    pub profile: String,
    pub client_id_hint: String,
    /// Already in Aurora's list (same Client ID).
    pub added: bool,
}

/// The Verda CLI's saved sign-ins on this machine. Reads the CLI's file only.
#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn verda_cli_profiles() -> Result<Vec<CliProfileRow>, String> {
    blocking(|| {
        let store = accounts::load();
        Ok(cli_import::read_profiles()?
            .into_iter()
            .map(|p| CliProfileRow {
                added: store
                    .accounts
                    .iter()
                    .any(|a| a.client_id.as_deref() == Some(p.client_id.as_str())),
                client_id_hint: hint(&p.client_id),
                profile: p.profile,
            })
            .collect())
    })
    .await
}

/// Copy one Verda CLI profile into Aurora's list. It arrives with its Client
/// ID and Secret only, so Aurora makes it a chat key.
#[cfg_attr(feature = "desktop", tauri::command)]
pub async fn verda_account_import_cli(profile: String) -> Result<Added, String> {
    let id = blocking(move || {
        let found = cli_import::read_profiles()?
            .into_iter()
            .find(|p| p.profile == profile)
            .ok_or_else(|| format!("The Verda CLI has no profile \u{201c}{profile}\u{201d}."))?;
        accounts::add(
            AccountInput {
                name: Some(found.profile.clone()),
                client_id: Some(found.client_id),
                client_secret: Some(found.client_secret),
                ..AccountInput::default()
            },
            AccountSource::VerdaCli {
                profile: found.profile,
            },
        )
    })
    .await?;
    Ok(finish_add(id).await)
}
