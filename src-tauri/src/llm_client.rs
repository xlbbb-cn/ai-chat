//! Streaming transport: chunk processing, retries and the unified
//! request helper.

use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use futures_util::StreamExt;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Manager};

use crate::db;

pub(crate) use crate::http::{build_http_client, build_stream_client};

/// Streaming retry policy: attempts and the two backoff steps.
const STREAM_MAX_RETRIES: usize = 3;
const STREAM_RETRY_BACKOFF_MS: [u64; 2] = [300, 900];

/// Length of one wait slice while the transport waits for upstream bytes.
///
/// The stop flag is an `AtomicBool`, so a task parked in `next().await` cannot
/// be woken by it: the wait is cut into slices and every slice boundary re-reads
/// the flag (see [`poll_chunk`]). 200 ms is short enough that a Stop looks
/// instant and long enough that the timer churn stays noise.
const CANCEL_POLL_INTERVAL: Duration = Duration::from_millis(200);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: String,
    /// `content` is either a plain string or a multimodal array of parts
    /// (`text` / `image_url` / `file`) following the OpenAI Chat Completions
    /// `messages[].content` schema. We keep it as a generic `Value` so the
    /// struct can be deserialized from either form without losing fidelity.
    pub content: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning_content: Option<String>,
    /// Names of the skills that were loaded (via `use_skill`) during this
    /// message's turn, recorded explicitly by the UI. This is the durable
    /// "already loaded" state across turns — the backend must not infer it
    /// from message text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loaded_skills: Option<Vec<String>>,
}

/// Extract the textual portion of a `messages[].content` value.
/// - `String` content is returned verbatim.
/// - Array content concatenates all `{"type":"text","text":...}` parts.
/// - Anything else (e.g. malformed payloads) returns an empty string.
pub(crate) fn content_to_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Array(parts) => {
            let mut out = String::new();
            for part in parts {
                if part.get("type").and_then(|v| v.as_str()) == Some("text") {
                    if let Some(text) = part.get("text").and_then(|v| v.as_str()) {
                        out.push_str(text);
                    }
                }
            }
            out
        }
        _ => String::new(),
    }
}

/// Validate and sanitize the messages array before sending to the API.
///
/// Ensures that every `role: "tool"` message has a preceding `role: "assistant"`
/// message whose `tool_calls` array contains a matching `tool_call_id`.  Any
/// orphaned tool message (no matching assistant), duplicate tool response for
/// an already-satisfied id, and incomplete assistant round (one or more of its
/// tool_call_ids never received a response) are **all** removed — including the
/// tool messages tied to an incomplete assistant.
pub fn sanitize_tool_pairs(all_messages: &mut Vec<Value>) {
    if all_messages.is_empty() {
        return;
    }

    let mut keep = vec![true; all_messages.len()];

    // Stack entries: (assistant_index, unconsumed_ids, consumed_tool_indices)
    let mut assistant_stack: Vec<(usize, std::collections::HashSet<String>, Vec<usize>)> =
        Vec::new();

    for (i, msg) in all_messages.iter().enumerate() {
        let role = msg.get("role").and_then(|v| v.as_str()).unwrap_or("");

        if role == "assistant" {
            if let Some(tcs) = msg.get("tool_calls").and_then(|v| v.as_array()) {
                if !tcs.is_empty() {
                    let ids: std::collections::HashSet<String> = tcs
                        .iter()
                        .filter_map(|tc| tc.get("id").and_then(|v| v.as_str()))
                        .map(|s| s.to_string())
                        .collect();
                    assistant_stack.push((i, ids, Vec::new()));
                }
            }
        } else if role == "tool" {
            let call_id = msg
                .get("tool_call_id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            // Search from newest assistant backwards so a tool response is
            // paired with the most recent round that declared its id.
            let mut found = false;
            for (_, ref mut ids, ref mut consumed) in assistant_stack.iter_mut().rev() {
                if ids.remove(&call_id) {
                    consumed.push(i);
                    found = true;
                    break;
                }
            }
            if !found {
                keep[i] = false; // orphaned (or duplicate) — no matching assistant tool_call
            }
        }
    }

    // Remove incomplete assistants (unconsumed ids remain) AND their tool
    // messages, so we never send a partial round to the API.
    for &(idx, ref remaining_ids, ref tool_indices) in &assistant_stack {
        if !remaining_ids.is_empty() {
            keep[idx] = false; // incomplete round
            for &ti in tool_indices {
                keep[ti] = false;
            }
        }
    }

    // ── Apply removals ───────────────────────────────────────────────────────
    let mut cleaned: Vec<Value> = Vec::with_capacity(all_messages.len());
    for (i, msg) in all_messages.drain(..).enumerate() {
        if keep[i] {
            cleaned.push(msg);
        }
    }
    *all_messages = cleaned;
}

/// DashScope-strict variant of [`sanitize_tool_pairs`].
///
/// The lenient version pairs a `tool` response with the newest assistant that
/// declared its id, wherever that assistant sits in the array. DashScope (and
/// strict OpenAI-compatible gateways) validate a tighter shape: every `tool`
/// message must sit in the block that directly follows its assistant, and that
/// block must answer every declared id exactly once — this is exactly what the
/// `400 … The tool_call_id in the response message does not match the
/// tool_call_id in the tool_call` rejection enforces. Where the two rules
/// diverge, the lenient version blesses a sequence the provider then rejects,
/// so what actually goes out is validated with the provider's own rule here.
///
/// On the sequences the chat loop builds this is a no-op: each round is pushed
/// as one adjacent block (assistant, then its tool responses) and nothing is
/// inserted between them.
pub fn sanitize_tool_pairs_strict(all_messages: &mut Vec<Value>) {
    if all_messages.is_empty() {
        return;
    }

    let mut keep = vec![true; all_messages.len()];
    let mut i = 0usize;
    while i < all_messages.len() {
        let role = all_messages[i]
            .get("role")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if role == "assistant" {
            // Declared ids, with multiplicities: a duplicated id needs one
            // response per occurrence, so counts, not a set.
            let mut pending: std::collections::HashMap<String, usize> =
                std::collections::HashMap::new();
            if let Some(tcs) = all_messages[i]
                .get("tool_calls")
                .and_then(|v| v.as_array())
            {
                for tc in tcs {
                    if let Some(id) = tc.get("id").and_then(|v| v.as_str()) {
                        *pending.entry(id.to_string()).or_insert(0) += 1;
                    }
                }
            }
            if !pending.is_empty() {
                // The response block: the run of `tool` messages that directly
                // follows the assistant.
                let mut j = i + 1;
                while j < all_messages.len()
                    && all_messages[j]
                        .get("role")
                        .and_then(|v| v.as_str())
                        == Some("tool")
                {
                    let call_id = all_messages[j]
                        .get("tool_call_id")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    match pending.get_mut(&call_id) {
                        Some(count) if *count > 0 => {
                            *count -= 1;
                        }
                        _ => keep[j] = false, // orphan or duplicate response
                    }
                    j += 1;
                }
                if pending.values().any(|count| *count > 0) {
                    // Incomplete round: the provider would reject it wholesale,
                    // so the assistant AND its response block both go.
                    keep[i] = false;
                    for k in i + 1..j {
                        keep[k] = false;
                    }
                }
                i = j;
                continue;
            }
            // A plain assistant without tool_calls falls through: `tool`
            // messages after it have no adjacent declarer and are orphans.
        }
        if role == "tool" {
            keep[i] = false;
        }
        i += 1;
    }

    let mut cleaned: Vec<Value> = Vec::with_capacity(all_messages.len());
    for (i, msg) in all_messages.drain(..).enumerate() {
        if keep[i] {
            cleaned.push(msg);
        }
    }
    *all_messages = cleaned;
}

/// Does an upstream error mean the provider rejected the message sequence over
/// tool-call pairing? DashScope answers 400 when a `tool` response does not
/// match the `tool_calls` of the assistant it follows, phrased several ways
/// across providers/relays. The turn can repair that (drop the offending round
/// and retry), so the error must be classified instead of staying fatal: a
/// false positive costs one harmless repair retry, a false negative fails the
/// turn.
pub(crate) fn is_tool_pairing_error(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    const PATTERNS: &[&str] = &[
        "tool_call_id in the response message",
        "must be followed by tool messages",
        "must be a response to a preceding message",
        "tool_call_ids did not have response messages",
    ];
    PATTERNS.iter().any(|pattern| lower.contains(pattern))
}

/// The `message[N]` index a provider's pairing error points at, when it
/// reports one (`…: messages: message[24].`). Best effort: a relay may have
/// rewritten the array, so the index is a hint, not a guarantee.
pub(crate) fn reported_message_index(err: &str) -> Option<usize> {
    let start = err.find("message[")? + "message[".len();
    let rest = &err[start..];
    let end = rest.find(']')?;
    rest[..end].trim().parse::<usize>().ok()
}

/// Compact per-message id map for the pairing-repair log: index, role, the ids
/// an assistant declares, and the id a `tool` response answers. No content is
/// included — the full prompt is already in the interaction log, and this map
/// only has to show the pairing structure DashScope complained about.
pub(crate) fn message_id_map(messages: &[Value]) -> String {
    const MAX_ASSISTANT_IDS: usize = 8;
    let mut out = String::new();
    for (i, msg) in messages.iter().enumerate() {
        let role = msg.get("role").and_then(|v| v.as_str()).unwrap_or("?");
        let mut line = format!("[{i}] {role}");
        if let Some(tcs) = msg.get("tool_calls").and_then(|v| v.as_array()) {
            let mut ids: Vec<String> = tcs
                .iter()
                .map(|tc| {
                    tc.get("id")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string()
                })
                .collect();
            if ids.len() > MAX_ASSISTANT_IDS {
                ids.truncate(MAX_ASSISTANT_IDS);
                ids.push("…".to_string());
            }
            line.push_str(&format!(" calls={}", ids.join(",")));
        }
        if let Some(cid) = msg.get("tool_call_id").and_then(|v| v.as_str()) {
            line.push_str(&format!(" for={cid}"));
        }
        out.push_str(&line);
        out.push('\n');
    }
    out
}

#[derive(Clone)]
pub struct StreamResult {
    pub finish_reason: String,
    pub tool_calls: Vec<(String, String, String)>,
    pub content: String,
    pub reasoning_content: String,
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    /// Cached prompt-prefix tokens reported by the provider, or `None` when
    /// the endpoint does not report caching at all. `Some(0)` is real data
    /// (a guaranteed miss, e.g. the first request of a session) and keeps
    /// cache-hit-rate metrics honest, so it must not collapse to `None`.
    pub cached_tokens: Option<u32>,
    /// Streamed phase timings of the round (see [`StreamTiming`]).
    pub timing: StreamTiming,
}

/// Wall-clock phases of one streamed request, measured from the moment the HTTP
/// request is sent. Both are `Option` so "this phase never happened" (a model
/// that answers without reasoning) is not reported as `0 ms` — the session
/// report has to tell a fast thinker from a non-thinking model.
#[derive(Debug, Default, Clone, Copy)]
pub struct StreamTiming {
    /// Time to the first streamed delta of any kind (reasoning, content or tool
    /// call) — the latency the user waits through before output appears.
    pub first_token_ms: Option<u32>,
    /// Time to the first *content* delta when the model streamed reasoning
    /// first: the thinking phase of the round ("推理时长").
    pub reasoning_ms: Option<u32>,
}

/// Accumulates [`StreamTiming`] while the SSE deltas arrive.
pub struct StreamMeter {
    started: std::time::Instant,
    saw_reasoning: bool,
    timing: StreamTiming,
}

impl StreamMeter {
    pub(crate) fn new() -> Self {
        Self {
            started: std::time::Instant::now(),
            saw_reasoning: false,
            timing: StreamTiming::default(),
        }
    }

    pub(crate) fn elapsed_ms(&self) -> u32 {
        self.started.elapsed().as_millis().min(u32::MAX as u128) as u32
    }

    /// First streamed delta of any kind.
    pub(crate) fn mark_output(&mut self) {
        if self.timing.first_token_ms.is_none() {
            self.timing.first_token_ms = Some(self.elapsed_ms());
        }
    }

    pub(crate) fn mark_reasoning(&mut self) {
        self.saw_reasoning = true;
        self.mark_output();
    }

    /// First answer token: closes the thinking phase when reasoning was
    /// streamed before it.
    pub(crate) fn mark_content(&mut self) {
        self.mark_output();
        self.close_reasoning();
    }

    /// Close the thinking phase without an answer token.
    ///
    /// A round that reasons and then goes straight to tool calls — or ends
    /// without content at all — never sees [`Self::mark_content`], so its
    /// thinking time used to be dropped: exactly the agentic rounds where the
    /// thinking card matters most. Idempotent, so the first close wins.
    pub(crate) fn close_reasoning(&mut self) {
        if self.timing.reasoning_ms.is_none() && self.saw_reasoning {
            self.timing.reasoning_ms = Some(self.elapsed_ms());
        }
    }
}

/// Options controlling how a streaming LLM request behaves.
/// Main agent: reasoning + usage, token_event=crate::events::CHAT_TOKEN, no task_id.
/// Sub-agent:  token_event=crate::events::AGENT_TASK_TOKEN, reasoning_event=crate::events::AGENT_TASK_REASONING,
///             task_id=Some(...), no usage.
pub struct StreamOptions<'a> {
    /// Event name for content delta tokens.
    pub token_event: &'a str,
    /// If set, include `{"task_id": ..., "token": ...}` payload instead of a plain string.
    pub task_id: Option<&'a str>,
    /// Chat session the request belongs to. Attached to every structured
    /// payload (`token_event` / `reasoning_event` with a task, `chat-usage`)
    /// so the UI can drop a winding-down turn's events after the user
    /// switched to another conversation. `None` for callers without a chat
    /// session (planner supervisor, evolution maintenance).
    pub session_id: Option<&'a str>,
    /// Id of the chat turn this request belongs to, echoed on every
    /// `chat-token` / `chat-reasoning-token` / `chat-retry` / `chat-error`
    /// payload so the UI can drop what a superseded turn still emits. `None`
    /// for callers that are not a user chat turn (planner, maintenance).
    pub turn_id: Option<&'a str>,
    /// Event name for reasoning deltas, or `None` to keep them off the wire.
    ///
    /// The main chat uses `chat-reasoning-token`; a sub-agent mission uses its
    /// own event so the task row can show a live "thinking" line while the
    /// model reasons — without leaking that text into the chat transcript.
    pub reasoning_event: Option<&'a str>,
    /// Emit `chat-usage` and populate prompt/completion token counts.
    pub emit_usage: bool,
    /// Emit content deltas on `token_event`. The planner supervisor turns this
    /// off so its internal reasoning never reaches the chat transcript.
    pub emit_tokens: bool,
    /// Emit `chat-error` for a terminal upstream error.
    ///
    /// Only the user's own chat turn may emit it: the frontend treats
    /// `chat-error` as the whole turn failing, closes the transcript and drops
    /// later task events. Sub-agent requests and internal helpers therefore turn
    /// this off and report through their own scoped events instead.
    pub emit_errors: bool,
    /// Optional —— token ceiling used for usage ratio reporting.
    pub usage_max_tokens: Option<u32>,
    /// DS-Format (`config.ds_format`): normalize the request so assistant
    /// messages carry `reasoning_content` back, as DeepSeek-family thinking
    /// models require.
    pub ds_format: bool,
    /// Extra HTTP headers attached to every attempt: the conversation-id
    /// header (`AppConfig::conversation_id_header`, default
    /// `x-conversation-id`) plus the user-configured custom headers. Built once
    /// per call with `upstream_request_headers`.
    pub headers: &'a [(String, String)],
    /// Write side of the user's own chat turn's live progress snapshot (see
    /// `crate::turn`). When set, every content/reasoning delta and retry rewind
    /// goes through the turn that owns it, so a re-attaching webview rebuilds
    /// the identical transcript. `None` for every other caller (sub-agents,
    /// planner, summarizer, maintenance).
    pub progress: Option<&'a dyn crate::turn::TurnProgressSink>,
}


