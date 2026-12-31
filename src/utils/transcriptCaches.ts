/**
 * Cross-mount caches for transcript sidecars that a page read leaves out.
 *
 * Why they live at module scope (and not per `ChatMessage`): switching back to
 * a conversation that was open a moment ago remounts every bubble. With caches
 * inside the bubble, every thinking trace and every opened tool group was
 * fetched, parsed and rendered all over again on every switch. A bounded LRU
 * keyed by the database row id (`id` is unique and stable across reads) lets a
 * remount start with the text already on hand and turns N per-card `invoke`s
 * into one batched call per wave.
 */
import { invoke } from "@tauri-apps/api/core";

function loadRowsReasoning(rowIds: number[]): Promise<Array<[number, string]>> {
  return invoke("load_rows_reasoning", { rowIds });
}

function loadRowToolCalls(rowId: number): Promise<string | null> {
  return invoke("load_row_tool_calls", { rowId });
}

/** Window in ms that coalesces simultaneous per-row asks into one IPC call. */
export const REASONING_BATCH_WINDOW_MS = 24;
/** Most ids sent in one batch (keeps SQL `IN (...)` lists small and replies tidy). */
export const REASONING_BATCH_MAX_IDS = 128;

interface Deferred {
  promise: Promise<string>;
  resolve: (text: string) => void;
  reject: (error: unknown) => void;
}

