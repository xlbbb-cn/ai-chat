//! The desktop notification card — a second, frameless webview window.
//!
//! When a chat turn settles (done or failed) while the main window is
//! minimized or not focused, the frontend calls [`show_notify_card`]: this
//! module creates-or-reuses the `notify` window — prewarmed a few seconds
//! after startup (`lib.rs`'s setup), created on demand before that — places it
//! at the bottom-right corner of the screen, pushes the title / body to its
//! webview and shows it. The card
//! is the app's own UI (see `notify.html` / `src/notify.tsx` and the
//! `.notify-*` rules in `src/App.css`), so its frosted-glass card follows the
//! same tokens and glass levels as the main frame — an OS toast would be
//! drawn by Windows and could not carry either the app's glass look or the
//! card's artwork.
//!
//! Windows paints the backdrop with the same Acrylic recipe as the main
//! window (`crate::apply_window_backdrop`); macOS gets a real vibrancy view
//! (a toast card is exactly the transient surface the material is for); Linux
//! has no compositor API to ask, so the card falls back to the painted wash
//! (`data-glass-fallback`), like the main frame does.
//!
//! Behaviour contract:
//! - the window never steals focus on show (`focus: false` + a hidden show)
//! - it is hidden again by its own 6 s timer (hover pauses it), by a click
//!   (which also focuses the main window and re-assigns the conversation the
//!   card named), or when the main window gains focus (`Focused(true)` in
//!   `lib.rs`'s window event handler)
//! - its `CloseRequested` is intercepted, so a stray close only hides it and the
//!   card survives app-lifetime; the single destroy path is the main window's
//!   teardown in `lib.rs`, which removes the card first so the runtime's
//!   `windows.is_empty()` exit can fire on its own

use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use tauri::{AppHandle, Manager, WebviewWindow};

pub const NOTIFY_WINDOW: &str = "notify";

/// The card webview is alive and its listeners are mounted. Flipped by the
/// mount call of `refresh_notify_backdrop` (notify.tsx always asks for the
/// backdrop state on mount); an on-demand card waits for it before the first
/// show, so a freshly created webview never shows blank and never loses the
/// `notify-show` event.
static NOTIFY_READY: AtomicBool = AtomicBool::new(false);

/// Serializes "check-then-build" across the two creators (the prewarm task and
/// an early toast). Without it both can observe the window missing and race
/// two same-label builds — one losing. The lock is never held across the
/// mount wait, so it cannot deadlock.
static NOTIFY_CREATE_LOCK: Mutex<()> = Mutex::new(());

/// Logical size of the card. Must match the `.notify-card` design in
/// `src/App.css` (fixed on purpose: a toast card does not resize).
const CARD_WIDTH: f64 = 348.0;
/// The card's own content height, exactly: 56px content (the artwork and the
/// two-line text column are both 56) + 2×12 padding + 2×1 hairline. A one-line
/// body and a two-line body therefore come out the same 82 — the painted
/// surface always covers the window. A taller card is clipped by the window, a
/// shorter one leaves a band of the window's own (unpainted) background
/// showing.
const CARD_HEIGHT: f64 = 82.0;
/// Gap between the card and the work-area edges (physical px).
const MARGIN_RIGHT: i32 = 12;
const MARGIN_BOTTOM: i32 = 12;
/// Extra bottom margin on macOS / Linux, where no work-area query exists —
/// covers a bottom dock / panel without pretending to measure one.
#[cfg(any(target_os = "macos", target_os = "linux"))]
const SHELL_MARGIN_BOTTOM: i32 = 48;
/// Generation counter for the hard-cap guard: only the spawn belonging to the
/// latest show may force-hide the window.
static NOTIFY_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Serialize, Clone)]
struct NotifyPayload {
    title: String,
    body: String,
    kind: String,
    /// The conversation the card is about, if any: `focus_main_from_notify`
    /// hands it back to the webview so the click lands *on that conversation*
    /// instead of on whatever was open when the turn settled.
    session_id: Option<String>,
}

