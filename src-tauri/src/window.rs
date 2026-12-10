// Extracted from `lib.rs`. Kept reachable as `crate::<Name>` through the
// re-exports in `lib.rs`, so no caller changed.
use serde::Deserialize;
use std::fs;
use std::path::PathBuf;
use tauri::{AppHandle, Manager};
/// `dirs::data_dir()/<identifier>` — the path `app.path().app_data_dir()`
/// resolves to (Tauri's `PathResolver::app_data_dir` uses `dirs::data_dir()`,
/// *not* the local variant; on Windows that is `%APPDATA%`, i.e. Roaming).
///
/// Needed *before* Tauri exists: the single-instance plugin and the primary
/// lock are both decided at process start, long before `setup` runs. If this
/// ever disagrees with Tauri, `setup` re-claims under the real directory — a
/// mismatch here would otherwise read (and seed) a default config in a
/// directory the app does not use.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub(crate) fn app_data_dir_before_tauri(identifier: &str) -> Option<PathBuf> {
    dirs::data_dir().map(|dir| dir.join(identifier))
}

/// Just the one field the plugin wiring needs, so a config that is missing,
/// half-written, or from an older version falls back to the default instead of
/// failing to parse.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
#[derive(Deserialize)]
struct SingleInstanceProbe {
    #[serde(default = "crate::update::default_true")]
    single_instance: bool,
}

/// The persisted `single_instance` switch, readable *before* Tauri exists.
///
/// The plugin decides at registration time whether a second process is
/// terminated, so the flag cannot come from `AppState` (managed in `setup`,
/// after the builder). `dirs::data_dir()/identifier` is the same path
/// `app.path().app_data_dir()` resolves to.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
#[allow(dead_code)] // release-only: debug builds never register the plugin
pub(crate) fn persisted_single_instance(identifier: &str) -> bool {
    let Some(data_dir) = app_data_dir_before_tauri(identifier) else {
        return true;
    };
    fs::read_to_string(data_dir.join("config.json"))
        .ok()
        .and_then(|raw| serde_json::from_str::<SingleInstanceProbe>(&raw).ok())
        .map(|probe| probe.single_instance)
        .unwrap_or(true)
}

