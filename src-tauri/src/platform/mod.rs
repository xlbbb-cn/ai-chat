//! Platform-specific code — one folder per OS, dispatched by `cfg`.
//!
//! Window-level OS integration is the one thing that genuinely differs per
//! desktop, so it lives here instead of behind `#[cfg(target_os)]` branches in
//! `window.rs` / `notify.rs`:
//!
//! - `macos/` — `backdrop.rs` (the `NSVisualEffectView` sheet behind the main
//!   frame and the `Popover` sheet behind the notification card) and
//!   `status_bar.rs` (the menu bar rabbit: blink, running-session badge, left
//!   click focuses the window, right click starts a new conversation)
//! - `windows/` — `backdrop.rs` (Acrylic / Mica, DWM rounding for the card,
//!   the monitor work area) and `context_menu.rs` (WebView2's own right-click
//!   menu off in release builds)
//! - `linux/` — no window backdrop (the blur behind a window belongs to the
//!   compositor), the monitor work area with a dock margin, no-ops for the
//!   rest; compiled for every non-macOS/Windows target.
//!
//! Every module exposes the same facade, which the rest of the crate calls
//! through this file — callers never write a `target_os` check themselves.

use tauri::{AppHandle, WebviewWindow};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as os;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as os;

#[cfg(not(any(windows, target_os = "macos")))]
mod linux;
#[cfg(not(any(windows, target_os = "macos")))]
use linux as os;

/// Paint the window-level backdrop for one frosted-glass level and report
/// what ended up in effect (`mica` / `acrylic` / `vibrancy`), or `None` when
/// no backdrop is in effect. Called on startup and from
/// [`crate::set_window_vibrancy`]; `None` keeps the opaque canvas.
pub(crate) fn apply_window_backdrop(
    window: &WebviewWindow,
    level: &str,
    dark: bool,
) -> Option<&'static str> {
    os::apply_window_backdrop(window, level, dark)
}

/// The notification card's own material for one glass level: Windows reuses
/// the window recipe and rounds the card, macOS picks `Popover`, Linux has
/// none (the card falls back to its painted wash).
pub(crate) fn apply_card_backdrop(
    window: &WebviewWindow,
    level: &str,
    dark: bool,
) -> Option<&'static str> {
    os::apply_card_backdrop(window, level, dark)
}

/// Global-physical bottom-right corner of the usable area, plus any extra
/// margin the platform shell needs at the bottom.
pub(crate) fn card_work_area(app: &AppHandle) -> Result<(i32, i32, i32), String> {
    os::card_work_area(app)
}

/// Turn the webview's built-in right-click menu off — release builds only.
pub(crate) fn disable_default_context_menu(window: &WebviewWindow) {
    os::disable_default_context_menu(window)
}

/// Add the platform's persistent app entry point: the macOS menu bar status
/// item (the blinking rabbit). No-op on the other platforms.
pub(crate) fn setup_status_bar(app: &AppHandle) {
    os::setup_status_bar(app)
}

/// One session's turn started or settled — the macOS status bar keeps its
/// running-session badge in step with the same `turn-state` stream the
/// History panel reads. No-op on the other platforms.
pub(crate) fn note_turn_state(app: &AppHandle, state: &crate::events::TurnState) {
    os::note_turn_state(app, state)
}
