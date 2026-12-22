import { describe, expect, it } from "vitest";
import {
  MAX_ROW_PLUGIN_MENUS,
  MAX_TOOLBAR_MENUS,
  MENU_MIN_HEIGHT,
  placeToolbarMenu,
  runPluginMenuAction,
  splitRowPluginMenus,
  visiblePluginMenus,
  type PluginMenuHost,
} from "./pluginMenus";
import type { PluginMenu, PluginView } from "./types";

function plugin(id: string, menus: PluginMenu[], enabled = true): PluginView {
  return {
    id,
    name: id.toUpperCase(),
    version: "1.0.0",
    description: "",
    runtime: "node",
    entry: "server.js",
    command: "",
    enabled,
    auto_start: true,
    instances: 1,
    tools: [],
    subscriptions: [],
    menus,
    source: "",
    dir: `.data/plugins/${id}`,
  };
}

/** A host that records what it was asked to do. */
function recorder() {
  const calls: string[] = [];
  const host: PluginMenuHost = {
    openUrl: (url) => calls.push(`url:${url}`),
    openPanel: (panel) => calls.push(`panel:${panel}`),
    openFile: (path, mode) => calls.push(`file:${mode}:${path}`),
    openPlugin: (id) => calls.push(`plugin:${id}`),
    openPage: (id) => calls.push(`page:${id}`),
  };
  return { calls, host };
}

describe("visiblePluginMenus", () => {
  it("returns nothing while the plugin system is off", () => {
    const menus = visiblePluginMenus(
      [
        plugin("clock", [
          { label: "Clock", items: [{ label: "Open", action: { type: "plugin" } }] },
        ]),
      ],
      false,
    );
    expect(menus).toEqual([]);
  });

  it("keeps an enabled plugin's menus and drops a disabled plugin's", () => {
    const menu: PluginMenu = {
      label: "Dashboard",
      items: [{ label: "Open", action: { type: "url", url: "https://example.com" } }],
    };
    const menus = visiblePluginMenus([plugin("on", [menu]), plugin("off", [menu], false)], true);
    expect(menus).toHaveLength(1);
    expect(menus[0].pluginId).toBe("on");
    expect(menus[0].pluginName).toBe("ON");
  });

  it("drops a menu with no label or no items", () => {
    const menus = visiblePluginMenus(
      [
        plugin("p", [
          { label: "  ", items: [{ label: "x", action: { type: "plugin" } }] },
          { label: "Empty", items: [] },
          { label: "Ok", items: [{ label: "x", action: { type: "plugin" } }] },
        ]),
      ],
      true,
    );
    expect(menus.map((m) => m.menu.label)).toEqual(["Ok"]);
  });

  it("caps the total across every plugin", () => {
    const menu = (i: number): PluginMenu => ({
      label: `M${i}`,
      items: [{ label: "x", action: { type: "plugin" } }],
    });
    const plugins = Array.from({ length: 10 }, (_, p) =>
      plugin(
        `p${p}`,
        Array.from({ length: 8 }, (_, i) => menu(p * 8 + i)),
      ),
    );
    const menus = visiblePluginMenus(plugins, true);
    expect(menus).toHaveLength(MAX_TOOLBAR_MENUS);
    expect(menus[0].menu.label).toBe("M0");
  });
});

