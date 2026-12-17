//! macOS-specific code: window glass (`backdrop.rs`) and the menu bar status
//! item (`status_bar.rs`).

mod backdrop;
mod status_bar;

pub(crate) use backdrop::{apply_card_backdrop, apply_window_backdrop, card_work_area};
pub(crate) use status_bar::{note_turn_state, setup_status_bar};

use tauri::WebviewWindow;

/// No-op: WKWebView's own menu is covered by the page-level guard in
/// `src/utils/contextMenu.ts` (imported by every window entry).
pub(crate) fn disable_default_context_menu(_window: &WebviewWindow) {}