pub(crate) fn retry_backoff_ms(attempt: usize) -> u64 {
    STREAM_RETRY_BACKOFF_MS
        .get(attempt.saturating_sub(1))
        .copied()
        .unwrap_or(1500)
}

pub(crate) fn is_retryable_network_error(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    let patterns = [
        "socket connection was closed unexpectedly",
        "connection reset",
        "connection closed",
        "broken pipe",
        "connection aborted",
        "timed out",
        "timeout",
        "unexpected eof",
        "incomplete message",
        "stream error",
    ];
    patterns.iter().any(|p| lower.contains(p))
}

/// `err` followed by every underlying cause, joined with `": "`.
///
/// reqwest's own `Display` is only the wrapper — `"error decoding response
/// body"`, `"error sending request for url (…)"` — and the reason (connection
/// reset, incomplete message, operation timed out) sits in the `source()`
/// chain. reqwest 0.11 printed that cause after the wrapper; 0.12 stops at the
/// wrapper, so a `to_string()` of the error says *that* the stream dropped but
/// not why, and none of the phrases [`is_retryable_network_error`] looks for
/// is in it.
pub(crate) fn error_chain_text(err: &dyn std::error::Error) -> String {
    let mut out = err.to_string();
    let mut cause = err.source();
    while let Some(current) = cause {
        let text = current.to_string();
        if !text.is_empty() && !out.contains(&text) {
            out.push_str(": ");
            out.push_str(&text);
        }
        cause = current.source();
    }
    out
}

/// Whether a failed `reqwest` call is worth another attempt.
///
/// The phrase match runs over the whole cause chain ([`error_chain_text`]),
/// not over the wrapper alone. Two classes are retryable whatever the chain
/// says, because each is a transport failure by construction in this crate:
///
/// - `is_decode` / `is_body`: the response body stream failed after the
///   headers were read — the connection dropped or went silent mid-stream
///   (`read_timeout`). No content-encoding decoder is enabled, so nothing but
///   the transport produces this error.
/// - `is_timeout`: reqwest's own classification, kept as a flag instead of
///   relying on the English "timed out" wording.
pub(crate) fn is_retryable_transport_error(err: &reqwest::Error) -> bool {
    err.is_timeout()
        || err.is_body()
        || err.is_decode()
        || is_retryable_network_error(&error_chain_text(err))
}

/// Transient HTTP statuses worth retrying with backoff. Relays answer with
/// 429/5xx far more often than with network-level errors, and matching the
/// error body alone ("timed out", …) misses every one of them — a mid-turn
/// rate limit or overload then killed the whole turn for no reason.
pub(crate) fn is_retryable_status(status: reqwest::StatusCode) -> bool {
    matches!(status.as_u16(), 408 | 429 | 500 | 502 | 503 | 504 | 529)
}

/// `Retry-After` as delta-seconds (the HTTP-date form is ignored). Capped so a
/// hostile header cannot stall the turn for minutes.
pub(crate) fn parse_retry_after_header(headers: &reqwest::header::HeaderMap) -> Option<Duration> {
    let value = headers
        .get(reqwest::header::RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()?;
    Some(Duration::from_secs(value.min(30)))
}

pub(crate) fn extract_upstream_error_message(body: &str) -> String {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| {
            v.get("error")
                .and_then(|e| e.get("message"))
                .and_then(|m| m.as_str())
                .map(|s| s.to_string())
        })
        .unwrap_or_else(|| body.to_string())
}

pub(crate) fn is_retryable_http_error_body(body: &str) -> bool {
    is_retryable_network_error(&extract_upstream_error_message(body))
}


/// Default header correlating every upstream request with the chat session it belongs to.
pub(crate) const CONVERSATION_ID_HEADER: &str = "x-conversation-id";

/// Resolve the conversation-id header name configured in Settings.
///
/// A missing or blank value means "use the default", so clearing the field can
/// never silently stop sending the correlation header.
pub(crate) fn conversation_id_header_name(config: &crate::AppConfig) -> &str {
    config
        .conversation_id_header
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(CONVERSATION_ID_HEADER)
}

/// Extra headers configured in Settings (Settings → API → Custom headers).
///
/// Entries with a blank name are dropped; when the same name appears twice the
/// first one wins (HTTP header names are case-insensitive). Invalid names and
/// values are rejected later by `apply_request_headers`, so one bad row cannot
/// break a request.
pub(crate) fn custom_request_headers(config: &crate::AppConfig) -> Vec<(String, String)> {
    let mut headers: Vec<(String, String)> = Vec::with_capacity(config.custom_headers.len());
    for header in &config.custom_headers {
        let name = header.name.trim();
        if name.is_empty()
            || headers
                .iter()
                .any(|(existing, _)| existing.eq_ignore_ascii_case(name))
        {
            continue;
        }
        headers.push((name.to_string(), header.value.clone()));
    }
    headers
}

/// Every header attached to an upstream chat request for `session_id`: the
/// conversation id first, then the user-configured custom headers (which may
/// not shadow it).
pub(crate) fn upstream_request_headers(
    config: &crate::AppConfig,
    session_id: &str,
) -> Vec<(String, String)> {
    let conversation_header = conversation_id_header_name(config).to_string();
    let mut headers = Vec::with_capacity(config.custom_headers.len() + 1);
    headers.push((
        conversation_header.clone(),
        conversation_id_header_value(session_id),
    ));
    for header in custom_request_headers(config) {
        if header.0.eq_ignore_ascii_case(&conversation_header) {
            continue;
        }
        headers.push(header);
    }
    headers
}

/// `true` when the resolved headers already carry `Authorization` (for
/// example a custom row in Settings). Callers then skip `bearer_auth` so the
/// configured value wins instead of being sent twice.
pub(crate) fn has_authorization_header(headers: &[(String, String)]) -> bool {
    headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("authorization"))
}

/// Apply pre-resolved headers to a request. Names or values `reqwest` rejects
/// are skipped rather than failing the whole turn.
pub(crate) fn apply_request_headers(
    mut request: reqwest::RequestBuilder,
    headers: &[(String, String)],
) -> reqwest::RequestBuilder {
    use reqwest::header::{HeaderName, HeaderValue};
    for (name, value) in headers {
        let (Ok(name), Ok(value)) = (
            HeaderName::from_bytes(name.as_bytes()),
            HeaderValue::from_str(value),
        ) else {
            continue;
        };
        request = request.header(name, value);
    }
    request
}

/// Value for the conversation-id header, derived from the chat session id.
///
/// Session ids are UUID v4 strings — the UI creates them with
/// `crypto.randomUUID()`. A valid UUID is forwarded in canonical form, so the
/// header always matches the session id verbatim; a malformed value is
/// replaced by a fresh v4 id, because upstreams that key conversations on this
/// header expect UUID v4 and must never receive a non-UUID value.
pub(crate) fn conversation_id_header_value(session_id: &str) -> String {
    uuid::Uuid::parse_str(session_id.trim())
        .map(|id| id.to_string())
        .unwrap_or_else(|_| uuid::Uuid::new_v4().to_string())
}