function deferred(): Deferred {
  let resolve!: (text: string) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<string>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

export interface ReasoningCache {
  /** Synchronous lookup; `""` is a real cached answer ("this row has no trace"). */
  get(rowId: number): string | undefined;
  /** Fetch one row, joining the next shared batch if not cached/in flight. */
  fetch(rowId: number): Promise<string>;
  /** Start loading ids now (for page open); components share the same promises. */
  prefetch(rowIds: Iterable<number>): void;
  /** Drop everything (session deletes / tests). */
  clear(): void;
}

/**
 * Build an isolated reasoning cache (default instance below is module-level).
 * Exported as a factory so unit tests can drive fake timers and spy on the
 * fetcher without touching the singleton.
 */
export function createReasoningCache(
  fetchRows: (rowIds: number[]) => Promise<Array<[number, string]>>,
  maxChars = 8_000_000,
  maxEntries = 4_000,
): ReasoningCache {
  const values = new Map<number, string>();
  let cachedChars = 0;
  const inflight = new Map<number, Promise<string>>();
  const deferreds = new Map<number, Deferred>();
  const queued = new Set<number>();
  let timer: ReturnType<typeof setTimeout> | null = null;

  const touch = (rowId: number, text: string) => {
    const old = values.get(rowId);
    if (old !== undefined) {
      cachedChars -= old.length;
      values.delete(rowId);
    }
    values.set(rowId, text);
    cachedChars += text.length;
    while (
      values.size > 1 &&
      (cachedChars > maxChars || values.size > maxEntries)
    ) {
      const oldest = values.keys().next();
      if (oldest.done) break;
      const key = oldest.value;
      const removed = values.get(key);
      if (removed !== undefined) cachedChars -= removed.length;
      values.delete(key);
    }
  };

  const get = (rowId: number): string | undefined => {
    const hit = values.get(rowId);
    if (hit === undefined) return undefined;
    // Refresh recency without double-counting characters.
    values.delete(rowId);
    values.set(rowId, hit);
    return hit;
  };

  const runBatch = (ids: number[]) => {
    const batch = Array.from(new Set(ids));
    if (batch.length === 0) return;
    const involved = batch
      .map((id) => ({ id, slot: deferreds.get(id) }))
      .filter((item): item is { id: number; slot: Deferred } =>
        item.slot !== undefined,
      );
    for (const id of batch) deferreds.delete(id);

    fetchRows(batch).then(
      (pairs) => {
        const found = new Map<number, string>();
        for (const pair of pairs) {
          if (Array.isArray(pair) && typeof pair[0] === "number") {
            found.set(pair[0], String(pair[1] ?? ""));
          }
        }
        for (const { id, slot } of involved) {
          const text = found.get(id) ?? "";
          touch(id, text);
          inflight.delete(id);
          slot.resolve(text);
        }
      },
      (error: unknown) => {
        for (const { id, slot } of involved) {
          inflight.delete(id);
          slot.reject(error);
        }
      },
    );
  };

  const flush = () => {
    if (timer !== null) {
      clearTimeout(timer);
      timer = null;
    }
    const ids = Array.from(queued);
    queued.clear();
    if (ids.length === 0) return;
    for (let start = 0; start < ids.length; start += REASONING_BATCH_MAX_IDS) {
      runBatch(ids.slice(start, start + REASONING_BATCH_MAX_IDS));
    }
  };

  const enqueue = (rowIds: number[]) => {
    for (const id of rowIds) {
      if (typeof id !== "number" || !Number.isFinite(id)) continue;
      const cached = get(id);
      if (cached !== undefined) continue;
      if (!queued.has(id)) {
        queued.add(id);
        if (!deferreds.has(id)) {
          const slot = deferred();
          deferreds.set(id, slot);
          inflight.set(id, slot.promise);
          // Never let a pre-warmed row reject without a listener: callers that
          // want the text `fetch` the promise; `prefetch` swallows its branch.
          slot.promise.catch(() => {});
        }
      }
    }
    if (queued.size >= REASONING_BATCH_MAX_IDS) {
      flush();
      return;
    }
    if (queued.size > 0 && timer === null) {
      timer = setTimeout(flush, REASONING_BATCH_WINDOW_MS);
    }
  };

  return {
    get,
    fetch(rowId: number) {
      const cached = get(rowId);
      if (cached !== undefined) return Promise.resolve(cached);
      const pending = inflight.get(rowId);
      if (pending) return pending;
      enqueue([rowId]);
      return inflight.get(rowId)!;
    },
    prefetch(rowIds) {
      enqueue(Array.from(rowIds));
    },
    clear() {
      if (timer !== null) {
        clearTimeout(timer);
        timer = null;
      }
      queued.clear();
      values.clear();
      cachedChars = 0;
      inflight.clear();
      deferreds.clear();
    },
  };
}

const defaultReasoningCache = createReasoningCache(loadRowsReasoning);

/** Cached trace text (`""` = row had none); `undefined` = not fetched yet. */
export function getCachedReasoning(rowId: number): string | undefined {
  return defaultReasoningCache.get(rowId);
}

/** Fetch one row's trace through the shared batching cache. */
export function loadReasoningText(rowId: number): Promise<string> {
  return defaultReasoningCache.fetch(rowId);
}

/**
 * Preload a page's thinking traces right after `loadSessionMessagePage`, in
 * parallel with mounting the bubbles. Rows with `reasoning_content` already on
 * hand, or with a zero `reasoning_chars` count, are skipped.
 */
export function prefetchReasoningRows(
  rows: ReadonlyArray<{
    id: number;
    reasoning_chars?: number;
    reasoning_content?: string;
  }>,
): void {
  const ids: number[] = [];
  for (const row of rows) {
    if (row.reasoning_content) continue;
    if ((row.reasoning_chars ?? 0) <= 0) continue;
    ids.push(row.id);
  }
  if (ids.length > 0) defaultReasoningCache.prefetch(ids);
}

// ─── Full tool-call strings (fetched only when a group is opened) ───────────

const TOOL_TEXT_CACHE_MAX = 40;
const toolTexts = new Map<number, string | null>();
const toolInflight = new Map<number, Promise<string | null>>();

/**
 * The stored `tool_calls` string of one row, cached across remounts. Opening a
 * second tool group of the same row reuses the string already fetched for the
 * first one; switching away and back does too.
 */
export function loadRowToolCallsText(rowId: number): Promise<string | null> {
  if (toolTexts.has(rowId)) {
    const hit = toolTexts.get(rowId) ?? null;
    toolTexts.delete(rowId);
    toolTexts.set(rowId, hit);
    return Promise.resolve(hit);
  }
  const pending = toolInflight.get(rowId);
  if (pending) return pending;
  const p = loadRowToolCalls(rowId)
    .then((text) => {
      toolTexts.set(rowId, text);
      while (toolTexts.size > TOOL_TEXT_CACHE_MAX) {
        const oldest = toolTexts.keys().next();
        if (oldest.done) break;
        toolTexts.delete(oldest.value);
      }
      return text;
    })
    .finally(() => {
      toolInflight.delete(rowId);
    });
  toolInflight.set(rowId, p);
  return p;
}
