//! Shared HTTP clients for upstream requests.
//!
//! One place owns the timeouts, so the model catalogue (`model_metadata`), the
//! chat stream (`llm_client`) and the sub-agents cannot drift apart — and one
//! place owns the *instances*: each policy below is built once per process and
//! handed out as a clone.
//!
//! ## Why the clients are cached
//!
//! `reqwest::Client` is a handle on a connection pool. Building one per call
//! site means a fresh, empty pool: the first request over it pays TCP +
//! TLS before the first byte, on every call. Measured here: the chat turn built
//! one per turn and the sub-agent client one per mission, so a conversation
//! that starts a new turn every few seconds re-handshook against the gateway
//! each time, and two concurrent turns could not share a connection at all.
//! A process-wide instance keeps the pool warm, lets concurrent requests
//! multiplex over one HTTP/2 connection, and makes `max_concurrent_turns`
//! cheap in sockets. `Client` is `Arc`-backed, so a clone is refcount + a few
//! bytes; every caller keeps cloning what it already cloned before.
//!
//! Cached here means *built once*, not *configured per call*: the policy is a
//! property of the purpose (streaming vs. short request), never of the caller.
//! Do not add per-call headers or timeouts by building a variant — put them on
//! the `RequestBuilder`, or add a third policy with its own slot.

use reqwest::{Client, ClientBuilder};
use std::sync::OnceLock;
use std::time::Duration;

/// The app's identifying `User-Agent`: `rabbit-chat-studio/<version>`.
///
/// Lowercase ASCII by HTTP convention (the display name stays `Rabbit Chat
/// Studio`). The version is baked in from `Cargo.toml` at build time, so it
/// always matches the binary that sent the request — there is no runtime
/// "unknown version" case to fall back on. Used by the cloud-agent /
/// sub-agent clients ([`build_agent_client`]) and by the update check
/// (`crate::update`). The chat stream does not use this constant: it names
/// itself with the display name instead (`Rabbit Chat Studio v<version>`,
/// `crate::llm_client::STREAM_USER_AGENT`), so a gateway can still tell
/// background agent traffic apart from the conversation.
pub(crate) const APP_USER_AGENT: &str = concat!("rabbit-chat-studio/", env!("CARGO_PKG_VERSION"));

/// Transport policy shared by the streaming clients below: no total
/// request timeout (see [`build_stream_client`]), liveness per read, and
/// keep-alive / pool idle tuned for a desktop chat app.
fn stream_policy(builder: ClientBuilder) -> ClientBuilder {
    builder
        .connect_timeout(Duration::from_secs(12))
        .read_timeout(Duration::from_secs(120))
        .pool_idle_timeout(Duration::from_secs(90))
        .tcp_keepalive(Duration::from_secs(60))
}

/// Return the cached client in `slot`, building it on first use.
///
/// A failed build is not cached: the slot stays empty and the next caller
/// retries, so a transient TLS-backend problem does not poison the process.
/// Two threads racing here can each build a client; the first one to land in
/// the slot wins and the loser is dropped — both are equivalent, and dropping
/// an unused pool costs nothing.
fn cached(
    slot: &'static OnceLock<Client>,
    build: impl FnOnce() -> Result<Client, String>,
) -> Result<Client, String> {
    if let Some(client) = slot.get() {
        return Ok(client.clone());
    }
    let fresh = build()?;
    match slot.set(fresh.clone()) {
        Ok(()) => Ok(fresh),
        Err(_) => Ok(slot.get().cloned().unwrap_or(fresh)),
    }
}

/// Client for short, non-streaming requests (`/models`, catalogue fetches).
pub(crate) fn build_http_client() -> Result<Client, String> {
    static SHORT: OnceLock<Client> = OnceLock::new();
    cached(&SHORT, || {
        Client::builder()
            .connect_timeout(Duration::from_secs(12))
            .timeout(Duration::from_secs(300))
            .pool_idle_timeout(Duration::from_secs(90))
            .tcp_keepalive(Duration::from_secs(60))
            .build()
            .map_err(|e| format!("Failed to build HTTP client: {e}"))
    })
}

/// Client for streaming chat requests.
///
/// Unlike [`build_http_client`] there is NO total request timeout: reqwest's
/// `timeout` covers the whole response body, which for an SSE stream is the
/// entire generation — a thinking model (or a slow relay) that streams longer
/// than the limit died mid-answer no matter how healthy the connection was.
/// Liveness is enforced per read instead: `read_timeout` fails when no bytes
/// arrive for the interval, so a stalled upstream errors quickly (and retries)
/// while a slow-but-alive stream may run arbitrarily long. Every caller that
/// runs `stream_llm_request` must use this builder.
///
/// Process-wide since the pool is the point: the chat turn, the context
/// compressor, the tool-call follow-ups and the background callers all get the
/// same warm pool, so a new turn does not re-handshake and concurrent turns
/// multiplex instead of opening their own connections.
pub(crate) fn build_stream_client() -> Result<Client, String> {
    static STREAM: OnceLock<Client> = OnceLock::new();
    cached(&STREAM, || {
        stream_policy(Client::builder())
            .build()
            .map_err(|e| format!("Failed to build HTTP client: {e}"))
    })
}

