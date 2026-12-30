//! The rows a model picker draws (`model-selector/ModelSelector.tsx`).

use crate::names::provider_nickname;
use crate::order;
use crate::types::{selection, Model, Provider, Reasoning};
use crate::images::ImageProvider;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PickerModel {
    pub provider_id: String,
    pub provider_name: String,
    pub model_key: String,
    pub label: String,
    /// The model row's id; `None` for a provider with no saved row.
    pub row_id: Option<String>,
    pub vision: bool,
    pub tools: bool,
    pub reasoning: Option<Reasoning>,
    pub context_window: Option<i64>,
    pub max_output_tokens: Option<i64>,
    pub price_in_per_mtok: Option<f64>,
    pub price_out_per_mtok: Option<f64>,
    pub price_currency: Option<String>,
    pub sort_order: i32,
    pub image: bool,
    pub can_edit: bool,
}

impl PickerModel {
    pub fn selection(&self) -> String {
        selection(&self.provider_id, &self.model_key)
    }
}

/// Every model of every ready provider, in saved order per provider.
pub fn language_models(providers: &[Provider], models: &[Model]) -> Vec<PickerModel> {
    let mut out = Vec::new();
    for provider in providers.iter().filter(|p| p.is_ready()) {
        let name = provider_nickname(&provider.name, provider.nickname.as_deref());
        let mut own: Vec<&Model> = models.iter().filter(|m| m.provider_id == provider.id).collect();
        own.sort_by_key(|m| m.sort_order);
        let row = |m: Option<&Model>, key: &str| PickerModel {
            provider_id: provider.id.clone(),
            provider_name: name.clone(),
            model_key: key.to_string(),
            label: m.map_or_else(|| crate::names::model_display_name(key), Model::display_label),
            row_id: m.map(|m| m.id.clone()),
            vision: m.is_some_and(|m| m.supports_vision),
            tools: m.map_or(provider.supports_tool_stream, |m| m.supports_tool_stream),
            reasoning: m.and_then(|m| m.reasoning.clone()),
            context_window: m.and_then(|m| m.context_window).or(Some(provider.context_window)).filter(|v| *v > 0),
            max_output_tokens: m.and_then(|m| m.max_output_tokens).or(Some(provider.max_output_tokens)).filter(|v| *v > 0),
            price_in_per_mtok: m.and_then(|m| m.price_cache_miss_per_mtok),
            price_out_per_mtok: m.and_then(|m| m.price_output_per_mtok),
            price_currency: m.and_then(|m| m.price_currency.clone()),
            sort_order: m.map_or(0, |m| m.sort_order),
            image: false,
            can_edit: false,
        };
        if own.is_empty() {
            if !provider.model.is_empty() {
                out.push(row(None, &provider.model));
            }
        } else {
            out.extend(own.iter().map(|m| row(Some(m), &m.model_key)));
        }
    }
    out
}

/// Aurora Chat's picture models, from ready image providers.
pub fn picture_models(providers: &[ImageProvider]) -> Vec<PickerModel> {
    providers
        .iter()
        .filter(|p| p.is_ready())
        .flat_map(|provider| {
            provider.models.iter().enumerate().map(move |(index, m)| PickerModel {
                provider_id: provider.id.clone(),
                provider_name: provider.name.clone(),
                model_key: m.model_key.clone(),
                label: m.label.as_deref().map(str::trim).filter(|l| !l.is_empty()).unwrap_or(&m.model_key).to_string(),
                row_id: Some(m.id.clone()),
                sort_order: index as i32,
                image: true,
                can_edit: provider.can_edit_with(m),
                ..PickerModel::default()
            })
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub provider_id: String,
    pub provider_name: String,
    pub models: Vec<PickerModel>,
}

/// One group per provider, in the providers page's order.
pub fn groups(rows: Vec<PickerModel>, providers: &[Provider]) -> Vec<Group> {
    let mut rest = rows;
    let mut out = Vec::new();
    let mut take = |id: &str, rest: &mut Vec<PickerModel>| {
        let (mut mine, other): (Vec<_>, Vec<_>) = std::mem::take(rest).into_iter().partition(|r| r.provider_id == id);
        *rest = other;
        if mine.is_empty() {
            return;
        }
        mine.sort_by(|a, b| a.sort_order.cmp(&b.sort_order).then_with(|| a.label.cmp(&b.label)));
        out.push(Group { provider_id: id.to_string(), provider_name: mine[0].provider_name.clone(), models: mine });
    };
    for provider in order::grouped(providers.iter(), |p| (p.id.clone(), p.is_custom)) {
        take(&provider.id, &mut rest);
    }
    while let Some(id) = rest.first().map(|r| r.provider_id.clone()) {
        take(&id, &mut rest);
    }
    out
}

/// Name, provider or id contains the words typed.
pub fn matches(row: &PickerModel, query: &str) -> bool {
    let q = query.trim().to_lowercase();
    q.is_empty()
        || [&row.label, &row.provider_name, &row.model_key].iter().any(|s| s.to_lowercase().contains(&q))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider(id: &str, key: &str, custom: bool) -> Provider {
        Provider {
            id: id.into(),
            name: id.into(),
            api_key: key.into(),
            enabled: true,
            requires_api_key: true,
            is_custom: custom,
            model: "fallback".into(),
            ..Provider::default()
        }
    }

    #[test]
    fn only_ready_providers_in_page_order() {
        let providers = vec![provider("mine", "k", true), provider("deepseek", "k", false), provider("codex", "", false)];
        let models = vec![Model::new("deepseek", "b"), Model::new("codex", "c")];
        let groups = groups(language_models(&providers, &models), &providers);
        let ids: Vec<&str> = groups.iter().map(|g| g.provider_id.as_str()).collect();
        assert_eq!(ids, ["deepseek", "mine"]);
        assert_eq!(groups[1].models[0].model_key, "fallback");
        assert!(matches(&groups[0].models[0], "DEEP"));
    }
}
