import {
  invoke,
} from "@tauri-apps/api/core";
import { prefetchReasoningRows } from "../utils/transcriptCaches";
import {
  compactAttachmentsForDb,
} from "../attachments";
import type {
  Attachment,
  TurnUsageMeta,
} from "../types";

export interface HistoryRecord {
  id: number;
  session_id: string;
  role: string;
  content: string;
  timestamp: string;
  tool_calls?: string;
  reasoning_content?: string;
  /** JSON-serialized `Attachment[]` for user messages. */
  attachments?: string;
  /** JSON-serialized `ChatInjection[]` for assistant turns. */
  injections?: string;
  /** UI-only failure text restored for display. */
  error?: string;
  /** `done` / `error` / `stopped` for partial assistant turns. */
  status?: string;
  /** JSON with the turn's duration / token totals / cache hit. */
  usage_meta?: string;
  /**
   * Size of this row's thinking block, in characters, and the tail window its
   * collapsed card reads.
   *
   * A transcript page carries these *instead of* `reasoning_content`, which is
   * the largest payload a turn stores: the text is fetched by
   * `loadRowReasoning` when the card is opened. Absent on every other read
   * (the model's context, exports, the plugin bridge), which take the text
   * itself.
   */
  reasoning_chars?: number;
  reasoning_peek?: string;
  /**
   * One `[status, kind, tool, action]` per tool call, plus the newest call as a
   * full entry — what a *closed* tool group draws.
   *
   * A transcript page carries these *instead of* `tool_calls`, which is the
   * heaviest column a page used to read (measured: 1.06 MB over 56 rows in this
   * workspace, one row 191 calls / 170 KB). `loadRowToolCalls` fetches the real
   * list the first time the group is opened. Absent everywhere else.
   */
  tool_calls_digest?: string;
  tool_calls_last?: string;
  /**
   * Parallel to `tool_calls_digest`: one `[text_at, task_id, duration_ms]`
   * anchor per call, so a digest page can place tool rounds in the flow at
   * their real offsets without fetching the full list first. Absent on full
   * reads (where `tool_calls` itself is present).
   */
  tool_calls_anchors?: string;
}

/**
 * One `+agent` role a conversation carries, as the history sidebar names it:
 * the frozen snapshot's display name and `+token` — never its prompt.
 */
export interface HistoryRole {
  id: string;
  /** Display name at snapshot time; empty on a snapshot older than the field. */
  name: string;
  /** The `+token` the composer inserted — the fallback label for an empty name. */
  token: string;
}

/** One row of the history sidebar — no message bodies. */
export interface HistorySessionSummary {
  session_id: string;
  message_count: number;
  created_at: string;
  /** First user message text (clamped), used as the default title. */
  first_user_content: string;
  /**
   * The `+agent` roles the session's first send froze into it, in snapshot
   * order. Empty when the conversation embeds none.
   */
  roles: HistoryRole[];
}

export interface SessionMeta {
  session_id: string;
  title?: string;
  favorite: boolean;
  archived: boolean;
  /** The session's frozen `#` sub-workspace (`""` = the whole workspace). */
  sub_workspace?: string;
}

export async function saveHistory(
  sessionId: string,
  role: string,
  content: string,
  toolCalls?: string,
  reasoningContent?: string,
  attachments?: Attachment[],
  /** JSON-serialized `ChatInjection[]` for an assistant turn. */
  injections?: string,
  /** UI-only failure text; never part of the model context. */
  error?: string,
  /** `done` / `error` / `stopped`; omitted for a normal completed turn. */
  status?: string,
  /** Turn duration / token totals / cache hit, stored as JSON. */
  usageMeta?: TurnUsageMeta,
  /**
   * Turn this row belongs to. The backend stores the turn's terminal row
   * itself when the turn ends; passing the id makes this write an upsert over
   * that row instead of a second copy of the same reply. Omitted for a user
   * message, which is stored before its turn id exists.
   */
  turnId?: string,
): Promise<number> {
  // Serialise the attachments array as JSON so it can be stored in a
  // single TEXT column. Pass `null` (not `undefined`) when absent so the
  // Tauri command receives an explicit `None` and writes NULL.
  //
  // A converted PDF mention is stored by path instead of by text: its Markdown
  // is already in `content`, and the two copies would double the row.
  const stored =
    attachments && attachments.length > 0
      ? compactAttachmentsForDb(attachments)
      : undefined;
  const attachmentsJson =
    stored && stored.length > 0 ? JSON.stringify(stored) : null;
  return invoke("save_history", {
    sessionId,
    role,
    content,
    toolCalls: toolCalls ?? null,
    reasoningContent: reasoningContent ?? null,
    attachments: attachmentsJson,
    injections: injections ?? null,
    error: error ?? null,
    status: status ?? null,
    usageMeta: usageMeta ? JSON.stringify(usageMeta) : null,
    turnId: turnId ?? null,
  });
}

/**
 * List history sessions (newest activity first). `keyword` filters by session
 * id, message content or the first user message; omit it to list everything.
 * The payload never contains full message bodies.
 */
export async function listHistorySessions(
  keyword?: string,
): Promise<HistorySessionSummary[]> {
  return invoke("list_history_sessions", {
    keyword: keyword?.trim() ? keyword : null,
  });
}

