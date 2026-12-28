//! Commands for `config` — thin forwarders to the domain modules.
//!
//! Keep the argument names identical to `src/api.ts`: they are the wire names.

use crate::providers::model_metadata::ModelMetadata;
use crate::AppConfig;
use crate::AppState;
use crate::RemoteModel;
use crate::RequestHeader;
use tauri::AppHandle;
use tauri::State;

#[tauri::command]
pub(crate) fn get_config(state: State<'_, AppState>) -> serde_json::Value {
    // Not `AppConfig`: serializing one seals `api_key`, and the UI would get
    // the ciphertext (`security:aesgcm:…`) instead of the key it has to show
    // and send to `fetch_models`. `ipc_value` puts the plaintext back — see
    // `secret`.
    crate::secret::ipc_value(&crate::get_config(state))
}

#[tauri::command]
pub(crate) fn save_config(
    app: AppHandle,
    state: State<'_, AppState>,
    config: AppConfig,
) -> Result<(), String> {
    crate::save_config(app, state, config)
}

#[tauri::command]
pub(crate) fn set_model_context_length(
    app: AppHandle,
    state: State<'_, AppState>,
    model: String,
    context_length: Option<u32>,
) -> Result<(), String> {
    crate::set_model_context_length(app, state, model, context_length)
}

/// Read the current workspace's personality file (`<workspace>/.data/soul.md`).
///
/// No arguments: the file belongs to whichever workspace is active, and a very
/// long definition is still a single small string on the wire.
#[tauri::command]
pub(crate) fn read_soul(state: State<'_, AppState>) -> String {
    let workspace = crate::util::lock_recover(&state.workspace_dir).clone();
    crate::workspace::read_soul(&workspace)
}

/// Write the personality file; blank content deletes it. The Settings panel is
/// the only writer — the model reaches the same file through `file_actions`.
#[tauri::command]
pub(crate) fn save_soul(state: State<'_, AppState>, content: String) -> Result<(), String> {
    let workspace = crate::util::lock_recover(&state.workspace_dir).clone();
    crate::workspace::write_soul(&workspace, &content)
}

#[tauri::command]
pub(crate) async fn fetch_models(
    state: State<'_, AppState>,
    api_base_url: Option<String>,
    api_key: Option<String>,
    custom_headers: Option<Vec<RequestHeader>>,
    model_patterns: Option<Vec<String>>,
) -> Result<Vec<RemoteModel>, String> {
    crate::fetch_models(state, api_base_url, api_key, custom_headers, model_patterns).await
}

#[tauri::command]
pub(crate) async fn fetch_model_metadata(
    app: tauri::AppHandle,
    force: Option<bool>,
) -> Result<Vec<ModelMetadata>, String> {
    crate::providers::model_metadata::fetch_model_metadata(app, force).await
}

/// Ids of the backend provider adapters (`src-tauri/src/providers/`), for the
/// Settings panel's per-model override list.
#[tauri::command]
pub(crate) fn provider_adapter_ids() -> Vec<String> {
    crate::providers::adapter_ids()
}
