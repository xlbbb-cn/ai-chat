//! Model-provider compatibility layer.
//!
//! The app talks to every vendor over one OpenAI-compatible surface, but each
//! vendor bends that contract in its own places: Qwen switches thinking with
//! `enable_thinking`, GLM switches it with a `thinking` object and serves only
//! `low` / `high` / `max` from GLM-5.3 on, Kimi's thinking models reject
//! `temperature` and require a large `max_tokens`, DeepSeek's thinking mode
//! rejects a replayed assistant message without `reasoning_content`, Gemini
//! and MiniMax reject depths they do not serve (`none` cannot stop a Gemini
//! 3/4 or a MiniMax thinking model, and Gemini has no `max`), and providers
//! disagree on which `reasoning_effort` depths exist.
//!
//! Every one of those differences used to be an `if is_qwen(...)` branch inside
//! `llm_client`. Here each vendor is an adapter behind [`ProviderAdapter`] and
//! [`resolve`] picks the adapter for a request from its model id and endpoint
//! host. Call sites ask the adapter — request URL, thinking fields, request
//! limits, reasoning pass-through, message cleanup, `/models` context window —
//! instead of knowing vendor names themselves.
//!
//! The depth adaptation stays catalogue-driven: what a model accepts is read
//! from the embedded [`model_metadata`] catalogue this layer owns and falls
//! back to, not from the vendor, so a model newer than this build still works.

pub(crate) mod deepseek;
pub(crate) mod gemini;
pub(crate) mod glm;
pub(crate) mod kimi;
pub(crate) mod minimax;
pub mod model_metadata;
pub(crate) mod openai;
pub(crate) mod qwen;

use serde_json::{json, Value};

use crate::AppConfig;

/// What one request says about thinking.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct ThinkingRequest {
    /// Value for `reasoning_effort`; `None` omits the field.
    pub(crate) effort: Option<String>,
    /// Value for Qwen's `enable_thinking`; `None` omits the field.
    pub(crate) enable_thinking: Option<bool>,
    /// Value for GLM's `thinking` object (`{"type": "enabled" | "disabled"}`);
    /// `None` omits the object.
    pub(crate) thinking_enabled: Option<bool>,
}

/// Everything an adapter needs to shape one request.
pub struct RequestContext<'a> {
    pub config: &'a AppConfig,
    pub model: &'a str,
    /// No adapter reads this yet: they take the endpoint as an explicit
    /// `base_url` argument (`matches` / `chat_completions_url` / `models_url`).
    /// Kept as the hook for an adapter that has to inspect the endpoint host
    /// while shaping a request.
    #[allow(dead_code)]
    pub base_url: &'a str,
}

/// One vendor's half of the OpenAI-compatible contract.
///
/// Every method carries the plain OpenAI-compatible behaviour as its default,
/// so an adapter overrides only the fields its vendor actually changes.
pub trait ProviderAdapter: Send + Sync {
    /// Stable id, also the value a per-model override names.
    fn id(&self) -> &'static str;

    /// Does this adapter own the request? The model id is checked first and
    /// the endpoint host second, case-insensitively — aggregators prefix the
    /// vendor (`qwen/qwen4-max`) and append date stamps.
    fn matches(&self, model: &str, base_url: &str) -> bool;

    /// `{base}/chat/completions` for this endpoint.
    fn chat_completions_url(&self, base_url: &str) -> String {
        format!("{}/chat/completions", base_url.trim().trim_end_matches('/'))
    }

    /// `{base}/models` for this endpoint.
    fn models_url(&self, base_url: &str) -> String {
        format!("{}/models", base_url.trim().trim_end_matches('/'))
    }

    /// The vendor's own half of the thinking fields: Qwen's `enable_thinking`,
    /// GLM's `thinking` switch and depth table, Gemini's own depth table and
    /// MiniMax's refusal of `none`. Runs after the catalogue has picked a
    /// depth; `model` is the id the request is sent with, so a rule can be
    /// scoped to one model family.
    fn shape_thinking(&self, _fields: &mut ThinkingRequest, _model: &str, _user_value: &str) {}

