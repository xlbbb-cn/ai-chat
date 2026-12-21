// Extracted from `lib.rs`. Kept reachable as `crate::<Name>` through the
// re-exports in `lib.rs`, so no caller changed.
//
// Window-level OS integration (backdrops, the card's work area, the context
// menu switch, the macOS status bar) lives in `crate::platform`.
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
/// On Windows the plugin invokes this callback on the main thread from a
/// `WM_COPYDATA` handler, where Tauri dispatches window messages inline.
/// Windows lets `set_focus` succeed because the second instance hands over
/// the foreground right (`AllowSetForegroundWindow`) before the plugin exits
/// it. The macOS menu bar status item and the notification card use it too
/// (`platform/macos/status_bar.rs`, `notify.rs`).
///
/// The presentation itself is per-OS (`platform::present_window`): macOS
/// restores a minimized window through the Dock's genie and asks for focus
/// only after it has landed — ordering the window front while it is still
/// miniaturized is a flash. The other platforms send the three setters.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
#[allow(dead_code)] // release-only: debug builds never register the plugin
pub(crate) fn focus_main_window(app: &AppHandle) {
    // On macOS the app may be hidden (no Dock icon): re-show it first.
    crate::platform::restore_app_in_dock(app);
    if let Some(window) = app.get_webview_window("main") {
        crate::platform::present_window(&window);
    }
}

// ─── Window backdrop (frosted glass) ─────────────────────────────────────────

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
    crate::notify::apply_notify_backdrop(window.app_handle(), Some(dark));
    crate::platform::apply_window_backdrop(&window, &level, dark).map(str::to_string)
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
        // backdrop to show through (`crate::platform::apply_window_backdrop`).
        // On macOS the call only exists because the `macos-private-api` feature
        // is on; without it this line is a compile error there, not a fallback.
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
