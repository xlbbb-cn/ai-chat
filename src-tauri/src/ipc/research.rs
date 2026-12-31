//! Research mode commands — thin forwarders to `crate::research` (the report
//! file) and the per-conversation flag in `session_meta`.
//!
//! Keep the argument names identical to `src/api/research.ts`: they are the
//! wire names. Everything runs on the blocking pool through [`crate::ipc::off_ui`]
//! so neither the database lock nor a file read stalls the window's thread.

use tauri::AppHandle;

/// Whether this conversation runs in research mode (research skill + report).
#[tauri::command]
pub(crate) async fn get_session_research_mode(session_id: String, app: AppHandle) -> bool {
    crate::ipc::off_ui::db(&app, move |_, state| {
        let db = crate::db::lock_db(&state);
        crate::db::get_session_research_mode(&db, &session_id)
    })
    .await
}

/// Turn research mode on or off for this conversation. Returns the stored value.
#[tauri::command]
pub(crate) async fn set_session_research_mode(
    session_id: String,
    enabled: bool,
    app: AppHandle,
) -> Result<bool, String> {
    crate::ipc::off_ui::db(&app, move |_, state| {
        let db = crate::db::lock_db(&state);
        crate::db::set_session_research_mode(&db, &session_id, enabled)
    })
    .await
}

/// The conversation's research report file, or `null` when it has none yet.
#[tauri::command]
pub(crate) async fn get_research(
    session_id: String,
    app: AppHandle,
) -> Option<crate::research::ResearchView> {
    crate::ipc::off_ui::db(&app, move |_, state| {
        let workspace = crate::util::lock_recover(&state.workspace_dir).clone();
        crate::research::read_research(&workspace, &session_id)
    })
    .await
}
