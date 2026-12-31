//! Durable per-agent conversation threads (PATCH v2.23).
//!
//! A sub-agent's conversation used to end with its task: every run started
//! from a fresh one-message working memory and the only continuity was the
//! per-mission `episodic_summary`, which the mission row reset each turn. A
//! thread gives each agent one durable conversation — keyed by `agent_id`,
//! kept across chats and tasks — and a run replays it as its context,
//! compressed the way the main chat is (same `llm_complete::context` pipeline:
//! split, structured summary, acceptance gate, mechanical fallback).
//!
//! Three additive tables (`db/mod.rs`): `agent_threads` (identity),
//! `agent_thread_messages` (one row per message; the OpenAI message object is
//! stored verbatim so the window replays as-is) and `agent_thread_summaries`
//! (the summary plus the id watermark `covered_until_id` up to which the
//! thread has been folded into it). Threads never live in `history`: that
//! table is listed as chat sessions and cannot hold `tool_calls` / tool
//! results.
//!
//! Isolation: a thread is the agent's private context. Cross-agent traffic
//! stays on mbus; nothing here touches shared memory or skills (a sub-agent
//! holds neither).

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use tauri::Manager;

use crate::AppState;

use super::{
    SubAgent, AGENT_CONTEXT_COMPRESSION_THRESHOLD, AGENT_MIN_RECENT_MESSAGES,
    AGENT_WORKING_MEMORY_MESSAGES,
};

/// One persisted thread message: the OpenAI message object plus the row id
/// that orders it and marks the summary watermark.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThreadMessage {
    pub id: i64,
    pub role: String,
    pub kind: String,
    /// The OpenAI message exactly as it went to the model: `role` + `content`
    /// (+ `tool_calls`, `tool_call_id`, `reasoning_content`, …).
    pub message: Value,
    /// Free-form JSON: `task_id` / `session_id` / `bus_id` for a task brief.
    pub meta: String,
    pub created_at: String,
}

/// The thread's compressed past.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ThreadSummary {
    pub summary: String,
    /// The highest `agent_thread_messages.id` folded into `summary` (0 = none).
    pub covered_until_id: i64,
    /// Anchored prefixes of the newest covered user/assistant messages (the
    /// same boundary record the chat session summary keeps).
    pub boundary_text: String,
    pub updated_at: String,
}

/// What `get_agent_thread` hands the UI: the summary plus the newest messages.
#[derive(Debug, Clone, Serialize)]
pub struct ThreadView {
    pub agent_id: String,
    pub agent_name: String,
    pub summary: Option<ThreadSummary>,
    pub messages: Vec<ThreadMessage>,
    /// Rows in the whole thread (not just the returned window).
    pub total: i64,
}

// ─── Storage ─────────────────────────────────────────────────────────────────

/// Make sure the agent has a thread row and keep its display name current.
pub(crate) fn ensure_thread(db: &Connection, agent: &SubAgent) -> Result<(), String> {
    db.execute(
        "INSERT INTO agent_threads (agent_id, agent_name) VALUES (?1, ?2) \
         ON CONFLICT(agent_id) DO UPDATE SET agent_name = excluded.agent_name, \
         updated_at = CURRENT_TIMESTAMP",
        params![agent.id, agent.name],
    )
    .map_err(|err| format!("ensure agent thread: {err}"))?;
    Ok(())
}

/// Append one message to the agent's thread; returns the new row id.
pub(crate) fn append_thread_message(
    db: &Connection,
    agent_id: &str,
    role: &str,
    kind: &str,
    message: &Value,
    meta: Option<&Value>,
) -> Result<i64, String> {
    let content = serde_json::to_string(message)
        .map_err(|err| format!("serialize agent thread message: {err}"))?;
    let meta_text = meta.map(Value::to_string).unwrap_or_default();
    db.execute(
        "INSERT INTO agent_thread_messages (agent_id, role, kind, content, meta) \
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![agent_id, role, kind, content, meta_text],
    )
    .map_err(|err| format!("append agent thread message: {err}"))?;
    Ok(db.last_insert_rowid())
}

