// Extracted from `lib.rs`. Kept reachable as `crate::<Name>` through the
// re-exports in `lib.rs`, so no caller changed.
use crate::logger::LoggerOutput;
use crate::providers::model_metadata::ModelMetadata;
use crate::turn_guard;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
/// Tool ids that no longer exist in the tool set.
///
/// They can still linger in a persisted `selected_tools` (the knowledge graph
/// tool was removed, its client now lives in the standalone `knowledge-graph`
/// crate at `src/utils/knowledge_graph`; `run_cmd` was merged into
/// `run_shell`; `experience` was removed with the global experience vault).
/// Dropping them on load / save / read keeps the prompt, the dispatcher and
/// the Tools panel free of phantom tools.
pub const RETIRED_TOOL_IDS: [&str; 3] = ["knowledge_graph", "run_cmd", "experience"];

/// Tool ids that moved into another tool.
///
/// A selection carrying the old id follows it instead of losing the capability
/// (`run_cmd` was merged into `run_shell`, so a config that only ever had
/// `run_cmd` keeps the ability to run something), and is de-duplicated after.
pub const TOOL_ID_MIGRATIONS: [(&str, &str); 1] = [("run_cmd", "run_shell")];

/// Tools that self-evolution mode always keeps enabled.
///
/// The assistant must be able to edit its own skills (`file_actions`) and to
/// remember what it learned (`memory`). While the mode is on they cannot be
/// switched off — not from the Tools panel and not by hand-editing `config.json`.
pub const SELF_EVOLUTION_REQUIRED_TOOLS: [&str; 2] = ["file_actions", "memory"];

/// How many workspaces `AppConfig::workspace_history` keeps.
///
/// The Settings dropdown is a shortcut, not an archive: ten entries cover the
/// handful of projects one usually moves between without becoming a list
/// nobody scans.
pub const WORKSPACE_HISTORY_LIMIT: usize = 10;

/// Default number of tool calls of one round that run at the same time.
///
/// Four is enough to overlap the common batch (a handful of file reads, one
/// search, one build or MCP round trip) without turning a round into a fan-out
/// that saturates the machine or the provider's rate limit.
pub const DEFAULT_MAX_PARALLEL_TOOLS: u32 = 4;

/// Hard ceiling for `AppConfig::max_parallel_tools`.
pub const MAX_PARALLEL_TOOLS: u32 = 8;

pub(crate) fn default_max_parallel_tools() -> u32 {
    DEFAULT_MAX_PARALLEL_TOOLS
}

/// One extra HTTP header sent with every upstream model request.
///
/// Header names are case-insensitive; the value is forwarded verbatim (after
/// validation in `crate::llm_complete::apply_request_headers`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RequestHeader {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelSettings {
    #[serde(default)]
    pub temperature: Option<f64>,
    #[serde(default)]
    pub top_p: Option<f64>,
    #[serde(default)]
    pub reasoning_effort: String,
    #[serde(default)]
    pub max_tokens: Option<u32>,
    #[serde(default)]
    pub max_complete_tokens: Option<u32>,
}

impl Default for ModelSettings {
    fn default() -> Self {
        Self {
            temperature: None,
            top_p: None,
            reasoning_effort: String::new(),
            max_tokens: None,
            max_complete_tokens: None,
        }
    }
}

/// The human-tone layer ("voice"): a short block of style rules appended to the
/// end of the system prompt, plus the transcript-side typing cadence.
///
/// It changes *how* the assistant says something, never *what* is true: the
/// block itself carries the exception for code, commands and risky operations.
/// Rendered from config only, so the system prompt stays byte-identical
/// between turns (prompt-cache friendly); `enabled = false` pushes nothing at
/// all, which keeps a turn byte-identical to a build without the feature.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoiceConfig {
    #[serde(default = "crate::update::default_true")]
    pub enabled: bool,
    /// How much warmth the rules allow: `restrained`, `natural` (default) or
    /// `warm`. Stored as a string so an old config cannot fail to parse; an
    /// unknown value renders the `natural` tier.
    #[serde(default)]
    pub intensity: String,
    /// Current mood preset: `calm`, `warm`, `cheerful`, `low`, `focused`.
    /// Empty or unknown = no mood line at all.
    #[serde(default)]
    pub mood: String,
    /// Open the conversation unprompted once the chat has gone quiet — an
    /// unfinished plan, a long silence, a late hour. Read only while `enabled`
    /// is on; the timing rules (quiet hours, daily budget, decay after two
    /// ignored lines) live in `src/initiative.ts` because they are decisions
    /// about the screen, not about the prompt.
    #[serde(default = "crate::update::default_true")]
    pub proactive: bool,
}

impl Default for VoiceConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            intensity: "natural".into(),
            mood: String::new(),
            proactive: true,
        }
    }
}

impl VoiceConfig {
    /// The tier index the prompt renderer understands: `0` restrained,
    /// `1` natural, `2` warm.
    pub fn tier(&self) -> u8 {
        match self.intensity.trim().to_ascii_lowercase().as_str() {
            "restrained" => 0,
            "warm" => 2,
            _ => 1,
        }
    }

    /// Drop values this build does not implement, so a hand-edited config or a
    /// restored backup cannot render a tier / mood the prompt has no words for.
    pub(crate) fn normalize(&mut self) {
        let intensity = self.intensity.trim().to_ascii_lowercase();
        self.intensity = match intensity.as_str() {
            "restrained" | "natural" | "warm" => intensity,
            _ => "natural".into(),
        };
        let mood = self.mood.trim().to_ascii_lowercase();
        self.mood = match mood.as_str() {
            "calm" | "warm" | "cheerful" | "low" | "focused" => mood,
            _ => String::new(),
        };
    }
}

/// Local voice dictation (Settings → System → 语音输入).
///
/// Picks the voice capsule's engine: `local` runs SenseVoice-Small int8
/// through sherpa-onnx inside this process (`crate::asr`), `system` drives the
/// OS dictation adapters (Windows `Win+H`, macOS `startDictation:`). Values are
/// ids, not free text, so a hand-edited `config.json` falls back instead of
/// failing to parse; [`VoiceInputConfig::normalize`] enforces that on every
/// write and the readers trust it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoiceInputConfig {
    /// Master switch (Settings → Voice): off hides the titlebar microphone
    /// entry and refuses to open the capsule or start a dictation round.
    #[serde(default = "crate::update::default_true")]
    pub enabled: bool,
    /// `local` (default) or `system`.
    #[serde(default = "default_voice_input_engine")]
    pub engine: String,
    /// SenseVoice language hint: `auto` (default) or one of `zh`, `en`, `ja`,
    /// `ko`, `yue` — anything else is normalised back to `auto`.
    #[serde(default = "default_voice_input_language")]
    pub language: String,
    /// Inverse text normalization (punctuation, numbers) inside SenseVoice.
    #[serde(default = "crate::update::default_true")]
    pub use_itn: bool,
    /// Inference threads for the recognizer, clamped to `1..=8` (2 default).
    #[serde(default = "default_voice_input_threads")]
    pub num_threads: u32,
    /// Auto-listen again after each answer (continuous conversation loop),
    /// true by default; the capsule's footer toggle writes back to it.
    #[serde(default = "crate::update::default_true")]
    pub continuous: bool,
    /// Capsule microphone-toggle shortcut in canonical `Ctrl+Shift+M` form;
    /// must include Ctrl, Alt or Meta. Empty = shortcut disabled. Anything
    /// else is normalised back to `Ctrl+M`.
    #[serde(default = "default_voice_input_toggle_shortcut")]
    pub toggle_shortcut: String,
}

fn default_voice_input_engine() -> String {
    "local".into()
}

fn default_voice_input_language() -> String {
    "auto".into()
}

fn default_voice_input_threads() -> u32 {
    2
}

fn default_voice_input_toggle_shortcut() -> String {
    "Ctrl+M".into()
}

