//! Commands for `open_target` — thin forwarders to the domain module.
//!
//! Keep the argument names identical to `src/api.ts`: they are the wire names.

use crate::AppState;
use tauri::AppHandle;
use tauri::State;

#[tauri::command]
pub(crate) fn open_web_target(app: AppHandle, url: String) -> Result<(), String> {
    crate::open_target::open_web_target(app, url)
}

#[tauri::command]
pub(crate) fn open_workspace_target(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
    mode: String,
) -> Result<(), String> {
    crate::open_target::open_workspace_target(app, state, path, mode)
}

#[tauri::command]
pub(crate) fn stat_workspace_paths(
    state: State<'_, AppState>,
    paths: Vec<String>,
) -> Vec<bool> {
    crate::open_target::stat_workspace_paths(state, paths)
}