/// Apply output token limits to the request body.
///
/// OpenAI-compatible APIs accept two related but distinct parameters:
/// - `max_completion_tokens` (used by newer models such as the o1 family) — default 128K.
/// - `max_tokens` (legacy field) — default 512K.
///
/// Each is set independently. Passing `None` for either leaves it unset, so
/// the upstream API falls back to its own default for that field.
pub(crate) fn apply_completion_token_limit(
    req_body: &mut Value,
    max_completion_tokens: Option<u32>,
    max_tokens: Option<u32>,
) {
    if let Some(v) = max_completion_tokens {
        req_body["max_completion_tokens"] = json!(v);
    }
    if let Some(v) = max_tokens {
        req_body["max_tokens"] = json!(v);
    }
}

/// Let the provider put several tool calls in one response — the wire half of
/// the Tools panel's "Parallel tool calls" switch.
///
/// There is no separate setting: `parallel` is
/// `config.parallel_tools && config.max_parallel_tools > 1`, the same predicate
/// the system prompt uses to advertise batching, so the hint and the request
/// never disagree. `false` is written out rather than omitted, so a provider
/// that defaults to `true` stops emitting calls the round would only queue.
/// Nothing is written without a non-empty `tools` array — OpenAI rejects the
/// field on a tool-less request.
pub(crate) fn apply_parallel_tool_calls(req_body: &mut Value, parallel: bool) {
    let has_tools = req_body
        .get("tools")
        .and_then(|tools| tools.as_array())
        .map(|tools| !tools.is_empty())
        .unwrap_or(false);
    if has_tools {
        req_body["parallel_tool_calls"] = json!(parallel);
    }
}

/// Did the provider reject the request over `parallel_tool_calls`? Strict
/// OpenAI-compatible gateways answer 400 "unknown field" instead of ignoring
/// it. The field only grants permission to batch, so `stream_llm_request`
/// drops it and sends again rather than failing the turn.
pub(crate) fn is_parallel_tool_calls_rejection(err: &str) -> bool {
    err.to_ascii_lowercase().contains("parallel_tool_calls")
}

/// Reasoning-effort values a user may choose, in canonical spelling.
///
/// The value is adapted per provider by [`adapt_reasoning_effort`] before it
/// reaches the wire: providers disagree on which levels exist (GLM 5.4/5.3
/// and Kimi K3 accept only `low`/`high`/`max`, MiniMax rejects `none`), so
/// the user's choice is validated once here and mapped there.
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
    config: &crate::AppConfig,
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

/// Two providers need a field the catalogue does not describe: Qwen switches
/// thinking with `enable_thinking`, and Kimi's thinking models reject
/// `temperature` and require a large `max_tokens`. Both are recognised by the
/// model id first and the endpoint host second, case-insensitively, because
/// aggregators prefix the vendor (`qwen/qwen4-max`) and append date stamps.
fn provider_named(model: &str, base_url: &str, names: &[&str], hosts: &[&str]) -> bool {
    let model = model.trim().to_ascii_lowercase();
    if names.iter().any(|name| model.contains(name)) {
        return true;
    }
    let host = base_url.trim().to_ascii_lowercase();
    hosts.iter().any(|fragment| host.contains(fragment))
}

fn is_qwen(model: &str, base_url: &str) -> bool {
    provider_named(
        model,
        base_url,
        &["qwen", "qvq", "qwq"],
        &["dashscope", "qianwenai", "aliyun"],
    )
}

fn is_kimi(model: &str, base_url: &str) -> bool {
    provider_named(
        model,
        base_url,
        &["kimi", "moonshot"],
        &["moonshot", "kimi"],
    )
}

/// Minimum `max_tokens` Kimi's thinking models require.
const KIMI_MIN_MAX_TOKENS: u32 = 16_000;

