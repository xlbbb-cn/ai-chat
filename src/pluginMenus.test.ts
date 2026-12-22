import { describe, expect, it } from "vitest";
import {
  fitToolbarMenus,
  MAX_TOOLBAR_MENUS,
  MENU_MIN_HEIGHT,
  placeToolbarMenu,
  runPluginMenuAction,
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

describe("fitToolbarMenus", () => {
  const slots = (...widths: number[]) =>
    widths.map((width, i) => ({ key: `k${i}`, width }));

  it("shows everything and no overflow when the row fits", () => {
    expect(fitToolbarMenus(slots(100, 100, 100), 320, 32, 2)).toEqual({
      visible: ["k0", "k1", "k2"],
      overflow: [],
    });
  });

  it("keeps the longest prefix that fits beside the more button", () => {
    // 3 × 100 + 2 gaps = 302 > 280; strip room is 280 − 32 − 2 = 246 → two fit.
    expect(fitToolbarMenus(slots(100, 100, 100), 280, 32, 2)).toEqual({
      visible: ["k0", "k1"],
      overflow: ["k2"],
    });
  });

  it("collapses everything when not even one menu fits", () => {
    expect(fitToolbarMenus(slots(100, 100), 80, 32, 2)).toEqual({
      visible: [],
      overflow: ["k0", "k1"],
    });
  });

  it("returns no overflow for an empty row", () => {
    expect(fitToolbarMenus([], 100, 32, 2)).toEqual({ visible: [], overflow: [] });
  });

  it("counts an unmeasured width as fitting", () => {
    expect(fitToolbarMenus(slots(0, 0), 10, 32, 2)).toEqual({
      visible: ["k0", "k1"],
      overflow: [],
    });
  });

  it("keeps visible plus the more button within budget when it overflows", () => {
    const widths = [64, 88, 120, 40, 72, 96];
    const budget = 250;
    const more = 32;
    const gap = 2;
    const fit = fitToolbarMenus(slots(...widths), budget, more, gap);
    expect(fit.overflow.length).toBeGreaterThan(0);
    const used =
      fit.visible.reduce((sum, key) => sum + widths[Number(key.slice(1))], 0) +
      gap * Math.max(0, fit.visible.length - 1) +
      more +
      gap;
    expect(used).toBeLessThanOrEqual(budget);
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
