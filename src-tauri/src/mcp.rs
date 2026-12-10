use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use tauri::State;
use tokio::io::AsyncBufReadExt;

use crate::process_guard;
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

// ─── Stdio process pool ───────────────────────────────────────────────────────

/// A live stdio MCP child process with its stdin/stdout handles.
/// Stored in `AppState.mcp_children` and shared across LLM turns.
pub struct StdioProcessHandle {
    pub child: tokio::process::Child,
    pub stdin: tokio::process::ChildStdin,
    pub stdout_reader: tokio::io::BufReader<tokio::process::ChildStdout>,
    pub next_id: u64,
    /// Removes the pid from the app-exit registry when the handle drops.
    pub tracked: crate::process_guard::TrackedProcess,
}

/// Private stdio pool for one owner: an `llm` sub-agent task or a chat
/// [`crate::turn::LlmTurn`] base.
///
/// The panel's warmup processes live in `AppState.mcp_children`; a turn or
/// task must never share those — each owns its own server processes and kills
/// them when it ends (success, error, max iterations or Stop). `Drop` is the
/// safety net for unwinding paths.
pub struct McpSession {
    pub(crate) children: HashMap<String, StdioProcessHandle>,
}

/// Historical name: the pool was first built for sub-agent tasks.
pub type AgentMcpSession = McpSession;

impl Default for McpSession {
    fn default() -> Self {
        Self {
            children: HashMap::new(),
        }
    }
}

impl McpSession {
    pub fn new() -> Self {
        Self::default()
    }

    /// Stop every process still running for this owner.
    pub fn shutdown(&mut self, state: &AppState) {
        let children = std::mem::take(&mut self.children);
        for (server_id, handle) in children {
            kill_stdio_handle(handle);
            append_mcp_log(
                state,
                &server_id,
                McpLogLevel::Info,
                "Private stdio process stopped (turn/task ended)".to_string(),
            );
        }
    }
}

impl Drop for McpSession {
    fn drop(&mut self) {
        for (_, handle) in self.children.drain() {
            kill_stdio_handle(handle);
        }
    }
}

/// Kill a process tree, but only when the child is still running: `try_wait`
/// reaps an already-exited child first, so a recycled pid can never be killed.
fn kill_stdio_handle(mut handle: StdioProcessHandle) {
    let alive = handle
        .child
        .try_wait()
        .map(|status| status.is_none())
        .unwrap_or(true);
    if alive {
        process_guard::kill_process_tree(handle.tracked.pid());
        let _ = handle.child.start_kill();
    }
}

fn owner_prefix(owner: Option<&str>) -> String {
    owner
        .map(|value| format!("[{value}] "))
        .unwrap_or_default()
}

/// Start a stdio MCP process for the main agent: validate → spawn →
/// initialize handshake → store in the shared pool.
pub async fn start_stdio_process(
    state: &AppState,
    server: &McpServer,
) -> Result<(), String> {
    let handle = spawn_stdio_process(state, server, None).await?;
    state
        .mcp_children
        .lock()
        .await
        .insert(server.id.clone(), handle);
    Ok(())
}

/// Spawn and initialize one stdio process, without deciding which pool it
/// belongs to. `owner` is only a log prefix (e.g. `agent:reviewer`).
async fn spawn_stdio_process(
    state: &AppState,
    server: &McpServer,
    owner: Option<&str>,
) -> Result<StdioProcessHandle, String> {
    let id = server.id.clone();
    let name = server.name.clone();
    let logs = state.mcp_logs.clone();
    let prefix = owner_prefix(owner);
    // Children must start in the active workspace, never in the app's own
    // launch directory (see `build_stdio_cmd`).
    let workspace_dir = crate::util::lock_recover(&state.workspace_dir).clone();

    // Pre-flight validation: check command exists BEFORE spawning
    if !command_exists(&server.command) {
        let msg = format!(
            "Command not found in PATH: {}. Make sure it is installed.",
            server.command
        );
        append_mcp_log(state, &id, McpLogLevel::Error, format!("{prefix}{msg}"));
        return Err(msg);
    }

    append_mcp_log(
        state,
        &id,
        McpLogLevel::Info,
        format!(
            "{prefix}Starting stdio process: {} {}",
            server.command,
            server.args.join(" ")
        ),
    );

    let (mut child, stdin_handle, stdout_reader, tracked) =
        stdio_init(server, &workspace_dir, |stderr| {
            spawn_stderr_drain(logs, id.clone(), name.clone(), prefix.clone(), stderr);
        })
        .await?;

    // Move the owned handles into the handle struct.
    child.stdin = None;
    child.stdout = None;

    let handle = StdioProcessHandle {
        child,
        stdin: stdin_handle,
        stdout_reader,
        next_id: 2, // id 1 was used by initialize
        tracked,
    };

    append_mcp_log(
        state,
        &id,
        McpLogLevel::Info,
        format!("{prefix}Stdio process started and initialized"),
    );

    Ok(handle)
}

/// Kill a running stdio process and remove it from the pool.
pub async fn stop_stdio_process(state: &AppState, server_id: &str) {
    let mut pool = state.mcp_children.lock().await;
    if let Some(handle) = pool.remove(server_id) {
        // Kill the whole tree, not just the shim (`npx`/`uvx`/`node` spawn
        // grandchildren). Dropping the handle unregisters the pid.
        kill_stdio_handle(handle);
        append_mcp_log(
            state,
            server_id,
            McpLogLevel::Info,
            "Stdio process stopped".to_string(),
        );
    }
}

/// Check whether a stdio process is still alive (hasn't exited).
fn is_process_alive(handle: &mut StdioProcessHandle) -> bool {
    handle
        .child
        .try_wait()
        .map(|status| status.is_none())
        .unwrap_or(true)
}

/// Ensure the main agent's stdio process is running for the given server.
pub async fn ensure_stdio_process(state: &AppState, server: &McpServer) -> bool {
    let mut pool = state.mcp_children.lock().await;
    ensure_stdio_process_in(state, &mut pool, server, None).await
}

/// Ensure a process exists in `pool`, restarting it if it had exited.
/// Returns true if a process was (re)started.
async fn ensure_stdio_process_in(
    state: &AppState,
    pool: &mut HashMap<String, StdioProcessHandle>,
    server: &McpServer,
    owner: Option<&str>,
) -> bool {
    let prefix = owner_prefix(owner);
    if let Some(handle) = pool.get_mut(&server.id) {
        if is_process_alive(handle) {
            return false; // Already running
        }
        // Dead process — remove (unregisters its pid) and restart.
        pool.remove(&server.id);
        append_mcp_log(
            state,
            &server.id,
            McpLogLevel::Warn,
            format!("{prefix}Previous process had exited; restarting"),
        );
    }

    // Start fresh
    match spawn_stdio_process(state, server, owner).await {
        Ok(handle) => {
            pool.insert(server.id.clone(), handle);
            true
        }
        Err(e) => {
            append_mcp_log(
                state,
                &server.id,
                McpLogLevel::Error,
                format!("{prefix}Failed to start process: {e}"),
            );
            false
        }
    }
}

/// Send a JSON-RPC request on the main agent's persistent stdio process.
pub async fn stdio_request_persistent(
    state: &AppState,
    server_id: &str,
    method: &str,
    params: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let mut pool = state.mcp_children.lock().await;
    stdio_request_in(&mut pool, server_id, method, params).await
}

/// Send a JSON-RPC request through the handle in `pool`.
async fn stdio_request_in(
    pool: &mut HashMap<String, StdioProcessHandle>,
    server_id: &str,
    method: &str,
    params: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let handle = pool
        .get_mut(server_id)
        .ok_or_else(|| "Process not running".to_string())?;
    stdio_request(
        handle,
        method,
        params,
        std::time::Duration::from_secs(STDIO_REQUEST_TIMEOUT_SECS),
    )
    .await
}

/// Send a JSON-RPC request on an existing stdio process and wait for the
/// matching response. Requires exclusive access to the handle.
async fn stdio_request(
    handle: &mut StdioProcessHandle,
    method: &str,
    params: serde_json::Value,
    timeout: std::time::Duration,
) -> Result<serde_json::Value, String> {
    let id = handle.next_id;
    handle.next_id += 1;

    let req = serde_json::json!({
        "jsonrpc": "2.0",
        "method": method,
        "params": params,
        "id": id,
    });
    stdio_write_json(&mut handle.stdin, &req).await?;
    stdio_read_response(&mut handle.stdout_reader, id, timeout).await
}

// ─── Internal helpers ─────────────────────────────────────────────────────────

pub fn load_servers(path: &PathBuf) -> Vec<McpServer> {
    if !path.exists() {
        return vec![];
    }
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<McpServersFile>(&s).ok())
        .map(|f| f.servers)
        .unwrap_or_default()
}

fn save_servers(path: &PathBuf, servers: &[McpServer]) -> Result<(), String> {
    let file = McpServersFile {
        servers: servers.to_vec(),
    };
    let json = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
    fs::write(path, json).map_err(|e| e.to_string())
}

/// Persist one server entry (add, or replace the entry with the same id) and
/// bump the registry revision.
///
/// Single writer for the app-data roster (`mcp_servers.json`) — the panel
/// commands and the backup restore — so the revision is bumped exactly once
/// per change and an in-flight turn knows to rebuild its MCP tool segment
/// before the next request. The assistant's own servers go through
/// [`upsert_workspace_server`] instead.
pub fn upsert_server(state: &AppState, server: McpServer) -> Result<(), String> {
    let mut servers = load_servers(&state.mcp_servers_path);
    if let Some(existing) = servers.iter_mut().find(|s| s.id == server.id) {
        *existing = server;
    } else {
        servers.push(server);
    }
    save_servers(&state.mcp_servers_path, &servers)?;
    state.bump_mcp_revision();
    Ok(())
}

/// Remove one server entry by id and bump the registry revision. Returns
/// whether an entry was actually removed.
pub fn remove_server(state: &AppState, id: &str) -> Result<bool, String> {
    let mut servers = load_servers(&state.mcp_servers_path);
    let before = servers.len();
    servers.retain(|s| s.id != id);
    let removed = servers.len() != before;
    if removed {
        save_servers(&state.mcp_servers_path, &servers)?;
        state.bump_mcp_revision();
    }
    Ok(removed)
}

// ─── Two rosters: app data (panel) + workspace (self-evolution) ──────────────
//
// `mcp_servers.json` in the app-data directory belongs to the user: the MCP
// panel, an imported backup and a hand edit all write it. Servers the
// assistant builds for itself in self-evolution mode belong to the *workspace*
// and live in `<workspace>/.data/mcp.conf`, next to their scripts — so they
// follow the workspace, they travel inside the backup's workspace snapshot,
// and switching the workspace switches the assistant's server set with it.
//
// The rest of the app only ever reads the merged view
// ([`load_effective_servers`]), which is why the MCP panel lists
// assistant-built servers without knowing where they came from.

/// `McpServer.source` value for entries the assistant built itself.
pub const SOURCE_SELF_EVOLUTION: &str = "self-evolution";

/// Version stamped into a freshly written `.data/mcp.conf`.
const WORKSPACE_ROSTER_VERSION: u32 = 1;

/// Shape of `<workspace>/.data/mcp.conf`.
#[derive(Debug, Serialize, Deserialize, Default)]
pub struct WorkspaceMcpFile {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub servers: Vec<McpServer>,
}

/// Parse a workspace roster. YAML is what we write (a `.conf` is meant to be
/// readable), JSON is accepted too because a hand-edited file is likely.
fn parse_workspace_roster(text: &str) -> Option<WorkspaceMcpFile> {
    if let Ok(file) = serde_yaml::from_str::<WorkspaceMcpFile>(text) {
        return Some(file);
    }
    serde_json::from_str::<WorkspaceMcpFile>(text).ok()
}

