//! macOS-specific code: window glass (`backdrop.rs`), the menu bar status item
//! (`status_bar.rs`), the native app menu (`menu.rs`) and the per-domain
//! helpers `platform/mod.rs` dispatches to.

mod backdrop;
pub(crate) mod browser;
pub(crate) mod fs;
pub(crate) mod locale;
pub(crate) mod menu;
pub(crate) mod process;
pub(crate) mod shell;
pub(crate) mod sleep_lock;
mod status_bar;

pub(crate) use backdrop::{apply_card_backdrop, apply_window_backdrop, card_work_area};
pub(crate) use status_bar::{
    note_gates, note_turn_state, refresh_status_menu, setup_status_bar, tray_smile,
};

use tauri::{AppHandle, WebviewWindow};

/// No-op: WKWebView's own menu is covered by the page-level guard in
/// `src/utils/contextMenu.ts` (imported by every window entry).
pub(crate) fn disable_default_context_menu(_window: &WebviewWindow) {}

/// Re-show the app in the Dock before focusing its window.
pub(crate) fn restore_app_in_dock(app: &AppHandle) {
    let _ = app.show();
}