impl Default for VoiceInputConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            engine: default_voice_input_engine(),
            language: default_voice_input_language(),
            use_itn: true,
            num_threads: default_voice_input_threads(),
            continuous: true,
            toggle_shortcut: default_voice_input_toggle_shortcut(),
        }
    }
}

impl VoiceInputConfig {
    pub(crate) fn normalize(&mut self) {
        let engine = self.engine.trim().to_ascii_lowercase();
        self.engine = match engine.as_str() {
            "local" | "system" => engine,
            _ => "local".into(),
        };
        let language = self.language.trim().to_ascii_lowercase();
        self.language = match language.as_str() {
            "zh" | "en" | "ja" | "ko" | "yue" => language,
            _ => "auto".into(),
        };
        self.num_threads = self.num_threads.clamp(1, 8);
        self.toggle_shortcut = normalize_toggle_shortcut(&self.toggle_shortcut);
    }
}

/// Canonicalise the capsule mic shortcut into `Ctrl+Alt+Shift+Meta+Key`;
/// empty stays empty (disabled), anything invalid falls back to the default.
/// Mirrors `src/utils/shortcut.ts`.
fn normalize_toggle_shortcut(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut meta = false;
    let mut key: Option<String> = None;
    for raw in trimmed.split('+') {
        let token = raw.trim().to_ascii_lowercase();
        if token.is_empty() {
            return default_voice_input_toggle_shortcut();
        }
        match token.as_str() {
            "ctrl" | "control" | "⌃" => ctrl = true,
            "alt" | "option" | "opt" | "⌥" => alt = true,
            "shift" | "⇧" => shift = true,
            "meta" | "cmd" | "command" | "super" | "win" | "⌘" => meta = true,
            _ => {
                if key.is_some() {
                    return default_voice_input_toggle_shortcut();
                }
                match canonical_shortcut_key(&token) {
                    Some(canonical) => key = Some(canonical),
                    None => return default_voice_input_toggle_shortcut(),
                }
            }
        }
    }
    let key = match key {
        Some(key) => key,
        None => return default_voice_input_toggle_shortcut(),
    };
    if !(ctrl || alt || meta) {
        return default_voice_input_toggle_shortcut();
    }
    let mut parts: Vec<String> = Vec::new();
    if ctrl {
        parts.push("Ctrl".into());
    }
    if alt {
        parts.push("Alt".into());
    }
    if shift {
        parts.push("Shift".into());
    }
    if meta {
        parts.push("Meta".into());
    }
    parts.push(key);
    parts.join("+")
}

fn canonical_shortcut_key(token: &str) -> Option<String> {
    let named = match token {
        "space" => Some("Space"),
        "enter" => Some("Enter"),
        "tab" => Some("Tab"),
        "backspace" => Some("Backspace"),
        "delete" => Some("Delete"),
        "insert" => Some("Insert"),
        "home" => Some("Home"),
        "end" => Some("End"),
        "pageup" => Some("PageUp"),
        "pagedown" => Some("PageDown"),
        "arrowup" => Some("ArrowUp"),
        "arrowdown" => Some("ArrowDown"),
        "arrowleft" => Some("ArrowLeft"),
        "arrowright" => Some("ArrowRight"),
        _ => None,
    };
    if let Some(name) = named {
        return Some(name.to_string());
    }
    if token.len() == 1 && token.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Some(token.to_ascii_uppercase());
    }
    if let Some(rest) = token.strip_prefix('f') {
        if let Ok(n) = rest.parse::<u8>() {
            if (1..=12).contains(&n) {
                return Some(format!("F{n}"));
            }
        }
    }
    None
}

/// Injection checks (Settings → Security).
///
/// The probe itself (an endpoint that silently rewrites the prompt) is a
/// manual button; this struct only configures the passive per-request
/// accounting that runs while a conversation is live.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecurityConfig {
    /// Count the user-role characters of every request and compare the
    /// provider's reported prompt tokens against the local estimate. Off means
    /// the three accounting columns stay NULL and the report has no rows.
    #[serde(default = "crate::update::default_true")]
    pub user_injection_check: bool,
    /// Tokens a round may exceed the local prompt estimate before the round is
    /// reported as carrying content this app never sent. Clamped where it is
    /// read, so a hand-edited `config.json` cannot make every round fail.
    #[serde(default = "default_user_injection_threshold")]
    pub user_injection_threshold: u32,
}

fn default_user_injection_threshold() -> u32 {
    // Above the noise of a different tokenizer: cl100k and a provider's own
    // vocabulary drift by a few percent on one round, and 128 tokens was too
    // tight once a Chinese round was compared across turns.
    256
}

impl Default for SecurityConfig {
    fn default() -> Self {
        Self {
            user_injection_check: true,
            user_injection_threshold: default_user_injection_threshold(),
        }
    }
}

/// Where a backup archive goes: the local disk or a WebDAV collection.
///
/// `target` is the config spelling of `crate::storage::StorageKind`
/// (`"local"` / `"webdav"`). It is a plain string on purpose: a hand-edited
/// `config.json` with an unknown value falls back to the local target instead
/// of failing to parse the whole config.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct BackupConfig {
    pub target: String,
    /// Local target directory; blank = `<app-data>/backups`.
    pub local_dir: String,
    /// WebDAV target (used when `target` is `"webdav"`).
    pub webdav: WebDavTarget,
    /// Keep only the newest N backups on the target (`None` = keep all).
    pub keep: Option<u32>,
    /// Automatic backup interval in hours (`None` / `0` = off). While the app
    /// runs, the scheduler writes one archive to the target at most once per
    /// this many hours; the last attempt lives in `<app-data>/backup-auto.json`,
    /// not here, so a background backup never rewrites `config.json`.
    pub auto_hours: Option<u32>,
}

impl Default for BackupConfig {
    fn default() -> Self {
        Self {
            target: "local".to_string(),
            local_dir: String::new(),
            webdav: WebDavTarget::default(),
            keep: None,
            auto_hours: None,
        }
    }
}

impl BackupConfig {
    /// Does the config select the WebDAV target? Anything that is not
    /// `"webdav"` is the local target.
    pub fn is_webdav(&self) -> bool {
        self.target.trim().eq_ignore_ascii_case("webdav")
    }

    /// The directory the local target writes into.
    pub fn local_root(&self, app_data_dir: &std::path::Path) -> std::path::PathBuf {
        let dir = self.local_dir.trim();
        if dir.is_empty() {
            app_data_dir.join("backups")
        } else {
            std::path::PathBuf::from(dir)
        }
    }
}

/// A WebDAV collection that holds the backups.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct WebDavTarget {
    /// Base collection URL, e.g. `https://dav.example.com/remote.php/dav/files/me`.
    pub url: String,
    pub username: String,
    /// Sealed in `config.json` like the API key (`crate::secret`).
    #[serde(with = "crate::secret::sealed_string")]
    pub password: String,
    /// Collection below `url` that holds the backups (blank = `url` itself).
    pub remote_dir: String,
    /// Send the password over plain `http://` — off by default: Basic auth over
    /// http hands the credentials to anyone on the path.
    pub allow_insecure_http: bool,
}

impl Default for WebDavTarget {
    fn default() -> Self {
        Self {
            url: String::new(),
            username: String::new(),
            password: String::new(),
            remote_dir: "rabbit-chat-studio".to_string(),
            allow_insecure_http: false,
        }
    }
}

/// One OpenAI-compatible endpoint plus the model-name patterns that route to
/// it (Settings → API → providers). The first profile with a matching pattern
/// supplies the base URL and the API key for a request; a model that matches
/// nothing keeps using `api_base_url` / `api_key`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(default)]
pub struct ProviderProfile {
    /// Stable id for the settings list (never interpreted by the backend).
    pub id: String,
    /// Display name shown in the settings list.
    pub name: String,
    /// OpenAI-compatible base URL, e.g. `https://api.moonshot.cn/v1`.
    pub base_url: String,
    /// Sealed in `config.json` like the default API key.
    #[serde(with = "crate::secret::sealed_string")]
    pub api_key: String,
    /// Model-name patterns: an exact id (`deepseek-chat`) or a `*` wildcard
    /// (`kimi-*`), case-insensitive.
    pub models: Vec<String>,
}

