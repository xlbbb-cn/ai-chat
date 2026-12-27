//! macOS-specific code: window glass (`backdrop.rs`), the menu bar status item
//! (`status_bar.rs`), the native app menu (`menu.rs`) and the per-domain
//! helpers `platform/mod.rs` dispatches to.

mod backdrop;
pub(crate) mod dictation;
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

/// Un-minimize the window and give it focus — without the flash.
///
/// `deminiaturize` plays the genie out of the Dock over ~0.6 s, and
/// `isMiniaturized` stays true the whole way. A `makeKeyAndOrderFront` sent
/// inside that window — what `WebviewWindow::show()` and `set_focus()` both
/// do — orders the still-miniaturized window on screen at once: it flashes at
/// its frame and only then does the genie play (measured: on screen 6 ms
/// after the call, miniaturized flag for another 690 ms). That is why the
/// status item click and the notification card used to end with a flash and
/// the window appearing out of the Dock.
///
/// So: start the genie, and ask for focus once `is_minimized()` has flipped —
/// the app is activated then and the window lands key. A window that is not
/// minimized keeps the plain `show` + `set_focus`.
pub(crate) fn present_window(window: &WebviewWindow) {
    if window.is_minimized().unwrap_or(false) {
        let _ = window.unminimize();
        let window = window.clone();
        tauri::async_runtime::spawn(async move {
            // Up to 2 s: the genie is ~0.6 s and a slow-animation setting
            // stretches it; after that the focus goes through regardless.
            for _ in 0..40 {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                if !window.is_minimized().unwrap_or(false) {
                    break;
                }
            }
            let _ = window.set_focus();
        });
        return;
    }
    let _ = window.show();
    let _ = window.set_focus();
}
