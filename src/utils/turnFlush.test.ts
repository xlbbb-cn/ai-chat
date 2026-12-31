/**
 * `turnFlush` coalesces the live turn's token commits to one per frame.
 *
 * - several `touch()` calls inside one frame = one commit;
 * - `cancel()` drops a pending commit without calling it (terminal write owns the row);
 * - `flush()` applies the pending commit synchronously and clears the frame.
 *
 * Node has no frame loop, so the coalescer falls back to a 16 ms timeout — fake
 * timers drive it deterministically.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createTurnStreamCoalescer } from "./turnFlush";

describe("createTurnStreamCoalescer", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it("commits once per frame no matter how many tokens touched it", () => {
    const commit = vi.fn();
    const turn = createTurnStreamCoalescer(commit);

    turn.touch();
    turn.touch();
    turn.touch();
    expect(commit).not.toHaveBeenCalled();

    vi.advanceTimersByTime(16);
    expect(commit).toHaveBeenCalledTimes(1);

    // The frame is cleared: a later token schedules a fresh commit.
    turn.touch();
    vi.advanceTimersByTime(16);
    expect(commit).toHaveBeenCalledTimes(2);
  });

  it("cancel drops the pending commit without running it", () => {
    const commit = vi.fn();
    const turn = createTurnStreamCoalescer(commit);
    turn.touch();
    turn.cancel();
    vi.advanceTimersByTime(64);
    expect(commit).not.toHaveBeenCalled();

    // Still usable afterwards: a fresh touch schedules a fresh commit.
    turn.touch();
    vi.advanceTimersByTime(16);
    expect(commit).toHaveBeenCalledTimes(1);
  });

  it("flush applies the pending commit synchronously and leaves no frame behind", () => {
    const commit = vi.fn();
    const turn = createTurnStreamCoalescer(commit);
    turn.touch();
    turn.flush();
    expect(commit).toHaveBeenCalledTimes(1);

    vi.advanceTimersByTime(64);
    expect(commit).toHaveBeenCalledTimes(1);

    // Nothing pending: a second flush is a no-op.
    turn.flush();
    expect(commit).toHaveBeenCalledTimes(1);
  });
});