impl ProviderProfile {
    /// Does one of this profile's patterns match the model id?
    pub fn matches(&self, model: &str) -> bool {
        self.models
            .iter()
            .any(|pattern| model_pattern_matches(pattern, model))
    }
}

/// `*` wildcard match over a model id, case-insensitive. Without a `*` the
/// whole id has to match; with one, the anchored head/tail (when present) must
/// agree and every middle part must appear in order — `kimi-*`, `*-turbo`,
/// `deepseek-*chat`.
pub(crate) fn model_pattern_matches(pattern: &str, model: &str) -> bool {
    let pattern = pattern.trim().to_ascii_lowercase();
    let model = model.trim().to_ascii_lowercase();
    if pattern.is_empty() || model.is_empty() {
        return false;
    }
    if !pattern.contains('*') {
        return pattern == model;
    }
    let parts: Vec<&str> = pattern.split('*').collect();
    let mut rest = model.as_str();
    let mut parts = parts.as_slice();
    // Anchored head: the pattern does not start with `*`.
    if !pattern.starts_with('*') {
        let head = parts[0];
        if !rest.starts_with(head) {
            return false;
        }
        rest = &rest[head.len()..];
        parts = &parts[1..];
    }
    // Anchored tail: the pattern does not end with `*`.
    let mut tail = None;
    if !pattern.ends_with('*') {
        tail = Some(parts[parts.len() - 1]);
        parts = &parts[..parts.len() - 1];
    }
    for part in parts {
        if part.is_empty() {
            continue;
        }
        match rest.find(part) {
            Some(pos) => rest = &rest[pos + part.len()..],
            None => return false,
        }
    }
    match tail {
        Some(tail) if !tail.is_empty() => rest.ends_with(tail),
        _ => true,
    }
}

/// Whether a fetched `/models` id passes a provider's model patterns: no
/// usable pattern (an empty list, or only blanks) keeps every id — nothing
/// asked to filter; otherwise at least one pattern has to match.
pub(crate) fn model_allowed_by_patterns(patterns: &[String], model: &str) -> bool {
    let mut has_pattern = false;
    for pattern in patterns {
        if pattern.trim().is_empty() {
            continue;
        }
        has_pattern = true;
        if model_pattern_matches(pattern, model) {
            return true;
        }
    }
    !has_pattern
}

/// The endpoint a request for one model goes to — the matched provider
/// profile, or the default `api_base_url` / `api_key` when nothing matched.
pub struct Endpoint<'a> {
    pub base_url: &'a str,
    pub api_key: &'a str,
    /// The profile that supplied the endpoint, `None` for the default.
    pub profile: Option<&'a ProviderProfile>,
}

