//! MiniMax (`api.minimax.io`): its thinking models (`MiniMax-M4`,
//! `MiniMax-M3.1-Flash`) take `reasoning_effort` from `low` to `max` and
//! default to `max`, and `MiniMax-M3` ignores the field altogether — but
//! thinking cannot be stopped: `reasoning_effort: "none"` is a 400 ("requires
//! adaptive thinking") on its official models. "off" therefore omits the
//! field and the model's own default applies.
//!
//! The third-party `DeepSeek-Flash` served on the same endpoint does accept
//! `none`, so the rule is scoped to MiniMax's own model ids.
//!
//! MiniMax's replay rule (append the complete assistant message, thinking
//! `reasoning_content` included, so the reasoning chain survives tool rounds)
//! needs no vendor guard here: the round already puts a non-empty
//! `reasoning_content` back on the assistant message it replays.

use super::{provider_named, ProviderAdapter, ThinkingRequest};

pub(crate) struct MiniMax;

impl ProviderAdapter for MiniMax {
    fn id(&self) -> &'static str {
        "minimax"
    }

    fn matches(&self, model: &str, base_url: &str) -> bool {
        provider_named(
            model,
            base_url,
            &["minimax", "abab"],
            &["minimax.io", "minimaxi.com", "minimax.chat"],
        )
    }

    /// MiniMax's own thinking models reject `none`: omit the field instead.
    fn shape_thinking(&self, fields: &mut ThinkingRequest, model: &str, _user_value: &str) {
        let is_none = fields
            .effort
            .as_deref()
            .map(|effort| effort.trim().eq_ignore_ascii_case("none"))
            .unwrap_or(false);
        if is_none && is_minimax_model(model) {
            fields.effort = None;
        }
    }
}

/// Is this a MiniMax model id (`MiniMax-M4`, `minimax-m4`, `abab6.5s`)?
pub(crate) fn is_minimax_model(model: &str) -> bool {
    let id = model.trim().to_ascii_lowercase();
    id.contains("minimax") || id.contains("abab")
}
