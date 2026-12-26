//! What the Monitor panel reads: interaction queries, per-session statistics.

use super::*;

/// One sub-agent tool/MCP call as it goes into the interaction log.
pub struct AgentToolLog<'a> {
    /// The *parent* conversation: the Monitor is opened on a chat, and a
    /// mission's work belongs to the chat that asked for it.
    pub session_id: &'a str,
    pub agent_name: &'a str,
    pub mission_id: &'a str,
    pub task_id: &'a str,
    pub tool: &'a str,
    pub input: &'a str,
    pub output: &'a str,
    pub failed: bool,
    /// The call went to an MCP server, so its row is `mcp_response` /
    /// `mcp_call` instead of `tool_output` / `tool_error`.
    pub is_mcp: bool,
    pub duration_ms: i64,
}

/// Interaction type of one sub-agent call, in the vocabulary of the main chat's
/// dispatch path (see `TOOL_INTERACTION_TYPES`): `mcp_response` is the success
/// row of an MCP call and `mcp_call` its failure row.
fn agent_tool_interaction_type(is_mcp: bool, failed: bool) -> &'static str {
    match (is_mcp, failed) {
        (true, false) => "mcp_response",
        (true, true) => "mcp_call",
        (false, false) => "tool_output",
        (false, true) => "tool_error",
    }
}

/// Record one sub-agent tool/MCP call in the interaction log.
///
/// A mission's calls never pass through the main chat's dispatch path, so
/// without this the Monitor lists only main-chat tools while a mission's work
/// stays invisible — even with recording on. The row reuses the same types, so
/// the session report's tool count, failure count and ranking include missions;
/// `actor` is `agent:<name>` so the list still says who ran the call.
pub fn save_agent_tool_log(db: &Connection, call: &AgentToolLog<'_>) {
    let interaction_type = agent_tool_interaction_type(call.is_mcp, call.failed);
    let actor = format!("agent:{}", call.agent_name);
    let metadata = serde_json::json!({
        "agent": call.agent_name,
        "mission_id": call.mission_id,
        "task_id": call.task_id,
    })
    .to_string();
    let _ = save_interaction_log(
        db,
        call.session_id,
        interaction_type,
        &actor,
        call.tool,
        call.input,
        call.output,
        call.failed.then_some(call.output),
        call.duration_ms,
        Some(&metadata),
    );
}

/// Preview width of a list row. The Monitor shows one clamped line per side;
/// `get_interaction` carries the full payload for the detail pane.
const PREVIEW_CHARS: i64 = 150;
/// Error text shown under a row (the full text stays in the detail view).
const ERROR_PREVIEW_CHARS: i64 = 500;
/// Rows per session in the Monitor list.
const INTERACTION_PAGE: i64 = 500;

/// The Monitor's list query.
///
/// The previews are cut **in SQL** (`substr` counts characters for TEXT, so CJK
/// payloads are never split): reading the whole `input_data` / `output_data`
/// first and truncating in Rust pulled up to tens of megabytes per session and
/// held the shared connection for the whole copy.
pub fn query_interactions(
    conn: &rusqlite::Connection,
    session_id: &str,
) -> Result<Vec<InteractionLogRecord>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, COALESCE(session_id,''), COALESCE(interaction_type,''), \
             COALESCE(timestamp,''), COALESCE(actor,''), COALESCE(action_name,''), \
             substr(COALESCE(error_message,''),1,?2), COALESCE(duration_ms,0), \
             substr(COALESCE(input_data,''),1,?3), substr(COALESCE(output_data,''),1,?3), \
             substr(COALESCE(metadata,'{}'),1,4000) \
             FROM interaction_log \
             WHERE session_id = ?1 \
             ORDER BY id DESC LIMIT ?4",
        )
        .map_err(|e| e.to_string())?;

    let records = stmt
        .query_map(
            rusqlite::params![
                session_id,
                ERROR_PREVIEW_CHARS,
                PREVIEW_CHARS,
                INTERACTION_PAGE
            ],
            |row| {
                Ok(InteractionLogRecord {
                    id: row.get(0)?,
                    session_id: row.get(1)?,
                    interaction_type: row.get(2)?,
                    timestamp: row.get(3)?,
                    actor: row.get(4)?,
                    action_name: row.get(5)?,
                    error_message: row.get(6)?,
                    duration_ms: row.get(7)?,
                    input_preview: row.get(8)?,
                    output_preview: row.get(9)?,
                    metadata: row.get(10)?,
                })
            },
        )
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .collect();

    Ok(records)
}