impl AppConfig {
    /// Resolve the endpoint for a request sent with `model`: the first provider
    /// profile whose patterns match (a profile without a base URL is skipped),
    /// else the default endpoint.
    pub fn endpoint_for(&self, model: &str) -> Endpoint<'_> {
        if let Some(profile) = self
            .providers
            .iter()
            .find(|profile| !profile.base_url.trim().is_empty() && profile.matches(model))
        {
            return Endpoint {
                base_url: profile.base_url.trim(),
                api_key: &profile.api_key,
                profile: Some(profile),
            };
        }
        Endpoint {
            base_url: self.api_base_url.trim(),
            api_key: &self.api_key,
            profile: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub api_base_url: String,
    /// Written to `config.json` as `security:aesgcm:<base64>` and opened back
    /// to the plaintext key in memory — see `secret`. An older plaintext value
    /// is read as-is and sealed by the next write (`setup` forces one at
    /// startup when it sees one).
    #[serde(with = "crate::secret::sealed_string")]
    pub api_key: String,
    pub model: String,
    #[serde(default)]
    pub model_catalog: Vec<String>,
    #[serde(default)]
    pub model_settings: ModelSettings,
    /// How many of the newest assistant rounds keep their `reasoning_content`
    /// when the next request is built (`None` = keep every round, the default;
    /// `Some(k)` = blank the reasoning of everything older than the newest `k`
    /// that carry it — the field stays, as an empty string, because a provider
    /// rejects an assistant message without the key, see
    /// `providers::ensure_reasoning_passthrough`). A thinking model replays
    /// every earlier round's reasoning into each later round, and in a long
    /// turn that is the bulk of the prompt. Off by default because blanking
    /// costs a prompt-prefix break at the oldest blanked message — see
    /// `llm_complete::context::trim_old_reasoning` and the gate in
    /// `llm_complete::engine`.
    #[serde(default)]
    pub reasoning_replay_keep_rounds: Option<u32>,
    /// Cap, in characters, on every `description` string in an MCP tool's
    /// schema — the tool's own description and each parameter's — applied to
    /// the adapted function entry the model sees (whitespace collapsed, a
    /// longer text cut at a word boundary with an ellipsis; see
    /// `mcp::cap_description`). `None` (the default) advertises the server's
    /// schema verbatim. Servers in the firecrawl mould send descriptions of
    /// well over a thousand characters per tool and the schema rides in every
    /// request's cached prefix; capping it costs one prompt-prefix break when
    /// switched on, because the `tools` array is different bytes from then on.
    #[serde(default)]
    pub mcp_description_max_chars: Option<u32>,
    /// Wall-clock budget, in seconds, for one *foreground* MCP request round
    /// trip (`tools/call`, `tools/list`) — one number for the stdio pipe and
    /// the HTTP / SSE transports (`mcp::set_request_timeout_secs`). `0` means
    /// "use the default" (`mcp::DEFAULT_REQUEST_TIMEOUT_SECS`, 120 s); values
    /// above `mcp::MAX_REQUEST_TIMEOUT_SECS` are clamped. A *background* MCP
    /// task has its own budget (`llm_complete::BACKGROUND_DEFAULT_TIMEOUT_SECS`,
    /// 600 s) and does not read this. Settings → Advanced.
    #[serde(default = "crate::mcp::default_request_timeout_secs")]
    pub mcp_request_timeout_secs: u64,
    /// Per-request correlation: the chat session id is forwarded under this
    /// name on every upstream request. Blank/absent → `x-conversation-id`.
    #[serde(default)]
    pub conversation_id_header: Option<String>,
    /// Extra HTTP headers attached to every upstream model request (chat,
    /// sub-agents, model listing) — e.g. gateway routing or auth headers.
    #[serde(default)]
    pub custom_headers: Vec<RequestHeader>,
    /// Per-model context window (tokens). Auto-filled from `/models` when the
    /// provider reports one; otherwise set manually in Settings as a fallback.
    #[serde(default)]
    pub model_context_lengths: HashMap<String, u32>,
    /// Per-model capabilities (tools / reasoning / vision / files …) learned
    /// from the public llm-metadata catalogue when the model list was
    /// refreshed. Keyed by the remote model id; `model_name` inside the value
    /// is the catalogue entry it was matched to. Informational only — never
    /// sent upstream.
    #[serde(default)]
    pub model_metadata: HashMap<String, ModelMetadata>,
    /// Per-model reasoning effort ("thinking depth") picked in the chat
    /// toolbar. Keyed by the model id the request is sent with; the value is
    /// mapped onto the levels the provider accepts before it is sent (see
    /// `llm_client::adapt_reasoning_effort`) and must be one of `off`, `low`,
    /// `medium`, `high`, `max` (`minimal` and `xhigh` are accepted from older
    /// files). Absent/empty = let the provider decide; falls back to
    /// `model_settings.reasoning_effort`.
    #[serde(default)]
    pub model_reasoning_effort: HashMap<String, String>,
    /// Per-model provider override for the compatibility layer
    /// (`crate::providers::resolve`): a model id mapped to an adapter id
    /// (`openai`, `deepseek`, `qwen`, `kimi`, `gemini`, `minimax`, `glm`). Absent = the
    /// adapter is inferred
    /// from the model id and the endpoint host. Only needed for a model id that
    /// carries no vendor name on an endpoint whose host carries none either.
    #[serde(default)]
    pub model_providers: HashMap<String, String>,
    /// Provider profiles (Settings → API): several OpenAI-compatible endpoints,
    /// each with its own Base URL, API key and model-name patterns. A request's
    /// endpoint is resolved from the model it is sent with
    /// (`AppConfig::endpoint_for`); models that match no profile keep
    /// `api_base_url` / `api_key`.
    #[serde(default)]
    pub providers: Vec<ProviderProfile>,
    #[serde(default)]
    pub system_message: String,
    /// "Accuracy rules" (Settings → System, off by default): the fixed prompt
    /// block about evidence, data, citations and open items, appended right
    /// after `system_message` on every request. The wording lives in
    /// `prompt.rs::accuracy_guidelines_block` and follows the interface
    /// language; this flag only lets it in, so off pushes zero bytes.
    #[serde(default)]
    pub accuracy_guidelines: bool,
    /// Human-tone layer ("voice", Settings → System). Appended to the END of
    /// the system prompt: it renders from config only, so the byte-identical
    /// prefix every turn needs survives, and instructions closest to the
    /// conversation carry the most weight.
    #[serde(default)]
    pub voice: VoiceConfig,
    /// Voice input engine for the titlebar capsule (Settings → System).
    #[serde(default)]
    pub voice_input: VoiceInputConfig,
    #[serde(default)]
    pub selected_tools: Vec<String>,
    #[serde(default)]
    pub self_evolution_mode: bool,
    /// Plan mode (`crate::plan`) — a per-conversation, runtime-only switch:
    /// `chat_completion` copies `session_meta.plan_mode` into this turn's
    /// frozen config, `build_turn_tools` then advertises the read-only tool set
    /// plus the `plan` tool, and `run_tool_call` / `execute_tool` refuse every
    /// other write. Never serialized to `config.json` (the session table is
    /// the source of truth), so a Settings save cannot flip it.
    #[serde(default, skip_serializing)]
    pub plan_mode: bool,
    /// Research mode (`crate::research`) — a per-conversation, runtime-only
    /// switch: `chat_completion` copies `session_meta.research_mode` into this
    /// turn's frozen config, `build_prompt_bundle` then appends the built-in
    /// `research-mode` skill block and `build_turn_tools` adds the `research`
    /// tool (the Tools-panel selection itself is unchanged — the mode is not
    /// read-only). Never serialized to `config.json` (the session table is the
    /// source of truth), so a Settings save cannot flip it.
    #[serde(default, skip_serializing)]
    pub research_mode: bool,
    /// Character cap on the unified diff sent back to the model after the user
    /// edits the plan file (Settings → Advanced). `None` = the built-in
    /// default (12 000); `0` = uncapped. Read through
    /// [`AppConfig::plan_feedback_cap`].
    #[serde(default)]
    pub plan_feedback_max_chars: Option<u32>,
    /// Context lines in that diff (Settings → Advanced). `None` = 3. Read
    /// through [`AppConfig::plan_diff_context`].
    #[serde(default)]
    pub plan_diff_context_lines: Option<u32>,
    /// Plugin system: the built-in `plugin` tool plus one `plugin_<id>_<tool>`
    /// function per manifest-declared plugin tool. Off by default — plugins are
    /// workspace code the user opted into (`.data/plugins/<id>/`). While it is
    /// on, `effective_tools` keeps `plugin` selected, so a stale config cannot
    /// leave the system half-on.
    #[serde(default)]
    pub plugins_enabled: bool,
    /// Allow the model to run `run_shell` / `file_actions search`
    /// as background tasks (`run_in_background: true`). The turn stays open
    /// until a started task delivers its result or is cancelled.
    #[serde(default = "crate::update::default_true")]
    pub background_tools: bool,
    /// Compress every image on its way into the upstream request (Settings →
    /// Advanced, on by default) — see [`image_compress`]. An attached photo or
    /// screenshot is downscaled to `image_compression_max_dimension` and
    /// re-encoded at `image_compression_quality` at the single streaming choke
    /// point, so the stored message keeps the original bytes and only the
    /// request payload is smaller. Off sends the base64 payload untouched.
    #[serde(default = "crate::update::default_true")]
    pub image_compression_enabled: bool,
    /// JPEG quality used for the re-encode, 40–95 (clamped where it is read).
    /// 88 is the default: indistinguishable from the source at 100% zoom while
    /// the file is a fraction of it; below ~75 text in screenshots smears.
    #[serde(default = "crate::image_compress::default_quality")]
    pub image_compression_quality: u8,
    /// Longest edge, in pixels, an image is downscaled to, 320–4096 (clamped
    /// where it is read). 1600 is what a vision encoder can still use; a larger
    /// value only pays for base64 that gets resampled away upstream.
    #[serde(default = "crate::image_compress::default_max_dimension")]
    pub image_compression_max_dimension: u32,
    /// Draw figures — `mermaid` first as the cheap option, then `flow` /
    /// `svg` / `carve` / `html-fig`, plus the `webbrowse` / `webfile` cards
    /// (Settings → Advanced, on by default). Off injects no drawing block at
    /// all, so the model is not asked to draw and the rasterise-and-save path
    /// stays unused; the transcript still renders a `mermaid` fence the user
    /// pastes itself.
    #[serde(default = "crate::update::default_true")]
    pub enhanced_figures: bool,
    /// Lock the model of a conversation once it has started (Settings →
    /// Advanced, off by default). A mid-session switch is the one model change
    /// the provider prefix cache cannot absorb — the new model starts with a
    /// cold prefill of the whole transcript (measured here: 11 switches cost
    /// 1.15M uncached tokens in 14 days). With this on the composer's picker
    /// greys out after the first request, so the model is changed in Settings
    /// (for new conversations) or by starting a new chat, and `chat_completion`
    /// refuses a turn that still arrives with another model. With it off a
    /// switch is honoured, but only together with a history compression, so the
    /// new model starts from a summary instead of the raw transcript
    /// (see `crate::llm_complete::engine`).
    #[serde(default)]
    pub pin_model: bool,
    /// Prefix the newest user message with a ≤200-character, confidence-ranked
    /// hint of the memories matching it (Settings → Advanced, on by default).
    /// The hint is request-only: it never enters the stored history, and off
    /// means the model relies on `memory search` alone.
    #[serde(default = "crate::update::default_true")]
    pub memory_hint: bool,
    /// Upper bound on model requests in one chat turn (`0` = unlimited; values
    /// above `turn_guard::MAX_MAIN_AGENT_ROUNDS` are clamped). A ReAct turn is
    /// driven by the model, so without a cap a tool loop could run forever;
    /// when the budget is spent the turn sends one last request *without*
    /// tools, so the assistant has to summarise what it already has.
    #[serde(default = "turn_guard::default_main_agent_max_rounds")]
    pub main_agent_max_rounds: u32,
    /// Upper bound on tool calls executed in one chat turn (`0` = unlimited).
    /// Calls beyond it are answered with a notice instead of running, which
    /// keeps every `tool_call_id` answered.
    #[serde(default = "turn_guard::default_main_agent_max_tool_calls")]
    pub main_agent_max_tool_calls: u32,
    /// Disable a tool for the rest of the session after this many consecutive
    /// failures (`0` = never disable). A successful call resets the count.
    #[serde(default = "turn_guard::default_tool_failure_limit")]
    pub tool_failure_limit: u32,
    /// Run independent tool calls of one assistant round at the same time
    /// (Settings → Run, on by default). Off means every round
    /// executes strictly in `tool_calls` order, exactly as before batching
    /// existed.
    ///
    /// This switch is also the only control over the request field: a request
    /// carrying tools sends `parallel_tool_calls: true` while it is on and
    /// `max_parallel_tools > 1`, `false` otherwise (see
    /// `llm_client::apply_parallel_tool_calls`).
    #[serde(default = "crate::update::default_true")]
    pub parallel_tools: bool,
    /// How many calls of one round may run at once (`parallel_tools` only).
    /// `1` is the same as turning the switch off; the value is clamped to
    /// `MAX_PARALLEL_TOOLS`.
    #[serde(default = "default_max_parallel_tools")]
    pub max_parallel_tools: u32,
    /// How many conversations may run a turn at the same time in one window
    /// (`0` = unlimited; values above `turn_registry::MAX_CONCURRENT_TURNS`
    /// are clamped). A new chat while a reply streams keeps the old turn
    /// running in the background; this limit bounds the parallel API / tool
    /// load. Settings → Advanced.
    #[serde(default = "crate::turn::default_max_concurrent_turns")]
    pub max_concurrent_turns: u32,
    #[serde(default)]
    pub workspace_dir: Option<String>,
    /// Workspaces that were actually activated, newest first (capped at
    /// `WORKSPACE_HISTORY_LIMIT`). Recorded by `apply_config`, so every route
    /// that switches the workspace (Settings save, titlebar switch, backup
    /// restore) feeds the same list; the titlebar indicator offers it as a menu.
    #[serde(default)]
    pub workspace_history: Vec<String>,
    #[serde(default)]
    pub logger_output: LoggerOutput,
    #[serde(default)]
    pub auto_accept_confirm_kinds: Vec<String>,
    #[serde(default)]
    pub theme: Option<String>,
    /// Colour scheme layered on top of the light / dark theme
    /// (`default`, `cream`, `macaron`). Persisted like `theme`; the backend
    /// never interprets the value — the frontend turns it into `data-palette`.
    #[serde(default)]
    pub palette: Option<String>,
    /// Frosted-glass level (`off`, `subtle`, `standard`, `strong`). Persisted
    /// like `palette`; the backend never interprets the value — the frontend
    /// turns it into `data-glass`, which selects the `--glass-*` token block
    /// in App.css. Missing means `off` (the opaque "faux glass" look: no
    /// filter, nothing composited). `lib.rs` stamps `standard` into a config
    /// that predates that default, so an existing profile keeps the glass it
    /// has been showing.
    #[serde(default)]
    pub glass_effect: Option<String>,
    /// Chat transcript background photo, as an app-data-relative path
    /// (`backgrounds/chat-background-<id>.<ext>`). `None` = the plain canvas.
    /// Persisted like `palette`; the backend only copies / reads / deletes the
    /// file (`background.rs`), the frontend turns its bytes into the
    /// `--chat-bg-photo` token.
    #[serde(default)]
    pub chat_background: Option<String>,
    /// UI language (`en`, `zh-CN`; a pre-3.14 `zh-TW` reads as `zh-CN`). Persisted so the frontend restores
    /// it on startup; the backend never interprets the value.
    #[serde(default)]
    pub language: Option<String>,
    /// Check the GitHub Releases API for a newer version when the app starts.
    #[serde(default = "crate::update::default_true")]
    pub check_updates_on_startup: bool,
    /// Log retention window in days for the request / interaction log tables
    /// (`api_requests`, `interaction_log`). Older rows are dropped at startup
    /// and when the monitor compacts the database. `0` keeps logs forever.
    /// Chat history is never pruned.
    #[serde(default = "crate::db::default_log_retention_days")]
    pub log_retention_days: u32,
    /// How long the *text* of a log row is kept, in days. Past this window the
    /// row stays — type, actor, tool name, duration, timestamp and the real
    /// size + fingerprint in `metadata` — and only `input_data` / `output_data`
    /// are dropped, so the Monitor's counts, token totals and tool ranking stay
    /// exact while the bytes go early. Must be shorter than
    /// `log_retention_days` to have any effect; `0` keeps the text for as long
    /// as the row lives.
    #[serde(default = "crate::db::default_log_payload_retention_days")]
    pub log_payload_retention_days: u32,
    /// Per-payload budget (KiB) for one row of the log tables: the head and the
    /// tail of `input_data` / `output_data` are kept, the middle is cut and
    /// marked, and the payload's real size + fingerprint move into the row's
    /// metadata.
    ///
    #[serde(default = "crate::db::default_log_payload_max_kb")]
    pub log_payload_max_kb: u32,
    /// Record API rounds, tool output and MCP traffic into `interaction_log`.
    ///
    /// Off by default: one row keeps the whole prompt of the round, which is what
    /// inflates `chat.db`, and only the interaction monitor reads it back. Session
    /// history and the `api_requests` row of each round (response text + usage) keep
    /// being written either way, so this switch narrows what is stored rather than
    /// blanking the turn's own data.
    #[serde(default = "crate::db::default_log_interactions")]
    pub log_interactions: bool,
    /// Rewrite the database file (`VACUUM`) after a chat session is deleted,
    /// so the rows just removed hand their disk space back right away instead
    /// of at the next "Compact DB".
    ///
    /// Off by default: deleting rows never shrinks the file, but the rewrite
    /// takes seconds on a multi-gigabyte database and temporarily needs free
    /// disk space equal to its size.
    #[serde(default)]
    pub vacuum_after_session_delete: bool,
    /// Also consider releases flagged as pre-release in the update check.
    #[serde(default)]
    pub include_prerelease_updates: bool,
    /// Keep a single running instance: launching the app again focuses the
    /// window that is already open instead of starting a second process.
    ///
    /// The plugin that enforces this is registered before the Tauri builder
    /// exists (it must run first), so this value is read straight from
    /// `config.json` at process start and a change applies on the next launch.
    #[serde(default = "crate::update::default_true")]
    pub single_instance: bool,
    /// Show a desktop notification card when a chat turn settles (done or
    /// failed) while the window is minimized or not focused, and play the two
    /// bundled sound cues alongside it (Settings → Run, "Allow
    /// notifications"). The card is the app's own `notify` window (see
    /// `notify.rs`), never an OS toast, so it follows the app's glass look.
    #[serde(default = "crate::update::default_true")]
    pub notify_when_hidden: bool,
    /// Passive injection accounting (Settings → Security). Older configs carry
    /// no `security` object and get the defaults: on, 256 tokens.
    #[serde(default)]
    pub security: SecurityConfig,
    /// Backup target (Settings → Backup): local directory or WebDAV, and how
    /// many archives to keep. Older configs carry no `backup` object and get
    /// the defaults: the local target, no pruning.
    #[serde(default)]
    pub backup: BackupConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            api_base_url: "https://api.openai.com/v1".into(),
            api_key: String::new(),
            model: "gpt-4o-mini".into(),
            model_catalog: vec!["gpt-4o-mini".to_string()],
            model_settings: ModelSettings::default(),
            reasoning_replay_keep_rounds: None,
            mcp_description_max_chars: None,
            mcp_request_timeout_secs: crate::mcp::DEFAULT_REQUEST_TIMEOUT_SECS,
            conversation_id_header: None,
            custom_headers: vec![],
            model_context_lengths: HashMap::new(),
            model_metadata: HashMap::new(),
            model_reasoning_effort: HashMap::new(),
            model_providers: HashMap::new(),
            providers: Vec::new(),
            system_message: String::new(),
            accuracy_guidelines: false,
            voice: VoiceConfig::default(),
            voice_input: VoiceInputConfig::default(),
            selected_tools: vec![],
            self_evolution_mode: false,
            plan_mode: false,
            research_mode: false,
            plan_feedback_max_chars: None,
            plan_diff_context_lines: None,
            plugins_enabled: false,
            background_tools: true,
            image_compression_enabled: true,
            image_compression_quality: crate::image_compress::default_quality(),
            image_compression_max_dimension: crate::image_compress::default_max_dimension(),
            enhanced_figures: true,
            pin_model: false,
            memory_hint: true,
            main_agent_max_rounds: turn_guard::DEFAULT_MAIN_AGENT_MAX_ROUNDS,
            main_agent_max_tool_calls: turn_guard::DEFAULT_MAIN_AGENT_MAX_TOOL_CALLS,
            tool_failure_limit: turn_guard::DEFAULT_TOOL_FAILURE_LIMIT,
            parallel_tools: true,
            max_parallel_tools: DEFAULT_MAX_PARALLEL_TOOLS,
            max_concurrent_turns: crate::turn::DEFAULT_MAX_CONCURRENT_TURNS,
            workspace_dir: None,
            workspace_history: vec![],
            logger_output: LoggerOutput::default(),
            auto_accept_confirm_kinds: vec![],
            theme: None,
            palette: None,
            glass_effect: None,
            chat_background: None,
            language: None,
            check_updates_on_startup: true,
            include_prerelease_updates: false,
            log_retention_days: crate::db::default_log_retention_days(),
            log_payload_retention_days: crate::db::default_log_payload_retention_days(),
            log_payload_max_kb: crate::db::default_log_payload_max_kb(),
            log_interactions: crate::db::default_log_interactions(),
            vacuum_after_session_delete: false,
            single_instance: true,
            notify_when_hidden: true,
            security: SecurityConfig::default(),
            backup: BackupConfig::default(),
        }
    }
}

