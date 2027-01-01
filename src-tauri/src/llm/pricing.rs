//! USD per million tokens (input, output) and how each price was decided (S28, L17).
//!
//! Resolution order: user price for the model > local model (free) > live price from the
//! provider (OpenRouter) > built-in table > conservative default. The default is the most
//! expensive plausible rate so the per-task spending limit always protects the user.

use serde::{Deserialize, Serialize};

use super::types::LlmUsage;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Price {
    #[serde(rename = "inputPerMTok")]
    pub input_per_mtok: f64,
    #[serde(rename = "outputPerMTok")]
    pub output_per_mtok: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PriceSource {
    Override,
    Live,
    Table,
    Default,
    Local,
}

/// Used when nobody knows the price of a model (L17): US$15 input / US$75 output per MTok.
pub const DEFAULT_PRICE: Price = Price {
    input_per_mtok: 15.0,
    output_per_mtok: 75.0,
};

const fn p(i: f64, o: f64) -> Price {
    Price {
        input_per_mtok: i,
        output_per_mtok: o,
    }
}

/// Built-in prices, standard (non-batch) tier, uncached input, USD per million tokens.
/// Where a model has peak/long-context tiers the HIGHER rate is listed, to stay conservative.
/// Sources, read on 2026-12-31:
/// - Anthropic: the prices already used by Farrx v0.1.
/// - OpenAI: https://platform.openai.com/docs/pricing (Standard, short context)
/// - Google: https://ai.google.dev/gemini-api/docs/pricing (Paid tier; gemini-3.8-flash at the
///   2027-01-01 rate; gemini-3.1-pro-preview at the >200k rate)
/// - DeepSeek: https://api-docs.deepseek.com/quick_start/pricing (cache miss, peak hours)
/// - xAI: https://docs.x.ai/docs/models (list price, not the beta discount)
const TABLE: &[(&str, Price)] = &[
    ("claude-fable-5-2", p(8.0, 40.0)),
    ("claude-opus-5-6", p(4.0, 20.0)),
    ("claude-sonnet-5-6", p(2.0, 10.0)),
    ("claude-haiku-5-5", p(0.10, 0.50)),
    ("gpt-6.3-astra", p(8.0, 40.0)),
    ("gpt-6.2-astra", p(8.0, 40.0)),
    ("gpt-6-astra", p(10.0, 50.0)),
    ("gpt-6.2-sol", p(2.0, 10.0)),
    ("gpt-6.1-sol", p(2.0, 10.0)),
    ("gpt-6-sol", p(2.0, 10.0)),
    ("gpt-6.1-terra", p(1.0, 5.0)),
    ("gpt-6-luna", p(0.10, 0.50)),
    ("gpt-5.6-sol", p(5.0, 30.0)),
    ("gpt-5.6-terra", p(2.0, 12.0)),
    ("gpt-5.6-luna", p(0.20, 1.20)),
    ("gpt-5.5", p(5.0, 30.0)),
    ("gpt-5.4", p(2.5, 15.0)),
    ("gpt-5.4-mini", p(0.75, 4.5)),
    ("gpt-5.4-nano", p(0.20, 1.25)),
    ("gpt-5.2", p(1.75, 14.0)),
    ("gpt-5.1", p(1.25, 10.0)),
    ("gpt-4.1", p(2.0, 8.0)),
    ("gpt-4.1-mini", p(0.40, 1.60)),
    ("gpt-4o", p(2.5, 10.0)),
    ("gpt-4o-mini", p(0.15, 0.60)),
    ("gemini-4-carbon", p(4.0, 20.0)),
    ("gemini-3.8-flash", p(1.5, 7.5)),
    ("gemini-3.5-flash-lite", p(0.30, 2.5)),
    ("gemini-3.1-flash-lite", p(0.25, 1.5)),
    ("gemini-3.1-pro-preview", p(4.0, 18.0)),
    ("gemini-3-flash-preview", p(0.50, 3.0)),
    ("gemini-2.5-flash-lite", p(0.10, 0.40)),
    ("deepseek-flash", p(0.30, 1.20)),
    ("deepseek-v4-pro", p(1.32, 3.96)),
    ("grok-5-beta", p(2.0, 6.0)),
];

/// The built-in price of a model, if it is a well-known one.
pub fn table_price(model: &str) -> Option<Price> {
    let m = model.strip_prefix("models/").unwrap_or(model);
    TABLE.iter().find(|(n, _)| *n == m).map(|(_, pr)| *pr)
}

pub fn resolve(
    model: &str,
    user: Option<Price>,
    live: Option<Price>,
    local: bool,
) -> (Price, PriceSource) {
    if let Some(u) = user {
        return (u, PriceSource::Override);
    }
    if local {
        return (p(0.0, 0.0), PriceSource::Local);
    }
    if let Some(l) = live {
        return (l, PriceSource::Live);
    }
    match table_price(model) {
        Some(t) => (t, PriceSource::Table),
        None => (DEFAULT_PRICE, PriceSource::Default),
    }
}

pub fn price_per_mtok(model: &str) -> (f64, f64) {
    let (pr, _) = resolve(model, None, None, false);
    (pr.input_per_mtok, pr.output_per_mtok)
}

/// Cache reads are billed at 10% of input, cache writes at 125% (Anthropic prompt caching).
/// OpenAI-compatible providers never report cache tokens here (cached input is billed as
/// normal input, which can only over-estimate).
pub fn cost_with(price: Price, usage: &LlmUsage) -> f64 {
    let input = usage.input_tokens as f64
        + usage.cache_read_tokens as f64 * 0.1
        + usage.cache_write_tokens as f64 * 1.25;
    (input * price.input_per_mtok + usage.output_tokens as f64 * price.output_per_mtok)
        / 1_000_000.0
}

pub fn cost_usd(model: &str, usage: &LlmUsage) -> f64 {
    cost_with(resolve(model, None, None, false).0, usage)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usage(i: u64, o: u64) -> LlmUsage {
        LlmUsage {
            input_tokens: i,
            output_tokens: o,
            ..Default::default()
        }
    }

    #[test]
    fn prices_known_models() {
        assert!((cost_usd("claude-sonnet-5-6", &usage(1_000_000, 1_000_000)) - 12.0).abs() < 1e-9);
        assert!((cost_usd("claude-haiku-5-5", &usage(1_000_000, 1_000_000)) - 0.6).abs() < 1e-9);
        assert!((cost_usd("claude-opus-5-6", &usage(500_000, 100_000)) - 4.0).abs() < 1e-9);
        assert!((cost_usd("claude-fable-5-2", &usage(1_000_000, 0)) - 8.0).abs() < 1e-9);
    }

    #[test]
    fn unknown_models_use_the_conservative_rate() {
        assert_eq!(price_per_mtok("modelo-nuevo"), (15.0, 75.0));
    }

    #[test]
    fn cache_tokens_are_priced() {
        let u = LlmUsage {
            cache_read_tokens: 1_000_000,
            cache_write_tokens: 1_000_000,
            ..Default::default()
        };
        assert!((cost_usd("claude-sonnet-5-6", &u) - 2.0 * 1.35).abs() < 1e-9);
    }
}
