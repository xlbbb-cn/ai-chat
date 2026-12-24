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
/// agent probes) — a plugin writing those would be feeding the
/// model's prompt from the side. `get_plugin_events` is here because
/// `drain: true` empties the *model's* event queue, and the two
/// `convert_*_mention` commands need a `Channel<T>` with no other end over the
/// bus. `call_plugin_page_tool` names its plugin in an argument, so bridging it
/// would let one plugin reach another plugin's tools.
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

// ─── Large reads: bounded ───────────────────────────────────────────────────

/// Upper bound on the rows one bridged history read returns. A conversation
/// runs to thousands of rows; at 120 calls a minute an unbounded read is a
/// fire hose, and the budget counts calls, not bytes.
const HISTORY_MAX_ROWS: usize = 2000;
/// Rows a bridged read returns when the caller names no `limit`.
pub(super) const HISTORY_DEFAULT_ROWS: usize = 200;
/// One row's `content` is cut to this many bytes (on a char boundary) so a
/// single pasted log does not carry the whole budget by itself. The window's
/// own read is not touched.
const HISTORY_MAX_CONTENT_BYTES: usize = 256 * 1024;

/// `limit` / `before` as every paginated read takes them: `limit` is clamped
/// to `[1, HISTORY_MAX_ROWS]` and defaults to `default`; `before` is a row id —
/// only rows with a smaller id are returned.
pub(super) fn page_args(args: &Args, default: usize) -> Result<(usize, Option<i64>), String> {
    let limit: usize = match args.opt("limit")? {
        Some(n) => n,
        None => default,
    };
    if limit == 0 {
        return Err("limit must be at least 1".into());
    }
    let limit = limit.min(HISTORY_MAX_ROWS);
    let before: Option<i64> = args.opt("before")?;
    Ok((limit, before))
}

/// Keep the `limit` rows with the largest id (the newest part of the
/// conversation) that are below `before`, in stored order.
pub(super) fn take_newest(
    records: Vec<crate::db::HistoryRecord>,
    limit: usize,
    before: Option<i64>,
) -> Vec<crate::db::HistoryRecord> {
    let mut kept: Vec<crate::db::HistoryRecord> = records
        .into_iter()
        .filter(|row| before.map_or(true, |b| row.id < b))
        .collect();
    if kept.len() > limit {
        kept.drain(..kept.len() - limit);
    }
    kept
}

/// Cut one text column on a char boundary.
fn cap_bytes(text: &mut String, max: usize) -> bool {
    if text.len() <= max {
        return false;
    }
    let mut end = max;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
    true
}

/// The window's `load_session_messages` for a plugin: the same rows, newest
/// `limit` of them, each `content` capped. `before` walks backwards.
/// Answers an object (not the window's bare array) so the page carries its own
/// `total` / `truncated` / `oldest_id` — a plugin paging with the window's
/// shape would have no way to tell a short page from the end.
fn paginate_history(
    records: Result<Vec<crate::db::HistoryRecord>, String>,
    args: &Args,
) -> Result<Value, String> {
    let (limit, before) = page_args(args, HISTORY_DEFAULT_ROWS)?;
    let all = records?;
    let total = all.len();
    let first_id = all.first().map(|row| row.id);
    let mut page = take_newest(all, limit, before);
    let mut capped = 0usize;
    for row in &mut page {
        if cap_bytes(&mut row.content, HISTORY_MAX_CONTENT_BYTES) {
            capped += 1;
        }
    }
    let oldest_id = page.first().map(|row| row.id);
    // The caller cannot tell "short page" from "last page" by count alone
    // when it paged with `before`: say so by the ids.
    let truncated = oldest_id.zip(first_id).map_or(false, |(oldest, first)| oldest > first);
    Ok(serde_json::json!({
        "count": page.len(),
        "total": total,
        "limit": limit,
        "before": before,
        "oldest_id": oldest_id,
        "truncated": truncated,
        "content_capped": capped,
        "messages": page,
    }))
}

