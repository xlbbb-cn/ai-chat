//! The plugin IPC bridge: the app's own command surface, reachable from a
//! plugin over the plugin message bus (PMB).
//!
//! Chain: `ipc/<domain>.rs` (the very bodies the webview calls) ← bridge ← bus
//! ← instance. A plugin calls the app by publishing an **ordinary** `event`
//! frame on the reserved topic [`TOPIC_CALL`]; the bridge answers with an
//! ordinary `event` frame on [`TOPIC_REPLY`] addressed to the instance that
//! asked. No new frame type and no second socket, so both transports (`spawn`
//! and `service`) already carry it, and a call can be replayed by hand with the
//! `plugin` tool's `publish` action.
//!
//! Three deliberate limits:
//!
//! * **Deny by default.** No `ipc` block in `plugin.json` → closed. An open
//!   block still needs the method in `allow` (a trailing `*` is a prefix
//!   match); a turn-level method additionally needs `turns: true`.
//! * **A permanent deny list** ([`HARD_DENY`]): the user's own decision gates
//!   (`confirm_command`, `todo_ask_reply`), everything that rewrites the app's
//!   configuration / workspace / backups / plugin packages, and everything that
//!   writes the capability catalogue the model loads on its next turn. No
//!   manifest field opens them.
//! * **Audit.** Every call lands in the bridge ring as an [`IpcRecord`] and is
//!   emitted as `plugin-ipc`, so the plugin manager can show what a plugin did.
//!   The bridge is not a sandbox — a plugin process already runs with the
//!   user's privileges — it is the least-privilege, audited path.
//!
//! Deliberately synchronous where the bus is synchronous (`std::sync::Mutex`
//! held for hashmap / ring edits only, never across an `await`): calls arrive
//! on the instance reader task, which must not block.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use super::catalog;


/// The topic a plugin publishes to call the app.
pub const TOPIC_CALL: &str = "ipc/call";
/// The topic the bridge answers on. Delivered to the calling instance only.
pub const TOPIC_REPLY: &str = "ipc/reply";
/// The reserved first topic level. Everything under it belongs to the bridge:
/// it is never queued for the model.
pub const NAMESPACE: &str = "ipc";
/// Bridge audit ring size (oldest record dropped first).
pub const MAX_RECORDS: usize = 200;
/// Where a backend event reaches a plugin: `ipc/emit/<event-name>`.
pub const TOPIC_EMIT_PREFIX: &str = "ipc/emit";
/// Frames queued for one instance before the bridge starts dropping instead of
/// growing the app's memory on behalf of a plugin that cannot keep up.
pub(super) const MAX_QUEUED_FRAMES: usize = 512;
/// How long one event frame may wait for a blocked writer before the bridge
/// records it as undelivered and moves on: one stuck plugin must not delay any
/// other instance's stream.
pub(super) const WRITE_TIMEOUT: Duration = Duration::from_millis(200);
/// Default `ipc.calls_per_minute`.
pub const DEFAULT_CALLS_PER_MINUTE: u32 = 120;
/// Default `ipc.turns_per_minute` (a turn costs money and can loop).
pub const DEFAULT_TURNS_PER_MINUTE: u32 = 2;
/// The one method that works without an `allow` entry: a plugin must be able to
/// ask what it may do.
pub const STATUS_METHOD: &str = "ipc.status";

// ─── Policy (the `ipc` block of `plugin.json`) ───────────────────────────────

/// What one plugin may do through the bridge.
///
/// Captured from the manifest when the plugin is started and kept for as long
/// as its instances live: a call never reads the disk, so a policy edit has to
/// be pushed ([`Bridge::set_policy`]) rather than waited for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IpcPolicy {
    /// The master switch. Absent block or `false` → every method refuses.
    #[serde(default)]
    pub enabled: bool,
    /// Method names, or a prefix ending in `*` (`load_session_*`).
    #[serde(default)]
    pub allow: Vec<String>,
    /// Event names the bridge may push back (`chat-*`): the ceiling, see
    /// `super::emit`'s fan-out. Same grammar as `allow`.
    #[serde(default)]
    pub events: Vec<String>,
    /// Allow turn-level methods (`chat_completion`, the bridge's own
    /// `chat.send`). Off by default: a turn spends tokens and can loop.
    #[serde(default)]
    pub turns: bool,
    #[serde(default = "default_calls_per_minute")]
    pub calls_per_minute: u32,
    #[serde(default = "default_turns_per_minute")]
    pub turns_per_minute: u32,
}