describe("placeToolbarMenu", () => {
  it("opens below the trigger, right-aligned with it", () => {
    expect(
      placeToolbarMenu(
        { right: 900, top: 16, bottom: 40 },
        { width: 1200, height: 800 },
        200,
      ),
    ).toEqual({ right: 300, top: 46, maxHeight: 533 });
  });

  it("pulls the panel back from the left edge of a narrow window", () => {
    // 300 − 12 − 216 = 72: the panel's left edge lands 12px inside the window.
    expect(
      placeToolbarMenu({ right: 120, top: 16, bottom: 40 }, { width: 300, height: 800 }, 100),
    ).toEqual({ right: 72, top: 46, maxHeight: 533 });
  });

  it("flips above when the room below is short and there is more above", () => {
    // Below: 300 − 224 − 6 − 12 = 58; above: 200 − 6 − 12 = 182.
    expect(
      placeToolbarMenu(
        { right: 800, top: 200, bottom: 224 },
        { width: 1200, height: 300 },
        200,
      ),
    ).toEqual({ right: 400, bottom: 106, maxHeight: 182 });
  });

  it("never flips before the panel's height is known", () => {
    const placement = placeToolbarMenu(
      { right: 800, top: 200, bottom: 224 },
      { width: 1200, height: 300 },
      0,
    );
    expect(placement.top).toBe(230);
    expect(placement.bottom).toBeUndefined();
  });

  it("caps a long panel at two thirds of the window", () => {
    const placement = placeToolbarMenu(
      { right: 900, top: 16, bottom: 40 },
      { width: 1200, height: 900 },
      700,
    );
    expect(placement.maxHeight).toBe(600);
  });

  it("keeps a usable height in a cramped window", () => {
    const placement = placeToolbarMenu(
      { right: 600, top: 100, bottom: 124 },
      { width: 800, height: 160 },
      0,
    );
    expect(placement.maxHeight).toBe(MENU_MIN_HEIGHT);
  });
});

describe("splitRowPluginMenus", () => {
  it("keeps at most three menus in the row and folds the rest", () => {
    const split = splitRowPluginMenus(["a", "b", "c", "d", "e"]);
    expect(MAX_ROW_PLUGIN_MENUS).toBe(3);
    expect(split.row).toEqual(["a", "b", "c"]);
    expect(split.folded).toEqual(["d", "e"]);
  });

  it("folds nothing when three or fewer menus exist", () => {
    expect(splitRowPluginMenus(["a", "b"])).toEqual({ row: ["a", "b"], folded: [] });
    expect(splitRowPluginMenus([])).toEqual({ row: [], folded: [] });
  });
});

describe("runPluginMenuAction", () => {
  it("opens a url, a panel, a file and the plugin's settings", () => {
    const { calls, host } = recorder();
    expect(runPluginMenuAction("p", { type: "url", url: " https://example.com " }, host)).toBe(
      "url https://example.com",
    );
    expect(runPluginMenuAction("p", { type: "panel", panel: "tools" }, host)).toBe("panel tools");
    expect(
      runPluginMenuAction("p", { type: "file", path: "report.html", mode: "reveal" }, host),
    ).toBe("file(reveal) report.html");
    expect(runPluginMenuAction("p", { type: "plugin" }, host)).toBe("plugin p");
    expect(runPluginMenuAction("p", { type: "page" }, host)).toBe("page p");
    expect(calls).toEqual([
      "url:https://example.com",
      "panel:tools",
      "file:reveal:report.html",
      "plugin:p",
      "page:p",
    ]);
  });

  it("defaults a file action to open and refuses an unknown panel", () => {
    const { calls, host } = recorder();
    runPluginMenuAction("p", { type: "file", path: "a.md" }, host);
    expect(runPluginMenuAction("p", { type: "panel", panel: "nope" }, host)).toBe(
      "ignored: unknown panel nope",
    );
    expect(calls).toEqual(["file:open:a.md"]);
  });

  it("ignores an empty url or path instead of acting", () => {
    const { calls, host } = recorder();
    expect(runPluginMenuAction("p", { type: "url", url: "  " }, host)).toMatch(/^ignored/);
    expect(runPluginMenuAction("p", { type: "file", path: "" }, host)).toMatch(/^ignored/);
    expect(calls).toEqual([]);
  });

  it("ignores an action type it does not know rather than throwing", () => {
    const { host } = recorder();
    const rogue = { type: "steal" } as unknown as Parameters<typeof runPluginMenuAction>[1];
    expect(runPluginMenuAction("p", rogue, host)).toBe("ignored: unknown action steal");
  });
});
