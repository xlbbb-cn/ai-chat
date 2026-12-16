export type McpTransport = "stdio" | "sse" | "http" | "stream-http";

export interface McpServer {
  id: string;
  name: string;
  transport: McpTransport;
  /** stdio only */
  command: string;
  args: string[];
  env: Record<string, string>;
  /** sse / http / stream-http only */
  url: string;
  auth_token: string;
  enabled: boolean;
  /**
   * `""` / `"user"` for a panel-owned entry, `"self-evolution"` for a server
   * the assistant built with the `mcp_self` tool.
   */
  source?: string;
  /** Workspace-relative script path of a self-built server (`.data/mcp/<slug>/server.py`). */
  definition_path?: string;
}

export type McpLogLevel = "info" | "warn" | "error";

export interface McpLogEntry {
  /** Milliseconds since UNIX epoch. */
  ts: number;
  level: McpLogLevel;
  message: string;
}

/**
 * Prompt cost of one enabled server's tool schemas, as of the last turn that
 * built the tool list: its tools, their `estimate_text_tokens` count (the
 * same measure the prompt estimate uses) and the JSON characters behind it.
 */
export interface McpSchemaCost {
  tools: number;
  tokens: number;
  chars: number;
}

// ─── Plugins ─────────────────────────────────────────────────────────────────