/// Read the workspace roster (assistant-built servers). A missing or broken
/// file is an empty roster: an unreachable workspace must never block a chat.
pub fn load_workspace_servers(workspace_dir: &Path) -> Vec<McpServer> {
    fs::read_to_string(crate::workspace::mcp_conf_path(workspace_dir))
        .ok()
        .and_then(|text| parse_workspace_roster(&text))
        .map(|file| file.servers)
        .unwrap_or_default()
}

/// Whether `text` is a roster this module can read (YAML or JSON).
///
/// The backup restore checks the archive entry with it, so a hand-broken
/// `mcp.conf` cannot replace a working one — the file simply keeps whatever it
/// had, and the assistant's servers stay usable.
pub fn validate_workspace_roster(text: &str) -> bool {
    parse_workspace_roster(text).is_some()
}

/// Write the workspace roster as YAML with a provenance header.
pub fn save_workspace_servers(workspace_dir: &Path, servers: &[McpServer]) -> Result<(), String> {
    let path = crate::workspace::mcp_conf_path(workspace_dir);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let file = WorkspaceMcpFile {
        version: WORKSPACE_ROSTER_VERSION,
        servers: servers.to_vec(),
    };
    let body = serde_yaml::to_string(&file).map_err(|e| e.to_string())?;
    let text = format!(
        "# MCP servers the assistant built itself (self-evolution mode).\n\
         # Managed by the `mcp_self` tool; merged with the app-data mcp_servers.json,\n\
         # which wins when both files describe the same id.\n{body}"
    );
    fs::write(&path, text).map_err(|e| e.to_string())
}

/// Merge the two rosters into the effective server list.
///
/// The app-data entry wins when both files describe the same id: it is the one
/// the user sees in the panel and can always edit, and a duplicated id would
/// otherwise produce two servers answering to one `f_<hash>_…` tool prefix.
pub fn merge_rosters(panel: Vec<McpServer>, workspace: Vec<McpServer>) -> Vec<McpServer> {
    let mut merged = panel;
    for server in workspace {
        if merged.iter().any(|existing| existing.id == server.id) {
            continue;
        }
        merged.push(server);
    }
    merged
}

/// The complete roster: app-data entries first, then the workspace file.
pub fn load_effective_servers(state: &AppState) -> Vec<McpServer> {
    let workspace_dir = crate::util::lock_recover(&state.workspace_dir).clone();
    merge_rosters(
        load_servers(&state.mcp_servers_path),
        load_workspace_servers(&workspace_dir),
    )
}

/// Persist one assistant-built server into the workspace roster and bump the
/// registry revision (the panel path for the same change is [`upsert_server`]).
pub fn upsert_workspace_server(state: &AppState, server: McpServer) -> Result<(), String> {
    let workspace_dir = crate::util::lock_recover(&state.workspace_dir).clone();
    let mut servers = load_workspace_servers(&workspace_dir);
    if let Some(existing) = servers.iter_mut().find(|s| s.id == server.id) {
        *existing = server;
    } else {
        servers.push(server);
    }
    save_workspace_servers(&workspace_dir, &servers)?;
    state.bump_mcp_revision();
    Ok(())
}

/// Remove one assistant-built server from the workspace roster.
pub fn remove_workspace_server(state: &AppState, id: &str) -> Result<bool, String> {
    let workspace_dir = crate::util::lock_recover(&state.workspace_dir).clone();
    let mut servers = load_workspace_servers(&workspace_dir);
    let before = servers.len();
    servers.retain(|s| s.id != id);
    let removed = servers.len() != before;
    if removed {
        save_workspace_servers(&workspace_dir, &servers)?;
        state.bump_mcp_revision();
    }
    Ok(removed)
}

/// Move `source: self-evolution` entries out of the app-data roster into the
/// workspace file. Returns how many entries moved.
///
/// The first cut of the feature wrote assistant-built servers into
/// `mcp_servers.json`; those entries have to end up in the workspace roster so
/// a workspace switch stops dragging them along.
pub fn migrate_self_built_servers(state: &AppState) -> Result<usize, String> {
    let (self_built, panel): (Vec<McpServer>, Vec<McpServer>) =
        load_servers(&state.mcp_servers_path)
            .into_iter()
            .partition(|server| server.source == SOURCE_SELF_EVOLUTION);
    if self_built.is_empty() {
        return Ok(0);
    }

    let workspace_dir = crate::util::lock_recover(&state.workspace_dir).clone();
    let mut roster = load_workspace_servers(&workspace_dir);
    let mut changed = false;
    // The workspace side can hold the same legacy spelling (an absolute or
    // `\`-separated script path), so it is repaired here too.
    for server in roster.iter_mut() {
        changed |= normalize_self_built_paths(&workspace_dir, server);
    }
    let mut moved = 0usize;
    for mut server in self_built {
        if roster.iter().any(|existing| existing.id == server.id) {
            continue;
        }
        changed |= normalize_self_built_paths(&workspace_dir, &mut server);
        roster.push(server);
        moved += 1;
    }
    // Write the workspace side first: if that fails the app-data entries stay
    // where they are and the merged view still serves them.
    if moved > 0 || changed {
        save_workspace_servers(&workspace_dir, &roster)?;
    }
    save_servers(&state.mcp_servers_path, &panel)?;
    state.bump_mcp_revision();
    Ok(moved)
}

/// Rewrite a self-built entry's stored script path into workspace-relative
/// form. Returns `true` when something changed.
///
/// The first cut of the feature stored the absolute script path. Every stdio
/// child already starts in the workspace root, so the argument must stay
/// relative: an absolute path stops resolving after a backup restore on another
/// machine, and `mcp_self` can no longer tell whether a folder is its own.
/// Entries that do not resolve inside the workspace are left untouched — they
/// still show up in the panel, and the spawn error explains the failure.
pub(crate) fn normalize_self_built_paths(workspace_dir: &Path, server: &mut McpServer) -> bool {
    let Ok((_, relative)) =
        crate::tools::paths::resolve_input_path(workspace_dir, &server.definition_path)
    else {
        return false;
    };
    if relative == server.definition_path {
        return false;
    }
    let previous = crate::tools::paths::normalize_input_path(&server.definition_path);
    for arg in server.args.iter_mut() {
        if crate::tools::paths::normalize_input_path(arg) == previous {
            *arg = relative.clone();
        }
    }
    server.definition_path = relative;
    true
}

/// Canonical lowercase name for a transport (used in logs and errors).
fn transport_name(transport: &McpTransport) -> &'static str {
    match transport {
        McpTransport::Stdio => "stdio",
        McpTransport::Sse => "sse",
        McpTransport::Http => "http",
        McpTransport::StreamHttp => "stream-http",
    }
}

/// Sanitize env keys/values for logging — never log env VALUES, just the
/// key names and a count. Auth tokens are also redacted from URLs.
fn summarise_server_for_log(server: &McpServer) -> String {
    match server.transport {
        McpTransport::Stdio => format!(
            "transport=stdio command={:?} args={} env_keys={} enabled={}",
            server.command,
            server.args.len(),
            server.env.len(),
            server.enabled
        ),
        McpTransport::Sse | McpTransport::Http | McpTransport::StreamHttp => {
            let url = if server.auth_token.is_empty() {
                server.url.clone()
            } else {
                // crude redaction: keep scheme://host[:port]/path, drop query
                let base = server.url.split('?').next().unwrap_or(&server.url);
                format!("{base}?<token redacted>")
            };
            format!(
                "transport={} url={} auth_token={} enabled={}",
                transport_name(&server.transport),
                url,
                if server.auth_token.is_empty() {
                    "no"
                } else {
                    "yes"
                },
                server.enabled
            )
        }
    }
}

// ─── Panel service (exposed through `ipc::mcp`) ──────────────────────────────

pub(crate) fn list_mcp_servers(state: State<'_, AppState>) -> Vec<McpServer> {
    // Merged view: panel-owned entries from `mcp_servers.json` plus the
    // assistant-built ones from `<workspace>/.data/mcp.conf`. The panel renders
    // both; `source` tells them apart.
    load_effective_servers(&state)
}

pub(crate) fn save_mcp_server(state: State<'_, AppState>, server: McpServer) -> Result<(), String> {
    // Route by provenance: an entry that lives in the workspace roster keeps
    // living there (editing it from the panel must not fork a second copy into
    // the app-data file), everything else is a normal panel server.
    let mut server = server;
    let workspace_dir = crate::util::lock_recover(&state.workspace_dir).clone();
    let in_workspace_roster = load_workspace_servers(&workspace_dir)
        .iter()
        .any(|s| s.id == server.id);
    if in_workspace_roster && server.source.is_empty() {
        server.source = SOURCE_SELF_EVOLUTION.to_string();
    }
    let action = if load_effective_servers(&state)
        .iter()
        .any(|s| s.id == server.id)
    {
        "updated"
    } else {
        "added"
    };
    let save_result = if in_workspace_roster || server.source == SOURCE_SELF_EVOLUTION {
        upsert_workspace_server(&state, server.clone())
    } else {
        upsert_server(&state, server.clone())
    };
    if save_result.is_ok() {
        append_mcp_log(
            &state,
            &server.id,
            McpLogLevel::Info,
            format!("Server {}: {}", action, summarise_server_for_log(&server)),
        );
    }
    save_result
}

pub(crate) fn delete_mcp_server(state: State<'_, AppState>, id: String) -> Result<(), String> {
    // Try the workspace roster first so a self-built server is deleted from the
    // file that actually holds it.
    let save_result = match remove_workspace_server(&state, &id) {
        Ok(true) => Ok(()),
        Ok(false) => remove_server(&state, &id).map(|_| ()),
        Err(err) => Err(err),
    };
    if save_result.is_ok() {
        append_mcp_log(&state, &id, McpLogLevel::Info, "Server deleted".to_string());
        // Drop the log buffer for the removed server.
        crate::util::lock_recover(&state.mcp_logs).remove(&id);
    }
    save_result
}

/// Start a stdio MCP process (called when user enables a server).
pub(crate) async fn mcp_start_stdio(
    state: State<'_, AppState>,
    server_id: String,
) -> Result<(), String> {
    let server = load_effective_servers(&state)
        .into_iter()
        .find(|s| s.id == server_id)
        .ok_or("Server not found")?;
    start_stdio_process(&state, &server).await
}

/// Stop a stdio MCP process (called when user disables a server).
pub(crate) async fn mcp_stop_stdio(
    state: State<'_, AppState>,
    server_id: String,
) -> Result<(), String> {
    stop_stdio_process(&state, &server_id).await;
    Ok(())
}

/// Stop all running stdio MCP processes (called on app shutdown).
pub async fn stop_all_stdio_processes(state: &AppState) {
    let ids: Vec<String> = state.mcp_children.lock().await.keys().cloned().collect();
    for id in ids {
        stop_stdio_process(state, &id).await;
    }
}

/// Return the most recent diagnostic log entries for a server.
pub(crate) fn get_mcp_logs(state: State<'_, AppState>, id: String) -> Vec<McpLogEntry> {
    crate::util::lock_recover(&state.mcp_logs)
        .get(&id)
        .map(|buf| buf.iter().cloned().collect())
        .unwrap_or_default()
}

/// Clear the diagnostic log for a server.
pub(crate) fn clear_mcp_logs(state: State<'_, AppState>, id: String) {
    crate::util::lock_recover(&state.mcp_logs).remove(&id);
}



