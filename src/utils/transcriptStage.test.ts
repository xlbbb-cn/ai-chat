/**
 * `utils/transcriptStage.ts`, the pure half: how a loaded transcript is split
 * into the synchronous tail and the idle batches. `runIdleBatches` needs a
 * window (`requestIdleCallback` / `setTimeout`) and is covered by the
 * headless render probe, not here.
 */
import { describe, expect, it } from "vitest";
import {
  prependBatch,
  stageTranscript,
  TRANSCRIPT_BATCH_ROWS,
  TRANSCRIPT_TAIL_ROWS,
} from "./transcriptStage";
import type { Message } from "../types";

function rows(count: number): Message[] {
  return Array.from({ length: count }, (_, index) => ({
    id: `m${index}`,
    role: "user",
    content: `row ${index}`,
  }));
}

describe("stageTranscript", () => {
  it("mounts a short conversation whole, with no batches", () => {
    const messages = rows(TRANSCRIPT_TAIL_ROWS);
    const stage = stageTranscript(messages);
    expect(stage.tail).toBe(messages);
    expect(stage.batches).toEqual([]);
  });

  it("mounts exactly the tail synchronously", () => {
    const stage = stageTranscript(rows(25));
    expect(stage.tail).toHaveLength(TRANSCRIPT_TAIL_ROWS);
    // The tail is the *newest* rows: a loaded transcript is pinned to its end.
    expect(stage.tail[stage.tail.length - 1].id).toBe("m24");
  });

  it("batches the head oldest first, never more than the batch size each", () => {
    const stage = stageTranscript(rows(45));
    const head = stage.batches.flat();
    expect(head).toHaveLength(45 - TRANSCRIPT_TAIL_ROWS);
    expect(head[0].id).toBe("m0");
    expect(head[head.length - 1].id).toBe(`m${44 - TRANSCRIPT_TAIL_ROWS}`);
    for (const batch of stage.batches) {
      expect(batch.length).toBeLessThanOrEqual(TRANSCRIPT_BATCH_ROWS);
      expect(batch.length).toBeGreaterThan(0);
    }
  });

  it("covers every row exactly once across tail and batches", () => {
    const messages = rows(37);
    const stage = stageTranscript(messages);
    const ids = new Set([
      ...stage.batches.flat().map((m) => m.id),
      ...stage.tail.map((m) => m.id),
    ]);
    expect(ids.size).toBe(37);
  });
});

describe("takeBatch", () => {
  it("hands out every batch once, oldest first, then null", () => {
    const stage = stageTranscript(rows(45));
    const taken: Message[][] = [];
    for (let batch = stage.takeBatch(); batch !== null; batch = stage.takeBatch()) {
      taken.push(batch);
    }
    expect(taken).toEqual(stage.batches);
    expect(taken.flat()[0].id).toBe("m0");
  });

  it("counts down to zero and keeps returning null past the end", () => {
    const stage = stageTranscript(rows(45));
    const batches = stage.batches.length;
    expect(stage.remaining).toBe(batches);
    for (let index = 0; index < batches; index += 1) {
      expect(stage.takeBatch()).not.toBeNull();
      expect(stage.remaining).toBe(batches - index - 1);
    }
    // The regression this API exists for: reading a batch after the cursor ran
    // out must be a `null`, never `undefined` handed to `prependBatch`.
    expect(stage.takeBatch()).toBeNull();
    expect(stage.remaining).toBe(0);
  });

  it("has nothing to hand out for a short conversation", () => {
    const stage = stageTranscript(rows(TRANSCRIPT_TAIL_ROWS));
    expect(stage.remaining).toBe(0);
    expect(stage.takeBatch()).toBeNull();
  });

  it("leaves the tail and the batch list untouched", () => {
    const stage = stageTranscript(rows(25));
    const tail = [...stage.tail];
    stage.takeBatch();
    // The tail is handed to React as-is; the cursor only moves a private index.
    expect(stage.tail).toEqual(tail);
    expect(stage.batches).toHaveLength(2);
  });
});

describe("prependBatch", () => {
  it("returns a new array whose tail entries are the same objects", () => {
    const tail = rows(3);
    const next = prependBatch(tail, rows(2));
    expect(next).not.toBe(tail);
    expect(next).toHaveLength(5);
    expect(next[2]).toBe(tail[0]);
    expect(next[4]).toBe(tail[2]);
  });

  it("is a no-op for an empty batch", () => {
    const tail = rows(2);
    expect(prependBatch(tail, [])).toBe(tail);
  });
});
