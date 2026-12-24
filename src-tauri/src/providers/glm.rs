//! GLM (Z.ai / BigModel): thinking is switched with a `thinking` object and,
//! from GLM-5.2 on, graded with `reasoning_effort`.
//!
//! - `thinking: {"type": "enabled" | "disabled"}` is the switch. It exists from
//!   GLM-4.5 up. GLM-5.4, GLM-5.3 and GLM-5.3-Flash always think: `disabled`
//!   is an error there.
//! - `reasoning_effort` is supported only by GLM-5.2 and above. GLM-5.4 /
//!   GLM-5.3 / GLM-5.3-Flash accept only `low` / `high` / `max` — any other
//!   value is an error — while GLM-5.2 takes the whole enum (`none` /
//!   `minimal` stop thinking, `low` / `medium` map to `high`, `xhigh` maps to
//!   `max`). Below GLM-5.2 the field is not sent at all: the choice collapses
//!   to the switch alone.
//! - GLM documents `temperature` within `[0.0, 1.0]` and `top_p` within
//!   `[0.01, 1.0]`; the settings panel offers OpenAI's wider range, so the two
//!   are clamped here.
//!
//! GLM also asks for the thinking trace back on replayed assistant messages
//! (interleaved / preserved thinking), which the round already does for a
//! non-empty `reasoning_content` — no vendor guard is needed.
//!
//! The catalogue picks the depth for a model it knows; the rules here are the
//! vendor's documented rejections, applied after it, scoped to the generation
//! the model id names (so a model newer than this build still sends a value
//! GLM accepts).

use serde_json::{json, Value};

use super::{effort_level, provider_named, ProviderAdapter, ThinkingRequest};

pub(crate) struct Glm;

impl ProviderAdapter for Glm {
    fn id(&self) -> &'static str {
        "glm"
    }

    fn matches(&self, model: &str, base_url: &str) -> bool {
        provider_named(model, base_url, &["glm"], &["z.ai", "bigmodel", "zhipu"])
    }

    fn shape_thinking(&self, fields: &mut ThinkingRequest, model: &str, user_value: &str) {
        match glm_version(model) {
            // GLM-5.3 and later always think, and only low / high / max are
            // accepted by `reasoning_effort`.
            Some(version) if version >= (5, 3) => {
                fields.effort = fields.effort.clone().and_then(|effort| glm_effort(&effort));
            }
            // GLM-5.2 accepts the whole enum as it stands.
            Some(version) if version >= (5, 2) => {}
            // GLM-4.5 .. GLM-5.1 have no `reasoning_effort`: the choice
            // collapses to the `thinking` switch.
            Some(version) if version >= (4, 5) => {
                fields.effort = None;
                fields.thinking_enabled = effort_level(user_value).map(|rank| rank != 0);
            }
            // GLM-4 and older have neither control.
            Some(_) => {
                fields.effort = None;
            }
            // No generation in the id (an alias such as `glm-latest`): treat it
            // like the current generation.
            None => {
                fields.effort = fields.effort.clone().and_then(|effort| glm_effort(&effort));
            }
        }
    }

    /// GLM documents `temperature` within `[0.0, 1.0]` and `top_p` within
    /// `[0.01, 1.0]`; the settings panel goes up to 2 for `temperature`.
    fn shape_limits(&self, body: &mut Value) {
        if let Some(temperature) = body.get("temperature").and_then(Value::as_f64) {
            if temperature > 1.0 {
                body["temperature"] = json!(1.0);
            }
        }
        if let Some(top_p) = body.get("top_p").and_then(Value::as_f64) {
            if top_p < 0.01 {
                body["top_p"] = json!(0.01);
            }
        }
    }
}

/// One depth GLM-5.3 and later accept. Any other value is an error there, so
/// the other spellings map onto `low` / `high` / `max`; `none` (off) has no
/// level — thinking cannot be stopped on those models, so the field is omitted
/// and the model keeps its own default.
fn glm_effort(effort: &str) -> Option<String> {
    match effort.trim().to_ascii_lowercase().as_str() {
        "low" | "minimal" => Some("low".to_string()),
        "medium" | "high" => Some("high".to_string()),
        "xhigh" | "max" => Some("max".to_string()),
        _ => None,
    }
}

/// The generation a GLM model id names: `glm-5.4` → (5, 4), `z-ai/glm-5` →
/// (5, 0), `glm-4.6v` → (4, 6). `None` when the id carries no number
/// (`glm-latest`).
fn glm_version(model: &str) -> Option<(u32, u32)> {
    let id = model.trim().to_ascii_lowercase();
    let rest = id.split_once("glm")?.1;
    let rest = rest.trim_start_matches(['-', '_', ' ', '.', '/']);
    let number: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let mut parts = number.split('.');
    let major: u32 = parts.next().filter(|part| !part.is_empty())?.parse().ok()?;
    let minor: u32 = parts.next().and_then(|part| part.parse().ok()).unwrap_or(0);
    Some((major, minor))
}

#[cfg(test)]
mod tests {
    use super::{glm_effort, glm_version};

    /// The generation read from the model id, covering the id shapes the
    /// catalogue and the gateways use.
    #[test]
    fn the_generation_is_read_from_the_model_id() {
        assert_eq!(glm_version("glm-5.4"), Some((5, 4)));
        assert_eq!(glm_version("z-ai/glm-5.3-flashx"), Some((5, 3)));
        assert_eq!(glm_version("z-ai/GLM-4.6V"), Some((4, 6)));
        assert_eq!(glm_version("glm-5"), Some((5, 0)));
        assert_eq!(glm_version("glm-5v-turbo"), Some((5, 0)));
        assert_eq!(glm_version("glm-4.5-air"), Some((4, 5)));
        assert_eq!(glm_version("glm-latest"), None);
        assert_eq!(glm_version("glm-flash-latest"), None);
    }

    /// The vendor's alias table for GLM-5.3 and later: only `low` / `high` /
    /// `max` exist; `none` cannot stop thinking and is omitted.
    #[test]
    fn the_modern_depths_map_onto_low_high_max() {
        assert_eq!(glm_effort("low").as_deref(), Some("low"));
        assert_eq!(glm_effort("minimal").as_deref(), Some("low"));
        assert_eq!(glm_effort("medium").as_deref(), Some("high"));
        assert_eq!(glm_effort("high").as_deref(), Some("high"));
        assert_eq!(glm_effort("xhigh").as_deref(), Some("max"));
        assert_eq!(glm_effort("max").as_deref(), Some("max"));
        assert_eq!(glm_effort("none"), None);
        assert_eq!(glm_effort("nonsense"), None);
    }
}
