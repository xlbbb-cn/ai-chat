import type {
  AutoAcceptKind,
} from "./chat";
import type {
  ModelMetadata,
} from "./models";

/** UI languages bundled with the frontend (see `src/i18n`). */
export type Language = "en" | "zh-CN";

/**
 * Light / dark resolution of the interface. `auto` follows the OS setting.
 * Applied as `data-theme` on `<html>`.
 */
export type ThemeMode = "auto" | "light" | "dark";

/**
 * Colour scheme, applied as `data-palette` on `<html>` on top of the
 * light / dark mode. Each palette ships a light *and* a dark token set,
 * so the two dimensions are independent.
 */
export type Palette = "default" | "cream" | "macaron";

/**
 * Frosted-glass strength for every translucent surface, applied as
 * `data-glass` on `<html>`. `standard` is the design's own blur (20px);
 * `off` also swaps the 0.75-alpha bar fill for the opaque surface colour.
 */
export type GlassEffect = "off" | "subtle" | "standard" | "strong";

/**
 * One extra HTTP header attached to every upstream model request
 * (Settings → API → Custom request headers).
 */
export interface RequestHeader {
  name: string;
  value: string;
}

/**
 * Which window the backend is running (`get_instance_info`).
 *
 * `single_instance` decides whether launching the app again focuses the running
 * window or starts a second process. A second process runs as a *shadow*: it
 * copies the configuration, works in its own workspace and deletes the copy
 * when it closes, so its settings never move another window's workspace.
 */
export interface InstanceInfo {
  role: "primary" | "shadow";
  /** Shadow directory id (`20260101T101530-a1b2c3d4`); empty for the primary. */
  shadow_id: string;
  /** Config file this window actually reads and writes. */
  config_path: string;
  /** Shared config file — the same for every window. */
  main_config_path: string;
}