/// Rank of one depth on the user's scale: `off` 0, `minimal`/`low` 1,
/// `medium` 2, `high` 3, `xhigh`/`max` 4.
fn effort_level(user_value: &str) -> Option<usize> {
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
fn adapt_to_catalog(efforts: &[String], user_value: &str) -> Option<&'static str> {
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

/// What one request says about thinking.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct ThinkingRequest {
    /// Value for `reasoning_effort`; `None` omits the field.
    pub(crate) effort: Option<String>,
    /// Value for Qwen's `enable_thinking`; `None` omits the field.
    pub(crate) enable_thinking: Option<bool>,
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
pub(crate) fn thinking_request(model: &str, base_url: &str, user_value: &str) -> ThinkingRequest {
    let level = effort_level(user_value);
    let entry = crate::model_metadata::find(model);
    let qwen = is_qwen(model, base_url);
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
    if qwen {
        out.enable_thinking = level.map(|rank| rank != 0);
    }
    out
}

/// Put the thinking configuration for one request onto the wire.
///
/// Returns the effort actually sent (`None` when the field is omitted), so a
/// status badge can show the adapted level rather than the user's raw choice.
///
/// Besides the thinking fields this enforces two limits Kimi documents for its
/// thinking models: `max_tokens` must be at least 16000, and `temperature`
/// must not be sent.
pub(crate) fn apply_reasoning_config(
    req_body: &mut Value,
    config: &crate::AppConfig,
    model: &str,
    base_url: &str,
) -> Option<String> {
    if let Some(user_value) = resolve_reasoning_effort(config, model) {
        let thinking = thinking_request(model, base_url, user_value);
        if let Some(effort) = thinking.effort {
            req_body["reasoning_effort"] = json!(effort);
        }
        if let Some(enabled) = thinking.enable_thinking {
            req_body["enable_thinking"] = json!(enabled);
        }
    }

    if is_kimi(model, base_url) {
        let has_limit = ["max_tokens", "max_completion_tokens"]
            .iter()
            .any(|key| req_body.get(key).is_some());
        if !has_limit {
            req_body["max_tokens"] = json!(KIMI_MIN_MAX_TOKENS);
        }
        if let Some(map) = req_body.as_object_mut() {
            map.remove("temperature");
        }
    }

    resolve_reasoning_effort(config, model)
        .and_then(|value| thinking_request(model, base_url, value).effort)
}

/// Effective context window for one model.
///
/// Resolution order:
/// 1. the per-model value in `config.model_context_lengths` (auto-detected
///    from the provider's `/models` response, matched from the metadata
///    catalogue, or entered manually);
/// 2. `default` — a conservative value chosen by the caller.
///
/// Output-token caps (`max_tokens` / `max_complete_tokens`) are deliberately
/// not consulted: they describe a different quantity and using one as the
/// context budget silently shrinks the window to a few thousand tokens.
pub(crate) fn resolve_context_window(config: &crate::AppConfig, model: &str, default: u32) -> u32 {
    config
        .model_context_lengths
        .get(model.trim())
        .copied()
        .filter(|limit| *limit > 0)
        .unwrap_or(default)
}

/// Cached prompt-prefix token count reported in one of the OpenAI-compatible
/// usage dialects. The three shapes are mutually exclusive per provider, so
/// the first present wins:
/// - OpenAI: `prompt_tokens_details.cached_tokens`
/// - DeepSeek: `prompt_cache_hit_tokens`
/// - Anthropic-style pass-throughs of OpenAI-compatible relays:
///   `cache_read_input_tokens`
///
/// `None` when none is present — the endpoint does not report caching, which
/// is different from reporting a zero-hit request.
pub(crate) fn extract_cached_tokens(usage: &Value) -> Option<u32> {
    let pick = |value: Option<&Value>| -> Option<u32> {
        let number = value?;
        Some(
            number
                .as_u64()
                .or_else(|| number.as_f64().map(|f| f.round() as u64))?
                .min(u32::MAX as u64) as u32,
        )
    };
    pick(usage.pointer("/prompt_tokens_details/cached_tokens"))
        .or_else(|| pick(usage.get("prompt_cache_hit_tokens")))
        .or_else(|| pick(usage.get("cache_read_input_tokens")))
}

/// Most `tool_calls` one streamed round may carry. A relay that reports a
/// bogus `index` (a huge number) would otherwise make the accumulator
/// allocate slots up to it; beyond this the entry is dropped instead.
pub(crate) const MAX_STREAMED_TOOL_CALLS: usize = 128;

/// Fold one `delta.tool_calls` entry into the round's accumulated calls.
///
/// The OpenAI stream identifies a call by `index`; its pieces (id, name,
/// arguments) arrive in separate deltas keyed by that index. Relays break the
/// contract in three ways that matter most for *parallel* calls:
///
/// - **`index` missing**: every entry then fell into slot 0, so two calls of
///   one response were merged into one — the second name overwrote the first
///   and the two `arguments` strings were concatenated into invalid JSON.
///   Without an index the `id` is the only identity left, so it decides the
///   slot; with neither, the delta feeds the last call that exists (the
///   single-call relay whose later deltas carry arguments only).
/// - **`index` out of range**: `while tool_calls.len() <= idx { push }` grew
///   the vector to whatever the relay said. Past [`MAX_STREAMED_TOOL_CALLS`]
///   the entry is dropped.
/// - **`function.name` streamed in pieces**: the name was *assigned*, so only
///   the last fragment survived (`file_actions` → `actions`, an unknown
///   tool). [`merge_tool_name`] keeps both a fragmented and a repeated name
///   correct.
pub(crate) fn accumulate_tool_call_delta(
    tool_calls: &mut Vec<(String, String, String)>,
    tc: &Value,
) {
    let id = tc["id"].as_str().map(str::trim).filter(|id| !id.is_empty());
    let idx = match tc["index"].as_u64() {
        Some(index) => {
            let index = index as usize;
            if index >= MAX_STREAMED_TOOL_CALLS {
                return;
            }
            index
        }
        None => match id {
            Some(id) => match tool_calls.iter().position(|call| call.0 == id) {
                Some(slot) => slot,
                None => {
                    if tool_calls.len() >= MAX_STREAMED_TOOL_CALLS {
                        return;
                    }
                    tool_calls.push((String::new(), String::new(), String::new()));
                    tool_calls.len() - 1
                }
            },
            None => tool_calls.len().saturating_sub(1),
        },
    };
    while tool_calls.len() <= idx {
        tool_calls.push((String::new(), String::new(), String::new()));
    }
    if let Some(id) = id {
        // Keep the first non-empty id: some relays repeat `id: ""` on the
        // deltas after the first one, which would otherwise erase a valid id
        // and break the tool round on the next request.
        if tool_calls[idx].0.trim().is_empty() {
            tool_calls[idx].0 = id.to_string();
        }
    }
    if let Some(name) = tc["function"]["name"].as_str() {
        merge_tool_name(&mut tool_calls[idx].1, name);
    }
    if let Some(args) = tc["function"]["arguments"].as_str() {
        tool_calls[idx].2.push_str(args);
    }
}

/// Fold a streamed `function.name` piece into the name accumulated so far.
///
/// Two relay shapes have to survive: the name repeated in full on every delta
/// (assigning it is right) and the name split across deltas (`"file_"` then
/// `"actions"` — appending is right). A piece that is a prefix of what is
/// already there is the beginning repeated and is ignored.
pub(crate) fn merge_tool_name(current: &mut String, incoming: &str) {
    if incoming.is_empty() {
        return;
    }
    if current.is_empty() || incoming.starts_with(current.as_str()) {
        *current = incoming.to_string();
    } else if !current.starts_with(incoming) {
        current.push_str(incoming);
    }
}

pub(crate) fn process_stream_chunk(
    app: &AppHandle,
    parsed: &Value,
    opts: &StreamOptions<'_>,
    finish_reason: &mut String,
    tool_calls: &mut Vec<(String, String, String)>,
    content: &mut String,
    reasoning_content: &mut String,
    prompt_tokens: &mut u32,
    completion_tokens: &mut u32,
    cached_tokens: &mut Option<u32>,
    got_tool_calls: &mut bool,
    meter: &mut StreamMeter,
) {
    // Always parse usage so every caller (sub-agents, the main-agent helper and
    // the planner supervisor) gets accurate token counts. Only the main chat
    // paints the usage gauge, so `emit_usage` now controls just the event.
    if let Some(usage) = parsed.get("usage").filter(|v| !v.is_null()) {
        *prompt_tokens = usage
            .get("prompt_tokens")
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as u32;
        *completion_tokens = usage
            .get("completion_tokens")
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as u32;
        let cached_report = extract_cached_tokens(usage);
        *cached_tokens = cached_report;
        if opts.emit_usage {
            let total_tokens = usage
                .get("total_tokens")
                .and_then(|v| v.as_u64())
                .map(|total| total as u32)
                .unwrap_or_else(|| prompt_tokens.saturating_add(*completion_tokens));
            let usage_ratio = opts
                .usage_max_tokens
                .filter(|max| *max > 0)
                .map(|max| total_tokens as f64 / max as f64)
                .unwrap_or(0.0);
            // Only reported when the provider exposes a cache dialect at all:
            // without it a hard-coded `0%` would look like real data.
            let (cached_tokens, hit_ratio) = match cached_report {
                Some(cached) => {
                    let hit_ratio = if *prompt_tokens > 0 {
                        ((cached as f64) / (*prompt_tokens as f64)).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    (Some(cached), Some(hit_ratio))
                }
                None => (None, None),
            };
            crate::events::emit(
                &app,
                crate::events::CHAT_USAGE,
                crate::events::ChatUsage {
                    prompt_tokens: *prompt_tokens,
                    completion_tokens: *completion_tokens,
                    total_tokens,
                    max_tokens: opts.usage_max_tokens,
                    usage_ratio,
                    session_id: opts.session_id.map(str::to_string),
                    cached_tokens,
                    hit_ratio,
                    // The round's thinking phase, so the card can print it even
                    // after a reload (the webview stores the sum in the row).
                    reasoning_ms: meter.timing.reasoning_ms,
                },
            );
        }
    }

    let Some(choice) = parsed["choices"].get(0) else {
        return;
    };
    let delta = &choice["delta"];

    if let Some(fr) = choice["finish_reason"].as_str() {
        if !fr.is_empty() {
            *finish_reason = fr.to_string();
            if fr == "tool_calls" {
                *got_tool_calls = true;
            }
        }
    }

    // Always accumulate the reasoning trace (both field spellings used by
    // providers/relays) — thinking-mode APIs require the original
    // `reasoning_content` to be passed back on assistant messages later in the
    // turn. Only the UI event emission is optional.
    if let Some(reasoning) = delta
        .get("reasoning_content")
        .or_else(|| delta.get("reasoning"))
        .and_then(|v| v.as_str())
    {
        if !reasoning.is_empty() {
            meter.mark_reasoning();
        }
        reasoning_content.push_str(reasoning);
        if let Some(sink) = opts.progress {
            sink.append_reasoning(reasoning);
        }
        if let Some(event) = opts.reasoning_event {
            if let Some(task_id) = opts.task_id {
                crate::events::emit(
                    &app,
                    event,
                    crate::events::AgentTaskToken {
                        task_id: task_id.to_string(),
                        session_id: opts.session_id.map(str::to_string),
                        token: reasoning.to_string(),
                    },
                );
            } else {
                crate::events::emit(
                    &app,
                    event,
                    crate::events::ChatToken {
                        turn_id: opts.turn_id.map(str::to_string),
                        session_id: opts.session_id.map(str::to_string),
                        text: reasoning.to_string(),
                    },
                );
            }
        }
    }

    if let Some(tcs) = delta["tool_calls"].as_array() {
        if !tcs.is_empty() {
            meter.mark_output();
            // The round thought and is now acting: the thinking phase is over.
            // A tool round never sends an answer token, so without this the
            // time was never recorded for it.
            meter.close_reasoning();
        }
        for tc in tcs {
            accumulate_tool_call_delta(tool_calls, tc);
        }
    }

    if let Some(token) = delta["content"].as_str() {
        if !token.is_empty() {
            meter.mark_content();
        }
        content.push_str(token);
        if let Some(sink) = opts.progress {
            sink.append_content(token);
        }
        if opts.emit_tokens {
            if let Some(task_id) = opts.task_id {
                crate::events::emit(
                    &app,
                    opts.token_event,
                    crate::events::AgentTaskToken {
                        task_id: task_id.to_string(),
                        session_id: opts.session_id.map(str::to_string),
                        token: token.to_string(),
                    },
                );
            } else {
                crate::events::emit(
                    &app,
                    opts.token_event,
                    crate::events::ChatToken {
                        turn_id: opts.turn_id.map(str::to_string),
                        session_id: opts.session_id.map(str::to_string),
                        text: token.to_string(),
                    },
                );
            }
        }
    }
}

/// Guarantee every accumulated tool call has a non-empty, unique id.
///
/// Some OpenAI-compatible relays omit `id` in the streamed `tool_calls` deltas
/// (or repeat one). Echoing an empty/duplicate id back in the assistant message
/// and the matching `tool` message makes strict providers (e.g. DashScope)
/// reject the next request with "The tool_call_id in the response message does
/// not match the tool_call_id in the tool_call". Generating a stable id here
/// keeps both sides in sync.
pub(crate) fn ensure_tool_call_ids(tool_calls: &mut [(String, String, String)]) {
    let mut used: std::collections::HashSet<String> = std::collections::HashSet::new();
    for (id, _, _) in tool_calls.iter_mut() {
        if id.trim().is_empty() || used.contains(id.as_str()) {
            let generated = format!("call_{}", uuid::Uuid::new_v4().simple());
            *id = generated.clone();
            used.insert(generated);
        } else {
            used.insert(id.clone());
        }
    }
}

/// A finished stream that carries neither text nor a tool call produced
/// nothing usable. Relays close an aborted generation politely — a usage
/// chunk then `[DONE]`, no `finish_reason`, no content — so the completeness
/// check above cannot tell it apart from a real answer. Accepting it ended the
/// turn on an empty reply: the transcript stopped on the previous partial text
/// and the task died mid-way.
pub(crate) fn is_empty_completion(content: &str, tool_calls: &[(String, String, String)]) -> bool {
    content.trim().is_empty() && tool_calls.is_empty()
}

/// Build the assistant message that carries a finished tool-call round back
/// into the request history.
///
/// `content` keeps the narration the model streamed next to its calls: the UI
/// already shows that text, so dropping it only here made the model forget what
/// it had just told the user — it re-read files and repeated itself. A round
/// that streamed no text keeps `null`, never an empty string.
///
/// `reasoning_content` rides along unmodified because thinking-mode APIs
/// require it on every tool-call turn.
pub(crate) fn assistant_tool_message(
    content: &str,
    reasoning_content: &str,
    tool_calls: Vec<Value>,
) -> Value {
    let mut msg = json!({
        "role": "assistant",
        "content": Value::Null,
        "tool_calls": tool_calls,
    });
    if !content.trim().is_empty() {
        msg["content"] = json!(content);
    }
    if !reasoning_content.is_empty() {
        msg["reasoning_content"] = json!(reasoning_content);
    }
    msg
}

pub(crate) fn truncate_text(value: &str, max_chars: usize) -> String {
    value.chars().take(max_chars).collect::<String>()
}

/// Collapse every whitespace run to a single space — summary lines, ledger
/// rows and boundary texts must all stay single-line.
pub(crate) fn flatten_text(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}


// ─── Thinking-mode `reasoning_content` pass-through ──────────────────────────

pub(crate) fn message_has_reasoning(msg: &Value) -> bool {
    msg.get("reasoning_content")
        .and_then(|v| v.as_str())
        .map(|s| !s.is_empty())
        .unwrap_or(false)
}

/// Is this a DeepSeek-family model id?
///
/// DS-Format applies to them automatically (see `AppConfig::ds_format_for`),
/// because their thinking mode rejects replayed assistant messages that omit
/// `reasoning_content`. Matching is deliberately loose: providers prefix the
/// vendor (`deepseek/deepseek-chat`, `deepseek-ai/DeepSeek-V3.1`) and append
/// date stamps, so a case-insensitive substring check is the stable signal.
pub(crate) fn is_deepseek_model(model: &str) -> bool {
    model.trim().to_ascii_lowercase().contains("deepseek")
}

/// DeepSeek-format ("DS-Format") request normalization. Thinking-mode
/// DeepSeek-family APIs reject assistant messages that come back without
/// their `reasoning_content`:
/// `400 invalid_request_error: The "reasoning_content" in the thinking mode
/// must be passed back to the API` — typically on tool-call continuation
/// rounds where the model produced no new reasoning, or when history is
/// replayed without the trace. When enabled, every assistant message is
/// guaranteed to carry the field (empty string when the original trace is
/// unavailable); existing traces are always preserved unmodified. When
/// disabled, request messages are sent untouched.
///
/// The flag is the *effective* DS-Format state for the request's model:
/// `AppConfig::ds_format_for` turns it on automatically for DeepSeek-family
/// models, so this guard is not tied to the manual Settings switch alone.
pub(crate) fn ensure_reasoning_passthrough(req_body: &mut Value, ds_format: bool) {
    if !ds_format {
        return;
    }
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

/// Does a `data:` URL carry an image? Compared on bytes so a non-ASCII payload
/// can never panic on a slice boundary.
fn is_image_data_url(url: &str) -> bool {
    let bytes = url.as_bytes();
    bytes.len() > 11 && bytes[..11].eq_ignore_ascii_case(b"data:image/")
}

/// Rewrite content parts the provider cannot take.
///
/// A `file` part is never forwarded. It is a dead end for this app: text is
/// inlined by the frontend, PDFs arrive as Markdown, images travel as
/// `image_url` — and a provider whose catalogue entry *advertised* file input
/// still rejected the part:
/// `400 invalid_request_error … .messages[2]: file content parts are not
/// supported here; send the image as an image_url part`. Worse, the part is
/// persisted with its message, so a single one failed that session on every
/// later turn — including after the frontend stopped producing them.
///
/// Three rewrites, in order:
/// 0. an `image_url` whose URL is a stored payload this build could not inflate
///    (`attachment://…`, its file is gone) → a text part naming it: forwarding
///    the reference would fail the turn with a 400 on every later retry.
/// 1. `data:image/…` → an `image_url` part: the payload is an image that was
///    classified as a binary further upstream.
/// 2. a base64 payload that decodes to UTF-8 → the text itself, inlined in the
///    same `<details>` shape the frontend uses. Rows saved by older builds come
///    back with their content intact: `@scripts/user_admin` was stored as
///    `application/octet-stream` and is a plain bash script.
/// 3. anything else → a text part naming the file, so the turn survives.
///
/// Runs at the single streaming choke point, so main-agent and sub-agent
/// requests are covered alike.
pub(crate) fn normalize_content_parts(req_body: &mut Value) {
    let Some(messages) = req_body.get_mut("messages").and_then(|m| m.as_array_mut()) else {
        return;
    };
    for msg in messages.iter_mut() {
        let Some(parts) = msg.get_mut("content").and_then(|c| c.as_array_mut()) else {
            continue;
        };
        for part in parts.iter_mut() {
            let unresolved = part
                .get("image_url")
                .and_then(|image| image.get("url"))
                .and_then(|url| url.as_str())
                .filter(|url| url.starts_with(crate::db::ATTACHMENT_SCHEME))
                .map(str::to_string);
            if let Some(reference) = unresolved {
                *part = json!({
                    "type": "text",
                    "text": format!(
                        "\n[Attached image unavailable: its stored payload {reference} is missing from this workspace]"
                    ),
                });
                continue;
            }
            if part.get("type").and_then(|t| t.as_str()) != Some("file") {
                continue;
            }
            let file_data = part
                .get("file")
                .and_then(|f| f.get("file_data"))
                .and_then(|d| d.as_str())
                .unwrap_or("");
            if is_image_data_url(file_data) {
                *part = json!({ "type": "image_url", "image_url": { "url": file_data } });
                continue;
            }
            let name = part
                .get("file")
                .and_then(|f| f.get("filename"))
                .and_then(|n| n.as_str())
                .unwrap_or("attachment");
            *part = match decode_text_payload(file_data) {
                Some(text) => json!({
                    "type": "text",
                    "text": format!("\n<details><summary>Attached File: {name} — already provided below</summary>\n\n{text}\n\n</details>"),
                }),
                None => json!({
                    "type": "text",
                    "text": format!("\n[Attached file: {name} — not sent: this provider accepts text and images only]"),
                }),
            };
        }
    }
}

/// Largest `file` payload that is decoded back into the prompt, in bytes.
///
/// A legacy `file` part carrying a script or a config file is small; past this
/// size the file is better named than half-inlined.
const MAX_INLINE_FILE_BYTES: usize = 512 * 1024;

/// Decode a `data:…;base64,…` payload that is really text.
///
/// `None` when the payload is not base64, is too large, or does not decode as
/// UTF-8 — the caller then names the file instead of inlining it.
fn decode_text_payload(file_data: &str) -> Option<String> {
    let rest = file_data.strip_prefix("data:")?;
    let (meta, payload) = rest.split_once(',')?;
    if !meta.contains(";base64") || payload.is_empty() {
        return None;
    }
    // Checked before decoding: base64 inflates by 4/3.
    if payload.len() / 4 * 3 > MAX_INLINE_FILE_BYTES {
        return None;
    }
    let bytes = BASE64.decode(payload.trim()).ok()?;
    if bytes.is_empty() || bytes.len() > MAX_INLINE_FILE_BYTES {
        return None;
    }
    let text = String::from_utf8(bytes).ok()?;
    if text.contains('\u{0}') {
        return None;
    }
    Some(text)
}

/// Which message carries which non-text content parts, e.g.
/// `parts=m1=image_url,m2=file`.
///
/// Logged beside a failed request. The provider names a message index and a
/// part type (`.messages[2]: file content parts are not supported here`), and
/// without this line there is no way to tell which attachment produced it —
/// exactly the dead end this one cost.
pub(crate) fn content_parts_signature(req_body: &Value) -> String {
    let Some(messages) = req_body.get("messages").and_then(|m| m.as_array()) else {
        return "parts=n/a".to_string();
    };
    let mut out: Vec<String> = Vec::new();
    for (idx, msg) in messages.iter().enumerate() {
        let Some(parts) = msg.get("content").and_then(|c| c.as_array()) else {
            continue;
        };
        let kinds: Vec<&str> = parts
            .iter()
            .filter_map(|p| p.get("type").and_then(|t| t.as_str()))
            .filter(|k| *k != "text")
            .collect();
        if !kinds.is_empty() {
            out.push(format!("m{idx}={}", kinds.join("+")));
        }
    }
    if out.is_empty() {
        "parts=text-only".to_string()
    } else {
        format!("parts={}", out.join(","))
    }
}

// ─── Unified streaming helper ─────────────────────────────────────────────────

/// Announced before a streaming attempt is retried: the payload is the exact
/// text the failed attempt had streamed, so the frontend can truncate its
/// accumulator by that tail and the retry re-streams the response cleanly
/// (without it, regenerated tokens would be appended after the partial text).
pub(crate) fn announce_stream_retry(
    app: &AppHandle,
    opts: &StreamOptions<'_>,
    content: &str,
    reasoning: &str,
) {
    // Main chat only: sub-agent tokens land in task rows that have no clear
    // event, and UI-less callers (summaries, planner) have nothing to clear.
    if opts.task_id.is_none() && opts.emit_tokens {
        // The live progress snapshot rewinds with the transcript: the failed
        // attempt's deltas are dropped so a re-attaching webview rebuilds the
        // same content the retry re-streams. The snapshot accumulates across
        // rounds, so only the failed attempt's TAIL is stripped (the same
        // suffix match the frontend's onRetry does), never a truncation.
        if let Some(sink) = opts.progress {
            sink.rewind_attempt(content, reasoning);
        }
        crate::events::emit(
            &app,
            crate::events::CHAT_RETRY,
            crate::events::ChatRetry {
                turn_id: opts.turn_id.map(str::to_string),
                session_id: opts.session_id.map(str::to_string),
                content: content.to_string(),
                reasoning: reasoning.to_string(),
            },
        );
    }
}

/// One slice of waiting for the next item of an SSE byte stream.
enum ChunkPoll<T> {
    /// The stream produced an item.
    Item(T),
    /// Nothing arrived within [`CANCEL_POLL_INTERVAL`]: the caller must re-read
    /// the stop flag before waiting again.
    Idle,
    /// The stream ended.
    End,
}

/// Waits at most [`CANCEL_POLL_INTERVAL`] for the next item of `stream`.
///
/// Deliberately not `stream.next().await`: that parks the task until bytes
/// arrive, and a stopped turn then stays blocked exactly while the upstream is
/// silent — llama.cpp sends no byte at all during prompt evaluation, so Stop
/// went unnoticed for the whole prefill and the slot stayed busy. Polling in
/// slices keeps the flag observable without a `Notify` and without `tokio-util`;
/// dropping `Next` between polls is safe because the body keeps its own state.
async fn poll_chunk<S, T>(stream: &mut S) -> ChunkPoll<T>
where
    S: futures_util::Stream<Item = T> + Unpin,
{
    match tokio::time::timeout(CANCEL_POLL_INTERVAL, stream.next()).await {
        Err(_elapsed) => ChunkPoll::Idle,
        Ok(Some(item)) => ChunkPoll::Item(item),
        Ok(None) => ChunkPoll::End,
    }
}

/// The one shape of "stopped by the user": every cancellation point returns the
/// partial round, so the turn ends on what the user already saw instead of an
/// error. A function (not a macro) because macro hygiene keeps a macro from
/// reaching the caller's accumulators.
fn cancelled_result(
    content: &str,
    reasoning_content: &str,
    prompt_tokens: u32,
    completion_tokens: u32,
    cached_tokens: Option<u32>,
    timing: StreamTiming,
) -> StreamResult {
    StreamResult {
        finish_reason: "cancelled".into(),
        tool_calls: vec![],
        content: content.to_string(),
        reasoning_content: reasoning_content.to_string(),
        prompt_tokens,
        completion_tokens,
        cached_tokens,
        timing,
    }
}

/// Sleep in [`CANCEL_POLL_INTERVAL`] slices so a Stop is noticed during a
/// backoff instead of only after it; returns `true` when the flag fired, in
/// which case the caller returns the partial round.
async fn cancellable_sleep(duration: Duration, cancelled: &AtomicBool) -> bool {
    let deadline = tokio::time::Instant::now() + duration;
    loop {
        if cancelled.load(Ordering::SeqCst) {
            return true;
        }
        let now = tokio::time::Instant::now();
        if now >= deadline {
            return false;
        }
        let slice = (deadline - now).min(CANCEL_POLL_INTERVAL);
        tokio::time::sleep(slice).await;
    }
}

/// Split the complete SSE lines off a byte buffer, leaving the partial tail in
/// it for the next chunk.
///
/// Bytes, not `String`, with the split happening here and nowhere else: a
/// network chunk can end inside a multi-byte character, and decoding each chunk
/// on its own turned a 汉字 straddling one into two U+FFFD in the middle of the
/// answer — text the turn then stores as-is. A `\n` can never be part of a
/// multi-byte sequence (continuation bytes are >= 0x80), so once a line's
/// newline has arrived the line is whole and no character boundary has to be
/// guessed at.
fn take_sse_lines(buffer: &mut Vec<u8>) -> Vec<String> {
    let mut lines = Vec::new();
    while let Some(idx) = buffer.iter().position(|&byte| byte == b'\n') {
        let raw: Vec<u8> = buffer.drain(..=idx).collect();
        lines.push(
            String::from_utf8(raw).unwrap_or_else(|err| {
                // A server that sends invalid UTF-8 inside a complete line
                // still yields a line, exactly as before: only a *split*
                // character is repaired by waiting for its tail.
                String::from_utf8_lossy(err.as_bytes()).into_owned()
            }),
        );
    }
    lines
}

/// One attempt's accumulators.
///
/// Every cancellation point in a round returns the same partial result, and the
/// old code spelled its six arguments out at nine sites: the control flow was
/// all there, but it read as bookkeeping. `acc.cancelled()` says it once.
struct RoundAccumulator {
    finish_reason: String,
    tool_calls: Vec<(String, String, String)>,
    content: String,
    reasoning_content: String,
    prompt_tokens: u32,
    completion_tokens: u32,
    cached_tokens: Option<u32>,
    got_tool_calls: bool,
    meter: StreamMeter,
}

impl RoundAccumulator {
    fn new() -> Self {
        Self {
            finish_reason: String::new(),
            tool_calls: Vec::new(),
            content: String::new(),
            reasoning_content: String::new(),
            prompt_tokens: 0,
            completion_tokens: 0,
            cached_tokens: None,
            got_tool_calls: false,
            // Started before the request goes out, so the first delta's latency
            // includes the upstream round trip (that wait is what "thinking
            // time" feels like to the user).
            meter: StreamMeter::new(),
        }
    }

    /// The partial round a Stop hands back.
    fn cancelled(&self) -> Result<StreamResult, String> {
        Ok(cancelled_result(
            &self.content,
            &self.reasoning_content,
            self.prompt_tokens,
            self.completion_tokens,
            self.cached_tokens,
            self.meter.timing,
        ))
    }

    /// Nothing usable arrived in this attempt, so a retry can replace it whole.
    fn retry_is_safe(&self) -> bool {
        self.content.is_empty() && self.tool_calls.is_empty()
    }

    /// The finished round, with the two normalisations that guard the *next*
    /// request's tool pairing.
    fn into_result(mut self) -> StreamResult {
        // A round that ended without an answer token still spent its thinking
        // phase; close it before the timing leaves the accumulator.
        self.meter.close_reasoning();
        // A sparse `index` (a relay numbering its calls 0 and 2) leaves empty
        // slots between the real ones. They are not calls: keeping them would
        // put a nameless `tool_call` into the assistant message and answer it
        // with an "unknown tool" error the model never asked for.
        self.tool_calls.retain(|(id, name, args)| {
            !(id.trim().is_empty() && name.trim().is_empty() && args.trim().is_empty())
        });
        ensure_tool_call_ids(&mut self.tool_calls);
        StreamResult {
            finish_reason: self.finish_reason,
            tool_calls: self.tool_calls,
            content: self.content,
            reasoning_content: self.reasoning_content,
            prompt_tokens: self.prompt_tokens,
            completion_tokens: self.completion_tokens,
            cached_tokens: self.cached_tokens,
            timing: self.meter.timing,
        }
    }
}

/// What waiting for the response headers produced.
enum SendOutcome {
    Response(reqwest::Response),
    /// The user stopped the turn while the request was in flight.
    Stopped,
    /// The transport failed before any response head arrived.
    Failed(reqwest::Error),
}

/// Wait for the response headers, keeping Stop observable.
///
/// A request queued behind a busy slot (llama.cpp `-np 1`, a full relay) sends
/// nothing at all until the slot frees, and a plain `await` here ignored Stop
/// until it did — then started the generation anyway. Polling the send future
/// keeps the flag observable; dropping it closes the socket.
async fn send_with_cancel(
    request: reqwest::RequestBuilder,
    cancelled: &AtomicBool,
) -> SendOutcome {
    let send = request.send();
    tokio::pin!(send);
    loop {
        if cancelled.load(Ordering::SeqCst) {
            return SendOutcome::Stopped;
        }
        match tokio::time::timeout(CANCEL_POLL_INTERVAL, &mut send).await {
            // Sliced out: back to the top, which re-reads the flag.
            Err(_elapsed) => continue,
            Ok(Ok(res)) => return SendOutcome::Response(res),
            Ok(Err(err)) => return SendOutcome::Failed(err),
        }
    }
}

/// Read a non-success response body in slices, so an upstream that stalls
/// mid-error-body cannot hold the turn (and the socket) past a Stop.
/// `None` means the user stopped while the body was still arriving.
async fn read_error_body(res: reqwest::Response, cancelled: &AtomicBool) -> Option<String> {
    let mut bytes = Vec::new();
    let mut stream = res.bytes_stream();
    loop {
        if cancelled.load(Ordering::SeqCst) {
            return None;
        }
        match poll_chunk(&mut stream).await {
            ChunkPoll::Idle => continue,
            ChunkPoll::End => break,
            ChunkPoll::Item(Ok(chunk)) => bytes.extend_from_slice(&chunk),
            ChunkPoll::Item(Err(_)) => break,
        }
    }
    Some(String::from_utf8_lossy(&bytes).to_string())
}

/// What one SSE line asked the stream loop to do.
enum LineAction {
    /// Empty, a comment, or an unparsable payload: nothing to fold in.
    Ignored,
    /// A chunk was folded into the accumulators.
    Applied,
    /// The `[DONE]` sentinel: the body is complete.
    Done,
}

/// Fold one SSE line into `acc`.
///
/// Shared by the chunk loop and the unterminated tail, which used to carry two
/// copies of this parse that had to be kept in step by hand.
fn apply_sse_line(
    app: &AppHandle,
    line: &str,
    opts: &StreamOptions<'_>,
    acc: &mut RoundAccumulator,
) -> LineAction {
    let line = line.trim();
    if line.is_empty() {
        return LineAction::Ignored;
    }
    // SSE payloads tolerate a missing space after the colon; some relays send
    // `data:[DONE]` / `data:{...}` without one, and the old exact `data: ` match
    // silently dropped those lines.
    let Some(payload) = line.strip_prefix("data:").map(str::trim_start) else {
        return LineAction::Ignored;
    };
    if payload == "[DONE]" {
        return LineAction::Done;
    }
    if payload.is_empty() {
        return LineAction::Ignored;
    }
    let Ok(parsed) = serde_json::from_str::<Value>(payload) else {
        return LineAction::Ignored;
    };
    process_stream_chunk(
        app,
        &parsed,
        opts,
        &mut acc.finish_reason,
        &mut acc.tool_calls,
        &mut acc.content,
        &mut acc.reasoning_content,
        &mut acc.prompt_tokens,
        &mut acc.completion_tokens,
        &mut acc.cached_tokens,
        &mut acc.got_tool_calls,
        &mut acc.meter,
    );
    LineAction::Applied
}

/// What the body of a streamed response produced.
enum StreamBody {
    /// The upstream stopped sending.
    Ended { saw_done: bool },
    /// The connection dropped and the retry rules allow another attempt.
    Dropped(String),
    /// The connection dropped and must not be retried: the turn fails here.
    Broken(String),
    /// The user stopped the turn mid-stream.
    Stopped,
}

/// Consume the response body into `acc`, keeping Stop observable throughout.
async fn read_stream_body(
    app: &AppHandle,
    res: reqwest::Response,
    opts: &StreamOptions<'_>,
    cancelled: &AtomicBool,
    attempt: usize,
    acc: &mut RoundAccumulator,
) -> StreamBody {
    let mut saw_done = false;
    let mut dropped: Option<String> = None;
    let mut stream = res.bytes_stream();
    let mut buffer: Vec<u8> = Vec::new();

    'stream: loop {
        if cancelled.load(Ordering::SeqCst) {
            return StreamBody::Stopped;
        }
        // Sliced wait instead of `stream.next().await`: `ChunkPoll::Idle` loops
        // back to the check above, which returns the partial round, drops the
        // body and lets the OS close the socket — so a Stop reaches the
        // upstream even while it streams nothing.
        let chunk = match poll_chunk(&mut stream).await {
            ChunkPoll::Idle => continue,
            ChunkPoll::End => break,
            ChunkPoll::Item(chunk) => chunk,
        };
        let bytes = match chunk {
            Ok(bytes) => bytes,
            Err(err) => {
                // The wrapper text alone ("error decoding response body")
                // names no cause, so the decision is taken on the error and
                // the recorded text carries the whole chain.
                let err_text = error_chain_text(&err);
                // A connection that drops mid-stream is retried even when
                // tokens already arrived: the `chat-retry` event carries
                // exactly what this attempt streamed, so a UI appending
                // tokens live can drop that tail before the retry
                // re-streams the response. Sub-agent task rows have no
                // clear event yet, so they keep the fail-fast path when
                // something was already streamed.
                let can_retry = is_retryable_transport_error(&err)
                    && attempt < STREAM_MAX_RETRIES
                    && (opts.task_id.is_none() || acc.retry_is_safe());
                if !can_retry {
                    return StreamBody::Broken(err_text);
                }
                dropped = Some(err_text);
                break 'stream;
            }
        };
        buffer.extend_from_slice(&bytes);

        for line in take_sse_lines(&mut buffer) {
            if cancelled.load(Ordering::SeqCst) {
                return StreamBody::Stopped;
            }
            if matches!(apply_sse_line(app, &line, opts, acc), LineAction::Done) {
                saw_done = true;
                break 'stream;
            }
        }
    }

    // A stream that ends without a final newline still owes one last line.
    // Only this tail is decoded leniently: here a cut really did land
    // mid-character and there is nothing left to wait for.
    let trailing = String::from_utf8_lossy(&buffer);
    if matches!(apply_sse_line(app, &trailing, opts, acc), LineAction::Done) {
        saw_done = true;
    }

    match dropped {
        Some(err) => StreamBody::Dropped(err),
        None => StreamBody::Ended { saw_done },
    }
}

/// Report a request failure the turn could not retry away.
fn emit_request_error(app: &AppHandle, opts: &StreamOptions<'_>, err: &str) {
    if !opts.emit_errors {
        return;
    }
    crate::events::emit(
        &app,
        crate::events::CHAT_ERROR,
        crate::events::ChatError {
            turn_id: opts.turn_id.map(str::to_string),
            session_id: opts.session_id.map(str::to_string),
            error: err.to_string(),
        },
    );
}

/// Stream one completion request according to `opts`.
/// Returns StreamResult with finish_reason, accumulated tool_calls, content, and token counts.
///
/// The shape is one attempt per loop turn: send, read the error body, stream the
/// body, then decide whether this round is an answer, a retry or a failure. Each
/// of those steps is a function of its own, because every one of them can be
/// interrupted by Stop and that logic is easier to trust when it sits next to
/// the wait it guards.
pub async fn stream_llm_request(
    app: &AppHandle,
    client: &Client,
    url: &str,
    api_key: &str,
    mut req_body: Value,
    cancelled: &AtomicBool,
    opts: StreamOptions<'_>,
) -> Result<StreamResult, String> {
    // Single choke point for every streaming request (main agent + sub-agents):
    // DS-Format guard, see `ensure_reasoning_passthrough`.
    ensure_reasoning_passthrough(&mut req_body, opts.ds_format);
    // Same choke point, attachment side: an image that arrived inside a `file`
    // part becomes `image_url`, and a non-image `file` part the model did not
    // advertise is degraded to text — see `normalize_content_parts`.
    normalize_content_parts(&mut req_body);
    // Same choke point, image side: every inline base64 image (a pasted
    // screenshot, an `@image` mention, a `file` part that just became
    // `image_url`) is downscaled and re-encoded here, before the body leaves
    // the process. The transcript keeps the original bytes, so each round
    // compresses from pristine input instead of re-encoding a lossy copy —
    // see `image_compress`.
    let compression = app
        .try_state::<crate::AppState>()
        .map(|state| crate::image_compress::Settings::from_config(&crate::util::lock_recover(&state.config)))
        .unwrap_or_default();
    // A large photo costs a few hundred milliseconds of transcoding, and the
    // async worker has a stream to drive, so the pass runs on a blocking thread
    // — the same arrangement `log_request_round` uses for its DB writes. The
    // body travels through and comes back unchanged when there is no image.
    if compression.enabled {
        let body = req_body;
        req_body = match tauri::async_runtime::spawn_blocking(move || {
            let mut body = body;
            crate::image_compress::compress_request_images(&mut body, compression);
            body
        })
        .await
        {
            Ok(body) => body,
            Err(err) => return Err(format!("image compression failed: {err}")),
        };
    }
    let mut last_err: Option<String> = None;
    // Set once when a gateway rejected `parallel_tool_calls` as an unknown
    // field: the field is stripped from `req_body` and the request is sent
    // again. One retry only — if the provider still fails, the error is real.
    let mut stripped_parallel_tool_calls = false;

    for attempt in 1..=STREAM_MAX_RETRIES {
        let mut acc = RoundAccumulator::new();
        let mut request = client
            .post(url)
            .header(reqwest::header::ACCEPT, "text/event-stream");
        if !has_authorization_header(opts.headers) {
            request = request.bearer_auth(api_key);
        }
        request = apply_request_headers(request, opts.headers);

        let res = match send_with_cancel(request.json(&req_body), cancelled).await {
            SendOutcome::Stopped => return acc.cancelled(),
            SendOutcome::Response(res) => res,
            SendOutcome::Failed(err) => {
                let retryable = is_retryable_transport_error(&err) && attempt < STREAM_MAX_RETRIES;
                // The wrapper plus its causes: the request log then says why
                // the send failed, not only that it did.
                let err = error_chain_text(&err);
                last_err = Some(err.clone());
                if !retryable {
                    return Err(err);
                }
                // A stop during the wait must not be turned into a retry.
                if cancelled.load(Ordering::SeqCst) {
                    return acc.cancelled();
                }
                if cancellable_sleep(Duration::from_millis(retry_backoff_ms(attempt)), cancelled)
                    .await
                {
                    return acc.cancelled();
                }
                continue;
            }
        };

        if !res.status().is_success() {
            let status = res.status();
            let retry_after = parse_retry_after_header(res.headers());
            let Some(err_body) = read_error_body(res, cancelled).await else {
                return acc.cancelled();
            };
            let err = extract_upstream_error_message(&err_body);
            // Some strict gateways reject `parallel_tool_calls` as an unknown
            // field. It only grants the model permission to batch, so drop it
            // and send again — no backoff, no error shown to the user.
            if !stripped_parallel_tool_calls
                && req_body.get("parallel_tool_calls").is_some()
                && is_parallel_tool_calls_rejection(&err)
            {
                stripped_parallel_tool_calls = true;
                if let Some(body) = req_body.as_object_mut() {
                    body.remove("parallel_tool_calls");
                }
                last_err = Some(err);
                continue;
            }
            let retryable = (is_retryable_http_error_body(&err_body) || is_retryable_status(status))
                && attempt < STREAM_MAX_RETRIES;
            last_err = Some(err.clone());
            if retryable {
                // Same guard as the network-error branch: the status was read
                // for nothing when the user already stopped the turn.
                if cancelled.load(Ordering::SeqCst) {
                    return acc.cancelled();
                }
                if cancellable_sleep(
                    retry_after.unwrap_or_else(|| Duration::from_millis(retry_backoff_ms(attempt))),
                    cancelled,
                )
                .await
                {
                    return acc.cancelled();
                }
                continue;
            }
            emit_request_error(app, &opts, &err);
            return Err(err);
        }

        let (saw_done, dropped) =
            match read_stream_body(app, res, &opts, cancelled, attempt, &mut acc).await {
                StreamBody::Stopped => return acc.cancelled(),
                StreamBody::Broken(err) => return Err(err),
                StreamBody::Dropped(err) => (false, Some(err)),
                StreamBody::Ended { saw_done } => (saw_done, None),
            };

        if let Some(err) = dropped {
            // The return below closes the socket; a stopped turn must not reopen
            // it as a retry (this is the window where a `timed out` read was
            // re-sent as a whole new request after Stop).
            if cancelled.load(Ordering::SeqCst) {
                return acc.cancelled();
            }
            // Announce AFTER the body loop has folded in its trailing line, so
            // the payload covers everything this attempt streamed (a chunk
            // boundary can split the error from a complete final line).
            announce_stream_retry(app, &opts, &acc.content, &acc.reasoning_content);
            last_err = Some(err);
            if cancellable_sleep(Duration::from_millis(retry_backoff_ms(attempt)), cancelled).await
            {
                return acc.cancelled();
            }
            continue;
        }

        // ── Stream completeness evidence ────────────────────────────────────
        // A stream that ends without an explicit `finish_reason` or the
        // `[DONE]` sentinel was cut off (a proxy closed the connection early;
        // a clean EOF is indistinguishable from a complete body). Ending the
        // turn there silently truncated the reply, so treat it as an error:
        // retryable when nothing usable arrived, a visible failure otherwise.
        if acc.finish_reason.is_empty() && !saw_done {
            // An upstream that ends the stream because the client went away is
            // a stop, not a truncation: retrying here would re-ask the model.
            if cancelled.load(Ordering::SeqCst) {
                return acc.cancelled();
            }
            let err = format!(
                "stream closed without finish_reason/[DONE] (received {} chars, {} tool call(s))",
                acc.content.chars().count(),
                acc.tool_calls.len()
            );
            let can_retry =
                attempt < STREAM_MAX_RETRIES && (opts.task_id.is_none() || acc.retry_is_safe());
            last_err = Some(err.clone());
            if can_retry {
                announce_stream_retry(app, &opts, &acc.content, &acc.reasoning_content);
                if cancellable_sleep(Duration::from_millis(retry_backoff_ms(attempt)), cancelled)
                    .await
                {
                    return acc.cancelled();
                }
                continue;
            }
            emit_request_error(app, &opts, &err);
            return Err(err);
        }

        // ── Empty completion ────────────────────────────────────────────────
        // `[DONE]` + usage with no content and no tool call: a relay closed an
        // aborted generation mid-answer (observed after a large prompt, right
        // after a mission report is injected). Nothing usable arrived, so this
        // is not an answer — retry while attempts remain, then fail loudly
        // instead of letting the turn end on an empty reply.
        if is_empty_completion(&acc.content, &acc.tool_calls) {
            if cancelled.load(Ordering::SeqCst) {
                return acc.cancelled();
            }
            let err = format!(
                "empty completion: no content and no tool call (finish_reason: {}, {} reasoning char(s))",
                if acc.finish_reason.is_empty() {
                    "(none)"
                } else {
                    acc.finish_reason.as_str()
                },
                acc.reasoning_content.chars().count()
            );
            last_err = Some(err.clone());
            if attempt < STREAM_MAX_RETRIES {
                announce_stream_retry(app, &opts, &acc.content, &acc.reasoning_content);
                if cancellable_sleep(Duration::from_millis(retry_backoff_ms(attempt)), cancelled)
                    .await
                {
                    return acc.cancelled();
                }
                continue;
            }
            emit_request_error(app, &opts, &err);
            return Err(err);
        }

        // Sub-agent mode: clear tool_calls if the LLM never signalled tool use
        if !acc.got_tool_calls && opts.task_id.is_some() {
            acc.tool_calls.clear();
        }

        return Ok(acc.into_result());
    }

    Err(last_err.unwrap_or_else(|| "stream request failed after retries".to_string()))
}

/// Thin wrapper used by the main agent (preserves existing call sites).
pub(crate) async fn stream_request(
    app: &AppHandle,
    client: &Client,
    url: &str,
    api_key: &str,
    req_body: Value,
    cancelled: &AtomicBool,
    usage_max_tokens: Option<u32>,
    ds_format: bool,
    headers: &[(String, String)],
    session_id: Option<&str>,
    turn_id: Option<&str>,
    progress: Option<&dyn crate::turn::TurnProgressSink>,
) -> Result<StreamResult, String> {
    stream_llm_request(
        app,
        client,
        url,
        api_key,
        req_body,
        cancelled,
        StreamOptions {
            token_event: crate::events::CHAT_TOKEN,
            task_id: None,
            session_id,
            turn_id,
            reasoning_event: Some(crate::events::CHAT_REASONING_TOKEN),
            emit_usage: true,
            emit_tokens: true,
            emit_errors: true,
            usage_max_tokens,
            ds_format,
            headers,
            progress,
        },
    )
    .await
}

/// Log interaction to database
pub(crate) fn log_interaction(
    db: &rusqlite::Connection,
    session_id: &str,
    interaction_type: &str,
    actor: &str,
    action_name: &str,
    input_data: String,
    output_data: String,
    error_message: Option<String>,
    duration_ms: i64,
    metadata: Option<String>,
) {
    let _ = db::save_interaction_log(
        db,
        session_id,
        interaction_type,
        actor,
        action_name,
        &input_data,
        &output_data,
        error_message.as_deref(),
        duration_ms,
        metadata.as_deref(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::Instant;

    /// The answer arrives as bytes and the network chooses where a chunk ends,
    /// not the text: a 3-byte 汉字 straddling two chunks used to decode as two
    /// U+FFFD in the middle of the reply, which the turn then stored that way.
    /// Splitting a *byte* buffer on `\n` cannot hit this, because a newline is
    /// never part of a multi-byte character.
    #[test]
    fn sse_lines_survive_a_split_multibyte_character() {
        let payload = "data: {\"content\":\"你好世界\"}\n".repeat(3);
        let bytes = payload.as_bytes();

        // Every possible cut, including the ones that land inside each
        // character of every line.
        for split in 0..=bytes.len() {
            let mut buffer: Vec<u8> = Vec::new();
            buffer.extend_from_slice(&bytes[..split]);
            let mut lines = take_sse_lines(&mut buffer);
            buffer.extend_from_slice(&bytes[split..]);
            lines.extend(take_sse_lines(&mut buffer));

            assert!(buffer.is_empty(), "cut at {split} left a line behind");
            assert_eq!(lines.len(), 3, "cut at {split} lost a line");
            for line in &lines {
                let payload = line
                    .trim()
                    .strip_prefix("data:")
                    .unwrap_or_else(|| panic!("cut at {split}: no data prefix in {line:?}"))
                    .trim_start();
                let value: Value = serde_json::from_str(payload)
                    .unwrap_or_else(|err| panic!("cut at {split} broke the JSON: {err}"));
                assert_eq!(value["content"], "你好世界", "cut at {split} mangled it");
            }
        }
    }

    /// A line whose newline has not arrived stays in the buffer, so the caller
    /// can decode a genuinely truncated tail separately.
    #[test]
    fn sse_lines_hold_a_partial_line_back() {
        let mut buffer: Vec<u8> = Vec::new();
        buffer.extend_from_slice(b"data: {\"content\":\"one\"}\ndata: {\"con");
        let lines = take_sse_lines(&mut buffer);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].trim(), "data: {\"content\":\"one\"}");
        assert_eq!(String::from_utf8(buffer).unwrap(), "data: {\"con");
    }

    /// `\r\n` endings still arrive whole; the carriage return is removed by the
    /// `trim` the loop already does.
    #[test]
    fn sse_lines_keep_crlf_for_the_existing_trim() {
        let mut buffer: Vec<u8> = Vec::new();
        buffer.extend_from_slice(b"data: {\"content\":\"a\"}\r\n");
        assert_eq!(take_sse_lines(&mut buffer)[0].trim(), "data: {\"content\":\"a\"}");
    }

    /// A relay that omits `index` but sends ids: two calls of one response used
    /// to collapse into slot 0 — the second name overwrote the first and both
    /// `arguments` strings were concatenated into invalid JSON.
    #[test]
    fn parallel_tool_calls_without_index_stay_apart() {
        let mut calls = Vec::new();
        accumulate_tool_call_delta(
            &mut calls,
            &json!({
                "id": "call_a",
                "function": {"name": "file_actions", "arguments": "{\"action\":\"read\""}
            }),
        );
        accumulate_tool_call_delta(
            &mut calls,
            &json!({
                "id": "call_b",
                "function": {"name": "run_shell", "arguments": "{\"code\":\"ls\""}
            }),
        );
        accumulate_tool_call_delta(
            &mut calls,
            &json!({"id": "call_a", "function": {"arguments": ",\"path\":\"x\"}"}}),
        );
        accumulate_tool_call_delta(
            &mut calls,
            &json!({"id": "call_b", "function": {"arguments": "}"}}),
        );

        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].0, "call_a");
        assert_eq!(calls[0].1, "file_actions");
        assert_eq!(calls[0].2, "{\"action\":\"read\",\"path\":\"x\"}");
        assert_eq!(calls[1].0, "call_b");
        assert_eq!(calls[1].1, "run_shell");
        assert_eq!(calls[1].2, "{\"code\":\"ls\"}");
    }

    /// A single-call relay whose later deltas carry arguments only (no index,
    /// no id) keeps feeding the one call it already opened.
    #[test]
    fn an_indexless_argument_delta_feeds_the_call_it_belongs_to() {
        let mut calls = Vec::new();
        accumulate_tool_call_delta(
            &mut calls,
            &json!({"id": "call_only", "function": {"name": "run_shell", "arguments": "{\"code\":"}}),
        );
        accumulate_tool_call_delta(
            &mut calls,
            &json!({"function": {"arguments": "\"ls\"}"}}),
        );
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "call_only");
        assert_eq!(calls[0].1, "run_shell");
        assert_eq!(calls[0].2, "{\"code\":\"ls\"}");
    }

    /// `index` is used when present, and a value no round could have is
    /// dropped instead of growing the vector up to it.
    #[test]
    fn a_bogus_tool_call_index_is_bounded() {
        let mut calls = Vec::new();
        accumulate_tool_call_delta(
            &mut calls,
            &json!({
                "index": 4_000_000,
                "id": "call_x",
                "function": {"name": "run_shell", "arguments": "{}"}
            }),
        );
        assert!(
            calls.is_empty(),
            "a huge index must not allocate slots up to it"
        );

        accumulate_tool_call_delta(
            &mut calls,
            &json!({"index": 0, "id": "call_ok", "function": {"name": "calculator"}}),
        );
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].1, "calculator");
    }

    /// The name arrives either repeated in full on every delta or split across
    /// them; both have to end at the same complete name.
    #[test]
    fn a_fragmented_tool_name_is_joined_not_overwritten() {
        let mut fragmented = String::new();
        merge_tool_name(&mut fragmented, "file_");
        merge_tool_name(&mut fragmented, "actions");
        assert_eq!(fragmented, "file_actions");

        let mut repeated = String::new();
        merge_tool_name(&mut repeated, "run_shell");
        merge_tool_name(&mut repeated, "run_shell");
        assert_eq!(repeated, "run_shell");

        // A shorter prefix of what is already there is the beginning again.
        let mut grown = String::new();
        merge_tool_name(&mut grown, "file_actions");
        merge_tool_name(&mut grown, "file_");
        assert_eq!(grown, "file_actions");
    }

    /// The depth a turn runs with is resolved per model first, then from the
    /// legacy global switch, then left to the provider. A turn freezes this in
    /// its config and publishes it (`TurnState` / `ActiveTurnInfo` /
    /// `TurnSnapshot`), so this ordering is the contract the toolbar restores
    /// from when a conversation comes back into front.
    #[test]
    fn reasoning_effort_resolution_order() {
        let mut config = crate::AppConfig::default();
        config.model_reasoning_effort.insert("m".into(), "high".into());
        assert_eq!(resolve_reasoning_effort(&config, "m"), Some("high"));

        // Every other model falls back to the legacy global value.
        config.model_settings.reasoning_effort = "low".into();
        assert_eq!(resolve_reasoning_effort(&config, "other"), Some("low"));
        assert_eq!(resolve_reasoning_effort(&config, "m"), Some("high"));

        // A value outside the whitelist is dropped, never forwarded.
        config
            .model_reasoning_effort
            .insert("bad".into(), "thinking".into());
        assert_eq!(resolve_reasoning_effort(&config, "bad"), None);

        // Nothing configured: the provider applies its own default.
        let empty = crate::AppConfig::default();
        assert_eq!(resolve_reasoning_effort(&empty, "m"), None);
    }
    /// Helper: the effort `apply_reasoning_config` puts on the wire for one
    /// (model, base_url, user choice), with nothing else configured.
    fn sent_effort(model: &str, base_url: &str, choice: &str) -> Option<String> {
        thinking_request(model, base_url, choice).effort
    }

    /// Every depth of every model in the catalogue resolves to a depth that
    /// model lists — the adaptation can never produce a rejected value.
    #[test]
    fn every_adapted_depth_is_one_the_model_lists() {
        let choices = ["off", "low", "medium", "high", "max"];
        let mut checked = 0;
        for entry in crate::model_metadata::embedded_entries() {
            if entry.reasoning_efforts.is_empty() {
                continue;
            }
            let listed: Vec<String> = entry
                .reasoning_efforts
                .iter()
                .map(|e| e.to_ascii_lowercase())
                .collect();
            for choice in choices {
                // This entry's own list, not the fullest one sharing its key.
                let sent = adapt_to_catalog(&entry.reasoning_efforts, choice)
                    .map(str::to_string);
                if let Some(sent) = &sent {
                    assert!(
                        listed.contains(sent),
                        "{}: {choice:?} was sent as {sent}, which it does not list ({listed:?})",
                        entry.model_name
                    );
                }
            }
            checked += 1;
        }
        assert!(checked > 100, "only {checked} models carry a depth list");
    }

    /// The five providers this work started from, each against the list its
    /// catalogue entry carries.
    #[test]
    fn depths_follow_each_catalogue_entry() {
        // GLM 5.3 lists low / high / max and cannot stop thinking.
        assert_eq!(sent_effort("glm-5.3", "", "low").as_deref(), Some("low"));
        assert_eq!(sent_effort("GLM-5.3", "", "medium").as_deref(), Some("high"));
        assert_eq!(sent_effort("glm-5.3", "", "max").as_deref(), Some("max"));
        assert_eq!(sent_effort("glm-5.3", "", "off"), None);

        // Kimi K3.1 Pro lists low / high / max / none and, per the catalogue,
        // can be switched off.
        assert_eq!(sent_effort("kimi-k3.1-pro", "", "medium").as_deref(), Some("high"));
        assert_eq!(sent_effort("kimi-k3.1-pro", "", "off").as_deref(), Some("none"));

        // Qwen4-Max lists low / high / none / xhigh: max is served by xhigh.
        assert_eq!(sent_effort("qwen4-max", "", "medium").as_deref(), Some("high"));
        assert_eq!(sent_effort("qwen4-max", "", "max").as_deref(), Some("xhigh"));

        // MiniMax M4 has all five depths.
        assert_eq!(sent_effort("minimax-m4", "", "medium").as_deref(), Some("medium"));
        assert_eq!(sent_effort("minimax-m4", "", "off"), None);

        // DeepSeek V4 Pro: the fuller list of its dated revision answers.
        assert_eq!(sent_effort("deepseek-v4-pro", "", "low").as_deref(), Some("low"));
        assert_eq!(sent_effort("deepseek-v4-pro", "", "max").as_deref(), Some("max"));
        assert_eq!(sent_effort("deepseek-v4-pro", "", "off").as_deref(), Some("none"));
    }

    /// A model switched by a toggle alone gets no depth, whatever is chosen.
    #[test]
    fn a_toggle_only_model_is_sent_no_depth() {
        let toggle = crate::model_metadata::embedded_entries()
            .into_iter()
            .find(|entry| entry.reasoning_mode == "toggle")
            .expect("the catalogue lists toggle models");
        assert_eq!(sent_effort(&toggle.model_name, "", "high"), None);
    }

    /// A model the catalogue does not know gets the choice as it stands, so a
    /// model newer than the catalogue still works.
    #[test]
    fn an_unknown_model_gets_the_choice_unchanged() {
        assert_eq!(sent_effort("brand-new-model", "", "low").as_deref(), Some("low"));
        assert_eq!(sent_effort("brand-new-model", "", "max").as_deref(), Some("max"));
        assert_eq!(sent_effort("brand-new-model", "", "off").as_deref(), Some("none"));
        assert_eq!(sent_effort("brand-new-model", "", "nonsense"), None);
    }

    /// Qwen is switched through `enable_thinking` in addition to any depth;
    /// other providers never see that field.
    #[test]
    fn qwen_is_switched_through_enable_thinking() {
        let on = thinking_request("qwen4-max", "", "high");
        assert_eq!(on.enable_thinking, Some(true));
        let off = thinking_request("qwen4-max", "", "off");
        assert_eq!(off.enable_thinking, Some(false));

        // The endpoint host recognises a Qwen model served under another id.
        let host = thinking_request("m", "https://dashscope.aliyuncs.com/compatible-mode/v1", "off");
        assert_eq!(host.enable_thinking, Some(false));

        assert_eq!(thinking_request("glm-5.3", "", "high").enable_thinking, None);
        assert_eq!(thinking_request("gpt-5", "https://api.openai.com/v1", "high").enable_thinking, None);
    }

    #[test]
    fn legacy_effort_spellings_still_resolve() {
        let mut config = crate::AppConfig::default();
        config.model_reasoning_effort.insert("m".into(), " MINIMAL ".into());
        assert_eq!(resolve_reasoning_effort(&config, "m"), Some("minimal"));
        config.model_reasoning_effort.insert("m".into(), "xhigh".into());
        assert_eq!(resolve_reasoning_effort(&config, "m"), Some("xhigh"));
        // Both are depths of their own where the model lists them, and are
        // adapted where it does not. A model the catalogue does not know is
        // sent the control's canonical spelling, and `minimal` is not one of
        // them.
        assert_eq!(sent_effort("brand-new-model", "", "minimal").as_deref(), Some("low"));
        assert_eq!(sent_effort("seed-2.0-lite", "", "minimal").as_deref(), Some("minimal"));
        assert_eq!(sent_effort("glm-5.3", "", "minimal").as_deref(), Some("low"));
        assert_eq!(sent_effort("deepseek-v4-pro", "", "xhigh").as_deref(), Some("max"));
    }

    #[test]
    fn apply_reasoning_config_puts_the_adapted_fields_on_the_wire() {
        let mut config = crate::AppConfig::default();
        config.model_reasoning_effort.insert("glm-5.3".into(), "medium".into());
        config.model_reasoning_effort.insert("qwen4-max".into(), "off".into());

        let mut glm = serde_json::json!({ "model": "glm-5.3" });
        let sent = apply_reasoning_config(&mut glm, &config, "glm-5.3", "");
        assert_eq!(sent.as_deref(), Some("high"));
        assert_eq!(glm["reasoning_effort"], "high");
        assert!(glm.get("enable_thinking").is_none());

        let mut qwen = serde_json::json!({ "model": "qwen4-max" });
        apply_reasoning_config(&mut qwen, &config, "qwen4-max", "");
        assert_eq!(qwen["reasoning_effort"], "none");
        assert_eq!(qwen["enable_thinking"], false);
    }

    #[test]
    fn kimi_gets_its_documented_request_limits() {
        let mut config = crate::AppConfig::default();
        let mut body = serde_json::json!({ "temperature": 0.7 });
        apply_reasoning_config(&mut body, &config, "kimi-k3.1-pro", "");
        assert_eq!(body["max_tokens"], 16_000);
        assert!(body.get("temperature").is_none());

        // A limit the caller already set is left alone.
        let mut capped = serde_json::json!({ "max_tokens": 32_000 });
        apply_reasoning_config(&mut capped, &config, "kimi-k3.1-pro", "");
        assert_eq!(capped["max_tokens"], 32_000);

        let mut other = serde_json::json!({ "temperature": 0.2 });
        apply_reasoning_config(&mut other, &config, "glm-5.3", "");
        assert_eq!(other["temperature"], 0.2);
        assert!(other.get("max_tokens").is_none());
    }

    #[test]
    fn parallel_tool_calls_follows_the_switch_only_when_tools_are_sent() {
        let mut with_tools = serde_json::json!({ "tools": [{ "type": "function" }] });
        apply_parallel_tool_calls(&mut with_tools, true);
        assert_eq!(with_tools["parallel_tool_calls"], true);
        // Off is written out, not omitted: a provider that defaults to true
        // must be told to stop emitting calls the round would only queue.
        apply_parallel_tool_calls(&mut with_tools, false);
        assert_eq!(with_tools["parallel_tool_calls"], false);

        // No tools array, or an empty one: the field is not written at all.
        let mut tool_less = serde_json::json!({ "model": "m" });
        apply_parallel_tool_calls(&mut tool_less, true);
        assert!(tool_less.get("parallel_tool_calls").is_none());

        let mut empty = serde_json::json!({ "tools": [] });
        apply_parallel_tool_calls(&mut empty, true);
        assert!(empty.get("parallel_tool_calls").is_none());
    }

    #[test]
    fn a_rejected_parallel_tool_calls_field_is_recognised() {
        assert!(is_parallel_tool_calls_rejection(
            "HTTP 400: Invalid JSON payload received. Unknown name \
             \"parallel_tool_calls\": Cannot find field."
        ));
        assert!(!is_parallel_tool_calls_rejection(
            "HTTP 400: Invalid value for 'temperature': must be <= 2"
        ));
    }
}