/// Create the notification card window, or return the existing one.
///
/// The window used to be declared in `tauri.conf.json`, which paid a full
/// second webview (renderer process, the 355 KB card artwork, the shared
/// stylesheet) before the main window's first paint. It is now created by the
/// prewarm task a few seconds after startup (`lib.rs`'s setup), and on demand
/// here when a toast arrives earlier than that.
///
/// Blocking (WebView2 window creation) — call from `spawn_blocking` or a sync
/// command thread, never directly inside an async task body.
pub fn ensure_notify_window(app: &AppHandle) -> Result<WebviewWindow, String> {
    // Poisoning a mutex that only guards creation is harmless — proceed.
    let _guard = NOTIFY_CREATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(window) = app.get_webview_window(NOTIFY_WINDOW) {
        return Ok(window);
    }
    let builder = tauri::WebviewWindowBuilder::new(
        app,
        NOTIFY_WINDOW,
        tauri::WebviewUrl::App("notify.html".into()),
    )
    // Mirrors the previous `notify` entry in `tauri.conf.json` exactly:
    // hidden, frameless, no shadow, outside the task bar, never activated.
    // The show path (`window.show()`) relies on this — the user's current
    // application must keep the foreground.
    .title("Rabbit Chat Studio")
    .inner_size(CARD_WIDTH, CARD_HEIGHT)
    .visible(false)
    .decorations(false)
    .shadow(false)
    // Transparent on every platform: the app enables `macos-private-api`
    // (`Cargo.toml`), so the card's `Popover` sheet is visible on macOS too —
    // while that feature was off the material sat behind an opaque WKWebView and
    // the card's glass never showed there.
    .transparent(true);

    let window = builder
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .skip_taskbar(true)
        .focused(false)
        .always_on_top(true)
        .build()
        .map_err(|e| e.to_string())?;
    // Release only (see `webview_menu`): a toast whose right-click offered
    // "Reload", "Save as…" and "Inspect" would be the last browser surface left
    // in the app.
    crate::webview_menu::disable_default_context_menu(&window);
    Ok(window)
}

/// Show the notification card with `title` / `body`.
///
/// `kind` is `"done"` or `"error"` — the card UI colours the title from it
/// (semantic status only, per docs/agents/DESIGN.md).
///
/// `session_id` is the conversation the card speaks for (`None` for a card a
/// plugin raised): the click reads it back from the payload, so the card is the
/// only place the id has to travel.
pub(crate) async fn show_notify_card(
    app: AppHandle,
    title: String,
    body: String,
    kind: String,
    session_id: Option<String>,
) -> Result<(), String> {
    // The card may not exist yet: the prewarm task creates it a few seconds
    // after startup, and an earlier toast creates it here. A freshly created
    // webview needs its page load before it can render or listen, so the
    // first use waits for the mount signal (`NOTIFY_READY`, set by the card's
    // mount call of `refresh_notify_backdrop`) instead of showing a blank
    // card and losing the event. A card that never answers still shows after
    // the deadline and is force-hidden 30 s later, as before.
    let created = app.get_webview_window(NOTIFY_WINDOW).is_none();
    let app_for_build = app.clone();
    let window = tauri::async_runtime::spawn_blocking(move || ensure_notify_window(&app_for_build))
        .await
        .map_err(|e| format!("notify window task failed: {e}"))??;
    if created {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !NOTIFY_READY.load(Ordering::SeqCst) && std::time::Instant::now() < deadline {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    }
    if let Err(err) = position_bottom_right(&app, &window) {
        // A stale position is better than no notification; leave the window
        // wherever it was (first run: the config's default position).
        eprintln!("notify: placement failed: {err}");
    }
    let _ = window.set_always_on_top(true);
    crate::events::emit_to(
        &app,
        NOTIFY_WINDOW,
        crate::events::NOTIFY_SHOW,
        NotifyPayload { title, body, kind, session_id },
    );
    // The card webview listens for `notify-show` to render; the window itself
    // is only the canvas. `show()` never activates it (tao uses
    // SW_SHOWNOACTIVATE, and the builder carries `focused: false`), so the
    // user's current application keeps the foreground.
    window.show().map_err(|e| e.to_string())?;

    // Insurance against a card webview that never answered (load failure, dev
    // reload): the card is always gone after 30 s, hovered or not. A newer
    // show bumps the generation, so only the latest card can be force-hidden.
    let seq = NOTIFY_SEQ.fetch_add(1, Ordering::SeqCst);
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        if NOTIFY_SEQ.load(Ordering::SeqCst) != seq {
            return;
        }
        if let Some(window) = handle.get_webview_window(NOTIFY_WINDOW) {
            if window.is_visible().unwrap_or(false) {
                let _ = window.hide();
            }
        }
    });
    Ok(())
}

