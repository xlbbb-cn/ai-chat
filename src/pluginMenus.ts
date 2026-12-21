/**
 * What the main window does with a plugin's toolbar `menus` declaration.
 *
 * The manifest (`plugin.json`) declares menus; the backend sanitises them
 * (`PluginManifest::toolbar_menus`) and ships them on `PluginView.menus`. This
 * module is the only place that decides which menus the toolbar shows and
 * turns a click into a window action, so the toolbar component stays
 * presentational and the dispatch is testable without a DOM.
 *
 * Every action reuses an open path the window already has for a user gesture —
 * `open_web_target`, `open_workspace_target`, a sidebar panel, the plugin
 * manager — and each of those validates its target again on the backend. The
 * plugin gets nothing the window did not already do.
 */
import type { PluginMenu, PluginMenuAction, PluginView } from "./types";
import { isSidebarPanel } from "./uiBridge";

export type PluginMenuHost = {
  /** Open an external address; the backend validates `http(s)` again. */
  openUrl: (url: string) => void;
  /** Open a sidebar panel; the set is the window's `Sidebar` union. */
  openPanel: (panel: "settings" | "skills" | "history" | "tools" | "mcp" | "agents") => void;
  /** Open (or reveal) a workspace file; the backend sandboxes the path. */
  openFile: (path: string, mode: "open" | "reveal") => void;
  /** Open the plugin manager preselected to this plugin. */
  openPlugin: (pluginId: string) => void;
};

/** One visible menu, tagged with the plugin that contributed it. */
export interface VisiblePluginMenu {
  pluginId: string;
  pluginName: string;
  menu: PluginMenu;
}

/**
 * Hard ceiling on plugin menus across every plugin. Per-plugin limits live in
 * the backend (`PluginManifest::toolbar_menus`); this one bounds the whole
 * toolbar so a workspace full of menu-heavy plugins cannot grow the DOM without
 * limit. Menus past it are dropped in roster order.
 */
export const MAX_TOOLBAR_MENUS = 32;

/**
 * The menus the toolbar should show: every enabled plugin's menus, in roster
 * order, when the plugin system is on. Returns `[]` when `pluginsEnabled` is
 * false, so the caller can render the group unconditionally.
 */
export function visiblePluginMenus(
  plugins: PluginView[],
  pluginsEnabled: boolean,
): VisiblePluginMenu[] {
  if (!pluginsEnabled) return [];
  const out: VisiblePluginMenu[] = [];
  for (const plugin of plugins) {
    if (!plugin.enabled) continue;
    for (const menu of plugin.menus ?? []) {
      if (out.length >= MAX_TOOLBAR_MENUS) return out;
      if (!menu.label?.trim() || !menu.items || menu.items.length === 0) continue;
      out.push({
        pluginId: plugin.id,
        pluginName: plugin.name || plugin.id,
        menu,
      });
    }
  }
  return out;
}

/** Stable identity for one visible menu: its plugin and its position. */
export function pluginMenuKey(entry: VisiblePluginMenu, index: number): string {
  return `${entry.pluginId}\u0000${index}`;
}

/** One menu's natural toolbar width, keyed by `pluginMenuKey`. */
export interface ToolbarMenuSlot {
  key: string;
  width: number;
}

export interface ToolbarMenuFit {
  /** Keys rendered as buttons directly in the toolbar. */
  visible: string[];
  /** Keys collapsed into the trailing "more" dropdown, in declaration order. */
  overflow: string[];
}

/**
 * Decide which plugin menus the toolbar shows directly and which collapse into
 * its trailing "more" button.
 *
 * `budgetPx` is the room for the menu strip; the "more" button's own width is
 * passed separately so it is reserved only when something overflows. The rule
 * is a prefix: everything fits → all visible and no overflow; otherwise the
 * longest prefix that fits beside the "more" button stays visible and the rest
 * goes into the dropdown. A width of 0 (not measured yet) counts as fitting, so
 * a first pass never hides a menu it has not measured.
 */
export function fitToolbarMenus(
  slots: ToolbarMenuSlot[],
  budgetPx: number,
  moreWidthPx: number,
  gapPx: number,
): ToolbarMenuFit {
  const n = slots.length;
  if (n === 0) return { visible: [], overflow: [] };
  const gap = Math.max(0, gapPx);
  const total = slots.reduce((sum, slot) => sum + slot.width, 0) + gap * (n - 1);
  if (total <= budgetPx) {
    return { visible: slots.map((slot) => slot.key), overflow: [] };
  }
  const stripBudget = budgetPx - moreWidthPx - gap;
  const visible: string[] = [];
  let used = 0;
  for (const slot of slots) {
    const next = used + slot.width + (visible.length > 0 ? gap : 0);
    if (next > stripBudget) break;
    visible.push(slot.key);
    used = next;
  }
  return {
    visible,
    overflow: slots.slice(visible.length).map((slot) => slot.key),
  };
}

/**
 * Run one menu action. Returns what was done, for the caller's log; an unknown
 * or malformed action is reported as `ignored` rather than thrown, mirroring
 * `runPluginUi` (the bridge already refused bad input, so reaching here with
 * one means it did not come from the backend).
 */
export function runPluginMenuAction(
  pluginId: string,
  action: PluginMenuAction,
  host: PluginMenuHost,
): string {
  switch (action.type) {
    case "url": {
      const url = action.url?.trim();
      if (!url) return "ignored: empty url";
      host.openUrl(url);
      return `url ${url}`;
    }
    case "panel": {
      const panel = (action.panel ?? "").trim();
      if (!isSidebarPanel(panel)) return `ignored: unknown panel ${action.panel}`;
      host.openPanel(panel);
      return `panel ${panel}`;
    }
    case "file": {
      const path = action.path?.trim();
      if (!path) return "ignored: empty path";
      const mode = action.mode === "reveal" ? "reveal" : "open";
      host.openFile(path, mode);
      return `file(${mode}) ${path}`;
    }
    case "plugin": {
      host.openPlugin(pluginId);
      return `plugin ${pluginId}`;
    }
    default:
      return `ignored: unknown action ${String((action as { type?: string }).type)}`;
  }
}
