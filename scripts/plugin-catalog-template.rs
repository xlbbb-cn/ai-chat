//! The IPC bridge's method surface: every method a plugin may call, at what
//! level, and the one line that forwards it into the app.
//!
//! **Generated file.** `scripts/gen-plugin-catalog.py` writes it from the real
//! `#[tauri::command]` signatures; the human decision — the level of every
//! command, the deny list, the handful of hand-written arms — lives in that
//! script and this template. Edit those, run
//! `python3 scripts/gen-plugin-catalog.py --emit`, and let this file follow: a
//! hand edit here is undone by the next regeneration.
//!
//! An arm calls the **same** `#[tauri::command]` body the webview calls
//! (`crate::ipc::<domain>::<name>`), reached through `app.state::<AppState>()`,
//! so the bridge cannot drift from the IPC layer: a command added to
//! `generate_handler!` without a level here fails
//! `every_command_has_a_level`.
//!
//! Adding a method: classify it in the generator. Argument types are inferred
//! from the command's own signature, so nothing is spelled out twice and a
//! renamed parameter breaks the build instead of the plugin.

use serde::Serialize;
use serde_json::Value;
use tauri::Manager;

use super::{Args, Caller, Level, MethodInfo};

/// Commands the bridge never forwards, whatever a manifest says.
///
/// Three groups, one reason each: the user's own decision gates
/// (`confirm_command` and `todo_ask_reply` answer *their* confirmation),
/// everything that rewrites the app's configuration / workspace / backups /
/// update / plugin packages, and everything that writes the capability
/// catalogue the model loads on its next turn (skills, sub-agents, MCP servers,
/// experiences, agent probes) — a plugin writing those would be feeding the
/// model's prompt from the side. `get_plugin_events` is here because
/// `drain: true` empties the *model's* event queue, and the two
/// `convert_*_mention` commands need a `Channel<T>` with no other end over the
/// bus.
pub const HARD_DENY: &[&str] = &[
//__DENY__
];

/// Every method the bridge knows, with the level it is gated at.
const METHODS: &[MethodInfo] = &[
//__METHODS__
];

/// The whole table (`ipc.status`, the manager panel, the coverage test).
pub fn methods() -> &'static [MethodInfo] {
    METHODS
}

/// The level a name is declared at, or `None` when nothing here knows it.
pub fn level_of(name: &str) -> Option<Level> {
    if HARD_DENY.contains(&name) {
        return Some(Level::Denied);
    }
    METHODS.iter().find(|info| info.name == name).map(|info| info.level)
}

/// Is this method's level implemented, or only declared for a later phase?
pub fn is_bridged(name: &str) -> bool {
    METHODS
        .iter()
        .find(|info| info.name == name)
        .map(|info| info.bridged)
        .unwrap_or(false)
}

/// Forward one call. `ipc.status` never reaches here: it describes the bridge
/// itself and lives in `bridge.rs`.
pub async fn dispatch(caller: &Caller, args: &Args, method: &str) -> Result<Value, String> {
    match method {
//__ARMS__
        other => Err(format!("unknown bridge method '{other}'")),
    }
}

fn json_try<T: Serialize>(result: Result<T, String>) -> Result<Value, String> {
    json_ok(result?)
}

fn json_ok<T: Serialize>(value: T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|err| format!("could not encode the result: {err}"))
}

/// The webview passes its own `notify` card window; over the bridge there is no
/// window to pass, so hide the card by label and focus the main frame.
fn focus_main_from_notify(app: &tauri::AppHandle) -> Value {
    if let Some(card) = app.get_webview_window(crate::notify::NOTIFY_WINDOW) {
        let _ = card.hide();
    }
    crate::focus_main_window(app);
    Value::Null
}

/// Same as `focus_main_from_notify`, without the focus: the caller only wants
/// the card gone.
fn hide_notify_card(app: &tauri::AppHandle) -> Value {
    if let Some(card) = app.get_webview_window(crate::notify::NOTIFY_WINDOW) {
        let _ = card.hide();
    }
    Value::Null
}

