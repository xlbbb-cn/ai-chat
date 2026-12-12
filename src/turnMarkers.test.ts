/**
 * The two marker strippers are the only thing standing between a backend
 * control signal and the transcript bubble, so the cases that matter are the
 * ones where they must *not* touch the text: a marker that is not the last
 * thing in the answer (quoted, in a code block), and an unterminated
 * `[WAIT_EVT:` still arriving token by token.
 *
 * Keep in step with `src-tauri/src/llm_complete/tests.rs`
 * (`mid_text_markers_are_not_control`): the backend decides whether a turn
 * ends on the same rule this file checks for the bubble.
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
    expect(stripControlMarkers(`done\n\n${GOAL_DONE_MARKER} \n`)).toBe("done");
  });

  it("keeps a marker that is not the last thing in the answer", () => {
    // A model that echoes the marker while explaining it is writing text.
    const quoted = `a${GOAL_DONE_MARKER}b`;
    expect(stripControlMarkers(quoted)).toBe(quoted);
    const code = `Run this:\n\`\`\`\necho '${GOAL_DONE_MARKER}'\n\`\`\``;
    expect(stripControlMarkers(code)).toBe(code);
  });

  it("cuts a WAIT_EVT block that closes the answer", () => {
    // Variable length: the cut follows the last bracket, so the reason itself
    // may contain one.
    expect(stripControlMarkers(`waiting ${WAIT_EVT_MARKER}the [CI] run]`)).toBe("waiting");
  });

  it("keeps a WAIT_EVT block that more text follows", () => {
    const mid = `I set a ${WAIT_EVT_MARKER}build] wait, then continued.`;
    expect(stripControlMarkers(mid)).toBe(mid);
    // Two complete markers at the tail: the answer is about markers, and
    // neither the outer nor the inner one is read as a signal.
    const twice = `${WAIT_EVT_MARKER}a] ${WAIT_EVT_MARKER}b]`;
    expect(stripControlMarkers(twice)).toBe(twice);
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
    expect(stripTrailingControlMarkers(`answer ${WAIT_EVT_MARKER}the [CI] run]`)).toBe("answer");
  });

  it("does not touch a marker anywhere but the tail", () => {
    expect(stripTrailingControlMarkers(`${GOAL_DONE_MARKER} answer`)).toBe(
      `${GOAL_DONE_MARKER} answer`,
    );
    // `[WAIT_EVT: x]` followed by more text is content, not a signal.
    expect(stripTrailingControlMarkers(`a ${WAIT_EVT_MARKER}x] b`)).toBe(
      `a ${WAIT_EVT_MARKER}x] b`,
    );
    // Two markers at the tail close nothing (same rule as the full stripper).
    const twice = `${WAIT_EVT_MARKER}a] ${WAIT_EVT_MARKER}b]`;
    expect(stripTrailingControlMarkers(twice)).toBe(twice);
  });

  it("leaves an unterminated WAIT_EVT at the tail", () => {
    const partial = `answer ${WAIT_EVT_MARKER}still-typ`;
    expect(stripTrailingControlMarkers(partial)).toBe(partial);
  });

  it("agrees with the full stripper on a settled answer", () => {
    const answer = `the file is here\n${WAIT_EVT_MARKER}file /tmp/a.json]`;
    expect(stripTrailingControlMarkers(answer).trimEnd()).toBe(
      stripControlMarkers(answer),
    );
  });
});
