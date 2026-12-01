//! The webview's own right-click menu, switched off in release builds.
//!
//! Every platform's webview draws a *browser* context menu on right-click —
//! reload, save the page, print, and Inspect — none of which is an app action,
//! so a shipped build must not offer it. `tauri dev` keeps it deliberately:
//! Inspect is the only way into a running page, and the file logger is
//! debug-only as well (`logger.rs`), so a release build with the menu gone has
//! no diagnostic surface left at all (see the gotcha in `docs/agents/workflow.md`).
//!
//! Windows switches it off at the source, through the WebView2 settings object
//! (`AreDefaultContextMenusEnabled`). That covers the whole webview — the
//! scroll bars and the gaps between elements, which never raise a DOM
//! `contextmenu` event, included. macOS and Linux keep the webview's menu until
//! the page intercepts the event, so their release builds rely on the
//! page-level guard in `src/utils/contextMenu.ts` instead.

use tauri::WebviewWindow;

/// Turn the webview's built-in context menu off — release builds only.
///
/// Call once per webview right after it is created: the settings object exists
/// from that moment on and the change applies immediately.
#[cfg(windows)]
pub(crate) fn disable_default_context_menu(window: &WebviewWindow) {
    // Runtime check, not `#[cfg(not(debug_assertions))]`: `cargo check` always
    // compiles a debug profile, so a cfg'd-out COM call would not be
    // type-checked until someone happened to build a release.
    if cfg!(debug_assertions) {
        return;
    }
    // `with_webview` forwards the closure to the event loop and blocks until it
    // has run, which is the apartment WebView2 wants its COM calls in.
    let _ = window.with_webview(|webview| unsafe {
        // A runtime older than 1.0.0.9 has no such setting; the page-level
        // guard is then the only thing left, so failing quietly is deliberate.
        if let Ok(settings) = webview
            .controller()
            .CoreWebView2()
            .and_then(|core| core.Settings())
        {
            let _ = settings.SetAreDefaultContextMenusEnabled(false);
        }
    });
}

/// No-op off Windows: WKWebView / WebKitGTK are covered by the page-level
/// guard in `src/utils/contextMenu.ts` (both entries import it).
#[cfg(not(windows))]
pub(crate) fn disable_default_context_menu(_window: &WebviewWindow) {}
