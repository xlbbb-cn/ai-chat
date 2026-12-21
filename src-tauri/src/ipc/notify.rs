//! Commands for `notify` — thin forwarders to the domain modules.
//!
//! Keep the argument names identical to `src/api.ts`: they are the wire names.

use tauri::AppHandle;
use tauri::WebviewWindow;

#[tauri::command]
pub(crate) async fn show_notify_card(
    app: AppHandle,
    title: String,
    body: String,
    kind: String,
    session_id: Option<String>,
    gate: Option<crate::notify::NotifyGate>,
    actions: Option<Vec<crate::notify::NotifyAction>>,
) -> Result<(), String> {
    crate::notify::show_notify_card(app, title, body, kind, session_id, gate, actions).await
}

/// One card leaves the stack — its own timer ran out, it was answered, or its
/// gate closed. The window shrinks to what is left, or hides.
#[tauri::command]
pub(crate) fn dismiss_notify_card(app: AppHandle, card_id: u64) {
    crate::notify::dismiss_card(&app, card_id);
}

/// Every card goes and the window hides — a plugin asking the card away.
#[tauri::command]
pub(crate) fn hide_notify_card(app: AppHandle) {
    crate::notify::clear_notify_cards(&app);
}

#[tauri::command]
pub(crate) fn focus_main_from_notify(
    app: AppHandle,
    window: WebviewWindow,
    session_id: Option<String>,
) {
    crate::notify::focus_main_from_notify(app, window, session_id)
}

/// A card's turn action (the failed turn's Retry): brings the window back and
/// tells the webview which conversation asked.
#[tauri::command]
pub(crate) fn notify_turn_action(app: AppHandle, session_id: Option<String>, action: String) {
    crate::notify::notify_turn_action(app, session_id, action)
}

#[tauri::command]
pub(crate) fn refresh_notify_backdrop(app: AppHandle, dark: Option<bool>) -> Option<String> {
    crate::notify::refresh_notify_backdrop(app, dark)
}
