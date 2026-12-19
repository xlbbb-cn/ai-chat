//! Commands for `workspace` — thin forwarders to the domain modules.
//!
//! Keep the argument names identical to `src/api.ts`: they are the wire names.

use crate::doc_mentions::DocumentMention;
use crate::doc_mentions::DocumentMentionProgress;
use crate::pdf_mentions::PdfMention;
use crate::pdf_mentions::PdfMentionProgress;
use crate::workspace_files::ImportedPaths;
use crate::workspace_files::WorkspaceFileEntry;
use crate::workspace_files::WorkspaceFileRange;
use crate::AppState;
use crate::WorkspaceHistoryEntry;
use tauri::ipc::Channel;
use tauri::AppHandle;
use tauri::State;

#[tauri::command]
pub(crate) async fn list_workspace_files(
    state: State<'_, AppState>,
    // Narrows the `@` list to one folder: the `#` sub-workspace this
    // conversation is pinned to. Omitted = the whole workspace.
    under: Option<String>,
) -> Result<Vec<WorkspaceFileEntry>, String> {
    crate::workspace_files::list_workspace_files(state, under).await
}

/// Folders the composer's `#` popup can offer as a sub-workspace.
#[tauri::command]
pub(crate) async fn list_workspace_dirs(
    state: State<'_, AppState>,
) -> Result<Vec<crate::workspace_files::WorkspaceDirEntry>, String> {
    crate::workspace_files::list_workspace_dirs(state).await
}

/// Create the sub-workspace folder the composer's `#` popup named (a no-op when
/// it already exists) and return its workspace-relative path.
#[tauri::command]
pub(crate) async fn create_workspace_folder(
    state: State<'_, AppState>,
    path: String,
) -> Result<String, String> {
    crate::workspace_files::create_workspace_folder(state, path).await
}

#[tauri::command]
pub(crate) async fn read_workspace_file_range(
    state: State<'_, AppState>,
    path: String,
    start_line: Option<u64>,
    end_line: Option<u64>,
) -> Result<WorkspaceFileRange, String> {
    crate::workspace_files::read_workspace_file_range(state, path, start_line, end_line).await
}

#[tauri::command]
pub(crate) async fn read_workspace_file_bytes(
    state: State<'_, AppState>,
    path: String,
) -> Result<String, String> {
    crate::workspace_files::read_workspace_file_bytes(state, path).await
}

#[tauri::command]
pub(crate) async fn read_workspace_image(
    state: State<'_, AppState>,
    path: String,
) -> Result<String, String> {
    crate::workspace_files::read_workspace_image(state, path).await
}

#[tauri::command]
pub(crate) async fn save_pasted_file(
    state: State<'_, AppState>,
    name: String,
    data_base64: String,
) -> Result<String, String> {
    crate::workspace_files::save_pasted_file(state, name, data_base64).await
}

#[tauri::command]
pub(crate) async fn import_workspace_paths(
    state: State<'_, AppState>,
    paths: Vec<String>,
) -> Result<ImportedPaths, String> {
    crate::workspace_files::import_workspace_paths(state, paths).await
}

#[tauri::command]
pub(crate) async fn convert_pdf_mention(
    app: AppHandle,
    path: String,
    start_page: Option<usize>,
    end_page: Option<usize>,
    on_progress: Channel<PdfMentionProgress>,
) -> Result<PdfMention, String> {
    crate::pdf_mentions::convert_pdf_mention(app, path, start_page, end_page, on_progress).await
}

#[tauri::command]
pub(crate) async fn convert_document_mention(
    app: AppHandle,
    path: String,
    start_unit: Option<usize>,
    end_unit: Option<usize>,
    on_progress: Channel<DocumentMentionProgress>,
) -> Result<DocumentMention, String> {
    crate::doc_mentions::convert_document_mention(app, path, start_unit, end_unit, on_progress)
        .await
}

/// Extensions the composer may offer as a convertible `@file` mention: the
/// built-ins plus whatever an enabled parser plugin declared, each with the
/// unit its `#N` counts (the composer words the progress line from it).
///
/// The frontend keeps its own copy (it gates the mention popup, which cannot
/// await), refreshed at startup and when the user comes back from the plugin
/// manager window.
#[tauri::command]
pub(crate) fn convertible_extensions(
    state: State<'_, AppState>,
) -> Result<Vec<crate::doc_mentions::ConvertibleExtension>, String> {
    let workspace = state
        .workspace_dir
        .lock()
        .map(|dir| dir.clone())
        .map_err(|_| "workspace directory lock poisoned".to_string())?;
    let plugins_enabled = state
        .config
        .lock()
        .map(|config| config.plugins_enabled)
        .unwrap_or(true);
    Ok(crate::doc_mentions::convertible_extensions(
        &workspace,
        plugins_enabled,
    ))
}

#[tauri::command]
pub(crate) fn get_workspace_dir(state: State<'_, AppState>) -> String {
    crate::get_workspace_dir(state)
}

#[tauri::command]
pub(crate) fn set_workspace_dir(
    app: AppHandle,
    state: State<'_, AppState>,
    workspace_dir: Option<String>,
) -> Result<String, String> {
    crate::set_workspace_dir(app, state, workspace_dir)
}

#[tauri::command]
pub(crate) fn workspace_history_entries(state: State<'_, AppState>) -> Vec<WorkspaceHistoryEntry> {
    crate::workspace_history_entries(state)
}

/// List-only removal — the folder and its data stay on disk.
#[tauri::command]
pub(crate) fn forget_workspace(
    app: AppHandle,
    state: State<'_, AppState>,
    workspace_path: String,
) -> Result<(), String> {
    crate::forget_workspace(app, state, workspace_path)
}
