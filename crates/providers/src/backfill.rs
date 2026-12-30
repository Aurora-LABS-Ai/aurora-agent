//! Fills missing limits, capabilities and prices from the public model list,
//! once while the page is open and never over a set value
//! (`useModelMetadataBackfill.ts`).

use std::sync::Arc;

use aurora_models::Models;

use crate::models_dev::{self, Catalog};

pub async fn run(models: Arc<Models>, catalog: Arc<Catalog>) -> Result<(), String> {
    let rows = models.read(|s| {
        s.models
            .iter()
            .filter(|m| {
                m.context_window.is_none()
                    || m.price_cache_miss_per_mtok.is_none()
                    || m.price_output_per_mtok.is_none()
            })
            .cloned()
            .collect::<Vec<_>>()
    });
    if rows.is_empty() {
        return Ok(());
    }
    let host = models.host();
    // Without the list the page simply shows what is saved.
    let Ok(entries) = catalog.entries(&*host, false).await else {
        return Ok(());
    };
    for row in rows {
        let entry = if row.context_window.is_none() {
            models_dev::lookup(&entries, &row.model_key, None)
        } else {
            None
        };
        let priced = row.price_cache_miss_per_mtok.is_some() && row.price_output_per_mtok.is_some();
        let price = if priced {
            None
        } else {
            models_dev::price(
                &entries,
                &row.model_key,
                row.label.as_deref(),
                Some(&row.provider_id),
            )
        };
        if entry.is_none() && price.is_none() {
            continue;
        }
        models
            .fill_model(&row.id, move |m| {
                if let Some(e) = entry {
                    m.context_window = m.context_window.or(e.context_window);
                    m.max_output_tokens = m.max_output_tokens.or(e.max_output_tokens);
                    m.supports_vision |= e.vision;
                    m.supports_thinking |= e.thinking;
                    m.supports_tool_stream |= e.tools;
                }
                if let Some(p) = price {
                    m.price_cache_miss_per_mtok = m.price_cache_miss_per_mtok.or(Some(p.input));
                    m.price_output_per_mtok = m.price_output_per_mtok.or(Some(p.output));
                    m.price_cache_hit_per_mtok = m.price_cache_hit_per_mtok.or(p.cache_read);
                    m.price_cache_write_per_mtok = m.price_cache_write_per_mtok.or(p.cache_write);
                }
            })
            .await?;
    }
    Ok(())
}
