//! Gemini (Google AI Studio, `generativelanguage.googleapis.com`): the
//! OpenAI-compatible surface takes `reasoning_effort`, but with Gemini's own
//! depth table instead of OpenAI's.
//!
//! - `max` does not exist: the deepest level is `high`, and `xhigh` is listed
//!   on `gemini-4-neon`, `gemini-4-hydrogen` and `gemini-helium` only;
//! - `minimal` returns `400 INVALID_ARGUMENT` on Gemini 4 models except
//!   `gemini-helium`;
//! - thinking can only be switched off on Gemini 2.5 (`reasoning_effort:
//!   "none"`). Gemini 3 and Gemini 4 cannot stop thinking, so "off" omits the
//!   field and the model's own default applies rather than sending a value it
//!   rejects.
//!
//! The catalogue picks the depth for a model it knows; the rules here are the
//! vendor's documented rejections, applied after it, so a model newer than
//! this build still sends a value Gemini accepts.

use super::{provider_named, ProviderAdapter, ThinkingRequest};

pub(crate) struct Gemini;

impl ProviderAdapter for Gemini {
    fn id(&self) -> &'static str {
        "gemini"
    }

    fn matches(&self, model: &str, base_url: &str) -> bool {
        provider_named(
            model,
            base_url,
            &["gemini"],
            &["generativelanguage", "ai.google.dev"],
        )
    }

    /// Fix the depth the catalogue chose where Gemini documents a rejection.
    fn shape_thinking(&self, fields: &mut ThinkingRequest, model: &str, _user_value: &str) {
        if let Some(effort) = fields.effort.clone() {
            fields.effort = gemini_effort(model, effort);
        }
    }
}

/// One depth Gemini accepts for `model`, or `None` when the vendor cannot
/// serve it at all and the request should omit `reasoning_effort` so the
/// model's own default applies.
fn gemini_effort(model: &str, effort: String) -> Option<String> {
    let model = model.trim().to_ascii_lowercase();
    let lowered = effort.trim().to_ascii_lowercase();
    match lowered.as_str() {
        // Gemini has no `max`; the deepest level is `high`.
        "max" => Some("high".to_string()),
        // "off" is a 2.5 switch only — Gemini 3/4 cannot stop thinking.
        "none" => (model.contains("gemini-2.5") || model.contains("gemini-2-5"))
            .then(|| "none".to_string()),
        // 400 INVALID_ARGUMENT on Gemini 4 models except gemini-helium.
        "minimal" if model.contains("gemini-4") && !model.contains("helium") => {
            Some("low".to_string())
        }
        // `xhigh` exists only on these three.
        "xhigh"
            if !(model.contains("helium")
                || model.contains("gemini-4-neon")
                || model.contains("gemini-4-hydrogen")) =>
        {
            Some("high".to_string())
        }
        _ => Some(effort),
    }
}

#[cfg(test)]
mod tests {
    use super::gemini_effort;

    /// The vendor table applied after the catalogue's choice: `minimal` is a
    /// 400 on Gemini 4 except `gemini-helium`, and `xhigh` exists on three
    /// models only.
    #[test]
    fn gemini_effort_fixes_the_depth_the_vendor_rejects() {
        let sent = |value: Option<String>| value.unwrap_or_default();

        assert_eq!(
            sent(gemini_effort("gemini-4-carbon", "minimal".into())),
            "low"
        );
        assert_eq!(
            sent(gemini_effort("gemini-4-helium", "minimal".into())),
            "minimal"
        );
        assert_eq!(
            sent(gemini_effort("gemini-3-flash", "minimal".into())),
            "minimal"
        );

        assert_eq!(sent(gemini_effort("gemini-3-pro", "xhigh".into())), "high");
        assert_eq!(
            sent(gemini_effort("gemini-4-neon", "xhigh".into())),
            "xhigh"
        );
        assert_eq!(
            sent(gemini_effort("gemini-4-hydrogen", "xhigh".into())),
            "xhigh"
        );
        assert_eq!(
            sent(gemini_effort("gemini-helium", "xhigh".into())),
            "xhigh"
        );

        assert_eq!(sent(gemini_effort("gemini-2.5-pro", "none".into())), "none");
        assert_eq!(gemini_effort("gemini-3-pro", "none".into()), None);

        assert_eq!(sent(gemini_effort("gemini-3-pro", "max".into())), "high");
        assert_eq!(sent(gemini_effort("gemini-3-pro", "high".into())), "high");
    }
}