pub(crate) fn load_thread_summary(
    db: &Connection,
    agent_id: &str,
) -> Result<Option<ThreadSummary>, String> {
    db.query_row(
        "SELECT summary, covered_until_id, boundary_text, COALESCE(updated_at, '') \
         FROM agent_thread_summaries WHERE agent_id = ?1",
        params![agent_id],
        |row| {
            Ok(ThreadSummary {
                summary: row.get(0)?,
                covered_until_id: row.get(1)?,
                boundary_text: row.get(2)?,
                updated_at: row.get(3)?,
            })
        },
    )
    .optional()
    .map_err(|err| format!("load agent thread summary: {err}"))
}

pub(crate) fn save_thread_summary(
    db: &Connection,
    agent_id: &str,
    summary: &str,
    covered_until_id: i64,
    boundary_text: &str,
) -> Result<(), String> {
    db.execute(
        "INSERT INTO agent_thread_summaries \
           (agent_id, summary, covered_until_id, boundary_text, updated_at) \
         VALUES (?1, ?2, ?3, ?4, CURRENT_TIMESTAMP) \
         ON CONFLICT(agent_id) DO UPDATE SET summary = excluded.summary, \
           covered_until_id = excluded.covered_until_id, \
           boundary_text = excluded.boundary_text, updated_at = CURRENT_TIMESTAMP",
        params![agent_id, summary, covered_until_id, boundary_text],
    )
    .map_err(|err| format!("save agent thread summary: {err}"))?;
    Ok(())
}

fn row_to_thread_message(row: &rusqlite::Row<'_>) -> rusqlite::Result<ThreadMessage> {
    let raw: String = row.get(3)?;
    Ok(ThreadMessage {
        id: row.get(0)?,
        role: row.get(1)?,
        kind: row.get(2)?,
        message: serde_json::from_str(&raw).unwrap_or(Value::Null),
        meta: row.get(4)?,
        created_at: row.get(5)?,
    })
}

/// Every persisted message after the summary watermark, oldest first — the
/// verbatim window a run replays as its working memory.
pub(crate) fn load_thread_window(
    db: &Connection,
    agent_id: &str,
    after_id: i64,
) -> Result<Vec<ThreadMessage>, String> {
    let mut stmt = db
        .prepare(
            "SELECT id, role, kind, content, meta, COALESCE(created_at, '') \
             FROM agent_thread_messages WHERE agent_id = ?1 AND id > ?2 ORDER BY id",
        )
        .map_err(|err| format!("prepare agent thread window: {err}"))?;
    let rows = stmt
        .query_map(params![agent_id, after_id], row_to_thread_message)
        .map_err(|err| format!("query agent thread window: {err}"))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|err| format!("read agent thread window: {err}"))
}

