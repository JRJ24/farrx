//! Provider-neutral LLM layer (S1, S28). The agent only talks to `LlmProvider`;
//! Anthropic, any OpenAI-compatible API and the settings-driven router implement it.

pub mod anthropic;
pub mod capabilities;
pub mod configured;
pub mod openai;
pub mod presets;
pub mod pricing;
pub mod types;

#[cfg(test)]
pub mod testing;
#[cfg(test)]
mod tests;

use futures_util::future::BoxFuture;
use tokio_util::sync::CancellationToken;

pub use types::*;

use pricing::{Price, PriceSource};

/// Receives text deltas while the response streams.
pub type TextHandler<'a> = &'a (dyn Fn(&str) + Send + Sync);

/// The agent only talks to this trait.
pub trait LlmProvider: Send + Sync {
    fn id(&self) -> &str;

    /// Human name of the backend the next request goes to (egress notices, errors).
    fn label(&self) -> String {
        self.id().to_string()
    }

    /// True when requests never leave this PC (Ollama, LM Studio, localhost).
    fn is_local(&self) -> bool {
        false
    }

    /// Price per million tokens and where it came from. `user` is the user's own price
    /// for this model and wins over everything. Unknown models get the conservative default.
    fn price(&self, model: &str, user: Option<Price>) -> (Price, PriceSource) {
        pricing::resolve(model, user, None, self.is_local())
    }

    /// Whether `model` accepts images: `None` when unknown (images are still sent).
    fn supports_images(&self, _model: &str) -> Option<bool> {
        None
    }

    /// Streams one assistant turn. Must return `LlmError::cancelled()` promptly
    /// when `cancel` fires, even in the middle of the stream.
    fn stream<'a>(
        &'a self,
        request: &'a LlmRequest,
        on_text: TextHandler<'a>,
        cancel: &'a CancellationToken,
    ) -> BoxFuture<'a, Result<LlmResponse, LlmError>>;
}
