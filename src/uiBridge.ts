/**
 * What the main window does with a plugin's `ui.*` verb.
 *
 * The bridge (`src-tauri/src/plugins/bridge/ui.rs`) validates and emits; this
 * module is the only place that turns a command into window state, so the
 * three verbs share one switch and one log line. Every action here already
 * exists for a user gesture: opening a conversation from a notification card,
 * clicking a sidebar tab, the notice bar a failed turn uses. The plugin gets
 * nothing the window did not already do — only the right to ask for it.
 */
import type { PluginUiCommand } from "./api";

export type PluginUiHost = {
  /** Bring a conversation to the front (the notification-card path). */
  openSession: (sessionId: string) => void;
  /** Open a sidebar panel; the set is the window's `Sidebar` union. */
  openPanel: (panel: "settings" | "skills" | "history" | "tools" | "mcp" | "agents") => void;
  /** The notice bar. `tone` is the bar's own; `info` shows as the plain bar. */
  toast: (text: string, tone: "info" | "warning") => void;
};

const PANELS = ["settings", "skills", "history", "tools", "mcp", "agents"] as const;
type Panel = (typeof PANELS)[number];

/**
 * Whether `name` is one of the window's sidebar panels (the `Sidebar` union
 * without `null`). A plugin's `ui.open_panel` verb and the tray menu's
 * Settings… row both check this set before they open anything.
 */
export function isSidebarPanel(name: string): name is Panel {
  return (PANELS as readonly string[]).includes(name);
}

/**
 * Run one command. Returns what was done, for the caller's log; an unknown
 * panel is reported as `ignored` rather than thrown — the bridge already
 * refused it, so reaching here means the event did not come from the bridge.
 */
export function runPluginUi(cmd: PluginUiCommand, host: PluginUiHost): string {
  switch (cmd.verb) {
    case "open_session": {
      const sid = cmd.session_id?.trim();
      if (!sid) return "ignored: empty session_id";
      host.openSession(sid);
      return `open_session ${sid}`;
    }
    case "open_panel": {
      if (!isSidebarPanel(cmd.panel)) return `ignored: unknown panel ${cmd.panel}`;
      host.openPanel(cmd.panel);
      return `open_panel ${cmd.panel}`;
    }
    case "toast": {
      const text = cmd.text?.trim();
      if (!text) return "ignored: empty text";
      host.toast(text, cmd.tone === "warning" ? "warning" : "info");
      return `toast(${cmd.tone ?? "info"})`;
    }
    default:
      return `ignored: unknown verb ${String((cmd as { verb?: string }).verb)}`;
  }
}
