/**
 * The pure half of `utils/replyWindow.ts`: a slot's estimated height. The DOM
 * half (the windowed write, the observer) needs a document, which the vitest
 * config deliberately does not provide — it is exercised headlessly by the
 * same render probe that checks the streamed block writer
 * (`.data/scripts/blocks-probe.ps1`).
 */
import { describe, expect, it } from "vitest";
import {
  drainWithinBudget,
  estimateBlockHeight,
  hasPendingWindowHydration,
  WINDOW_HEAD_START,
  WINDOW_MIN_BLOCKS,
} from "./replyWindow";

describe("estimateBlockHeight", () => {
  it("is positive for any block, so a slot never collapses", () => {
    expect(estimateBlockHeight("<p>x</p>")).toBeGreaterThan(0);
    expect(estimateBlockHeight("")).toBeGreaterThan(0);
  });

  it("grows with the line count", () => {
    const one = estimateBlockHeight("<p>a</p>");
    const three = estimateBlockHeight("<p>a</p><p>b</p><p>c</p>");
    expect(three).toBeGreaterThan(one);
  });

  it("prices a fenced block taller than prose of the same line count", () => {
    const prose = estimateBlockHeight("<p>a<br>b</p>");
    const code = estimateBlockHeight('<div class="code-block-wrapper"><pre class="hljs"><code>a\nb</code></pre></div>');
    expect(code).toBeGreaterThan(prose);
  });

  it("counts <li> and table rows as lines", () => {
    const list = estimateBlockHeight("<ul><li>a</li><li>b</li><li>c</li></ul>");
    const single = estimateBlockHeight("<ul><li>a</li></ul>");
    expect(list).toBeGreaterThan(single);
    const rows = estimateBlockHeight("<table><tbody><tr><td>1</td></tr><tr><td>2</td></tr></tbody></table>");
    expect(rows).toBeGreaterThan(single);
  });
});

describe("window thresholds", () => {
  it("only windows a bubble long enough to be worth the bookkeeping", () => {
    expect(WINDOW_MIN_BLOCKS).toBeGreaterThanOrEqual(6);
  });

  it("hydrates a tail head start, never more than the minimum", () => {
    // A loaded transcript is pinned to its newest turn: the tail is what the
    // user sees first, so the head start must come from the end.
    expect(WINDOW_HEAD_START).toBeGreaterThan(0);
    expect(WINDOW_HEAD_START).toBeLessThan(WINDOW_MIN_BLOCKS);
  });
});

describe("drainWithinBudget", () => {
  it("stops once the frame budget is spent and leaves the rest queued", () => {
    const queue = [1, 2, 3, 4, 5];
    let clock = 0;
    const ran: number[] = [];
    const count = drainWithinBudget(
      queue,
      (job) => {
        ran.push(job);
        clock += 1.5;
      },
      () => clock,
      4,
    );
    // 1.5 → 3 → 4.5 ≥ 4: the third job ends the frame, the last two wait.
    expect(ran).toEqual([1, 2, 3]);
    expect(count).toBe(3);
    expect(queue).toEqual([4, 5]);
  });

  it("runs the whole queue when it fits the budget", () => {
    const queue = [1, 2];
    expect(drainWithinBudget(queue, () => {}, () => 0, 4)).toBe(2);
    expect(queue).toEqual([]);
  });

  it("reports no pending hydration when no body is windowed", () => {
    expect(hasPendingWindowHydration()).toBe(false);
  });
});
