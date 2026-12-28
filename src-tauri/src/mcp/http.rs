use std::collections::HashMap;
use std::sync::Arc;
use super::stdio::*;
use super::types::*;
use crate::AppState;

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
pub(super) const SSE_CONNECT_TIMEOUT_SECS: u64 = 30;
pub(super) const SSE_RESPONSE_TIMEOUT_SECS: u64 = 60;

pub(super) struct SseFrame {
    pub(super) event: String,
    pub(super) data: String,
}

/// An established SSE session with an MCP server.
pub(super) struct SseSession {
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
    pub(super) async fn connect(server: &McpServer) -> Result<Self, String> {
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
    pub(super) async fn post_json(&self, body: &serde_json::Value) -> Result<(), String> {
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
    pub(super) async fn read_response(&mut self, expected_id: u64) -> Result<serde_json::Value, String> {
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
pub(super) fn find_sse_frame(buf: &[u8]) -> Option<(usize, usize)> {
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
pub(super) fn parse_sse_frame(raw: &[u8]) -> Option<SseFrame> {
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
pub(super) fn resolve_endpoint(base_url: &str, endpoint: &str) -> String {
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
pub(super) const HTTP_RESPONSE_TIMEOUT_SECS: u64 = 60;

/// Canonical `initialize` request used by every transport handshake.
pub(super) fn init_request_json() -> serde_json::Value {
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
pub(super) fn server_name_from_init(resp: &serde_json::Value) -> String {
    resp["result"]["serverInfo"]["name"]
        .as_str()
        .unwrap_or("unknown")
        .to_string()
}

/// Read JSON-RPC messages from an SSE byte stream until the one with
/// `expected_id` arrives. Notifications and non-JSON frames are skipped.
/// Shared by the SSE session and the streamable-HTTP transport.
pub(super) async fn read_jsonrpc_from_sse_stream(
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
pub(super) async fn read_jsonrpc_response_from_http(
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
pub(super) async fn http_post_jsonrpc(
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
pub(super) struct StreamHttpSession {
    pub(super) url: String,
    pub(super) auth_token: String,
    pub(super) session_id: Option<String>,
    pub(super) client: reqwest::Client,
}

impl StreamHttpSession {
    pub(super) fn new(server: &McpServer) -> Result<Self, String> {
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
    pub(super) async fn request(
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
    pub(super) async fn initialize(&mut self) -> Result<String, String> {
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
///
/// This is the live path — the panel's and `mcp_self`'s validation always asks
/// the server itself — and every live result refreshes the cross-turn cache
/// (`mcp/cache.rs`) so the next turn does not have to handshake again.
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
    super::cache::store_server_tools(state, server, &result);
    log_tools_list_result(state, server, &result, None);
    result
}

/// `get_server_tools` through a private pool (a chat turn's base or an `llm`
/// sub-agent task): stdio servers use the owner's own processes, so the
/// panel's warmup pool and other turns are never shared.
pub async fn get_server_tools_in(
    state: &AppState,
    session: &McpSession,
    server: &McpServer,
    owner: &str,
) -> Result<Vec<serde_json::Value>, String> {
    let prefix = format!("[{owner}] ");
    // A server is validated live once (the startup warmup, or the first use
    // after its config fingerprint / `mcp_revision` changed); every later
    // turn reuses the cached list and opens no connection or stdio process
    // just to advertise tools. The stdio process is spawned lazily by the
    // first `tools/call` that actually needs it (`McpSession::ensure`).
    if let Some(cached) = super::cache::cached_server_tools(state, server) {
        match &cached {
            Ok(tools) => append_mcp_log(
                state,
                &server.id,
                McpLogLevel::Info,
                format!("{prefix}tools/list cache hit: {} tools", tools.len()),
            ),
            Err(err) => append_mcp_log(
                state,
                &server.id,
                McpLogLevel::Error,
                format!("{prefix}tools/list cached failure: {err}"),
            ),
        }
        return cached;
    }
    append_mcp_log(
        state,
        &server.id,
        McpLogLevel::Info,
        format!("{prefix}Requested tools/list"),
    );
    let result = match server.transport {
        // Only the stdio transport has a process to look after: the others
        // open a connection per call and must not wait on this session at all.
        McpTransport::Stdio => session.get_tools(state, server, Some(owner)).await,
        McpTransport::Sse => get_tools_sse(server).await,
        McpTransport::Http => get_tools_http(server).await,
        McpTransport::StreamHttp => get_tools_stream_http(server).await,
    };
    super::cache::store_server_tools(state, server, &result);
    log_tools_list_result(state, server, &result, Some(owner));
    result
}

pub(super) fn log_tools_list_result(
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

pub(super) async fn get_tools_stdio_in(
    state: &AppState,
    pool: &mut HashMap<String, Arc<tokio::sync::Mutex<StdioProcessHandle>>>,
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

pub(super) async fn get_tools_sse(server: &McpServer) -> Result<Vec<serde_json::Value>, String> {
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

pub(super) async fn get_tools_http(server: &McpServer) -> Result<Vec<serde_json::Value>, String> {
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

pub(super) async fn get_tools_stream_http(server: &McpServer) -> Result<Vec<serde_json::Value>, String> {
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
pub(super) fn convert_mcp_tools(mcp_tools: Vec<serde_json::Value>) -> Vec<serde_json::Value> {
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

