//! Qwen (DashScope): thinking is switched through `enable_thinking` in
//! addition to the catalogue-driven depth.

use super::{effort_level, provider_named, ProviderAdapter, ThinkingRequest};

pub(crate) struct Qwen;

impl ProviderAdapter for Qwen {
    fn id(&self) -> &'static str {
        "qwen"
    }

    fn matches(&self, model: &str, base_url: &str) -> bool {
        provider_named(
            model,
            base_url,
            &["qwen", "qvq", "qwq"],
            &["dashscope", "qianwenai", "aliyun"],
        )
    }

    fn shape_thinking(&self, fields: &mut ThinkingRequest, _model: &str, user_value: &str) {
        fields.enable_thinking = effort_level(user_value).map(|rank| rank != 0);
    }
}
