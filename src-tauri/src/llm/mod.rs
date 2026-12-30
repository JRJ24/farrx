//! Provider-neutral LLM layer (S1).

pub mod anthropic;
pub mod pricing;
pub mod types;

use futures_util::future::BoxFuture;
use tokio_util::sync::CancellationToken;

pub use types::*;

/// Receives text deltas while the response streams.
pub type TextHandler<'a> = &'a (dyn Fn(&str) + Send + Sync);

/// The agent only talks to this trait; Anthropic is the first implementation.
pub trait LlmProvider: Send + Sync {
    fn id(&self) -> &str;

    /// Streams one assistant turn. Must return `LlmError::cancelled()` promptly
    /// when `cancel` fires, even in the middle of the stream.
    fn stream<'a>(
        &'a self,
        request: &'a LlmRequest,
        on_text: TextHandler<'a>,
        cancel: &'a CancellationToken,
    ) -> BoxFuture<'a, Result<LlmResponse, LlmError>>;
}