/// The thread as the UI shows it: the summary, the newest `limit` messages
/// (oldest first) and the total row count.
pub(crate) fn load_thread_view(
    db: &Connection,
    agent_id: &str,
    limit: usize,
) -> Result<ThreadView, String> {
    let agent_name: String = db
        .query_row(
            "SELECT agent_name FROM agent_threads WHERE agent_id = ?1",
            params![agent_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|err| format!("read agent thread name: {err}"))?
        .unwrap_or_default();
    let total: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM agent_thread_messages WHERE agent_id = ?1",
            params![agent_id],
            |row| row.get(0),
        )
        .map_err(|err| format!("count agent thread: {err}"))?;
    let limit = limit.clamp(1, 2000) as i64;
    let mut stmt = db
        .prepare(
            "SELECT id, role, kind, content, meta, COALESCE(created_at, '') FROM ( \
                SELECT id, role, kind, content, meta, created_at \
                FROM agent_thread_messages WHERE agent_id = ?1 ORDER BY id DESC LIMIT ?2 \
             ) ORDER BY id ASC",
        )
        .map_err(|err| format!("prepare agent thread view: {err}"))?;
    let messages = stmt
        .query_map(params![agent_id, limit], row_to_thread_message)
        .map_err(|err| format!("query agent thread view: {err}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| format!("read agent thread view: {err}"))?;
    Ok(ThreadView {
        agent_id: agent_id.to_string(),
        agent_name,
        summary: load_thread_summary(db, agent_id)?,
        messages,
        total,
    })
}

// ─── Request assembly ────────────────────────────────────────────────────────

/// The messages a thread run sends: static system prompt, the thread summary
/// (when the thread has one, framed with the thread summary shell — no
/// `history_recall` / memory pointers), the verbatim window, the mission
/// snapshot as the tail. Mirrors `build_agent_messages` plus the summary slot
/// the chat session uses.
pub(crate) fn build_thread_agent_messages(
    static_system_prompt: &str,
    summary: Option<&ThreadSummary>,
    working_memory: &[Value],
    snapshot_prompt: &str,
) -> Vec<Value> {
    let mut messages = Vec::with_capacity(working_memory.len() + 3);
    messages.push(json!({ "role": "system", "content": static_system_prompt }));
    if let Some(summary) = summary.filter(|row| !row.summary.trim().is_empty()) {
        messages.push(json!({
            "role": "user",
            "content": crate::llm_complete::render_thread_summary_message_body(&summary.summary),
        }));
    }
    messages.extend(working_memory.iter().cloned());
    // A task run always ends with the mission snapshot; a private chat turn
    // has no mission, so it passes an empty snapshot and the tail is skipped.
    if !snapshot_prompt.is_empty() {
        messages.push(json!({ "role": "system", "content": snapshot_prompt }));
    }
    messages
}

// ─── Compression ─────────────────────────────────────────────────────────────

/// Everything one compression pass needs from the running request.
pub(crate) struct ThreadCompression<'a> {
    pub(crate) app: &'a tauri::AppHandle,
    pub(crate) client: &'a reqwest::Client,
    pub(crate) url: &'a str,
    pub(crate) api_key: &'a str,
    pub(crate) headers: &'a [(String, String)],
    pub(crate) model: &'a str,
    pub(crate) session_id: &'a str,
    pub(crate) cancelled: &'a std::sync::atomic::AtomicBool,
    pub(crate) agent_id: &'a str,
}

/// Compress the live thread window when the context budget (the chat's
/// `CONTEXT_COMPRESSION_THRESHOLD` ratio over the agent's context window) or
/// the message ceiling says so. Same pipeline as the main chat — `compress_prepare`
/// splits, the structured summarizer runs through the acceptance gate, a
/// refused/failed answer falls back to the mechanical ledger — but with no
/// memory archive: a sub-agent holds no memory tool, so the older messages
/// stay in `agent_thread_messages` and only the watermark moves.
///
/// `working_memory` / `working_ids` lose the summarized prefix; `summary`
/// becomes the new persisted row (reloaded so `updated_at` is the DB's).
/// Returns `true` when the watermark moved.
pub(crate) async fn compress_thread_if_needed(
    ctx: &ThreadCompression<'_>,
    static_system_prompt: &str,
    snapshot_prompt: &str,
    context_budget: usize,
    working_memory: &mut Vec<Value>,
    working_ids: &mut Vec<i64>,
    summary: &mut Option<ThreadSummary>,
) -> Result<bool, String> {
    let candidate = build_thread_agent_messages(
        static_system_prompt,
        summary.as_ref(),
        working_memory,
        snapshot_prompt,
    );
    let estimated_tokens = super::estimate_message_tokens(&candidate);
    let threshold = (context_budget as f32 * AGENT_CONTEXT_COMPRESSION_THRESHOLD) as usize;
    let should_compress = working_memory.len() > AGENT_WORKING_MEMORY_MESSAGES
        || estimated_tokens >= threshold.max(1);
    if !should_compress {
        return Ok(false);
    }

    // A refused split leaves the window exactly as it was (the chat's
    // `compress_prepare` is read-only when it returns None).
    let Some(split) = crate::llm_complete::compress_prepare(
        working_memory,
        AGENT_MIN_RECENT_MESSAGES,
        crate::llm_complete::CompressionTrigger::Window,
    ) else {
        return Ok(false);
    };
    // `working_memory` holds the thread window only (the static system prompt
    // and the snapshot tail sit outside it) and carries no summary message —
    // the summary travels in `summary`. So `older` is exactly the prefix of
    // the working window and indexes straight into `working_ids`.
    let older_len = split.older.len();
    if older_len == 0 || older_len > working_ids.len() {
        return Ok(false);
    }

    let transcript = crate::llm_complete::cap_transcript(
        &crate::llm_complete::build_summary_transcript(&split.older),
        crate::llm_complete::context_summary_input_chars(context_budget as u32),
    );
    let existing = summary
        .as_ref()
        .map(|row| row.summary.clone())
        .or_else(|| split.existing_summary_body.clone())
        .filter(|text| !text.trim().is_empty());

    let compressor = crate::llm_complete::ContextCompressor {
        app: ctx.app,
        client: ctx.client,
        url: ctx.url,
        api_key: ctx.api_key,
        model: ctx.model,
        headers: ctx.headers,
        cancelled: ctx.cancelled,
        session_id: Some(ctx.session_id),
    };
    let (llm_summary, _usage) = compressor.summarize(&transcript, existing.as_deref()).await;
    let merged = match llm_summary {
        Some(text) => text,
        None => {
            let new_lines = crate::llm_complete::summarize_older_mechanically(&split.older);
            if new_lines.is_empty() {
                return Ok(false);
            }
            crate::llm_complete::merge_summary_lines(existing.as_deref(), &new_lines)
        }
    };

    // Watermark: the last PERSISTED id among the summarized messages. A 0 id
    // is a backend nudge that never reached the thread — skipped.
    let covered_until_id = working_ids
        .iter()
        .take(older_len)
        .rev()
        .find(|id| **id > 0)
        .copied()
        .unwrap_or(0);
    let next = ThreadSummary {
        summary: merged,
        covered_until_id,
        boundary_text: split.boundary_text.clone(),
        updated_at: String::new(),
    };

    {
        let state = ctx.app.state::<AppState>();
        let db = state
            .db
            .lock()
            .map_err(|err| format!("lock database for thread summary: {err}"))?;
        save_thread_summary(
            &db,
            ctx.agent_id,
            &next.summary,
            next.covered_until_id,
            &next.boundary_text,
        )?;
        *summary = load_thread_summary(&db, ctx.agent_id)?.or(Some(next));
        let _ = db.execute(
            "UPDATE agent_threads SET updated_at = CURRENT_TIMESTAMP WHERE agent_id = ?1",
            params![ctx.agent_id],
        );
    }

    working_memory.drain(..older_len);
    working_ids.drain(..older_len);
    Ok(true)
}

// ─── Serialization ───────────────────────────────────────────────────────────

static THREAD_LOCKS: OnceLock<std::sync::Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> =
    OnceLock::new();

/// One run per agent at a time: the thread is the agent's only context, so two
/// concurrent runs (the planner may dispatch the same agent twice in one
/// batch) would interleave their messages. Waiters queue in arrival order;
/// the returned guard is held for the whole run.
pub(crate) async fn lock_agent_thread(agent_id: &str) -> tokio::sync::OwnedMutexGuard<()> {
    let lock = {
        let registry =
            THREAD_LOCKS.get_or_init(|| std::sync::Mutex::new(HashMap::new()));
        let mut map = registry.lock().unwrap_or_else(|poison| poison.into_inner());
        Arc::clone(
            map.entry(agent_id.to_string())
                .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(()))),
        )
    };
    lock.lock_owned().await
}

