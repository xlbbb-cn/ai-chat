/**
 * Coalesce a live turn's streamed tokens into one React commit per commit
 * window (~55 ms), not per animation frame.
 *
 * A provider streams tokens at its own pace — tens per second on a fast
 * connection. Every token used to call `setMessages` with a fresh copy of the
 * assistant row, so the whole transcript re-rendered once per token (plus the
 * per-token `scrollHeight` read the follow-tail effect does). The accumulators
 * stay synchronous: `streamAnchorRef` is still updated in the token callback
 * itself, because tool rows are stamped from it. Only the state commit is
 * deferred.
 *
 * Why not one commit per frame: the visible reply only changes on the 110 ms
 * markdown flush (`useStreamedText` / `STREAM_FLUSH_MS`), so a 60 Hz commit
 * was ~6× the React renders for no visible change. Half a flush (55 ms) keeps
 * every flush tick reading text that is at most half a flush old, so the two
 * independent timers cannot drift into a skipped tick. A timer instead of
 * `requestAnimationFrame` also keeps the commit off the rendering steps of
 * the frame it lands in.
 *
 * One-off transitions (the answer's first token settling the main agent's
 * running step) deliberately stay synchronous — a tool row announced before
 * the next commit must not be caught by a deferred settle.
 *
 * A commit that outlives its turn (Stop, handoff to a background driver, a
 * terminal event that already wrote the row) is dropped by the caller's own
 * check — see the `currentAssistantMessageIdRef` guard in `App.tsx`.
 */
export interface TurnStreamCoalescer {
  /** Request a commit of the latest token state within the commit window. */
  touch(): void;
  /** Apply a pending commit right now and clear the timer. */
  flush(): void;
  /** Drop a pending commit without applying it. */
  cancel(): void;
}

/**
 * Commit cadence while a turn streams, in milliseconds. Half of
 * `STREAM_FLUSH_MS` (110, `messageStream.ts`) — see the header comment.
 */
const COMMIT_INTERVAL_MS = 55;

export function createTurnStreamCoalescer(commit: () => void): TurnStreamCoalescer {
  let timer = 0;

  return {
    touch() {
      if (timer) return;
      timer = setTimeout(() => {
        timer = 0;
        commit();
      }, COMMIT_INTERVAL_MS);
    },
    flush() {
      if (!timer) return;
      clearTimeout(timer);
      timer = 0;
      commit();
    },
    cancel() {
      if (timer) clearTimeout(timer);
      timer = 0;
    },
  };
}
