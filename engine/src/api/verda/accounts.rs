//! Several Verda accounts, one of them serving requests.
//!
//! Aurora keeps its own list at `<root>/auth/verda-accounts.json`. An account
//! holds up to two credentials (see the module docs of [`super`]): the
//! inference key that runs chats, and an optional Cloud API pair that reads
//! the balance and the models turned on. An account with only the Cloud API
//! pair is listed (its money counts in the total) but cannot serve a chat.
//!
//! Two pointers, as in the Codex account list, for the same reason:
//!
//! - **main** is the user's choice. Nothing but the user moves it.
//! - **active** is where failover landed. Main wins again the moment it can
//!   serve, so a refusal never silently rewrites a setting.
//!
//! A refusal benches either the account or one of its models
//! ([`super::failover`]): a project with Kimi on and DeepSeek off still serves
//! Kimi.

use std::path::PathBuf;

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use super::failover::{Decision, Reason};

/// Bumped only for a shape change the loader cannot read.
const STORE_VERSION: u32 = 1;

/// Every read-modify-write of the file goes through this, so a refusal
/// recorded mid-turn cannot race an edit from the card.
static STORE_LOCK: Mutex<()> = Mutex::new(());

pub fn store_path() -> PathBuf {
    crate::paths::auth_dir().join("verda-accounts.json")
}

/// How an account arrived.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum AccountSource {
    /// Typed or pasted into the card.
    Manual,
    /// Copied from a Verda CLI profile (`~/.verda/credentials`).
    VerdaCli { profile: String },
    /// Moved in from a provider row the user had made by hand for Verda.
    ProviderRow { provider_id: String },
}

/// One account (or one of its models) sitting out after a refusal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bench {
    /// `None` = the whole account.
    #[serde(default)]
    pub model: Option<String>,
    pub reason: Reason,
    /// When it may serve again. `None` = until the key is changed or a refresh
    /// shows it can serve.
    #[serde(default)]
    pub until_ms: Option<i64>,
    pub at_ms: i64,
    /// What Verda said, for the card.
    #[serde(default)]
    pub message: String,
}

impl Bench {
    pub fn is_live(&self, now_ms: i64) -> bool {
        self.until_ms.is_none_or(|until| until > now_ms)
    }

