//! Commands for `history` — thin forwarders to the domain modules.
//!
//! Keep the argument names identical to `src/api.ts`: they are the wire names.

use crate::db::CompactResult;
use crate::db::HistoryRecord;
use crate::db::HistorySessionSummary;
use crate::db::InteractionLogDetail;
use crate::db::InteractionLogRecord;
use crate::db::SessionMeta;
use crate::db::SessionStats;
use crate::events::StartupMaintenance;

/// Where the launch-time database pass stands.
///
/// The command exists next to the `startup-maintenance` event because the pass
/// starts in `setup`, possibly before this webview attached its listener: a
/// screen that has to wait for it reads the current phase here once and follows
/// it from the event afterwards. Same payload on purpose.
#[tauri::command]
pub(crate) fn get_startup_maintenance_state(
    state: tauri::State<'_, crate::AppState>,
) -> StartupMaintenance {
    crate::db::startup_maintenance_state(&state)
}

#[tauri::command]
pub(crate) fn save_history(
    session_id: String,
    role: String,
    content: String,
    tool_calls: Option<String>,
    reasoning_content: Option<String>,
    attachments: Option<String>,
    injections: Option<String>,
    error: Option<String>,
    status: Option<String>,
    usage_meta: Option<String>,
    // The turn this row belongs to (absent for a user message, which is stored
    // before its turn id is minted). Carrying it makes the write an upsert over
    // the provisional row the backend stored when the turn ended.
    turn_id: Option<String>,
    state: tauri::State<'_, crate::AppState>,
) -> Result<i64, String> {
    crate::db::save_history(
        session_id,
        role,
        content,
        tool_calls,
        reasoning_content,
        attachments,
        injections,
        error,
        status,
        usage_meta,
        turn_id,
        state,
    )
}

#[tauri::command]
pub(crate) fn list_history_sessions(
    keyword: Option<String>,
    state: tauri::State<'_, crate::AppState>,
) -> Result<Vec<HistorySessionSummary>, String> {
    crate::db::list_history_sessions(keyword, state)
}

#[tauri::command]
pub(crate) fn load_session_messages(
    session_id: String,
    state: tauri::State<'_, crate::AppState>,
) -> Result<Vec<HistoryRecord>, String> {
    crate::db::load_session_messages(session_id, state)
}

/// One page of a conversation, oldest first — what the chat view mounts.
///
/// `before_id` is the oldest row the caller already holds (`null` for the
/// newest page), `limit` defaults to a screenful of turns. A page is
/// turn-aligned, so it never opens with the answer to a question above it.
#[tauri::command]
pub(crate) fn load_session_messages_page(
    session_id: String,
    before_id: Option<i64>,
    limit: Option<usize>,
    state: tauri::State<'_, crate::AppState>,
) -> Result<crate::db::SessionMessagesPage, String> {
    crate::db::load_session_messages_page(session_id, before_id, limit, state)
}

/// The full thinking text of one stored row.
///
/// The transcript page hands over a character count and a head instead of the
/// text (see `db::archive`): the body is only needed once the reader opens the
/// collapsed card, and it is the largest payload a turn stores. `None` means
/// the row never had one — an assistant turn that did not think.
#[tauri::command]
pub(crate) fn load_row_reasoning(
    row_id: i64,
    state: tauri::State<'_, crate::AppState>,
) -> Result<Option<String>, String> {
    let db = crate::db::lock_db(&state);
    crate::db::read_reasoning(&db, row_id).map_err(|e| e.to_string())
}

/// The full tool-call list of one stored row.
///
/// The transcript page sends a digest instead — one `[status, kind, tool,
/// action]` per call plus the newest call in full — because a closed tool group
/// only draws those. The list itself arrives the first time the group is opened
/// and is the stored string verbatim, so every field of every entry survives.
#[tauri::command]
pub(crate) fn load_row_tool_calls(
    row_id: i64,
    state: tauri::State<'_, crate::AppState>,
) -> Result<Option<String>, String> {
    let db = crate::db::lock_db(&state);
    crate::db::read_tool_calls(&db, row_id).map_err(|e| e.to_string())
}

