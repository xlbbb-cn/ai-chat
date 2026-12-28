//! Cross-turn cache of each MCP server's `tools/list`.
//!
//! Listing tools is a handshake: a Streamable-HTTP server is initialized and
//! asked over the network, a stdio server is spawned (`npx …`) and asked on
//! its pipe. Doing that at the start of every turn put 5–8 s of waiting in
//! front of the first request — measured on this machine as ~3.3–3.8 s for
//! firecrawl and ~2.1–3.8 s for playwright, serially. The converted OpenAI
//! tool list is therefore cached for the life of the process:
//!
//! * one live `tools/list` per enabled server at startup ([`warm_tool_cache`])
//!   validates the handshake and fills the cache;
//! * a turn or a sub-agent task reads [`cached_server_tools`] and only falls
//!   back to a live call on a miss — the server was never listed, its entry
//!   fingerprint changed, or `AppState::mcp_revision` moved (a roster edit, a
//!   `mcp_self` mutation, a backup restore);
//! * a failed list is reused for [`FAILURE_RETRY`] only, so a dead server does
//!   not add its timeout to every turn while a fixed one is picked up quickly.
//!
//! The cache stores the raw converted tools (before `adapt_tool_for_llm`), so
//! config knobs that only reshape the advertised schema —
//! `mcp_description_max_chars`, `background_tools` — still apply per call.
//!
//! A cache hit deliberately does not spawn a stdio process: the process is
//! created lazily by the first `tools/call` for that server
//! (`McpSession::ensure`), and still lives in the turn's private pool.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::types::McpServer;
use crate::AppState;

/// How long a failed `tools/list` is reused before the server is asked again.
const FAILURE_RETRY: Duration = Duration::from_secs(10);

struct CachedTools {
    /// Config fingerprint the list was fetched for (workspace + every field of
    /// the server entry that can change the advertised tools).
    fingerprint: String,
    /// `AppState::mcp_revision()` at fetch time: any roster mutation makes
    /// every cached list stale, so the next call re-validates.
    revision: u64,
    /// `Some` only for a failed list: the moment a retry becomes allowed.
    retry_after: Option<Instant>,
    result: Result<Vec<serde_json::Value>, String>,
}

/// Per-process cache of MCP `tools/list` results, keyed by server id.
#[derive(Default)]
pub struct McpToolCache {
    entries: Mutex<HashMap<String, CachedTools>>,
}

impl McpToolCache {
    fn lookup(
        &self,
        server_id: &str,
        fingerprint: &str,
        revision: u64,
        now: Instant,
    ) -> Option<Result<Vec<serde_json::Value>, String>> {
        let entries = crate::util::lock_recover(&self.entries);
        let entry = entries.get(server_id)?;
        if entry.revision != revision || entry.fingerprint != fingerprint {
            return None;
        }
        if let Some(retry_after) = entry.retry_after {
            if now >= retry_after {
                return None;
            }
        }
        Some(entry.result.clone())
    }

    fn store(
        &self,
        server_id: &str,
        fingerprint: String,
        revision: u64,
        result: Result<Vec<serde_json::Value>, String>,
        now: Instant,
    ) {
        let retry_after = match &result {
            Ok(_) => None,
            Err(_) => Some(now + FAILURE_RETRY),
        };
        let mut entries = crate::util::lock_recover(&self.entries);
        // A roster edit makes every earlier entry stale; drop them while we
        // are here so a removed server's schema does not stay in memory.
        entries.retain(|_, entry| entry.revision == revision);
        entries.insert(
            server_id.to_string(),
            CachedTools {
                fingerprint,
                revision,
                retry_after,
                result,
            },
        );
    }
}

/// The server's config fingerprint: the workspace plus every field of its
/// entry that can change which tools it advertises.
fn server_fingerprint(workspace: &str, server: &McpServer) -> String {
    // `env` is a HashMap — sort it so two reads of the same entry produce the
    // same fingerprint regardless of iteration order.
    let mut env: Vec<(&String, &String)> = server.env.iter().collect();
    env.sort_by(|left, right| left.0.cmp(right.0));
    let env = env
        .into_iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join("\u{1f}");
    [
        workspace.to_string(),
        server.id.clone(),
        server.name.clone(),
        format!("{:?}", server.transport),
        server.url.clone(),
        server.command.clone(),
        server.args.join("\u{1f}"),
        server.auth_token.clone(),
        server.source.clone(),
        server.definition_path.clone(),
        env,
    ]
    .join("\u{1e}")
}

fn fingerprint(state: &AppState, server: &McpServer) -> String {
    let workspace = {
        let guard = crate::util::lock_recover(&state.workspace_dir);
        guard.to_string_lossy().into_owned()
    };
    server_fingerprint(&workspace, server)
}

/// The cached `tools/list` outcome for `server`, when the entry still matches
/// its config fingerprint and the registry revision.
pub(super) fn cached_server_tools(
    state: &AppState,
    server: &McpServer,
) -> Option<Result<Vec<serde_json::Value>, String>> {
    state.mcp_tool_cache.lookup(
        &server.id,
        &fingerprint(state, server),
        state.mcp_revision(),
        Instant::now(),
    )
}