// ─── Private chat turn (PATCH v2.24) ─────────────────────────────────────────

/// Model rounds a private chat turn may spend before it stops. A task run has
/// the agent's own `max_iterations`; a chat turn is interactive, so it gets a
/// fixed, modest ceiling.
const CHAT_TURN_MAX_ROUNDS: u32 = 16;

/// What a run replays from the thread: the summary plus every persisted
/// message after its watermark (oldest first), ids parallel to messages.
fn load_run_window(
    db: &Connection,
    agent_id: &str,
) -> Result<(Option<ThreadSummary>, Vec<Value>, Vec<i64>), String> {
    let summary = load_thread_summary(db, agent_id)?;
    let after = summary
        .as_ref()
        .map(|row| row.covered_until_id)
        .unwrap_or(0);
    let window = load_thread_window(db, agent_id, after)?;
    let ids = window.iter().map(|row| row.id).collect();
    let messages = window.into_iter().map(|row| row.message).collect();
    Ok((summary, messages, ids))
}

/// Append one chat-turn message to the thread (best effort, like the task
/// run's helper: a storage failure leaves the message in working memory only
/// and returns 0, which the compression watermark skips).
fn append_chat_row(
    app: &tauri::AppHandle,
    agent_id: &str,
    kind: &str,
    message: &Value,
    session_id: &str,
) -> i64 {
    let state = app.state::<AppState>();
    let Ok(db) = state.db.lock() else {
        return 0;
    };
    let role = message["role"].as_str().unwrap_or("assistant");
    let meta = json!({ "session_id": session_id });
    match append_thread_message(
        &db,
        agent_id,
        role,
        kind,
        message,
        Some(&meta),
    ) {
        Ok(id) => {
            // The row fans out on the agent's thread route the moment it
            // lands (PATCH v2.26): the room / thread block append it without
            // a reload.
            super::mbus::route_row(
                app,
                session_id,
                agent_id,
                super::mbus::thread_row_value(id, role, kind, message, Some(&meta)),
            );
            id
        }
        Err(err) => {
            super::log_agent_event(app, "WARN", format!("agent chat thread append failed: {err}"));
            0
        }
    }
}