    fn covers(&self, model: &str) -> bool {
        self.model.as_deref().is_none_or(|m| m == model)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredAccount {
    /// Stable id Aurora made; never shown.
    pub id: String,
    /// The user's label.
    pub name: String,
    #[serde(default)]
    pub inference_key: Option<String>,
    #[serde(default)]
    pub client_id: Option<String>,
    #[serde(default)]
    pub client_secret: Option<String>,
    pub source: AccountSource,
    pub added_at: String,
    /// Learned from the Cloud API token; display only.
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub benches: Vec<Bench>,
}

impl StoredAccount {
    pub fn has_key(&self) -> bool {
        self.inference_key
            .as_deref()
            .is_some_and(|k| !k.trim().is_empty())
    }

    pub fn has_cloud(&self) -> bool {
        self.client_id.as_deref().is_some_and(|v| !v.trim().is_empty())
            && self
                .client_secret
                .as_deref()
                .is_some_and(|v| !v.trim().is_empty())
    }

    /// The live bench that stops this account serving `model`, if any.
    pub fn bench_for(&self, model: &str, now_ms: i64) -> Option<&Bench> {
        self.benches
            .iter()
            .find(|b| b.is_live(now_ms) && b.covers(model))
    }

    /// Whether a request for `model` may go to this account right now.
    pub fn can_serve(&self, model: &str, now_ms: i64) -> bool {
        self.has_key() && self.bench_for(model, now_ms).is_none()
    }

    /// The display name the chat and the log use.
    pub fn label(&self) -> &str {
        if self.name.trim().is_empty() {
            self.email.as_deref().unwrap_or(&self.id)
        } else {
            &self.name
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Store {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub main_id: Option<String>,
    #[serde(default)]
    pub active_id: Option<String>,
    #[serde(default)]
    pub accounts: Vec<StoredAccount>,
}

impl Default for Store {
    fn default() -> Self {
        Self {
            version: STORE_VERSION,
            main_id: None,
            active_id: None,
            accounts: Vec::new(),
        }
    }
}

impl Store {
    pub fn get(&self, id: &str) -> Option<&StoredAccount> {
        self.accounts.iter().find(|a| a.id == id)
    }

    fn get_mut(&mut self, id: &str) -> Option<&mut StoredAccount> {
        self.accounts.iter_mut().find(|a| a.id == id)
    }

    /// Which account a request for `model` should use.
    ///
    /// Main while it can serve; then wherever failover landed, while that one
    /// can; then the first account in the user's order that can. When nothing
    /// can, main (or the first account with a key), so the refusal the user
    /// reads names the account they expect and a recovered main is found.
    pub fn pick(&self, model: &str, now_ms: i64) -> Option<&StoredAccount> {
        let usable = |id: &Option<String>| {
            id.as_deref()
                .and_then(|id| self.get(id))
                .filter(|a| a.can_serve(model, now_ms))
        };
        usable(&self.main_id)
            .or_else(|| usable(&self.active_id))
            .or_else(|| self.accounts.iter().find(|a| a.can_serve(model, now_ms)))
            .or_else(|| {
                self.main_id
                    .as_deref()
                    .and_then(|id| self.get(id))
                    .filter(|a| a.has_key())
            })
            .or_else(|| self.accounts.iter().find(|a| a.has_key()))
    }

    /// Bench `id` (or one of its models) and say which account takes over.
    /// `None` when no other account can serve `model`.
    pub fn record_refusal(
        &mut self,
        id: &str,
        model: &str,
        decision: &Decision,
        message: &str,
        now_ms: i64,
    ) -> Option<String> {
        let entry = self.get_mut(id)?;
        let scope = decision.model_only.then(|| model.to_string());
        // One bench per scope: a fresh refusal replaces an older one.
        entry.benches.retain(|b| b.model != scope);
        entry.benches.push(Bench {
            model: scope,
            reason: decision.reason,
            until_ms: decision
                .sit_out_secs
                .map(|s| now_ms.saturating_add((s as i64).saturating_mul(1000))),
            at_ms: now_ms,
            message: message.chars().take(300).collect(),
        });
        let next = self
            .accounts
            .iter()
            .find(|a| a.id != id && a.can_serve(model, now_ms))
            .map(|a| a.id.clone())?;
        self.active_id = Some(next.clone());
        Some(next)
    }

    /// Drop benches that have run out, so the file does not grow forever.
    pub fn prune(&mut self, now_ms: i64) {
        for account in &mut self.accounts {
            account.benches.retain(|b| b.is_live(now_ms));
        }
    }
}

// ---------------------------------------------------------------------------
// Persistence
// ---------------------------------------------------------------------------

/// Read the list. A missing file is an empty list. A file from a NEWER Aurora
/// is left alone and read as empty, rather than half-read and saved back over
/// someone's keys.
pub fn load() -> Store {
    let path = store_path();
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return Store::default();
    };
    match serde_json::from_str::<Store>(&raw) {
        Ok(store) if store.version <= STORE_VERSION => store,
        Ok(store) => {
            crate::logging::log_warn(
                "verda.accounts",
                &format!(
                    "{} is version {} and this build understands {STORE_VERSION}; leaving it untouched",
                    path.display(),
                    store.version
                ),
            );
            Store::default()
        }
        Err(err) => {
            crate::logging::log_warn(
                "verda.accounts",
                &format!("{} is not readable ({err}); starting empty", path.display()),
            );
            Store::default()
        }
    }
}

/// Write-then-rename: a crash mid-save leaves the previous file, not half of it.
fn save(store: &Store) -> Result<(), String> {
    let path = store_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("Could not create {}: {err}", parent.display()))?;
    }
    let rendered = serde_json::to_string_pretty(store)
        .map_err(|err| format!("Could not write the Verda accounts: {err}"))?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, rendered)
        .map_err(|err| format!("Could not write {}: {err}", tmp.display()))?;
    std::fs::rename(&tmp, &path)
        .map_err(|err| format!("Could not replace {}: {err}", path.display()))
}

/// Load, change, save under the lock.
pub fn update<T>(f: impl FnOnce(&mut Store) -> Result<T, String>) -> Result<T, String> {
    let _guard = STORE_LOCK.lock();
    let mut store = load();
    let out = f(&mut store)?;
    save(&store)?;
    Ok(out)
}

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

// ---------------------------------------------------------------------------
// Mutations
// ---------------------------------------------------------------------------

/// What the card sends when adding or editing an account. On an edit, `None`
/// leaves a field as it is and an empty string clears it.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountInput {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub inference_key: Option<String>,
    #[serde(default)]
    pub client_id: Option<String>,
    #[serde(default)]
    pub client_secret: Option<String>,
}