pub(super) fn default_calls_per_minute() -> u32 {
    DEFAULT_CALLS_PER_MINUTE
}

pub(super) fn default_turns_per_minute() -> u32 {
    DEFAULT_TURNS_PER_MINUTE
}

impl Default for IpcPolicy {
    fn default() -> Self {
        Self {
            enabled: false,
            allow: Vec::new(),
            events: Vec::new(),
            turns: false,
            calls_per_minute: DEFAULT_CALLS_PER_MINUTE,
            turns_per_minute: DEFAULT_TURNS_PER_MINUTE,
        }
    }
}

impl IpcPolicy {
    /// Serialised out of `plugin.json` only when it says something: a closed
    /// default block would otherwise appear in every manifest the panel saves.
    pub fn is_default(&self) -> bool {
        self == &Self::default()
    }

    /// Reject a rule that could only disappoint: `*` is a *suffix* wildcard, so
    /// `chat*reply` matches nothing, and an entry with stray whitespace is a
    /// name nobody has. Called when the panel saves — a hand-edited manifest is
    /// left alone, since `ipc.status` reports exactly what the gate will use.
    pub fn validate(&self) -> Result<(), String> {
        for (field, names) in [("ipc.allow", &self.allow), ("ipc.events", &self.events)] {
            for name in names {
                if name.is_empty() || name.trim() != name {
                    return Err(format!("{field}: '{name}' has surrounding whitespace"));
                }
                let head = name.strip_suffix('*').unwrap_or(name);
                if head.contains('*') || head.contains('/') || head.contains(' ') {
                    return Err(format!("{field}: '{name}' may only use a trailing '*'"));
                }
            }
        }
        Ok(())
    }
}

/// How a method is gated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// Reads state, starts nothing.
    Read,
    /// Mutates state the user can see (history rows, files, windows).
    Write,
    /// Starts or steers an LLM turn (needs `ipc.turns`).
    Turn,
    /// Never available, whatever the manifest says ([`HARD_DENY`]).
    Denied,
}

/// One bridge method, as the manual and `ipc.status` describe it.
#[derive(Debug, Clone, Copy)]
pub struct MethodInfo {
    pub name: &'static str,
    pub level: Level,
    /// `false` while the level's phase has not landed: `gate` refuses the name
    /// with "not bridged yet" instead of pretending it works, so the table can
    /// declare a whole phase before its arms exist.
    pub bridged: bool,
    /// One line for the plugin author (empty for a declared method).
    pub summary: &'static str,
}

/// The group a method is filed under in `ipc.status` and the manager panel.
///
/// Derived from the name: the app's commands are already prefixed by domain
/// (`load_`/`save_` history, `list_`/`read_` workspace, `*_plugin*`), so a
/// second table would only be one more thing to keep in step with the catalog.
/// The order is the display order: a reader scans state first, then chat, then
/// the things that change what the user sees.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Category {
    /// The bridge's own verbs and `ipc.status`.
    Bridge,
    /// Reading or writing the stored conversations and turns.
    Chat,
    /// Starting, steering or stopping a turn.
    Turn,
    /// Files under the workspace and its `.data` directory.
    Workspace,
    /// Windows, backgrounds, notifications, panels.
    Ui,
    /// Configuration, memory, skills, agents, plugins — what shapes a turn.
    Config,
    /// Everything else: updates, timers, todos, diagnostics.
    Other,
}