impl AppConfig {
    /// Drop tool ids that were removed from the tool set.
    ///
    /// Called on every config write, on startup and whenever the config is
    /// handed to the UI, so a hand-edited or stale `config.json` cannot keep a
    /// retired tool selected.
    pub(crate) fn strip_retired_tools(&mut self) {
        self.migrate_tool_ids();
        self.selected_tools
            .retain(|tool| !RETIRED_TOOL_IDS.contains(&tool.as_str()));
    }

    /// Follow a tool id that moved into another tool, then de-duplicate.
    ///
    /// `run_cmd` was merged into `run_shell`. Dropping the old id outright
    /// would take execution away from a selection that only ever carried
    /// `run_cmd`, so the id is rewritten to its new home instead.
    pub(crate) fn migrate_tool_ids(&mut self) {
        for tool in self.selected_tools.iter_mut() {
            if let Some((_, to)) = TOOL_ID_MIGRATIONS
                .iter()
                .find(|(from, _)| *from == tool.as_str())
            {
                *tool = (*to).to_string();
            }
        }
        let mut seen: Vec<String> = Vec::with_capacity(self.selected_tools.len());
        self.selected_tools.retain(|tool| {
            if seen.contains(tool) {
                return false;
            }
            seen.push(tool.clone());
            true
        });
    }

