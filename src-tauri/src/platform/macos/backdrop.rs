//! macOS window glass: AppKit's `NSVisualEffectView` through `window-vibrancy`.
//!
//! Two sheets, two materials:
//! - the main frame gets `UnderWindowBackground` ([`apply_window_backdrop`]) —
//!   it blurs what is behind the window, the desktop and any window under it;
//! - the notification card gets `Popover` ([`apply_card_backdrop`]) — a toast
//!   is a popover, not a window, and it must not stack the frame's
//!   `UnderWindowBackground` sheet underneath its own.
//!
//! The frame is transparent on macOS only because `macos-private-api` is on
//! (`tauri` feature in `Cargo.toml` + `app.macOSPrivateApi` in
//! `tauri.conf.json`, which compiles wry's private `drawsBackground` KVC off);
//! these sheets are what the `--c-window` / `--c-toast` tint then sits on.

use tauri::{AppHandle, Manager, WebviewWindow};
use window_vibrancy::{
    apply_vibrancy, clear_vibrancy, NSVisualEffectMaterial, NSVisualEffectState,
};

/// The desktop toast's corner radius — `--r-toast: 8px` in `src/App.css`.
///
/// The card is the one window the app asks the OS to round (`round_window` in
/// `src-tauri/src/platform/windows/backdrop.rs`, `DWMWCP_ROUND`), and 8px is
/// the OS's own radius there, so the card's painted corner, its backdrop and
/// its window silhouette share one corner. The main frame is not in this class
/// — see [`FRAME_CORNER_RADIUS`].
pub(crate) const WINDOW_CORNER_RADIUS: f64 = 8.0;

/// The main frame's corner radius — `--r-window: 4px` in `src/App.css`.
///
/// A frameless window has no OS-drawn corner (Windows leaves it square; DWM
/// rounds only the toast above), so the frame's silhouette is painted by the
/// webview: `<html data-window="frame">` clips the whole window with
/// `clip-path: inset(0 round var(--r-window))`
/// (`docs/agents/interface-design.md` → *Radii*). macOS is the one platform
/// where a *native* surface carries a corner too — the vibrancy sheet sits
/// behind the webview — so the sheet is told the same value; otherwise 4px of
/// its arc would show outside the painted corner.
pub(crate) const FRAME_CORNER_RADIUS: f64 = 4.0;

/// Extra bottom margin where no work-area query exists — covers a bottom dock
/// without pretending to measure one.
const SHELL_MARGIN_BOTTOM: i32 = 48;

/// Paint the main frame's backdrop: AppKit's `NSVisualEffectView`.
pub(crate) fn apply_window_backdrop(
    window: &WebviewWindow,
    level: &str,
    dark: bool,
) -> Option<&'static str> {
    // The material takes its tone from the *app appearance*, not from this
    // app's own light/dark switch (a CSS decision), so a forced dark theme over
    // a light system would sit on a light-tinted blur. Pinning the appearance is
    // the macOS counterpart of what `apply_mica` does in the Windows branch
    // (`DWMWA_USE_IMMERSIVE_DARK_MODE`). Theme is app-wide on macOS.
    //
    // Pinned only for an explicit `light` / `dark` choice. Under `auto` — the
    // default, and what a config with no `theme` means — the appearance has to
    // stay unset: the webview's `prefers-color-scheme` inherits from it, and the
    // OS-follow listener in `App.tsx` reads that query, so a pinned appearance
    // would freeze the app at the value it was pinned with.
    let explicit = matches!(
        window
            .app_handle()
            .try_state::<crate::AppState>()
            .and_then(|state| crate::util::lock_recover(&state.config).theme.clone())
            .as_deref(),
        Some("dark") | Some("light")
    );
    let _ = window.set_theme(if explicit {
        Some(if dark {
            tauri::Theme::Dark
        } else {
            tauri::Theme::Light
        })
    } else {
        None
    });

    // `apply_vibrancy` inserts one more sheet per call and the level is re-applied
    // on every live preview and theme change, so clear first: the call is O(1)
    // and returns `Ok(false)` when nothing was there.
    let _ = clear_vibrancy(window);
    if level == "off" {
        // Same intent as the Windows branch: "off" leaves no previous backdrop
        // behind.
        return None;
    }

    // `UnderWindowBackground` blurs what is *behind the window* — the desktop
    // and any window under it — which is the promise the frame's glass makes
    // (`WindowBackground` reads as a lighter window fill and `HudWindow` forces
    // its own dark tone). The state follows the window, so an inactive app
    // greys out the way the system's own glass does; the density per level
    // stays in `--c-window`, exactly as on Windows.
    apply_vibrancy(
        window,
        NSVisualEffectMaterial::UnderWindowBackground,
        Some(NSVisualEffectState::FollowsWindowActiveState),
        // A frameless macOS window is not rounded by the OS, so the sheet
        // carries the radius and the silhouette matches the painted frame
        // (`--r-window`, clipped on `<html>` in `src/App.css`).
        Some(FRAME_CORNER_RADIUS),
    )
    .ok()
    .map(|()| "vibrancy")
}

/// Paint the notification card's backdrop: the `Popover` material.
///
/// `dark` is unused here — it re-tints the Windows Acrylic sheet, while the
/// material follows the app appearance, which the main frame pins.
pub(crate) fn apply_card_backdrop(
    window: &WebviewWindow,
    level: &str,
    dark: bool,
) -> Option<&'static str> {
    let _ = dark;
    // Cleared first, so a refresh never stacks a second sheet, and so "off"
    // leaves nothing behind (same intent as the main frame's branch).
    let _ = clear_vibrancy(window);
    if level == "off" {
        return None;
    }
    apply_vibrancy(
        window,
        NSVisualEffectMaterial::Popover,
        Some(NSVisualEffectState::FollowsWindowActiveState),
        // `--r-toast` — the card's painted corner, and the corner the card
        // window itself is rounded to (the main frame paints its own:
        // `FRAME_CORNER_RADIUS`), so the material's corner is the painted
        // corner.
        Some(WINDOW_CORNER_RADIUS),
    )
    .ok()
    .map(|()| "vibrancy")
}

/// Global-physical bottom-right corner of the monitor the main window sits
/// on, shaving a fixed band for the dock.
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
