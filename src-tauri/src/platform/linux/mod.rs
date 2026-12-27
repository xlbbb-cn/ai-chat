//! Linux (and any other non-macOS/Windows desktop) — compiled for
//! `not(any(windows, target_os = "macos"))`.
//!
//! There is no window backdrop here: the blur behind a window belongs to the
//! compositor (KWin and Hyprland ship one, GNOME/Mutter ships none) and a
//! transparent window with no backdrop would show the desktop unblurred behind
//! the chrome. The notification card falls back to its painted wash, and the
//! webview's own right-click menu is handled by the page-level guard in
//! `src/utils/contextMenu.ts`.

pub(crate) mod browser;
pub(crate) mod dictation;
pub(crate) mod fs;
pub(crate) mod locale;
pub(crate) mod process;
pub(crate) mod shell;
pub(crate) mod sleep_lock;

use tauri::{AppHandle, Manager, WebviewWindow};

/// Extra bottom margin where no work-area query exists — covers a bottom panel
/// without pretending to measure one.
const SHELL_MARGIN_BOTTOM: i32 = 48;

/// No window backdrop on Linux (see the module docs).
pub(crate) fn apply_window_backdrop(
    _window: &WebviewWindow,
    _level: &str,
    _dark: bool,
) -> Option<&'static str> {
    None
}

/// No card backdrop on Linux (see the module docs).
pub(crate) fn apply_card_backdrop(
    _window: &WebviewWindow,
    _level: &str,
    _dark: bool,
) -> Option<&'static str> {
    None
}

/// Global-physical bottom-right corner of the monitor the main window sits
/// on, shaving a fixed band for the panel.
pub(crate) fn card_work_area(app: &AppHandle) -> Result<(i32, i32, i32), String> {
    let monitor = app
        .get_webview_window("main")
        .and_then(|w| w.current_monitor().ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten())
        .ok_or_else(|| "no monitor information".to_string())?;
    let pos = monitor.position();
    let size = monitor.size();
    Ok((
        pos.x + size.width as i32,
        pos.y + size.height as i32,
        SHELL_MARGIN_BOTTOM,
    ))
}

/// No-op: WebKitGTK's own menu is covered by the page-level guard in
/// `src/utils/contextMenu.ts`.
pub(crate) fn disable_default_context_menu(_window: &WebviewWindow) {}

/// Present the main window: the three setters, no state probe — GTK has no
/// Dock genie to wait for.
pub(crate) fn present_window(window: &WebviewWindow) {
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
}

/// No status bar item on Linux yet; the facade stays callable.
pub(crate) fn setup_status_bar(_app: &AppHandle) {}

/// No status bar item yet, so nothing tracks the running count.
pub(crate) fn note_turn_state(_app: &AppHandle, _state: &crate::events::TurnState) {}

/// No status bar item yet, so nothing shows the waiting-gate count.
pub(crate) fn note_gates(_app: &AppHandle, _waiting: usize) {}

/// No status bar item yet, so there is no menu to rebuild.
pub(crate) fn refresh_status_menu(_app: &AppHandle) {}

/// No status bar item yet, so there is nobody to smile.
pub(crate) fn tray_smile() {}