export interface AppConfig {
  api_base_url: string;
  api_key: string;
  model: string;
  model_catalog?: string[];
  /**
   * Header name that carries the chat session id on every upstream request.
   * Blank / missing = the default `x-conversation-id`.
   */
  conversation_id_header?: string;
  /**
   * Extra HTTP headers attached to every request this app sends to the model
   * endpoint (chat turns, sub-agent planning calls and the model listing).
   */
  custom_headers?: RequestHeader[];
  /**
   * Per-model context window (tokens). Auto-filled from `/models` when the
   * provider reports it (OpenRouter / Groq / vLLM…); otherwise set manually
   * in Settings as a fallback. Used for agent context budgeting.
   */
  model_context_lengths?: Record<string, number>;
  /**
   * Per-model capabilities matched from the catalogue compiled into the app
   * (see `ModelMetadata`) when the model list was last refreshed ("Fetch
   * Models From API"). Keyed by the remote model id;
   * `model_name` inside the value is the catalogue entry it was matched to,
   * stored normalised (lowercase, flattened).
   * Informational only — never sent upstream.
   */
  model_metadata?: Record<string, ModelMetadata>;
  /**
   * Per-model "thinking depth", picked next to the model selector in the chat
   * toolbar, mapped onto the levels the provider accepts and then sent as
   * `reasoning_effort` (`off` | `low` | `medium` | `high` | `max`). Keyed by
   * model id; absent = let the provider decide. Falls back to
   * `model_settings.reasoning_effort`.
   */
  model_reasoning_effort?: Record<string, string>;
  model_settings?: ModelSettings;
  /**
   * How many of the newest assistant rounds keep their `reasoning_content`
   * when the next request is built; older rounds' reasoning is blanked (the
   * field stays, as an empty string). Missing / `null` = keep every round
   * (the default). Backend: `AppConfig::reasoning_replay_keep_rounds`.
   */
  reasoning_replay_keep_rounds?: number | null;
  /**
   * Cap, in characters, on every `description` in an MCP tool's schema (the
   * tool's own and each parameter's). Missing / `null` = advertise the
   * server's schema verbatim (the default). Backend:
   * `AppConfig::mcp_description_max_chars`.
   */
  mcp_description_max_chars?: number | null;
  /**
   * Wall-clock budget, in seconds, for one foreground MCP request round trip
   * (`tools/call`, `tools/list`) on the stdio and HTTP/SSE transports alike.
   * `0` = the default (120); the backend clamps to 3600. A background MCP task
   * has its own 600 s budget. Backend: `AppConfig::mcp_request_timeout_secs`.
   */
  mcp_request_timeout_secs?: number;
  /**
   * Context lines around each change in the unified diff sent back to the
   * model after the user edits the plan file in plan mode (Settings →
   * Advanced). Missing / `null` = 3 (the default); the backend clamps it to
   * 1–12. Backend: `AppConfig::plan_diff_context_lines`.
   */
  plan_diff_context_lines?: number | null;
  /**
   * Character cap on that plan-edit diff; the tail tells the model to read
   * the plan file when it bites (Settings → Advanced). Missing / `null` =
   * 12000 (the default); `0` = uncapped. Backend:
   * `AppConfig::plan_feedback_max_chars`.
   */
  plan_feedback_max_chars?: number | null;
  system_message?: string;
  /**
   * "Accuracy rules" (Settings → System, off by default): the backend appends
   * a fixed accuracy prompt block right after `system_message` on every
   * request. The wording lives in Rust and follows the interface language;
   * this only switches it on.
   */
  accuracy_guidelines?: boolean;
  /**
   * Human-tone layer ("voice"): a short block of style rules appended to the
   * END of the system prompt (so the cached prefix survives), plus the
   * transcript-side typing cadence. Missing = the backend's own default, which
   * is enabled / `natural` / paced.
   */
  voice?: VoiceConfig;
  /**
   * Voice input engine for the titlebar capsule (Settings → System → 语音输入).
   * Missing = the backend's own default: the local SenseVoice engine.
   */
  voice_input?: VoiceInputConfig;
  selected_tools?: string[];
  self_evolution_mode?: boolean;
  /**
   * Plugin system (`<workspace>/.data/plugins/<id>/`): the `plugin` tool plus
   * one `plugin_<id>_<tool>` function per manifest-declared tool. Off by
   * default; the backend keeps `plugin` in `effective_tools()` while it is on.
   * Carried through a Settings save so a hand-enabled workspace keeps it.
   */
  plugins_enabled?: boolean;
  /**
   * Allow `run_shell` / `file_actions search` to run as background
   * tasks (`run_in_background: true`). The turn stays open until their results
   * are delivered or the tasks are cancelled. Defaults to on.
   */
  background_tools?: boolean;
  /**
   * Draw figures — `mermaid` first, then `svg` / `carve` / `html-fig` (saved as
   * PNG, plus 3D scenes), and the `webbrowse` / `webfile` cards that hand a link
   * or a file to the OS. Defaults to on; when off the system prompt carries no
   * drawing block, while the transcript still renders pasted `mermaid` fences.
   */
  enhanced_figures?: boolean;
  /**
   * Compress every image on its way into the upstream request (Settings →
   * Advanced, on by default). The body is rewritten at the streaming choke
   * point — downscaled to `image_compression_max_dimension` and re-encoded at
   * `image_compression_quality` — while the stored message keeps the original
   * bytes, so every turn compresses from pristine input. Off sends the base64
   * payload untouched.
   */
  image_compression_enabled?: boolean;
  /**
   * JPEG quality of the request-side re-encode, 40–95; the backend clamps it.
   * 88 is the default: visually indistinguishable from the source while the
   * payload is a fraction of it.
   */
  image_compression_quality?: number;
  /**
   * Longest edge, in pixels, an image is downscaled to, 320–4096; the backend
   * clamps it. 1600 is the most a vision encoder still uses.
   */
  image_compression_max_dimension?: number;
  /**
   * Lock each conversation to the model of its first turn: the composer's picker
   * greys out once the conversation has a reply, and the backend refuses a turn
   * sent with another model. Off means a switch is allowed but always comes with
   * a history compression, because the provider caches prompts per model and a
   * switch otherwise re-reads the whole transcript cold. Defaults to off.
   */
  pin_model?: boolean;
  /**
   * Prefix the newest user message with a ≤200-character, confidence-ranked
   * hint of the memories matching it. The hint is request-only — the stored
   * message keeps the user's own text. Defaults to on; off means the model
   * relies on `memory search` alone.
   */
  memory_hint?: boolean;
  /**
   * Upper bound on model requests in one chat turn. `0` = unlimited; the
   * backend clamps it to 1000. When the budget is spent the turn sends one last
   * request without a tool list, so the assistant answers with what it has.
   */
  main_agent_max_rounds?: number;
  /**
   * Upper bound on tool calls executed in one chat turn. `0` = unlimited; the
   * backend clamps it to 5000. Calls beyond it are answered with a notice
   * instead of running.
   */
  main_agent_max_tool_calls?: number;
  /**
   * Disable a tool (or MCP tool) for the rest of the session after this many
   * consecutive failures, and tell the model to switch approach. `0` = never
   * disable; the backend clamps it to 50. A successful call resets the count.
   */
  tool_failure_limit?: number;
  /**
   * How many conversations may run a turn at the same time in one window.
   * `0` = unlimited; the backend clamps it to 16. A new chat while a reply
   * streams keeps the old turn running in the background; this bounds the
   * parallel API / tool load. Superseding turns of the SAME session do not
   * count as new slots.
   */
  max_concurrent_turns?: number;
  /**
   * Run independent tool calls of one assistant round at the same time.
   * Defaults to on; while it is off every round executes strictly in
   * `tool_calls` order (the behaviour before batching existed).
   */
  parallel_tools?: boolean;
  /**
   * How many calls of one round may run at once when `parallel_tools` is on.
   * `1` behaves like the switch being off; the backend clamps it to 8.
   */
  max_parallel_tools?: number;
  /**
   * Active workspace of *this window*. Instance-scoped: the primary persists it
   * in the shared `config.json`, a shadow window only in its temporary copy
   * (which is discarded when it closes).
   */
  workspace_dir?: string;
  /**
   * Workspaces activated so far, most recent first (the backend caps the list
   * at 10 and dedupes it case-insensitively). Filled by `apply_config`, so it
   * also reflects switches made by the titlebar switcher and a backup
   * restore; the titlebar indicator offers it as a menu. A shadow window
   * merges the entries it collected back into the shared config on exit, so
   * every window's dropdown sees the workspaces the others opened.
   */
  workspace_history?: string[];
  logger_output?: "file" | "println";
  /**
   * Light / dark resolution of the interface. `auto` follows the OS.
   */
  theme?: ThemeMode;
  /**
   * Colour scheme layered on top of the light / dark mode: `default`
   * (snow #FAFBFC canvas + Deep Slate ink + sky-blue #3B82F6 accent), `cream`
   * (乳白, the adjacent warm-white group washed with oklab gradients) or
   * `macaron` (无印骨 / Muji Bone: 骨白 off-white, 麻布 linen and 石灰 stone
   * under one sumi-ink accent — the id predates the rename and stays for
   * stored configs).
   */
  palette?: Palette;
  /**
   * Frosted-glass strength: `off` (opaque bars, no blur), `subtle` (12px),
   * `standard` (20px, the default) or `strong` (32px). Missing means
   * `standard`.
   */
  glass_effect?: GlassEffect;
  /**
   * Chat transcript background photo, as an app-data-relative path
   * (`backgrounds/chat-background-<id>.<ext>`). The bytes are copied there when
   * the photo is picked, so moving the original later changes nothing.
   */
  chat_background?: string | null;
  /**
   * UI language. Kept in the config so it survives restarts and travels with
   * exported backups; the frontend also caches it in `localStorage` so the
   * very first paint does not flash the wrong language.
   */
  language?: Language;
  auto_accept_confirm_kinds?: AutoAcceptKind[];
  check_updates_on_startup?: boolean;
  include_prerelease_updates?: boolean;
  /**
   * Show a desktop notification card when a chat turn settles (done or
   * failed) while the window is minimized or not focused. The card is the
   * app's own `notify` window (notify.rs), never an OS toast. Defaults to on.
   */
  notify_when_hidden?: boolean;
  /**
   * Keep a single running instance: launching the app again focuses the
   * window that is already open instead of starting a second process.
   * Read from `config.json` at process start, so a change applies after the
   * app is restarted. When off, every later launch gets its own window on a
   * temporary config copy — see `InstanceInfo`.
   */
  single_instance?: boolean;
  /**
   * Retention window (days) for the request / interaction log tables. Older
   * rows are dropped at startup and when the monitor compacts the database.
   * 0 keeps logs forever; chat history is never pruned.
   */
  log_retention_days?: number;
  /**
   * How long the *text* of a log row is kept, in days. Past this window the row
   * stays — type, actor, tool name, duration, timestamp and the real size +
   * fingerprint in its metadata — and only `input_data` / `output_data` are
   * dropped, so the monitor's counts, token totals and tool ranking stay exact
   * while the bytes go early. 0 keeps the text for as long as the row lives.
   */
  log_payload_retention_days?: number;
  /**
   * Per-payload budget (KiB) for one row of the log tables: the head and the
   * tail of a payload are kept, the middle is cut and marked, and the payload's
   * real size + fingerprint move into the row's metadata.
   *
   * One `llm_api` row holds the whole prompt of its round, which is what
   * inflates the database (a 10 674-round history measured 4.3 GB against a
   * 45 MB transcript). The prompt is rebuilt from the message history and never
   * read back from the log, so the cap costs no reasoning quality. 0 keeps full
   * payloads.
   */
  log_payload_max_kb?: number;
  /**
   * Record API rounds, tool output and MCP traffic into `interaction_log`.
   *
   * Off by default: one row keeps the whole prompt of the round it belongs
   * to, which is what inflates `chat.db`, and only the interaction monitor
   * reads it back. Session history and the `api_requests` row of each round
   * (response text + usage counters) keep being written either way, so this
   * switch narrows what is stored instead of blanking the turn's own data.
   */
  log_interactions?: boolean;
  /**
   * Rewrite the database file after a chat session is deleted, so its disk
   * space comes back at once instead of at the next "Compact DB". Off by
   * default: the rewrite takes seconds on a large file.
   */
  vacuum_after_session_delete?: boolean;
  /**
   * Injection checks (Settings → Security): the passive per-request
   * accounting. The endpoint probe is a manual button and stores nothing here.
   * Missing means on, 256 tokens.
   */
  security?: SecurityConfig;
  /**
   * Backup target (Settings → Backup): a local directory or a WebDAV
   * collection, and how many archives to keep. Backend: `AppConfig::backup`.
   */
  backup?: BackupConfig;
  /**
   * Per-model provider override for the compatibility layer: model id →
   * adapter id (`openai` / `deepseek` / `qwen` / `kimi` / `gemini` / `minimax` / `glm`).
   * Absent = inferred
   * from the model id and the endpoint host. Backend: `AppConfig::model_providers`.
   */
  model_providers?: Record<string, string>;
  /**
   * Provider profiles (Settings → API): several OpenAI-compatible endpoints,
   * each with its own base URL, API key and model-name patterns. A request's
   * endpoint is resolved from the model it is sent with; models that match no
   * profile keep `api_base_url` / `api_key`. Backend: `AppConfig::providers`.
   */
  providers?: ProviderProfile[];
}

