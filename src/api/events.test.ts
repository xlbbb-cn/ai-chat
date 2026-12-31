import { beforeEach, describe, expect, it, vi } from "vitest";
import type { BatchItem } from "./events";

const tauriMock = vi.hoisted(() => {
  const handlers = new Map<string, (e: { payload: unknown }) => void>();
  const listen = vi.fn((name: string, cb: (e: { payload: unknown }) => void) => {
    handlers.set(name, cb);
    return Promise.resolve(() => {
      handlers.delete(name);
    });
  });
  return { listen, handlers };
});

vi.mock("@tauri-apps/api/event", () => ({
  listen: tauriMock.listen,
}));

function emitEnvelope(items: BatchItem[]): void {
  const raw = tauriMock.handlers.get("app-event-batch");
  if (!raw) throw new Error("dispatcher is not subscribed to app-event-batch");
  raw({ payload: items });
}

async function load() {
  return import("./events");
}

beforeEach(() => {
  vi.resetModules();
  tauriMock.listen.mockReset();
  tauriMock.handlers.clear();
  tauriMock.listen.mockImplementation(
    (name: string, cb: (e: { payload: unknown }) => void) => {
      tauriMock.handlers.set(name, cb);
      return Promise.resolve(() => {
        tauriMock.handlers.delete(name);
      });
    },
  );
});

describe("batched event dispatcher", () => {
  it("subscribes once to app-event-batch and dispatches in receipt order", async () => {
    const { listen, APP_EVENT_BATCH } = await load();
    expect(APP_EVENT_BATCH).toBe("app-event-batch");

    const seen: Array<[string, unknown, string, number]> = [];
    const off = [];
    for (const [name, tag] of [
      ["chat-token", "a"],
      ["chat-token", "b"],
      ["tool-call", "c"],
    ] as const) {
      off.push(await listen(name, (e) => seen.push([e.event, e.payload, tag, e.id])));
    }

    expect(tauriMock.listen).toHaveBeenCalledTimes(1);
    expect(tauriMock.listen.mock.calls[0][0]).toBe("app-event-batch");

    emitEnvelope([
      { name: "chat-token", payload: { turn_id: "t", text: "ab" } },
      { name: "tool-call", payload: { session_id: "s" } },
      { name: "chat-token", payload: { turn_id: "t", text: "c" } },
    ]);

    expect(seen.map(([ev, p, tag]) => [ev, (p as { text?: string; session_id?: string }).text ?? (p as { session_id?: string }).session_id, tag])).toEqual([
      ["chat-token", "ab", "a"],
      ["chat-token", "ab", "b"],
      ["tool-call", "s", "c"],
      ["chat-token", "c", "a"],
      ["chat-token", "c", "b"],
    ]);
    // `Event.id` is the registration id (as in Tauri): unique per listener and
    // stable across deliveries to that listener.
    for (const [, , , id] of seen) expect(typeof id).toBe("number");
    expect(new Set(seen.map((s) => s[3])).size).toBe(3);
    const aIds = new Set(seen.filter((s) => s[2] === "a").map((s) => s[3]));
    expect(aIds.size).toBe(1);
    off.forEach((u) => u());
  });

  it("applies unlisten during a batch before later items run (chat-done cleanup)", async () => {
    const { listen } = await load();
    const tokens: string[] = [];
    const tools: string[] = [];

    const uToken = await listen<{ text: string }>("chat-token", (e) => {
      tokens.push(e.payload.text);
    });
    // Mirror App's cleanupRef pattern: done handler calls the unlisten function.
    const uDone = await listen("chat-done", () => {
      uToken();
    });

    await listen<{ session_id: string }>("tool-call", (e) => {
      tools.push(e.payload.session_id);
    });

    emitEnvelope([
      { name: "chat-token", payload: { text: "first" } },
      { name: "chat-done", payload: { turn_id: "t1" } },
      { name: "chat-token", payload: { text: "late-after-cleanup" } },
      { name: "tool-call", payload: { session_id: "s1" } },
    ]);

    expect(tokens).toEqual(["first"]);
    expect(tools).toEqual(["s1"]);
    uDone();
    uDone(); // idempotent
  });

  it("isolates throwing callbacks so later items in the same batch still run", async () => {
    const spy = vi.spyOn(console, "error").mockImplementation(() => {});
    try {
      const { listen } = await load();
      const calls: string[] = [];
      await listen("boom", () => {
        throw new Error("listener failed");
      });
      await listen("boom", () => {
        calls.push("survivor");
      });
      await listen("other", () => {
        calls.push("other");
      });

      expect(() =>
        emitEnvelope([
          { name: "boom", payload: {} },
          { name: "other", payload: {} },
          { name: "boom", payload: {} },
        ]),
      ).not.toThrow();

      expect(calls).toEqual(["survivor", "other", "survivor"]);
      expect(spy).toHaveBeenCalledTimes(2);
    } finally {
      spy.mockRestore();
    }
  });

  it("retries the native batch subscription after an initial failure", async () => {
    const spy = vi.spyOn(console, "error").mockImplementation(() => {});
    try {
      tauriMock.listen.mockRejectedValueOnce(new Error("ipc not ready"));
      const { listen } = await load();
      await listen("a", () => {});
      // Flush microtasks so the rejected subscription promise settles.
      await new Promise((r) => setTimeout(r, 0));
      await listen("b", () => {});
      expect(tauriMock.listen).toHaveBeenCalledTimes(2);
    } finally {
      spy.mockRestore();
    }
  });

  it("has no import-time side effects and ignores malformed envelopes", async () => {
    expect(tauriMock.listen).not.toHaveBeenCalled();
    const { listen } = await load();
    expect(tauriMock.listen).not.toHaveBeenCalled();
    const spy: string[] = [];
    await listen("known", (e) => spy.push(e.payload as string));
    emitEnvelope(null as unknown as BatchItem[]);
    emitEnvelope([
      { name: "unknown", payload: "x" },
      null as unknown as BatchItem,
      { name: "known", payload: "ok" },
    ]);
    expect(spy).toEqual(["ok"]);
  });
});
