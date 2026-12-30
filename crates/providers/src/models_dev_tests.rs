//! Ported from `models-dev.test.ts`.

use super::*;

fn row(
    provider: &str,
    key: &str,
    input: Option<f64>,
    output: Option<f64>,
    cache: Option<f64>,
) -> Entry {
    Entry {
        model_key: key.into(),
        name: key.into(),
        provider_id: provider.into(),
        provider_name: if provider == "zai" {
            "Z.AI".into()
        } else {
            provider.into()
        },
        price_in: input,
        price_out: output,
        price_cache_read: cache,
        ..Entry::default()
    }
}

fn limits(provider: &str, context: Option<i64>, output: Option<i64>) -> Entry {
    Entry {
        model_key: "glm-5.2".into(),
        provider_id: provider.into(),
        context_window: context,
        max_output_tokens: output,
        ..Entry::default()
    }
}

#[test]
fn a_zero_rate_is_unknown() {
    assert_eq!(rate(Some(0.0)), None);
    assert_eq!(rate(None), None);
    assert_eq!(rate(Some(-1.0)), None);
    assert_eq!(rate(Some(0.0001)), Some(0.0001));
}

#[test]
fn limits_are_the_ones_the_listings_agree_on() {
    assert!(!coherent(&limits("a", Some(1_048_560), Some(1_048_560))));
    assert!(coherent(&limits("zai", Some(1_000_000), Some(131_072))));
    assert!(coherent(&limits("x", Some(200_000), None)));
    let entries = [
        limits("neuralwatt", Some(1_048_560), Some(1_048_560)),
        limits("zai", Some(1_000_000), Some(131_072)),
        limits("alibaba", Some(1_000_000), Some(131_072)),
        limits("aihubmix", Some(1_000_000), Some(128_000)),
    ];
    let found = lookup(&entries, "GLM-5.2", None).expect("entry");
    assert_eq!(
        (found.context_window, found.max_output_tokens),
        (Some(1_000_000), Some(131_072))
    );
    assert_eq!(consensus([200_000, 131_072].into_iter()), Some(131_072));
    assert_eq!(consensus(std::iter::empty()), None);
}

fn catalogue() -> Vec<Entry> {
    vec![
        row(
            "tencent-token-plan",
            "glm-5.4",
            Some(1.19773),
            Some(4.192057),
            None,
        ),
        row("zai", "glm-5.4", Some(1.4), Some(4.4), Some(0.26)),
        row("zai-coding-plan", "glm-5.4", None, None, None),
        row("uplinkswitch", "gpt-6.1-sol", Some(0.582), Some(2.91), None),
        row(
            "merge-gateway",
            "openai/gpt-6.1-sol",
            Some(2.0),
            Some(10.0),
            Some(0.1),
        ),
        row(
            "digitalocean",
            "openai-gpt-6-1-sol",
            Some(2.0),
            Some(10.0),
            Some(0.1),
        ),
        row(
            "azure-cognitive-services",
            "gpt-6.1-sol",
            Some(2.0),
            Some(10.0),
            Some(0.1),
        ),
        row(
            "fireworks-ai",
            "accounts/fireworks/models/glm-5.3",
            Some(1.2),
            Some(4.0),
            None,
        ),
        row("zai", "glm-5.3", Some(1.4), Some(4.4), Some(0.26)),
        row("google", "gemini-4-neon", Some(3.0), Some(15.0), Some(0.15)),
        row("venice", "gemini-4-neon", Some(3.75), Some(18.75), None),
    ]
}

#[test]
fn a_modal_hostname_takes_the_makers_rate() {
    let p = price(
        &catalogue(),
        "maya--ep-glm-5-4-server.us-west.modal.direct",
        Some("GLM 5.4"),
        Some("modal"),
    )
    .expect("price");
    assert_eq!((p.input, p.output, p.cache_read), (1.4, 4.4, Some(0.26)));
    assert_eq!(p.from, PriceFrom::Maker);
    assert_eq!(p.source_line(), "From Z.AI on models.dev");
}

#[test]
fn names_match_across_spellings() {
    assert!(name_candidates("zai-org/GLM-5.3", None).contains(&"glm53".to_string()));
    assert!(name_candidates("gemini-4-neon-high", None).contains(&"gemini4neon".to_string()));
    assert!(name_candidates("x", Some("Claude Opus 4.6 (Thinking)"))
        .contains(&"claudeopus46".to_string()));
    let c = catalogue();
    let p = price(&c, "gemini-4-neon-high", None, Some("antigravity")).expect("price");
    assert_eq!((p.from, p.input), (PriceFrom::Maker, 3.0));
}

#[test]
fn a_provider_that_bills_per_token_keeps_its_own_rate() {
    let p = price(&catalogue(), "glm-5.3", None, Some("fireworks")).expect("price");
    assert_eq!((p.from, p.input), (PriceFrom::Provider, 1.2));
}

#[test]
fn the_rate_most_listings_share_when_the_maker_has_none() {
    let p = price(&catalogue(), "gpt-6.1-sol", None, Some("codex")).expect("price");
    assert_eq!(p.from, PriceFrom::Agreed);
    assert_eq!((p.input, p.output, p.cache_read), (2.0, 10.0, Some(0.1)));
    assert_eq!(price(&catalogue(), "my-own-finetune", None, None), None);
}

#[test]
fn the_catalogue_is_read_into_entries() {
    let entries = normalize(&serde_json::json!({
        "p": {"id": "p", "models": {
            "m": {"id": "m", "reasoning": true, "reasoning_options": [{"type": "effort", "values": ["low", "high"]}],
                  "modalities": {"input": ["text", "image"]}, "cost": {"input": 0, "output": 2}},
            "broken": "not a model"
        }}
    }));
    assert_eq!(entries.len(), 1);
    assert!(entries[0].vision);
    assert_eq!(entries[0].price_in, None);
    let r = entries[0].reasoning.as_ref().expect("reasoning");
    assert_eq!(r.default_text().as_deref(), Some("high"));
    assert_eq!(r.toggleable, Some(false));
}
