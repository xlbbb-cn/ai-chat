import { describe, expect, it } from "vitest";
import { notifyTitle, settleToolCalls, shouldPersistPartial } from "./turnSettle";
import type { ToolCallEntry } from "./types";

function entry(overrides: Partial<ToolCallEntry> = {}): ToolCallEntry {
  return {
    task_id: "t1",
    agent_name: "run_shell",
    description: "",
    status: "running",
    ...overrides,
  };
}

describe("notifyTitle", () => {
  it("uses the first line of prose", () => {
    expect(notifyTitle("Fixed the parser.\n\nDetails below.")).toBe("Fixed the parser.");
  });

  it("skips a bypass-mode status line, which is not the answer", () => {
    expect(notifyTitle("[System] Running in bypass mode\n\nFixed it.")).toBe("Fixed it.");
  });

  it("skips blank lines above the answer", () => {
    expect(notifyTitle("\n  \n  the answer")).toBe("  the answer");
  });

  it("returns an empty string when the turn produced no prose", () => {
    // A tool-only turn: the card still shows, with no invented title.
    expect(notifyTitle("")).toBe("");
    expect(notifyTitle("[System] only a marker")).toBe("");
  });
});

describe("settleToolCalls", () => {
  it("settles every live step when the turn is done", () => {
    const settled = settleToolCalls(
      [entry({ status: "running" }), entry({ status: "queued" }), entry({ status: "done" })],
      "done",
    );
    expect(settled.map((e) => e.status)).toEqual(["done", "skipped", "done"]);
  });

  it("marks the interrupted step as an error, never as a success", () => {
    const settled = settleToolCalls([entry({ status: "running" })], "error");
    expect(settled[0].status).toBe("error");
  });

  it("does not invent work for a step that never started", () => {
    // `queued` did not run: on any ending it becomes skipped, not done/error.
    expect(settleToolCalls([entry({ status: "queued" })], "error")[0].status).toBe("skipped");
  });
});

describe("shouldPersistPartial", () => {
  it("persists a turn that wrote prose", () => {
    expect(shouldPersistPartial("half an answer", "", [])).toBe(true);
  });

  it("persists a turn that only produced reasoning", () => {
    expect(shouldPersistPartial("", "thinking", [])).toBe(true);
  });

  it("persists a turn that only ran tools", () => {
    expect(shouldPersistPartial("", "", [entry()])).toBe(true);
  });

  it("writes no row for a turn that failed before doing anything", () => {
    expect(shouldPersistPartial("   \n", "", [])).toBe(false);
  });
});
