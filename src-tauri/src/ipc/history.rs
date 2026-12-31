//! Commands for `history` — thin forwarders to the domain modules.
//!
//! Keep the argument names identical to `src/api.ts`: they are the wire names.
//!
//! Every command here reaches `AppState::db`, the one `Mutex<Connection>` the
//! whole process shares, so each is `async` and awaits the call on the blocking
//! pool through [`crate::ipc::off_ui`] — a sync command would wait for that lock
//! on the main thread and freeze the window with it.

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
pub(crate) async fn save_history(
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
    app: tauri::AppHandle,
) -> Result<i64, String> {
    crate::ipc::off_ui::db(&app, move |_, state| {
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
    })
    .await
}

#[tauri::command]
pub(crate) async fn list_history_sessions(
    keyword: Option<String>,
    app: tauri::AppHandle,
) -> Result<Vec<HistorySessionSummary>, String> {
    crate::ipc::off_ui::db(&app, move |_, state| {
        crate::db::list_history_sessions(keyword, state)
    })
    .await
}

#[tauri::command]
pub(crate) async fn load_session_messages(
    session_id: String,
    app: tauri::AppHandle,
) -> Result<Vec<HistoryRecord>, String> {
    crate::ipc::off_ui::db(&app, move |_, state| {
        crate::db::load_session_messages(session_id, state)
    })
    .await
}

/// One page of a conversation, oldest first — what the chat view mounts.
///
/// `before_id` is the oldest row the caller already holds (`null` for the
/// newest page), `limit` defaults to a screenful of turns. A page is
/// turn-aligned, so it never opens with the answer to a question above it.
#[tauri::command]
pub(crate) async fn load_session_messages_page(
    session_id: String,
    before_id: Option<i64>,
    limit: Option<usize>,
    app: tauri::AppHandle,
) -> Result<crate::db::SessionMessagesPage, String> {
    crate::ipc::off_ui::db(&app, move |_, state| {
        crate::db::load_session_messages_page(session_id, before_id, limit, state)
    })
    .await
}

/// The full thinking text of one stored row.
///
/// The transcript page hands over a character count and a head instead of the
/// text (see `db::archive`): the body is only needed once the reader opens the
/// collapsed card, and it is the largest payload a turn stores. `None` means
/// the row never had one — an assistant turn that did not think.
#[tauri::command]
pub(crate) async fn load_row_reasoning(
    row_id: i64,
    app: tauri::AppHandle,
) -> Result<Option<String>, String> {
    crate::ipc::off_ui::db(&app, move |_, state| {
        let db = crate::db::lock_db(&state);
        crate::db::read_reasoning(&db, row_id).map_err(|e| e.to_string())
    })
    .await
}

/// Thinking text for a batch of stored rows (`[[row_id, text], ...]`).
///
/// Opening a history page mounts several thinking cards at once. Reading them
/// together turns N per-card invokes (each contending for `lock_db` on its own)
/// into one lock acquisition and one IPC reply that lands in a single wave.
#[tauri::command]
pub(crate) async fn load_rows_reasoning(
    row_ids: Vec<i64>,
    app: tauri::AppHandle,
) -> Result<Vec<(i64, String)>, String> {
    crate::ipc::off_ui::db(&app, move |_, state| {
        let db = crate::db::lock_db(&state);
        crate::db::read_reasoning_many(&db, &row_ids).map_err(|e| e.to_string())
    })
    .await
}

/// The full tool-call list of one stored row.
///
/// The transcript page sends a digest instead — one `[status, kind, tool,
/// action]` per call plus the newest call in full — because a closed tool group
/// only draws those. The list itself arrives the first time the group is opened
/// and is the stored string verbatim, so every field of every entry survives.
#[tauri::command]
pub(crate) async fn load_row_tool_calls(
    row_id: i64,
    app: tauri::AppHandle,
) -> Result<Option<String>, String> {
    crate::ipc::off_ui::db(&app, move |_, state| {
        let db = crate::db::lock_db(&state);
        crate::db::read_tool_calls(&db, row_id).map_err(|e| e.to_string())
    })
    .await
}