/// Hide the card. Called by the card UI itself (auto-dismiss timer).
pub(crate) fn hide_notify_card(window: WebviewWindow) {
    let _ = window.hide();
}

/// Clicking the card hides it and brings the main window back, un-minimized
/// and focused — the toast's one interaction, mirroring a system toast click.
///
/// When the card names a conversation, the main webview is told to open it in
/// the same breath: the click means "show me that reply", and the reply may
/// belong to a conversation the user left behind (it is in the history, or its
/// turn is still running as a background driver). The event is addressed to the
/// `main` window by label and never awaited — the card is already gone.
pub(crate) fn focus_main_from_notify(
    app: AppHandle,
    window: WebviewWindow,
    session_id: Option<String>,
) {
    let _ = window.hide();
    crate::focus_main_window(&app);
    if let Some(session_id) = session_id {
        crate::events::emit_to(
            &app,
            "main",
            crate::events::NOTIFY_OPEN_SESSION,
            crate::events::NotifyOpen { session_id },
        );
    }
}

/// The card window asks for the current backdrop state on mount and before
/// every show, instead of being pushed one: an `eval` from `setup` can race
/// the webview load and the attribute would be silently lost. Returns the
/// backdrop kind in effect (`mica` / `acrylic` / `vibrancy`) or `None` —
/// `None` means the card paints its own fallback wash.
pub(crate) fn refresh_notify_backdrop(app: AppHandle) -> Option<String> {
    // The mount call doubles as the readiness signal for an on-demand card
    // (see `show_notify_card`): from here the webview can receive events.
    NOTIFY_READY.store(true, Ordering::SeqCst);
    apply_notify_backdrop(&app)
}

/// Round the card window the way Windows 11 rounds every app window — the
/// main frame included: `DWMWCP_ROUND` clips the window, and the Acrylic
/// backdrop it carries, at the system's own corner radius (the `--r-toast`
/// value in `src/App.css`, which the painted frame also uses). Without it the
/// frameless card (`shadow: false`, no WS_THICKFRAME) stays square and the
/// backdrop sheet pokes out past the painted frame's rounded corners. Older
/// Windows refuses the attribute and changes nothing; the painted `--r-toast`
/// corner remains.
#[cfg(target_os = "windows")]
fn round_window(window: &WebviewWindow) {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
        DWM_WINDOW_CORNER_PREFERENCE,
    };

    // Tauri's `HWND` may be a different windows-sys revision's type; bridge
    // through `usize` the same way `work_area_bottom_right` does.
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

