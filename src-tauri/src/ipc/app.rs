//! Commands for `app` — thin forwarders to the domain modules.
//!
//! Keep the argument names identical to `src/api.ts`: they are the wire names.

use crate::instance;
use crate::AppState;
use tauri::AppHandle;
use tauri::State;

#[tauri::command]
pub(crate) fn app_open_data_dir(app: AppHandle) {
    crate::app_open_data_dir(app)
}

#[tauri::command]
pub(crate) fn app_open_workspace_dir(app: AppHandle) -> Result<(), String> {
    crate::app_open_workspace_dir(app)
}

#[tauri::command]
pub(crate) fn app_open_workspace_tmp_dir(app: AppHandle) -> Result<(), String> {
    crate::app_open_workspace_tmp_dir(app)
}

#[tauri::command]
pub(crate) fn app_open_ws_data_dir(app: AppHandle) -> Result<(), String> {
    crate::app_open_ws_data_dir(app)
}

#[tauri::command]
pub(crate) fn app_open_session_deliver_dir(
    app: AppHandle,
    session_id: String,
) -> Result<(), String> {
    crate::app_open_session_deliver_dir(app, session_id)
}

#[tauri::command]
pub(crate) fn app_open_issue_page(app: AppHandle) -> Result<(), String> {
    crate::app_open_issue_page(app)
}

#[tauri::command]
pub(crate) fn app_open_agents_dir(app: AppHandle) -> Result<(), String> {
    crate::app_open_agents_dir(app)
}

#[tauri::command]
pub(crate) fn app_open_markdown(app: AppHandle, path: String) {
    crate::app_open_markdown(app, path)
}

#[tauri::command]
pub(crate) fn app_export_backup(app: AppHandle, path: String) -> Result<(), String> {
    crate::app_export_backup(app, path)
}

#[tauri::command]
pub(crate) async fn app_import_backup(app: AppHandle, path: String) -> Result<(), String> {
    crate::app_import_backup(app, path).await
}

/// "Back up now" against the configured target (Settings → Backup). Progress
/// and the outcome arrive through the `backup-export-*` events.
#[tauri::command]
pub(crate) fn backup_run_now(app: AppHandle) -> Result<(), String> {
    crate::backup::spawn_backup_to_target(app);
    Ok(())
}

/// The archives on the configured target, newest first.
#[tauri::command]
pub(crate) async fn backup_list(
    app: AppHandle,
) -> Result<Vec<crate::backup::BackupFileInfo>, String> {
    crate::backup::list_backups(app).await
}

/// Download one archive from the configured target and restore it.
#[tauri::command]
pub(crate) async fn backup_restore_remote(app: AppHandle, key: String) -> Result<(), String> {
    crate::backup::restore_backup(app, key).await
}

/// Reachability + credentials check. `backup` is the settings form's current
/// (possibly unsaved) target; `None` tests the saved one.
#[tauri::command]
pub(crate) async fn backup_test_connection(
    app: AppHandle,
    backup: Option<crate::BackupConfig>,
) -> Result<(), String> {
    crate::backup::test_backup_target(app, backup).await
}

/// The automatic backup scheduler's memory: when the last attempt ran and how
/// it went (`last_attempt_unix: None` = never ran).
#[tauri::command]
pub(crate) fn backup_auto_status(app: AppHandle) -> crate::backup::AutoBackupStatus {
    crate::backup::auto_backup_status(&app)
}

#[tauri::command]
pub(crate) fn set_chat_background(
    app: AppHandle,
    state: State<'_, AppState>,
    source_path: String,
) -> Result<crate::background::ChatBackground, String> {
    crate::background::set(&app, &state, &source_path)
}

#[tauri::command]
pub(crate) fn use_default_chat_background(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<crate::background::ChatBackground, String> {
    crate::background::use_default(&app, &state)
}

#[tauri::command]
pub(crate) fn clear_chat_background(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    crate::background::clear(&app, &state)
}

#[tauri::command]
pub(crate) fn read_chat_background(app: AppHandle, state: State<'_, AppState>) -> Option<String> {
    crate::background::read(&app, &state)
}

#[tauri::command]
pub(crate) async fn app_export_pdf(html: String, out_path: String) -> Result<String, String> {
    crate::app_export_pdf(html, out_path).await
}

#[tauri::command]
pub(crate) fn save_markdown_file(path: String, content: String) -> Result<(), String> {
    crate::save_markdown_file(path, content)
}

#[tauri::command]
pub(crate) fn set_window_vibrancy(
    window: tauri::WebviewWindow,
    level: String,
    dark: bool,
) -> Option<String> {
    crate::set_window_vibrancy(window, level, dark)
}

#[tauri::command]
pub(crate) fn get_instance_info(state: State<'_, AppState>) -> instance::InstanceInfo {
    crate::get_instance_info(state)
}

/// Whether this binary is a debug build (`debug_assertions`), which is also
/// what decides if the logger writes anything at all.
#[tauri::command]
pub(crate) fn is_debug_build() -> bool {
    crate::logger::is_debug_build()
}