/** Injection checks (Settings → Security). */
export interface SecurityConfig {
  /**
   * Record the user-character count of every request and compare the
   * provider's reported prompt tokens against the local estimate. Off means
   * new requests record nothing, so the report cannot compare them.
   */
  user_injection_check?: boolean;
  /**
   * How many tokens a round may exceed the local prompt estimate before it is
   * reported as carrying content this app never sent. The backend clamps the
   * value to 8–100000 and falls back to 256.
   */
  user_injection_threshold?: number;
}

/**
 * One OpenAI-compatible provider endpoint and the model-name patterns that
 * route to it (Settings → API → providers). The first profile with a matching
 * pattern supplies the base URL and the API key for a request.
 */
export interface ProviderProfile {
  /** Stable id for the settings list (never interpreted by the backend). */
  id: string;
  /** Display name shown in the settings list. */
  name: string;
  /** OpenAI-compatible base URL, e.g. `https://api.moonshot.cn/v1`. */
  base_url: string;
  /** Sealed in `config.json`; the IPC reply carries it in plaintext. */
  api_key: string;
  /** Model-name patterns: exact id or `*` wildcard (`kimi-*`), case-insensitive. */
  models: string[];
}

/** A WebDAV collection that holds the backups (Settings → Backup). */
export interface WebDavTarget {
  /** Base collection URL, e.g. `https://dav.example.com/remote.php/dav/files/me`. */
  url: string;
  username: string;
  /** Sealed in `config.json`; the IPC reply carries it in plaintext. */
  password: string;
  /** Collection below `url` that holds the archives (blank = `url` itself). */
  remote_dir: string;
  /** Allow sending the password over plain `http://` (off by default). */
  allow_insecure_http: boolean;
}