/// Append the hand-off (`final`) row of a task run and fan it out on the
/// agent's thread route (PATCH v2.26). Returns the row id (`0` = a storage
/// failure left the report unrouted).
pub(crate) fn append_task_final_row(
    app: &tauri::AppHandle,
    session_id: &str,
    agent_id: &str,
    task_id: &str,
    content: &str,
) -> i64 {
    let message = json!({ "role": "assistant", "content": content });
    let meta = json!({ "task_id": task_id, "session_id": session_id });
    let state = app.state::<AppState>();
    let id = match state.db.lock() {
        Ok(db) => match append_thread_message(
            &db,
            agent_id,
            "assistant",
            "final",
            &message,
            Some(&meta),
        ) {
            Ok(id) => id,
            Err(err) => {
                super::log_agent_event(app, "WARN", format!("agent thread append failed: {err}"));
                0
            }
        },
        Err(_) => 0,
    };
    if id > 0 {
        super::mbus::route_row(
            app,
            session_id,
            agent_id,
            super::mbus::thread_row_value(id, "assistant", "final", &message, Some(&meta)),
        );
    }
    id
}

/// One private chat turn (PATCH v2.24): the user's message lands as a `chat`
/// row in the agent's thread and the agent runs on that thread alone — no
/// mission, no mission tools, no snapshot, no mbus, no MCP. Its own system
/// prompt and its own (isolated) tools, against the combined context a task
/// run replays (`summarize`d past + window), compressed by the same
/// `compress_thread_if_needed`.
///
/// Serialized with task runs by the per-agent lock. `send_agent_chat` spawns
/// this detached: the composer returns at once, and the reply streams to the
/// UI on the agent's mbus route (`agent-mbus-route`: turn-start, token /
/// reasoning deltas, row, turn-end — PATCH v2.26) instead of through a poll.
/// The closing answer is a `final` row; every intermediate assistant / tool
/// message is a `run` row.
pub(crate) async fn run_agent_chat_turn(
    app: &tauri::AppHandle,
    client: &reqwest::Client,
    config: &crate::AppConfig,
    session_id: &str,
    agent: &SubAgent,
    workspace_dir: std::path::PathBuf,
    text: &str,
    cancelled: &std::sync::atomic::AtomicBool,
) {
    use std::sync::atomic::Ordering;

    let _lock = lock_agent_thread(&agent.id).await;
    let route = super::mbus::thread_route(&agent.id);

    // The user's row first — the message is part of the thread whether or not
    // the model ends up answering.
    let chat_row = json!({ "role": "user", "content": text });
    let chat_meta = json!({ "session_id": session_id });
    let prepared = {
        let state = app.state::<AppState>();
        let Ok(db) = state.db.lock() else {
            return;
        };
        ensure_thread(&db, agent).and_then(|_| {
            let chat_id = append_thread_message(
                &db,
                &agent.id,
                "user",
                "chat",
                &chat_row,
                Some(&chat_meta),
            )?;
            let (summary, messages, ids) = load_run_window(&db, &agent.id)?;
            Ok((chat_id, summary, messages, ids))
        })
    };
    let (chat_id, mut summary, mut working_memory, mut thread_ids) = match prepared {
        Ok(loaded) => loaded,
        Err(err) => {
            super::log_agent_event(app, "WARN", format!("agent chat thread prep failed: {err}"));
            return;
        }
    };
    // The user's row and the turn start go out on the thread route at once:
    // the room draws the message the moment it lands, then the streaming
    // draft (PATCH v2.26).
    if chat_id > 0 {
        super::mbus::route_row(
            app,
            session_id,
            &agent.id,
            super::mbus::thread_row_value(chat_id, "user", "chat", &chat_row, Some(&chat_meta)),
        );
    }
    super::mbus::route_turn_start(app, session_id, &agent.id);

    let agent_tool_ids = super::sub_agent_tool_ids(agent);
    let mut workspace_context = String::new();
    if agent_tool_ids.iter().any(|tool| tool == "run_shell") {
        workspace_context = crate::tools::scripts::prompt_block(&workspace_dir, false);
    }
    let static_system_prompt = format!(
        "{}\n\nWorking directory: {} — `run_shell` and serve processes start here, while \
         `file_actions` paths stay relative to the workspace root ({}).",
        super::build_agent_static_system_prompt(agent, &workspace_context),
        workspace_dir.display(),
        workspace_dir.display(),
    );

    let mut tools_list = crate::tools::get_all_tools(&agent_tool_ids, false, false, false);
    super::drop_mcp_self(&mut tools_list);
    let disabled_tools = app
        .state::<AppState>()
        .tool_guard
        .disabled_tools(session_id);
    let req_tools: Vec<Value> = tools_list
        .iter()
        .filter(|tool| {
            tool["function"]["name"]
                .as_str()
                .map(|name| !disabled_tools.contains(name))
                .unwrap_or(true)
        })
        .cloned()
        .collect();

    let model = agent.model.as_deref().unwrap_or(&config.model);
    let headers = crate::llm_client::upstream_request_headers(config, session_id);
    let endpoint = config.endpoint_for(model);
    let url = crate::providers::resolve(
        model,
        endpoint.base_url,
        crate::providers::provider_override(config, model),
    )
    .chat_completions_url(endpoint.base_url);
    let context_budget = crate::llm_client::resolve_context_window(
        config,
        model,
        super::AGENT_DEFAULT_CONTEXT_WINDOW as u32,
    ) as usize;
    let max_complete_tokens = super::resolve_completion_limit(agent);
    let compression = ThreadCompression {
        app,
        client,
        url: &url,
        api_key: endpoint.api_key,
        headers: &headers,
        model,
        session_id,
        cancelled,
        agent_id: &agent.id,
    };

    let mut turn_error: Option<String> = None;
    for _round in 0..CHAT_TURN_MAX_ROUNDS {
        if cancelled.load(Ordering::SeqCst) {
            break;
        }
        if let Err(err) = compress_thread_if_needed(
            &compression,
            &static_system_prompt,
            "",
            context_budget,
            &mut working_memory,
            &mut thread_ids,
            &mut summary,
        )
        .await
        {
            super::log_agent_event(
                app,
                "WARN",
                format!("agent chat thread compression failed: {err}"),
            );
        }

        let mut messages =
            build_thread_agent_messages(&static_system_prompt, summary.as_ref(), &working_memory, "");
        crate::llm_client::sanitize_tool_pairs(&mut messages);
        let mut req_body = json!({
            "model": model,
            "messages": messages,
            "stream": true,
            "stream_options": { "include_usage": true },
        });
        crate::llm_client::apply_completion_token_limit(
            &mut req_body,
            Some(max_complete_tokens),
            Some(super::LLM_DEFAULT_MAX_TOKENS),
        );
        if let Some(temp) = agent.temperature {
            req_body["temperature"] = json!(temp);
        }
        crate::providers::apply_reasoning_config(&mut req_body, config, model, endpoint.base_url);
        if !req_tools.is_empty() {
            req_body["tools"] = json!(req_tools);
            req_body["tool_choice"] = json!("auto");
        }
        crate::llm_client::apply_parallel_tool_calls(
            &mut req_body,
            config.parallel_tools && config.max_parallel_tools > 1,
        );

        // No task events: a chat turn is not a mission task, so the activity
        // panel must not grow a card for it. The reply streams on the agent's
        // mbus route (PATCH v2.26) — `route` takes precedence over
        // token_event / reasoning_event in the stream layer — and every row
        // lands on the same route; the UI subscribes to `agent-mbus-route`.
        let streamed = crate::llm_client::stream_llm_request(
            app,
            client,
            &url,
            endpoint.api_key,
            req_body,
            cancelled,
            crate::llm_client::StreamOptions {
                token_event: crate::events::AGENT_TASK_TOKEN,
                task_id: None,
                session_id: Some(session_id),
                turn_id: None,
                reasoning_event: None,
                route: Some((&route, &agent.id)),
                emit_usage: false,
                emit_tokens: true,
                emit_errors: false,
                usage_max_tokens: None,
                headers: &headers,
                progress: None,
            },
        )
        .await;

        let sr = match streamed {
            Ok(sr) => sr,
            Err(err) => {
                super::log_agent_event(app, "WARN", format!("agent chat round failed: {err}"));
                turn_error = Some(err);
                break;
            }
        };

        if sr.tool_calls.is_empty() {
            if !sr.content.trim().is_empty() {
                let mut message = json!({ "role": "assistant", "content": sr.content.clone() });
                if !sr.reasoning_content.is_empty() {
                    message["reasoning_content"] = json!(sr.reasoning_content.as_str());
                }
                let id = append_chat_row(app, &agent.id, "final", &message, session_id);
                working_memory.push(message);
                thread_ids.push(id);
            }
            break;
        }

        let assistant_tcs: Vec<Value> = sr
            .tool_calls
            .iter()
            .map(|(id, name, args)| {
                json!({
                    "id": id,
                    "type": "function",
                    "function": { "name": name, "arguments": args },
                })
            })
            .collect();
        let mut assistant_msg = json!({
            "role": "assistant",
            "content": if sr.content.trim().is_empty() {
                Value::Null
            } else {
                Value::String(sr.content.clone())
            },
            "tool_calls": assistant_tcs,
        });
        if !sr.reasoning_content.is_empty() {
            assistant_msg["reasoning_content"] = json!(sr.reasoning_content.as_str());
        }
        let assistant_id = append_chat_row(app, &agent.id, "run", &assistant_msg, session_id);
        working_memory.push(assistant_msg);
        thread_ids.push(assistant_id);

        // Chat-turn tools run one at a time, in call order: no batching, no
        // mission tools (`mission_id: None`), no bus, no MCP, no skill root.
        for (call_id, name, args) in &sr.tool_calls {
            if cancelled.load(Ordering::SeqCst) {
                break;
            }
            let result = crate::tools::execute_tool(
                app,
                name,
                args,
                workspace_dir.clone(),
                config,
                None,
                None,
                Some(session_id),
                Some(call_id.as_str()),
                &[],
                None,
                Some(workspace_dir.as_path()),
            )
            .await;
            let tool_message = json!({
                "role": "tool",
                "tool_call_id": call_id,
                "content": result.text,
            });
            let tool_id = append_chat_row(app, &agent.id, "run", &tool_message, session_id);
            working_memory.push(tool_message);
            thread_ids.push(tool_id);
        }
    }

    // The turn is over (answered, cancelled or failed): the UI clears its
    // streaming draft; `error` is shown under the thread when set.
    super::mbus::route_turn_end(app, session_id, &agent.id, turn_error.as_deref());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_thread_route_id_and_row_shape() {
        assert_eq!(
            super::super::mbus::thread_route("reviewer"),
            "thread:reviewer"
        );
        // The live row matches `get_agent_thread`'s row shape: id, role, kind,
        // the message object, meta, and a blank created_at (the DB stamps it).
        let row = super::super::mbus::thread_row_value(
            7,
            "user",
            "chat",
            &json!({ "role": "user", "content": "hi" }),
            Some(&json!({ "session_id": "s1" })),
        );
        assert_eq!(row["id"], 7);
        assert_eq!(row["role"], "user");
        assert_eq!(row["kind"], "chat");
        assert_eq!(row["message"]["content"], "hi");
        assert!(row["meta"].as_str().unwrap().contains("s1"));
        assert_eq!(row["created_at"], "");
    }
}