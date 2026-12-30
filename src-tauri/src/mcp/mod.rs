//! MCP client: server registry, the stdio process pool, the HTTP transports
//! and the tool bridge to the LLM.
//!
//! Split by concern; the crate keeps one flat `mcp::` namespace through the
//! re-exports below, so every `crate::mcp::X` path is unchanged:
//! `types` (config shape, log buffer), `config` (both rosters and their merge),
//! `stdio` (process pool, command build, JSON-RPC over the pipes), `http` (SSE,
//! streamable HTTP, tool listing), `tools` (name resolution, invoke, result
//! extraction), and this file (the panel service and its Tauri commands).

use tauri::State;

use crate::AppState;

mod cache;
mod config;
mod http;
mod stdio;
mod tools;
mod types;

#[allow(unused_imports)]
pub use cache::*;
#[allow(unused_imports)]
pub use config::*;
#[allow(unused_imports)]
pub use http::*;
#[allow(unused_imports)]
pub use stdio::*;
#[allow(unused_imports)]
pub use tools::*;
#[allow(unused_imports)]
pub use types::*;

// ─── Per-request timeout ─────────────────────────────────────────────────────
//
// One wall-clock budget for a foreground MCP request round trip (`tools/call`,
// `tools/list`), shared by the stdio pipe and the HTTP / SSE transports. The
// old per-transport constants (10 s on stdio, 60 s on HTTP) cut off slow but
// healthy servers — a scrape, a browser navigation — and every timeout then
// counted against `tool_failure_limit`, which disabled the server for the rest
// of the session. A slow server is a deployment property, so the value is
// configurable (Settings → Advanced); the handshake timeouts (SSE connect,
// `initialize`) stay fixed and short.

/// Default budget for one foreground MCP request round trip (seconds).
pub const DEFAULT_REQUEST_TIMEOUT_SECS: u64 = 120;
/// Ceiling for `mcp_request_timeout_secs` (also `run_shell`'s ceiling).
pub const MAX_REQUEST_TIMEOUT_SECS: u64 = 3_600;

pub fn default_request_timeout_secs() -> u64 {
    DEFAULT_REQUEST_TIMEOUT_SECS
}

/// Process-global because the transports have no config handle; pushed in at
/// startup and on every config write (see `lib.rs`), like `db::set_log_*`.
static REQUEST_TIMEOUT_SECS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(DEFAULT_REQUEST_TIMEOUT_SECS);

/// Apply the configured value; `0` means "use the default".
pub fn set_request_timeout_secs(secs: u64) {
    let secs = if secs == 0 {
        DEFAULT_REQUEST_TIMEOUT_SECS
    } else {
        secs.min(MAX_REQUEST_TIMEOUT_SECS)
    };
    REQUEST_TIMEOUT_SECS.store(secs, std::sync::atomic::Ordering::Relaxed);
}