fn clean(value: Option<String>) -> Option<String> {
    value
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

/// Add an account. The first one becomes main. A key or Cloud API pair that
/// is already stored is refused by name, so one account cannot be added twice
/// under two labels and fail over onto itself.
pub fn add(input: AccountInput, source: AccountSource) -> Result<String, String> {
    let name = clean(input.name).unwrap_or_default();
    let inference_key = clean(input.inference_key);
    let client_id = clean(input.client_id);
    let client_secret = clean(input.client_secret);
    if inference_key.is_none() && client_id.is_none() {
        return Err("Add an inference key, or a Client ID and Client Secret.".into());
    }
    if client_id.is_some() != client_secret.is_some() {
        return Err("The Client ID and Client Secret go together; add both.".into());
    }
    update(|store| {
        if let Some(dup) = store.accounts.iter().find(|a| {
            (inference_key.is_some() && a.inference_key == inference_key)
                || (client_id.is_some() && a.client_id == client_id)
        }) {
            return Err(format!("This account is already listed as \u{201c}{}\u{201d}.", dup.label()));
        }
        let id = uuid::Uuid::new_v4().to_string();
        store.accounts.push(StoredAccount {
            id: id.clone(),
            name,
            inference_key,
            client_id,
            client_secret,
            source,
            added_at: chrono::Utc::now().to_rfc3339(),
            email: None,
            project_id: None,
            benches: Vec::new(),
        });
        if store.main_id.is_none() {
            store.main_id = Some(id.clone());
        }
        Ok(id)
    })
}

/// Change an account's label or credentials. A new key clears the benches:
/// whatever was refused was refused for the old one.
pub fn edit(id: &str, input: AccountInput) -> Result<(), String> {
    update(|store| {
        let entry = store
            .get_mut(id)
            .ok_or_else(|| "That Verda account is no longer listed.".to_string())?;
        if let Some(name) = input.name {
            entry.name = name.trim().to_string();
        }
        let mut credentials_changed = false;
        if let Some(key) = input.inference_key {
            entry.inference_key = clean(Some(key));
            credentials_changed = true;
        }
        if let Some(cid) = input.client_id {
            entry.client_id = clean(Some(cid));
            credentials_changed = true;
        }
        if let Some(secret) = input.client_secret {
            entry.client_secret = clean(Some(secret));
            credentials_changed = true;
        }
        if entry.client_id.is_some() != entry.client_secret.is_some() {
            return Err("The Client ID and Client Secret go together; add both.".into());
        }
        if !entry.has_key() && !entry.has_cloud() {
            return Err("An account needs an inference key or a Client ID and Client Secret.".into());
        }
        if credentials_changed {
            entry.benches.clear();
            if !entry.has_cloud() {
                entry.email = None;
                entry.project_id = None;
            }
        }
        Ok(())
    })
}

pub fn remove(id: &str) -> Result<(), String> {
    update(|store| {
        store.accounts.retain(|a| a.id != id);
        if store.main_id.as_deref() == Some(id) {
            store.main_id = store
                .accounts
                .iter()
                .find(|a| a.has_key())
                .or(store.accounts.first())
                .map(|a| a.id.clone());
        }
        if store.active_id.as_deref() == Some(id) {
            store.active_id = None;
        }
        Ok(())
    })
}

/// Use this account for chats. Also clears where failover had landed, or the
/// next request would keep running on the old account and the choice would
/// look ignored.
pub fn set_main(id: &str) -> Result<(), String> {
    update(|store| {
        if store.get(id).is_none() {
            return Err("That Verda account is no longer listed.".into());
        }
        store.main_id = Some(id.to_string());
        store.active_id = None;
        Ok(())
    })
}

/// Move an account up or down the failover order.
pub fn reorder(ids: &[String]) -> Result<(), String> {
    update(|store| {
        let mut ordered = Vec::with_capacity(store.accounts.len());
        for id in ids {
            if let Some(pos) = store.accounts.iter().position(|a| &a.id == id) {
                ordered.push(store.accounts.remove(pos));
            }
        }
        // Anything the caller did not name keeps its place at the end.
        ordered.append(&mut store.accounts);
        store.accounts = ordered;
        Ok(())
    })
}

/// Record a refusal from a chat request. Returns the account taking over.
pub fn note_refusal(
    id: &str,
    model: &str,
    decision: &Decision,
    message: &str,
) -> Result<Option<StoredAccount>, String> {
    update(|store| {
        let now = now_ms();
        store.prune(now);
        let next = store.record_refusal(id, model, decision, message, now);
        Ok(next.and_then(|n| store.get(&n).cloned()))
    })
}

/// What a refresh learned about one account, applied in one write.
#[derive(Debug, Default)]
pub struct Learned {
    pub email: Option<String>,
    pub project_id: Option<String>,
    /// The key answered: clear a key bench.
    pub key_ok: bool,
    /// Inference is active with enough balance: clear balance and suspension.
    pub inference_active: bool,
    /// Models the project has turned on: clear their model-off benches.
    pub models_on: Option<Vec<String>>,
}

pub fn apply_learned(id: &str, learned: Learned) -> Result<(), String> {
    update(|store| {
        let now = now_ms();
        store.prune(now);
        let Some(entry) = store.get_mut(id) else {
            return Ok(());
        };
        if learned.email.is_some() {
            entry.email = learned.email;
        }
        if learned.project_id.is_some() {
            entry.project_id = learned.project_id;
        }
        entry.benches.retain(|b| match b.reason {
            Reason::KeyRejected => !learned.key_ok,
            Reason::NoBalance | Reason::Suspended => !learned.inference_active,
            Reason::ModelOff => !learned
                .models_on
                .as_ref()
                .zip(b.model.as_ref())
                .is_some_and(|(on, m)| on.contains(m)),
            _ => true,
        });
        Ok(())
    })
}

/// Clear every bench on an account (the card's "Try again").
pub fn clear_benches(id: &str) -> Result<(), String> {
    update(|store| {
        if let Some(entry) = store.get_mut(id) {
            entry.benches.clear();
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::verda::failover::classify;

    const NOW: i64 = 1_000_000_000;
    const KIMI: &str = "kimi-k3-1-pro";
    const DEEPSEEK: &str = "deepseek-4-1-flash-1017";

    fn account(id: &str, key: bool) -> StoredAccount {
        StoredAccount {
            id: id.into(),
            name: id.into(),
            inference_key: key.then(|| format!("dc_{id}")),
            client_id: None,
            client_secret: None,
            source: AccountSource::Manual,
            added_at: String::new(),
            email: None,
            project_id: None,
            benches: Vec::new(),
        }
    }

    fn store(ids: &[(&str, bool)], main: &str) -> Store {
        Store {
            main_id: Some(main.into()),
            accounts: ids.iter().map(|(id, key)| account(id, *key)).collect(),
            ..Store::default()
        }
    }

    #[test]
    fn main_serves_while_it_can() {
        let s = store(&[("a", true), ("b", true)], "b");
        assert_eq!(s.pick(KIMI, NOW).unwrap().id, "b");
    }

    #[test]
    fn an_account_without_an_inference_key_never_serves() {
        let s = store(&[("cloud-only", false), ("b", true)], "cloud-only");
        assert_eq!(s.pick(KIMI, NOW).unwrap().id, "b");
    }

    #[test]
    fn an_empty_balance_moves_every_model_to_the_next_account() {
        let mut s = store(&[("a", true), ("b", true)], "a");
        let next = s.record_refusal("a", KIMI, &classify(402, "", None).unwrap(), "", NOW);
        assert_eq!(next.as_deref(), Some("b"));
        assert_eq!(s.pick(KIMI, NOW + 1).unwrap().id, "b");
        assert_eq!(s.pick(DEEPSEEK, NOW + 1).unwrap().id, "b");
    }

    /// The live case: account `a` has Kimi but not DeepSeek.
    #[test]
    fn a_model_that_is_off_moves_only_that_model() {
        let mut s = store(&[("a", true), ("b", true)], "a");
        let body = r#"{"error":{"code":"subscription_required","message":"not subscribed"}}"#;
        s.record_refusal("a", DEEPSEEK, &classify(403, body, None).unwrap(), "", NOW);
        assert_eq!(s.pick(DEEPSEEK, NOW + 1).unwrap().id, "b");
        assert_eq!(s.pick(KIMI, NOW + 1).unwrap().id, "a", "Kimi still runs on a");
    }

    #[test]
    fn main_takes_over_again_once_its_wait_is_over() {
        let mut s = store(&[("a", true), ("b", true)], "a");
        s.record_refusal("a", KIMI, &classify(429, "", Some(7)).unwrap(), "", NOW);
        assert_eq!(s.pick(KIMI, NOW + 6_000).unwrap().id, "b");
        assert_eq!(s.pick(KIMI, NOW + 7_001).unwrap().id, "a");
    }

    /// Failover stays put once it has moved: bouncing between accounts would
    /// throw away each project's prompt cache on every request.
    #[test]
    fn failover_stays_on_the_account_it_moved_to() {
        let mut s = store(&[("a", true), ("b", true), ("c", true)], "a");
        s.record_refusal("a", KIMI, &classify(402, "", None).unwrap(), "", NOW);
        s.accounts.swap(1, 2); // c now comes first among the rest
        assert_eq!(s.pick(KIMI, NOW + 1).unwrap().id, "b", "active wins over list order");
    }

    #[test]
    fn with_every_account_refused_the_request_still_goes_to_main() {
        let mut s = store(&[("a", true), ("b", true)], "a");
        let d = classify(402, "", None).unwrap();
        assert_eq!(s.record_refusal("a", KIMI, &d, "", NOW).as_deref(), Some("b"));
        assert_eq!(s.record_refusal("b", KIMI, &d, "", NOW).as_deref(), None);
        assert_eq!(s.pick(KIMI, NOW + 1).unwrap().id, "a");
    }

    #[test]
    fn a_rejected_key_stays_out_until_cleared() {
        let mut s = store(&[("a", true), ("b", true)], "a");
        s.record_refusal("a", KIMI, &classify(401, "", None).unwrap(), "", NOW);
        let a_year = 365 * 24 * 3600 * 1000;
        assert_eq!(s.pick(KIMI, NOW + a_year).unwrap().id, "b");
    }

    #[test]
    fn a_newer_refusal_replaces_the_older_one_for_the_same_scope() {
        let mut s = store(&[("a", true)], "a");
        s.record_refusal("a", KIMI, &classify(429, "", Some(5)).unwrap(), "", NOW);
        s.record_refusal("a", KIMI, &classify(429, "", Some(9)).unwrap(), "", NOW);
        assert_eq!(s.accounts[0].benches.len(), 1);
    }

    #[test]
    fn prune_drops_only_finished_benches() {
        let mut s = store(&[("a", true)], "a");
        s.record_refusal("a", KIMI, &classify(429, "", Some(5)).unwrap(), "", NOW);
        s.record_refusal("a", DEEPSEEK, &classify(401, "", None).unwrap(), "", NOW);
        s.prune(NOW + 6_000);
        assert_eq!(s.accounts[0].benches.len(), 1);
        assert_eq!(s.accounts[0].benches[0].reason, Reason::KeyRejected);
    }
}
