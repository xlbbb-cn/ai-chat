import {
  invoke,
} from "@tauri-apps/api/core";
import {
  listen,
  UnlistenFn,
} from "@tauri-apps/api/event";
import type {
  PluginView,
  PluginManagerState,
  PluginExportReport,
  PluginImportReport,
  PluginConfigView,
  PluginPageView,
  IpcCapabilityGroup,
  PluginIpcPolicy,
  PluginLogEntry,
  PluginBusRecord,
} from "../types";

/** Everything the plugin manager panel needs to draw its first frame. */
export async function getPluginManagerState(): Promise<PluginManagerState> {
  return invoke("get_plugin_manager_state");
}

/** The plugin list alone (no bus endpoint, no instances). */
export async function listPlugins(): Promise<PluginView[]> {
  return invoke("list_plugins");
}

export async function getPluginConfig(
  pluginId: string,
): Promise<PluginConfigView> {
  return invoke("get_plugin_config", { pluginId });
}

/**
 * One plugin's own settings page: the URL of its `config_page` document and
 * the settings it starts with (schema `secret` fields masked).
 */
export async function getPluginPage(
  pluginId: string,
): Promise<PluginPageView> {
  return invoke("get_plugin_page", { pluginId });
}

/**
 * Call one of a plugin's own tools from its settings page.
 *
 * The page is a sandboxed frame with no Tauri IPC, so it asks the modal and the
 * modal forwards one call here. `pluginId` comes from the modal's props, never
 * from the page's message, so a frame can only reach its own plugin — and only
 * the tools that manifest declares. Resolves with the tool payload.
 */
export async function callPluginPageTool(
  pluginId: string,
  tool: string,
  args?: Record<string, unknown>,
): Promise<unknown> {
  return invoke("call_plugin_page_tool", { pluginId, tool, args });
}

/**
 * Validate and persist one plugin's settings, hot-pushing them to the running
 * instances. Validation failures reject with `[{ key, message }]` rather than
 * a string, so callers must handle both shapes.
 */
export async function savePluginConfig(
  pluginId: string,
  values: Record<string, unknown>,
): Promise<PluginConfigView> {
  return invoke("save_plugin_config", { pluginId, values });
}

export async function resetPluginConfig(
  pluginId: string,
): Promise<PluginConfigView> {
  return invoke("reset_plugin_config", { pluginId });
}

/**
 * Save one plugin's IPC-bridge policy from the panel.
 *
 * A *section* save, not a manifest save: it rewrites the `ipc` block and leaves
 * the rest of `plugin.json` exactly as the file has it. A running instance
 * picks the new `allow` / `events` / `turns` up on its next call — no restart.
 */
export async function savePluginIpc(
  pluginId: string,
  ipc: PluginIpcPolicy,
): Promise<PluginView> {
  return invoke("save_plugin_ipc", { pluginId, ipc });
}

/**
 * The bridge's method table, grouped by category. Static for the app version:
 * the panel fetches it once per mount to draw the policy editor.
 */
export async function listIpcCapabilities(): Promise<IpcCapabilityGroup[]> {
  return invoke("list_ipc_capabilities");
}

/** Top the instance pool up; resolves with the number of ready instances. */
export async function startPlugin(id: string): Promise<number> {
  return invoke("start_plugin", { id });
}

export async function stopPlugin(id: string): Promise<number> {
  return invoke("stop_plugin", { id });
}

/**
 * Pack one plugin into the `.zip` path the user picked.
 *
 * Settings the schema marks `secret` are stripped before packing, so an
 * archive can be shared without carrying a token.
 */
export async function exportPluginPackage(
  id: string,
  path: string,
): Promise<PluginExportReport> {
  return invoke("export_plugin_package", { id, path });
}

/**
 * Install a plugin package.
 *
 * A plugin the archive replaces is stopped first: its instances still run the
 * code that was just removed from disk.
 */
export async function importPluginPackage(
  path: string,
): Promise<PluginImportReport> {
  return invoke("import_plugin_package", { path });
}

export async function reloadPlugins(): Promise<void> {
  await invoke("reload_plugins");
}

export async function getPluginLogs(
  pluginId: string,
  limit = 120,
): Promise<PluginLogEntry[]> {
  return invoke("get_plugin_logs", { pluginId, limit });
}

export async function getPluginBusRecords(
  limit = 24,
): Promise<PluginBusRecord[]> {
  return invoke("get_plugin_bus_records", { limit });
}

/** Instance state changed (started, ready, failed, exited). */
export async function onPluginState(cb: () => void): Promise<UnlistenFn> {
  return listen("plugin-state", () => cb());
}

/** Bus traffic since the last flush, newest last (`plugin-bus-batch`). */
export async function onPluginBus(
  cb: (records: PluginBusRecord[]) => void,
): Promise<UnlistenFn> {
  return listen<PluginBusRecord[]>("plugin-bus-batch", (e) => cb(e.payload));
}