    /// Put the thinking configuration and the replayed messages for one request
    /// onto the wire and apply the vendor's documented request limits.
    ///
    /// Returns the effort actually sent (`None` when the field is omitted), so
    /// a status badge can show the adapted level rather than the user's raw
    /// choice.
    fn shape_request(&self, body: &mut Value, ctx: &RequestContext<'_>) -> Option<String> {
        self.shape_messages(body, ctx);
        if let Some(user_value) = resolve_reasoning_effort(ctx.config, ctx.model) {
            let thinking = thinking_request(self, ctx.model, user_value);
            if let Some(effort) = thinking.effort {
                body["reasoning_effort"] = json!(effort);
            }
            if let Some(enabled) = thinking.enable_thinking {
                body["enable_thinking"] = json!(enabled);
            }
            if let Some(enabled) = thinking.thinking_enabled {
                body["thinking"] = json!({ "type": if enabled { "enabled" } else { "disabled" } });
            }
        }
        self.shape_limits(body);
        resolve_reasoning_effort(ctx.config, ctx.model)
            .and_then(|value| thinking_request(self, ctx.model, value).effort)
    }

    /// Request limits the vendor documents beyond the OpenAI schema.
    fn shape_limits(&self, _body: &mut Value) {}

    /// Normalize the replayed message list for this vendor before a request
    /// goes out.
    ///
    /// DeepSeek's thinking mode rejects a replayed assistant message that omits
    /// `reasoning_content` (`needs_reasoning_passthrough`), so the adapter that
    /// needs the field fills it in here (empty string when the original trace
    /// is unavailable; existing traces stay untouched). Other vendors replay
    /// the messages as built.
    fn shape_messages(&self, body: &mut Value, ctx: &RequestContext<'_>) {
        if self.needs_reasoning_passthrough(ctx.config, ctx.model) {
            ensure_reasoning_passthrough(body);
        }
    }

    /// Must every replayed assistant message carry `reasoning_content`?
    ///
    /// A vendor whose thinking mode rejects a replayed assistant message that
    /// omits the field says so here (the DeepSeek adapter does). The default
    /// checks the model id and catalogue vendor as a fallback, so a DeepSeek
    /// model served under an OpenAI-compatible adapter (or under a renamed id
    /// `resolve` cannot recognise) still gets the pass-through.
    fn needs_reasoning_passthrough(&self, config: &AppConfig, model: &str) -> bool {
        model.to_ascii_lowercase().contains("deepseek") || vendor_is_deepseek(config, model)
    }

    /// Clean the message list the way this provider requires before a request.
    ///
    /// The strict variant validates the exact shape DashScope enforces
    /// (responses adjacent to their assistant, one per id) and is a no-op on
    /// the sequences the chat loop builds, so it is the default for every
    /// provider.
    fn sanitize_tool_pairs(&self, messages: &mut Vec<Value>) {
        crate::llm_client::sanitize_tool_pairs_strict(messages);
    }

    /// Context window advertised for one `/models` entry.
    fn context_length(&self, entry: &Value) -> Option<u64> {
        extract_context_length(entry)
    }
}

/// Every adapter, in match order; the OpenAI-compatible default sits last and
/// matches nothing, so it is the fallback [`resolve`] returns.
static ADAPTERS: &[&dyn ProviderAdapter] = &[
    &qwen::Qwen,
    &kimi::Kimi,
    &deepseek::DeepSeek,
    &minimax::MiniMax,
    &gemini::Gemini,
    &glm::Glm,
    &openai::OpenAi,
];

/// Ids of every registered adapter, in match order (the OpenAI-compatible
/// default included). The Settings panel reads them over IPC for its per-model
/// override dropdown, so a new adapter shows up without a frontend change.
pub fn adapter_ids() -> Vec<String> {
    ADAPTERS.iter().map(|adapter| adapter.id().to_string()).collect()
}

