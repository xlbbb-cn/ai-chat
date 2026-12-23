//! The default OpenAI-compatible provider: plain Chat Completions semantics,
//! no vendor-specific fields. Everything the shared trait does not override is
//! this file's behaviour, and it is what an unknown model or endpoint gets.

use super::ProviderAdapter;

pub(crate) struct OpenAi;

impl ProviderAdapter for OpenAi {
    fn id(&self) -> &'static str {
        "openai"
    }

    /// The default adapter never claims a request by name: it is the fallback
    /// `resolve` returns when no vendor adapter matched.
    fn matches(&self, _model: &str, _base_url: &str) -> bool {
        false
    }
}
