/**
 * How a tool row ended, or how far it got.
 *
 * `queued` and `waiting` are steps of their own, not shades of `running`: a
 * round's calls are known before the first one starts (a barrier can wait
 * seconds behind its concurrent siblings), and a call waiting for the user's
 * approval is stuck on a decision, not working. `blocked` is not `error`
 * either — the guard refused to run the tool, so nothing was attempted and the
 * turn's failure count never saw it.
 */
export type ToolCallStatus =
  | "queued"
  | "waiting"
  | "running"
  | "done"
  | "error"
  | "blocked"
  | "cancelled"
  | "skipped";

export interface ToolCallEntry {
  task_id: string;
  agent_name: string;
  /**
   * 1-based position of a planner-dispatched sub-agent inside this turn
   * (`#1`, `#2`, …), assigned by the frontend in event order. Absent for
   * planner/selector/aggregator rows, ordinary tool calls and old history.
   */
  agent_index?: number;
  /**
   * Row kind. `agent` is a sub-agent task row: it owns its own status and is
   * never settled by a main-chat tool event. Absent means an ordinary tool /
   * planner row (or a row persisted before the field existed).
   */
  kind?: "agent" | "planner" | "tool";
  description: string;
  status: ToolCallStatus;
  /**
   * The tool this row is about (`run_shell`, `file_actions`, …) and, for
   * `file_actions`, its action. Sent by the backend with every lifecycle event
   * so the row can draw its kind glyph before the call runs; absent on rows
   * persisted before the field existed, which fall back to the neutral glyph.
   */
  tool?: string;
  action?: string;
  /** Why a `blocked` row never ran: `disabled` or `budget`. */
  blocked_reason?: string;
  summary?: string;
  error?: string;
  /** Epoch ms when the row was created; drives the live elapsed timer. */
  started_at?: number;
  /**
   * Latest tool the sub-agent is running (`agent-task-tool`). Shown instead of
   * an empty summary while a round produces no content, so the row keeps
   * moving between model calls.
   */
  activity?: string;
  /**
   * Live reasoning preview for a sub-agent task. Only the character count is
   * kept — the reasoning text is never persisted in the mission report.
   */
  thinking?: { chars: number; started_at: number };
  /**
   * Set when this entry records a `use_skill` load. Persisted with the entry
   * (DB `tool_calls` column) and sent back to the backend as `loaded_skills`,
   * so a skill is loaded at most once per session.
   */
  skill_name?: string;
  /**
   * Set while this entry tracks a background tool task (`run_in_background`).
   * The id is the backend `bg-…` task id, so the cancel button can stop it and
   * `background-task-state` events update the same row.
   */
  background?: boolean;
  /**
   * Workspace-relative directory the sub-agent was told to work in
   * (`agent-task-start`). Absent when it ran in the workspace root.
   */
  cwd?: string;
  /**
   * Mission-bus (mbus) activity for this task row. Counts are live; the full
   * message log lives in the Agent Mission panel. `last.body` is clipped before
   * it is persisted with the tool-call entry.
   */
  mbus?: ToolCallMbus;
  /**
   * What the call produced, measured by the backend when it settled (see
   * `tools/outcome.rs`). The transcript's row renders it as numbers and a
   * preview; absent on rows from before this channel existed, which must keep
   * rendering exactly as they did.
   */
  outcome?: ToolCallOutcome;
}

/**
 * Structured result of one tool call.
 *
 * The tool's output never reaches the frontend — it is the model's context —
 * so line counts, exit codes and the failure line are measured in Rust and
 * arrive as numbers. Words stay here: every field is rendered through i18n,
 * never as a pre-formatted string from the backend.
 */
export interface ToolCallOutcome {
  /** Raw tool name (`run_shell`, `file_actions`). */
  tool: string;
  /** First line of a failure, clipped. Present only when the call failed. */
  error?: string;
  /**
   * Last line of the result, clipped — the one line of output a row shows.
   * Absent when the result was empty; the head is in `preview`.
   */
  last_line?: string;
  /** Process exit code (`run_shell`). */
  exit_code?: number;
  /** First/last line `file_actions read` returned (1-based, inclusive). */
  line_from?: number;
  line_to?: number;
  /** Lines in the result body. */
  lines?: number;
  /** Bytes of the result body, or of the content a `write` wrote. */
  bytes?: number;
  /** The result was clipped before the model saw it. */
  truncated?: boolean;
  /** `file_actions search` hits and the files they came from. */
  matches?: number;
  files?: number;
  /** Lines a patch / diff added and removed. */
  added?: number;
  removed?: number;
  /** Wall-clock time the call took; 0 when it was never timed. */
  duration_ms: number;
  /** Head of the result (≤ 12 lines / 800 chars), for the expander. */
  preview?: string;
}

/** One sub-agent ↔ planner / peer message summary shown on a task row. */
export interface ToolCallMbus {
  sent: number;
  received: number;
  last?: {
    direction: "in" | "out";
    /** Display label: "Planner", a peer agent name, or "#topic". */
    label: string;
    body: string;
  };
}

/**
 * One background tool task, mirrored from the Rust `BackgroundTaskSnapshot`
 * (`background-task-state` events, `list_background_tasks` command).
 */
export interface BackgroundTaskState {
  id: string;
  session_id: string;
  tool: string;
  label: string;
  status: "running" | "done" | "failed" | "cancelled";
  started_at_ms: number;
  elapsed_ms: number;
  preview?: string;
}

/**
 * A pending delay timer created by the assistant through the `timer_set` tool.
 *
 * When it fires, the backend emits `timer-fired` and the frontend injects
 * `message` into the chat session identified by `session_id` as a new user turn,
 * so the assistant resumes the task. Mirrors the Rust `TimerEntry` in
 * `src-tauri/src/timer.rs`.
 */
export interface TimerEntry {
  id: string;
  session_id: string;
  /** Short human-readable label for the timer bar, e.g. "collect logs". */
  label: string;
  /** Instruction injected into the chat when the timer fires. */
  message: string;
  /** Creation time, milliseconds since the UNIX epoch. */
  created_at: number;
  /** Fire time, milliseconds since the UNIX epoch. */
  fire_at: number;
}

