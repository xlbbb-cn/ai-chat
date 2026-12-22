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
  /** Open this plugin's own settings page (`config_page`) in a modal. */
  openPage: (pluginId: string) => void;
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

/** Gap between a toolbar button and its panel, and the panel's viewport margin. */
export const MENU_GAP = 6;
export const MENU_EDGE = 12;
/**
 * Mirrors `.titlebar-menu { min-width }`: the horizontal clamp keeps the
 * panel's left edge on screen, which needs the panel's narrowest width.
 */
export const MENU_MIN_WIDTH = 216;
/** A panel never shrinks below this, even when the window is cramped. */
export const MENU_MIN_HEIGHT = 120;
/** Past two thirds of the window a panel scrolls instead of growing. */
export const MENU_MAX_HEIGHT_RATIO = 2 / 3;

/** The trigger's viewport box — only the edges the placement needs. */
export interface MenuTriggerRect {
  right: number;
  top: number;
  bottom: number;
}

export interface MenuViewport {
  width: number;
  height: number;
}

/** Fixed-position coordinates for a toolbar panel, in viewport pixels. */
export interface ToolbarMenuPlacement {
  /** Distance from the viewport's right edge: the panel lines up with its button. */
  right: number;
  /** Set when the panel opens below the trigger. */
  top?: number;
  /** Set when the panel flips above the trigger. */
  bottom?: number;
  /** Height cap, so a long panel scrolls rather than running off the window. */
  maxHeight: number;
}

/**
 * Where a plugin dropdown panel goes.
 *
 * The panels hang off `.plugin-menu-items`, which is `overflow: hidden` (it
 * clips the strip's transient overflow while the toolbar re-plans), so they
 * cannot be absolutely positioned inside it — they render into `document.body`
 * through `Portal` and are placed `fixed` against the viewport. Pure, so the
 * numbers are testable without a DOM.
 *
 * Right-aligned with the trigger but pulled back from the left edge of a
 * narrow window; it flips above only when the trigger is nearer the bottom
 * than the room it needs, and `neededHeightPx` of 0 (not measured yet) never
 * flips.
 */
export function placeToolbarMenu(
  trigger: MenuTriggerRect,
  viewport: MenuViewport,
  neededHeightPx: number,
  gapPx: number = MENU_GAP,
  edgePx: number = MENU_EDGE,
): ToolbarMenuPlacement {
  const gap = Math.max(0, gapPx);
  const edge = Math.max(0, edgePx);
  const right = Math.max(
    edge,
    Math.min(viewport.width - trigger.right, viewport.width - edge - MENU_MIN_WIDTH),
  );
  const roomBelow = viewport.height - trigger.bottom - gap - edge;
  const roomAbove = trigger.top - gap - edge;
  const flip = neededHeightPx > 0 && roomBelow < neededHeightPx && roomAbove > roomBelow;
  const room = Math.max(flip ? roomAbove : roomBelow, MENU_MIN_HEIGHT);
  const ceiling = Math.max(MENU_MIN_HEIGHT, Math.floor(viewport.height * MENU_MAX_HEIGHT_RATIO));
  const maxHeight = Math.min(room, ceiling);
  return flip
    ? { right, bottom: viewport.height - trigger.top + gap, maxHeight }
    : { right, top: trigger.bottom + gap, maxHeight };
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
    case "page": {
      host.openPage(pluginId);
      return `page ${pluginId}`;
    }
    default:
      return `ignored: unknown action ${String((action as { type?: string }).type)}`;
  }
}
