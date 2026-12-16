//! Commands for `mcp` — thin forwarders to the domain modules.
//!
//! Keep the argument names identical to `src/api.ts`: they are the wire names.

use crate::mcp::McpLogEntry;
use crate::mcp::McpServer;
use crate::AppState;
use tauri::State;

#[tauri::command]
pub(crate) fn list_mcp_servers(state: State<'_, AppState>) -> Vec<McpServer> {
    crate::mcp::list_mcp_servers(state)
}

#[tauri::command]
pub(crate) fn save_mcp_server(state: State<'_, AppState>, server: McpServer) -> Result<(), String> {
    crate::mcp::save_mcp_server(state, server)
}

#[tauri::command]
pub(crate) fn delete_mcp_server(state: State<'_, AppState>, id: String) -> Result<(), String> {
    crate::mcp::delete_mcp_server(state, id)
}

#[tauri::command]
pub(crate) async fn mcp_start_stdio(
    state: State<'_, AppState>,
    server_id: String,
) -> Result<(), String> {
    crate::mcp::mcp_start_stdio(state, server_id).await
}

#[tauri::command]
pub(crate) async fn mcp_stop_stdio(
    state: State<'_, AppState>,
    server_id: String,
) -> Result<(), String> {
    crate::mcp::mcp_stop_stdio(state, server_id).await
}

#[tauri::command]
pub(crate) fn get_mcp_logs(state: State<'_, AppState>, id: String) -> Vec<McpLogEntry> {
    crate::mcp::get_mcp_logs(state, id)
}

#[tauri::command]
pub(crate) fn clear_mcp_logs(state: State<'_, AppState>, id: String) {
    crate::mcp::clear_mcp_logs(state, id)
}

/// Prompt cost of each enabled server's tool schemas, as of the last turn that
/// built the tool list. Read by the MCP panel's cost line.
#[tauri::command]
pub(crate) fn get_mcp_schema_costs(
    state: State<'_, AppState>,
) -> std::collections::HashMap<String, crate::mcp::McpSchemaCost> {
    crate::mcp::get_schema_costs(&state)
}

/// `quiet` (skip the diagnostic-log write) is optional so an older client that
/// only sends `{ server }` keeps working; the panel's automatic validity check
/// passes it (see `mcp::test_mcp_server`).
#[tauri::command]
pub(crate) async fn test_mcp_server(
    state: State<'_, AppState>,
    server: McpServer,
    quiet: Option<bool>,
) -> Result<String, String> {
    crate::mcp::test_mcp_server(state, server, quiet.unwrap_or(false)).await
}
