//! Kimi (Moonshot): thinking models reject `temperature` and require a large
//! `max_tokens`.

use serde_json::{json, Value};

use super::{provider_named, ProviderAdapter};

/// Minimum `max_tokens` Kimi's thinking models require.
const KIMI_MIN_MAX_TOKENS: u32 = 16_000;

pub(crate) struct Kimi;

impl ProviderAdapter for Kimi {
    fn id(&self) -> &'static str {
        "kimi"
    }

    fn matches(&self, model: &str, base_url: &str) -> bool {
        provider_named(model, base_url, &["kimi", "moonshot"], &["moonshot", "kimi"])
    }

    fn shape_limits(&self, body: &mut Value) {
        let has_limit = ["max_tokens", "max_completion_tokens"]
            .iter()
            .any(|key| body.get(key).is_some());
        if !has_limit {
            body["max_tokens"] = json!(KIMI_MIN_MAX_TOKENS);
        }
        if let Some(map) = body.as_object_mut() {
            map.remove("temperature");
        }
    }
}
