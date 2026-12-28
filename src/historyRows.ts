/**
 * DB row → `Message` conversion, shared by the History panel and the
 * background-turn re-attach path.
 *
 * The History panel lives in its own lazy chunk, so this converter sits in a
 * leaf module: `App.tsx` needs it when a webview reload re-attaches to a turn
 * that kept running in the background (the driver's seed transcript comes
 * from the same persisted rows), and importing the panel itself would drag
 * the whole lazy chunk into the boot graph.
 */
import type { HistoryRecord, HistoryRole } from "./api";
import type {
  Attachment,
  ChatInjection,
  Message,
  ToolCallEntry,
} from "./types";

/**
 * Restore a multimodal `MessageContent` from its DB-stored string form.
 * Falls back to the raw string for plain text or malformed rows.
 */
export function parseStoredContent(raw: string): Message["content"] {
  if (!raw) return "";
  const trimmed = raw.trimStart();
  if (trimmed.startsWith("[")) {
    try {
      const parsed = JSON.parse(raw);
      if (Array.isArray(parsed)) return parsed as Message["content"];
    } catch { /* fall through to plain text */ }
  }
  return raw;
}

/**
 * Restore the `Attachment[]` array from its DB-stored JSON form.
 * Returns `undefined` for missing/malformed rows so the message falls
 * back to the legacy `<details>` regex in `ChatMessage`.
 */
export function parseStoredAttachments(
  raw: string | undefined
): Attachment[] | undefined {
  if (!raw) return undefined;
  try {
    const parsed = JSON.parse(raw);
    if (Array.isArray(parsed) && parsed.length > 0) {
      return parsed as Attachment[];
    }
  } catch { /* fall through */ }
  return undefined;
}

/**
 * Convert the DB rows of one session into renderable chat messages. All
 * columns (tool calls, reasoning, attachments) are restored so the loaded
 * conversation renders exactly like the live one.
 */
/**
 * A stored call as a reload may show it.
 *
 * A reload cannot resume a running step, but it must not invent a success
 * either: `running` becomes neutral ("skipped"), a real failure stays an error,
 * and the live-only thinking counter is dropped (its text was never persisted).
 */
function settleEntry(entry: ToolCallEntry): ToolCallEntry {
  return {
    ...entry,
    status:
      entry.status === "error"
        ? "error"
        : entry.status === "done" || entry.status === "skipped"
          ? entry.status
          : "skipped",
    thinking: undefined,
  };
}

/**
 * The stub list a transcript page sends instead of the calls themselves.
 *
 * Each element is `[status, kind, tool, action]` — exactly what the *closed*
 * tool card reads for a row it is not showing: its status counts and its kind
 * strip. The newest call arrives whole (`tool_calls_last`), because the closed
 * card previews it with its outcome (`✓ lines 40–80 · 0.8s`). Opening the group
 * is what asks for the rest (`loadRowToolCalls`).
 */
function digestToToolCalls(
  digest: string,
  last: string | undefined,
): ToolCallEntry[] | undefined {
  let tuples: unknown;
  try {
    tuples = JSON.parse(digest);
  } catch {
    return undefined;
  }
  if (!Array.isArray(tuples) || tuples.length === 0) return undefined;
  const entries = tuples.map((item): ToolCallEntry => {
    const [status, kind, tool, action] = Array.isArray(item) ? item : [];
    return settleEntry({
      task_id: "",
      agent_name: "",
      description: "",
      status: status as ToolCallEntry["status"],
      ...(kind ? { kind: kind as ToolCallEntry["kind"] } : {}),
      ...(tool ? { tool: String(tool) } : {}),
      ...(action ? { action: String(action) } : {}),
    });
  });
  if (last) {
    try {
      const full = JSON.parse(last) as ToolCallEntry;
      if (full && typeof full === "object") {
        entries[entries.length - 1] = settleEntry(full);
      }
    } catch { /* keep the stub — the group still counts and opens */ }
  }
  return entries;
}

/**
 * A stored `tool_calls` column as entries a reload can render.
 *
 * Also the reader `loadRowToolCalls` goes through, so the list a page fetches
 * on its first open is normalised exactly like the one it would have got with
 * the page: a pending inline confirmation is dead the moment the turn ended and
 * is never replayed, and a step that was still running becomes neutral.
 */
export function parseStoredToolCalls(raw: string): ToolCallEntry[] | undefined {
  try {
    const parsed = (JSON.parse(raw) as ToolCallEntry[]).map(settleEntry);
    return parsed.length > 0 ? parsed : undefined;
  } catch {
    return undefined;
  }
}

export function recordsToMessages(sessionRecords: HistoryRecord[]): Message[] {
  const messages: Message[] = [];
  for (const r of sessionRecords) {
    let toolCalls: ToolCallEntry[] | undefined;
    if (r.tool_calls_digest) {
      toolCalls = digestToToolCalls(r.tool_calls_digest, r.tool_calls_last);
    } else if (r.tool_calls) {
      toolCalls = parseStoredToolCalls(r.tool_calls);
    }
    const attachments = parseStoredAttachments(r.attachments);
    let injections: ChatInjection[] | undefined;
    if (r.injections) {
      try {
        const parsed = JSON.parse(r.injections) as ChatInjection[];
        if (Array.isArray(parsed) && parsed.length > 0) injections = parsed;
      } catch { /* ignore malformed */ }
    }
    let usageMeta: Message["usage_meta"];
    if (r.usage_meta) {
      try {
        const parsed = JSON.parse(r.usage_meta) as Message["usage_meta"];
        // Malformed JSON must never break a transcript; a partial object is
        // only usable when the duration and token counts exist.
        if (
          parsed &&
          typeof parsed.duration_ms === "number" &&
          typeof parsed.total_tokens === "number"
        ) {
          usageMeta = parsed;
        }
      } catch { /* ignore malformed */ }
    }
    messages.push({
      id: crypto.randomUUID(),
      role: r.role as "user" | "assistant",
      content: parseStoredContent(r.content),
      ...(attachments ? { attachments } : {}),
      ...(injections ? { injections } : {}),
      ...(usageMeta ? { usage_meta: usageMeta } : {}),
      tool_calls: toolCalls,
      ...(r.tool_calls_digest ? { tool_calls_digest: true } : {}),
      ...(r.reasoning_content ? { reasoning_content: r.reasoning_content } : {}),
      // The thinking sidecar a transcript page sends instead of the text: the
      // card still draws (and shows its peek), and the body arrives when it is
      // opened (`loadRowReasoning`).
      ...(r.reasoning_chars ? { reasoning_chars: r.reasoning_chars } : {}),
      ...(r.reasoning_peek ? { reasoning_peek: r.reasoning_peek } : {}),
      ...(r.error ? { error: r.error } : {}),
      ...(r.status ? { status: r.status as Message["status"] } : {}),
      dbId: r.id,
    });
  }
  return messages;
}

/**
 * The history row's sub-agent badge: the first role's name, then `+N` for the
 * rest, plus every name for the tooltip. `null` when the conversation embedded
 * no role.
 *
 * A snapshot taken before `name` existed carries only the `+token`; the token
 * (then the id) is the fallback label so the badge never renders empty.
 */
export function historyRoleBadge(
  roles: readonly HistoryRole[] | undefined,
): { label: string; names: string[] } | null {
  const names = (roles ?? [])
    .map((role) => role.name.trim() || role.token.trim() || role.id)
    .filter(Boolean);
  if (names.length === 0) return null;
  const label = names.length > 1 ? `${names[0]} +${names.length - 1}` : names[0];
  return { label, names };
}