/**
 * Cross-platform "system awake" lock state. Mirrors `SleepLockState` in
 * `src-tauri/src/tools/timer.rs`: held while a timer is pending or a chat turn
 * is streaming, which keeps the OS from suspending mid-task.
 */
export interface SleepLockState {
  /** True while the OS has been asked not to idle-suspend. */
  active: boolean;
  /** Number of live holders (pending timers, running turns, …). */
  holders: number;
}

/**
 * One background process started by `run_shell` with `run_type: "serve"`.
 * Mirrors `ServeProcessInfo` in `src-tauri/src/tools/serve.rs`; the Tools panel
 * polls it to monitor running serve processes and stop them.
 */
export interface ServeProcessInfo {
  id: string;
  pid: number;
  /** Shell the script runs in (`bash`, `sh`, `powershell`, `pwsh`). */
  shell_type: string;
  /** Script preview, clamped by the backend. */
  code: string;
  cwd: string;
  /**
   * The chat session whose turn spawned this process. The transcript's
   * background panel renders only its own conversation's servers; the snapshot
   * itself is global (several callers want the whole list).
   */
  session_id: string;
  /** `running`, `exited`, `lost`, `stopped` or `unknown`. */
  state: string;
  exit_code: number | null;
  /** Seconds since the process was started. */
  uptime_secs: number;
  /** Tail of stdout/stderr (last few lines). */
  recent_output: string;
}

/**
 * One part of a multimodal `Message.content`. Mirrors the OpenAI Chat
 * Completions `messages[].content` array element shape.
 *
 * - `text`      — plain text segment
 * - `image_url` — image, either a remote URL or a `data:` URL produced by the
 *                 `read_workspace_file_bytes` command for a `@file` mention
 * - `file`      — generic file (e.g. PDF) using the newer
 *                 `{ type: "file", file: { filename, file_data } }` shape
 * - `input_audio` — audio clip as base64 (`wav` / `mp3`, per the OpenAI
 *                 Chat Completions schema)
 */
export type ContentPart =
  | { type: "text"; text: string }
  | {
    type: "image_url";
    image_url: { url: string; detail?: "auto" | "low" | "high" };
  }
  | {
    type: "file";
    file: { filename: string; file_data: string };
  }
  | {
    type: "input_audio";
    input_audio: { data: string; format: "wav" | "mp3" };
  };

/**
 * `messages[].content` payload. A plain string is equivalent to a one-part
 * `[{ type: "text", text: <content> }]` array — the API accepts both.
 */
export type MessageContent = string | ContentPart[];

/**
 * Display-only metadata for a file the user attached to a user message.
 * Used to render pills/thumbnails and to keep file names visible after the
 * multimodal content is rendered.
 */
export interface Attachment {
  name: string;
  /**
   * How the attachment reaches the model: `text` is inlined into the prompt,
   * the others become a content part (`image_url` / `file` / `input_audio`) and
   * therefore need the matching model capability — see
   * `supportsAttachmentKind` in `attachments.ts`.
   */
  kind: "text" | "image" | "file" | "audio";
  /** MIME type when known (e.g. `image/png`, `application/pdf`). */
  mime?: string;
  /** `data:` URL for binary attachments (image / file). */
  data_url?: string;
  /** Original text for text attachments (also preserved in `content` parts). */
  text_content?: string;
  /**
   * Workspace-relative path of the file that holds this attachment's text when
   * it is too big to keep in the history row (a converted PDF mention caches its
   * Markdown under `.data/tmp/pdf/`).
   *
   * The stored copy drops `text_content` once this is set — the text still
   * reaches the model through the message `content`, so the attachment record
   * only has to remember where the file is. See `compactAttachmentsForDb` in
   * `attachments.ts`.
   */
  path?: string;
}

export interface Message {
  id: string;
  role: "user" | "assistant" | "system" | "tool_group";
  content: MessageContent;
  reasoning_content?: string;
  streaming?: boolean;
  tool_calls?: ToolCallEntry[];
  /** Display metadata for files attached to a user message. */
  attachments?: Attachment[];
  /**
   * Messages the user pushed into this assistant turn while it was already
   * running (`inject_user_message`). They belong to the assistant row — one
   * turn is one message — but were real user input the model answered after
   * seeing, so history replays them as user messages.
   */
  injections?: ChatInjection[];
  /**
   * UI-only failure text for an assistant turn that could not finish. It is
   * rendered under the partial reply but never persisted as model content and
   * never sent in the context; the partial `content`/`reasoning_content` can
   * still be replayed so a continuation request picks up where it stopped.
   */
  error?: string;
  /**
   * Outcome of a persisted assistant turn. `error` / `stopped` mark partial
   * turns whose visible output stays usable but which should not be treated
   * as a completed reply. `undefined` means a normal completed turn.
   */
  /**
   * `interrupted` is the app's own verdict, not the user's: the terminal event
   * never arrived, or the process went away mid-answer, and the row was settled
   * from what was on screen. It is kept apart from `stopped` so a reply the user
   * ended never looks like one the app lost.
   */
  status?: "done" | "error" | "stopped" | "interrupted";
  /** Database row id from history table (only for persisted messages). */
  dbId?: number;
  /**
   * Statistics of the turn that produced this assistant row, stamped when the
   * turn ends and restored from `history.usage_meta`. Absent on legacy rows.
   */
  usage_meta?: TurnUsageMeta;
}

/**
 * Turn statistics shown next to a reply's action buttons: the wall-clock
 * duration of the whole turn and the token counts summed over every request
 * it made (tool rounds and the budget wrap-up included).
 */