impl MethodInfo {
    /// See [`Category`].
    pub fn category(&self) -> Category {
        let name = self.name;
        let prefixed = |prefixes: &[&str]| prefixes.iter().any(|p| name.starts_with(p));
        match name {
            "ipc.status" => Category::Bridge,
            "chat.new" | "chat.append" | "chat.messages" => Category::Chat,
            "chat.send" | "chat.stop" => Category::Turn,
            _ if prefixed(&["load_session", "save_history", "update_session", "delete_session", "list_sessions", "search_history", "chat_", "get_chat", "clear_chat", "set_chat", "use_default_chat", "read_chat"]) => Category::Chat,
            _ if prefixed(&["cancel_", "stop_chat", "inject_user", "get_active_turn", "list_active_turns", "turn_"]) => Category::Turn,
            _ if prefixed(&["list_workspace", "read_workspace", "import_workspace", "save_pasted", "save_markdown", "workspace_", "get_workspace", "set_workspace", "app_open_", "forget_workspace"]) => Category::Workspace,
            "ui.open_session" | "ui.open_panel" | "ui.toast" => Category::Ui,
        _ if prefixed(&["show_", "focus_", "open_", "set_window", "set_chat_background", "clear_chat_background", "reveal_", "close_"]) => Category::Ui,
            _ if prefixed(&["get_config", "list_mcp", "list_skills", "list_sub_agents", "get_agent", "list_agent", "list_deliverables", "list_mission", "refresh_agent", "get_soul", "list_evolution", "read_evolution", "get_active_todo", "get_pending", "convertible_extensions", "get_plugin", "list_plugin", "get_app_version", "is_debug_build", "get_instance_info"]) => Category::Config,
            _ => Category::Other,
        }
    }
}

/// Methods the bridge implements itself, with no `#[tauri::command]` behind
/// them.
///
/// `catalog.rs` is only about the app's own commands, so its coverage tests
/// stay honest. A native verb exists exactly where the *window* is the only
/// implementation: a new chat is a `crypto.randomUUID()` in `App.tsx`, an append
/// is a `save_history` call the window assembles itself, and a conversation in
/// model-facing shape has no command at all.
pub(super) const NATIVE: &[MethodInfo] = &[
    MethodInfo {
        name: STATUS_METHOD,
        level: Level::Read,
        bridged: true,
        summary: "What this plugin may do: allow list, events, callable methods, budget.",
    },
    MethodInfo {
        name: "chat.messages",
        level: Level::Read,
        bridged: true,
        summary: "One session as the model sees it: role, content (text or parts), reasoning.",
    },
    MethodInfo {
        name: "chat.new",
        level: Level::Write,
        bridged: true,
        summary: "Create a session and name it; omit `sessionId` to mint one.",
    },
    MethodInfo {
        name: "chat.append",
        level: Level::Write,
        bridged: true,
        summary: "Append one message to a session; returns the stored row id.",
    },
    MethodInfo {
        name: "chat.send",
        level: Level::Turn,
        bridged: true,
        summary: "Write a user message and start the turn that answers it; a turn of this plugin's own takes it mid-turn (`appended: true`).",
    },
    MethodInfo {
        name: "chat.stop",
        level: Level::Turn,
        bridged: true,
        summary: "Stop the running turn of one session; other sessions keep running.",
    },
    // The window verbs. They change what the user is looking at, not what
    // is stored, so they are Write: a plugin may steer the view without
    // ever holding the turn gate.
    MethodInfo {
        name: "ui.open_session",
        level: Level::Write,
        bridged: true,
        summary: "Bring a conversation to the front; re-attaches a turn still running.",
    },
    MethodInfo {
        name: "ui.open_panel",
        level: Level::Write,
        bridged: true,
        summary: "Open a sidebar panel: settings, skills, history, tools, mcp, agents.",
    },
    MethodInfo {
        name: "ui.toast",
        level: Level::Write,
        bridged: true,
        summary: "Show the in-window notice bar (info or warning), 300 characters at most.",
    },
];

/// Every name the bridge can answer to: its own verbs first, then the app's
/// commands.
pub(crate) fn all_methods() -> impl Iterator<Item = &'static MethodInfo> {
    NATIVE.iter().chain(catalog::methods().iter())
}

pub(super) fn native_info(method: &str) -> Option<&'static MethodInfo> {
    NATIVE.iter().find(|info| info.name == method)
}

