/**
 * `toolKinds` is the one place the transcript row's vocabulary is decided, and
 * both the foreground and the background driver read it. These tests pin the
 * rules the file's own comments state: an agent row stays an agent row, a
 * `file_actions` row splits on its action, an MCP name is recognised by its
 * hash segment (not a bare `f_`), and a settled row is not settled twice.
 */
import { describe, expect, it } from "vitest";
import type { ToolCallEntry, ToolCallStatus } from "./types";
import {
  isActiveStatus,
  settleInFlight,
  toolKind,
  toolKindLabelKey,
} from "./toolKinds";

function row(status: ToolCallStatus, kind?: ToolCallEntry["kind"]): ToolCallEntry {
  return { task_id: "t1", agent_name: "helper", description: "", status, kind };
}

describe("toolKind", () => {
  it("draws a sub-agent or planner row as agent, whatever tool it names", () => {
    expect(toolKind("run_shell", undefined, "agent").kind).toBe("agent");
    expect(toolKind("run_shell", undefined, "planner").kind).toBe("agent");
  });

  it("splits file_actions on its action, defaulting to read", () => {
    expect(toolKind("file_actions", "read").kind).toBe("read");
    expect(toolKind("file_actions", "list").kind).toBe("read");
    expect(toolKind("file_actions", "patch").kind).toBe("write");
    expect(toolKind("file_actions", "delete").kind).toBe("write");
    // A missing or unknown action claims no mutation that did not happen.
    expect(toolKind("file_actions", undefined).kind).toBe("read");
    expect(toolKind("file_actions", "something-new").kind).toBe("read");
    expect(toolKind("file_actions", "  patch  ").kind).toBe("write");
  });

  it("keeps session_activity read except its send action", () => {
    expect(toolKind("session_activity", "list").kind).toBe("read");
    expect(toolKind("session_activity", undefined).kind).toBe("read");
    expect(toolKind("session_activity", "send").kind).toBe("agent");
    expect(toolKind("session_activity", "  send  ").kind).toBe("agent");
  });

  it("draws plan mode's plan file as a plan row", () => {
    expect(toolKind("plan").kind).toBe("plan");
    expect(toolKind("plan", undefined).kind).toBe("plan");
  });

  it("recognises an MCP tool by its hash segment", () => {
    expect(toolKind("f_1a2b3c4d_read_file").kind).toBe("external");
    expect(toolKind("mcp_1a2b_read_file").kind).toBe("external");
    // A short/wrong hash segment is not the MCP family (mcp.rs always writes 8
    // hex chars for the `f_` form).
    expect(toolKind("f_1a2b_read_file").kind).toBe("other");
    expect(toolKind("f_notahash_x").kind).toBe("other");
  });

  it("falls back through prefix families to other, never blank", () => {
    expect(toolKind("plugin_notion_page").kind).toBe("external");
    expect(toolKind("todo_list").kind).toBe("plan");
    expect(toolKind("memory_search").kind).toBe("knowledge");
    expect(toolKind("a-tool-from-the-future").kind).toBe("other");
  });

  it("trims and treats an empty name as other", () => {
    expect(toolKind("  run_shell  ").kind).toBe("exec");
    expect(toolKind(undefined).kind).toBe("other");
    expect(toolKind("   ").kind).toBe("other");
  });
});

describe("toolKindLabelKey", () => {
  it("names every kind and keeps other as the fallback", () => {
    expect(toolKindLabelKey("read")).toBe("toolGroup.kind.read");
    expect(toolKindLabelKey("external")).toBe("toolGroup.kind.external");
    expect(toolKindLabelKey("other")).toBe("toolGroup.kind.other");
  });
});

describe("isActiveStatus", () => {
  it("counts the three in-flight states and nothing else", () => {
    expect(isActiveStatus("queued")).toBe(true);
    expect(isActiveStatus("waiting")).toBe(true);
    expect(isActiveStatus("running")).toBe(true);
    expect(isActiveStatus("done")).toBe(false);
    expect(isActiveStatus("error")).toBe(false);
    expect(isActiveStatus("blocked")).toBe(false);
    expect(isActiveStatus("cancelled")).toBe(false);
    expect(isActiveStatus("skipped")).toBe(false);
  });
});

describe("settleInFlight", () => {
  it("turns a queued call into skipped: it never started", () => {
    expect(settleInFlight(row("queued"), "done").status).toBe("skipped");
  });

  it("follows the turn for a running or waiting call", () => {
    expect(settleInFlight(row("running"), "done").status).toBe("done");
    expect(settleInFlight(row("waiting"), "cancelled").status).toBe("cancelled");
    expect(settleInFlight(row("running"), "error").status).toBe("error");
  });

  it("always skips an agent row: Stop tore its task down", () => {
    const settled = settleInFlight(
      { ...row("running", "agent"), thinking: { chars: 3, started_at: 1 } },
      "done",
    );
    expect(settled.kind).toBe("agent");
    expect(settled.status).toBe("skipped");
    expect(settled.thinking).toBeUndefined();
  });

  it("leaves an already settled row untouched", () => {
    const done = row("done");
    expect(settleInFlight(done, "error")).toBe(done);
    const blocked = row("blocked");
    expect(settleInFlight(blocked, "done")).toBe(blocked);
  });
});
