//! The language model: the trait the rest of the core uses, and the Claude implementation.

mod claude;
pub mod moderator;
pub mod request;
pub mod sse;

use futures_util::stream::BoxStream;
use serde_json::Value;

pub use claude::ClaudeClient;
pub use moderator::{ClaudeModerator, Moderator, ModeratorRequest};
pub use request::ChatRequest;

/// A finished reply.
#[derive(Clone, Debug, PartialEq)]
pub struct Completion {
    /// Content blocks to store and send back next time.
    pub content: Value,
    /// Visible text of the reply.
    pub text: String,
    pub stop_reason: String,
    /// Model that actually answered (differs from the requested one after a fallback).
    pub model: String,
    pub usage: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LlmEvent {
    /// More visible text, as it arrives.
    TextDelta(String),
    Done(Completion),
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum LlmError {
    #[error("No API key saved: run tools/set-key.sh or add one in Preferences.")]
    NoKey,
    #[error("The API key was rejected. Check it in Preferences.")]
    BadKey,
    #[error("Rate limited by the API; try again in a moment.")]
    RateLimited,
    #[error("Claude is overloaded right now; try again in a moment.")]
    Overloaded,
    #[error("Claude declined to answer this{}.", .category.as_deref().map(|c| format!(" ({c})")).unwrap_or_default())]
    Refused { category: Option<String> },
    #[error("Network problem: {0}")]
    Network(String),
    #[error("API error ({status}): {message}")]
    Api { status: u16, message: String },
}

impl LlmError {
    /// Whether retrying the same request later may work.
    pub fn retryable(&self) -> bool {
        !matches!(self, LlmError::NoKey | LlmError::BadKey | LlmError::Refused { .. })
    }
}

/// Streams a reply. Dropping the stream cancels the request.
pub trait LlmClient: Send + Sync {
    fn stream(&self, request: ChatRequest) -> BoxStream<'static, Result<LlmEvent, LlmError>>;
}
