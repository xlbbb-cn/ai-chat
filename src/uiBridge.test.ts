import { describe, expect, it } from "vitest";
import { runPluginUi, type PluginUiHost } from "./uiBridge";

/** A host that records what it was asked to do. */
function recorder() {
  const calls: string[] = [];
  const host: PluginUiHost = {
    openSession: (sid) => calls.push(`session:${sid}`),
    openPanel: (panel) => calls.push(`panel:${panel}`),
    toast: (text, tone) => calls.push(`toast:${tone}:${text}`),
  };
  return { calls, host };
}

describe("runPluginUi", () => {
  it("opens the named conversation through the notification-card path", () => {
    const { calls, host } = recorder();
    const what = runPluginUi({ verb: "open_session", plugin: "p", session_id: " s1 " }, host);
    expect(calls).toEqual(["session:s1"]);
    expect(what).toBe("open_session s1");
  });

  it("opens a sidebar panel the window has and refuses one it does not", () => {
    const { calls, host } = recorder();
    expect(runPluginUi({ verb: "open_panel", plugin: "p", panel: "skills" }, host)).toBe(
      "open_panel skills",
    );
    expect(runPluginUi({ verb: "open_panel", plugin: "p", panel: "nope" }, host)).toBe(
      "ignored: unknown panel nope",
    );
    expect(calls).toEqual(["panel:skills"]);
  });

  it("maps the tone onto the notice bar and treats anything but warning as info", () => {
    const { calls, host } = recorder();
    runPluginUi({ verb: "toast", plugin: "p", text: "sent", tone: "warning" }, host);
    runPluginUi({ verb: "toast", plugin: "p", text: " sent ", tone: "info" }, host);
    expect(calls).toEqual(["toast:warning:sent", "toast:info:sent"]);
  });

  it("ignores an empty toast or an empty session id instead of acting", () => {
    const { calls, host } = recorder();
    expect(runPluginUi({ verb: "toast", plugin: "p", text: "  ", tone: "info" }, host)).toMatch(
      /^ignored/,
    );
    expect(runPluginUi({ verb: "open_session", plugin: "p", session_id: "" }, host)).toMatch(
      /^ignored/,
    );
    expect(calls).toEqual([]);
  });

  it("ignores a verb it does not know rather than throwing in the listener", () => {
    const { host } = recorder();
    const rogue = { verb: "steal", plugin: "p" } as unknown as Parameters<typeof runPluginUi>[0];
    expect(runPluginUi(rogue, host)).toBe("ignored: unknown verb steal");
  });
});