/// A plugin sees which MCP servers exist and how they are reached, never the
/// secrets in them: every bearer token and every environment *value* is
/// blanked. The keys stay — "which variable names does this server read" is
/// the question a plugin asks, and a value is the one part of an env map that
/// is always a credential or always harmless, with nothing in between.
fn redact_mcp_servers(servers: Vec<crate::mcp::McpServer>) -> Value {
    let Ok(mut value) = serde_json::to_value(&servers) else {
        return Value::Null;
    };
    if let Some(list) = value.as_array_mut() {
        for server in list {
            let Some(map) = server.as_object_mut() else { continue };
            if map.contains_key("auth_token") {
                map.insert("auth_token".to_string(), Value::String(String::new()));
            }
            if let Some(env) = map.get_mut("env").and_then(Value::as_object_mut) {
                for (_key, v) in env.iter_mut() {
                    *v = Value::String(String::new());
                }
            }
        }
    }
    value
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
    // ─── Large reads: bounded ───────────────────────────────────────────────

    /// A stored row with only what the page functions read.
    fn row(id: i64, content: &str) -> crate::db::HistoryRecord {
        crate::db::HistoryRecord {
            id,
            session_id: "s".into(),
            role: "user".into(),
            content: content.into(),
            timestamp: String::new(),
            tool_calls: None,
            reasoning_content: None,
            attachments: None,
            injections: None,
            error: None,
            status: None,
            usage_meta: None,
            reasoning_chars: None,
            reasoning_peek: None,
            tool_calls_digest: None,
            tool_calls_last: None,
        }
    }

    fn rows(n: i64) -> Vec<crate::db::HistoryRecord> {
        (1..=n).map(|id| row(id, &format!("m{id}"))).collect()
    }

    #[test]
    fn a_page_is_the_newest_rows_in_stored_order() {
        let page = take_newest(rows(10), 3, None);
        let ids: Vec<i64> = page.iter().map(|r| r.id).collect();
        assert_eq!(ids, vec![8, 9, 10]);
    }

    #[test]
    fn before_walks_backwards_and_never_crosses_itself() {
        let page = take_newest(rows(10), 3, Some(8));
        let ids: Vec<i64> = page.iter().map(|r| r.id).collect();
        assert_eq!(ids, vec![5, 6, 7]);
        // A page that runs into the start is short, not an error.
        let first = take_newest(rows(10), 3, Some(3));
        assert_eq!(first.iter().map(|r| r.id).collect::<Vec<_>>(), vec![1, 2]);
    }

    #[test]
    fn limit_defaults_and_is_clamped() {
        let args = Args::new(serde_json::json!({}));
        assert_eq!(page_args(&args, HISTORY_DEFAULT_ROWS).unwrap(), (HISTORY_DEFAULT_ROWS, None));
        let args = Args::new(serde_json::json!({ "limit": 99_999, "before": 50 }));
        assert_eq!(page_args(&args, 1).unwrap(), (HISTORY_MAX_ROWS, Some(50)));
        let args = Args::new(serde_json::json!({ "limit": 0 }));
        assert!(page_args(&args, 1).unwrap_err().contains("at least 1"));
    }

    #[test]
    fn a_full_history_read_is_cut_to_a_page_and_says_so() {
        let args = Args::new(serde_json::json!({ "limit": 4 }));
        let out = paginate_history(Ok(rows(10)), &args).unwrap();
        assert_eq!(out["count"], 4);
        assert_eq!(out["total"], 10);
        assert_eq!(out["oldest_id"], 7);
        assert_eq!(out["truncated"], true);
        // The last page back: rows 1..=4, nothing earlier.
        let args = Args::new(serde_json::json!({ "limit": 4, "before": 7 }));
        let out = paginate_history(Ok(rows(10)), &args).unwrap();
        assert_eq!(out["oldest_id"], 3);
        assert_eq!(out["truncated"], true);
        let args = Args::new(serde_json::json!({ "limit": 4, "before": 3 }));
        let out = paginate_history(Ok(rows(10)), &args).unwrap();
        assert_eq!(out["count"], 2);
        assert_eq!(out["truncated"], false);
    }

    #[test]
    fn one_row_is_capped_on_a_character_boundary() {
        let long: String = "你".repeat(HISTORY_MAX_CONTENT_BYTES / 3 + 10);
        let mut records = vec![row(1, &long), row(2, "short")];
        let mut capped = 0;
        for r in &mut records {
            if cap_bytes(&mut r.content, HISTORY_MAX_CONTENT_BYTES) {
                capped += 1;
            }
        }
        assert_eq!(capped, 1);
        assert!(records[0].content.len() <= HISTORY_MAX_CONTENT_BYTES);
        // Not a broken character: the cut text still parses as UTF-8 text.
        assert!(records[0].content.chars().all(|c| c == '你'));
        assert_eq!(records[1].content, "short");
    }

    #[test]
    fn mcp_credentials_are_blanked_but_the_shape_stays() {
        let server = crate::mcp::McpServer {
            id: "fs".into(),
            name: "Files".into(),
            transport: Default::default(),
            command: "node".into(),
            args: vec!["server.cjs".into()],
            env: [("API_KEY".to_string(), "sk-live".to_string())].into_iter().collect(),
            url: String::new(),
            auth_token: "bearer-123".into(),
            enabled: true,
            source: String::new(),
            definition_path: String::new(),
        };
        let out = redact_mcp_servers(vec![server]);
        let first = &out.as_array().unwrap()[0];
        assert_eq!(first["auth_token"], "");
        assert_eq!(first["env"]["API_KEY"], "");
        assert_eq!(first["command"], "node");
        assert_eq!(first["args"][0], "server.cjs");
        assert_eq!(first["name"], "Files");
    }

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
