/**
 * A loaded transcript, mounted a batch at a time.
 *
 * Switching to a conversation used to mount every row in one React commit:
 * each `ChatMessage` runs markdown-it, highlight.js and KaTeX in a `useMemo`
 * on first render, so a history of thirty long replies built all of it before
 * the first frame of the new conversation could paint. Windowing a reply's
 * body (`utils/replyWindow.ts`) cut what one row costs; this cuts how many
 * rows pay it at once.
 *
 * The transcript is handed to React in two phases. The **tail** — the rows a
 * viewport can hold — is set synchronously, so the newest turn is on screen
 * at once. The rest is prepended in idle batches, oldest first within each
 * batch but every batch *before* the tail, so the array React reconciles only
 * ever grows at the front and the tail rows keep their identity.
 *
 * Scroll position: a loaded transcript is pinned to its newest turn, and the
 * first batch lands while that pin still holds (the follow-bottom effect runs
 * on `messages`). Once the user scrolls up, a prepend would shift the view by
 * the height of the rows added above; the caller compensates from the
 * `scrollHeight` delta it reads around each batch (`App.tsx`), which is why
 * this module only decides *when* and *which* rows, never touches the DOM.
 */
import { Message } from "../types";

/** Rows mounted synchronously: enough to fill a viewport with the newest turn. */
export const TRANSCRIPT_TAIL_ROWS = 8;

/** Rows per idle batch. Small enough that one batch fits a frame with margin. */
export const TRANSCRIPT_BATCH_ROWS = 10;

/** Idle budget per batch, ms; a busy main thread still makes progress via the timeout. */
const IDLE_TIMEOUT_MS = 300;

export interface TranscriptStage {
  /** The rows to hand to React first (the tail). */
  tail: Message[];
  /** Batches to prepend, oldest first; each is spliced in before the tail. */
  batches: Message[][];
}

/**
 * Split a loaded transcript into the synchronous tail and the idle batches.
 *
 * Short conversations (≤ `TRANSCRIPT_TAIL_ROWS`) yield one phase and no
 * batches, which is the common case and costs nothing extra.
 */
export function stageTranscript(messages: Message[]): TranscriptStage {
  if (messages.length <= TRANSCRIPT_TAIL_ROWS) {
    return { tail: messages, batches: [] };
  }
  const cut = messages.length - TRANSCRIPT_TAIL_ROWS;
  const head = messages.slice(0, cut);
  const batches: Message[][] = [];
  for (let index = 0; index < head.length; index += TRANSCRIPT_BATCH_ROWS) {
    batches.push(head.slice(index, index + TRANSCRIPT_BATCH_ROWS));
  }
  return { tail: messages.slice(cut), batches };
}

/**
 * Prepend `batch` to `current` without disturbing the rows already mounted.
 *
 * Returns a new array (React needs a new identity to re-render) whose tail
 * entries are the *same objects* as before, so the memoised rows do not
 * re-render; only the batch is new.
 */
export function prependBatch(current: Message[], batch: Message[]): Message[] {
  if (batch.length === 0) return current;
  return [...batch, ...current];
}

type Idle = { cancel: () => void };

/**
 * Run `step` once per idle slot until it returns `false`.
 *
 * `requestIdleCallback` with a timeout is used where it exists; elsewhere a
 * `setTimeout` keeps the batches coming. The returned `cancel` stops the
 * chain — a session switch or a reset must call it so an older transcript's
 * batches are not prepended to the new one.
 */
export function runIdleBatches(step: () => boolean): Idle {
  let cancelled = false;
  let handle: number | null = null;
  const tick = () => {
    if (cancelled) return;
    const more = step();
    if (cancelled || !more) return;
    schedule();
  };
  const schedule = () => {
    if (cancelled) return;
    if (typeof window.requestIdleCallback === "function") {
      handle = window.requestIdleCallback(tick, { timeout: IDLE_TIMEOUT_MS });
    } else {
      handle = window.setTimeout(tick, 32) as unknown as number;
    }
  };
  schedule();
  return {
    cancel: () => {
      cancelled = true;
      if (handle === null) return;
      if (typeof window.cancelIdleCallback === "function") {
        window.cancelIdleCallback(handle);
      } else {
        window.clearTimeout(handle);
      }
    },
  };
}
