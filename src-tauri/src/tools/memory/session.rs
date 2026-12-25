//! `session` part of the memory tool (see `mod.rs`).
//!
//! Persists the per-session memory map (`AppState::session_memories`) to
//! `<workspace>/.data/memory/session/<id>.json`, so the short-term scope
//! survives an app restart and a workspace switch. One file per session; an
//! empty map removes the file instead of leaving `{}` behind.
//!
//! Best-effort like the turn trace: a file that cannot be written must never
//! fail the tool call that triggered it.

use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use super::*;

/// Where the persisted session memories live
/// (`<workspace>/.data/memory/session`).
pub fn session_memory_dir(workspace_dir: &Path) -> PathBuf {
    crate::workspace::memory_root(workspace_dir).join("session")
}

/// File backing one session's memory map.
pub fn session_memory_file(workspace_dir: &Path, session_id: &str) -> PathBuf {
    session_memory_dir(workspace_dir).join(format!("{}.json", safe_memory_key(session_id)))
}

/// Write one session's memory map to disk (best-effort).
///
/// An empty map removes the file — "no notes" is a missing file, not `{}`.
pub fn persist_session_memory(
    workspace_dir: &Path,
    session_id: &str,
    entries: &HashMap<String, Value>,
) {
    let path = session_memory_file(workspace_dir, session_id);
    if entries.is_empty() {
        let _ = fs::remove_file(&path);
        return;
    }
    if fs::create_dir_all(session_memory_dir(workspace_dir)).is_err() {
        return;
    }
    if let Ok(body) = serde_json::to_string_pretty(entries) {
        let _ = write_atomic(&path, &body);
    }
}

/// Load every persisted session memory map — at startup and after a workspace
/// switch. A file that does not parse is skipped: one corrupt session cannot
/// take the others down with it.
pub fn load_session_memories(workspace_dir: &Path) -> HashMap<String, HashMap<String, Value>> {
    let mut out: HashMap<String, HashMap<String, Value>> = HashMap::new();
    let Ok(read_dir) = fs::read_dir(session_memory_dir(workspace_dir)) else {
        return out;
    };
    for entry in read_dir.flatten() {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        let Some(session_id) = path.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(entries) = serde_json::from_str::<HashMap<String, Value>>(&raw) else {
            continue;
        };
        if !entries.is_empty() {
            out.insert(session_id.to_string(), entries);
        }
    }
    out
}
