//! DeepSeek: its thinking mode rejects a replayed assistant message that omits
//! `reasoning_content` —
//! `400 invalid_request_error: The "reasoning_content" in the thinking mode
//! must be passed back to the API` — so every request routed here gets the
//! pass-through normalization (`needs_reasoning_passthrough`).
//!
//! The adapter names the vendor in the registry so the request is routed and
//! an explicit adapter override can select it.

use crate::AppConfig;

use super::{provider_named, ProviderAdapter};

pub(crate) struct DeepSeek;

impl ProviderAdapter for DeepSeek {
    fn id(&self) -> &'static str {
        "deepseek"
    }

    fn matches(&self, model: &str, base_url: &str) -> bool {
        provider_named(model, base_url, &["deepseek"], &["deepseek"])
    }

    /// Every request this adapter owns gets the normalization: routed here by
    /// model id, endpoint host, or an explicit adapter override.
    fn needs_reasoning_passthrough(&self, _config: &AppConfig, _model: &str) -> bool {
        true
    }
}
