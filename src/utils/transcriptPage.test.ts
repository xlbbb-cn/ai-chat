import { describe, expect, it } from "vitest";

import type { Message } from "../types";
import { mergeTranscriptTail } from "./transcriptPage";

/** A stored row (it carries the id the database gave it). */
function stored(dbId: number): Message {
  return { id: `m${dbId}`, dbId, role: dbId % 2 === 1 ? "user" : "assistant", content: `r${dbId}` };
}

/** A row that is not in the database yet: the user message of a live turn. */
function live(id: string): Message {
  return { id, role: "user", content: "typing" };
}

describe("mergeTranscriptTail", () => {
  it("appends a page that is entirely new", () => {
    const merged = mergeTranscriptTail([stored(1), stored(2)], [stored(3), stored(4)]);
    expect(merged.map((m) => m.dbId)).toEqual([1, 2, 3, 4]);
  });

  it("replaces rows the page carries again instead of duplicating them", () => {
    // The common case: the turn's own save rewrites its provisional row, so the
    // re-read page overlaps the window.
    const before = stored(2);
    const after: Message = { ...stored(2), content: "regenerated" };
    const merged = mergeTranscriptTail([stored(1), before, stored(3)], [after]);
    expect(merged).toHaveLength(3);
    expect(merged[1].content).toBe("regenerated");
    expect(merged.map((m) => m.dbId)).toEqual([1, 2, 3]);
  });

  it("keeps the identity of a row the window already shows", () => {
    // `recordsToMessages` mints a fresh uuid per read; the key, the reply window
    // state and `pendingRetryMessageId` all hang off it.
    const shown = stored(2);
    // A re-read mints its own id for the same row — that is the point.
    const reread: Message = { ...stored(2), id: "freshly-minted", content: "regenerated" };
    expect(reread.id).not.toBe(shown.id);
    const merged = mergeTranscriptTail([stored(1), shown], [reread]);
    expect(merged[1].id).toBe(shown.id);
    expect(merged[1].content).toBe("regenerated");
  });

  it("keeps the live rows of a running turn at the end", () => {
    const typing = live("u-live");
    const answer = live("a-live");
    const merged = mergeTranscriptTail([stored(1), typing, answer], [stored(1)]);
    expect(merged.map((m) => m.id)).toEqual(["m1", "u-live", "a-live"]);
  });

  it("restores the stored order when a row landed after the page was read", () => {
    const merged = mergeTranscriptTail([stored(1), stored(5)], [stored(3), stored(4)]);
    expect(merged.map((m) => m.dbId)).toEqual([1, 3, 4, 5]);
  });

  it("leaves the window alone when the page is empty", () => {
    const window = [stored(1)];
    expect(mergeTranscriptTail(window, [])).toBe(window);
  });

  it("fills an empty window with the page", () => {
    const merged = mergeTranscriptTail([], [stored(1), stored(2)]);
    expect(merged.map((m) => m.dbId)).toEqual([1, 2]);
  });
});
