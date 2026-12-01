/**
 * Release guard for the webview's own right-click menu.
 *
 * Every webview draws a browser context menu on right-click — reload, save the
 * page, print, Inspect — and no app action justifies it in a shipped build.
 * Windows switches it off at the source (`src-tauri/src/webview_menu.rs`),
 * which covers the whole webview including the scroll bars; macOS (WKWebView),
 * Linux (WebKitGTK) and an old WebView2 runtime are left with this page-level
 * guard, which suppresses the menu for everything inside the document.
 *
 * A no-op in `tauri dev`: the menu is then the only way to Inspect, and the
 * file logger is debug-only too. Import it for its side effect (`import
 * "./utils/contextMenu";`) from every window entry — `main.tsx`, `notify.tsx`,
 * `plugin-manager.tsx`.
 */
if (import.meta.env.PROD) {
  window.addEventListener("contextmenu", (event) => event.preventDefault(), {
    capture: true,
  });
}
