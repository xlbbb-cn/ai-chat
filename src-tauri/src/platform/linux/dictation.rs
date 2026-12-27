//! Voice dictation stub for platforms without system-dictation support here.

use tauri::WebviewWindow;

pub(crate) const SUPPORTED: bool = false;

pub(crate) fn start(_window: &WebviewWindow) -> Result<(), String> {
    Err("系统语音输入仅支持 Windows 和 macOS".to_string())
}

pub(crate) fn stop(_window: &WebviewWindow) -> Result<(), String> {
    Ok(())
}

pub(crate) fn restore_hidden() {}
