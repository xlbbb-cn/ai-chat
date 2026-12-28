/**
 * The transcript's flow ordering: tool rounds and reply prose interleaved by
 * the anchor each call carries (`ToolCallEntry.text_at`). These tests pin the
 * three cases the view depends on: a multi-round turn reads round by round,
 * a parallel round is one segment, and a row without anchors keeps the legacy
 * "calls first, then the whole body" layout.
 */
import { describe, expect, it } from "vitest";
import type { ToolCallEntry } from "../types";
import { buildTurnFlow, groupToolRounds } from "./turnFlow";

function call(id: string, textAt?: number): ToolCallEntry {
  return {
    task_id: id,
    agent_name: "tool",
    description: id,
    status: "done",
    ...(textAt === undefined ? {} : { text_at: textAt }),
  };
}

function shape(items: ReturnType<typeof buildTurnFlow>): string[] {
  return items.map((item) =>
    item.kind === "tools"
      ? `tools:${item.round.entries.map((entry) => entry.task_id).join(",")}`
      : `text:${JSON.stringify(item.text)}`,
  );
}

describe("groupToolRounds", () => {
  it("groups consecutive calls that share an anchor into one round", () => {
    const rounds = groupToolRounds([call("a", 5), call("b", 5), call("c", 12)]);
    expect(rounds.map((round) => round.textAt)).toEqual([5, 12]);
    expect(rounds[0].entries.map((entry) => entry.task_id)).toEqual(["a", "b"]);
    expect(rounds[1].entries.map((entry) => entry.task_id)).toEqual(["c"]);
  });

  it("keeps an unanchored call in one leading legacy round", () => {
    const rounds = groupToolRounds([call("old"), call("new", 4)]);
    expect(rounds.map((round) => round.textAt)).toEqual([0, 4]);
    expect(rounds[0].entries.map((entry) => entry.task_id)).toEqual(["old"]);
  });

  it("returns nothing for a turn without calls", () => {
    expect(groupToolRounds(undefined)).toEqual([]);
    expect(groupToolRounds([])).toEqual([]);
  });
});

describe("buildTurnFlow", () => {
  it("interleaves each round's prose with its calls", () => {
    // Round 1 said 6 chars, then called a; round 2 said 5 more, then called b;
    // the answer is the rest.
    const content = "first!second, answer";
    const items = buildTurnFlow(content, [
      { key: "a", textAt: 6, entries: [call("a", 6)] },
      { key: "b", textAt: 13, entries: [call("b", 13)] },
    ]);
    expect(shape(items)).toEqual([
      'text:"first!"',
      "tools:a",
      'text:"second,"',
      "tools:b",
      'text:" answer"',
    ]);
  });

  it("puts a round with no prose before its body — the common shape", () => {
    const items = buildTurnFlow("final answer", [
      { key: "a", textAt: 0, entries: [call("a", 0)] },
    ]);
    expect(shape(items)).toEqual(["tools:a", 'text:"final answer"']);
  });

  it("clamps an out-of-order or over-long anchor instead of losing text", () => {
    const items = buildTurnFlow("abcdef", [
      { key: "a", textAt: 4, entries: [call("a", 4)] },
      { key: "b", textAt: 2, entries: [call("b", 2)] },
      { key: "c", textAt: 99, entries: [call("c", 99)] },
    ]);
    expect(shape(items)).toEqual([
      'text:"abcd"',
      "tools:a",
      "tools:b",
      'text:"ef"',
      "tools:c",
    ]);
  });

  it("keeps one text slot's key stable when a later round splits the tail", () => {
    const first = buildTurnFlow("abcdef", [
      { key: "a", textAt: 2, entries: [call("a", 2)] },
    ]);
    const next = buildTurnFlow("abcdef", [
      { key: "a", textAt: 2, entries: [call("a", 2)] },
      { key: "b", textAt: 4, entries: [call("b", 4)] },
    ]);
    expect(first.filter((item) => item.kind === "text").map((item) => item.key)).toEqual([
      "text-0",
      "text-1",
    ]);
    expect(next.filter((item) => item.kind === "text").map((item) => item.key)).toEqual([
      "text-0",
      "text-1",
      "text-2",
    ]);
  });

  it("returns the body alone when the turn has no calls", () => {
    expect(shape(buildTurnFlow("hello", []))).toEqual(['text:"hello"']);
    expect(buildTurnFlow("", [])).toEqual([]);
  });
});