/// The bridge's page read: complete rows, unlike the transcript's.
///
/// Deliberately not a webview command — the app calls
/// `load_session_messages_page` (the slim one) and only the plugin bridge
/// dispatches here, under that same method name.
pub(crate) fn load_session_messages_page_full(
    session_id: String,
    before_id: Option<i64>,
    limit: Option<usize>,
    state: tauri::State<'_, crate::AppState>,
) -> Result<crate::db::SessionMessagesPage, String> {
    crate::db::load_session_messages_page_full(session_id, before_id, limit, state)
}

#[tauri::command]
pub(crate) fn delete_history(
    session_id: String,
    app: tauri::AppHandle,
    state: tauri::State<'_, crate::AppState>,
) -> Result<(), String> {
    // A pending timer resumes its session by re-injecting `message` as a new
    // user turn; on a deleted conversation that would resurrect it as a chat
    // with no transcript. The detached sleeper becomes a no-op once its id is
    // gone from the registry. The data layer calls back for this step so it
    // stays free of any tools dependency.
    let app_for_timers = app.clone();
    crate::db::delete_history(session_id, app, state.clone(), move |session_id| {
        let cancelled = crate::tools::timer::cancel_for_session(&app_for_timers, session_id);
        if cancelled > 0 {
            crate::util::lock_recover(&state.logger).log(
                "INFO",
                &format!("Cancelled {cancelled} pending timer(s) of the deleted session"),
            );
        }
    })
}

#[tauri::command]
pub(crate) fn delete_message(
    message_id: i64,
    state: tauri::State<'_, crate::AppState>,
) -> Result<(), String> {
    crate::db::delete_message(message_id, state)
}

#[tauri::command]
pub(crate) fn delete_messages_after(
    session_id: String,
    after_message_id: i64,
    state: tauri::State<'_, crate::AppState>,
) -> Result<usize, String> {
    crate::db::delete_messages_after(session_id, after_message_id, state)
}

#[tauri::command]
pub(crate) fn fork_session(
    source_session_id: String,
    new_session_id: String,
    up_to_message_id: i64,
    state: tauri::State<'_, crate::AppState>,
) -> Result<i64, String> {
    crate::db::fork_session(source_session_id, new_session_id, up_to_message_id, state)
}

#[tauri::command]
pub(crate) fn list_session_meta(
    state: tauri::State<'_, crate::AppState>,
) -> Result<Vec<SessionMeta>, String> {
    crate::db::list_session_meta(state)
}

#[tauri::command]
pub(crate) fn update_session_meta(
    session_id: String,
    title: Option<String>,
    favorite: Option<bool>,
    archived: Option<bool>,
    state: tauri::State<'_, crate::AppState>,
) -> Result<(), String> {
    crate::db::update_session_meta(session_id, title, favorite, archived, state)
}

#[tauri::command]
pub(crate) fn clear_logs(state: tauri::State<'_, crate::AppState>) -> Result<usize, String> {
    crate::db::clear_logs(state)
}

#[tauri::command]
pub(crate) async fn compact_database(
    app: tauri::AppHandle,
    state: tauri::State<'_, crate::AppState>,
) -> Result<CompactResult, String> {
    crate::db::compact_database(app, state).await
}

#[tauri::command]
pub(crate) fn list_interactions(
    session_id: String,
    state: tauri::State<'_, crate::AppState>,
) -> Result<Vec<InteractionLogRecord>, String> {
    crate::db::list_interactions(session_id, state)
}

#[tauri::command]
pub(crate) fn get_interaction(
    id: i64,
    state: tauri::State<'_, crate::AppState>,
) -> Result<InteractionLogDetail, String> {
    crate::db::get_interaction(id, state)
}

#[tauri::command]
pub(crate) fn get_session_stats(
    session_id: String,
    state: tauri::State<'_, crate::AppState>,
) -> Result<SessionStats, String> {
    crate::db::get_session_stats(session_id, state)
}