/// The round-trip budget a foreground MCP request gets right now.
pub(super) fn request_timeout() -> std::time::Duration {
    std::time::Duration::from_secs(
        REQUEST_TIMEOUT_SECS
            .load(std::sync::atomic::Ordering::Relaxed)
            .max(1),
    )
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

/// Prompt cost of each enabled server's tool schemas, as of the last turn that
/// built the tool list (server id → cost). Empty until a turn has run — the
/// `tools` array is only measured where it is actually assembled, in
/// `build_turn_tools`, so the number the panel shows is the number that was
/// sent rather than a separate estimate.
pub fn get_schema_costs(state: &AppState) -> std::collections::HashMap<String, McpSchemaCost> {
    crate::util::lock_recover(&state.mcp_schema_costs).clone()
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
    crate::platform::command_exists(cmd)
}

/// Resolve a bare command name the way `build_stdio_cmd_inner` will launch
/// it: through the user's login shell (`$SHELL -l -c`), sourcing `.zshrc` /
/// `.bashrc` exactly like the real spawn does. Returns `false` for an empty
/// name or when the shell probe itself fails (the caller then falls back to
/// the plain PATH scan).
/// Thin test-only alias: production goes through `platform::command_exists`.
#[cfg(all(test, unix))]
pub(super) fn command_exists_via_login_shell(cmd: &str) -> bool {
    crate::platform::command_exists_via_login_shell(cmd)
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


#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::fs;
    use std::path::PathBuf;

    /// A tool that fails inside the server answers with a *successful*
    /// JSON-RPC response whose verdict is `result.isError`, and with text the
    /// server formatted itself (Playwright: "### Error"). The transcript row
    /// and `turn_guard` only read prefixes, so `extract_tool_result` is where
    /// the flag has to become one — otherwise the failure is invisible.
    /// Every timeout this module emits is recognised as one, and a real
    /// failure is not: the classifier decides whether the failure guard may
    /// count the result against the tool.
    #[test]
    fn timeout_messages_are_told_apart_from_failures() {
        for message in [
            "MCP stdio timeout",
            "Timed out after 120s waiting for the JSON-RPC response",
            "HTTP request timed out",
            "POST http://127.0.0.1:4711/mcp timed out",
            "Timed out waiting for the SSE endpoint event",
            "Initialize timed out after 30s",
            "MCP tool timed out after 600s (background task).",
        ] {
            assert!(is_timeout_error(message), "{message}");
        }
        for message in [
            "MCP tool error: connection reset",
            "SSE stream closed before the response arrived",
            "Server returned HTTP 500: boom",
            "Process not running",
        ] {
            assert!(!is_timeout_error(message), "{message}");
        }
    }

    /// The timeout knob: `0` means the default, anything over the ceiling is
    /// clamped, and the transports read back the applied value.
    #[test]
    fn the_request_timeout_knob_defaults_and_clamps() {
        set_request_timeout_secs(0);
        assert_eq!(request_timeout().as_secs(), DEFAULT_REQUEST_TIMEOUT_SECS);
        set_request_timeout_secs(999_999);
        assert_eq!(request_timeout().as_secs(), MAX_REQUEST_TIMEOUT_SECS);
        set_request_timeout_secs(45);
        assert_eq!(request_timeout().as_secs(), 45);
        // Leave the process-global at its default for every other test.
        set_request_timeout_secs(0);
    }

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

        let (name, actual, adapted) = adapt_tool_for_llm(&server, &tool, false, None).expect("adapts");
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
        let (again, _, _) = adapt_tool_for_llm(&server, &tool, false, None).expect("adapts twice");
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
        let (left, _, _) = adapt_tool_for_llm(&server, &long("left"), false, None).expect("adapts");
        let (right, _, _) = adapt_tool_for_llm(&server, &long("right"), false, None).expect("adapts");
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
        let (name, _, _) = adapt_tool_for_llm(&server, &short, false, None).expect("adapts");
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

        let (_, _, background) = adapt_tool_for_llm(&server, &tool, true, None).expect("adapts");
        assert_eq!(
            background["function"]["parameters"]["properties"]["run_in_background"]["type"],
            "boolean"
        );

        let (_, _, foreground) = adapt_tool_for_llm(&server, &tool, false, None).expect("adapts");
        assert!(
            foreground["function"]["parameters"]["properties"]["run_in_background"].is_null(),
            "the flag must only be advertised while background tools are enabled"
        );

        // A server that already defines the key keeps its own schema.
        let mut owned = tool.clone();
        owned["function"]["parameters"]["properties"]["run_in_background"] =
            serde_json::json!({ "type": "string", "description": "server-owned" });
        let (_, _, adapted) = adapt_tool_for_llm(&server, &owned, true, None).expect("adapts");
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

    /// The schema cost is the same measure the prompt estimate uses, counted
    /// per server: the tools it advertises, `estimate_text_tokens` of each
    /// adapted entry and the JSON characters behind it.
    #[test]
    fn schema_cost_counts_tools_tokens_and_chars() {
        let server = test_server();
        let tool = |name: &str, description: &str| {
            serde_json::json!({
                "type": "function",
                "function": {
                    "name": name,
                    "description": description,
                    "parameters": { "type": "object", "properties": {} }
                }
            })
        };
        let (_, _, first) =
            adapt_tool_for_llm(&server, &tool("a", "does a"), false, None).expect("adapts");
        let (_, _, second) =
            adapt_tool_for_llm(&server, &tool("b", "does b"), false, None).expect("adapts");

        let single = schema_cost_of(&first);
        assert_eq!(single.tools, 1);
        assert_eq!(single.chars, first.to_string().chars().count());
        assert_eq!(
            single.tokens,
            crate::llm_complete::estimate_text_tokens(&first.to_string())
        );

        let batch = schema_cost(&[first, second]);
        assert_eq!(batch.tools, 2);
        assert!(batch.tokens >= single.tokens);
        assert!(batch.chars > single.chars);
        // An empty batch (a server that listed nothing) costs nothing.
        assert_eq!(schema_cost(&[]), McpSchemaCost::default());
    }

    #[test]
    fn cap_description_collapses_whitespace_and_cuts_at_a_word() {
        // Short text: only the whitespace fold changes.
        assert_eq!(
            cap_description("  Search   the web\n now ", 100),
            "Search the web now"
        );

        let long = "word ".repeat(100);
        let capped = cap_description(&long, 40);
        assert!(capped.chars().count() <= 40, "{capped}");
        assert!(capped.ends_with('…'), "{capped}");
        // The cut lands after a whole word, never mid-word.
        assert!(capped.trim_end_matches('…').ends_with("word"), "{capped}");
        assert!(!capped.contains("  "));

        // CJK has no spaces to break on: the cut keeps the window rather than
        // throwing it away.
        let cjk = "搜索网页".repeat(40);
        let capped = cap_description(&cjk, 30);
        assert!(capped.chars().count() <= 30, "{capped}");
        assert!(capped.ends_with('…'));

        assert_eq!(cap_description("anything", 0), "");
    }

    /// With `mcp_description_max_chars` set, every description in the schema
    /// is capped — the tool's own, a parameter's and one nested two levels
    /// down — while types, required lists and the server-name prefix stay.
    #[test]
    fn adapt_tool_for_llm_caps_every_description_in_the_schema() {
        let server = test_server();
        let long = "a very long description ".repeat(20);
        let tool = serde_json::json!({
            "type": "function",
            "function": {
                "name": "search",
                "description": long,
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "description": long },
                        "options": {
                            "type": "object",
                            "properties": {
                                "limit": { "type": "integer", "description": long }
                            }
                        }
                    },
                    "required": ["query"]
                }
            }
        });

        // Uncapped: verbatim, plus the `[MCP: name] ` prefix.
        let (_, _, full) = adapt_tool_for_llm(&server, &tool, false, None).expect("adapts");
        assert!(full["function"]["description"].as_str().unwrap().len() > 200);

        let (_, _, slim) = adapt_tool_for_llm(&server, &tool, false, Some(60)).expect("adapts");
        let description = slim["function"]["description"].as_str().unwrap();
        assert!(description.chars().count() <= 60, "{description}");
        assert!(description.starts_with("[MCP: Files] "), "{description}");
        for pointer in [
            "/function/parameters/properties/query/description",
            "/function/parameters/properties/options/properties/limit/description",
        ] {
            let text = slim
                .pointer(pointer)
                .and_then(|value| value.as_str())
                .expect(pointer);
            assert!(text.chars().count() <= 60, "{pointer}: {text}");
        }
        // The call contract is untouched.
        assert_eq!(
            slim["function"]["parameters"]["required"],
            serde_json::json!(["query"])
        );
        assert_eq!(
            slim["function"]["parameters"]["properties"]["options"]["properties"]["limit"]["type"],
            "integer"
        );
    }
}