/// Client for sub-agent LLM calls (planner, executor, supervisor and their
/// capability checks).
///
/// Same transport policy as [`build_stream_client`] — sub-agent calls are
/// streamed too — plus [`APP_USER_AGENT`] so a provider or gateway sees who
/// sent the request instead of a nameless reqwest client. A separate slot, not
/// a header on the stream client: the UA is what distinguishes agent traffic
/// from the conversation, so the two must not share a pool.
pub(crate) fn build_agent_client() -> Result<Client, String> {
    static AGENT: OnceLock<Client> = OnceLock::new();
    cached(&AGENT, || {
        stream_policy(Client::builder().user_agent(APP_USER_AGENT))
            .build()
            .map_err(|e| format!("Failed to build HTTP client: {e}"))
    })
}

/// Client for backup transfers (WebDAV upload and download, `crate::storage`).
///
/// Same transport policy as [`build_stream_client`] — no total timeout, because
/// a large archive over a slow link may legitimately take minutes and reqwest's
/// `timeout` covers the whole body — plus [`APP_USER_AGENT`]. Redirects are NOT
/// followed: a WebDAV server that answers a PUT with a 302 would otherwise get
/// the method rewritten to GET and the upload silently lost.
pub(crate) fn build_transfer_client() -> Result<Client, String> {
    static TRANSFER: OnceLock<Client> = OnceLock::new();
    cached(&TRANSFER, || {
        stream_policy(Client::builder().user_agent(APP_USER_AGENT))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| format!("Failed to build HTTP client: {e}"))
    })
}

/// Client for the MCP transports (SSE stream, plain JSON-RPC POST, streamable
/// HTTP), process-wide for the same reason as the others: a POST per tool call
/// with a fresh client is a TLS handshake per tool call.
///
/// Deliberately *not* [`build_stream_client`]: that one enforces liveness with
/// `read_timeout`, which is right for a model stream and wrong for an MCP
/// session — a server may legitimately say nothing for minutes between events,
/// and a read timeout would tear down a healthy session. Deadlines here belong
/// to the caller (`STDIO_REQUEST_TIMEOUT_SECS`, `wait_cancelled`, the tool
/// timeout), which is where they already are.
pub(crate) fn build_mcp_client() -> Result<Client, String> {
    static MCP: OnceLock<Client> = OnceLock::new();
    cached(&MCP, || {
        Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .pool_idle_timeout(Duration::from_secs(90))
            .tcp_keepalive(Duration::from_secs(60))
            .build()
            .map_err(|e| format!("HTTP client: {e}"))
    })
}

#[cfg(test)]
mod tests {
    use super::{Client, APP_USER_AGENT};
    use std::sync::OnceLock;

    /// Lowercase ASCII and versioned: a gateway log line stays readable, and the
    /// version identifies the release that sent the request.
    #[test]
    fn app_user_agent_is_versioned_ascii() {
        assert_eq!(
            APP_USER_AGENT,
            format!("rabbit-chat-studio/{}", env!("CARGO_PKG_VERSION"))
        );
        assert!(APP_USER_AGENT.is_ascii());
        assert!(!APP_USER_AGENT.chars().any(|c| c.is_ascii_uppercase()));
    }

    /// The point of the slots: the SECOND caller does not build again. `reqwest`
    /// exposes no pool identity, so the build itself is what gets counted.
    #[test]
    fn cached_builds_once_per_slot() {
        static SLOT: OnceLock<Client> = OnceLock::new();
        let builds = std::cell::Cell::new(0u32);
        for _ in 0..3 {
            super::cached(&SLOT, || {
                builds.set(builds.get() + 1);
                Ok(Client::new())
            })
            .expect("client");
        }
        assert_eq!(builds.get(), 1);
    }

    /// A failed build must not be cached: the next turn retries instead of
    /// inheriting a broken transport for the life of the process.
    #[test]
    fn a_failed_build_leaves_the_slot_empty() {
        static SLOT: OnceLock<Client> = OnceLock::new();
        assert!(super::cached(&SLOT, || Err("boom".to_string())).is_err());
        assert!(SLOT.get().is_none());
        assert!(super::cached(&SLOT, || Ok(Client::new())).is_ok());
        assert!(SLOT.get().is_some());
    }

    /// Every policy still builds — the caching must not have introduced a
    /// builder that fails only on first use.
    #[test]
    fn every_policy_builds() {
        assert!(super::build_stream_client().is_ok());
        assert!(super::build_http_client().is_ok());
        assert!(super::build_agent_client().is_ok());
        assert!(super::build_mcp_client().is_ok());
        assert!(super::build_transfer_client().is_ok());
    }
}
