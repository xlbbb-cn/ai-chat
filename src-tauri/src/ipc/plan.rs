//! Plan mode commands — thin forwarders to `crate::plan` (plan file storage
//! and the edit diff) and the per-conversation flag in `session_meta`.
//!
//! Keep the argument names identical to `src/api/plan.ts`: they are the wire
//! names. Everything runs on the blocking pool through [`crate::ipc::off_ui`]
//! so neither the database lock nor a file read stalls the window's thread.

use tauri::AppHandle;

/// Whether this conversation runs in plan mode (read-only planning).
#[tauri::command]
pub(crate) async fn get_session_plan_mode(session_id: String, app: AppHandle) -> bool {
    crate::ipc::off_ui::db(&app, move |_, state| {
        let db = crate::db::lock_db(&state);
        crate::db::get_session_plan_mode(&db, &session_id)
    })
    .await
}

/// Turn plan mode on or off for this conversation. Returns the stored value.
#[tauri::command]
pub(crate) async fn set_session_plan_mode(
    session_id: String,
    enabled: bool,
    app: AppHandle,
) -> Result<bool, String> {
    crate::ipc::off_ui::db(&app, move |_, state| {
        let db = crate::db::lock_db(&state);
        crate::db::set_session_plan_mode(&db, &session_id, enabled)
    })
    .await
}

/// The conversation's plan file, or `null` when it has none yet.
#[tauri::command]
pub(crate) async fn get_plan(session_id: String, app: AppHandle) -> Option<crate::plan::PlanView> {
    crate::ipc::off_ui::db(&app, move |_, state| {
        let workspace = crate::util::lock_recover(&state.workspace_dir).clone();
        crate::plan::read_plan(&workspace, &session_id)
    })
    .await
}

/// Save the text the user submitted from the review overlay. Returns whether
/// anything changed, the unified diff (before → after) to send back to the
/// model, and the new revision / line count.
#[tauri::command]
pub(crate) async fn plan_save_edit(
    session_id: String,
    content: String,
    app: AppHandle,
) -> Result<crate::plan::PlanEditOutcome, String> {
    crate::ipc::off_ui::db(&app, move |app, state| {
        let workspace = crate::util::lock_recover(&state.workspace_dir).clone();
        let (context_lines, max_chars) = {
            let config = crate::util::lock_recover(&state.config);
            (config.plan_diff_context(), config.plan_feedback_cap())
        };
        let outcome = crate::plan::save_edit(
            &workspace,
            &session_id,
            &content,
            context_lines,
            max_chars,
        )?;
        // Saving from the overlay is the same plan-file change the `plan` tool
        // makes, so it goes out on the same event and every window's plan
        // strip stays in step.
        if outcome.changed {
            if let Some(view) = crate::plan::read_plan(&workspace, &session_id) {
                crate::plan::emit_updated(app, &session_id, &view);
            }
        }
        Ok(outcome)
    })
    .await
}