/// Resolve the adapter for one request: an explicit override wins, then the
/// ordered registry, then the default OpenAI-compatible behaviour.
pub fn resolve(
    model: &str,
    base_url: &str,
    override_id: Option<&str>,
) -> &'static dyn ProviderAdapter {
    if let Some(id) = override_id.map(str::trim).filter(|id| !id.is_empty()) {
        if let Some(adapter) = ADAPTERS
            .iter()
            .find(|adapter| adapter.id().eq_ignore_ascii_case(id))
        {
            return *adapter;
        }
    }
    ADAPTERS
        .iter()
        .find(|adapter| adapter.matches(model, base_url))
        .copied()
        .unwrap_or(&openai::OpenAi)
}

/// The per-model provider override, when the user configured one.
pub fn provider_override<'a>(config: &'a AppConfig, model: &str) -> Option<&'a str> {
    config
        .model_providers
        .get(model)
        .map(String::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty())
}

/// Adapt the thinking configuration for one request and put it on the wire.
///
/// Thin wrapper over [`ProviderAdapter::shape_request`] that resolves the
/// adapter itself — the call sites that build a request body (chat round,
/// sub-agent round, evolution maintenance) call this.
pub(crate) fn apply_reasoning_config(
    req_body: &mut Value,
    config: &AppConfig,
    model: &str,
    base_url: &str,
) -> Option<String> {
    let provider = resolve(model, base_url, provider_override(config, model));
    provider.shape_request(
        req_body,
        &RequestContext {
            config,
            model,
            base_url,
        },
    )
}

/// Normalize the replayed message list of one request body through the adapter
/// the model and endpoint resolve to (see [`ProviderAdapter::shape_messages`]).
///
/// The builders that call [`apply_reasoning_config`] or
/// [`ProviderAdapter::shape_request`] get this inside the request shaping; the
/// planner supervisor builds its body without the thinking fields and calls it
/// here instead.
pub(crate) fn apply_message_shaping(
    req_body: &mut Value,
    config: &AppConfig,
    model: &str,
    base_url: &str,
) {
    let provider = resolve(model, base_url, provider_override(config, model));
    provider.shape_messages(
        req_body,
        &RequestContext {
            config,
            model,
            base_url,
        },
    );
}

// ─── Reasoning effort ────────────────────────────────────────────────────────

/// Reasoning-effort values a user may choose, in canonical spelling.
///
/// The value is adapted per provider by [`adapt_to_catalog`] before it reaches
/// the wire: providers disagree on which levels exist (GLM 5.4/5.3 and Kimi K3
/// accept only `low`/`high`/`max`, MiniMax rejects `none`), so the user's
/// choice is validated once here and mapped there.
pub(crate) const REASONING_EFFORTS: [&str; 7] = [
    "off",
    "minimal",
    "low",
    "medium",
    "high",
    "xhigh",
    "max",
];

/// Resolve the reasoning effort ("thinking depth") chosen for one model.
///
/// Resolution order:
/// 1. the per-model value chosen in the chat toolbar (`model_reasoning_effort`,
///    stored keyed by model id);
/// 2. the legacy global `model_settings.reasoning_effort`;
/// 3. `None` — nothing is sent, so the provider applies its own default.
///
/// The result is the user's choice in canonical spelling (`off`, `low`,
/// `medium`, `high`, `max`; `minimal` and `xhigh` are accepted from older
/// configuration files), NOT yet adapted to the provider.
pub(crate) fn resolve_reasoning_effort(
    config: &AppConfig,
    model: &str,
) -> Option<&'static str> {
    let candidate = config
        .model_reasoning_effort
        .get(model)
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
        .or_else(|| {
            let global = config.model_settings.reasoning_effort.trim();
            (!global.is_empty()).then_some(global)
        })?;

    REASONING_EFFORTS
        .iter()
        .find(|effort| effort.eq_ignore_ascii_case(candidate))
        .copied()
}