/**
 * Where backup archives go. `target` is `"local"` or `"webdav"`; `keep` is how
 * many archives the target keeps (`null` / absent = keep all).
 */
export interface BackupConfig {
  target: string;
  /** Local directory; blank = `<app-data>/backups`. */
  local_dir: string;
  webdav: WebDavTarget;
  keep?: number | null;
  /**
   * Automatic backup interval in hours (`null` / absent = off). The scheduler
   * runs while the app is open; the last attempt lives in
   * `<app-data>/backup-auto.json`.
   */
  auto_hours?: number | null;
}

export interface ModelSettings {
  temperature?: number;
  top_p?: number;
  reasoning_effort?: string;
  max_complete_tokens?: number;
  max_tokens?: number;
}

/**
 * Humanization layer ("voice"): one switch, two halves. The backend renders
 * these values into a short block of style rules appended to the END of the
 * system prompt (`prompt::voice_block`), and `enabled` also turns on the typing
 * rhythm in `src/pacing.ts` — there is deliberately no second switch, because a
 * sped-up reply and an unpaced one are the same tell.
 *
 * The values are ids, not free text, so a hand-edited `config.json` cannot ask
 * the prompt for a tier it has no words for; the backend normalises unknown
 * values instead of failing to parse.
 */
export interface VoiceConfig {
  /** Off = not a single byte appended, no rule applied, no pacing. */
  enabled?: boolean;
  /** How much warmth the rules allow. */
  intensity?: "restrained" | "natural" | "warm";
  /** Current mood preset; empty = no mood line. */
  mood?: "" | "calm" | "warm" | "cheerful" | "low" | "focused";
  /**
   * Let the layer open the conversation on its own once the chat has gone
   * quiet — an unfinished plan, a long silence, a late hour. Only read while
   * `enabled` is on; the timing rules live in `src/initiative.ts`.
   */
  proactive?: boolean;
}