/// Apply the frosted-glass backdrop to the notification window (idempotent)
/// and write the matching attribute into its document.
///
/// Called at card mount, before every show and whenever the main window's
/// `set_window_vibrancy` command runs, so a Settings change re-tints the card
/// on the spot.
pub fn apply_notify_backdrop(app: &AppHandle) -> Option<String> {
    let window = app.get_webview_window(NOTIFY_WINDOW)?;
    // The card asks for the OS's own corner (`DWMWCP_ROUND`, 8px — `--r-toast`),
    // which the main frame does not have: the frame is frameless and paints its
    // 4px itself (`--r-window`), while the card's artwork is drawn to the 8px
    // the compositor gives it. Safe to repeat on every backdrop refresh — each
    // backend clears before it applies (see the macOS block below).
    #[cfg(target_os = "windows")]
    round_window(&window);
    let (level, dark) = {
        let state = app.try_state::<crate::AppState>()?;
        let config = crate::util::lock_recover(&state.config);
        (
            config
                .glass_effect
                .clone()
                .unwrap_or_else(|| "standard".to_string()),
            config.theme.as_deref() == Some("dark"),
        )
    };
    // Windows carries the main window's recipe over; Linux answers `None`
    // (fallback wash). macOS picks its own material below — a toast is a
    // popover, not a window, and it must not stack the frame's
    // `UnderWindowBackground` sheet underneath its own.
    #[cfg(not(target_os = "macos"))]
    let kind = crate::apply_window_backdrop(&window, &level, dark);
    #[cfg(target_os = "macos")]
    let kind = {
        use window_vibrancy::{
            apply_vibrancy, clear_vibrancy, NSVisualEffectMaterial, NSVisualEffectState,
        };
        // `dark` re-tints the Windows Acrylic sheet; the material here follows
        // the app appearance, which the main frame pins.
        let _ = dark;
        // Cleared first, so a refresh never stacks a second sheet, and so "off"
        // leaves nothing behind (same intent as the Windows branch).
        let _ = clear_vibrancy(&window);
        if level == "off" {
            None
        } else {
            apply_vibrancy(
                &window,
                NSVisualEffectMaterial::Popover,
                Some(NSVisualEffectState::FollowsWindowActiveState),
                // `--r-toast` — the card's painted corner, and the corner the
                // card window itself is rounded to (the main frame paints its
                // own: `FRAME_CORNER_RADIUS`), so the material's corner is the
                // painted corner.
                Some(crate::WINDOW_CORNER_RADIUS),
            )
            .ok()
            .map(|()| "vibrancy")
        }
    };
    let script = match kind {
        Some(k) => format!(
            "document.documentElement.setAttribute('data-vibrancy','{k}');\
             document.documentElement.removeAttribute('data-glass-fallback');"
        ),
        None => "document.documentElement.removeAttribute('data-vibrancy');\
                 document.documentElement.setAttribute('data-glass-fallback','');"
            .to_string(),
    };
    let _ = window.eval(&script);
    kind.map(str::to_string)
}

/// Place the card at the bottom-right of the area it may occupy, so it reads
/// like the system's own toast position.
fn position_bottom_right(app: &AppHandle, window: &WebviewWindow) -> Result<(), String> {
    let (right, bottom, extra_bottom) = work_area_bottom_right(app)?;
    let scale = window.scale_factor().map_err(|e| e.to_string())?;
    let w = (CARD_WIDTH * scale).round() as i32;
    let h = (CARD_HEIGHT * scale).round() as i32;
    let x = (right - MARGIN_RIGHT - w).max(0);
    let y = (bottom - extra_bottom - MARGIN_BOTTOM - h).max(0);
    window
        .set_position(tauri::PhysicalPosition::new(x, y))
        .map_err(|e| e.to_string())
}

/// Global-physical bottom-right corner of the usable area, plus any extra
/// margin the platform shell needs at the bottom.
///
/// Windows asks the nearest monitor of the main window for its real work area
/// (taskbar excluded) through `GetMonitorInfoW`; macOS / Linux get the full
/// monitor bounds and shave a fixed band for the dock / panel.
#[cfg(target_os = "windows")]
fn work_area_bottom_right(app: &AppHandle) -> Result<(i32, i32, i32), String> {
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

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn work_area_bottom_right(app: &AppHandle) -> Result<(i32, i32, i32), String> {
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