/// Does this method *start* a turn? Only these are counted against
/// `ipc.turns_per_minute`.
///
/// `chat.stop` / `stop_chat_completion` are turn-level (they steer a turn, so
/// they need the same permission) but start nothing: charging them would make a
/// plugin that hit its budget unable to stop the runaway turn it caused.
/// `inject_user_message` likewise adds to a running turn rather than opening
/// one.
///
/// `chat.send` is **not** here: whether it starts a turn depends on the session,
/// which the gate cannot see. It charges itself in [`chat_send`]
/// ([`Bridge::charge_turn`]), so a `chat.send` that joins a turn the plugin is
/// still answering costs no turn slot — a chat client's burst of follow-up
/// messages must not be refused by the turn budget exactly when appending is
/// what the user meant.
pub(super) fn starts_a_turn(method: &str) -> bool {
    matches!(method, "chat_completion")
}

/// One wording for a spent turn budget: the gate and [`Bridge::charge_turn`]
/// answer the same way, because to a plugin they are the same wall.
pub(super) fn turn_budget_error(limit: u32) -> String {
    format!(
        "the plugin exceeded its turn budget ({limit} turn(s) per minute); \
         wait before starting another"
    )
}

/// Level of one method name, or `None` when nothing knows it.
///
/// A native verb answers first: it describes the bridge itself, so it never
/// appears in `catalog.rs` (which only knows the app's commands).
pub fn level_of(method: &str) -> Option<Level> {
    native_info(method)
        .map(|info| info.level)
        .or_else(|| catalog::level_of(method))
}

/// Is this method's level actually implemented, or only declared?
pub fn is_bridged(method: &str) -> bool {
    native_info(method).map(|info| info.bridged).unwrap_or(false) || catalog::is_bridged(method)
}

/// Does `method` match any entry of a policy's `allow` list?
///
/// Exact name, or a prefix ending in `*`. One grammar only: a full glob would
/// need a second matcher next to the bus's MQTT filters, and two wildcard
/// grammars in one app is the trap `bus.rs` already warns about.
pub fn allow_matches(allow: &[String], method: &str) -> bool {
    allow.iter().any(|pattern| pattern_matches(pattern, method))
}

/// Does one `ipc.events` entry cover this event name? The same rule as the call
/// allow list, so a manifest never has to learn a second glob grammar:
/// `chat-*` covers `chat-token`, `*` covers everything.
pub fn event_matches(pattern: &str, name: &str) -> bool {
    pattern_matches(pattern, name)
}

pub(super) fn pattern_matches(pattern: &str, name: &str) -> bool {
    let pattern = pattern.trim();
    if pattern.is_empty() {
        return false;
    }
    match pattern.strip_suffix('*') {
        Some(prefix) => name.starts_with(prefix),
        None => pattern == name,
    }
}

/// The started plugins that asked for this event, by id.
///
/// The bridge's own audit events are never subscribers: handing `plugin-bus` or
/// `plugin-ipc` back to plugins would show one plugin what the others are doing,
/// and `record` would echo itself. `plugin-bus-batch` is the same audit stream
/// in batches and is excluded for the same reason.
pub(super) fn subscribers(policies: &HashMap<String, Arc<IpcPolicy>>, name: &str) -> Vec<String> {
    if name == crate::events::PLUGIN_BUS
        || name == crate::events::PLUGIN_BUS_BATCH
        || name == crate::events::PLUGIN_IPC
    {
        return Vec::new();
    }
    policies
        .iter()
        .filter(|(_, policy)| {
            policy.enabled
                && policy
                    .events
                    .iter()
                    .any(|pattern| event_matches(pattern, name))
        })
        .map(|(id, _)| id.clone())
        .collect()
}

/// Is this topic inside the bridge's reserved namespace?
///
/// Case-insensitive on the first level and tolerant of the leading/trailing
/// slashes a hand-written event frame may carry, so a plugin cannot slip a call
/// past the bridge into the model's event queue by shouting.
pub fn is_bridge_topic(topic: &str) -> bool {
    let trimmed = topic.trim().trim_matches('/');
    match trimmed.split('/').next() {
        Some(first) => first.eq_ignore_ascii_case(NAMESPACE),
        None => false,
    }
}
