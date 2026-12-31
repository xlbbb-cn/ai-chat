/**
 * Coalesce a live turn's streamed tokens into one React commit per frame.
 *
 * A provider streams tokens at its own pace — tens per second on a fast
 * connection. Every token used to call `setMessages` with a fresh copy of the
 * assistant row, so the whole transcript re-rendered once per token (plus the
 * per-token `scrollHeight` read the follow-tail effect does). The accumulators
 * stay synchronous: `streamAnchorRef` is still updated in the token callback
 * itself, because tool rows are stamped from it. Only the state commit is
 * deferred to the next animation frame.
 *
 * One-off transitions (the answer's first token settling the main agent's
 * running step) deliberately stay synchronous — a tool row announced before
 * the frame must not be caught by a deferred settle.
 *
 * A frame that outlives its turn (Stop, handoff to a background driver, a
 * terminal event that already wrote the row) is dropped by the caller's own
 * check — see the `currentAssistantMessageIdRef` guard in `App.tsx`.
 */
export interface TurnStreamCoalescer {
  /** Request a commit of the latest token state at the next frame. */
  touch(): void;
  /** Apply a pending commit right now and clear the frame. */
  flush(): void;
  /** Drop a pending commit without applying it. */
  cancel(): void;
}

function requestFrame(callback: () => void): number {
  if (typeof requestAnimationFrame === "function") {
    return requestAnimationFrame(() => callback());
  }
  // Node (unit tests) has no frame loop: a plain timeout keeps the same
  // coalescing behaviour.
  return setTimeout(callback, 16) as unknown as number;
}

function cancelFrame(handle: number): void {
  if (typeof cancelAnimationFrame === "function") cancelAnimationFrame(handle);
  else clearTimeout(handle as unknown as ReturnType<typeof setTimeout>);
}

export function createTurnStreamCoalescer(commit: () => void): TurnStreamCoalescer {
  let frame = 0;

  return {
    touch() {
      if (frame) return;
      frame = requestFrame(() => {
        frame = 0;
        commit();
      });
    },
    flush() {
      if (!frame) return;
      cancelFrame(frame);
      frame = 0;
      commit();
    },
    cancel() {
      if (frame) cancelFrame(frame);
      frame = 0;
    },
  };
}