    /// Force the self-evolution tools into the persisted selection.
    ///
    /// Called on every config write and on startup, so the invariant holds
    /// even when the config was edited outside the app.
    pub(crate) fn enforce_self_evolution_tools(&mut self) {
        if !self.self_evolution_mode {
            return;
        }
        for required in SELF_EVOLUTION_REQUIRED_TOOLS {
            if !self.selected_tools.iter().any(|tool| tool == required) {
                self.selected_tools.push(required.to_string());
            }
        }
    }

    /// Clamp the turn guards to their hard ceilings.
    ///
    /// Called on every config write (and on startup), so neither a hand-edited
    /// `config.json` nor an imported backup can set a number the loops would
    /// still have to iterate towards.
    pub(crate) fn normalize_turn_limits(&mut self) {
        self.main_agent_max_rounds = self
            .main_agent_max_rounds
            .min(turn_guard::MAX_MAIN_AGENT_ROUNDS);
        self.main_agent_max_tool_calls = self
            .main_agent_max_tool_calls
            .min(turn_guard::MAX_MAIN_AGENT_TOOL_CALLS);
        self.tool_failure_limit = self
            .tool_failure_limit
            .min(turn_guard::MAX_TOOL_FAILURE_LIMIT);
        self.mcp_request_timeout_secs = self
            .mcp_request_timeout_secs
            .min(crate::mcp::MAX_REQUEST_TIMEOUT_SECS);
        self.max_parallel_tools = self.max_parallel_tools.clamp(1, MAX_PARALLEL_TOOLS);
        self.max_concurrent_turns = self
            .max_concurrent_turns
            .min(crate::turn::MAX_CONCURRENT_TURNS);
    }

    /// Clamp the image-compression knobs to the range the UI exposes.
    ///
    /// The reader clamps too (`crate::image_compress::Settings::normalized`), so a
    /// hand-edited `config.json` is harmless either way; this keeps the value
    /// the Settings panel shows identical to the one the requests use.
    pub(crate) fn normalize_image_compression(&mut self) {
        self.image_compression_quality = self.image_compression_quality.clamp(
            crate::image_compress::MIN_QUALITY,
            crate::image_compress::MAX_QUALITY,
        );
        self.image_compression_max_dimension = self.image_compression_max_dimension.clamp(
            crate::image_compress::MIN_MAX_DIMENSION,
            crate::image_compress::MAX_MAX_DIMENSION,
        );
    }

    /// Drop a palette this build no longer ships.
    ///
    /// `sakura` was removed from the design system; an old `config.json` or a
    /// backup restored from an earlier version still carries it. Mapping it to
    /// `None` (the default scheme) means the UI never paints an attribute no
    /// token block defines, and the next save writes the cleaned value back.
    pub(crate) fn normalize_removed_palette(&mut self) {
        if self.palette.as_deref() == Some("sakura") {
            self.palette = None;
        }
    }

    /// Record `path` as the most recent workspace.
    ///
    /// Called on every config write and once at startup (for the workspace we
    /// just opened), so the list holds the workspaces that were really active
    /// rather than the ones somebody typed in a form.
    /// Windows paths compare case-insensitively, so entries are deduplicated
    /// on the lowercased form while keeping the caller's spelling.
    ///
    /// Returns whether the list changed, so a caller that persists afterwards
    /// can skip a pointless write.
    ///
    /// `pub(crate)` because the multi-instance exit path (`instance.rs`) merges
    /// a shadow window's history back into this list.
    pub(crate) fn remember_workspace(&mut self, path: &str) -> bool {
        let path = path.trim();
        if path.is_empty() {
            return false;
        }
        let key = path.to_lowercase();
        let already_newest = self
            .workspace_history
            .first()
            .map(|entry| entry.trim().to_lowercase() == key)
            .unwrap_or(false);
        if already_newest {
            return false;
        }
        self.workspace_history
            .retain(|entry| entry.trim().to_lowercase() != key);
        self.workspace_history.insert(0, path.to_string());
        self.workspace_history.truncate(WORKSPACE_HISTORY_LIMIT);
        true
    }

    /// The tool ids actually offered to the model.
    ///
    /// Self-evolution mode forces `file_actions` and `memory` on here, so a
    /// hand-edited config or a stale in-memory selection can never take them
    /// away from the assistant.
    pub fn effective_tools(&self) -> Vec<String> {
        // Plan mode advertises its own fixed read-only set (plus the `plan`
        // tool), never the Tools-panel selection — see `crate::plan`.
        if self.plan_mode {
            return crate::plan::plan_tool_ids();
        }
        let mut tools: Vec<String> = Vec::with_capacity(self.selected_tools.len() + 2);
        for tool in &self.selected_tools {
            // A moved id follows its new tool (`run_cmd` → `run_shell`).
            let tool = TOOL_ID_MIGRATIONS
                .iter()
                .find(|(from, _)| *from == tool.as_str())
                .map(|(_, to)| *to)
                .unwrap_or(tool.as_str());
            // … and an id with no successor is simply dropped.
            if RETIRED_TOOL_IDS.contains(&tool) {
                continue;
            }
            if !tools.iter().any(|existing| existing == tool) {
                tools.push(tool.to_string());
            }
        }
        if self.self_evolution_mode {
            for required in SELF_EVOLUTION_REQUIRED_TOOLS {
                if !tools.iter().any(|existing| existing == required) {
                    tools.push(required.to_string());
                }
            }
        }
        // The plugin system is one switch: the owning tool must be in the
        // payload whenever the mode is on, exactly like the self-evolution
        // tools, or the per-plugin functions would be advertised next to a
        // `plugin` control tool that cannot be called.
        if self.plugins_enabled && !tools.iter().any(|existing| existing == "plugin") {
            tools.push("plugin".to_string());
        }
        // The way back to the verbatim record. Compression runs on its own, so
        // the tool that reads the original messages back is advertised the
        // same way — a summary that lost a detail is only recoverable while
        // the recall tool is actually in the prompt. Read-only and scoped to
        // the calling session, so it asks nothing of the user.
        if !tools.iter().any(|existing| existing == "history_recall") {
            tools.push("history_recall".to_string());
        }
        tools
    }

