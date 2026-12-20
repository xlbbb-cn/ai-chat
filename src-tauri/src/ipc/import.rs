//! Commands for `repo_import` — thin forwarders to the domain module.
//!
//! Keep the argument names identical to `src/api.ts`: they are the wire names.

use crate::repo_import::ImportCatalog;
use crate::repo_import::ImportReport;
use crate::AppState;
use tauri::State;

#[tauri::command]
pub(crate) async fn list_import_catalog(
    state: State<'_, AppState>,
    source: String,
    prefer_mirror: Option<bool>,
) -> Result<ImportCatalog, String> {
    crate::repo_import::list_import_catalog(state, source, prefer_mirror).await
}

#[tauri::command]
pub(crate) async fn import_catalog_items(
    state: State<'_, AppState>,
    source: String,
    items: Vec<String>,
    prefer_mirror: Option<bool>,
) -> Result<ImportReport, String> {
    crate::repo_import::import_catalog_items(state, source, items, prefer_mirror).await
}
