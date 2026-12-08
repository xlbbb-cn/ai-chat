/**
 * The two marker strippers are the only thing standing between a backend
 * control signal and the transcript bubble, so the cases that matter are the
 * ones where they must *not* touch the text: a marker mid-answer, and an
 * unterminated `[WAIT_EVT:` still arriving token by token.
 */
import { describe, expect, it } from "vitest";
import {
  GOAL_DONE_MARKER,
  WAIT_EVT_MARKER,
  stripControlMarkers,
  stripTrailingControlMarkers,
} from "./turnMarkers";

describe("stripControlMarkers", () => {
  it("removes the goal marker and the blank tail it leaves", () => {
    expect(stripControlMarkers(`done${GOAL_DONE_MARKER}`)).toBe("done");
    expect(stripControlMarkers(`${GOAL_DONE_MARKER}`)).toBe("");
  });

  it("removes every occurrence, not just the tail one", () => {
    // A model can echo the marker while explaining it; the persisted row must
    // still not carry it.
    expect(stripControlMarkers(`a${GOAL_DONE_MARKER}b`)).toBe("ab");
  });

  it("cuts a WAIT_EVT block up to its closing bracket", () => {
    // Variable length: the cut has to follow the bracket, not a fixed width.
    expect(stripControlMarkers(`waiting ${WAIT_EVT_MARKER}file /tmp/x.json] ok`)).toBe(
      "waiting  ok",
    );
  });

  it("leaves an unterminated WAIT_EVT in place while it streams", () => {
    const partial = `waiting ${WAIT_EVT_MARKER}file /tmp/x`;
    expect(stripControlMarkers(partial)).toBe(partial);
  });

  it("trims only trailing whitespace", () => {
    expect(stripControlMarkers("  lead kept   ")).toBe("  lead kept");
  });
});

describe("stripTrailingControlMarkers", () => {
  it("drops the goal marker at the tail", () => {
    // Note: the slice leaves the space that separated it — the caller trims at
    // persist time, and staying allocation-free here is what keeps the
    // per-token cost flat.
    expect(stripTrailingControlMarkers(`answer ${GOAL_DONE_MARKER}`)).toBe("answer ");
  });

  it("drops a completed WAIT_EVT block at the tail", () => {
    expect(stripTrailingControlMarkers(`answer ${WAIT_EVT_MARKER}reason]`)).toBe("answer");
  });

  it("does not touch a marker anywhere but the tail", () => {
    expect(stripTrailingControlMarkers(`${GOAL_DONE_MARKER} answer`)).toBe(
      `${GOAL_DONE_MARKER} answer`,
    );
    // `[WAIT_EVT: x]` followed by more text is content, not a signal.
    expect(stripTrailingControlMarkers(`a ${WAIT_EVT_MARKER}x] b`)).toBe(
      `a ${WAIT_EVT_MARKER}x] b`,
    );
  });

  it("leaves an unterminated WAIT_EVT at the tail", () => {
    const partial = `answer ${WAIT_EVT_MARKER}still-typ`;
    expect(stripTrailingControlMarkers(partial)).toBe(partial);
  });

  it("agrees with the full stripper on a settled answer", () => {
    const answer = `the file is here\n${WAIT_EVT_MARKER}file /tmp/a.json]`;
    expect(stripTrailingControlMarkers(answer)).toBe(stripControlMarkers(answer));
  });
});