/** Load every message of one session, oldest first (no truncation). */
export async function loadSessionMessages(
  sessionId: string,
): Promise<HistoryRecord[]> {
  return invoke("load_session_messages", { sessionId });
}

/** One page of a conversation, oldest row first. */
export interface SessionMessagesPage {
  messages: HistoryRecord[];
  /** Whether a row exists above the page — the next page is not empty. */
  has_more: boolean;
}

/**
 * One page of a conversation, oldest first.
 *
 * `beforeId` is the oldest row the caller already holds (`undefined` reads the
 * newest page); `limit` defaults to a screenful of turns on the backend. A page
 * is turn-aligned — it never opens with an answer whose question is above it.
 *
 * This is what the chat view mounts. `loadSessionMessages` stays the
 * "everything" read for the paths that genuinely need the whole transcript
 * (exports, the plugin bridge, re-attaching a running turn).
 */
export async function loadSessionMessagePage(
  sessionId: string,
  beforeId?: number,
  limit?: number,
): Promise<SessionMessagesPage> {
  const page = await invoke<SessionMessagesPage>("load_session_messages_page", {
    sessionId,
    beforeId: beforeId ?? null,
    limit: limit ?? null,
  });
  prefetchReasoningRows(page.messages);
  return page;
}

/**
 * The full thinking text of one stored row.
 *
 * The transcript page only carries `reasoning_chars` / `reasoning_peek` (see
 * `HistoryRecord`), so this is what the collapsed card asks for the first time
 * it is opened. `null` means the row never had a trace.
 */
export async function loadRowReasoning(
  rowId: number,
): Promise<string | null> {
  return invoke("load_row_reasoning", { rowId });
}

/**
 * Thinking text for several stored rows in one round-trip (`[row_id, text][]`).
 * Used by the shared reasoning cache so a page's thinking cards arrive in one
 * wave instead of one invoke per card. Rows without thinking text are omitted.
 */
export async function loadRowsReasoning(
  rowIds: number[],
): Promise<Array<[number, string]>> {
  return invoke("load_rows_reasoning", { rowIds });
}

/**
 * The full tool-call list of one stored row, as the webview stored it.
 *
 * The counterpart of `tool_calls_digest`: a page shows the closed card, and
 * opening it is what asks for the calls themselves.
 */
export async function loadRowToolCalls(
  rowId: number,
): Promise<string | null> {
  return invoke("load_row_tool_calls", { rowId });
}

export async function deleteHistory(sessionId: string): Promise<void> {
  return invoke("delete_history", { sessionId });
}

export async function deleteMessage(messageId: number): Promise<void> {
  return invoke("delete_message", { messageId });
}

/**
 * Delete every stored message after `afterMessageId` in one session.
 *
 * Retrying a failed turn regenerates the answer after a user message, so the
 * partial rows the failed attempt persisted must go before the new request —
 * otherwise a reload would replay them next to the retried reply. Returns the
 * number of rows removed.
 */
export async function deleteMessagesAfter(
  sessionId: string,
  afterMessageId: number,
): Promise<number> {
  return invoke("delete_messages_after", { sessionId, afterMessageId });
}

export async function forkSession(
  sourceSessionId: string,
  newSessionId: string,
  upToMessageId: number,
): Promise<number> {
  return invoke("fork_session", {
    sourceSessionId,
    newSessionId,
    upToMessageId,
  });
}

export async function updateSessionMeta(
  sessionId: string,
  fields: { title?: string; favorite?: boolean; archived?: boolean },
): Promise<void> {
  return invoke("update_session_meta", {
    sessionId,
    title: fields.title ?? null,
    favorite: fields.favorite ?? null,
    archived: fields.archived ?? null,
  });
}

export async function listSessionMeta(): Promise<SessionMeta[]> {
  return invoke("list_session_meta");
}

/**
 * Apply the configured log retention window, rewrite every stored payload down
 * to `log_payload_max_kb` and `VACUUM` the database file, so the space actually
 * returns to the disk (dropping or shrinking rows alone leaves the file size
 * unchanged).
 */
export async function compactDatabase(): Promise<CompactDbResult> {
  return invoke("compact_database");
}

// ─── Sub-Agent Management ─────────────────────────────────────────────────────

/** Result of a database compaction run. */
export interface CompactDbResult {
  /** Expired log rows dropped by the retention policy during this run. */
  rows_pruned: number;
  /**
   * Log rows that kept their row but lost their text, because
   * `log_payload_retention_days` is shorter than `log_retention_days`.
   */
  rows_payload_pruned: number;
  /** Log rows whose payload was rewritten down to `log_payload_max_kb`. */
  rows_shrunk: number;
  /** Prompt rows rewritten to keep only what the round before them lacked. */
  rows_shared: number;
  /** Log rows whose payload moved into a deflated blob beside the row. */
  rows_packed: number;
  /** Transcript rows whose reasoning block or tool-call list was deflated. */
  rows_history_packed: number;
  /** Archive sidecar rows dropped because their transcript row no longer exists. */
  rows_archive_pruned: number;
  /** Retention window (days) that was applied; `0` = pruning disabled. */
  retention_days: number;
  bytes_before: number;
  bytes_after: number;
}

/**
 * Delete every request/interaction log row. Message history is untouched.
 * Returns the number of removed rows; run `compactDatabase` to reclaim the
 * space on disk.
 */
export async function clearLogs(): Promise<number> {
  return invoke("clear_logs");
}