pub(crate) fn list_interactions(
    session_id: String,
    state: tauri::State<'_, crate::AppState>,
) -> Result<Vec<InteractionLogRecord>, String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    query_interactions(&db, &session_id)
}

/// One row of the Monitor's detail pane, with the shared prompt head put back
/// in front of the part the row itself stores.
pub(crate) fn interaction_detail(
    db: &rusqlite::Connection,
    id: i64,
) -> Result<InteractionLogDetail, String> {
    let mut stmt = db
        .prepare(
            "SELECT id, COALESCE(session_id,''), COALESCE(interaction_type,''), \
             COALESCE(timestamp,''), COALESCE(actor,''), COALESCE(action_name,''), \
             COALESCE(input_data,''), COALESCE(output_data,''), \
             COALESCE(error_message,''), COALESCE(duration_ms,0), COALESCE(metadata,'{}'), \
             COALESCE(prompt_base,0), input_packed, output_packed \
             FROM interaction_log WHERE id = ?1",
        )
        .map_err(|e| e.to_string())?;

    let (mut detail, base, input_packed, output_packed): (
        InteractionLogDetail,
        i64,
        Option<Vec<u8>>,
        Option<Vec<u8>>,
    ) = stmt
        .query_row(rusqlite::params![id], |row| {
            Ok((
                InteractionLogDetail {
                    id: row.get(0)?,
                    session_id: row.get(1)?,
                    interaction_type: row.get(2)?,
                    timestamp: row.get(3)?,
                    actor: row.get(4)?,
                    action_name: row.get(5)?,
                    input_data: row.get(6)?,
                    output_data: row.get(7)?,
                    error_message: row.get(8)?,
                    duration_ms: row.get(9)?,
                    metadata: row.get(10)?,
                },
                row.get(11)?,
                row.get(12)?,
                row.get(13)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    detail.input_data = unpack_payload(Some(detail.input_data), input_packed);
    detail.output_data = unpack_payload(Some(detail.output_data), output_packed);
    detail.input_data = prompt_text(db, &detail.input_data, base, &detail.metadata);
    Ok(detail)
}

pub(crate) fn get_interaction(
    id: i64,
    state: tauri::State<'_, crate::AppState>,
) -> Result<InteractionLogDetail, String> {
    let db = lock_db(&state);
    interaction_detail(&db, id)
}

// ─── Session report (Monitor → bottom strip) ─────────────────────────────────

/// Interaction types written by the tool dispatch path in `llm_complete`.
/// `mcp_response` is the success row of an MCP call and `mcp_call` its failure
/// row — the naming is historical, so both the membership list and the failure
/// predicate have to spell them out.
const TOOL_INTERACTION_TYPES: &str = "('tool_output','tool_error','mcp_response','mcp_call')";
const TOOL_FAILURE_TYPES: &str = "('tool_error','mcp_call')";

/// How many tools the report's ranking list keeps.
const TOOL_RANKING_LIMIT: usize = 8;

/// One tool's activity inside a session, for the report's ranking list.
#[derive(Debug, Default, Serialize)]
pub struct ToolUsageStat {
    /// Tool name as logged in `action_name`.
    pub name: String,
    pub calls: i64,
    /// Calls that ended in an error row.
    pub failures: i64,
    /// Summed wall clock of those calls.
    pub duration_ms: i64,
}

/// Aggregated analysis of one chat session.
///
/// Token counters read `api_requests` instead of the `interaction_log`
/// metadata: the metadata only carries usage when the provider reported prompt
/// caching, while every successful request stores its usage in `api_requests`.
#[derive(Debug, Default, Serialize)]
pub struct SessionStats {
    pub requests: i64,
    /// Requests that ended with an error row.
    pub failed_requests: i64,
    pub prompt_tokens: i64,
    pub completion_tokens: i64,
    /// Prompt tokens served from the provider cache — the report's "hit" amount.
    pub hit_tokens: i64,
    /// Prompt tokens that had to be processed (`prompt_tokens - hit_tokens`).
    pub miss_tokens: i64,
    /// Requests that reported cache metrics at all. Endpoints without a cache
    /// dialect report nothing, which is not the same as a 0 % hit.
    pub cache_reported_requests: i64,
    /// Requests whose prompt was at least partly served from the cache.
    pub cache_hit_requests: i64,
    /// Prompt tokens of the newest successful request — the context in use.
    pub context_tokens: i64,
    /// Context window of the model behind that request (`0` = unknown).
    pub context_window: i64,
    pub tool_calls: i64,
    pub tool_failures: i64,
    pub llm_errors: i64,
    /// Interaction rows recorded for the session, all types.
    pub interactions: i64,
    pub total_request_ms: i64,
    pub total_tool_ms: i64,
    /// Rounds that reported a thinking phase (the model streamed reasoning
    /// before its answer). Non-thinking models report none — the average must
    /// not be diluted by rounds that never had a thinking phase.
    pub reasoning_requests: i64,
    /// Summed thinking phase over those rounds.
    pub reasoning_ms_total: i64,
    /// Rounds that reported a first-token latency, and its total.
    pub first_token_requests: i64,
    pub first_token_ms_total: i64,
    /// Busiest tools, at most [`TOOL_RANKING_LIMIT`] rows.
    pub tools: Vec<ToolUsageStat>,
}

/// Aggregate the session's request and interaction logs. `context_window` is
/// resolved by the caller — it depends on the configured model, not on the DB.
pub fn session_stats(
    db: &rusqlite::Connection,
    session_id: &str,
    context_window: i64,
) -> Result<SessionStats, String> {
    let mut stats = SessionStats {
        context_window,
        ..Default::default()
    };

    db.query_row(
        "SELECT COUNT(*), \
         COALESCE(SUM(prompt_tokens),0), COALESCE(SUM(completion_tokens),0), \
         COALESCE(SUM(COALESCE(cached_tokens,0)),0), \
         COALESCE(SUM(CASE WHEN cached_tokens IS NOT NULL THEN 1 ELSE 0 END),0), \
         COALESCE(SUM(CASE WHEN cached_tokens > 0 THEN 1 ELSE 0 END),0), \
         COALESCE(SUM(CASE WHEN error IS NOT NULL AND error <> '' THEN 1 ELSE 0 END),0), \
         COALESCE(SUM(duration_ms),0), \
         COALESCE(SUM(CASE WHEN reasoning_ms IS NOT NULL THEN 1 ELSE 0 END),0), \
         COALESCE(SUM(COALESCE(reasoning_ms,0)),0), \
         COALESCE(SUM(CASE WHEN first_token_ms IS NOT NULL THEN 1 ELSE 0 END),0), \
         COALESCE(SUM(COALESCE(first_token_ms,0)),0) \
         FROM api_requests WHERE session_id = ?1",
        rusqlite::params![session_id],
        |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, i64>(5)?,
                row.get::<_, i64>(6)?,
                row.get::<_, i64>(7)?,
                row.get::<_, i64>(8)?,
                row.get::<_, i64>(9)?,
                row.get::<_, i64>(10)?,
                row.get::<_, i64>(11)?,
            ))
        },
    )
    .map(
        |(
            requests,
            prompt,
            completion,
            hit,
            reported,
            hit_requests,
            failed,
            total_ms,
            reasoning_requests,
            reasoning_ms,
            first_token_requests,
            first_token_ms,
        )| {
            stats.requests = requests;
            stats.prompt_tokens = prompt;
            stats.completion_tokens = completion;
            stats.hit_tokens = hit;
            stats.miss_tokens = (prompt - hit).max(0);
            stats.cache_reported_requests = reported;
            stats.cache_hit_requests = hit_requests;
            stats.failed_requests = failed;
            stats.total_request_ms = total_ms;
            stats.reasoning_requests = reasoning_requests;
            stats.reasoning_ms_total = reasoning_ms;
            stats.first_token_requests = first_token_requests;
            stats.first_token_ms_total = first_token_ms;
        },
    )
    .map_err(|e| e.to_string())?;

    // Failed requests store no usage, so the context in use is the prompt of the
    // newest row that actually reported one.
    // "Context in use" means the newest *round*. A compression pass writes its
    // own row (prefix_break = 'summary') whose prompt is the summarizer's, so
    // it must not be mistaken for the conversation's current prompt size.
    stats.context_tokens = db
        .query_row(
            "SELECT COALESCE(prompt_tokens,0) FROM api_requests \
             WHERE session_id = ?1 AND prompt_tokens > 0 \
             AND COALESCE(prefix_break,'') <> 'summary' ORDER BY id DESC LIMIT 1",
            rusqlite::params![session_id],
            |row| row.get(0),
        )
        .unwrap_or(0);

    db.query_row(
        &format!(
            "SELECT COUNT(*), \
             COALESCE(SUM(CASE WHEN interaction_type = 'llm_error' THEN 1 ELSE 0 END),0), \
             COALESCE(SUM(CASE WHEN interaction_type IN {TOOL_INTERACTION_TYPES} THEN 1 ELSE 0 END),0), \
             COALESCE(SUM(CASE WHEN interaction_type IN {TOOL_FAILURE_TYPES} THEN 1 ELSE 0 END),0), \
             COALESCE(SUM(CASE WHEN interaction_type IN {TOOL_INTERACTION_TYPES} \
                 THEN duration_ms ELSE 0 END),0) \
             FROM interaction_log WHERE session_id = ?1"
        ),
        rusqlite::params![session_id],
        |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
            ))
        },
    )
    .map(|(interactions, llm_errors, tool_calls, tool_failures, tool_ms)| {
        stats.interactions = interactions;
        stats.llm_errors = llm_errors;
        stats.tool_calls = tool_calls;
        stats.tool_failures = tool_failures;
        stats.total_tool_ms = tool_ms;
    })
    .map_err(|e| e.to_string())?;

    let mut stmt = db
        .prepare(&format!(
            "SELECT COALESCE(action_name,''), COUNT(*), \
             COALESCE(SUM(CASE WHEN interaction_type IN {TOOL_FAILURE_TYPES} THEN 1 ELSE 0 END),0), \
             COALESCE(SUM(duration_ms),0) \
             FROM interaction_log WHERE session_id = ?1 \
             AND interaction_type IN {TOOL_INTERACTION_TYPES} \
             GROUP BY COALESCE(action_name,'') ORDER BY 2 DESC, 1 ASC LIMIT {TOOL_RANKING_LIMIT}"
        ))
        .map_err(|e| e.to_string())?;
    stats.tools = stmt
        .query_map(rusqlite::params![session_id], |row| {
            Ok(ToolUsageStat {
                name: row.get(0)?,
                calls: row.get(1)?,
                failures: row.get(2)?,
                duration_ms: row.get(3)?,
            })
        })
        .map_err(|e| e.to_string())?
        .filter_map(|row| row.ok())
        .collect();

    Ok(stats)
}