export interface TurnUsageMeta {
  /** Wall-clock milliseconds from send to the turn's terminal event. */
  duration_ms: number;
  prompt_tokens: number;
  completion_tokens: number;
  total_tokens: number;
  /**
   * Prompt tokens served from the provider cache. Only present when at least
   * one request of the turn reported a cache dialect — a `0` is a real
   * zero-hit figure, an absent field means "no cache feedback".
   */
  cached_tokens?: number;
  /** `cached_tokens / prompt_tokens` for the whole turn (0…1). */
  hit_ratio?: number;
  /**
   * Thinking phase of the turn, summed over its requests: the backend measures
   * the time to the first *answer* token of every request that streamed
   * reasoning first (`chat-usage.reasoning_ms`). Absent when no request
   * reasoned, and on rows written before this was recorded — the thinking card
   * hides its clock rather than printing a number it does not have.
   */
  reasoning_ms?: number;
}

/** One mid-turn message the user added while the assistant was working. */
export interface ChatInjection {
  /** Generated by the UI; `chat-injected` echoes it back once delivered. */
  id: string;
  text: string;
  /** Unix milliseconds, rendered as the "added at" clock label. */
  created_at_ms: number;
  /**
   * `background_result` marks the automatic delivery of a background tool
   * task's output. The UI labels it differently and clamps the preview; the
   * full text still travels into the conversation history.
   */
  kind?: "background_result";
}

/**
 * Confirmation kinds the backend can send with `confirm-required` — and the only
 * values `auto_accept_confirm_kinds` can meaningfully hold.
 *
 * The command kinds mirror `RiskLevel::confirm_kind()` in
 * `src-tauri/src/tools/risk.rs`: L0 (`dangerous`), L1 (`system_config`),
 * L2 (`user_software`) and L3 (`user_data`) require approval, while L4-L6 never
 * prompt at all. Keep this union in sync with the Rust side.
 */
export type ConfirmKind =
  | "dangerous"
  | "system_config"
  | "user_software"
  | "user_data"
  /** `cli` / `cloud` sub-agents (approved per agent in the Sub Agents panel). */
  | "external_agent";

/**
 * Values persisted in `auto_accept_confirm_kinds`. `"*"` is the
 * "auto-approve everything" wildcard: the backend matches it against every
 * confirmation kind — including kinds added in a later version — so the Tools
 * panel's one-click toggle keeps working after an upgrade.
 */
export type AutoAcceptKind = ConfirmKind | "*";

/** UI languages bundled with the frontend (see `src/i18n`). */
export type Language = "en" | "zh-CN" | "zh-TW";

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

/**
 * One row of the titlebar workspace switcher (`workspace_history_entries`).
 *
 * The list is derived on the backend — recorded history plus the *resolved*
 * current workspace — so the popup never has to rebuild it from `AppConfig`,
 * which only knows `workspace_dir: None` for the default (app-data) workspace
 * and not the path that resolves to.
 */
