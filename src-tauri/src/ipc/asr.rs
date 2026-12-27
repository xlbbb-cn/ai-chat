//! Commands for the local voice dictation engine — thin forwarders.
//!
//! Only the model's status and its download live here; opening and closing a
//! listening round goes through `ipc::voice_input`, because the capsule calls
//! the same two commands whichever engine (`local` / `system`) is configured.

use tauri::AppHandle;

use crate::asr::ModelStatus;

#[tauri::command]
pub(crate) fn asr_model_status(app: AppHandle) -> ModelStatus {
    crate::asr::model_status(&app)
}

/// Download the missing SenseVoice files (≈230 MB) from the official URLs.
/// Progress arrives as `asr-model-progress` events; the command resolves once
/// the whole set is in place and may take minutes on a slow link.
#[tauri::command]
pub(crate) async fn asr_download_model(app: AppHandle) -> Result<(), String> {
    crate::asr::download_model(app).await
}
