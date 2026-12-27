//! Commands for the voice input bar and OS dictation — thin forwarders.

use tauri::WebviewWindow;

#[tauri::command]
pub(crate) fn enter_voice_bar(
    window: WebviewWindow,
    glass_level: String,
    dark: bool,
) -> Result<(), String> {
    crate::voice_input::enter_voice_bar(window, glass_level, dark)
}

#[tauri::command]
pub(crate) fn resize_voice_bar(window: WebviewWindow, height: f64) -> Result<(), String> {
    crate::voice_input::resize_voice_bar(window, height)
}

#[tauri::command]
pub(crate) fn exit_voice_bar(window: WebviewWindow) -> Result<Option<String>, String> {
    crate::voice_input::exit_voice_bar(window)
}

/// Open a listening round on the engine `voice_input.engine` names (local
/// SenseVoice, or the OS dictation adapters).
#[tauri::command]
pub(crate) fn start_voice_dictation(window: WebviewWindow) -> Result<(), String> {
    crate::voice_input::start_dictation(window)
}

/// Close the listening round that `start_voice_dictation` opened.
#[tauri::command]
pub(crate) fn stop_voice_dictation(window: WebviewWindow) -> Result<(), String> {
    crate::voice_input::stop_dictation(window)
}