/// The vendor-name predicate every adapter's `matches` is built on: the model
/// id first, the endpoint host second, case-insensitively, because aggregators
/// prefix the vendor (`qwen/qwen4-max`) and append date stamps.
pub(crate) fn provider_named(
    model: &str,
    base_url: &str,
    names: &[&str],
    hosts: &[&str],
) -> bool {
    let model = model.trim().to_ascii_lowercase();
    if names.iter().any(|name| model.contains(name)) {
        return true;
    }
    let host = base_url.trim().to_ascii_lowercase();
    hosts.iter().any(|fragment| host.contains(fragment))
}

/// Rank of one depth on the user's scale: `off` 0, `minimal`/`low` 1,
/// `medium` 2, `high` 3, `xhigh`/`max` 4.
pub(crate) fn effort_level(user_value: &str) -> Option<usize> {
    match user_value.trim().to_ascii_lowercase().as_str() {
        "off" | "none" | "disabled" => Some(0),
        "minimal" | "low" => Some(1),
        "medium" => Some(2),
        "high" => Some(3),
        "xhigh" | "max" => Some(4),
        _ => None,
    }
}

/// The depths a catalogue entry lists, on the same scale as `effort_level`,
/// lowest first. A depth this build has no rank for is ignored rather than
/// guessed at.
fn catalog_levels(efforts: &[String]) -> Vec<(usize, &'static str)> {
    let mut levels: Vec<(usize, &'static str)> = efforts
        .iter()
        .filter_map(|effort| {
            let spelled: &'static str = match effort.trim().to_ascii_lowercase().as_str() {
                "none" => "none",
                "low" => "low",
                "minimal" => "minimal",
                "medium" => "medium",
                "high" => "high",
                "xhigh" => "xhigh",
                "max" => "max",
                _ => return None,
            };
            Some((effort_level(spelled)?, spelled))
        })
        .collect();
    levels.sort();
    levels.dedup();
    levels
}