/// Remember a live `tools/list` outcome for the following calls.
pub(super) fn store_server_tools(
    state: &AppState,
    server: &McpServer,
    result: &Result<Vec<serde_json::Value>, String>,
) {
    state.mcp_tool_cache.store(
        &server.id,
        fingerprint(state, server),
        state.mcp_revision(),
        result.clone(),
        Instant::now(),
    );
}

/// The startup validation: one live `tools/list` per enabled server, all in
/// flight together, filling the cache every later turn reads. A failing
/// server is logged and cached as a short-lived failure; it never blocks the
/// others.
pub async fn warm_tool_cache(state: &AppState) {
    let servers: Vec<McpServer> = super::load_effective_servers(state)
        .into_iter()
        .filter(|server| server.enabled)
        .collect();
    if servers.is_empty() {
        return;
    }
    let results = futures_util::future::join_all(
        servers
            .iter()
            .map(|server| super::http::get_server_tools(state, server)),
    )
    .await;
    let passed = results.iter().filter(|result| result.is_ok()).count();
    if let Ok(logger) = state.logger.lock() {
        logger.log(
            "INFO",
            &format!(
                "MCP startup validation: {passed}/{} enabled server(s) answered tools/list",
                servers.len()
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::McpTransport;

    fn server(env: &[(&str, &str)], args: &[&str]) -> McpServer {
        McpServer {
            id: "srv-1".to_string(),
            name: "Test".to_string(),
            transport: McpTransport::Stdio,
            command: "node".to_string(),
            args: args.iter().map(|arg| arg.to_string()).collect(),
            env: env
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect(),
            url: String::new(),
            auth_token: String::new(),
            enabled: true,
            source: String::new(),
            definition_path: String::new(),
        }
    }

    fn tool(name: &str) -> serde_json::Value {
        serde_json::json!({
            "type": "function",
            "function": { "name": name, "description": "", "parameters": {} }
        })
    }

    #[test]
    fn cached_list_is_reused_until_the_config_or_revision_changes() {
        let cache = McpToolCache::default();
        let fp = server_fingerprint("/ws", &server(&[], &["a.js"]));
        let now = Instant::now();
        cache.store("srv-1", fp.clone(), 7, Ok(vec![tool("one")]), now);

        let hit = cache.lookup("srv-1", &fp, 7, now).expect("hit");
        assert_eq!(hit.expect("ok").len(), 1);

        // Registry revision moved (roster edit): the list is asked again.
        assert!(cache.lookup("srv-1", &fp, 8, now).is_none());
        // The entry's own config changed: fingerprint mismatch.
        let other = server_fingerprint("/ws", &server(&[], &["b.js"]));
        assert_ne!(fp, other);
        assert!(cache.lookup("srv-1", &other, 7, now).is_none());
        // A different server id never borrows another server's list.
        assert!(cache.lookup("srv-2", &fp, 7, now).is_none());
    }

    #[test]
    fn a_failed_list_is_reused_briefly_then_retried() {
        let cache = McpToolCache::default();
        let fp = server_fingerprint("/ws", &server(&[], &[]));
        let now = Instant::now();
        cache.store("srv-1", fp.clone(), 1, Err("boom".to_string()), now);

        assert!(cache.lookup("srv-1", &fp, 1, now).expect("hit").is_err());
        // Still inside the retry window: no second live handshake.
        assert!(cache
            .lookup("srv-1", &fp, 1, now + FAILURE_RETRY / 2)
            .is_some());
        // Past it: the next call asks the server again.
        assert!(cache.lookup("srv-1", &fp, 1, now + FAILURE_RETRY).is_none());
    }

    #[test]
    fn fingerprint_is_order_independent_and_tracks_every_config_field() {
        // The same env pairs inserted in a different order describe the same
        // server (a HashMap's iteration order must not leak in).
        let left = server_fingerprint("/ws", &server(&[("A", "1"), ("B", "2")], &["x.js"]));
        let right = server_fingerprint("/ws", &server(&[("B", "2"), ("A", "1")], &["x.js"]));
        assert_eq!(left, right);
        // Workspace, env value, args and the advertised name all move it.
        assert_ne!(
            left,
            server_fingerprint(
                "/other",
                &server(&[("A", "1"), ("B", "2")], &["x.js"])
            )
        );
        assert_ne!(
            left,
            server_fingerprint("/ws", &server(&[("A", "1"), ("B", "9")], &["x.js"]))
        );
        assert_ne!(
            left,
            server_fingerprint("/ws", &server(&[("A", "1"), ("B", "2")], &["y.js"]))
        );
        let mut named = server(&[("A", "1"), ("B", "2")], &["x.js"]);
        named.name = "Renamed".to_string();
        assert_ne!(left, server_fingerprint("/ws", &named));
    }
}