/// Test connectivity to an MCP server.
/// Returns Ok(message) on success or Err(message) on failure.
///
/// NOTE: for stdio this is config validation — the command must be non-empty
/// and resolvable in PATH, which are exactly the two cases
/// `spawn_stdio_process` refuses before spawning, so the test and the real
/// start can never disagree. No process is spawned here. For SSE/HTTP it pings
/// the URL and runs a real `initialize` handshake.
///
/// `quiet` skips the diagnostic log: the panel's automatic validity check runs
/// on every roster change, and its "Test started / Test passed" pairs would
/// bury the server's own stderr in the one log that exists to show it.
pub(crate) async fn test_mcp_server(
    state: State<'_, AppState>,
    server: McpServer,
    quiet: bool,
) -> Result<String, String> {
    // Guard: only enabled servers can be tested
    if !server.enabled {
        return Err("请先启用该服务器".to_string());
    }

    if !quiet {
        append_mcp_log(
            &state,
            &server.id,
            McpLogLevel::Info,
            format!("Test started: {}", summarise_server_for_log(&server)),
        );
    }

    let result = match server.transport {
        McpTransport::Stdio => test_stdio_config(&server),
        McpTransport::Sse | McpTransport::Http | McpTransport::StreamHttp => {
            test_http_mcp_server(&server).await
        }
    };

    if !quiet {
        match &result {
            Ok(msg) => append_mcp_log(
                &state,
                &server.id,
                McpLogLevel::Info,
                format!("Test passed: {msg}"),
            ),
            Err(err) => append_mcp_log(
                &state,
                &server.id,
                McpLogLevel::Error,
                format!("Test failed: {err}"),
            ),
        }
    }
    result
}

/// Pure config validation for stdio servers — no process spawn.
///
/// The command must be resolvable in PATH: `spawn_stdio_process` refuses a
/// missing one right before spawning, so calling that config "valid" here
/// would be a promise the next start breaks — and the panel now colours its
/// test icon from this verdict without anybody clicking.
fn test_stdio_config(server: &McpServer) -> Result<String, String> {
    let command = server.command.trim();
    if command.is_empty() {
        return Err("Command is empty".to_string());
    }
    if !command_exists(command) {
        return Err(format!(
            "Command not found in PATH: {command}. Make sure it is installed."
        ));
    }

    Ok("Configuration valid".to_string())
}

/// Check if a command exists in PATH (cross-platform, no spawn).
pub(crate) fn command_exists(cmd: &str) -> bool {
    use std::path::Path;

    // If it's an absolute path, check directly
    let path = Path::new(cmd);
    if path.is_absolute() {
        return path.exists();
    }

    // On Unix the stdio child is actually launched through the user's login
    // shell (`build_stdio_cmd_inner`), which sources the init files and
    // therefore resolves Homebrew / nvm / rustup / pyenv binaries that are
    // NOT on this GUI process's own PATH (a Dock-launched app only inherits
    // `/usr/bin:/bin:...`). Check through the same shell so the pre-flight
    // verdict matches what the spawn will actually do — otherwise `npx` is
    // rejected right before a launch that would have succeeded.
    #[cfg(unix)]
    {
        if command_exists_via_login_shell(cmd) {
            return true;
        }
    }

    // Search PATH entries
    if let Ok(path_var) = std::env::var("PATH") {
        let separator = if cfg!(windows) { ';' } else { ':' };
        for dir in path_var.split(separator) {
            let candidate = Path::new(dir).join(cmd);
            if candidate.exists() {
                return true;
            }
            // On Windows also check with .exe extension
            if cfg!(windows) {
                let with_exe = Path::new(dir).join(format!("{cmd}.exe"));
                if with_exe.exists() {
                    return true;
                }
                let with_cmd = Path::new(dir).join(format!("{cmd}.cmd"));
                if with_cmd.exists() {
                    return true;
                }
                let with_bat = Path::new(dir).join(format!("{cmd}.bat"));
                if with_bat.exists() {
                    return true;
                }
            }
        }
    }
    false
}

/// Resolve a bare command name the way `build_stdio_cmd_inner` will launch
/// it: through the user's login shell (`$SHELL -l -c`), sourcing `.zshrc` /
/// `.bashrc` exactly like the real spawn does. Returns `false` for an empty
/// name or when the shell probe itself fails (the caller then falls back to
/// the plain PATH scan).
#[cfg(unix)]
fn command_exists_via_login_shell(cmd: &str) -> bool {
    let cmd = cmd.trim();
    if cmd.is_empty() || cmd.contains('/') {
        return false;
    }

    let shell = std::env::var("SHELL").unwrap_or_else(|_| {
        #[cfg(target_os = "macos")]
        {
            "/bin/zsh".to_string()
        }
        #[cfg(not(target_os = "macos"))]
        {
            "/bin/sh".to_string()
        }
    });
    let shell_name = std::path::Path::new(&shell)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("sh");
    let source_rc = match shell_name {
        "zsh" => "[ -r ~/.zshrc ] && source ~/.zshrc; ",
        "bash" => "[ -r ~/.bashrc ] && source ~/.bashrc; ",
        _ => "",
    };
    let probe = format!("{source_rc}command -v -- {cmd} >/dev/null 2>&1");

    std::process::Command::new(&shell)
        .args(["-l", "-c", &probe])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

/// Test HTTP-based MCP servers by sending a real `initialize` request.
/// This validates the full MCP handshake without spawning any process.
async fn test_http_mcp_server(server: &McpServer) -> Result<String, String> {
    use tokio::time::{timeout, Duration};

    let url = server.url.trim();
    if url.is_empty() {
        return Err("URL is empty".to_string());
    }

    match server.transport {
        McpTransport::StreamHttp => {
            // Streamable HTTP: POST initialize with session handling
            let mut session = StreamHttpSession::new(server)?;
            let name = timeout(Duration::from_secs(30), session.initialize())
                .await
                .map_err(|_| "Initialize timed out after 30s".to_string())??;
            Ok(format!("Connected successfully (server: {name})"))
        }
        McpTransport::Http => {
            // Plain HTTP JSON-RPC: POST initialize
            let resp = http_post_jsonrpc(server, &init_request_json()).await?;
            if let Some(err) = resp.get("error") {
                return Err(format!("MCP initialize error: {err}"));
            }
            let name = server_name_from_init(&resp);
            Ok(format!("Connected successfully (server: {name})"))
        }
        McpTransport::Sse => {
            // SSE: open stream, get endpoint, POST initialize
            let mut session = SseSession::connect(server).await?;
            let init_result = session.post_json(&init_request_json()).await.and_then(|_| {
                // Read response with timeout
                let read_fut = session.read_response(1);
                tokio::runtime::Handle::current().block_on(timeout(Duration::from_secs(30), read_fut))
                    .map_err(|_| "Initialize timed out after 30s".to_string())
                    .and_then(|r| r)
            })?;
            if let Some(err) = init_result.get("error") {
                return Err(format!("MCP initialize error: {err}"));
            }
            let name = server_name_from_init(&init_result);
            Ok(format!("Connected successfully (server: {name})"))
        }
        _ => Err("unsupported transport".to_string()),
    }
}

// ─── LLM integration helpers ──────────────────────────────────────────────────

/// Sanitize a string so it can be used as part of an OpenAI function name.
/// Allowed chars: ASCII letters, digits, underscores — `is_alphanumeric` would
/// keep CJK and the provider rejects the whole payload for it.
pub fn sanitize_fn_name(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Build the command for a stdio MCP server, rooted at the active workspace.
///
/// MCP servers are workspace-scoped: a child started from the app's launch
/// directory would resolve relative paths (and report them to the model)
/// against the wrong tree, so `current_dir` is always the workspace.
/// `current_dir` alone leaves the inherited `PWD` stale — CLIs that derive
/// their project root from `PWD` would still see the old directory — so the
/// two are kept in sync (same rule as `agents/cli.rs`).
fn build_stdio_cmd(
    server: &McpServer,
    pipe_stderr: bool,
    workspace_dir: &Path,
) -> tokio::process::Command {
    let mut cmd = build_stdio_cmd_inner(server, pipe_stderr);
    cmd.current_dir(workspace_dir);
    cmd.env("PWD", workspace_dir);
    #[cfg(unix)]
    {
        // Own process group, so app exit / stop can kill the whole tree.
        cmd.process_group(0);
    }
    cmd
}

/// Build a `tokio::process::Command` for a stdio MCP server.
///
/// On Windows, Tauri apps may not inherit the full system PATH, making
/// commands like `npx` or `uvx` fail with "program not found".
/// The fix is to route through `cmd.exe /C` so the shell resolves PATH.
/// On Unix, we wrap through a shell for the same reason.  We detect the
/// user's login shell (`$SHELL`) and run with `-l -c` so that shell init
/// files (`.profile`, `.bashrc`, `.zshrc`, etc.) are sourced, picking up
/// PATH modifications from nvm, Homebrew, rustup, pyenv, etc.  GUI apps
/// (or any non-terminal-launched process) don't inherit the full PATH of
/// an interactive shell, so wrapping through a login shell is the only
/// portable way to make commands like `npx` work.
///
/// `pipe_stderr` controls whether stderr is captured. Diagnostic paths
/// (test, stdio_init used by the LLM) pipe stderr so it can be drained
/// asynchronously and surfaced in the server's log buffer. Callers that
/// don't read stderr (i.e. would block on a noisy server) should pass
/// `false` and let stderr go to `/dev/null`.
fn build_stdio_cmd_inner(server: &McpServer, pipe_stderr: bool) -> tokio::process::Command {

    use std::process::Stdio;

    



    let stderr_cfg = if pipe_stderr {
        Stdio::piped()
    } else {
        Stdio::null()
    };

    #[cfg(windows)]
    {
        use std::path::Path;
        // 提取文件名，例如 "python.exe" -> "python"
        let cmd_path = Path::new(server.command.trim());
        let file_stem = cmd_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(server.command.trim())
            .to_lowercase();
        let is_absolute =
            cmd_path.is_absolute() || server.command.contains('\\') || server.command.contains('/');

        // 判断是否是脚本命令（通常需要 Shell 才能运行）
        let is_batch_script = cmd_path
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.eq_ignore_ascii_case("cmd") || s.eq_ignore_ascii_case("bat"))
            .unwrap_or(false);

        // 这些通常是 .cmd 封装（在 Windows 上），需要 Shell 帮忙解析 PATH 或执行
        let is_shell_dependent_tool = matches!(
            file_stem.as_str(),
            "npx" | "npm" | "pnpm" | "yarn" | "uvx" | "ux" | "conda"
        );

        let needs_shell_wrap = (!is_absolute && is_shell_dependent_tool) || is_batch_script;

        if needs_shell_wrap {
            // ==========================================
            // 进入 PowerShell 包装逻辑 (保留你原本的代码)
            // ==========================================
            let mut args_str = shell_escape_powershell(&server.command);
            for arg in &server.args {
                args_str.push(' ');
                args_str.push_str(&shell_escape_powershell(arg));
            }
            let wrapped = format!(
                "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; [Console]::InputEncoding = [System.Text.Encoding]::UTF8; & {args_str}"
            );
            let mut cmd = tokio::process::Command::new("powershell.exe");
            cmd.args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                &wrapped,
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(stderr_cfg);
            for (k, v) in &server.env {
                cmd.env(k, v);
            }
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
            return cmd;
        }
    }

    #[cfg(unix)]
    {
        let is_absolute = server.command.starts_with('/');
        if !is_absolute {
            let mut shell_cmd = server.command.clone();
            for arg in &server.args {
                shell_cmd.push(' ');
                shell_cmd.push_str(&shell_quote_unix(arg));
            }

            // Use the user's login shell (`$SHELL`) with `-l -c` so that
            // shell init files (`.profile`, `.bashrc`, `.zshrc`) are
            // sourced.  GUI apps don't inherit the full PATH from the
            // interactive shell, so wrapping through a login shell is the
            // only portable way to make commands like `npx` work.
            // `.zshrc` / `.bashrc` are normally NOT sourced by login
            // shells (only interactive ones), so we also source them
            // explicitly when the shell is zsh or bash.
            let shell = std::env::var("SHELL").unwrap_or_else(|_| {
                #[cfg(target_os = "macos")]
                {
                    "/bin/zsh".to_string()
                }
                #[cfg(not(target_os = "macos"))]
                {
                    "/bin/sh".to_string()
                }
            });
            let shell_name = std::path::Path::new(&shell)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("sh");
            let source_rc = match shell_name {
                "zsh" => "[ -r ~/.zshrc ] && source ~/.zshrc; ",
                "bash" => "[ -r ~/.bashrc ] && source ~/.bashrc; ",
                _ => "",
            };
            let full_cmd = format!("{}{}", source_rc, shell_cmd);
            let mut cmd = tokio::process::Command::new(&shell);
            cmd.args(["-l", "-c", &full_cmd])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(stderr_cfg);
            for (k, v) in &server.env {
                cmd.env(k, v);
            }
            return cmd;
        }
    }

    let mut cmd = tokio::process::Command::new(&server.command);
    cmd.args(&server.args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(stderr_cfg);
    for (k, v) in &server.env {
        cmd.env(k, v);
    }
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Spawn a background task that drains `stderr` from a child process and
/// appends each line to the server's diagnostic log. Returns immediately.
/// Exits naturally when the child closes stderr (typically on process exit).
fn spawn_stderr_drain<R: tokio::io::AsyncRead + Unpin + Send + 'static>(
    state: std::sync::Arc<std::sync::Mutex<HashMap<String, VecDeque<McpLogEntry>>>>,
    id: String,
    name: String,
    prefix: String,
    stderr: R,
) {
    use tokio::io::BufReader;
    tokio::spawn(async move {
        let mut reader = BufReader::new(stderr);
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line).await {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let trimmed = line.trim_end();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let mut map = crate::util::lock_recover(&state);
                    let buf = map
                        .entry(id.clone())
                        .or_insert_with(|| VecDeque::with_capacity(MAX_MCP_LOG_ENTRIES));
                    if buf.len() >= MAX_MCP_LOG_ENTRIES {
                        buf.pop_front();
                    }
                    buf.push_back(McpLogEntry {
                        ts: crate::util::now_ms_u64(),
                        level: McpLogLevel::Warn,
                        message: format!("{prefix}[{name} stderr] {trimmed}"),
                    });
                }
            }
        }
    });
}