/// A plugin sees the *shape* of the settings, never the credentials in them:
/// the key and every custom header value are blanked. A plugin that needs to
/// reach the endpoint has its own settings for that — and it could read the file
/// anyway, so this is a least-privilege default, not a boundary.
fn redact_config(config: crate::AppConfig) -> Value {
    let Ok(mut value) = serde_json::to_value(&config) else {
        return Value::Null;
    };
    if let Some(map) = value.as_object_mut() {
        map.insert("api_key".to_string(), Value::String(String::new()));
        if let Some(headers) = map.get_mut("custom_headers").and_then(Value::as_array_mut) {
            for header in headers {
                if let Some(entry) = header.as_object_mut() {
                    if entry.contains_key("value") {
                        entry.insert("value".to_string(), Value::String(String::new()));
                    }
                }
            }
        }
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every command `generate_handler!` registers must have a level here. A
    /// command added without one is invisible to the bridge, and nothing else
    /// would say so — this is the direction that keeps the surface complete.
    #[test]
    fn every_command_has_a_level() {
        for name in handler_names() {
            assert!(
                level_of(&name).is_some(),
                "'{name}' is in generate_handler! but has no level in catalog.rs"
            );
        }
    }

    /// …and the other direction: a level for a name that is not a command is a
    /// typo that would deny nothing while looking like policy.
    #[test]
    fn every_level_names_a_real_command() {
        let handlers = handler_names();
        for info in methods() {
            assert!(
                handlers.iter().any(|name| name.as_str() == info.name),
                "'{}' is not a command",
                info.name
            );
        }
        for name in HARD_DENY {
            assert!(
                handlers.iter().any(|handler| handler.as_str() == *name),
                "'{name}' is not a command"
            );
        }
    }

    /// A declared method with no arm answers "unknown bridge method" at
    /// runtime while `ipc.status` advertises it — the one inconsistency a
    /// reader would never see. Every level is bridged now; a new one must land
    /// with its arm (or be declared `bridged: false` on purpose, which `gate`
    /// then refuses instead of failing obscurely).
    #[test]
    fn every_declared_method_is_bridged() {
        for info in methods() {
            assert!(
                info.bridged,
                "'{}' is declared at the {:?} level but has no arm",
                info.name, info.level
            );
        }
    }


    #[test]
    fn no_name_is_declared_twice_or_denied_twice() {
        for info in methods() {
            let repeats = methods().iter().filter(|other| other.name == info.name).count();
            assert_eq!(repeats, 1, "{} is declared {repeats} times", info.name);
            assert!(
                !HARD_DENY.contains(&info.name),
                "{} is both denied and declared",
                info.name
            );
        }
        let unique: std::collections::HashSet<_> = HARD_DENY.iter().collect();
        assert_eq!(unique.len(), HARD_DENY.len(), "a name is denied twice");
    }

    /// The names in `tauri::generate_handler![…]`, straight out of `lib.rs`.
    fn handler_names() -> Vec<String> {
        let lib = include_str!("../../lib.rs");
        let start = lib.find("tauri::generate_handler![").expect("handler list");
        let rest = &lib[start..];
        let end = rest.find("])").expect("handler list end");
        // The handler block is annotated in groups. A comment holds commas and
        // ordinary words, so it has to go before splitting — otherwise
        // `// … folders, backups, PDF export …` yields a command named `backups`.
        let body = rest[..end]
            .lines()
            .map(|line| line.split("//").next().unwrap_or(""))
            .collect::<Vec<_>>()
            .join("\n");
        body.split(',')
            .map(|entry| entry.trim().rsplit("::").next().unwrap_or("").trim().to_string())
            .filter(|name| !name.is_empty() && name.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_'))
            .collect()
    }
}
