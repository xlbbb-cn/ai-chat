use std::collections::HashMap;
use std::sync::Arc;
use super::http::*;
use super::stdio::*;
use std::path::Path;
use super::types::*;
use crate::AppState;

/// Provider limit for one advertised function name.
pub(super) const FN_NAME_MAX: usize = 64;
/// Hex digits of the server-id hash inside an advertised name. Eight hex
/// characters (32 bits) separate a few dozen servers with room to spare, and
/// every character saved here is one more the tool name keeps.
pub(super) const FN_SERVER_HASH_LEN: usize = 8;
/// Longest server-hash segment used to break a collision: the width of the
/// full 64-bit id hash.
pub(super) const FN_SERVER_HASH_MAX: usize = 16;
/// How much the server-hash segment grows per collision round.
pub(super) const FN_SERVER_HASH_STEP: usize = 2;
/// Hex digits appended when a tool name has to be shortened.
pub(super) const FN_NAME_DIGEST_LEN: usize = 6;

/// A short, stable hex digest, left-truncated to `len` characters.
pub(super) fn short_hash(value: &str, len: usize) -> String {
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
pub(super) fn fn_name_of(server_id: &str, actual_name: &str, hash_len: usize) -> String {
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
///
/// `description_max_chars` is `config.mcp_description_max_chars`: when set,
/// every `description` in the schema is capped (see [`cap_description`]);
/// `None` advertises the server's schema verbatim.
pub fn adapt_tool_for_llm(
    server: &McpServer,
    tool: &serde_json::Value,
    background: bool,
    description_max_chars: Option<usize>,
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

    // Trim the schema's prose when configured. `description` strings — the
    // tool's own and every parameter's — are what a verbose server spends its
    // tokens on (firecrawl in this repo: 44 tools, ~30K schema tokens, four
    // calls in 1,976 requests); names, types, enums, defaults and required
    // lists are the call contract and stay exactly as the server wrote them.
    if let Some(max_chars) = description_max_chars {
        if let Some(function) = openai_tool.get_mut("function") {
            if let Some(description) = function
                .get("description")
                .and_then(|value| value.as_str())
                .map(str::to_string)
            {
                function["description"] =
                    serde_json::json!(cap_description(&description, max_chars));
            }
            if let Some(parameters) = function.get_mut("parameters") {
                cap_schema_descriptions(parameters, max_chars);
            }
        }
    }

    Some((fn_name, actual_name, openai_tool))
}

/// Collapse whitespace in `text` and cut it to at most `max_chars`
/// characters, ending at a sentence end or word boundary with an ellipsis.
///
/// Deterministic by construction: the schema sits at the head of the cached
/// request prefix, so the same input must always give the same bytes.
pub fn cap_description(text: &str, max_chars: usize) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= max_chars {
        return collapsed;
    }
    if max_chars == 0 {
        return String::new();
    }
    // Reserve one character for the ellipsis.
    let budget = max_chars - 1;
    let head: String = collapsed.chars().take(budget).collect();
    // Back up to the last sentence end or space inside the window — but only
    // if that keeps most of it: CJK text has no spaces to break on, and a
    // single long token is better cut mid-word than thrown away.
    let boundary = head.char_indices().rev().find_map(|(index, ch)| match ch {
        ' ' => Some(index),
        '.' | '!' | '?' | ';' | '。' | '！' | '？' | '；' => Some(index + ch.len_utf8()),
        _ => None,
    });
    let keep = match boundary {
        Some(index) if index >= budget / 2 => &head[..index],
        _ => head.as_str(),
    };
    format!("{}…", keep.trim_end())
}

/// Cap every `description` string inside a JSON schema, in place — nested
/// `properties`, `items`, `anyOf` / `oneOf` / `allOf` and anything else in the
/// tree. Only `description` is touched; the rest of the schema is the call
/// contract.
pub(super) fn cap_schema_descriptions(value: &mut serde_json::Value, max_chars: usize) {
    match value {
        serde_json::Value::Object(map) => {
            if let Some(serde_json::Value::String(text)) = map.get("description") {
                let capped = cap_description(text, max_chars);
                map.insert("description".to_string(), serde_json::Value::String(capped));
            }
            for child in map.values_mut() {
                cap_schema_descriptions(child, max_chars);
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                cap_schema_descriptions(item, max_chars);
            }
        }
        _ => {}
    }
}

/// Prompt cost of one adapted tool's function entry: one tool, the JSON
/// characters of the entry and its `estimate_text_tokens` count — the same
/// measure `estimate_prompt_tokens` applies to the `tools` array.
pub fn schema_cost_of(tool: &serde_json::Value) -> McpSchemaCost {
    let json = tool.to_string();
    McpSchemaCost {
        tools: 1,
        tokens: crate::llm_complete::estimate_text_tokens(&json),
        chars: json.chars().count(),
    }
}

/// Sum of [`schema_cost_of`] over a batch — the cost of one server's tools.
pub fn schema_cost(tools: &[serde_json::Value]) -> McpSchemaCost {
    let mut total = McpSchemaCost::default();
    for tool in tools {
        total.add(schema_cost_of(tool));
    }
    total
}

/// Did an MCP call fail because the server did not answer in time?
///
/// Every timeout this module produces names itself in the message (`MCP stdio
/// timeout`, `Timed out after Ns waiting for the JSON-RPC response`, `HTTP
/// request timed out`, `POST … timed out`, `Initialize timed out after 30s`),
/// and no other failure does. A timeout is a property of the moment, not of
/// the tool: the same call can succeed a moment later or in the background
/// (600 s budget). The caller uses this to keep it out of the failure guard
/// (`ToolResult::transient`) and to tell the model what to do instead.
pub fn is_timeout_error(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("timed out") || lower.contains("timeout")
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
/// caps it at `request_timeout()` (120 s by default). A slow *background* call
/// on it would block the next request's `tools/list` — exactly the stall
/// background execution exists to avoid. A stdio background call therefore gets its own short-lived process;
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


pub(super) async fn invoke_tool_stdio_isolated(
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
pub(super) async fn wait_cancelled(flag: &std::sync::atomic::AtomicBool) {
    use std::sync::atomic::Ordering;
    while !flag.load(Ordering::SeqCst) {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
}

/// `invoke_mcp_tool` through a private pool (a chat turn's base or an `llm`
/// sub-agent task): stdio calls go through the owner's own process pool.
pub async fn invoke_mcp_tool_in(
    state: &AppState,
    session: &McpSession,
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
        // Only stdio needs the session's own process; SSE / HTTP / streamable
        // HTTP open a connection per call and run in parallel without it.
        McpTransport::Stdio => {
            session
                .call_tool(state, server, tool_name, arguments, Some(owner))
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

pub(super) fn log_mcp_call_result(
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

pub(super) async fn invoke_tool_stdio_in(
    state: &AppState,
    pool: &mut HashMap<String, Arc<tokio::sync::Mutex<StdioProcessHandle>>>,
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

pub(super) async fn invoke_tool_sse(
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

pub(super) async fn invoke_tool_http(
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

pub(super) async fn invoke_tool_stream_http(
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
pub(super) fn extract_tool_result(result: &serde_json::Value) -> String {
    let body = extract_tool_result_text(result);
    if result["isError"].as_bool() == Some(true) {
        return format!("MCP tool error: {body}");
    }
    body
}

/// The readable body of a tools/call result, `isError` aside.
pub(super) fn extract_tool_result_text(result: &serde_json::Value) -> String {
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

