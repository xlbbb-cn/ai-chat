import {
  invoke,
} from "@tauri-apps/api/core";
import {
  listen,
  UnlistenFn,
} from "@tauri-apps/api/event";
import type {
  McpServer,
  McpLogEntry,
  McpSchemaCost,
} from "../types";

export async function listMcpServers(): Promise<McpServer[]> {
  return invoke("list_mcp_servers");
}

export async function saveMcpServer(server: McpServer): Promise<void> {
  return invoke("save_mcp_server", { server });
}

export async function deleteMcpServer(id: string): Promise<void> {
  return invoke("delete_mcp_server", { id });
}

/**
 * Ask the backend whether a server's configuration is usable.
 *
 * `quiet` leaves the diagnostic log alone: the panel's automatic check runs on
 * every roster change and must not bury the server's own stderr beneath
 * "Test started / Test passed" pairs, while a click wants that record.
 */
export async function testMcpServer(server: McpServer, quiet = false): Promise<string> {
  return invoke("test_mcp_server", { server, quiet });
}

export async function startStdioMcp(id: string): Promise<void> {
  return invoke("mcp_start_stdio", { serverId: id });
}

export async function stopStdioMcp(id: string): Promise<void> {
  return invoke("mcp_stop_stdio", { serverId: id });
}

// ─── MCP Diagnostic Log ───────────────────────────────────────────────────────

export async function getMcpLogs(id: string): Promise<McpLogEntry[]> {
  return invoke<McpLogEntry[]>("get_mcp_logs", { id });
}

export async function clearMcpLogs(id: string): Promise<void> {
  return invoke("clear_mcp_logs", { id });
}

/**
 * Prompt cost of each enabled server's tool schemas, keyed by server id, as
 * of the last turn that built the tool list (empty until a turn has run).
 */
export async function getMcpSchemaCosts(): Promise<Record<string, McpSchemaCost>> {
  return invoke<Record<string, McpSchemaCost>>("get_mcp_schema_costs");
}

/**
 * One registry mutation performed by the assistant's `mcp_self` tool
 * (self-evolution mode): create / update / enable / disable / remove.
 *
 * The open MCP panel refreshes its list from this event, so a server the model
 * built mid-chat shows up without reopening the panel.
 */
export interface McpServersChanged {
  id: string;
  name: string;
  action: string;
  enabled: boolean;
  source?: string;
  definition_path?: string;
}

export async function onMcpServersChanged(
  cb: (change: McpServersChanged) => void,
): Promise<UnlistenFn> {
  return listen<McpServersChanged>("mcp-servers-changed", (e) => cb(e.payload));
}

// ─── Plugins ─────────────────────────────────────────────────────────────────
