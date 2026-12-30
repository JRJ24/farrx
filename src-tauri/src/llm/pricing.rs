//! USD per million tokens (input, output). Unknown models use the most expensive
//! rate so the spending limit stays conservative.

use super::types::LlmUsage;

const UNKNOWN: (f64, f64) = (8.0, 40.0);

pub fn price_per_mtok(model: &str) -> (f64, f64) {
    match model {
        "claude-fable-5-2" => (8.0, 40.0),
        "claude-opus-5-6" => (4.0, 20.0),
        "claude-sonnet-5-6" => (2.0, 10.0),
        "claude-haiku-5-5" => (0.10, 0.50),
        _ => UNKNOWN,
    }
}

/// Cache reads are billed at 10% of input, cache writes at 125% (Anthropic prompt caching).
pub fn cost_usd(model: &str, usage: &LlmUsage) -> f64 {
    let (pin, pout) = price_per_mtok(model);
    let input = usage.input_tokens as f64
        + usage.cache_read_tokens as f64 * 0.1
        + usage.cache_write_tokens as f64 * 1.25;
    (input * pin + usage.output_tokens as f64 * pout) / 1_000_000.0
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
        assert_eq!(price_per_mtok("modelo-nuevo"), (8.0, 40.0));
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