/// Session analysis for the Monitor panel's bottom strip.
pub(crate) fn get_session_stats(
    session_id: String,
    state: tauri::State<'_, crate::AppState>,
) -> Result<SessionStats, String> {
    let (mut stats, model) = {
        let db = lock_db(&state);
        let model: String = db
            .query_row(
                "SELECT COALESCE(model,'') FROM api_requests WHERE session_id = ?1 \
                 AND prompt_tokens > 0 AND COALESCE(prefix_break,'') <> 'summary' \
                 ORDER BY id DESC LIMIT 1",
                rusqlite::params![session_id],
                |row| row.get(0),
            )
            .unwrap_or_default();
        (session_stats(&db, &session_id, 0)?, model)
    };
    // The config guard is taken *after* the database guard is dropped: chat
    // completion holds `config` while it locks `db`, so nesting them the other
    // way round could deadlock two threads.
    stats.context_window = {
        let config = crate::util::lock_recover(&state.config);
        let model = if model.is_empty() {
            config.model.clone()
        } else {
            model
        };
        config
            .model_context_lengths
            .get(&model)
            .copied()
            .or_else(|| {
                config
                    .model_metadata
                    .get(&model)
                    .and_then(|meta| meta.context_length)
            })
            .unwrap_or(0) as i64
    };
    Ok(stats)
}
