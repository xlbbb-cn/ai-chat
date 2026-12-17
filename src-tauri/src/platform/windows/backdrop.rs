//! Windows window glass: Acrylic / Mica through `window-vibrancy`, DWM
//! rounding for the notification card, and the main window's monitor work
//! area.

use tauri::{AppHandle, Manager, WebviewWindow};

/// Paint the window-level backdrop for one frosted-glass level and report what
/// ended up in effect.
///
/// A webview can blur only its own pixels, so the desktop seen *through* the
/// window can only be blurred by the compositor: Mica on Windows 11, Acrylic
/// on Windows 10 (where the Mica call fails). The returned kind is what the
/// frontend writes to `<html data-vibrancy>`; `None` means no backdrop is in
/// effect and the app keeps its opaque canvas — which is also the only safe
/// answer on a platform without a supported backdrop, because a transparent
/// window with nothing behind it would show the raw, unblurred desktop.
///
/// The backdrop itself stays nearly colourless: the density of each level
/// lives in `--c-window` (`src/App.css`), so every backend lands on the same
/// contrast and the level can be changed without touching the native side.
pub(crate) fn apply_window_backdrop(
    window: &WebviewWindow,
    level: &str,
    dark: bool,
) -> Option<&'static str> {
    use window_vibrancy::{apply_acrylic, apply_mica, clear_acrylic, clear_mica};

    if level == "off" {
        // Clear both, so switching the switch off never leaves the previous
        // backdrop behind on a host that only supports one of them.
        let _ = clear_mica(window);
        let _ = clear_acrylic(window);
        return None;
    }

    // Acrylic before Mica, deliberately. Mica only samples the wallpaper, so
    // against a plain background the frame reads as a flat pane — the glass
    // this app sells is "what is behind the window is blurred", and that is
    // DWMSBT_TRANSIENTWINDOW (Acrylic), the same backdrop the Windows 11
    // flyouts use. `apply_mica` still runs first for its side effect: it is
    // the only call that sets DWMWA_USE_IMMERSIVE_DARK_MODE, which makes the
    // Acrylic tint follow the *app* theme instead of the system one, and the
    // Acrylic call then replaces the Mica backdrop it left behind.
    let mica = apply_mica(window, Some(dark)).is_ok();
    // The colour only reaches the legacy Windows 10 v1809+ path; the Windows
    // 11 system backdrop is tinted by the OS, so this stays a light wash.
    let tint: (u8, u8, u8, u8) = if dark {
        (18, 18, 18, 120)
    } else {
        (250, 250, 250, 120)
    };
    if apply_acrylic(window, Some(tint)).is_ok() {
        return Some("acrylic");
    }
    if mica {
        return Some("mica");
    }
    None
}

/// Round the card window the way Windows 11 rounds every app window — the
/// main frame included: `DWMWCP_ROUND` clips the window, and the Acrylic
/// backdrop it carries, at the system's own corner radius (the `--r-toast`
/// value in `src/App.css`, which the painted frame also uses). Without it the
/// frameless card (`shadow: false`, no WS_THICKFRAME) stays square and the
/// backdrop sheet pokes out past the painted frame's rounded corners. Older
/// Windows refuses the attribute and changes nothing; the painted `--r-toast`
/// corner remains.
fn round_window(window: &WebviewWindow) {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
        DWM_WINDOW_CORNER_PREFERENCE,
    };

    // Tauri's `HWND` may be a different windows-sys revision's type; bridge
    // through `usize` the same way `card_work_area` does.
    let Some(hwnd) = window
        .hwnd()
        .ok()
        .map(|h| h.0 as usize as *mut core::ffi::c_void)
    else {
        return;
    };
    let hwnd: HWND = hwnd;
    let preference: DWM_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND;
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            &preference as *const DWM_WINDOW_CORNER_PREFERENCE as *const core::ffi::c_void,
            std::mem::size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
        );
    }
}

/// The notification card's backdrop: the main window's Acrylic / Mica recipe
/// plus the DWM rounding the card window carries.
pub(crate) fn apply_card_backdrop(
    window: &WebviewWindow,
    level: &str,
    dark: bool,
) -> Option<&'static str> {
    // The card asks for the OS's own corner (`DWMWCP_ROUND`, 8px — `--r-toast`),
    // which the main frame does not have: the frame is frameless and paints its
    // 4px itself (`--r-window`), while the card's artwork is drawn to the 8px
    // the compositor gives it. Safe to repeat on every backdrop refresh — the
    // Acrylic / Mica backends clear before they apply.
    round_window(window);
    apply_window_backdrop(window, level, dark)
}

/// Global-physical bottom-right corner of the usable area, plus any extra
/// margin the platform shell needs at the bottom.
///
/// Windows asks the nearest monitor of the main window for its real work area
/// (taskbar excluded) through `GetMonitorInfoW`, so no extra margin is needed.
pub(crate) fn card_work_area(app: &AppHandle) -> Result<(i32, i32, i32), String> {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };

    // Tauri's `HWND` may be a different windows-sys revision's type; bridge
    // through `usize` so the cast works for both the isize and the pointer
    // spelling.
    let hwnd = app
        .get_webview_window("main")
        .and_then(|w| w.hwnd().ok())
        .map(|h| h.0 as usize as *mut core::ffi::c_void)
        .ok_or_else(|| "main window handle unavailable".to_string())?;
    let hwnd: HWND = hwnd;
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    if monitor.is_null() {
        return Err("no monitor for the main window".to_string());
    }
    let mut info: MONITORINFO = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    if unsafe { GetMonitorInfoW(monitor, &mut info) } == 0 {
        return Err("GetMonitorInfoW failed".to_string());
    }
    Ok((info.rcWork.right, info.rcWork.bottom, 0))
}