    /// Context lines of the plan-edit feedback diff (Settings → Advanced),
    /// clamped to a readable range (1–12).
    pub fn plan_diff_context(&self) -> usize {
        self.plan_diff_context_lines
            .map(|lines| lines as usize)
            .unwrap_or(crate::plan::DEFAULT_DIFF_CONTEXT_LINES)
            .clamp(1, 12)
    }

    /// Character cap of the plan-edit feedback diff (Settings → Advanced);
    /// `0` = uncapped.
    pub fn plan_feedback_cap(&self) -> usize {
        self.plan_feedback_max_chars
            .map(|chars| chars as usize)
            .unwrap_or(crate::plan::DEFAULT_FEEDBACK_MAX_CHARS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// The voice layer is on by default, so an existing config.json (which has
    /// no `voice` key at all) keeps working and simply gains the block.
    #[test]
    fn voice_defaults_on_for_a_config_that_predates_it() {
        let legacy: AppConfig = serde_json::from_str(
            r#"{"api_base_url":"http://localhost/v1","api_key":"","model":"m"}"#,
        )
        .expect("a config without `voice` still parses");
        assert!(legacy.voice.enabled);
        assert_eq!(legacy.voice.intensity, "natural");
        assert_eq!(legacy.voice.tier(), 1);

        // A partial `voice` object fills only what it names.
        let partial: AppConfig = serde_json::from_str(
            r#"{"api_base_url":"http://localhost/v1","api_key":"","model":"m",
                "voice":{"intensity":"warm"}}"#,
        )
        .expect("a partial voice block parses");
        assert!(partial.voice.enabled);
        assert_eq!(partial.voice.tier(), 2);
    }

    /// An existing `config.json` (no `backup` key) still parses and gains the
    /// default backup target; a partial `backup` object fills only what it
    /// names, so a hand-edited file cannot break the whole config.
    #[test]
    fn backup_defaults_apply_to_a_config_that_predates_it() {
        let legacy: AppConfig = serde_json::from_str(
            r#"{"api_base_url":"http://localhost/v1","api_key":"","model":"m"}"#,
        )
        .expect("a config without `backup` still parses");
        assert_eq!(legacy.backup.target, "local");
        assert!(!legacy.backup.is_webdav());
        assert_eq!(legacy.backup.webdav.remote_dir, "rabbit-chat-studio");
        assert!(!legacy.backup.webdav.allow_insecure_http);
        assert_eq!(legacy.backup.keep, None);

        let partial: AppConfig = serde_json::from_str(
            r#"{"api_base_url":"http://localhost/v1","api_key":"","model":"m",
                "backup":{"target":"webdav","webdav":{"url":"https://dav.example.com"}}}"#,
        )
        .expect("a partial backup block parses");
        assert!(partial.backup.is_webdav());
        assert_eq!(partial.backup.webdav.url, "https://dav.example.com");
        assert_eq!(partial.backup.webdav.remote_dir, "rabbit-chat-studio");
        assert_eq!(partial.backup.keep, None);
        assert_eq!(partial.backup.auto_hours, None);
    }

    /// Model-name routing: exact ids, `*` wildcards in any position, and the
    /// case-insensitive comparison every provider spells its ids with.
    #[test]
    fn model_patterns_match_exact_and_wildcard_ids() {
        assert!(model_pattern_matches("deepseek-chat", "deepseek-chat"));
        assert!(!model_pattern_matches("deepseek-chat", "deepseek-reasoner"));
        assert!(model_pattern_matches("DeepSeek-Chat", "deepseek-chat"));

        assert!(model_pattern_matches("kimi-*", "kimi-k2-0905-preview"));
        assert!(!model_pattern_matches("kimi-*", "moonshot-v1"));
        assert!(model_pattern_matches("*-turbo", "gpt-4o-turbo"));
        assert!(!model_pattern_matches("*-turbo", "gpt-4o"));
        assert!(model_pattern_matches("deepseek-*chat", "deepseek-v3-chat"));
        assert!(!model_pattern_matches("deepseek-*chat", "deepseek-v3"));
        assert!(model_pattern_matches("qwen*max", "qwen4-max"));
        assert!(model_pattern_matches("*", "anything"));
        assert!(!model_pattern_matches("", "anything"));
        assert!(!model_pattern_matches("kimi-*", ""));
    }

    /// A provider fetch filters only when the profile has a usable pattern;
    /// blank entries are ignored and a pattern list without one keeps every id.
    #[test]
    fn model_allowed_by_patterns_filters_only_with_a_usable_pattern() {
        let none: Vec<String> = Vec::new();
        assert!(model_allowed_by_patterns(&none, "gpt-4o"));
        let blanks = vec!["".to_string(), "   ".to_string()];
        assert!(model_allowed_by_patterns(&blanks, "gpt-4o"));

        let patterns = vec!["kimi-*".to_string(), " deepseek-chat ".to_string()];
        assert!(model_allowed_by_patterns(&patterns, "kimi-k2-0905-preview"));
        assert!(model_allowed_by_patterns(&patterns, "DeepSeek-Chat"));
        assert!(!model_allowed_by_patterns(&patterns, "gpt-4o"));
    }

    /// A request's endpoint comes from the first profile whose pattern matches
    /// the model; a model that matches nothing keeps the default endpoint, and
    /// a profile without a base URL never wins.
    #[test]
    fn endpoint_for_picks_the_first_matching_profile() {
        let mut config = AppConfig::default();
        config.api_base_url = "https://default.example/v1".into();
        config.api_key = "sk-default".into();
        config.providers = vec![
            ProviderProfile {
                id: "p1".into(),
                name: "Kimi".into(),
                base_url: "https://api.moonshot.cn/v1".into(),
                api_key: "sk-kimi".into(),
                models: vec!["kimi-*".into()],
            },
            ProviderProfile {
                id: "p2".into(),
                name: "DeepSeek".into(),
                base_url: "https://api.deepseek.com/v1".into(),
                api_key: "sk-deepseek".into(),
                models: vec!["deepseek-chat".into()],
            },
            ProviderProfile {
                id: "p3".into(),
                name: "Shadowed".into(),
                base_url: "https://shadow.example/v1".into(),
                api_key: "sk-shadow".into(),
                models: vec!["kimi-k2".into()],
            },
            ProviderProfile {
                id: "p4".into(),
                name: "Incomplete".into(),
                base_url: "  ".into(),
                api_key: "sk-empty".into(),
                models: vec!["gpt-*".into()],
            },
        ];

        let kimi = config.endpoint_for("kimi-k2-0905");
        assert_eq!(kimi.base_url, "https://api.moonshot.cn/v1");
        assert_eq!(kimi.api_key, "sk-kimi");
        assert_eq!(kimi.profile.map(|p| p.name.as_str()), Some("Kimi"));

        let deepseek = config.endpoint_for("deepseek-chat");
        assert_eq!(deepseek.base_url, "https://api.deepseek.com/v1");
        assert_eq!(deepseek.api_key, "sk-deepseek");

        // No profile matches: the default endpoint stays in charge.
        let other = config.endpoint_for("gpt-4o-mini");
        assert_eq!(other.base_url, "https://default.example/v1");
        assert_eq!(other.api_key, "sk-default");
        assert!(other.profile.is_none());
    }

