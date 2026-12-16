use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use crate::AppState;

// ─── MCP Types ────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum McpTransport {
    Stdio,
    Sse,
    /// Plain HTTP JSON-RPC: POST the request, read the JSON response.
    Http,
    /// MCP "Streamable HTTP" (2025-03-26): POST with
    /// `Accept: application/json, text/event-stream`; the server replies
    /// with a JSON body or an SSE stream; session via `Mcp-Session-Id`.
    #[serde(rename = "stream-http", alias = "streamable-http")]
    StreamHttp,
}

impl Default for McpTransport {
    fn default() -> Self {
        McpTransport::Stdio
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpServer {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub transport: McpTransport,
    /// For stdio: the executable command
    #[serde(default)]
    pub command: String,
    /// For stdio: command-line arguments
    #[serde(default)]
    pub args: Vec<String>,
    /// For stdio: environment variables
    #[serde(default)]
    pub env: HashMap<String, String>,
    /// For SSE: server URL
    #[serde(default)]
    pub url: String,
    /// For SSE: optional auth token (Bearer)
    #[serde(default)]
    pub auth_token: String,
    #[serde(default)]
    pub enabled: bool,
    /// Where the entry came from: `""` / `user` (the panel, an imported
    /// backup, a hand-edited file) or `self-evolution` (written by the
    /// `mcp_self` tool in self-evolution mode). Only the latter is deletable
    /// from the assistant's side; the panel owns everything else.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    /// Workspace-relative path of the server script
    /// (`.data/mcp/<slug>/server.py`). Informational for the panel and the
    /// model — the executable contract stays `command` + `args`, and because
    /// every stdio child starts in the workspace root the relative path
    /// resolves on any machine the backup is restored on.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub definition_path: String,
}

#[derive(Debug, Serialize, Deserialize, Default)]
pub struct McpServersFile {
    pub servers: Vec<McpServer>,
}

// ─── Schema cost ─────────────────────────────────────────────────────────────

/// What one enabled server's tool schemas cost in the prompt: how many tools
/// it advertises and how big the adapted function entries are.
///
/// `tokens` is `llm_complete::estimate_text_tokens` over each entry's JSON —
/// the same yardstick `estimate_prompt_tokens` applies to the `tools` array,
/// so the panel's number adds up to the tools share of the prompt estimate
/// instead of being a second, disagreeing guess. Measured in
/// `build_turn_tools` (the one place every enabled server's tools are listed)
/// and kept in `AppState::mcp_schema_costs`; empty until a turn has built the
/// tool list.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpSchemaCost {
    pub tools: usize,
    pub tokens: usize,
    pub chars: usize,
}

impl McpSchemaCost {
    /// Add another cost in (used to fold one tool at a time per server).
    pub fn add(&mut self, other: Self) {
        self.tools += other.tools;
        self.tokens += other.tokens;
        self.chars += other.chars;
    }
}

// ─── Diagnostic log ──────────────────────────────────────────────────────────

/// Per-server diagnostic log entry. Kept in memory (ring-buffered) so the
/// UI can show "what happened" without writing to disk. Useful for telling
/// "the MCP process wouldn't start" from "the tool returned an error" — the
/// former produces spawn / stderr / exit-status entries, the latter produces
/// a single tools/call error.
#[derive(Debug, Clone, Serialize)]
pub struct McpLogEntry {
    /// Milliseconds since UNIX epoch.
    pub ts: u64,
    pub level: McpLogLevel,
    pub message: String,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum McpLogLevel {
    Info,
    Warn,
    Error,
}

/// Max entries kept per server in the in-memory ring buffer.
pub const MAX_MCP_LOG_ENTRIES: usize = 200;

/// Append an entry to the per-server ring buffer. No-op if `state` is
/// somehow not initialised (defensive — should never happen in practice).
pub fn append_mcp_log(state: &AppState, id: &str, level: McpLogLevel, message: String) {
    let mut map = crate::util::lock_recover(&state.mcp_logs);
    let buf = map
        .entry(id.to_string())
        .or_insert_with(|| VecDeque::with_capacity(MAX_MCP_LOG_ENTRIES));
    if buf.len() >= MAX_MCP_LOG_ENTRIES {
        buf.pop_front();
    }
    buf.push_back(McpLogEntry {
        ts: crate::util::now_ms_u64(),
        level,
        message,
    });
}

