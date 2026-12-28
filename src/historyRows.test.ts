/**
 * `historyRows` is the only path from a persisted row back into the transcript,
 * and it runs on a webview reload as well as on the History panel. The rules
 * worth pinning are the ones that can silently invent or lose state: a reload
 * must not turn a `running` step into a success, a malformed JSON column must
 * not throw, and a half-written `usage_meta` must not render a broken card.
 */
import { describe, expect, it } from "vitest";
import type { HistoryRecord } from "./api";
import {
  historyRoleBadge,
  parseStoredAttachments,
  parseStoredContent,
  recordsToMessages,
} from "./historyRows";

function rec(patch: Partial<HistoryRecord> = {}): HistoryRecord {
  return {
    id: 7,
    session_id: "s1",
    role: "assistant",
    content: "hello",
    timestamp: "2026-01-01T00:00:00Z",
    ...patch,
  };
}

describe("parseStoredContent", () => {
  it("rebuilds the closed tool card from a page digest", () => {
    const digest = JSON.stringify([
      ["done", "tool", "run_shell", "run"],
      ["error", "tool", "file_actions", "write"],
    ]);
    const last = JSON.stringify({
      task_id: "c2",
      kind: "tool",
      tool: "file_actions",
      action: "write",
      status: "error",
      description: "write the file",
      error: "boom",
      outcome: { tool: "file_actions", exit_code: 1, duration_ms: 5 },
    });
    const [message] = recordsToMessages([
      rec({ tool_calls_digest: digest, tool_calls_last: last }),
    ]);
    // One stub per call, in call order — the counts and the kind strip need
    // every one of them.
    expect(message.tool_calls).toHaveLength(2);
    expect(message.tool_calls?.[0]).toMatchObject({
      status: "done",
      kind: "tool",
      tool: "run_shell",
      action: "run",
    });
    // …and the newest call arrives whole, because the closed card previews it
    // with its outcome.
    expect(message.tool_calls?.[1].description).toBe("write the file");
    expect(message.tool_calls?.[1].outcome?.exit_code).toBe(1);
    expect(message.tool_calls_digest).toBe(true);
  });

  it("survives a malformed digest without a tool group", () => {
    const [message] = recordsToMessages([rec({ tool_calls_digest: "{oops" })]);
    expect(message.tool_calls).toBeUndefined();
  });

  it("keeps plain text and empty rows as they are", () => {
    expect(parseStoredContent("")).toBe("");
    expect(parseStoredContent("just words")).toBe("just words");
  });

  it("restores a multimodal array", () => {
    const raw = '[{"type":"text","text":"hi"}]';
    expect(parseStoredContent(raw)).toEqual([{ type: "text", text: "hi" }]);
  });

  it("falls back to the raw string for malformed or non-array JSON", () => {
    expect(parseStoredContent("[not json")).toBe("[not json");
    expect(parseStoredContent('{"type":"text"}')).toBe('{"type":"text"}');
  });
});

describe("parseStoredAttachments", () => {
  it("returns undefined for the absent, empty and malformed cases", () => {
    expect(parseStoredAttachments(undefined)).toBeUndefined();
    expect(parseStoredAttachments("")).toBeUndefined();
    expect(parseStoredAttachments("[]")).toBeUndefined();
    expect(parseStoredAttachments("nope")).toBeUndefined();
  });

  it("returns the restored array", () => {
    expect(parseStoredAttachments('[{"name":"a.png"}]')).toEqual([{ name: "a.png" }]);
  });
});

describe("recordsToMessages", () => {
  it("never claims a step completed just because the row reloaded", () => {
    const calls = [
      { task_id: "a", agent_name: "x", description: "", status: "running" },
      { task_id: "b", agent_name: "x", description: "", status: "done" },
      { task_id: "c", agent_name: "x", description: "", status: "error" },
      { task_id: "d", agent_name: "x", description: "", status: "queued" },
    ];
    const [message] = recordsToMessages([rec({ tool_calls: JSON.stringify(calls) })]);

    expect(message.tool_calls?.map((c) => c.status)).toEqual([
      "skipped",
      "done",
      "error",
      "skipped",
    ]);
    // The live-only counter was never persisted, so it must not come back.
    expect(message.tool_calls?.[0].thinking).toBeUndefined();
  });

  it("drops the thinking counter of a persisted row", () => {
    const calls = [
      {
        task_id: "a",
        agent_name: "x",
        description: "",
        status: "done",
        thinking: { chars: 40, started_at: 1 },
      },
    ];
    const [message] = recordsToMessages([rec({ tool_calls: JSON.stringify(calls) })]);
    expect(message.tool_calls?.[0].thinking).toBeUndefined();
  });

  it("survives a malformed tool_calls column by dropping it", () => {
    const [message] = recordsToMessages([rec({ tool_calls: "{oops" })]);
    expect(message.tool_calls).toBeUndefined();
    expect(message.content).toBe("hello");
  });

  it("only restores usage_meta when the numbers a card needs are there", () => {
    const partial = recordsToMessages([
      rec({ id: 1, usage_meta: JSON.stringify({ duration_ms: 12 }) }),
    ]);
    expect(partial[0].usage_meta).toBeUndefined();

    const full = recordsToMessages([
      rec({ id: 2, usage_meta: JSON.stringify({ duration_ms: 12, total_tokens: 34 }) }),
    ]);
    expect(full[0].usage_meta).toEqual({ duration_ms: 12, total_tokens: 34 });
  });

  it("keeps the DB id so a row can be edited or re-anchored later", () => {
    const [message] = recordsToMessages([rec({ id: 42 })]);
    expect(message.dbId).toBe(42);
    expect(message.role).toBe("assistant");
    expect(typeof message.id).toBe("string");
  });

  it("carries an error row through unchanged", () => {
    const [message] = recordsToMessages([
      rec({ error: "provider 500", status: "error" }),
    ]);
    expect(message.error).toBe("provider 500");
    expect(message.status).toBe("error");
  });

  it("preserves order across a multi-row session", () => {
    const messages = recordsToMessages([
      rec({ id: 1, role: "user", content: "q" }),
      rec({ id: 2, role: "assistant", content: "a" }),
    ]);
    expect(messages.map((m) => m.content)).toEqual(["q", "a"]);
    expect(messages.map((m) => m.dbId)).toEqual([1, 2]);
  });
});

describe("historyRoleBadge", () => {
  it("names the role a conversation embedded", () => {
    expect(
      historyRoleBadge([{ id: "a", name: "代码审查员", token: "code-reviewer" }]),
    ).toEqual({ label: "代码审查员", names: ["代码审查员"] });
  });

  it("folds extra roles into +N and keeps every name for the tooltip", () => {
    const badge = historyRoleBadge([
      { id: "a", name: "A", token: "a" },
      { id: "b", name: "B", token: "b" },
      { id: "c", name: "C", token: "c" },
    ]);
    expect(badge).toEqual({ label: "A +2", names: ["A", "B", "C"] });
  });

  it("falls back to the token, then the id, for an old snapshot", () => {
    expect(historyRoleBadge([{ id: "a", name: "", token: "designer" }])?.label).toBe(
      "designer",
    );
    expect(historyRoleBadge([{ id: "a", name: " ", token: "" }])?.label).toBe("a");
  });

  it("returns null when no role is embedded", () => {
    expect(historyRoleBadge([])).toBeNull();
    expect(historyRoleBadge(undefined)).toBeNull();
  });
});