/// Bring the window of the already-running instance back to the front.
///
/// Only setters are sent, with no state probe (`unminimize` runs
/// unconditionally): on Windows the plugin invokes this callback on the main
/// thread from a `WM_COPYDATA` handler, where Tauri dispatches window messages
/// inline. Windows lets `set_focus` succeed because the second instance hands
/// over the foreground right (`AllowSetForegroundWindow`) before the plugin
/// exits it.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
#[allow(dead_code)] // release-only: debug builds never register the plugin
pub(crate) fn focus_main_window(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    let _ = app.show();
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

// ─── Window backdrop (frosted glass) ─────────────────────────────────────────

/// Paint the window-level backdrop for one frosted-glass level and report what
/// ended up in effect.
///
/// A webview can blur only its own pixels, so the desktop seen *through* the
/// window can only be blurred by the compositor: Mica on Windows 11, Acrylic
/// on Windows 10 (where the Mica call fails) and an `NSVisualEffectView` sheet
/// on macOS. The returned kind is what the frontend writes to
/// `<html data-vibrancy>`; `None` means no backdrop is in effect and the app
/// keeps its opaque canvas — which is also the only safe answer on a platform
/// without a supported backdrop, because a transparent window with nothing
/// behind it would show the raw, unblurred desktop.
///
/// The backdrop itself stays nearly colourless: the density of each level
/// lives in `--c-window` (`src/App.css`), so every backend lands on the same
/// contrast and the level can be changed without touching the native side.
#[cfg(target_os = "windows")]
pub(crate) fn apply_window_backdrop(
    window: &tauri::WebviewWindow,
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

/// The desktop toast's corner radius — `--r-toast: 8px` in `src/App.css`.
///
/// The card is the one window the app asks DWM to round (`round_window` in
/// `notify.rs`, `DWMWCP_ROUND`), and 8px is the OS's own radius there, so the
/// card's painted corner, its backdrop and its window silhouette share one
/// corner. The main frame is not in this class — see `FRAME_CORNER_RADIUS`.
#[cfg(target_os = "macos")]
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
#[cfg(target_os = "macos")]
pub(crate) const FRAME_CORNER_RADIUS: f64 = 4.0;

/// macOS twin of the Windows backdrop above: AppKit's `NSVisualEffectView`.
///
/// The frame is transparent on macOS only because `macos-private-api` is on
/// (`tauri` feature in `Cargo.toml` + `app.macOSPrivateApi` in
/// `tauri.conf.json`, which compiles wry's private `drawsBackground` KVC off);
/// this sheet is what the `--c-window` tint then sits on.
#[cfg(target_os = "macos")]
pub(crate) fn apply_window_backdrop(
    window: &tauri::WebviewWindow,
    level: &str,
    dark: bool,
) -> Option<&'static str> {
    use window_vibrancy::{
        apply_vibrancy, clear_vibrancy, NSVisualEffectMaterial, NSVisualEffectState,
    };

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

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub(crate) fn apply_window_backdrop(
    _window: &tauri::WebviewWindow,
    _level: &str,
    _dark: bool,
) -> Option<&'static str> {
    // No window backdrop on Linux: the config promises a glass level, not a
    // platform feature — the blur behind a window belongs to the WM (KWin and
    // Hyprland ship one, GNOME/Mutter ships none) and a transparent window with
    // no backdrop would show the desktop unblurred behind the chrome.
    None
}

/// Re-apply the window backdrop for a frosted-glass level (`off`, `subtle`,
/// `standard`, `strong`) and the theme it should match.
///
/// Returns the kind now in effect (`mica` / `acrylic` / `vibrancy`) or `None`;
/// the frontend writes that to `<html data-vibrancy>`, which is the only switch
/// that turns the translucent window tokens on. Called on startup (see `setup`)
/// and from Settings → Appearance, including the live preview.
pub(crate) fn set_window_vibrancy(
    window: tauri::WebviewWindow,
    level: String,
    dark: bool,
) -> Option<String> {
    // The notification card follows the same glass level / theme tint; the
    // fire-and-forget result only feeds the card's own attribute handling.
    crate::notify::apply_notify_backdrop(window.app_handle());
    apply_window_backdrop(&window, &level, dark).map(str::to_string)
}

/// Create the one visible window.
///
/// Mirrors what `tauri.conf.json` used to declare under `app.windows` — that
/// array is empty now, so Tauri creates nothing itself and a failure comes back
/// as a `Result` we can report instead of `panic!("Failed to setup app: {e}")`,
/// whose message a `windows_subsystem = "windows"` build has nowhere to print.
pub(crate) fn create_main_window(
    app: &mut tauri::App,
) -> Result<tauri::WebviewWindow, tauri::Error> {
    tauri::WebviewWindowBuilder::new(app, "main", tauri::WebviewUrl::App("index.html".into()))
        .title("Rabbit Chat Studio")
        .inner_size(1000.0, 720.0)
        .min_inner_size(800.0, 500.0)
        .decorations(false)
        .shadow(true)
        // Transparent on all three desktops, so the frame's glass has a native
        // backdrop to show through (`apply_window_backdrop`). On macOS the call
        // only exists because the `macos-private-api` feature is on; without it
        // this line is a compile error there, not a fallback.
        .transparent(true)
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The single-instance switch is read from `config.json` before Tauri
    /// starts, so the probe must tolerate a config that predates the field.
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    #[test]
    fn single_instance_probe_defaults_on_and_reads_the_switch() {
        let legacy: SingleInstanceProbe = serde_json::from_str(r#"{"model":"gpt-4o-mini"}"#)
            .expect("a partial config still parses");
        assert!(legacy.single_instance, "a missing field means enabled");

        let off: SingleInstanceProbe =
            serde_json::from_str(r#"{"single_instance":false}"#).expect("the switch parses");
        assert!(!off.single_instance);
    }
}
