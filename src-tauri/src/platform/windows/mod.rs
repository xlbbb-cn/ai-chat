//! Windows-specific code: window glass (`backdrop.rs`), the WebView2 context
//! menu switch (`context_menu.rs`), stale-instance takeover (`takeover.rs`),
//! the fatal-error dialog (`dialog.rs`) and the per-domain helpers
//! `platform/mod.rs` dispatches to.

pub(crate) mod backdrop;
pub(crate) mod browser;
mod context_menu;
pub(crate) mod dictation;
pub(crate) mod dialog;
pub(crate) mod fs;
pub(crate) mod locale;
pub(crate) mod process;
pub(crate) mod shell;
pub(crate) mod sleep_lock;
pub(crate) mod takeover;

pub(crate) use backdrop::{apply_card_backdrop, apply_window_backdrop, card_work_area};
pub(crate) use context_menu::disable_default_context_menu;

use tauri::{AppHandle, WebviewWindow};

/// Present the main window the plain way: only setters, no state probe — the
/// single-instance plugin calls this on the main thread from a `WM_COPYDATA`
/// handler, where Tauri dispatches window messages inline.
pub(crate) fn present_window(window: &WebviewWindow) {
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
}

/// No status bar item on Windows yet; the facade stays callable.
pub(crate) fn setup_status_bar(_app: &AppHandle) {}

/// No status bar item yet, so nothing tracks the running count.
pub(crate) fn note_turn_state(_app: &AppHandle, _state: &crate::events::TurnState) {}

/// No status bar item yet, so nothing shows the waiting-gate count.
pub(crate) fn note_gates(_app: &AppHandle, _waiting: usize) {}

/// No status bar item yet, so there is no menu to rebuild.
pub(crate) fn refresh_status_menu(_app: &AppHandle) {}

/// No status bar item yet, so there is nobody to smile.
pub(crate) fn tray_smile() {}
