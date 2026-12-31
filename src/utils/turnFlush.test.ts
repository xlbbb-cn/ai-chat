/**
 * `turnFlush` coalesces the live turn's token commits to one per commit window
 * (55 ms — half the 110 ms markdown flush, see `turnFlush.ts`).
 *
 * - several `touch()` calls inside one window = one commit;
 * - `cancel()` drops a pending commit without calling it (terminal write owns the row);
 * - `flush()` applies the pending commit synchronously and clears the timer.
 *
 * Fake timers drive it deterministically.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createTurnStreamCoalescer } from "./turnFlush";

const COMMIT_MS = 55;

describe("createTurnStreamCoalescer", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it("commits once per window no matter how many tokens touched it", () => {
    const commit = vi.fn();
    const turn = createTurnStreamCoalescer(commit);

    turn.touch();
    turn.touch();
    turn.touch();
    expect(commit).not.toHaveBeenCalled();

    vi.advanceTimersByTime(COMMIT_MS - 1);
    expect(commit).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    expect(commit).toHaveBeenCalledTimes(1);

    // The timer is cleared: a later token schedules a fresh commit.
    turn.touch();
    vi.advanceTimersByTime(COMMIT_MS);
    expect(commit).toHaveBeenCalledTimes(2);
  });

  it("cancel drops the pending commit without running it", () => {
    const commit = vi.fn();
    const turn = createTurnStreamCoalescer(commit);
    turn.touch();
    turn.cancel();
    vi.advanceTimersByTime(COMMIT_MS * 4);
    expect(commit).not.toHaveBeenCalled();

    // Still usable afterwards: a fresh touch schedules a fresh commit.
    turn.touch();
    vi.advanceTimersByTime(COMMIT_MS);
    expect(commit).toHaveBeenCalledTimes(1);
  });

  it("flush applies the pending commit synchronously and leaves no timer behind", () => {
    const commit = vi.fn();
    const turn = createTurnStreamCoalescer(commit);
    turn.touch();
    turn.flush();
    expect(commit).toHaveBeenCalledTimes(1);

    vi.advanceTimersByTime(COMMIT_MS * 4);
    expect(commit).toHaveBeenCalledTimes(1);

    // Nothing pending: a second flush is a no-op.
    turn.flush();
    expect(commit).toHaveBeenCalledTimes(1);
  });
});
