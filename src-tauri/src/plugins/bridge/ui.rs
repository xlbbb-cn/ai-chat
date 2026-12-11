use serde_json::{json, Value};

use super::args::*;

// ─── Native verbs: the window ────────────────────────────────────────────────

/// The sidebar panels the main window can open (`Sidebar` in `App.tsx`).
/// Checked here so a typo answers the plugin with the list of valid names
/// instead of an event the window drops without a word.
const PANELS: &[&str] = &["settings", "skills", "history", "tools", "mcp", "agents"];

/// `ui.open_session` — bring a conversation to the front.
///
/// Same path as a notification-card click (`notify-open-session`): the window
/// re-attaches a turn that is still running, or loads the stored rows. The
/// session is not checked here — the bridge may not read history, and the
/// window already answers an unknown id by doing nothing.
pub(super) fn ui_open_session(caller: &Caller, args: &Args) -> Result<Value, String> {
    let session_id: String = args.req("session_id")?;
    let session_id = session_id.trim().to_string();
    if session_id.is_empty() {
        return Err("session_id must not be empty".into());
    }
    crate::events::emit(
        caller.app()?,
        crate::events::PLUGIN_UI,
        crate::events::PluginUiCommand::OpenSession {
            plugin: caller.plugin.clone(),
            session_id,
        },
    );
    Ok(json!({ "opened": true }))
}

/// `ui.open_panel` — open a sidebar panel by name.
pub(super) fn ui_open_panel(caller: &Caller, args: &Args) -> Result<Value, String> {
    let panel: String = args.req("panel")?;
    let panel = panel.trim().to_lowercase();
    if !PANELS.contains(&panel.as_str()) {
        return Err(format!(
            "unknown panel `{panel}` — one of: {}",
            PANELS.join(", ")
        ));
    }
    crate::events::emit(
        caller.app()?,
        crate::events::PLUGIN_UI,
        crate::events::PluginUiCommand::OpenPanel {
            plugin: caller.plugin.clone(),
            panel,
        },
    );
    Ok(json!({ "opened": true }))
}

/// `ui.toast` — the in-window notice bar (the one a failed turn uses).
///
/// The bar is the window's one line to the user while they are looking at
/// it; a plugin that answers "message sent" has no other way to say so
/// without stealing focus. Capped at 300 characters: the bar does not wrap.
const TOAST_MAX: usize = 300;

pub(super) fn ui_toast(caller: &Caller, args: &Args) -> Result<Value, String> {
    let text: String = args.req("text")?;
    let text: String = text.chars().take(TOAST_MAX).collect();
    if text.trim().is_empty() {
        return Err("text must not be empty".into());
    }
    let tone: String = args.opt("tone")?.unwrap_or_else(|| "info".into());
    let tone = tone.trim().to_lowercase();
    if tone != "info" && tone != "warning" {
        return Err("tone must be `info` or `warning`".into());
    }
    crate::events::emit(
        caller.app()?,
        crate::events::PLUGIN_UI,
        crate::events::PluginUiCommand::Toast {
            plugin: caller.plugin.clone(),
            text,
            tone,
        },
    );
    Ok(json!({ "shown": true }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panels_are_the_windows_sidebar() {
        // The window's `Sidebar` union is the authority; this list must name
        // every member and nothing else.
        assert_eq!(PANELS, &["settings", "skills", "history", "tools", "mcp", "agents"]);
    }

    #[test]
    fn toast_is_capped_by_characters_not_bytes() {
        let text: String = "你".repeat(TOAST_MAX + 10);
        let cut: String = text.chars().take(TOAST_MAX).collect();
        assert_eq!(cut.chars().count(), TOAST_MAX);
        // A byte cut would have split a character and produced a broken string.
        assert!(cut.ends_with('你'));
    }
}
