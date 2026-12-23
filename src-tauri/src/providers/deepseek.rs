//! DeepSeek: its thinking mode rejects a replayed assistant message that omits
//! `reasoning_content`.
//!
//! The pass-through guard itself is the trait default
//! (`needs_reasoning_passthrough`), because it also answers to the manual
//! `ds_format` switch and to catalogue vendor metadata; this adapter names the
//! vendor in the registry so the request is routed and an explicit override can
//! select it.

use super::{provider_named, ProviderAdapter};

pub(crate) struct DeepSeek;

impl ProviderAdapter for DeepSeek {
    fn id(&self) -> &'static str {
        "deepseek"
    }

    fn matches(&self, model: &str, base_url: &str) -> bool {
        provider_named(model, base_url, &["deepseek"], &["deepseek"])
    }
}
