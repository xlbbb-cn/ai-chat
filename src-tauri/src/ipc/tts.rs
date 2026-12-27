//! Commands for local MOSS-TTS-Nano speech synthesis — thin forwarders.

use tauri::AppHandle;

use crate::tts::{TtsModelStatus, TtsVoiceInfo};

#[tauri::command]
pub(crate) fn tts_status(app: AppHandle) -> TtsModelStatus {
    crate::tts::model_status(&app)
}

#[tauri::command]
pub(crate) async fn tts_download_model(app: AppHandle) -> Result<(), String> {
    crate::tts::download_model(app).await
}

#[tauri::command]
pub(crate) async fn tts_speak(
    app: AppHandle,
    text: String,
    voice: String,
    cpu_threads: Option<u32>,
) -> Result<tauri::ipc::Response, String> {
    let threads = cpu_threads.unwrap_or(4);
    let bytes = crate::tts::speak(app, text, voice, threads).await?;
    Ok(tauri::ipc::Response::new(bytes))
}

#[tauri::command]
pub(crate) fn tts_cancel() {
    crate::tts::cancel();
}

#[tauri::command]
pub(crate) fn tts_voices(app: AppHandle) -> Result<Vec<TtsVoiceInfo>, String> {
    crate::tts::voices(&app)
}
