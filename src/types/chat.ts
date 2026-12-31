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
   * Wall-clock time of a settled sub-agent task, measured on the frontend from
   * `started_at` when `agent-task-done` / `agent-task-error` arrives. Ordinary
   * tool rows carry `outcome.duration_ms` instead; absent on rows persisted
   * before the field existed (and on a settled row's digest stub).
   */
  elapsed_ms?: number;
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
   * The mbus this task was dispatched under (`agent-plan-start`'s `bus_id`),
   * stamped on the agent row so a meeting-room deep link can find its mission.
   * Absent when the turn ran without mbus.
   */
  bus_id?: string;
  /**
   * What the call produced, measured by the backend when it settled (see
   * `tools/outcome.rs`). The transcript's row renders it as numbers and a
   * preview; absent on rows from before this channel existed, which must keep
   * rendering exactly as they did.
   */
  outcome?: ToolCallOutcome;
  /**
   * Characters of the turn's body text that had already streamed when this
   * call was opened — the anchor the transcript's inline flow orders the call
   * by. Stamped live by the webview (`App.tsx`, `backgroundTurns.ts`), rides
   * along in the persisted `tool_calls` JSON. Absent on rows written before
   * the flow existed (and on a transcript page's digest stubs until the full
   * list is fetched), which render as the legacy "all calls, then the body".
   */
  text_at?: number;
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
  /**
   * The arguments the call was made with, as JSON, clipped (≤ 2000 chars) —
   * what the inspector panel shows as the call's input. Absent for a call made
   * with no arguments, and on rows persisted before the field existed.
   */
  input?: string;
  /**
   * Head of the result for the inspector panel (≤ 4000 chars): longer than
   * `preview`, still not the whole result. Absent when interaction recording is
   * off or on rows persisted before the field existed.
   */
  output?: string;
  /**
   * The file text a `file_actions` call carried (≤ 8000 chars): what a `read`
   * returned, what a `write` wrote, the patch a `patch` applied, the diff a
   * `diff` produced. The inspector shows it directly, as the text it is.
   * Absent for every other tool, and on rows persisted before the field
   * existed.
   */
  content?: string;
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
    /** `topic` = a group channel post, `direct` = one-to-one; absent on old rows. */
    kind?: "direct" | "topic";
  };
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
  /**
   * Size of the thinking block and the tail window its collapsed card reads,
   * when only the sidecar was loaded (a transcript page). `reasoning_content`
   * is absent until the card is opened, which is what fetches it — the trace is
   * the largest payload a turn stores, and a collapsed card used to render it
   * into the DOM anyway.
   */
  reasoning_chars?: number;
  reasoning_peek?: string;
  streaming?: boolean;
  tool_calls?: ToolCallEntry[];
  /**
   * The list above is a *digest*: a transcript page sent lightweight per-call
   * stubs (status/kind/tool/action plus flow anchors, and the newest call
   * whole) to place the rounds without shipping full outcomes. The rounds draw
   * from it on the first paint; `loadRowToolCalls` fetches the full list when a
   * group is opened — see `tool_calls_digest` in `api/history.ts`.
   */
  tool_calls_digest?: boolean;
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
   * `peer_message` is a note another conversation sent through
   * `session_activity` `send`: it renders like any injected note (the text
   * itself names the sender and says it is not a user request).
   */
  kind?: "background_result" | "peer_message";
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
 * One inline answer the desktop notification card offers for a blocked gate.
 * Mirrors `NotifyAction` in `src-tauri/src/notify.rs`.
 */
export interface NotifyAction {
  /** The wire value the click sends back: `allow` / `deny` for an approval,
   *  the option's own text for a question answer, `retry` for a failed turn. */
  id: string;
  /** The button's label, already in the app's UI language. */
  label: string;
  /** `danger` paints the label in `--c-danger` (a deny). */
  tone?: "danger";
}

/**
 * The blocked wait the notification card can answer in place — an approval or
 * a single-question `todos ask` form. The card's `actions` answer it through
 * `confirm_command` / `todo_ask_reply`; absent, the card is the plain
 * click-to-open toast.
 */
export interface NotifyGate {
  /** The pending wait's request id — the reply commands match it, and the
   *  card drops itself when that wait closes. */
  request_id: string;
  /** The question an `ask` action answers. Absent on an approval. */
  question_id?: string;
}

/**
 * One card of the stack the `notify-show` event carries. Mirrors `NotifyCard`
 * in `src-tauri/src/notify.rs`.
 */
export interface NotifyCard {
  /** This card's id — what `dismiss_notify_card` names. */
  id: number;
  title: string;
  body: string;
  /** `"done"` | `"error"` | `"ask"` | `"confirm"` — semantic status only. */
  kind: string;
  /** The conversation the card speaks for, if any. */
  session_id?: string | null;
  /** The blocked wait it can answer in place, when it is the card of one. */
  gate?: NotifyGate | null;
  /** The card's buttons, in display order; empty = no action row (and the
   *  shorter card). */
  actions: NotifyAction[];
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