/**
 * Voice input engine for the titlebar capsule (Settings → System → 语音输入).
 * `local` runs SenseVoice-Small int8 through sherpa-onnx in this process
 * (`crate::asr`); `system` drives the OS dictation adapters (Windows `Win+H`,
 * macOS `startDictation:`). Values are ids — the backend normalises anything
 * else back to `local` / `auto`.
 */
export interface VoiceInputConfig {
  /** Master switch (Settings → Voice): off hides the titlebar microphone entry. */
  enabled?: boolean;
  /** `local` (default) or `system`. */
  engine?: "local" | "system";
  /** SenseVoice language hint: `auto` (default) or `zh` / `en` / `ja` / `ko` / `yue`. */
  language?: "auto" | "zh" | "en" | "ja" | "ko" | "yue";
  /** Inverse text normalization (punctuation, numbers) inside SenseVoice. */
  use_itn?: boolean;
  /** Inference threads for the recognizer, 1–8 (2 default). */
  num_threads?: number;
  /** Auto-listen again after each answer (continuous conversation loop), true default. */
  continuous?: boolean;
  /** Capsule microphone-toggle shortcut (`Ctrl+M` default; `""` = disabled). */
  toggle_shortcut?: string;
}

/**
 * The chat background after it was copied into `<app_data>/backgrounds/`.
 *
 * `path` is what the config stores (portable across machines and MSIX
 * redirects); `data_url` is the same bytes as a `data:` URL, which the
 * frontend turns into a Blob URL for the `--chat-bg-photo` token.
 */
export interface ChatBackground {
  path: string;
  data_url: string;
}

/** One key/value pair: a CLI agent's env var, or a cloud agent's header. */
export interface KeyValue {
  key: string;
  value: string;
}