#[cfg(windows)]
fn shell_escape_powershell(s: &str) -> String {
    if s.is_empty() {
        return "''".to_string();
    }
    let needs_quotes = s.contains(' ')
        || s.contains('"')
        || s.contains('\t')
        || s.contains('&')
        || s.contains('|')
        || s.contains(';')
        || s.contains('>')
        || s.contains('<')
        || s.contains('$')
        || s.contains('`')
        || s.contains('(')
        || s.contains(')');
    if needs_quotes {
        let escaped = s.replace('\'', "''");
        format!("'{}'", escaped)
    } else {
        s.to_string()
    }
}

#[cfg(unix)]
fn shell_quote_unix(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

// ── stdio JSON-RPC helpers ──────────────────────────────────────────────────

async fn stdio_write_json(
    stdin: &mut tokio::process::ChildStdin,
    value: &serde_json::Value,
) -> Result<(), String> {
    use tokio::io::AsyncWriteExt;
    let line = format!("{}\n", value);
    stdin
        .write_all(line.as_bytes())
        .await
        .map_err(|e| format!("stdin write: {e}"))
}

/// Timeout for a single JSON-RPC round trip on the shared stdio pool. A
/// background task does not use this pool (see `invoke_mcp_tool_isolated`), so
/// this stays short: a stuck server must not block the chat.
const STDIO_REQUEST_TIMEOUT_SECS: u64 = 10;

/// Read lines from stdout until we get a JSON object whose `id` matches `expected_id`.
/// Notifications (messages without an `id` field, or with `method`) are skipped.
async fn stdio_read_response(
    reader: &mut tokio::io::BufReader<tokio::process::ChildStdout>,
    expected_id: u64,
    timeout: std::time::Duration,
) -> Result<serde_json::Value, String> {
    use tokio::time::timeout as with_timeout;

    with_timeout(timeout, async {
        let mut line = String::new();
        loop {
            line.clear();
            reader
                .read_line(&mut line)
                .await
                .map_err(|e| format!("stdout read: {e}"))?;
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(parsed) = serde_json::from_str::<serde_json::Value>(trimmed) else {
                continue;
            };
            // Skip notifications (they have "method" but no matching id)
            if parsed.get("method").is_some() {
                continue;
            }
            if parsed["id"].as_u64() == Some(expected_id) {
                return Ok(parsed);
            }
        }
    })
    .await
    .map_err(|_| "MCP stdio timeout".to_string())?
}

/// Spawn an MCP stdio process and run `initialize` + `notifications/initialized`.
/// Returns (child, stdin, stdout_reader) ready for further RPC calls.
///
/// `on_stderr` is invoked once the child is spawned so the caller can move
/// `stderr` into a background drainer (logging each line to the per-server
/// diagnostic buffer). Pass `|_| {}` if you don't want stderr captured.
async fn stdio_init(
    server: &McpServer,
    workspace_dir: &Path,
    on_stderr: impl FnOnce(tokio::process::ChildStderr) + Send,
) -> Result<
    (
        tokio::process::Child,
        tokio::process::ChildStdin,
        tokio::io::BufReader<tokio::process::ChildStdout>,
        process_guard::TrackedProcess,
    ),
    String,
> {
    let mut cmd = build_stdio_cmd(server, true, workspace_dir);
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to start process: {e}"))?;
    let tracked = process_guard::track_child(&child, format!("mcp stdio '{}'", server.name));

    if let Some(stderr) = child.stderr.take() {
        on_stderr(stderr);
    }
    let mut stdin = match child.stdin.take() {
        Some(stdin) => stdin,
        None => {
            process_guard::kill_process_tree(tracked.pid());
            return Err("no stdin".to_string());
        }
    };
    let stdout = match child.stdout.take() {
        Some(stdout) => stdout,
        None => {
            process_guard::kill_process_tree(tracked.pid());
            return Err("no stdout".to_string());
        }
    };
    let mut reader = tokio::io::BufReader::new(stdout);

    let handshake: Result<(), String> = async {
        // initialize
        let init_req = serde_json::json!({
            "jsonrpc": "2.0",
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-03-26",
                "capabilities": {},
                "clientInfo": { "name": "rabbit-chat-studio", "version": "0.1.0" }
            },
            "id": 1
        });
        stdio_write_json(&mut stdin, &init_req).await?;
        stdio_read_response(
            &mut reader,
            1,
            std::time::Duration::from_secs(STDIO_REQUEST_TIMEOUT_SECS),
        )
        .await?;

        // send initialized notification (no response expected)
        let notif = serde_json::json!({
            "jsonrpc": "2.0",
            "method": "notifications/initialized",
            "params": {}
        });
        stdio_write_json(&mut stdin, &notif).await?;
        Ok(())
    }
    .await;

    if let Err(err) = handshake {
        // A process that never completed the handshake must not linger.
        process_guard::kill_process_tree(tracked.pid());
        return Err(err);
    }

    Ok((child, stdin, reader, tracked))
}

// ── SSE transport (HTTP + Server-Sent Events) ───────────────────────────────
//
// MCP's SSE transport is NOT a plain "POST JSON-RPC to the URL" protocol.
// Per the spec (and the Python SDK reference implementation):
//   1. The client opens a long-lived GET to the SSE endpoint with
//      `Accept: text/event-stream`.
//   2. The server immediately pushes an `endpoint` event whose data is the
//      URL the client must POST JSON-RPC messages to — usually a relative
//      path carrying a session id, e.g. `/messages/?session_id=abc123`.
//   3. The client POSTs each JSON-RPC request to that endpoint.
//   4. Responses (and server notifications) come back as `message` events
//      on the SSE stream opened in step 1.

/// Timeouts for the SSE handshake / request-response round trips (seconds).
const SSE_CONNECT_TIMEOUT_SECS: u64 = 30;
const SSE_RESPONSE_TIMEOUT_SECS: u64 = 60;

struct SseFrame {
    event: String,
    data: String,
}

/// An established SSE session with an MCP server.
struct SseSession {
    /// Absolute URL to POST JSON-RPC messages to (from the `endpoint` event).
    endpoint: String,
    auth_token: String,
    client: reqwest::Client,
    /// The long-lived GET response; its body is the event stream.
    response: reqwest::Response,
    /// Byte buffer for incremental SSE frame parsing.
    buf: Vec<u8>,
}

impl SseSession {
    /// Open the SSE stream and wait for the server's `endpoint` event.
    async fn connect(server: &McpServer) -> Result<Self, String> {
        use tokio::time::{timeout, Duration};

        let url = server.url.trim();
        // One cached client per process: the stream needs exactly this policy
        // (connect timeout, no per-read or total deadline), and the plain
        // JSON-RPC POST below is otherwise a fresh TLS handshake per tool call.
        let client = crate::http::build_mcp_client()?;

        let mut req = client
            .get(url)
            .header("Accept", "text/event-stream")
            .header("Cache-Control", "no-cache");
        if !server.auth_token.is_empty() {
            req = req.header("Authorization", format!("Bearer {}", server.auth_token));
        }
        let response = req
            .send()
            .await
            .map_err(|e| format!("SSE connect failed: {e}"))?;
        let status = response.status();
        if !status.is_success() {
            return Err(format!("SSE connect failed: HTTP {status}"));
        }

        let mut session = Self {
            endpoint: String::new(),
            auth_token: server.auth_token.clone(),
            client,
            response,
            buf: Vec::new(),
        };
        let raw_endpoint = timeout(
            Duration::from_secs(SSE_CONNECT_TIMEOUT_SECS),
            session.wait_for_endpoint(),
        )
        .await
        .map_err(|_| "Timed out waiting for the SSE endpoint event".to_string())??;
        session.endpoint = resolve_endpoint(url, &raw_endpoint);
        Ok(session)
    }

    /// Read frames until the `endpoint` event arrives; return its data.
    async fn wait_for_endpoint(&mut self) -> Result<String, String> {
        loop {
            let Some(frame) = self.next_frame().await? else {
                return Err("SSE stream closed before the endpoint event".to_string());
            };
            if frame.event == "endpoint" {
                return Ok(frame.data);
            }
            // Other events before `endpoint` are unexpected — keep reading.
        }
    }

    /// Read one complete SSE frame (`event:` + `data:` lines) from the
    /// stream. Returns `None` on EOF. Comment/keep-alive frames are skipped.
    async fn next_frame(&mut self) -> Result<Option<SseFrame>, String> {
        loop {
            if let Some((frame_end, sep_len)) = find_sse_frame(&self.buf) {
                let raw: Vec<u8> = self.buf.drain(..frame_end + sep_len).collect();
                if let Some(frame) = parse_sse_frame(&raw[..frame_end]) {
                    return Ok(Some(frame));
                }
                continue; // empty frame (keep-alive comment) — read the next one
            }
            let Some(chunk) = self
                .response
                .chunk()
                .await
                .map_err(|e| format!("SSE stream read: {e}"))?
            else {
                return Ok(None); // EOF
            };
            self.buf.extend_from_slice(&chunk);
        }
    }

    /// POST a JSON-RPC message to the session endpoint. The HTTP response is
    /// just an acknowledgement (often 202 with an empty body) — the actual
    /// JSON-RPC response arrives on the SSE stream.
    async fn post_json(&self, body: &serde_json::Value) -> Result<(), String> {
        use tokio::time::{timeout, Duration};

        let mut req = self.client.post(&self.endpoint).json(body);
        if !self.auth_token.is_empty() {
            req = req.header("Authorization", format!("Bearer {}", self.auth_token));
        }
        let resp = timeout(Duration::from_secs(30), req.send())
            .await
            .map_err(|_| format!("POST {} timed out", self.endpoint))?
            .map_err(|e| format!("POST {}: {e}", self.endpoint))?;
        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            let preview: String = text.chars().take(200).collect();
            return Err(format!(
                "POST {} returned HTTP {status}: {preview}",
                self.endpoint
            ));
        }
        Ok(())
    }

    /// Read `message` events from the stream until the JSON-RPC response
    /// with `expected_id` arrives. Server notifications are skipped.
    async fn read_response(&mut self, expected_id: u64) -> Result<serde_json::Value, String> {
        use tokio::time::{timeout, Duration};

        timeout(
            Duration::from_secs(SSE_RESPONSE_TIMEOUT_SECS),
            read_jsonrpc_from_sse_stream(&mut self.response, &mut self.buf, expected_id),
        )
        .await
        .map_err(|_| {
            format!(
                "Timed out after {SSE_RESPONSE_TIMEOUT_SECS}s waiting for the JSON-RPC response"
            )
        })?
    }
}

