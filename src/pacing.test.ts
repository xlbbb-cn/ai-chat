/**
 * The pacer's contract, in the words its own header uses:
 *
 * - **never lose text** — the join of every emitted chunk equals everything
 *   pushed, in order;
 * - **a flush wins over a pending drain** — the retry path subtracts the failed
 *   attempt's tail, so a drain callback firing after a flush would settle the
 *   turn early and persist half of it;
 * - **a discard keeps nothing** — Stop persists the prefix that was on screen.
 *
 * Clock and jitter are both faked so the assertions are about the rules, not
 * about how fast this machine's event loop is.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { TokenPacer, configurePacing, isPacingEnabled } from "./pacing";

function collector() {
  const chunks: string[] = [];
  const pacer = new TokenPacer((text) => chunks.push(text));
  return { chunks, pacer, text: () => chunks.join("") };
}

describe("TokenPacer", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.spyOn(Math, "random").mockReturnValue(0.5);
  });
  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it("releases everything it was given, in order, in more than one chunk", () => {
    const t = collector();
    t.pacer.push("你好，世界。abcdefghij");
    vi.runAllTimers();

    expect(t.text()).toBe("你好，世界。abcdefghij");
    // The whole point of the layer: a 16-char burst is not one 16-char paste.
    expect(t.chunks.length).toBeGreaterThan(1);
  });

  it("emits synchronously when closed, so a late token is never swallowed", () => {
    const t = collector();
    t.pacer.push("first");
    vi.runAllTimers();
    t.pacer.discard();

    const before = t.text();
    t.pacer.push("late");
    expect(t.text()).toBe(`${before}late`);
  });

  it("flush drains the buffer immediately", () => {
    const t = collector();
    t.pacer.push("abcdefghij");
    t.pacer.flush();

    expect(t.text()).toBe("abcdefghij");
  });

  it("flush supersedes a pending drain instead of letting it fire later", () => {
    const t = collector();
    t.pacer.push("abcdefghij");

    let settled = 0;
    t.pacer.drain(() => {
      settled += 1;
    });
    t.pacer.flush();
    vi.runAllTimers();

    expect(t.text()).toBe("abcdefghij");
    expect(settled).toBe(0);
  });

  it("drain calls back exactly once, after the last character is on screen", () => {
    const t = collector();
    t.pacer.push("abcdefghij");

    let settled = 0;
    let textWhenSettled = "";
    t.pacer.drain(() => {
      settled += 1;
      textWhenSettled = t.text();
    });
    vi.runAllTimers();

    expect(settled).toBe(1);
    expect(textWhenSettled).toBe("abcdefghij");
  });

  it("drain finishes an empty buffer immediately", () => {
    const t = collector();
    let settled = 0;
    t.pacer.drain(() => {
      settled += 1;
    });
    expect(settled).toBe(1);
  });

  it("discard drops what was still buffered and never settles the turn", () => {
    const t = collector();
    t.pacer.push("abcdefghij");

    let settled = 0;
    t.pacer.drain(() => {
      settled += 1;
    });
    t.pacer.discard();
    vi.runAllTimers();

    expect(settled).toBe(0);
    // Stop persists exactly the prefix the transcript showed, so the dropped
    // tail must never appear.
    expect(t.text().length).toBeLessThan("abcdefghij".length);
  });
});

describe("pacing switch", () => {
  afterEach(() => configurePacing(false));

  it("round-trips the one flag", () => {
    configurePacing(true);
    expect(isPacingEnabled()).toBe(true);
    configurePacing(false);
    expect(isPacingEnabled()).toBe(false);
  });
});