#[tauri::command]
pub(crate) async fn delete_history(
    session_id: String,
    app: tauri::AppHandle,
) -> Result<(), String> {
    crate::ipc::off_ui::db(&app, move |app, state| {
        // A pending timer resumes its session by re-injecting `message` as a new
        // user turn; on a deleted conversation that would resurrect it as a chat
        // with no transcript. The detached sleeper becomes a no-op once its id is
        // gone from the registry. The data layer calls back for this step so it
        // stays free of any tools dependency.
        let app_for_timers = app.clone();
        crate::db::delete_history(session_id, app.clone(), state.clone(), move |session_id| {
            let cancelled = crate::tools::timer::cancel_for_session(&app_for_timers, session_id);
            if cancelled > 0 {
                crate::util::lock_recover(&state.logger).log(
                    "INFO",
                    &format!("Cancelled {cancelled} pending timer(s) of the deleted session"),
                );
            }
        })
    })
    .await
}

#[tauri::command]
pub(crate) async fn delete_message(
    message_id: i64,
    app: tauri::AppHandle,
) -> Result<(), String> {
    crate::ipc::off_ui::db(&app, move |_, state| {
        crate::db::delete_message(message_id, state)
    })
    .await
}

#[tauri::command]
pub(crate) async fn delete_messages_after(
    session_id: String,
    after_message_id: i64,
    app: tauri::AppHandle,
) -> Result<usize, String> {
    crate::ipc::off_ui::db(&app, move |_, state| {
        crate::db::delete_messages_after(session_id, after_message_id, state)
    })
    .await
}

#[tauri::command]
pub(crate) async fn fork_session(
    source_session_id: String,
    new_session_id: String,
    up_to_message_id: i64,
    app: tauri::AppHandle,
) -> Result<i64, String> {
    crate::ipc::off_ui::db(&app, move |_, state| {
        crate::db::fork_session(source_session_id, new_session_id, up_to_message_id, state)
    })
    .await
}

#[tauri::command]
pub(crate) async fn list_session_meta(
    app: tauri::AppHandle,
) -> Result<Vec<SessionMeta>, String> {
    crate::ipc::off_ui::db(&app, move |_, state| crate::db::list_session_meta(state)).await
}

#[tauri::command]
pub(crate) async fn update_session_meta(
    session_id: String,
    title: Option<String>,
    favorite: Option<bool>,
    archived: Option<bool>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    crate::ipc::off_ui::db(&app, move |_, state| {
        crate::db::update_session_meta(session_id, title, favorite, archived, state)
    })
    .await
}

#[tauri::command]
pub(crate) async fn clear_logs(app: tauri::AppHandle) -> Result<usize, String> {
    crate::ipc::off_ui::db(&app, move |_, state| crate::db::clear_logs(state)).await
}

#[tauri::command]
pub(crate) async fn compact_database(
    app: tauri::AppHandle,
    state: tauri::State<'_, crate::AppState>,
) -> Result<CompactResult, String> {
    crate::db::compact_database(app, state).await
}

#[tauri::command]
pub(crate) async fn list_interactions(
    session_id: String,
    app: tauri::AppHandle,
) -> Result<Vec<InteractionLogRecord>, String> {
    crate::ipc::off_ui::db(&app, move |_, state| {
        crate::db::list_interactions(session_id, state)
    })
    .await
}

#[tauri::command]
pub(crate) async fn get_interaction(
    id: i64,
    app: tauri::AppHandle,
) -> Result<InteractionLogDetail, String> {
    crate::ipc::off_ui::db(&app, move |_, state| crate::db::get_interaction(id, state)).await
}

#[tauri::command]
pub(crate) async fn get_session_stats(
    session_id: String,
    app: tauri::AppHandle,
) -> Result<SessionStats, String> {
    crate::ipc::off_ui::db(&app, move |_, state| {
        crate::db::get_session_stats(session_id, state)
    })
    .await
}
