use super::types::*;
use crate::AppState;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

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

pub(super) fn save_servers(path: &PathBuf, servers: &[McpServer]) -> Result<(), String> {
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
pub(super) const WORKSPACE_ROSTER_VERSION: u32 = 1;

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
pub(super) fn parse_workspace_roster(text: &str) -> Option<WorkspaceMcpFile> {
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
pub(super) fn transport_name(transport: &McpTransport) -> &'static str {
    match transport {
        McpTransport::Stdio => "stdio",
        McpTransport::Sse => "sse",
        McpTransport::Http => "http",
        McpTransport::StreamHttp => "stream-http",
    }
}

/// Sanitize env keys/values for logging — never log env VALUES, just the
/// key names and a count. Auth tokens are also redacted from URLs.
pub(super) fn summarise_server_for_log(server: &McpServer) -> String {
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