    /// Values this build has no words for are dropped instead of rendered:
    /// a hand-edited config cannot ask the prompt for a tier or mood that does
    /// not exist.
    #[test]
    fn voice_normalize_rejects_unknown_tier_and_mood() {
        let mut voice = VoiceConfig {
            enabled: true,
            intensity: "  WARM ".into(),
            mood: "grumpy".into(),
            proactive: true,
        };
        voice.normalize();
        assert_eq!(voice.intensity, "warm");
        assert_eq!(voice.tier(), 2);
        assert_eq!(voice.mood, "", "an unknown mood renders no mood line");

        voice.intensity = "loud".into();
        voice.mood = "Cheerful".into();
        voice.normalize();
        assert_eq!(voice.intensity, "natural");
        assert_eq!(voice.mood, "cheerful");
    }

    /// The local SenseVoice engine is the default, so a config written before
    /// `voice_input` existed gains the block on parse; unknown ids fall back
    /// here instead of reaching the recognizer.
    #[test]
    fn voice_input_defaults_local_and_normalizes_unknown_ids() {
        let legacy: AppConfig = serde_json::from_str(
            r#"{"api_base_url":"http://localhost/v1","api_key":"","model":"m"}"#,
        )
        .expect("a config without `voice_input` still parses");
        assert!(legacy.voice_input.enabled);
        // "Accuracy rules" is opt-in: an old config.json without the field
        // parses as off, so no block rides in the request.
        assert!(!legacy.accuracy_guidelines);
        assert_eq!(legacy.voice_input.engine, "local");
        assert_eq!(legacy.voice_input.language, "auto");
        assert!(legacy.voice_input.use_itn);
        assert_eq!(legacy.voice_input.num_threads, 2);
        assert!(legacy.voice_input.continuous);
        assert_eq!(legacy.voice_input.toggle_shortcut, "Ctrl+M");

        let mut input = VoiceInputConfig {
            enabled: false,
            engine: " SYSTEM ".into(),
            language: " ZH ".into(),
            use_itn: false,
            num_threads: 0,
            continuous: false,
            toggle_shortcut: " ctrl + shift + m ".into(),
        };
        input.normalize();
        assert_eq!(input.engine, "system");
        assert_eq!(input.language, "zh");
        assert_eq!(input.num_threads, 1);
        assert_eq!(input.toggle_shortcut, "Ctrl+Shift+M");
        // `normalize` leaves the continuous flag alone.
        assert!(!input.continuous);

        input.engine = "whisper".into();
        input.language = "fr".into();
        input.num_threads = 99;
        input.toggle_shortcut = " alt + f2 ".into();
        input.normalize();
        assert_eq!(input.engine, "local");
        assert_eq!(input.language, "auto");
        assert_eq!(input.num_threads, 8);
        assert_eq!(input.toggle_shortcut, "Alt+F2");

        input.toggle_shortcut = "  ".into();
        input.normalize();
        assert_eq!(input.toggle_shortcut, "");
        input.toggle_shortcut = "M".into();
        input.normalize();
        assert_eq!(input.toggle_shortcut, "Ctrl+M");
        input.toggle_shortcut = "Ctrl+?".into();
        input.normalize();
        assert_eq!(input.toggle_shortcut, "Ctrl+M");
    }

    /// Self-evolution mode owns `file_actions` and `memory`: the assistant
    /// must be able to edit its own skills and to remember what it learned.
    #[test]
    fn self_evolution_forces_the_file_and_memory_tools() {
        let mut config = AppConfig::default();
        config.selected_tools = vec!["run_cmd".to_string()];
        config.self_evolution_mode = true;

        config.enforce_self_evolution_tools();
        assert!(config.selected_tools.contains(&"file_actions".to_string()));
        assert!(config.selected_tools.contains(&"memory".to_string()));
        assert!(config.selected_tools.contains(&"run_cmd".to_string()));

        // Enforcing twice must not duplicate the entries.
        config.enforce_self_evolution_tools();
        assert_eq!(
            config
                .selected_tools
                .iter()
                .filter(|tool| *tool == "file_actions")
                .count(),
            1
        );
    }

    /// A hand-edited config that drops the tools cannot take them away from
    /// the model while the mode is on.
    #[test]
    fn retired_tools_are_dropped_and_moved_ids_follow_their_tool() {
        let mut config = AppConfig::default();
        config.selected_tools = vec![
            "run_cmd".to_string(),
            "run_shell".to_string(),
            "knowledge_graph".to_string(),
            "experience".to_string(),
            "memory".to_string(),
        ];

        config.strip_retired_tools();
        // `run_cmd` follows its merge into `run_shell` and collapses into the
        // entry that was already there; `knowledge_graph` and `experience`
        // are simply dropped.
        assert_eq!(
            config.selected_tools,
            vec!["run_shell".to_string(), "memory".to_string()]
        );

        // `effective_tools` is the last line of defence for a stale in-memory
        // selection that never went through `strip_retired_tools`.
        config.selected_tools.push("knowledge_graph".to_string());
        config.selected_tools.push("run_cmd".to_string());
        config.selected_tools.push("experience".to_string());
        let tools = config.effective_tools();
        assert!(!tools.contains(&"knowledge_graph".to_string()));
        assert!(!tools.contains(&"run_cmd".to_string()));
        assert!(!tools.contains(&"experience".to_string()));
        assert_eq!(
            tools.iter().filter(|tool| *tool == "run_shell").count(),
            1,
            "the moved id must not duplicate the tool: {tools:?}"
        );
    }
    /// A `config.json` written by an older version still parses: the removed
    /// knowledge graph settings are ignored instead of failing deserialization.
    #[test]
    fn legacy_graph_settings_are_ignored() {
        let config: AppConfig = serde_json::from_str(
            r#"{
                "api_base_url": "https://api.openai.com/v1",
                "api_key": "sk-test",
                "model": "gpt-4o-mini",
                "selected_tools": ["run_cmd", "knowledge_graph"],
                "kg_engine": "neo4j",
                "neo4j_uri": "bolt://db:7687",
                "neo4j_user": "neo4j",
                "neo4j_password": "secret"
            }"#,
        )
        .expect("a legacy config still parses");

        assert_eq!(
            config.selected_tools,
            vec!["run_cmd".to_string(), "knowledge_graph".to_string()]
        );
    }

    #[test]
    fn effective_tools_keeps_the_required_tools_even_if_the_config_lacks_them() {
        let mut config = AppConfig::default();
        config.selected_tools = vec!["run_shell".to_string()];
        config.self_evolution_mode = true;

        let tools = config.effective_tools();
        assert!(tools.contains(&"file_actions".to_string()));
        assert!(tools.contains(&"memory".to_string()));
        assert!(tools.contains(&"run_shell".to_string()));

        // With the mode off the selection is untouched.
        config.self_evolution_mode = false;
        let tools = config.effective_tools();
        assert!(!tools.contains(&"file_actions".to_string()));
        assert!(!tools.contains(&"memory".to_string()));
    }

    /// Duplicates in the persisted selection are collapsed.
    #[test]
    fn effective_tools_deduplicates_the_selection() {
        let mut config = AppConfig::default();
        config.selected_tools = vec![
            "memory".to_string(),
            "run_cmd".to_string(),
            "memory".to_string(),
        ];

        let tools = config.effective_tools();
        assert_eq!(tools.iter().filter(|tool| *tool == "memory").count(), 1);
        // `history_recall` is added by `effective_tools` itself, never
        // duplicated by the persisted selection.
        assert!(tools.contains(&"history_recall".to_string()));
        assert_eq!(tools.len(), 3);
    }
}