/// Find the end of the first complete SSE frame in `buf`.
/// Returns `(frame_end, separator_len)`: the frame body is `buf[..frame_end]`
/// and the blank-line separator is `buf[frame_end..frame_end + separator_len]`.
fn find_sse_frame(buf: &[u8]) -> Option<(usize, usize)> {
    let n = buf.len();
    for i in 0..n {
        match buf[i] {
            b'\n' if i + 1 < n && buf[i + 1] == b'\n' => return Some((i, 2)),
            b'\r'
                if i + 3 < n
                    && buf[i + 1] == b'\n'
                    && buf[i + 2] == b'\r'
                    && buf[i + 3] == b'\n' =>
            {
                return Some((i, 4))
            }
            b'\r' if i + 1 < n && buf[i + 1] == b'\r' => return Some((i, 2)),
            _ => {}
        }
    }
    None
}

/// Parse an SSE frame body into its `event` name and joined `data` payload.
fn parse_sse_frame(raw: &[u8]) -> Option<SseFrame> {
    let text = String::from_utf8_lossy(raw);
    let mut event = String::new();
    let mut data_lines: Vec<String> = Vec::new();
    for line in text.split('\n') {
        let line = line.trim_end_matches('\r');
        if line.is_empty() || line.starts_with(':') {
            continue; // blank line or comment/keep-alive
        }
        if let Some(v) = line.strip_prefix("event:") {
            event = v.trim().to_string();
        } else if let Some(v) = line.strip_prefix("data:") {
            data_lines.push(v.strip_prefix(' ').unwrap_or(v).to_string());
        }
        // Other fields (id:, retry:) are irrelevant here.
    }
    if event.is_empty() && data_lines.is_empty() {
        return None;
    }
    Some(SseFrame {
        event,
        data: data_lines.join("\n"),
    })
}

/// Resolve the `endpoint` event data against the base SSE URL. Servers
/// usually send a relative path like `/messages/?session_id=abc`.
fn resolve_endpoint(base_url: &str, endpoint: &str) -> String {
    if endpoint.starts_with("http://") || endpoint.starts_with("https://") {
        return endpoint.to_string();
    }
    let Some(idx) = base_url.find("://") else {
        return endpoint.to_string();
    };
    let after = &base_url[idx + 3..];
    let host_end = after.find('/').unwrap_or(after.len());
    let origin = &base_url[..idx + 3 + host_end];
    if endpoint.starts_with('/') {
        format!("{origin}{endpoint}")
    } else {
        format!("{origin}/{endpoint}")
    }
}

// ── HTTP transports (plain JSON-RPC + Streamable HTTP) ──────────────────────

/// Overall timeout for one HTTP JSON-RPC round trip (seconds).
const HTTP_RESPONSE_TIMEOUT_SECS: u64 = 60;

/// Canonical `initialize` request used by every transport handshake.
fn init_request_json() -> serde_json::Value {
    serde_json::json!({
        "jsonrpc": "2.0",
        "method": "initialize",
        "params": {
            "protocolVersion": "2025-03-26",
            "capabilities": {},
            "clientInfo": { "name": "rabbit-chat-studio", "version": "0.1.0" }
        },
        "id": 1
    })
}

/// Extract the server name from an `initialize` response.
fn server_name_from_init(resp: &serde_json::Value) -> String {
    resp["result"]["serverInfo"]["name"]
        .as_str()
        .unwrap_or("unknown")
        .to_string()
}

/// Read JSON-RPC messages from an SSE byte stream until the one with
/// `expected_id` arrives. Notifications and non-JSON frames are skipped.
/// Shared by the SSE session and the streamable-HTTP transport.
async fn read_jsonrpc_from_sse_stream(
    response: &mut reqwest::Response,
    buf: &mut Vec<u8>,
    expected_id: u64,
) -> Result<serde_json::Value, String> {
    loop {
        if let Some((frame_end, sep_len)) = find_sse_frame(buf) {
            let raw: Vec<u8> = buf.drain(..frame_end + sep_len).collect();
            if let Some(frame) = parse_sse_frame(&raw[..frame_end]) {
                if !frame.event.is_empty() && frame.event != "message" {
                    continue; // ignore other event types
                }
                if frame.data.trim().is_empty() {
                    continue;
                }
                let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&frame.data) else {
                    continue; // not JSON — skip
                };
                // Skip notifications (they have "method" but no id).
                if parsed.get("method").is_some() && parsed.get("id").is_none() {
                    continue;
                }
                if parsed["id"].as_u64() == Some(expected_id) {
                    return Ok(parsed);
                }
            }
            continue;
        }
        let Some(chunk) = response
            .chunk()
            .await
            .map_err(|e| format!("SSE stream read: {e}"))?
        else {
            return Err("SSE stream closed before the response arrived".to_string());
        };
        buf.extend_from_slice(&chunk);
    }
}

/// Extract a JSON-RPC response from an HTTP response whose body is either
/// plain JSON (`application/json`) or an SSE stream (`text/event-stream`).
/// Used by the streamable-HTTP transport.
async fn read_jsonrpc_response_from_http(
    resp: reqwest::Response,
    expected_id: u64,
) -> Result<serde_json::Value, String> {
    let content_type = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_lowercase();
    if content_type.contains("text/event-stream") {
        let mut buf: Vec<u8> = Vec::new();
        let mut resp = resp;
        read_jsonrpc_from_sse_stream(&mut resp, &mut buf, expected_id).await
    } else {
        resp.json()
            .await
            .map_err(|e| format!("Response parse: {e}"))
    }
}

/// Plain HTTP JSON-RPC transport: POST the JSON-RPC message straight to the
/// URL and parse the JSON response. No handshake, no session state.
async fn http_post_jsonrpc(
    server: &McpServer,
    body: &serde_json::Value,
) -> Result<serde_json::Value, String> {
    use tokio::time::{timeout, Duration};

    let client = crate::http::build_mcp_client()?;
    let mut req = client
        .post(server.url.trim())
        .header("Accept", "application/json")
        .json(body);
    if !server.auth_token.is_empty() {
        req = req.header("Authorization", format!("Bearer {}", server.auth_token));
    }
    let resp = timeout(Duration::from_secs(HTTP_RESPONSE_TIMEOUT_SECS), req.send())
        .await
        .map_err(|_| "HTTP request timed out".to_string())?
        .map_err(|e| format!("HTTP error: {e}"))?;
    let status = resp.status();
    if !status.is_success() {
        let text = resp.text().await.unwrap_or_default();
        let preview: String = text.chars().take(200).collect();
        return Err(format!("Server returned HTTP {status}: {preview}"));
    }
    resp.json()
        .await
        .map_err(|e| format!("Response parse: {e}"))
}

/// MCP "Streamable HTTP" transport (protocol version 2025-03-26).
///
/// Every JSON-RPC message is POSTed to the single endpoint with
/// `Accept: application/json, text/event-stream`. The server answers either
/// with a JSON body or by streaming the response as SSE. The `initialize`
/// response carries a `Mcp-Session-Id` header that must be echoed back on
/// all subsequent requests.
struct StreamHttpSession {
    url: String,
    auth_token: String,
    session_id: Option<String>,
    client: reqwest::Client,
}

impl StreamHttpSession {
    fn new(server: &McpServer) -> Result<Self, String> {
        let client = crate::http::build_mcp_client()?;
        Ok(Self {
            url: server.url.trim().to_string(),
            auth_token: server.auth_token.clone(),
            session_id: None,
            client,
        })
    }

    fn post_builder(&self, body: &serde_json::Value) -> reqwest::RequestBuilder {
        let mut req = self
            .client
            .post(&self.url)
            .header("Accept", "application/json, text/event-stream")
            .header("Mcp-Protocol-Version", "2025-03-26")
            .json(body);
        if !self.auth_token.is_empty() {
            req = req.header("Authorization", format!("Bearer {}", self.auth_token));
        }
        if let Some(sid) = &self.session_id {
            req = req.header("Mcp-Session-Id", sid);
        }
        req
    }

    /// POST a JSON-RPC request and return its response (JSON body or SSE
    /// stream). Captures the `Mcp-Session-Id` header if the server sends one.
    async fn request(
        &mut self,
        body: &serde_json::Value,
        expected_id: u64,
    ) -> Result<serde_json::Value, String> {
        use tokio::time::{timeout, Duration};

        let resp = timeout(
            Duration::from_secs(HTTP_RESPONSE_TIMEOUT_SECS),
            self.post_builder(body).send(),
        )
        .await
        .map_err(|_| format!("POST {} timed out", self.url))?
        .map_err(|e| format!("POST {}: {e}", self.url))?;
        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            let preview: String = text.chars().take(200).collect();
            return Err(format!(
                "POST {} returned HTTP {status}: {preview}",
                self.url
            ));
        }
        if self.session_id.is_none() {
            if let Some(sid) = resp
                .headers()
                .get("mcp-session-id")
                .and_then(|v| v.to_str().ok())
            {
                self.session_id = Some(sid.to_string());
            }
        }
        timeout(
            Duration::from_secs(HTTP_RESPONSE_TIMEOUT_SECS),
            read_jsonrpc_response_from_http(resp, expected_id),
        )
        .await
        .map_err(|_| "Timed out waiting for the JSON-RPC response".to_string())?
    }

    /// POST a notification (no response body expected; 202 Accepted).
    async fn notify(&self, body: &serde_json::Value) -> Result<(), String> {
        use tokio::time::{timeout, Duration};

        let resp = timeout(
            Duration::from_secs(HTTP_RESPONSE_TIMEOUT_SECS),
            self.post_builder(body).send(),
        )
        .await
        .map_err(|_| format!("POST {} timed out", self.url))?
        .map_err(|e| format!("POST {}: {e}", self.url))?;
        let status = resp.status();
        if !status.is_success() {
            return Err(format!("POST {} returned HTTP {status}", self.url));
        }
        Ok(())
    }

    /// Run `initialize` + `notifications/initialized`; returns the server name.
    async fn initialize(&mut self) -> Result<String, String> {
        let resp = self.request(&init_request_json(), 1).await?;
        if let Some(err) = resp.get("error") {
            return Err(format!("MCP initialize error: {err}"));
        }
        let name = server_name_from_init(&resp);
        let notif = serde_json::json!({
            "jsonrpc": "2.0",
            "method": "notifications/initialized",
            "params": {}
        });
        self.notify(&notif).await?;
        Ok(name)
    }
}

// ── Public functions used by llm_complete ───────────────────────────────────

/// Get the list of tools from an MCP server, in OpenAI /chat/completions tool format.
pub async fn get_server_tools(
    state: &AppState,
    server: &McpServer,
) -> Result<Vec<serde_json::Value>, String> {
    append_mcp_log(
        state,
        &server.id,
        McpLogLevel::Info,
        "LLM requested tools/list".to_string(),
    );
    let result = match server.transport {
        McpTransport::Stdio => {
            let mut pool = state.mcp_children.lock().await;
            get_tools_stdio_in(state, &mut pool, server, None).await
        }
        McpTransport::Sse => get_tools_sse(server).await,
        McpTransport::Http => get_tools_http(server).await,
        McpTransport::StreamHttp => get_tools_stream_http(server).await,
    };
    log_tools_list_result(state, server, &result, None);
    result
}