/// Adapt the user's choice to the depths one catalogue entry lists.
///
/// The choice is sent as it is whenever the entry lists it. When it is not,
/// the nearest depth is chosen, and the direction follows how the providers
/// document their aliases: a missing `medium` is served by `high` (DeepSeek,
/// GLM, Kimi and Qwen4-Max all define `medium` as `high`), a missing `max`
/// by the highest depth listed, and a missing `low` by the lowest one.
/// "off" is served by `none`, and only when the entry lists it.
///
/// `None` means the entry cannot serve this choice at all.
pub(crate) fn adapt_to_catalog(efforts: &[String], user_value: &str) -> Option<&'static str> {
    let level = effort_level(user_value)?;
    let levels = catalog_levels(efforts);

    if level == 0 {
        let is_none = |(_, spelled): &(usize, &'static str)| *spelled == "none";
        return levels.iter().any(is_none).then_some("none");
    }
    // Sent as it stands whenever the entry lists the chosen spelling. The two
    // spellings of one rank are not interchangeable: a model that lists both
    // `low` and `minimal` must get the one the user chose.
    let spelled = user_value.trim().to_ascii_lowercase();
    if let Some((_, value)) = levels.iter().find(|(_, value)| *value == spelled) {
        return Some(*value);
    }
    if let Some((_, value)) = levels.iter().find(|(rank, _)| *rank == level) {
        return Some(*value);
    }
    // From here on the choice is a depth, never the switch: "none" is not a
    // candidate, or a missing low would turn thinking off.
    let depths: Vec<(usize, &'static str)> =
        levels.into_iter().filter(|(_, spelled)| *spelled != "none").collect();
    match level {
        1 => depths.first().map(|(_, value)| *value),
        // medium is documented as an alias of high.
        2 => depths
            .iter()
            .find(|(rank, _)| *rank >= 3)
            .or_else(|| depths.last())
            .map(|(_, value)| *value),
        _ => depths.last().map(|(_, value)| *value),
    }
}

/// The thinking fields for one request, given the user's choice.
///
/// The catalogue is the only source of what a model accepts:
///
/// - a model it does not know gets the choice as it stands, so a new model
///   works before the catalogue is regenerated;
/// - a model that cannot stop thinking (`reasoning_mandatory`) is never asked
///   to: "off" sends nothing and the provider's own default applies;
/// - a model switched by a toggle alone (`reasoning_mode == "toggle"`) gets no
///   depth, only the switch.
pub(crate) fn thinking_request(
    adapter: &(impl ProviderAdapter + ?Sized),
    model: &str,
    user_value: &str,
) -> ThinkingRequest {
    let level = effort_level(user_value);
    let entry = model_metadata::find(model);
    let mut out = ThinkingRequest::default();

    let off = level == Some(0);
    match entry {
        Some(entry) if entry.reasoning_mandatory && off => {}
        Some(entry) if entry.reasoning_mode == "toggle" => {}
        Some(entry) => {
            out.effort = adapt_to_catalog(&entry.reasoning_efforts, user_value).map(String::from);
        }
        None => {
            out.effort = level.map(|rank| {
                ["none", "low", "medium", "high", "max"][rank].to_string()
            });
        }
    }
    adapter.shape_thinking(&mut out, model, user_value);
    out
}

// ─── DeepSeek-format (`reasoning_content` pass-through) ──────────────────────

/// Does the catalogue's vendor field name DeepSeek for this model? A gateway
/// can expose a DeepSeek model under a renamed id.
fn vendor_is_deepseek(config: &AppConfig, model: &str) -> bool {
    config
        .model_metadata
        .get(model)
        .map(|meta| meta.vendor.to_ascii_lowercase().contains("deepseek"))
        .unwrap_or(false)
}

/// Thinking-mode DeepSeek-family APIs reject assistant messages that come back
/// without their `reasoning_content`:
/// `400 invalid_request_error: The "reasoning_content" in the thinking mode
/// must be passed back to the API` — typically on tool-call continuation
/// rounds where the model produced no new reasoning, or when history is
/// replayed without the trace. Every assistant message is guaranteed to carry
/// the field (empty string when the original trace is unavailable); existing
/// traces are always preserved unmodified.
///
/// Runs only through [`ProviderAdapter::shape_messages`], which asks
/// [`ProviderAdapter::needs_reasoning_passthrough`] — the vendor decides, so
/// there is no request flag or user setting.
pub(crate) fn ensure_reasoning_passthrough(req_body: &mut Value) {
    let Some(messages) = req_body.get_mut("messages").and_then(|m| m.as_array_mut()) else {
        return;
    };
    for msg in messages {
        if msg.get("role").and_then(|v| v.as_str()) == Some("assistant")
            && !message_has_reasoning(msg)
        {
            msg["reasoning_content"] = json!("");
        }
    }
}

/// Does this message carry a non-empty `reasoning_content`?
pub(crate) fn message_has_reasoning(msg: &Value) -> bool {
    msg.get("reasoning_content")
        .and_then(|v| v.as_str())
        .map(|s| !s.is_empty())
        .unwrap_or(false)
}

// ─── Model listing ───────────────────────────────────────────────────────────

/// Context window advertised by one `/models` entry.
///
/// Relays name the field differently; the first present wins. `top_provider`
/// is the OpenRouter shape.
pub(crate) fn extract_context_length(model: &Value) -> Option<u64> {
    const KEYS: [&str; 4] = [
        "context_length",
        "context_window",
        "max_model_len",
        "max_context_length",
    ];
    let parse = |v: &Value| -> Option<u64> {
        let n = v.as_u64().or_else(|| v.as_str()?.parse().ok())?;
        (n > 0).then_some(n)
    };
    for key in KEYS {
        if let Some(v) = model.get(key).and_then(parse) {
            return Some(v);
        }
    }
    model
        .get("top_provider")
        .and_then(|tp| tp.get("context_length"))
        .and_then(parse)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_prefers_the_override_then_the_registry_then_the_default() {
        assert_eq!(resolve("qwen4-max", "", None).id(), "qwen");
        assert_eq!(resolve("kimi-k3.1-pro", "", None).id(), "kimi");
        assert_eq!(resolve("deepseek-v4-pro", "", None).id(), "deepseek");
        assert_eq!(resolve("gemini-3.1-pro-preview", "", None).id(), "gemini");
        assert_eq!(resolve("MiniMax-M4", "", None).id(), "minimax");
        assert_eq!(resolve("glm-5.4", "", None).id(), "glm");
        assert_eq!(resolve("z-ai/glm-5.3-flash", "", None).id(), "glm");
        assert_eq!(resolve("gpt-4o-mini", "https://api.openai.com/v1", None).id(), "openai");
        // The endpoint host recognises a vendor served under another model id.
        assert_eq!(
            resolve("m", "https://dashscope.aliyuncs.com/compatible-mode/v1", None).id(),
            "qwen"
        );
        assert_eq!(
            resolve("m", "https://generativelanguage.googleapis.com/v1beta/openai", None).id(),
            "gemini"
        );
        assert_eq!(resolve("m", "https://api.minimax.io/v1", None).id(), "minimax");
        assert_eq!(
            resolve("m", "https://api.z.ai/api/paas/v4", None).id(),
            "glm"
        );
        assert_eq!(
            resolve("m", "https://open.bigmodel.cn/api/paas/v4", None).id(),
            "glm"
        );
        // The model id wins over the host: `DeepSeek-Flash` is served on the
        // MiniMax endpoint but keeps its own vendor rules.
        assert_eq!(
            resolve("DeepSeek-Flash", "https://api.minimax.io/v1", None).id(),
            "deepseek"
        );
        // An explicit override wins over what the model id says.
        assert_eq!(resolve("qwen4-max", "", Some("openai")).id(), "openai");
        assert_eq!(resolve("gpt-4o-mini", "", Some("kimi")).id(), "kimi");
        assert_eq!(resolve("gemini-3.1-pro-preview", "", Some("openai")).id(), "openai");
        assert_eq!(resolve("MiniMax-M4", "", Some("gemini")).id(), "gemini");
        assert_eq!(resolve("glm-5.4", "", Some("openai")).id(), "openai");
        assert_eq!(resolve("gpt-4o-mini", "", Some("glm")).id(), "glm");
        // An unknown override id is ignored rather than failing the request.
        assert_eq!(resolve("qwen4-max", "", Some("no-such-provider")).id(), "qwen");
    }

    #[test]
    fn adapter_ids_lists_every_registered_adapter_once() {
        let ids = adapter_ids();
        assert_eq!(ids.len(), ADAPTERS.len());
        for (id, adapter) in ids.iter().zip(ADAPTERS) {
            assert_eq!(id.as_str(), adapter.id());
        }
        let mut unique = ids.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), ids.len(), "adapter ids must be unique");
        assert!(ids.contains(&"openai".to_string()));
    }

    #[test]
    fn urls_join_the_base_without_doubling_the_slash() {
        for provider in ADAPTERS {
            assert_eq!(
                provider.chat_completions_url("https://example.test/v1/"),
                "https://example.test/v1/chat/completions"
            );
            assert_eq!(
                provider.chat_completions_url("https://example.test/v1"),
                "https://example.test/v1/chat/completions"
            );
            assert_eq!(
                provider.models_url("https://example.test/v1/"),
                "https://example.test/v1/models"
            );
        }
    }

    /// Gemini's documented effort table: no `max`, `none` only switches
    /// thinking off on 2.5, `minimal` is a 400 on Gemini 4 except
    /// `gemini-helium`, and `xhigh` exists on three models only.
    #[test]
    fn gemini_depths_follow_its_documented_table() {
        // A depth the catalogue lists is sent as it stands.
        assert_eq!(
            thinking_request(&*crate::providers::resolve("gemini-3.1-pro-preview", "", None), "gemini-3.1-pro-preview", "medium")
                .effort
                .as_deref(),
            Some("medium")
        );
        // Gemini 3 lists `none` in the catalogue but cannot stop thinking:
        // the field is omitted instead of sending a value it rejects.
        assert_eq!(
            thinking_request(&*crate::providers::resolve("gemini-3-flash-preview", "", None), "gemini-3-flash-preview", "off").effort,
            None
        );
        // "off" is a real switch on Gemini 2.5.
        assert_eq!(
            thinking_request(&*crate::providers::resolve("gemini-2.5-custom", "", None), "gemini-2.5-custom", "off")
                .effort
                .as_deref(),
            Some("none")
        );
        // A model the catalogue does not know still gets a value Gemini
        // accepts: `max` becomes `high`, `minimal` on Gemini 4 becomes `low`.
        assert_eq!(
            thinking_request(&*crate::providers::resolve("gemini-9-unknown", "", None), "gemini-9-unknown", "max")
                .effort
                .as_deref(),
            Some("high")
        );
        assert_eq!(
            thinking_request(&*crate::providers::resolve("gemini-4-unknown", "", None), "gemini-4-unknown", "minimal")
                .effort
                .as_deref(),
            Some("low")
        );
        // An unknown model's `xhigh` arrives as the top rank (`max`), which
        // Gemini serves as `high`; `xhigh` itself comes from a catalogue entry
        // and the `minimal` / `xhigh` vendor rules are covered in the adapter's
        // own test.
        assert_eq!(
            thinking_request(&*crate::providers::resolve("gemini-9-unknown", "", None), "gemini-9-unknown", "xhigh")
                .effort
                .as_deref(),
            Some("high")
        );
    }

    /// MiniMax's documented effort table: five depths on M4, `none` is a 400
    /// on its thinking models, and M3 ignores the field.
    #[test]
    fn minimax_depths_follow_its_documented_table() {
        assert_eq!(
            thinking_request(&*crate::providers::resolve("MiniMax-M4", "", None), "MiniMax-M4", "max").effort.as_deref(),
            Some("max")
        );
        // Thinking cannot be stopped: "off" omits the field.
        assert_eq!(thinking_request(&*crate::providers::resolve("MiniMax-M4", "", None), "MiniMax-M4", "off").effort, None);
        // A MiniMax model the catalogue does not know never gets `none`.
        assert_eq!(thinking_request(&*crate::providers::resolve("MiniMax-M9", "", None), "MiniMax-M9", "off").effort, None);
        // M3 is toggle-only: no depth whatever is chosen.
        assert_eq!(thinking_request(&*crate::providers::resolve("minimax-m3", "", None), "minimax-m3", "high").effort, None);
        // DeepSeek-Flash on the same endpoint keeps its own `none`.
        assert_eq!(
            thinking_request(&*crate::providers::resolve("DeepSeek-Flash", "https://api.minimax.io/v1", None), "DeepSeek-Flash", "off")
                .effort
                .as_deref(),
            Some("none")
        );
    }

    /// GLM's documented controls: GLM-5.3 and later always think and accept
    /// only `low` / `high` / `max`, GLM-5.2 takes the whole enum, and before
    /// 5.2 there is no `reasoning_effort` — the `thinking` switch alone.
    #[test]
    fn glm_depths_follow_its_documented_table() {
        // GLM-5.4: thinking cannot stop, and the three listed depths pass.
        assert_eq!(
            thinking_request(&*crate::providers::resolve("glm-5.4", "", None), "glm-5.4", "low").effort.as_deref(),
            Some("low")
        );
        assert_eq!(
            thinking_request(&*crate::providers::resolve("glm-5.4", "", None), "glm-5.4", "max").effort.as_deref(),
            Some("max")
        );
        let off = thinking_request(&*crate::providers::resolve("glm-5.4", "", None), "glm-5.4", "off");
        assert_eq!(off.effort, None);
        assert_eq!(off.thinking_enabled, None);
        // A GLM-5.3+ model the catalogue does not know gets a value the vendor
        // accepts: `medium` becomes `high`, `off` omits the field.
        assert_eq!(
            thinking_request(&*crate::providers::resolve("glm-9-unknown", "", None), "glm-9-unknown", "medium")
                .effort
                .as_deref(),
            Some("high")
        );
        assert_eq!(thinking_request(&*crate::providers::resolve("glm-9-unknown", "", None), "glm-9-unknown", "off").effort, None);
        // GLM-5.2 accepts `none` as the stop-thinking value.
        assert_eq!(
            thinking_request(&*crate::providers::resolve("glm-5.2", "", None), "glm-5.2", "off").effort.as_deref(),
            Some("none")
        );
        // GLM-4.5 .. GLM-5.1 have only the `thinking` switch.
        let off46 = thinking_request(&*crate::providers::resolve("glm-4.6", "", None), "glm-4.6", "off");
        assert_eq!(off46.effort, None);
        assert_eq!(off46.thinking_enabled, Some(false));
        let on46 = thinking_request(&*crate::providers::resolve("glm-4.6", "", None), "glm-4.6", "high");
        assert_eq!(on46.effort, None);
        assert_eq!(on46.thinking_enabled, Some(true));
    }

    /// The pass-through is an adapter decision: routed to the DeepSeek adapter
    /// it is always on, an explicit adapter override selects it too, and the
    /// catalogue vendor catches a gateway exposing DeepSeek under a renamed id.
    #[test]
    fn the_deepseek_adapter_owns_the_reasoning_passthrough() {
        let mut config = crate::AppConfig::default();
        assert!(resolve("deepseek-chat", "", None)
            .needs_reasoning_passthrough(&config, "deepseek-chat"));
        assert!(resolve("deepseek-ai/DeepSeek-V3.1", "", None)
            .needs_reasoning_passthrough(&config, "deepseek-ai/DeepSeek-V3.1"));
        assert!(resolve("m", "https://api.deepseek.com/v1", None)
            .needs_reasoning_passthrough(&config, "m"));
        assert!(resolve("gpt-4o-mini", "", Some("deepseek"))
            .needs_reasoning_passthrough(&config, "gpt-4o-mini"));
        assert!(!resolve("gpt-4o-mini", "https://api.openai.com/v1", None)
            .needs_reasoning_passthrough(&config, "gpt-4o-mini"));
        config.model_metadata.insert(
            "renamed-v3".to_string(),
            serde_json::from_value(serde_json::json!({
                "model_name": "DeepSeek-V3",
                "vendor": "DeepSeek",
            }))
            .unwrap(),
        );
        assert!(resolve("renamed-v3", "", None)
            .needs_reasoning_passthrough(&config, "renamed-v3"));
        assert!(resolve("deepseek-v3", "", Some("openai"))
            .needs_reasoning_passthrough(&config, "deepseek-v3"));
    }

    /// An explicit adapter override shapes both the adapter's own fields and
    /// `thinking_request` — `shape_request` must not re-resolve by model id.
    #[test]
    fn an_adapter_override_also_drives_thinking_fields() {
        let mut config = crate::AppConfig::default();
        config.model_reasoning_effort.insert("chat-x".to_string(), "medium".to_string());
        config.model_providers.insert("chat-x".to_string(), "glm".to_string());
        let mut body = json!({});
        apply_reasoning_config(&mut body, &config, "chat-x", "https://gw.example/v1");
        assert_eq!(body["reasoning_effort"], json!("high"));
        assert!(body.get("thinking").is_none());

        config.model_providers.insert("chat-x".to_string(), "openai".to_string());
        let mut openai_body = json!({});
        apply_reasoning_config(&mut openai_body, &config, "chat-x", "https://gw.example/v1");
        assert_eq!(openai_body["reasoning_effort"], json!("medium"));

        config.model_reasoning_effort.insert("chat-y".to_string(), "off".to_string());
        config.model_providers.insert("chat-y".to_string(), "qwen".to_string());
        let mut qwen_body = json!({});
        apply_reasoning_config(&mut qwen_body, &config, "chat-y", "https://gw.example/v1");
        assert_eq!(qwen_body["enable_thinking"], json!(false));
    }
}