export interface WorkspaceHistoryEntry {
  path: string;
  /** `false` once the folder was moved or deleted since it was last used. */
  exists: boolean;
  /** The workspace this window shows right now. */
  current: boolean;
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
   * Per-model capabilities learned from the merged public capability catalogue
   * (models.dev, OpenRouter, `basellm/llm-metadata`) when the model catalogue
   * was refreshed ("Fetch Models From API"). Keyed by the remote model id;
   * `model_name` inside the value is the catalogue entry it was matched to,
   * stored normalised (lowercase, flattened).
   * Informational only — never sent upstream.
   */
  model_metadata?: Record<string, ModelMetadata>;
  /**
   * Per-model "thinking depth", picked next to the model selector in the chat
   * toolbar and sent as `reasoning_effort` (`minimal` | `low` | `medium` |
   * `high`). Keyed by model id; absent = let the provider decide. Falls back to
   * `model_settings.reasoning_effort`.
   */
  model_reasoning_effort?: Record<string, string>;
  model_settings?: ModelSettings;
  /**
   * DS-Format (DeepSeek format): pass `reasoning_content` back on assistant
   * messages as DeepSeek-family thinking models require. DeepSeek-family
   * models always get it automatically; the switch only forces it for other
   * providers.
   */
  ds_format?: boolean;
  system_message?: string;
  /**
   * Human-tone layer ("voice"): a short block of style rules appended to the
   * END of the system prompt (so the cached prefix survives), plus the
   * transcript-side typing cadence. Missing = the backend's own default, which
   * is enabled / `natural` / paced.
   */
  voice?: VoiceConfig;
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
   * (Pure White + Electric Blue), `cream` (乳白, the adjacent warm-white
   * group washed with oklab gradients) or `macaron` (马卡龙, a pink / white
   * pastel scheme with a rose-pink accent).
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

/** One HTTP round trip of the endpoint injection probe. */
export interface ProbeAttempt {
  status: number;
  ok: boolean;
  /** `null` when the endpoint returned no `usage` object. */
  prompt_tokens: number | null;
  completion_tokens: number | null;
  total_tokens: number | null;
  duration_ms: number;
  /** Model output — only filled for the dump request. */
  content: string | null;
  error: string | null;
}

/** Result of the endpoint probe (`run_injection_probe`). */
export interface InjectionProbe {
  endpoint: string;
  model: string;
  verdict: "clean" | "suspicious" | "risk" | "unknown";
  /** Reported baseline prompt tokens minus the expected ~8 for one message. */
  injected_tokens: number | null;
  threshold_warn: number;
  threshold_risk: number;
  baseline: ProbeAttempt;
  /** The model's own account, present when the count deviated or was asked for. */
  dump: ProbeAttempt | null;
  note: string | null;
}

/** One accounted request of a conversation. */
export interface UserInjectionRow {
  id: number;
  timestamp: string;
  model: string;
  prompt_tokens: number;
  user_chars: number | null;
  body_chars: number | null;
  prompt_estimate: number | null;
  expected_delta: number | null;
  observed_delta: number | null;
  /** `observed_delta - expected_delta` — content this app never sent. */
  residual: number | null;
  verdict: "ok" | "risk" | "skipped" | "unknown";
}

/** Per-request injection accounting of one conversation. */
export interface UserInjectionReport {
  enabled: boolean;
  threshold: number;
  rows: UserInjectionRow[];
  risk_count: number;
  verdict: "risk" | "clean" | "unknown";
  note: string | null;
}

/** A bundle attached to a GitHub release. */
export interface UpdateAsset {
  name: string;
  download_url: string;
  size: number;
  kind: string;
  recommended: boolean;
}

/** Result of a GitHub release update check. */
export interface UpdateInfo {
  current_version: string;
  latest_version: string;
  has_update: boolean;
  release_name: string;
  release_notes: string;
  release_url: string;
  published_at?: string;
  prerelease: boolean;
  assets: UpdateAsset[];
  has_platform_asset: boolean;
  platform: string;
}

/** Payload of the `update-download-progress` event. */
export interface UpdateDownloadProgress {
  asset_name: string;
  downloaded: number;
  total: number;
  done: boolean;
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
 * Capability metadata for one model, merged from three public catalogues —
 * [`models.dev`](https://models.dev/api.json),
 * [`OpenRouter`](https://openrouter.ai/api/v1/models) and
 * [`basellm/llm-metadata`](https://github.com/basellm/llm-metadata) (in that
 * priority order, so models.dev supplies the numbers) — by
 * `fetch_model_metadata`, and — once matched — persisted per remote model id in
 * {@link AppConfig.model_metadata}.
 *
 * `model_name` is the catalogue entry the model was matched to, stored
 * normalised (lowercase, flattened — see `normalizeModelName` in
 * `src/utils/modelMetadata.ts`), so it is not necessarily identical to the
 * remote model id; `match_score` records how close the two names were
 * (1 = identical after normalisation). Mirrors the Rust `ModelMetadata` struct
 * in `src-tauri/src/model_metadata.rs`.
 */
export interface ModelMetadata {
  model_name: string;
  vendor?: string;
  description?: string;
  /**
   * Raw llm-metadata tags, e.g. `["Tools", "Reasoning", "1M"]`. Only that feed
   * publishes tags, so an entry known to the other two starts empty and is
   * filled from there.
   */
  tags?: string[];
  /** Context window in tokens (`limit.context`, `context_length`, size tag). */
  context_length?: number;
  /**
   * Largest completion the model accepts, when a source reports one
   * (`limit.output` on models.dev, `max_completion_tokens` on OpenRouter).
   */
  max_output_tokens?: number;
  supports_tools?: boolean;
  /** "Thinking" / chain-of-thought models. */
  supports_reasoning?: boolean;
  supports_vision?: boolean;
  supports_files?: boolean;
  supports_audio?: boolean;
  open_weights?: boolean;
  deprecated?: boolean;
  /**
   * Catalogues that contributed to this entry, in priority order:
   * `models.dev`, `openrouter`, `llm-metadata`.
   */
  sources?: string[];
  /** 0–1 name similarity; only present on persisted (matched) entries. */
  match_score?: number;
}

/**
 * One file offered by the composer's `@` mention popup
 * (`workspace_files::list_workspace_files`).
 */
export interface WorkspaceFileEntry {
  /** Workspace-relative path with `/` separators. */
  path: string;
  /** File name (basename) — what the popup filters on first. */
  name: string;
  /** Lowercase extension without the dot; `""` when there is none. */
  ext: string;
  size: number;
}

/** A text file sliced to a 1-based line range (`read_workspace_file_range`). */
export interface WorkspaceFileRange {
  text: string;
  total_lines: number;
  start_line: number;
  end_line: number;
  /** The requested range ran past the end of the file and was clamped. */
  truncated: boolean;
}

/**
 * One figure the assistant drew, saved as a PNG (`figures::save_figure`).
 *
 * The webview rasterises the SVG / 3D canvas and sends the bytes; the backend
 * only names and writes the file, under `<workspace>/figures/`.
 */
export interface SavedFigure {
  /** Workspace-relative path with `/` separators. */
  path: string;
  bytes: number;
  /** That name already existed, so a `-2`, `-3`… suffix was used. */
  renamed: boolean;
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

export interface Skill {
  name: string;
  description: string;
  system_prompt: string;
  /** Allowlist of executable names for direct execution (empty = unrestricted). */
  allowed_commands?: string[];
  allowed_tools?: string[];
  context?: string;
  agent?: string;
  license?: string;
  version?: string;
  author?: string;
  /** Evolution memory keys this skill archives (written by `memory consolidate`). */
  source_memory?: string[];
}

/** One ranked row of the read-only self-evolution memory panel. */
export interface EvolutionMemoryEntry {
  rank: number;
  key: string;
  title: string;
  kind: string;
  tags: string[];
  importance: number;
  confidence: number;
  /** Times a real result contradicted this fact (trust calibration). */
  contradictions: number;
  /** One-line reason of the most recent conflict, if any. */
  last_conflict?: string | null;
  evidence: number;
  uses: number;
  pinned: boolean;
  source: string;
  updated_at: string;
  chars: number;
  score: number;
  /** Whether the entry fits the prompt budget on the current ranking. */
  injected: boolean;
}

/** A skill that archives consolidated evolution-memory entries. */
export interface ArchivedSkill {
  name: string;
  entries: number;
  chars: number;
  skill_exists: boolean;
}

export type McpTransport = "stdio" | "sse" | "http" | "stream-http";

export interface McpServer {
  id: string;
  name: string;
  transport: McpTransport;
  /** stdio only */
  command: string;
  args: string[];
  env: Record<string, string>;
  /** sse / http / stream-http only */
  url: string;
  auth_token: string;
  enabled: boolean;
  /**
   * `""` / `"user"` for a panel-owned entry, `"self-evolution"` for a server
   * the assistant built with the `mcp_self` tool.
   */
  source?: string;
  /** Workspace-relative script path of a self-built server (`.data/mcp/<slug>/server.py`). */
  definition_path?: string;
}

export type McpLogLevel = "info" | "warn" | "error";

export interface McpLogEntry {
  /** Milliseconds since UNIX epoch. */
  ts: number;
  level: McpLogLevel;
  message: string;
}

// ─── Plugins ─────────────────────────────────────────────────────────────────

/** How a plugin provides its instances (mirrors `PluginTransport`). */
export type PluginTransport = "spawn" | "service" | "both";

/**
 * One installed plugin, as `plugin.json` and the loader describe it.
 * `id` is always the folder name under `.data/plugins/`.
 */
export interface PluginView {
  id: string;
  name: string;
  version: string;
  description: string;
  /** Resolved runtime: `python` / `node` / `shell` / `exec` / `auto`. */
  runtime: string;
  entry: string;
  /** Explicit interpreter override; empty when the runtime decides. */
  command: string;
  enabled: boolean;
  auto_start: boolean;
  instances: number;
  tools: string[];
  subscriptions: string[];
  /** `""` / `"user"`, or `"self-evolution"` for a plugin the model wrote. */
  source: string;
  dir: string;
}

/** A plugin plus the manager-only columns (transport, settings mode, liveness). */
export interface PluginEntry extends PluginView {
  transport: PluginTransport;
  /** The app starts this service plugin's process and hands it the endpoint. */
  managed: boolean;
  /** `schema` (generic form), `page` (plugin-supplied HTML) or `none`. */
  config_mode: "schema" | "page" | "none";
  config_page: string | null;
  /** Instances ready to take a request right now. */
  running: number;
  /** The manifest's `ipc` block, defaults filled in (mirrors `IpcPolicy`). */
  ipc: PluginIpcPolicy;
}

/** What a plugin may do through the IPC bridge. */
export interface PluginIpcPolicy {
  /** Master switch: `false` refuses every method, whatever `allow` says. */
  enabled: boolean;
  /** Method names, or prefixes ending in `*`. */
  allow: string[];
  /** Event names the bridge may push back (`chat-*`). */
  events: string[];
  /** Turn-level methods (`chat_completion`, `chat.send`). */
  turns: boolean;
  calls_per_minute: number;
  turns_per_minute: number;
}

/** What one export wrote (mirrors `PluginExportReport` in Rust). */
export interface PluginExportReport {
  id: string;
  /** Absolute path of the archive the user picked. */
  path: string;
  /** Files written, the manifest included. */
  files: number;
  /** Size of the archive on disk, in bytes. */
  bytes: number;
  /** Files left out: hidden ones, editor backups, settings without a schema. */
  skipped: number;
  /** Paths (relative to the plugin folder) of the hidden files, editor backups
   * and symlinks left out; a trailing `/` marks a folder. Absent on older backends. */
  skipped_names?: string[];
  /** Secret values removed from the packed config.yaml. */
  secrets_removed: number;
  /** Whether the archive carries the plugin's settings at all. */
  settings_exported: boolean;
  /** Why the settings stayed behind, when the schema could not be read. */
  settings_note: string | null;
}

/** What one import installed (mirrors `PluginImportReport` in Rust). */
export interface PluginImportReport {
  plugin: PluginView;
  dir: string;
  files: number;
  bytes: number;
  /** Where the copy this import replaced was moved; `null` for a fresh install. */
  replaced: string | null;
  /**
   * What the runtime check found once the files were in place: the interpreter
   * and the declared dependencies, installed. `null` when nothing was checked
   * (no app-data environment). A non-empty `problems` means the plugin is
   * installed but cannot start until each line is addressed.
   */
  runtime: PluginRuntimeReport | null;
}

/** One runtime preparation pass (mirrors `RuntimeReport` in Rust). */
export interface PluginRuntimeReport {
  /** One line per finding or command, in the order they were attempted. */
  lines: string[];
  /** What still has to happen before the plugin can start; each names its fix. */
  problems: string[];
}

export type PluginInstanceState = "starting" | "ready" | "failed" | "stopped";

/** One long-lived plugin instance (a spawned child or an attached service). */
export interface PluginInstanceView {
  plugin_id: string;
  /** `"<plugin>#<index>"`, the id the bus routes on. */
  label: string;
  index: number;
  generation: number;
  state: PluginInstanceState;
  pid: number | null;
  inflight: number;
  restarts: number;
  started_at_ms: number;
  last_error: string | null;
}

/** A `plugin.json` that could not be loaded; the rest still work. */
export interface PluginIssue {
  dir: string;
  error: string;
}

/** What a service plugin dials to attach to the bus. */
export interface PluginLinkEndpoint {
  protocol: string;
  host: string;
  port: number;
  /** `host:port`, ready to paste into a client. */
  address: string;
  /** Workspace secret every attach must present. */
  token: string;
}

/** Everything the plugin manager window renders in one shot. */
export interface PluginManagerState {
  plugins: PluginEntry[];
  instances: PluginInstanceView[];
  endpoint: PluginLinkEndpoint | null;
  issues: PluginIssue[];
  /** Bumped whenever the registry or the settings change. */
  revision: number;
}

export type PluginFieldKind =
  | "text"
  | "multiline"
  | "number"
  | "integer"
  | "boolean"
  | "enum"
  | "path"
  | "secret"
  | "json"
  | "multiselect"
  | "list"
  | "keyvalue"
  | "url"
  | "color"
  | "code";

/**
 * A control hint from the schema, normalized by the backend into this closed
 * set — an unknown word there becomes `""`, never a broken form.
 */
export type PluginFieldPresentation =
  | ""
  | "dropdown"
  | "segmented"
  | "slider"
  | "textarea"
  | "file"
  | "directory";

export interface PluginFieldOption {
  value: string;
  label: string;
}

/** One settings field: schema plus its current value. */
export interface PluginConfigField {
  key: string;
  /** Wire name is `type` (the Rust field is renamed for that reason). */
  type: PluginFieldKind;
  title: string;
  description: string;
  placeholder: string;
  unit: string;
  value: unknown;
  /** `secret` fields never carry the value: `true` means one is stored. */
  has_value: boolean;
  required: boolean;
  min: number | null;
  max: number | null;
  step: number | null;
  max_length: number | null;
  options: PluginFieldOption[];
  /** Folded into the "advanced" disclosure. */
  advanced: boolean;
  reveal_when: { key: string; equals: unknown } | null;
  /** Declared default; `null` when the schema has none (always for `secret`). */
  default: unknown;
  presentation: PluginFieldPresentation;
  /** Columns to span in a two-column section. */
  span: number;
  max_items: number | null;
}

export interface PluginConfigSection {
  key: string;
  title: string;
  description: string;
  /** Static line under the description. */
  note: string;
  /** 1 or 2, already clamped by the backend. */
  columns: number;
  collapsed: boolean;
  fields: PluginConfigField[];
}

export interface PluginConfigForm {
  title: string;
  description: string;
  sections: PluginConfigSection[];
}

/** One validation failure; an empty `key` means the page, not a field. */
export interface PluginFieldError {
  key: string;
  message: string;
}

/** One plugin's settings page, as the window draws it. */
export interface PluginConfigView {
  plugin_id: string;
  mode: "schema" | "page" | "none";
  page: string | null;
  form: PluginConfigForm | null;
  errors: PluginFieldError[];
  /** The schema file exists but could not be parsed. */
  schema_error: string | null;
}

export interface PluginLogEntry {
  ts_ms: number;
  level: string;
  message: string;
}

/** One line of the plugin message bus audit ring. */
export interface PluginBusRecord {
  seq: number;
  ts_ms: number;
  kind: "request" | "reply" | "event" | "timeout" | "rejected";
  plugin: string;
  instance?: string;
  topic: string;
  tool?: string;
  ok?: boolean;
  duration_ms?: number;
  recipients: string[];
  detail: string;
}

export interface SubAgent {
  id: string;
  name: string;
  description: string;
  /** Execution backend; the other type's settings are ignored. */
  agent_type: AgentType;
  // ── `llm` backend ──
  system_prompt: string;
  model?: string;
  max_tokens?: number;
  max_complete_tokens?: number;
  temperature?: number;
  allowed_tools: string[];
  allowed_skills: string[];
  max_iterations: number;
  /**
   * `llm` only: inject the tools of every enabled MCP server. The task owns
   * its own MCP server processes and stops them when it ends.
   */
  enable_mcp?: boolean;
  // ── `llm` file-backed definition ──
  /** Display emoji from the md frontmatter (content, not a UI icon). */
  emoji?: string;
  /** Author color from the md frontmatter; stored, never painted as a UI accent. */
  color?: string;
  /** Relative path under `<app_data>/agents` holding the definition. */
  file?: string;
  /** Frontmatter parse error for a discovered file. */
  parse_error?: string;
  /** Whether `sub_agents.json` already has a config entry for this agent. */
  configured?: boolean;
  // ── `cli` backend ──
  cli: CliAgentSettings;
  // ── `cloud` backend ──
  cloud: CloudAgentSettings;
  /**
   * `cli` / `cloud` agents only: ask the user before this agent's first run in
   * each app session. Off = the enabled switch is the standing authorization.
   */
  require_approval: boolean;
  enabled: boolean;
}

/**
 * One row of the composer's `+agent` popup: an enabled `llm` sub-agent whose
 * system prompt can be embedded into a new session. The prompt itself is not
 * part of this payload — the backend snapshots it when the session starts.
 */
export interface AgentMention {
  id: string;
  name: string;
  description: string;
  emoji?: string;
  /** The token inserted after `+` in the composer. */
  token: string;
}

export interface AgentOrchestration {
  /** Sub-agent system: advertises and allows `call_subagent`. */
  use_agents: boolean;
  /**
   * Automatic planning pass (agent selection + task plan) before every answer.
   * Off keeps `call_subagent`, so the main agent delegates manually.
   */
  auto_plan: boolean;
  auto_configure: boolean;
  /**
   * Model the planner runs on: the agent selection, the task plan and the mbus
   * supervisor. Missing / `null` follows the main chat model; sub-agents keep
   * their own `model`.
   */
  planner_model?: string | null;
  max_concurrent: number;
  mode: "parallel" | "sequential";
  /** Mission message bus + planner supervision (default true). */
  mbus_enabled: boolean;
  /**
   * Max mbus messages between any two sub-agents, both directions combined.
   * Reaching it blocks the pair and asks the planner to mediate. `0` disables
   * the per-pair cap.
   */
  mbus_pair_limit: number;
}

/** One key/value pair: a CLI agent's env var, or a cloud agent's header. */
export interface KeyValue {
  key: string;
  value: string;
}

/**
 * How a sub-agent is executed:
 * - `llm`   — the built-in autonomous LLM loop (tools + mission state);
 * - `cli`   — a headless coding CLI installed on this machine;
 * - `cloud` — a remote HTTP agent endpoint.
 */
export type AgentType = "llm" | "cli" | "cloud";

/**
 * Settings of a `cli` agent. `command` + `args` form the argv template:
 * `{prompt}`, `{model}`, `{cwd}` and `{agent_name}` are substituted before
 * spawning. With `prompt_via: "stdin"` the prompt is piped to the child.
 */
export interface CliAgentSettings {
  command: string;
  args: string[];
  prompt_via: "arg" | "stdin" | string;
  model_args: string[];
  env: KeyValue[];
  /** Run timeout in seconds; 0 = no timeout. */
  default_timeout_seconds: number;
}

/**
 * Settings of a `cloud` agent: an HTTP endpoint that accepts the task and
 * returns the result, optionally asynchronously through `poll_url`.
 */
export interface CloudAgentSettings {
  endpoint: string;
  token: string;
  headers: KeyValue[];
  /** JSON body template. `{prompt}` / `{agent_name}` / `{cwd}` are escaped; `{image_b64}` / `{image_data_url}` / `{images_data_urls}` (a full JSON array value) inject the task's input images; any other `{key}` comes from the delegating call's `params`. */
  body_template: string;
  /** Dot path into the response holding the text (e.g. `choices.0.message.content`). */
  result_path: string;
  /** Overall timeout in seconds covering polling; 0 = no timeout. */
  timeout_seconds: number;
  /** Per-request HTTP timeout in seconds; 0 = the built-in 600 s. */
  request_timeout_seconds?: number;
  /** Seconds to wait before the first poll (video APIs spend their first ~20-30 s queueing). */
  poll_first_delay_seconds?: number;
  /** Status-query HTTP method: "get" (default) or "post". */
  poll_method?: string;
  /** Async mode: poll this URL (`{id}` placeholder). Empty = single response. */
  poll_url: string;
  poll_id_path: string;
  poll_status_path: string;
  poll_done_values: string[];
  poll_failed_values: string[];
  poll_interval_seconds: number;
}

/** Result of `probe_agent_cli`: the resolved executable and its output. */
export interface CliProbe {
  command: string;
  resolved_path: string;
  exit_code?: number | null;
  output: string;
}

/** Result of `probe_agent_cloud`: endpoint reachability. */
export interface CloudProbe {
  endpoint: string;
  reachable: boolean;
  status?: number | null;
  detail: string;
}

/** `agent-task-token` payload: one streamed chunk of agent output. */
export interface AgentTaskTokenEvent {
  task_id: string;
  /** Chat session the task belongs to; the listener drops other sessions. */
  session_id?: string | null;
  token: string;
}

/**
 * `agent-task-tool` payload: one tool call on a sub-agent task row.
 *
 * `phase: "progress"` carries only `text` (a one-line progress note emitted by
 * the tool itself); `"start"` / `"done"` bracket the actual call. The row's
 * status is never derived from this event — it only feeds the activity line.
 */
export interface AgentTaskToolEvent {
  task_id: string;
  /** Chat session the task belongs to; the listener drops other sessions. */
  session_id?: string | null;
  phase: "start" | "progress" | "done";
  tool?: string;
  detail?: string;
  text?: string;
  duration_ms?: number;
  ok?: boolean;
}

/** `agent-task-reasoning` payload: one streamed reasoning delta. */
export interface AgentTaskReasoningEvent {
  task_id: string;
  /** Chat session the task belongs to; the listener drops other sessions. */
  session_id?: string | null;
  token: string;
}

export interface AgentTaskEvent {
  task_id: string;
  /** Chat session the task belongs to; the listener drops other sessions. */
  session_id?: string | null;
  agent_id: string;
  agent_name: string;
  description?: string;
  summary?: string;
  error?: string;
  /** Terminal outcome of a task (`agent-task-done`). */
  status?: "success" | "stopped" | "error";
  /** Why a planned task never ran (unknown agent, unmet dependency, stop). */
  reason?: string;
  /**
   * Workspace-relative directory the task was told to work in. `null` (or
   * absent) means the workspace root.
   */
  cwd?: string | null;
}

/** One live `agent-mbus-message` event (planner or sub-agent publish). */
export interface AgentMbusMessageEvent {
  bus_id: string;
  session_id: string;
  from_id: string;
  from_name: string;
  target_kind: "direct" | "topic";
  /** Task id for direct, topic name for topic. */
  target_id: string;
  topic: string;
  body: string;
  recipients: Array<{ id: string; name: string }>;
  created_at_ms: number;
}

/**
 * One line of a sub-agent's live conversation (agents side panel).
 *
 * Consecutive streamed chunks of the same kind are merged into one entry, so a
 * long answer stays a handful of nodes instead of one per token.
 */
export interface AgentTranscriptEntry {
  /** `text` = assistant answer, `reasoning` = thinking, `tool` = a call. */
  kind: "text" | "reasoning" | "tool";
  text: string;
  /** Timestamp of the last chunk merged into this entry (epoch ms). */
  at: number;
}

/** Live conversation of one sub-agent task, keyed by task id in `App`. */
export interface AgentTranscriptTask {
  task_id: string;
  agent_id: string;
  agent_name: string;
  status: "running" | "done" | "error";
  /** Chat the task belongs to; the panel shows the current chat's runs only. */
  session_id?: string | null;
  /** The brief the planner handed to the agent (empty for a direct run). */
  prompt?: string;
  entries: AgentTranscriptEntry[];
  updated_at: number;
}

/** `agent-planner-state`: live supervision status for the planner row. */
export interface AgentPlannerStateEvent {
  session_id: string;
  bus_id: string;
  task_id: string;
  status: "thinking" | "monitoring" | "done" | "stopped" | "error";
  activation: number;
  task_count: number;
  activity: string;
}

/** `agent-planner-action`: one planner decision mirrored into the tool group. */
export interface AgentPlannerActionEvent {
  session_id: string;
  bus_id: string;
  task_id: string;
  action_id: string;
  activation: number;
  round: number;
  /** schedule | send | status | history | subscribe | unsubscribe | finish */
  action: string;
  status: "running" | "done" | "error";
  target: string;
  detail: string;
  created_at_ms: number;
}

/** Persisted mission-bus message rendered in the Agent Mission panel. */
export interface AgentBusMessage {
  id: number;
  bus_id: string;
  from_id: string;
  from_name: string;
  target_kind: "direct" | "topic";
  target_id: string;
  to_name: string;
  topic: string;
  body: string;
  recipient_count: number;
  created_at: string;
}

/**
 * Selector decision for one turn (`agent-selection` event). `delegate: false`
 * means the request is answered without sub-agents.
 */
export interface AgentSelectionEvent {
  /** Chat session the decision belongs to; the listener drops other sessions. */
  session_id?: string | null;
  delegate: boolean;
  confidence: number;
  agents: Array<{ id: string; name: string; role: string; why: string }>;
}

export interface AgentMissionTask {
  task_id: string;
  name: string;
  description: string;
  status: "pending" | "in_progress" | "completed" | string;
}

export interface AgentMissionSnapshot {
  mission_id: string;
  session_id: string;
  agent_id: string;
  agent_name: string;
  /** Mission bus of the orchestration batch; null for direct call_subagent runs. */
  bus_id?: string | null;
  root_task_description: string;
  root_task_context: string;
  status: string;
  mission_accomplished: boolean;
  episodic_summary: string;
  final_report: string;
  /** Legacy `ask_main_agent` log. The tool is gone, so new missions leave it empty. */
  help_notes?: string;
  active_tasks: AgentMissionTask[];
  active_task_count: number;
  created_at: string;
  updated_at: string;
}

/** One file in a session's deliverable exchange area (`.data/deliver/<session>/`). */
export interface DeliverableFile {
  /** Path relative to the batch directory, `/`-separated. */
  relative: string;
  /** Absolute path on disk, used for "reveal in folder". */
  path: string;
  size: number;
}

/** One mission batch of deliverables inside a chat session. */
export interface DeliverableBatch {
  /** Batch directory name (`<stamp>-<8hex>`). */
  batch: string;
  /** Absolute batch directory path. */
  path: string;
  files: DeliverableFile[];
}

/**
 * Per-skill status metadata, stored per workspace in
 * `<workspace>/.data/skills.status`. Only `enabled` drives the chat request —
 * the rest is provenance shown in the Skills panel.
 */
export interface SkillStatusEntry {
  enabled: boolean;
  /** `user` (written through the Skills panel) or `self-evolution`. */
  source: string;
  enabled_at?: string;
  updated_at?: string;
  last_seen_at?: string;
  file_mtime?: string;
}

export interface SkillsStatus {
  version: number;
  updated_at?: string;
  skills: Record<string, SkillStatusEntry>;
}

/** One item of a session's todo list (`todos` tool / `<workspace>/.data/todos`). */
export interface TodoRecord {
  id: string;
  session_id: string;
  list_id: string;
  title: string;
  description: string;
  status: string;
  position: number;
  created_at: string;
  updated_at: string;
  completed_at: string | null;
}

/** A whole todo list plus its derived counters, as stored on disk. */
export interface TodoListSummary {
  list_id: string;
  session_id: string;
  title: string;
  description: string;
  total: number;
  pending: number;
  in_progress: number;
  completed: number;
  cancelled: number;
  created_at: string;
  updated_at: string;
  todos: TodoRecord[];
}

/** Payload of the `todo-state` Tauri event. */
export interface TodoStateEvent {
  type: "todo_state" | "todo_updated" | "todo_cleared" | "todo_list_changed";
  list_id?: string;
  session_id?: string;
  summary?: TodoListSummary;
  todo?: TodoRecord;
}

/** One question of a `todos ask` form, normalized by the backend. */
export interface TodoAskQuestion {
  id: string;
  title: string;
  description?: string;
  /** Selectable answers; absent = free-text question. */
  options?: string[];
  /** A manual input is offered beside (or instead of) the options. */
  allow_custom: boolean;
}

/** Payload of the `todo-ask` Tauri event (and of `get_pending_todo_ask`). */
export interface TodoAskRequest {
  request_id: string;
  session_id?: string;
  call_id?: string;
  topic?: string;
  questions: TodoAskQuestion[];
}

/** One submitted answer, addressed by question id. */
export interface TodoAskAnswer {
  id: string;
  value: string;
}

/**
 * Payload of the `confirm-required` Tauri event (and of
 * `get_pending_confirm`): a tool call is blocked until the user allows or
 * denies it.
 *
 * `session_id` routes the gate to the conversation whose turn is blocked —
 * the payload is kept app-level, and only the visible session renders it.
 * `risk` carries the assessment of *this* command (null for asks that never
 * went through the risk engine, e.g. an external-agent approval), so a
 * dialog can never show another command's score.
 */
export interface ConfirmRequest {
  request_id: string;
  /** `tool_call.id` of the call that is asking, when it has one. */
  call_id?: string | null;
  session_id?: string | null;
  reason: string;
  cmd_type: string;
  code: string;
  confirm_kind?: string;
  requires_auth?: string;
  risk?: ConfirmRisk | null;
}

/** The `risk-assessment` figures of one command, as embedded in its ask. */
export interface ConfirmRisk {
  risk_level?: string;
  risk_score?: number;
  disposition?: string;
  blacklist_hits?: Array<{
    rule_id: string;
    severity: string;
    matched: string;
    contribution: number;
  }>;
  penalty_items?: Array<{ name: string; points: number }>;
}

/**
 * Phase of the silent maintenance pass, as announced by
 * `evolution-maintenance-state` while `running` is true. The empty state maps
 * it to a short status line instead of showing the idle greeting.
 */
export type EvolutionMaintenancePhase =
  | "inventory"
  | "files"
  | "skills"
  | "memory"
  | "wrap_up";

/**
 * Payload of `evolution-maintenance-state`.
 *
 * The silent maintenance turn (the empty-state "nap face") announces itself
 * here instead of using the `chat-*` stream, so it can never settle a real chat
 * reply. `running: false` always carries an outcome; `error` is present only
 * for `outcome: "error"` and `summary` is the model's final report for `done`.
 * Running events also carry the live phase / round / tool-call count.
 */
export interface EvolutionMaintenanceState {
  running: boolean;
  outcome?: "done" | "stopped" | "error";
  error?: string;
  summary?: string;
  phase?: EvolutionMaintenancePhase;
  round?: number;
  toolCalls?: number;
}

/**
 * Where the launch-time database pass stands — `db::startup_maintenance` in
 * `src-tauri/src/db/logs.rs`, announced by `startup-maintenance` and returned
 * by `get_startup_maintenance_state` (same payload on purpose: the pass starts
 * in `setup`, so a webview that loads mid-pass reads the phase once and then
 * follows the event).
 *
 * `checking` and `compacting` are the two the boot veil has to wait for;
 * `idle`, `done`, `deferred` and `failed` all mean the launch is free to
 * continue.
 */
export type StartupMaintenancePhase =
  | "idle"
  | "checking"
  | "compacting"
  | "deferred"
  | "done"
  | "failed";

export interface StartupMaintenanceState {
  phase: StartupMaintenancePhase;
  /** `chat.db` size before the rewrite, in bytes (`0` until measured). */
  bytes_before: number;
  /** … and after it (`0` until the rewrite finished). */
  bytes_after: number;
}