/// `get_server_tools` through a private pool (a chat turn's base or an `llm`
/// sub-agent task): stdio servers use the owner's own processes, so the
/// panel's warmup pool and other turns are never shared.
pub async fn get_server_tools_in(
    state: &AppState,
    session: &mut McpSession,
    server: &McpServer,
    owner: &str,
) -> Result<Vec<serde_json::Value>, String> {
    let prefix = format!("[{owner}] ");
    append_mcp_log(
        state,
        &server.id,
        McpLogLevel::Info,
        format!("{prefix}Requested tools/list"),
    );
    let result = match server.transport {
        McpTransport::Stdio => {
            get_tools_stdio_in(state, &mut session.children, server, Some(owner)).await
        }
        McpTransport::Sse => get_tools_sse(server).await,
        McpTransport::Http => get_tools_http(server).await,
        McpTransport::StreamHttp => get_tools_stream_http(server).await,
    };
    log_tools_list_result(state, server, &result, Some(owner));
    result
}

fn log_tools_list_result(
    state: &AppState,
    server: &McpServer,
    result: &Result<Vec<serde_json::Value>, String>,
    owner: Option<&str>,
) {
    let prefix = owner_prefix(owner);
    match result {
        Ok(tools) => append_mcp_log(
            state,
            &server.id,
            McpLogLevel::Info,
            format!("{prefix}tools/list returned {} tools", tools.len()),
        ),
        Err(err) => append_mcp_log(
            state,
            &server.id,
            McpLogLevel::Error,
            format!("{prefix}tools/list failed: {err}"),
        ),
    }
}

async fn get_tools_stdio_in(
    state: &AppState,
    pool: &mut HashMap<String, StdioProcessHandle>,
    server: &McpServer,
    owner: Option<&str>,
) -> Result<Vec<serde_json::Value>, String> {
    // Ensure the persistent process is running
    ensure_stdio_process_in(state, pool, server, owner).await;

    let resp = stdio_request_in(pool, &server.id, "tools/list", serde_json::json!({})).await?;

    if let Some(err) = resp.get("error") {
        return Err(format!("MCP tools/list error: {err}"));
    }
    let tools = resp["result"]["tools"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    Ok(convert_mcp_tools(tools))
}

async fn get_tools_sse(server: &McpServer) -> Result<Vec<serde_json::Value>, String> {
    // Open the SSE stream, get the message endpoint from the `endpoint`
    // event, POST tools/list there and read the response from the stream.
    let mut session = SseSession::connect(server).await?;

    let req_body = serde_json::json!({
        "jsonrpc": "2.0",
        "method": "tools/list",
        "params": {},
        "id": 1
    });
    session.post_json(&req_body).await?;
    let resp = session.read_response(1).await?;

    if let Some(err) = resp.get("error") {
        return Err(format!("MCP tools/list error: {err}"));
    }
    let tools = resp["result"]["tools"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    Ok(convert_mcp_tools(tools))
}

async fn get_tools_http(server: &McpServer) -> Result<Vec<serde_json::Value>, String> {
    // Plain HTTP JSON-RPC: POST tools/list directly, read the JSON response.
    let resp = http_post_jsonrpc(
        server,
        &serde_json::json!({
            "jsonrpc": "2.0",
            "method": "tools/list",
            "params": {},
            "id": 1
        }),
    )
    .await?;
    if let Some(err) = resp.get("error") {
        return Err(format!("MCP tools/list error: {err}"));
    }
    let tools = resp["result"]["tools"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    Ok(convert_mcp_tools(tools))
}

async fn get_tools_stream_http(server: &McpServer) -> Result<Vec<serde_json::Value>, String> {
    // Streamable HTTP: initialize handshake first, then tools/list with the
    // session id. The response may be a JSON body or an SSE stream.
    let mut session = StreamHttpSession::new(server)?;
    session.initialize().await?;

    let resp = session
        .request(
            &serde_json::json!({
                "jsonrpc": "2.0",
                "method": "tools/list",
                "params": {},
                "id": 2
            }),
            2,
        )
        .await?;
    if let Some(err) = resp.get("error") {
        return Err(format!("MCP tools/list error: {err}"));
    }
    let tools = resp["result"]["tools"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    Ok(convert_mcp_tools(tools))
}

/// Convert MCP tool definitions to OpenAI function-calling tool format.
fn convert_mcp_tools(mcp_tools: Vec<serde_json::Value>) -> Vec<serde_json::Value> {
    mcp_tools
        .into_iter()
        .filter_map(|t| {
            let name = t["name"].as_str()?;
            let description = t["description"].as_str().unwrap_or("").to_string();
            let input_schema = t
                .get("inputSchema")
                .cloned()
                .unwrap_or_else(|| serde_json::json!({ "type": "object", "properties": {} }));
            Some(serde_json::json!({
                "type": "function",
                "function": {
                    "name": name,
                    "description": description,
                    "parameters": input_schema
                }
            }))
        })
        .collect()
}

/// Prompt-cache stability for the `tools` array: adapted MCP tool schemas must
/// appear in a deterministic order. Their source order comes from
/// `tools/list`, which some servers do not keep stable across restarts, and a
/// changed tools payload re-keys the entire request prefix. Adapted function
/// names are already unique and stable (`f_<server-hash>_<name>`), so
/// sorting by that name fully determines the order regardless of how the
/// servers or their tool lists are enumerated.
pub fn sort_adapted_tools(tools: &mut [serde_json::Value]) {
    let key = |tool: &serde_json::Value| {
        tool.pointer("/function/name")
            .and_then(|value| value.as_str())
            .unwrap_or_default()
            .to_string()
    };
    tools.sort_by(|left, right| key(left).cmp(&key(right)));
}

/// Provider limit for one advertised function name.
const FN_NAME_MAX: usize = 64;
/// Hex digits of the server-id hash inside an advertised name. Eight hex
/// characters (32 bits) separate a few dozen servers with room to spare, and
/// every character saved here is one more the tool name keeps.
const FN_SERVER_HASH_LEN: usize = 8;
/// Longest server-hash segment used to break a collision: the width of the
/// full 64-bit id hash.
const FN_SERVER_HASH_MAX: usize = 16;
/// How much the server-hash segment grows per collision round.
const FN_SERVER_HASH_STEP: usize = 2;
/// Hex digits appended when a tool name has to be shortened.
const FN_NAME_DIGEST_LEN: usize = 6;

/// A short, stable hex digest, left-truncated to `len` characters.
fn short_hash(value: &str, len: usize) -> String {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    let hex = format!("{:016x}", hasher.finish());
    hex[..len.min(hex.len())].to_string()
}

/// One advertised name: `f_<hash_len hex server hash>_<tool>`, never longer
/// than [`FN_NAME_MAX`].
///
/// `f_` + the server hash + a separator costs 11 characters at the default
/// width, so a tool name keeps 53 of the provider's 64. A longer name is cut
/// and finished with `_<6 hex>` of the **original** name: without that tail two
/// long names on one server would collapse onto a single function name — the
/// payload would carry two identical entries and the failure guard in
/// `turn_guard` would count them as one tool.
fn fn_name_of(server_id: &str, actual_name: &str, hash_len: usize) -> String {
    let safe_name = sanitize_fn_name(actual_name);
    let prefix = format!("f_{}_", short_hash(server_id, hash_len));
    let room = FN_NAME_MAX - prefix.chars().count();
    if safe_name.chars().count() <= room {
        return format!("{prefix}{safe_name}");
    }
    let keep = room - 1 - FN_NAME_DIGEST_LEN;
    let head: String = safe_name.chars().take(keep).collect();
    format!(
        "{prefix}{head}_{}",
        short_hash(actual_name, FN_NAME_DIGEST_LEN)
    )
}

/// The advertised function name of one MCP tool, at the default hash width.
///
/// The server hash is a hash of the id, not the array index, so names do not
/// drift when the server list is reordered or a server is disabled. A batch
/// that has to be collision-free goes through [`resolve_fn_names`] instead.
pub fn advertised_fn_name(server_id: &str, actual_name: &str) -> String {
    fn_name_of(server_id, actual_name, FN_SERVER_HASH_LEN)
}

/// Advertise a whole batch at once, so a name collision can be resolved.
///
/// `f_<8 hex>_<tool>` has exactly one collision worth guarding: two servers
/// whose ids hash to the same 32 bits while exposing the same tool name (about
/// one chance in four billion per pair). The entry that wins — ranked by the
/// **full** id hash and then the tool name, never by the roster order, so that
/// enabling or disabling an unrelated server cannot renumber anything — keeps
/// the short form; the others grow their hash segment (10, 12, 14, 16 hex)
/// until every name is unique. Different widths can never produce the same
/// string, so the loop always converges; a pair whose ids hash alike down to
/// the last nibble is separated by width alone (the loser carries the full
/// 16-hex segment), which is still one distinct, working name each.
///
/// Two tools of *one* server cannot be separated this way — the segment is
/// theirs in common — so a pair whose sanitized spellings match (`a.b` against
/// `a-b`) still collides; that is what the caller's warning is for.
pub fn resolve_fn_names(items: &[(String, String)]) -> Vec<String> {
    let mut names: Vec<String> = items
        .iter()
        .map(|(server_id, actual_name)| advertised_fn_name(server_id, actual_name))
        .collect();
    let mut hash_lens = vec![FN_SERVER_HASH_LEN; items.len()];

    loop {
        let mut groups: std::collections::HashMap<String, Vec<usize>> =
            std::collections::HashMap::new();
        for (index, name) in names.iter().enumerate() {
            groups.entry(name.clone()).or_default().push(index);
        }
        let mut bumped = false;
        for mut group in groups.into_values().filter(|group| group.len() > 1) {
            group.sort_by(|&left, &right| {
                short_hash(&items[left].0, FN_SERVER_HASH_MAX)
                    .cmp(&short_hash(&items[right].0, FN_SERVER_HASH_MAX))
                    .then_with(|| items[left].1.cmp(&items[right].1))
            });
            for &index in group.iter().skip(1) {
                if hash_lens[index] >= FN_SERVER_HASH_MAX {
                    continue;
                }
                hash_lens[index] = (hash_lens[index] + FN_SERVER_HASH_STEP).min(FN_SERVER_HASH_MAX);
                names[index] = fn_name_of(&items[index].0, &items[index].1, hash_lens[index]);
                bumped = true;
            }
        }
        if !bumped {
            return names;
        }
    }
}

/// [`resolve_fn_names`] over an already adapted batch: each `function.name` is
/// replaced by the resolved name and handed back with it.
pub fn resolve_adapted_names(
    adapted: Vec<(McpServer, String, serde_json::Value)>,
) -> Vec<(String, McpServer, String, serde_json::Value)> {
    let pairs: Vec<(String, String)> = adapted
        .iter()
        .map(|(server, actual_name, _)| (server.id.clone(), actual_name.clone()))
        .collect();
    let names = resolve_fn_names(&pairs);
    adapted
        .into_iter()
        .zip(names)
        .map(|((server, actual_name, mut tool), fn_name)| {
            if let Some(function) = tool.get_mut("function") {
                function["name"] = serde_json::Value::String(fn_name.clone());
            }
            (fn_name, server, actual_name, tool)
        })
        .collect()
}

/// Turn one converted MCP tool into the function schema advertised to the
/// model: a stable [`advertised_fn_name`] and a description that names the
/// server.
///
/// Both the main agent and `llm` sub-agents use this, so a tool keeps the same
/// name wherever it is injected.
pub fn adapt_tool_for_llm(
    server: &McpServer,
    tool: &serde_json::Value,
    background: bool,
) -> Option<(String, String, serde_json::Value)> {
    let actual_name = tool["function"]["name"].as_str()?.to_string();
    let fn_name = advertised_fn_name(&server.id, &actual_name);

    let mut openai_tool = tool.clone();
    openai_tool["function"]["name"] = serde_json::json!(fn_name);
    let description = tool["function"]["description"]
        .as_str()
        .unwrap_or("");
    openai_tool["function"]["description"] =
        serde_json::json!(format!("[MCP: {}] {}", server.name, description));

    // Background execution is opt-in per call. Never clobber a property the
    // server itself defines under the same name (the flag is stripped before
    // the arguments are forwarded).
    if background {
        let parameters = &mut openai_tool["function"]["parameters"];
        if !parameters.is_object() {
            *parameters = serde_json::json!({ "type": "object", "properties": {} });
        }
        if parameters.get("properties").is_none() {
            parameters["properties"] = serde_json::json!({});
        }
        if let Some(properties) = parameters["properties"].as_object_mut() {
            properties.entry("run_in_background").or_insert_with(|| {
                serde_json::json!({
                    "type": "boolean",
                    "description": "Run this MCP tool as a background task: return a task id immediately instead of blocking the turn. The result is delivered automatically before your next request. Use it only when the call is expected to take a long time and you have other work to do meanwhile."
                })
            });
        }
    }

    Some((fn_name, actual_name, openai_tool))
}

/// Call a tool on an MCP server and return its text result.
pub async fn invoke_mcp_tool(
    state: &AppState,
    server: &McpServer,
    tool_name: &str,
    arguments: serde_json::Value,
) -> Result<String, String> {
    append_mcp_log(
        state,
        &server.id,
        McpLogLevel::Info,
        format!("LLM tools/call: {tool_name}"),
    );
    let result = match server.transport {
        McpTransport::Stdio => {
            let mut pool = state.mcp_children.lock().await;
            invoke_tool_stdio_in(state, &mut pool, server, tool_name, arguments, None).await
        }
        McpTransport::Sse => invoke_tool_sse(server, tool_name, arguments).await,
        McpTransport::Http => invoke_tool_http(server, tool_name, arguments).await,
        McpTransport::StreamHttp => {
            invoke_tool_stream_http(server, tool_name, arguments).await
        }
    };
    log_mcp_call_result(state, server, tool_name, &result, None);
    result
}

/// Call an MCP tool for a background task, isolated from the shared stdio pool.
///
/// The shared pool holds `AppState.mcp_children` for the whole round trip and
/// caps it at 10 s. A slow *background* call on it would block the next
/// request's `tools/list` — exactly the stall background execution exists to
/// avoid. A stdio background call therefore gets its own short-lived process;
/// SSE / HTTP transports already open a connection per call. The process tree
/// is killed on success, error, timeout and cancellation.
pub async fn invoke_mcp_tool_isolated(
    state: &AppState,
    server: &McpServer,
    tool_name: &str,
    arguments: serde_json::Value,
    timeout_secs: u64,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> Result<String, String> {
    append_mcp_log(
        state,
        &server.id,
        McpLogLevel::Info,
        format!("LLM tools/call (background): {tool_name}"),
    );
    let timeout_secs = timeout_secs.max(1);
    let timeout = std::time::Duration::from_secs(timeout_secs);
    let workspace_dir = crate::util::lock_recover(&state.workspace_dir).clone();

    let work = async {
        match server.transport {
            McpTransport::Stdio => {
                invoke_tool_stdio_isolated(state, server, tool_name, arguments, &workspace_dir, timeout)
                    .await
            }
            McpTransport::Sse => invoke_tool_sse(server, tool_name, arguments).await,
            McpTransport::Http => invoke_tool_http(server, tool_name, arguments).await,
            McpTransport::StreamHttp => {
                invoke_tool_stream_http(server, tool_name, arguments).await
            }
        }
    };

    let result = tokio::select! {
        res = tokio::time::timeout(timeout, work) => match res {
            Ok(result) => result,
            Err(_) => Err(format!(
                "MCP tool timed out after {timeout_secs}s (background task)."
            )),
        },
        _ = wait_cancelled(&cancel) => Err(
            "Error: Background task cancelled — the MCP request was abandoned.".to_string()
        ),
    };
    log_mcp_call_result(state, server, tool_name, &result, None);
    result
}

/// Kill-on-drop owner for the isolated process, so cancellation or a timeout
/// cannot leave a server child behind (dropping the future skips the normal
/// cleanup path).
struct IsolatedStdio {
    handle: Option<StdioProcessHandle>,
}

impl Drop for IsolatedStdio {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            kill_stdio_handle(handle);
        }
    }
}

async fn invoke_tool_stdio_isolated(
    state: &AppState,
    server: &McpServer,
    tool_name: &str,
    arguments: serde_json::Value,
    workspace_dir: &Path,
    timeout: std::time::Duration,
) -> Result<String, String> {
    let logs = state.mcp_logs.clone();
    let server_id = server.id.clone();
    let server_name = server.name.clone();
    let (child, stdin, reader, tracked) = stdio_init(server, workspace_dir, move |stderr| {
        spawn_stderr_drain(
            logs,
            server_id,
            server_name,
            "[background] ".to_string(),
            stderr,
        );
    })
    .await?;

    let mut guard = IsolatedStdio {
        handle: Some(StdioProcessHandle {
            child,
            stdin,
            stdout_reader: reader,
            next_id: 2, // initialize used id 1
            tracked,
        }),
    };
    let handle = guard.handle.as_mut().ok_or("isolated MCP handle missing")?;
    let resp = stdio_request(
        handle,
        "tools/call",
        serde_json::json!({
            "name": tool_name,
            "arguments": arguments
        }),
        timeout,
    )
    .await?;

    if let Some(err) = resp.get("error") {
        return Err(format!("MCP tool error: {err}"));
    }
    Ok(extract_tool_result(&resp["result"]))
}

/// Resolve once `flag` is set; used to abandon an in-flight MCP request.
async fn wait_cancelled(flag: &std::sync::atomic::AtomicBool) {
    use std::sync::atomic::Ordering;
    while !flag.load(Ordering::SeqCst) {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
}

/// `invoke_mcp_tool` through a private pool (a chat turn's base or an `llm`
/// sub-agent task): stdio calls go through the owner's own process pool.
pub async fn invoke_mcp_tool_in(
    state: &AppState,
    session: &mut McpSession,
    server: &McpServer,
    tool_name: &str,
    arguments: serde_json::Value,
    owner: &str,
) -> Result<String, String> {
    append_mcp_log(
        state,
        &server.id,
        McpLogLevel::Info,
        format!("[{owner}] tools/call: {tool_name}"),
    );
    let result = match server.transport {
        McpTransport::Stdio => {
            invoke_tool_stdio_in(
                state,
                &mut session.children,
                server,
                tool_name,
                arguments,
                Some(owner),
            )
            .await
        }
        McpTransport::Sse => invoke_tool_sse(server, tool_name, arguments).await,
        McpTransport::Http => invoke_tool_http(server, tool_name, arguments).await,
        McpTransport::StreamHttp => {
            invoke_tool_stream_http(server, tool_name, arguments).await
        }
    };
    log_mcp_call_result(state, server, tool_name, &result, Some(owner));
    result
}

fn log_mcp_call_result(
    state: &AppState,
    server: &McpServer,
    tool_name: &str,
    result: &Result<String, String>,
    owner: Option<&str>,
) {
    if let Err(err) = result {
        append_mcp_log(
            state,
            &server.id,
            McpLogLevel::Error,
            format!(
                "{}tools/call '{}' failed: {err}",
                owner_prefix(owner),
                tool_name
            ),
        );
    }
}

async fn invoke_tool_stdio_in(
    state: &AppState,
    pool: &mut HashMap<String, StdioProcessHandle>,
    server: &McpServer,
    tool_name: &str,
    arguments: serde_json::Value,
    owner: Option<&str>,
) -> Result<String, String> {
    // Ensure the persistent process is running
    ensure_stdio_process_in(state, pool, server, owner).await;

    let resp = stdio_request_in(
        pool,
        &server.id,
        "tools/call",
        serde_json::json!({
            "name": tool_name,
            "arguments": arguments
        }),
    )
    .await?;

    if let Some(err) = resp.get("error") {
        return Err(format!("MCP tool error: {err}"));
    }
    Ok(extract_tool_result(&resp["result"]))
}

async fn invoke_tool_sse(
    server: &McpServer,
    tool_name: &str,
    arguments: serde_json::Value,
) -> Result<String, String> {
    // Open the SSE stream, get the message endpoint from the `endpoint`
    // event, POST tools/call there and read the response from the stream.
    let mut session = SseSession::connect(server).await?;

    let req_body = serde_json::json!({
        "jsonrpc": "2.0",
        "method": "tools/call",
        "params": { "name": tool_name, "arguments": arguments },
        "id": 1
    });
    session.post_json(&req_body).await?;
    let resp = session.read_response(1).await?;

    if let Some(err) = resp.get("error") {
        return Err(format!("MCP tool error: {err}"));
    }
    Ok(extract_tool_result(&resp["result"]))
}

async fn invoke_tool_http(
    server: &McpServer,
    tool_name: &str,
    arguments: serde_json::Value,
) -> Result<String, String> {
    // Plain HTTP JSON-RPC: POST tools/call directly, read the JSON response.
    let resp = http_post_jsonrpc(
        server,
        &serde_json::json!({
            "jsonrpc": "2.0",
            "method": "tools/call",
            "params": { "name": tool_name, "arguments": arguments },
            "id": 1
        }),
    )
    .await?;
    if let Some(err) = resp.get("error") {
        return Err(format!("MCP tool error: {err}"));
    }
    Ok(extract_tool_result(&resp["result"]))
}

async fn invoke_tool_stream_http(
    server: &McpServer,
    tool_name: &str,
    arguments: serde_json::Value,
) -> Result<String, String> {
    // Streamable HTTP: initialize handshake first, then tools/call with the
    // session id. The response may be a JSON body or an SSE stream.
    let mut session = StreamHttpSession::new(server)?;
    session.initialize().await?;

    let resp = session
        .request(
            &serde_json::json!({
                "jsonrpc": "2.0",
                "method": "tools/call",
                "params": { "name": tool_name, "arguments": arguments },
                "id": 2
            }),
            2,
        )
        .await?;
    if let Some(err) = resp.get("error") {
        return Err(format!("MCP tool error: {err}"));
    }
    Ok(extract_tool_result(&resp["result"]))
}

/// Extract a string result from an MCP tools/call response result.
///
/// A tool that fails *inside* the server is still a successful JSON-RPC
/// response: the spec carries the verdict in `result.isError`, and the text is
/// whatever that server chose to write (Playwright writes `### Error\n…`).
/// Everything else in the app judges a result by its **prefix**
/// (`turn_guard::tool_output_is_error` — the transcript row's error line and
/// the tool-failure guard), so the flag becomes the `MCP tool error` prefix
/// here, at the one place all five transports (stdio pool, isolated stdio, SSE,
/// HTTP, streamable HTTP) return through. Without it a failing MCP tool read as
/// a success: its row stayed green and the failure limit could never trip.
fn extract_tool_result(result: &serde_json::Value) -> String {
    let body = extract_tool_result_text(result);
    if result["isError"].as_bool() == Some(true) {
        return format!("MCP tool error: {body}");
    }
    body
}

/// The readable body of a tools/call result, `isError` aside.
fn extract_tool_result_text(result: &serde_json::Value) -> String {
    // MCP result content is usually an array of content blocks
    if let Some(content) = result["content"].as_array() {
        let parts: Vec<String> = content
            .iter()
            .filter_map(|block| {
                if block["type"].as_str() == Some("text") {
                    block["text"].as_str().map(|s| s.to_string())
                } else {
                    Some(serde_json::to_string(block).unwrap_or_default())
                }
            })
            .collect();
        return parts.join("\n");
    }
    // Fallback: serialize the whole result
    serde_json::to_string_pretty(result).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tool that fails inside the server answers with a *successful*
    /// JSON-RPC response whose verdict is `result.isError`, and with text the
    /// server formatted itself (Playwright: "### Error"). The transcript row
    /// and `turn_guard` only read prefixes, so `extract_tool_result` is where
    /// the flag has to become one — otherwise the failure is invisible.
    #[test]
    fn iserror_results_read_as_tool_failures() {
        let failed = serde_json::json!({
            "content": [{ "type": "text", "text": "### Error\nError: no such element" }],
            "isError": true
        });
        let text = extract_tool_result(&failed);
        assert!(text.starts_with("MCP tool error: "), "got {text}");
        assert!(crate::turn_guard::tool_output_is_error(&text));
        assert!(text.contains("no such element"));

        // Success keeps the server's text untouched.
        let ok = serde_json::json!({
            "content": [{ "type": "text", "text": "Clicked" }],
            "isError": false
        });
        assert_eq!(extract_tool_result(&ok), "Clicked");

        // Older servers omit the flag: absent means "not an error".
        let plain = serde_json::json!({ "content": [{ "type": "text", "text": "ok" }] });
        let text = extract_tool_result(&plain);
        assert_eq!(text, "ok");
        assert!(!crate::turn_guard::tool_output_is_error(&text));
    }

    fn test_server() -> McpServer {
        McpServer {
            id: "server-1".to_string(),
            name: "Files".to_string(),
            transport: McpTransport::Stdio,
            command: String::new(),
            args: Vec::new(),
            env: HashMap::new(),
            url: String::new(),
            auth_token: String::new(),
            enabled: true,
            source: String::new(),
            definition_path: String::new(),
        }
    }

    #[test]
    fn mcp_tool_names_are_stable_and_prefixed() {
        let server = test_server();
        let tool = serde_json::json!({
            "type": "function",
            "function": {
                "name": "read file",
                "description": "Reads a file",
                "parameters": { "type": "object", "properties": {} }
            }
        });

        let (name, actual, adapted) = adapt_tool_for_llm(&server, &tool, false).expect("adapts");
        assert_eq!(actual, "read file");
        assert!(name.len() <= 64);
        // `f_<8 hex server hash>_<sanitized tool>`: the hash segment is what the
        // UI matches on, so its length is part of the contract.
        let parts: Vec<&str> = name.splitn(3, '_').collect();
        assert_eq!(parts.len(), 3, "{name}");
        assert_eq!(parts[0], "f");
        assert_eq!(parts[1].len(), 8, "{name}");
        assert!(parts[1].chars().all(|c| c.is_ascii_hexdigit()), "{name}");
        assert_eq!(parts[2], "read_file");
        assert_eq!(adapted["function"]["name"], name);
        assert_eq!(adapted["function"]["description"], "[MCP: Files] Reads a file");

        // The same server + tool always yields the same advertised name.
        let (again, _, _) = adapt_tool_for_llm(&server, &tool, false).expect("adapts twice");
        assert_eq!(name, again);
    }

    /// Two long tool names of one server differ only after the 64-char cap, so
    /// the shortened form keeps a digest of the original name — otherwise the
    /// payload would carry two identical functions and `turn_guard` would count
    /// their failures as one tool.
    #[test]
    fn long_tool_names_stay_distinct_and_within_the_provider_limit() {
        let server = test_server();
        let stem = "a_very_long_descriptive_tool_name_that_keeps_going_and_going_on";
        let long = |tail: &str| {
            serde_json::json!({
                "type": "function",
                "function": {
                    "name": format!("{stem}_{tail}"),
                    "description": "",
                    "parameters": { "type": "object", "properties": {} }
                }
            })
        };
        let (left, _, _) = adapt_tool_for_llm(&server, &long("left"), false).expect("adapts");
        let (right, _, _) = adapt_tool_for_llm(&server, &long("right"), false).expect("adapts");
        assert!(left.len() <= 64, "{left}");
        assert!(right.len() <= 64, "{right}");
        assert_ne!(left, right);

        // A name that fits is never digested: the readable spelling is kept.
        let short = serde_json::json!({
            "type": "function",
            "function": {
                "name": "click",
                "description": "",
                "parameters": { "type": "object", "properties": {} }
            }
        });
        let (name, _, _) = adapt_tool_for_llm(&server, &short, false).expect("adapts");
        assert!(name.ends_with("_click"), "{name}");
    }

    /// Two server ids whose 8-hex hash prefixes collide while their full hashes
    /// differ — the one case the resolver exists for. Found by scanning, which
    /// costs a few milliseconds (2^16 tries for a 32-bit collision).
    fn colliding_ids() -> (String, String) {
        let mut seen: std::collections::HashMap<String, String> = std::collections::HashMap::new();
        for index in 0..2_000_000u32 {
            let id = format!("server-{index}");
            let prefix = short_hash(&id, FN_SERVER_HASH_LEN);
            match seen.get(&prefix) {
                Some(previous)
                    if short_hash(previous, FN_SERVER_HASH_MAX)
                        != short_hash(&id, FN_SERVER_HASH_MAX) =>
                {
                    return (previous.clone(), id);
                }
                Some(_) => {}
                None => {
                    seen.insert(prefix, id);
                }
            }
        }
        panic!("no colliding id pair found");
    }

    /// Two servers with the same 8-hex prefix and the same tool name must end up
    /// with different advertised names, and the outcome must not depend on which
    /// one is listed first.
    #[test]
    fn colliding_server_hashes_get_a_longer_segment() {
        let (left, right) = colliding_ids();
        let items = vec![
            (left.clone(), "read_file".to_string()),
            (right.clone(), "read_file".to_string()),
        ];
        let names = resolve_fn_names(&items);
        assert_ne!(names[0], names[1]);
        for name in &names {
            assert!(name.starts_with("f_"));
            assert!(name.chars().count() <= FN_NAME_MAX);
        }
        // Order independence: the same pair, listed the other way round, keeps
        // its names (only the roster order changed, not the identity).
        let reversed = vec![items[1].clone(), items[0].clone()];
        let reversed_names = resolve_fn_names(&reversed);
        assert_eq!(reversed_names[0], names[1]);
        assert_eq!(reversed_names[1], names[0]);
    }

    /// A pair the hash segment can never separate (same id, same tool) must
    /// still terminate — the width keeps them apart instead of the digest
    /// content, and nothing spins up to `FN_SERVER_HASH_MAX` forever.
    #[test]
    fn identical_servers_do_not_loop_forever() {
        let items = vec![
            ("same-server".to_string(), "click".to_string()),
            ("same-server".to_string(), "click".to_string()),
        ];
        let names = resolve_fn_names(&items);
        assert_ne!(names[0], names[1]);
        for name in &names {
            assert!(name.chars().count() <= FN_NAME_MAX);
        }
    }

    #[test]
    fn background_flag_is_added_per_call_and_never_clobbers_a_server_property() {
        let server = test_server();
        let tool = serde_json::json!({
            "type": "function",
            "function": {
                "name": "slow_search",
                "description": "Searches slowly",
                "parameters": { "type": "object", "properties": {} }
            }
        });

        let (_, _, background) = adapt_tool_for_llm(&server, &tool, true).expect("adapts");
        assert_eq!(
            background["function"]["parameters"]["properties"]["run_in_background"]["type"],
            "boolean"
        );

        let (_, _, foreground) = adapt_tool_for_llm(&server, &tool, false).expect("adapts");
        assert!(
            foreground["function"]["parameters"]["properties"]["run_in_background"].is_null(),
            "the flag must only be advertised while background tools are enabled"
        );

        // A server that already defines the key keeps its own schema.
        let mut owned = tool.clone();
        owned["function"]["parameters"]["properties"]["run_in_background"] =
            serde_json::json!({ "type": "string", "description": "server-owned" });
        let (_, _, adapted) = adapt_tool_for_llm(&server, &owned, true).expect("adapts");
        assert_eq!(
            adapted["function"]["parameters"]["properties"]["run_in_background"]["type"],
            "string"
        );
    }

    // ── Pre-flight command check ─────────────────────────────────────────────

    /// A Dock-launched GUI process inherits only `/usr/bin:/bin:...`, yet the
    /// stdio child is spawned through the login shell, which does see
    /// Homebrew. The pre-flight check has to agree with that spawn — this
    /// reproduces the "Command not found in PATH: npx" false negative.
    #[cfg(unix)]
    #[test]
    fn command_check_sees_what_the_login_shell_sees() {
        // A bare name that lives only on the login shell's PATH: `ls` is in
        // /bin on every platform, so prove the shell route with a stub dir
        // that the test adds through `ZDOTDIR`-free means — simplest is to
        // check the helper directly against the real shell.
        assert!(
            command_exists_via_login_shell("ls"),
            "the login shell must resolve a plain /bin command"
        );
        assert!(
            !command_exists_via_login_shell("definitely-not-a-real-command-xyz"),
            "an unknown name must stay unknown"
        );
        assert!(
            command_exists("ls"),
            "command_exists resolves a bare /bin command"
        );
        assert!(
            command_exists("/bin/ls"),
            "an absolute path is checked directly"
        );
        assert!(
            !command_exists("/no/such/binary"),
            "a missing absolute path is reported missing"
        );
    }

    // ── Two rosters ─────────────────────────────────────────────────────────

    fn built_server(id: &str, name: &str) -> McpServer {
        McpServer {
            id: id.to_string(),
            name: name.to_string(),
            source: SOURCE_SELF_EVOLUTION.to_string(),
            ..test_server()
        }
    }

    /// Throwaway workspace directory for the roster round-trip.
    fn temp_workspace() -> PathBuf {
        let stamp = crate::util::now_ms_u64();
        let dir = std::env::temp_dir()
            .join(format!("rabbit-chat-studio-roster-{}-{stamp}", std::process::id()));
        fs::create_dir_all(&dir).expect("temp workspace");
        dir
    }

    #[test]
    fn merge_rosters_keeps_the_panel_entry_on_an_id_clash() {
        let panel = vec![test_server()];
        let workspace = vec![
            built_server("server-1", "Built over the same id"),
            built_server("self-1", "Only in the workspace"),
        ];

        let merged = merge_rosters(panel, workspace);

        assert_eq!(
            merged.len(),
            2,
            "a duplicated id must not create a second server"
        );
        assert_eq!(merged[0].name, "Files", "the app-data entry wins");
        assert_eq!(merged[1].id, "self-1");
    }

    #[test]
    fn workspace_roster_round_trips_as_yaml() {
        let workspace_dir = temp_workspace();
        let servers = vec![
            built_server("self-echo", "Echo"),
            built_server("self-files", "Files"),
        ];

        save_workspace_servers(&workspace_dir, &servers).expect("writes the roster");

        let text = fs::read_to_string(crate::workspace::mcp_conf_path(&workspace_dir))
            .expect("roster readable");
        assert!(text.starts_with('#'), "the roster documents itself: {text}");
        assert!(text.contains("servers:"), "written as YAML: {text}");

        let loaded = load_workspace_servers(&workspace_dir);
        let ids: Vec<&str> = loaded.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, vec!["self-echo", "self-files"]);
        assert_eq!(loaded[0].source, SOURCE_SELF_EVOLUTION);

        let _ = fs::remove_dir_all(&workspace_dir);
    }

    #[test]
    fn workspace_roster_accepts_json_and_rejects_junk() {
        let as_json = r#"{"version":1,"servers":[{"id":"self-1","name":"J","enabled":true}]}"#;
        assert!(validate_workspace_roster(as_json), "JSON is tolerated");
        assert!(validate_workspace_roster(
            "servers:\n  - id: self-1\n    name: Y\n"
        ));
        // An empty file is a legitimate "no self-built servers" roster.
        assert!(validate_workspace_roster(""));
        assert!(!validate_workspace_roster("this: [is, not, a roster"));
        assert!(!validate_workspace_roster("servers: 42"));
    }
}
