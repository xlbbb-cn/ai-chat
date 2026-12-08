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
//!   emitted as `plugin-ipc`, so the manager window can show what a plugin did.
//!   The bridge is not a sandbox — a plugin process already runs with the
//!   user's privileges — it is the least-privilege, audited path.
//!
//! Deliberately synchronous where the bus is synchronous (`std::sync::Mutex`
//! held for hashmap / ring edits only, never across an `await`): calls arrive
//! on the instance reader task, which must not block.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;
use tauri::{AppHandle, Manager};
use tokio::sync::mpsc;

use super::{Instance, PluginManifest, Sink, LOG_WARN};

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
const MAX_QUEUED_FRAMES: usize = 512;
/// How long one event frame may wait for a blocked writer before the bridge
/// records it as undelivered and moves on: one stuck plugin must not delay any
/// other instance's stream.
const WRITE_TIMEOUT: Duration = Duration::from_millis(200);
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

fn default_calls_per_minute() -> u32 {
    DEFAULT_CALLS_PER_MINUTE
}

fn default_turns_per_minute() -> u32 {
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

// ─── Catalog ─────────────────────────────────────────────────────────────────

mod catalog;

pub use catalog::HARD_DENY;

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

/// Methods the bridge implements itself, with no `#[tauri::command]` behind
/// them.
///
/// `catalog.rs` is only about the app's own commands, so its coverage tests
/// stay honest. A native verb exists exactly where the *window* is the only
/// implementation: a new chat is a `crypto.randomUUID()` in `App.tsx`, an append
/// is a `save_history` call the window assembles itself, and a conversation in
/// model-facing shape has no command at all.
const NATIVE: &[MethodInfo] = &[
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
];

/// Every name the bridge can answer to: its own verbs first, then the app's
/// commands.
fn all_methods() -> impl Iterator<Item = &'static MethodInfo> {
    NATIVE.iter().chain(catalog::methods().iter())
}

fn native_info(method: &str) -> Option<&'static MethodInfo> {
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
fn starts_a_turn(method: &str) -> bool {
    matches!(method, "chat_completion")
}

/// One wording for a spent turn budget: the gate and [`Bridge::charge_turn`]
/// answer the same way, because to a plugin they are the same wall.
fn turn_budget_error(limit: u32) -> String {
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

fn pattern_matches(pattern: &str, name: &str) -> bool {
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
/// and `record` would echo itself.
fn subscribers(policies: &HashMap<String, Arc<IpcPolicy>>, name: &str) -> Vec<String> {
    if name == crate::events::PLUGIN_BUS || name == crate::events::PLUGIN_IPC {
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

// ─── Arguments ───────────────────────────────────────────────────────────────

/// The `args` object of one call, read by wire name.
///
/// `invoke` takes camelCase keys and Tauri maps them onto snake_case parameters;
/// a plugin copying a call out of `src/api.ts` must not have to know that, so
/// both spellings resolve to the same value.
pub struct Args {
    map: Map<String, Value>,
}

impl Args {
    pub fn new(value: Value) -> Self {
        match value {
            Value::Object(map) => Self { map },
            _ => Self { map: Map::new() },
        }
    }

    fn lookup(&self, key: &str) -> Option<&Value> {
        if let Some(value) = self.map.get(key) {
            return Some(value);
        }
        // `invoke` takes camelCase (`sessionId`), the command body takes
        // snake_case (`session_id`): both spellings must find the value, in
        // either direction, so a plugin can copy a call out of `src/api.ts`
        // unchanged and hand-written args still work.
        let snake = snake_case(key);
        if snake != key {
            if let Some(value) = self.map.get(&snake) {
                return Some(value);
            }
        }
        let camel = camel_case(&snake);
        if camel != key {
            if let Some(value) = self.map.get(&camel) {
                return Some(value);
            }
        }
        None
    }

    /// A required argument. The error names the key, not the Rust type.
    pub fn req<T: DeserializeOwned>(&self, key: &str) -> Result<T, String> {
        let value = self
            .lookup(key)
            .ok_or_else(|| format!("missing argument '{key}'"))?;
        serde_json::from_value(value.clone()).map_err(|err| format!("argument '{key}': {err}"))
    }

    /// An optional argument; `null` and absence are the same thing.
    pub fn opt<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>, String> {
        match self.lookup(key) {
            None | Some(Value::Null) => Ok(None),
            Some(value) => serde_json::from_value(value.clone())
                .map(Some)
                .map_err(|err| format!("argument '{key}': {err}")),
        }
    }
}

fn snake_case(key: &str) -> String {
    let mut out = String::with_capacity(key.len() + 4);
    for (index, ch) in key.chars().enumerate() {
        if ch.is_ascii_uppercase() {
            if index > 0 && !out.ends_with('_') {
                out.push('_');
            }
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

fn camel_case(key: &str) -> String {
    let mut out = String::with_capacity(key.len());
    let mut upper = false;
    for ch in key.chars() {
        if ch == '_' {
            upper = true;
            continue;
        }
        if upper {
            out.push(ch.to_ascii_uppercase());
            upper = false;
        } else {
            out.push(ch);
        }
    }
    out
}

// ─── Caller ──────────────────────────────────────────────────────────────────

/// Who asked: the instance the bus attributes the frame to.
///
/// The identity comes from the host's own bookkeeping (the reader task knows
/// which instance a line belongs to), never from the payload, so a plugin
/// cannot claim to be another one.
#[derive(Clone)]
pub struct Caller {
    pub plugin: String,
    pub instance: String,
    app: Option<AppHandle>,
}

impl Caller {
    pub fn new(app: Option<AppHandle>, plugin: &str, instance: &str) -> Self {
        Self {
            plugin: plugin.to_string(),
            instance: instance.to_string(),
            app,
        }
    }

    fn app(&self) -> Result<&AppHandle, String> {
        self.app
            .as_ref()
            .ok_or_else(|| "the IPC bridge runs without an app handle".to_string())
    }

    /// The same state every `#[tauri::command]` receives, so the bridge can call
    /// the command bodies unchanged instead of keeping a second copy of them.
    fn state(&self) -> Result<tauri::State<'_, crate::AppState>, String> {
        Ok(self.app()?.state::<crate::AppState>())
    }
}

// ─── Audit ───────────────────────────────────────────────────────────────────

/// One line of the bridge audit ring (`plugin-ipc`).
#[derive(Debug, Clone, Serialize)]
pub struct IpcRecord {
    pub seq: u64,
    pub ts_ms: u64,
    pub plugin: String,
    pub instance: String,
    pub method: String,
    pub level: Level,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    pub detail: String,
}

struct Window {
    started_ms: u64,
    count: u32,
}

/// Charge one slot in a per-plugin minute window. `limit == 0` means unlimited.
///
/// Rolling, not aligned: the window restarts on the first call after it has
/// gone stale, so a plugin that calls twice a minute never accumulates credit
/// and one that bursts is throttled for the rest of its own minute.
fn take_slot(windows: &Mutex<HashMap<String, Window>>, plugin_id: &str, limit: u32) -> bool {
    if limit == 0 {
        return true;
    }
    let now = crate::util::now_ms_u64();
    let mut windows = crate::util::lock_recover(&windows);
    let window = windows
        .entry(plugin_id.to_string())
        .or_insert_with(|| Window {
            started_ms: now,
            count: 0,
        });
    if now.saturating_sub(window.started_ms) >= 60_000 {
        window.started_ms = now;
        window.count = 0;
    }
    if window.count >= limit {
        return false;
    }
    window.count += 1;
    true
}

// ─── Bridge ──────────────────────────────────────────────────────────────────

/// The bridge's own state, shared by every instance through [`Sink`].
pub struct Bridge {
    /// The handle an emit needs: the bridge delivers frames and records its own
    /// audit, and both go through `events`.
    app: Option<AppHandle>,
    /// Policies of the plugins that are currently started.
    policies: Mutex<HashMap<String, Arc<IpcPolicy>>>,
    /// Live instances, so a reply can be addressed to the one that asked and an
    /// event to every instance of a plugin that asked for it. `Weak`: the host
    /// owns the lifetime, this is only a lookup table.
    instances: Mutex<Vec<Weak<Instance>>>,
    /// One queue per instance label. Event delivery is serial per instance, so
    /// two frames can never race for the writer and swap their order.
    outboxes: Mutex<HashMap<String, Outbox>>,
    records: Mutex<VecDeque<IpcRecord>>,
    /// Calls per plugin in the current one-minute window.
    windows: Mutex<HashMap<String, Window>>,
    /// Turns started by a plugin in the current one-minute window. Separate
    /// from `windows` because the two budgets differ by two orders of
    /// magnitude: a plugin may call freely and still only start two turns.
    turns_window: Mutex<HashMap<String, Window>>,
    /// Event frames dropped because an instance's queue was full.
    dropped: AtomicU64,
    seq: AtomicU64,
}

/// One instance's event queue: the writing half of [`Bridge::publish`].
#[derive(Clone)]
struct Outbox {
    /// Identity of the queue itself: the task that owns it drops exactly this
    /// entry and never a successor's.
    id: u64,
    tx: mpsc::UnboundedSender<Arc<Value>>,
    queued: Arc<AtomicUsize>,
    /// The instance this queue belongs to. A label is reused by the next
    /// generation of the same pool slot (`wechat_bridge#0`), so the label alone
    /// cannot tell a live queue from a dead one — this can.
    instance: Weak<Instance>,
}

impl Default for Bridge {
    fn default() -> Self {
        Self::new(None)
    }
}

impl Bridge {
    pub fn new(app: Option<AppHandle>) -> Self {
        Self {
            app,
            policies: Mutex::new(HashMap::new()),
            instances: Mutex::new(Vec::new()),
            outboxes: Mutex::new(HashMap::new()),
            records: Mutex::new(VecDeque::with_capacity(MAX_RECORDS)),
            windows: Mutex::new(HashMap::new()),
            turns_window: Mutex::new(HashMap::new()),
            dropped: AtomicU64::new(0),
            seq: AtomicU64::new(1),
        }
    }

    /// Take the policy of a plugin that is starting. Called from
    /// `PluginHost::ensure_started`, which is also where a workspace switch
    /// re-enters — so a plugin that is not started has no policy and cannot
    /// call anything.
    pub fn attach(&self, manifest: &PluginManifest) {
        self.set_policy(&manifest.id, manifest.ipc.clone());
    }

    pub fn set_policy(&self, plugin_id: &str, policy: IpcPolicy) {
        crate::util::lock_recover(&self.policies)
            .insert(plugin_id.to_string(), Arc::new(policy));
    }

    pub fn detach(&self, plugin_id: &str) {
        crate::util::lock_recover(&self.policies).remove(plugin_id);
        // The queues belong to the instances that are stopping. A label is
        // reused by the next generation, so a surviving queue would hand the
        // new instance a channel whose reader task is already gone — and every
        // later event would then be swallowed without a trace.
        let prefix = format!("{plugin_id}#");
        crate::util::lock_recover(&self.outboxes)
            .retain(|label, _| !label.starts_with(&prefix));
    }

    /// Drop every policy and every instance reference (workspace switch, app
    /// exit). Without it the previous workspace's allow list would outlive the
    /// workspace itself.
    pub fn detach_all(&self) {
        crate::util::lock_recover(&self.policies).clear();
        crate::util::lock_recover(&self.instances).clear();
        crate::util::lock_recover(&self.outboxes).clear();
        crate::util::lock_recover(&self.windows).clear();
    }

    pub fn policy_of(&self, plugin_id: &str) -> Option<Arc<IpcPolicy>> {
        crate::util::lock_recover(&self.policies).get(plugin_id).cloned()
    }

    /// Remember a live instance so a reply can be delivered to it.
    pub fn register(&self, instance: &Arc<Instance>) {
        let mut all = crate::util::lock_recover(&self.instances);
        all.retain(|weak| weak.strong_count() > 0);
        let known = all
            .iter()
            .any(|weak| weak.upgrade().map(|i| i.label == instance.label).unwrap_or(false));
        if !known {
            all.push(Arc::downgrade(instance));
        }
    }

    fn instance_of(&self, label: &str) -> Option<Arc<Instance>> {
        let mut all = crate::util::lock_recover(&self.instances);
        all.retain(|weak| weak.strong_count() > 0);
        all.iter()
            .find_map(|weak| weak.upgrade().filter(|i| i.label == label))
    }

    fn next_seq(&self) -> u64 {
        self.seq.fetch_add(1, Ordering::SeqCst)
    }

    /// Put one audit record in the ring and show it in the manager window.
    ///
    /// The emit goes through `events::emit`, whose fan-out skips `plugin-ipc`:
    /// the bridge's own traffic must never be handed back to plugins, or one
    /// plugin would watch another's calls (and `record` would echo itself).
    fn record(&self, mut record: IpcRecord) {
        record.seq = self.next_seq();
        {
            let mut ring = crate::util::lock_recover(&self.records);
            if ring.len() >= MAX_RECORDS {
                ring.pop_front();
            }
            ring.push_back(record.clone());
        }
        if let Some(app) = &self.app {
            crate::events::emit(app, crate::events::PLUGIN_IPC, &record);
        }
    }

    pub fn records(&self, limit: usize) -> Vec<IpcRecord> {
        let ring = crate::util::lock_recover(&self.records);
        let all: Vec<IpcRecord> = ring.iter().cloned().collect();
        if limit == 0 || limit >= all.len() {
            return all;
        }
        all[all.len() - limit..].to_vec()
    }

    pub fn clear_records(&self) -> usize {
        let mut ring = crate::util::lock_recover(&self.records);
        let count = ring.len();
        ring.clear();
        count
    }

    // ── Event delivery (backend → plugin) ───────────────────────────────────

    /// Fan one backend event out to the plugins whose `ipc.events` allow it.
    ///
    /// Called from [`crate::events::emit`], i.e. from inside a turn, the tool
    /// loop and the agent runtime, so it must never await and never block: it
    /// filters on the policy map and then only enqueues. Delivery runs on one
    /// task per instance, so a plugin that stops reading cannot stall anybody
    /// else's stream.
    pub fn publish(self: &Arc<Self>, name: &str, payload: &Value) {
        let plugins = {
            let policies = crate::util::lock_recover(&self.policies);
            subscribers(&policies, name)
        };
        if plugins.is_empty() {
            return;
        }
        let frame = Arc::new(json!({
            "type": "event",
            "topic": format!("{TOPIC_EMIT_PREFIX}/{name}"),
            "sender": "host",
            "ts_ms": crate::util::now_ms_u64(),
            "payload": payload,
        }));
        let targets: Vec<Arc<Instance>> = {
            let mut all = crate::util::lock_recover(&self.instances);
            all.retain(|weak| weak.strong_count() > 0);
            all.iter()
                .filter_map(Weak::upgrade)
                .filter(|instance| plugins.iter().any(|id| id == &instance.plugin_id))
                .collect()
        };
        for instance in targets {
            self.deliver(&instance, frame.clone());
        }
    }

    /// Queue one frame for one instance, creating its writer task on first use.
    ///
    /// The queue is bound to the *instance*, not to its label: a restarted pool
    /// reuses `id#0`, and a queue whose instance died (or whose writer task gave
    /// up) keeps its sender alive, so reusing it would swallow every later frame
    /// without a trace. Anything that does not match the live instance is
    /// replaced, which makes the fan-out heal itself after a restart.
    fn deliver(self: &Arc<Self>, instance: &Arc<Instance>, frame: Arc<Value>) {
        let outbox = {
            let mut outboxes = crate::util::lock_recover(&self.outboxes);
            let current = outboxes
                .get(&instance.label)
                .filter(|outbox| {
                    !outbox.tx.is_closed()
                        && Weak::ptr_eq(&outbox.instance, &Arc::downgrade(instance))
                })
                .cloned();
            match current {
                Some(outbox) => outbox,
                None => {
                    let (tx, rx) = mpsc::unbounded_channel();
                    let queued = Arc::new(AtomicUsize::new(0));
                    let weak = Arc::downgrade(instance);
                    let outbox = Outbox {
                        id: self.next_seq(),
                        tx,
                        queued,
                        instance: weak.clone(),
                    };
                    if !self.spawn_forwarder(
                        weak,
                        outbox.id,
                        rx,
                        outbox.queued.clone(),
                        instance.plugin_id.clone(),
                        instance.label.clone(),
                    ) {
                        // No runtime to run the writer task on. Keeping the
                        // queue would swallow every later frame instead.
                        outboxes.remove(&instance.label);
                        self.dropped.fetch_add(1, Ordering::Relaxed);
                        return;
                    }
                    outboxes.insert(instance.label.clone(), outbox.clone());
                    outbox
                }
            }
        };
        if outbox.queued.load(Ordering::Relaxed) >= MAX_QUEUED_FRAMES {
            self.dropped.fetch_add(1, Ordering::Relaxed);
            return;
        }
        outbox.queued.fetch_add(1, Ordering::Relaxed);
        if outbox.tx.send(frame).is_err() {
            outbox.queued.fetch_sub(1, Ordering::Relaxed);
            self.dropped.fetch_add(1, Ordering::Relaxed);
            self.forget_outbox(&instance.label, outbox.id);
            self.record_error(
                &instance.plugin_id,
                &instance.label,
                TOPIC_EMIT_PREFIX,
                "event frame dropped: the instance's writer task is gone",
            );
        }
    }

    /// Drop one queue, but only while it is still the one that ended: a racing
    /// `deliver` may already have installed its successor.
    fn forget_outbox(&self, label: &str, id: u64) {
        let mut outboxes = crate::util::lock_recover(&self.outboxes);
        let ended = outboxes
            .get(label)
            .map(|outbox| outbox.id == id)
            .unwrap_or(false);
        if ended {
            outboxes.remove(label);
        }
    }

    /// Start the one task that writes an instance's event frames, in order.
    ///
    /// Returns `false` when there is no runtime to run it on, so the caller can
    /// avoid leaving a queue behind that nobody drains.
    fn spawn_forwarder(
        self: &Arc<Self>,
        instance: Weak<Instance>,
        outbox: u64,
        mut rx: mpsc::UnboundedReceiver<Arc<Value>>,
        queued: Arc<AtomicUsize>,
        plugin: String,
        label: String,
    ) -> bool {
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            return false;
        };
        let bridge = self.clone();
        handle.spawn(async move {
            while let Some(frame) = rx.recv().await {
                queued.fetch_sub(1, Ordering::Relaxed);
                let Some(instance) = instance.upgrade() else {
                    break;
                };
                match tokio::time::timeout(WRITE_TIMEOUT, instance.send_line(&frame)).await {
                    Ok(Ok(())) => {}
                    Ok(Err(err)) => {
                        bridge.record_error(
                            &plugin,
                            &label,
                            TOPIC_EMIT_PREFIX,
                            &format!("event frame not delivered: {err}"),
                        );
                        break;
                    }
                    Err(_) => bridge.record_error(
                        &plugin,
                        &label,
                        TOPIC_EMIT_PREFIX,
                        "the instance did not read its event frame in time",
                    ),
                }
            }
            // A queue outlives nothing: the next generation of this label must
            // not inherit a channel nobody is reading.
            bridge.forget_outbox(&label, outbox);
        });
        true
    }

    fn record_error(&self, plugin: &str, instance: &str, method: &str, detail: &str) {
        self.record(IpcRecord {
            seq: 0,
            ts_ms: crate::util::now_ms_u64(),
            plugin: plugin.to_string(),
            instance: instance.to_string(),
            method: method.to_string(),
            level: Level::Read,
            ok: false,
            duration_ms: None,
            detail: detail.to_string(),
        });
    }

    /// Event frames dropped so far because an instance could not keep up.
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    // ── The gate ────────────────────────────────────────────────────────────

    /// May this plugin call this method right now?
    ///
    /// Order matters: attached → open → known → not permanently denied →
    /// allowed → turn budget → rate. The returned level is what the caller
    /// records; the error string is what the plugin reads back.
    pub fn gate(&self, plugin_id: &str, method: &str) -> Result<Level, String> {
        let policy = self.policy_of(plugin_id).ok_or_else(|| {
            format!("the IPC bridge is not attached for '{plugin_id}' (is the plugin started?)")
        })?;
        if !policy.enabled {
            return Err(
                "the IPC bridge is closed for this plugin (`ipc.enabled` is false)".to_string(),
            );
        }
        if method.is_empty() {
            return Err("a bridge call needs a `method`".to_string());
        }
        let level = level_of(method)
            .ok_or_else(|| format!("unknown bridge method '{method}'"))?;
        if level == Level::Denied {
            return Err(format!(
                "'{method}' is never available through the IPC bridge"
            ));
        }
        if !is_bridged(method) {
            return Err(format!(
                "'{method}' is declared at the {level:?} level but not bridged yet"
            ));
        }
        if method != STATUS_METHOD {
            if !allow_matches(&policy.allow, method) {
                return Err(format!("'{method}' is not in the plugin's `ipc.allow` list"));
            }
            if level == Level::Turn && !policy.turns {
                return Err(format!(
                    "'{method}' starts a chat turn; the manifest needs `ipc.turns: true`"
                ));
            }
        }
        // The turn budget is charged before the call budget, and separately:
        // the failure it prevents is a plugin answering every `chat-done` with
        // another `chat.send`, which the call budget (120/min) would happily
        // fund. Only *starting* a turn is counted — `chat.stop` is the safety
        // valve and must stay usable exactly when the budget is spent.
        if starts_a_turn(method) && !self.take_turn(plugin_id, policy.turns_per_minute) {
            return Err(turn_budget_error(policy.turns_per_minute));
        }
        if !self.take_call(plugin_id, policy.calls_per_minute) {
            return Err(format!(
                "the plugin exceeded its bridge budget ({} calls per minute)",
                policy.calls_per_minute
            ));
        }
        Ok(level)
    }

    /// Charge one started turn for a method that cannot be charged at the gate
    /// (see [`starts_a_turn`]): `chat.send` only knows once it has looked at the
    /// session whether it starts anything at all.
    pub fn charge_turn(&self, plugin_id: &str) -> Result<(), String> {
        let policy = self.policy_of(plugin_id).ok_or_else(|| {
            format!("the IPC bridge is not attached for '{plugin_id}' (is the plugin started?)")
        })?;
        if self.take_turn(plugin_id, policy.turns_per_minute) {
            return Ok(());
        }
        Err(turn_budget_error(policy.turns_per_minute))
    }

    /// Charge one call to the current one-minute window.
    fn take_call(&self, plugin_id: &str, limit: u32) -> bool {
        take_slot(&self.windows, plugin_id, limit)
    }

    /// Charge one started turn — a second, much smaller window, because a turn
    /// costs tokens and can answer itself into a loop.
    fn take_turn(&self, plugin_id: &str, limit: u32) -> bool {
        take_slot(&self.turns_window, plugin_id, limit)
    }

    fn window_of(&self, plugin_id: &str) -> (u32, u64) {
        let windows = crate::util::lock_recover(&self.windows);
        match windows.get(plugin_id) {
            Some(window) => (window.count, window.started_ms),
            None => (0, 0),
        }
    }

    // ── Dispatch ────────────────────────────────────────────────────────────

    /// Run one method. Every arm calls the same body the `#[tauri::command]`
    /// calls, so a command keeps exactly one implementation.
    pub async fn dispatch(
        &self,
        caller: &Caller,
        method: &str,
        args: Value,
    ) -> Result<Value, String> {
        let args = Args::new(args);
        match method {
            STATUS_METHOD => Ok(self.status(caller)),
            "chat.messages" => chat_messages(caller, &args),
            "chat.new" => chat_new(caller, &args),
            "chat.append" => chat_append(caller, &args),
            "chat.send" => chat_send(caller, &args),
            "chat.stop" => chat_stop(caller, &args),
            _ => catalog::dispatch(caller, &args, method).await,
        }
    }

    /// `ipc.status`: what this plugin may do, so a plugin can log its own
    /// permissions at startup instead of guessing or hard-coding them.
    fn status(&self, caller: &Caller) -> Value {
        let policy = self.policy_of(&caller.plugin).unwrap_or_default();
        let (used, _) = self.window_of(&caller.plugin);
        let permitted =
            |info: &MethodInfo| info.name == STATUS_METHOD || allow_matches(&policy.allow, info.name);
        // Native verbs come first (`NATIVE` order), which is what puts
        // `ipc.status` at the top of its own answer.
        let callable: Vec<Value> = all_methods()
            .filter(|info| info.bridged)
            .map(|info| {
                json!({
                    "name": info.name,
                    "level": info.level,
                    "summary": info.summary,
                    "allowed": permitted(info),
                })
            })
            .collect();
        let pending: Vec<Value> = all_methods()
            .filter(|info| !info.bridged)
            .map(|info| json!({ "name": info.name, "level": info.level }))
            .collect();
        json!({
            "plugin": caller.plugin,
            "instance": caller.instance,
            "enabled": policy.enabled,
            "allow": policy.allow,
            "events": policy.events,
            "dropped_frames": self.dropped(),
            "turns": policy.turns,
            "budget": {
                "calls_per_minute": policy.calls_per_minute,
                "turns_per_minute": policy.turns_per_minute,
                "used_this_minute": used,
            },
            "methods": callable,
            "pending": pending,
            "denied": HARD_DENY,
        })
    }
}


// ─── Native verbs ───────────────────────────────────────────────────────────

/// `chat.messages` — one session in the shape a turn sends upstream.
///
/// This is the read a plugin actually wants: `load_session_messages` hands back
/// storage rows (JSON-in-a-string columns, `dbId`s, display metadata), which is
/// fine for a log viewer and wrong for anything that reasons about a
/// conversation.
fn chat_messages(caller: &Caller, args: &Args) -> Result<Value, String> {
    let session_id: String = args.req("session_id")?;
    let records = crate::db::load_session_messages(session_id.clone(), caller.state()?)?;
    let messages = crate::plugins::transcript::to_chat_messages(&records);
    Ok(json!({
        "session_id": session_id,
        "count": messages.len(),
        "messages": messages,
    }))
}

/// `chat.new` — create a session, or name one that already exists.
///
/// The window mints the id itself (`crypto.randomUUID()`) and the session exists
/// from the first stored row; `update_session_meta` upserts, so this is the same
/// act from the plugin side, with the title in the same step. A caller that
/// already has an id passes it and only sets the title.
fn chat_new(caller: &Caller, args: &Args) -> Result<Value, String> {
    let session_id = match args.opt::<String>("session_id")? {
        Some(id) if !id.trim().is_empty() => id,
        _ => uuid::Uuid::new_v4().to_string(),
    };
    let title: Option<String> = args.opt("title")?;
    crate::ipc::history::update_session_meta(
        session_id.clone(),
        title.clone(),
        None,
        None,
        caller.state()?,
    )?;
    crate::events::emit(
        caller.app()?,
        crate::events::HISTORY_CHANGED,
        json!({ "session_id": session_id, "kind": "created", "job": caller.plugin }),
    );
    Ok(json!({ "session_id": session_id, "title": title }))
}

/// `chat.append` — one stored row, written the way the window writes it.
///
/// The window stores a user row before a turn and lets `chat_completion` persist
/// the answer; a plugin that only wants to *record* something writes here
/// instead of smuggling text through a turn. `content` may be a string or a
/// multimodal parts array — an array is stored as its JSON text, which is
/// exactly what [`crate::plugins::transcript::parse_stored_content`] reads back,
/// so a plugin's image message renders like a window-sent one.
fn chat_append(caller: &Caller, args: &Args) -> Result<Value, String> {
    let session_id: String = args.req("session_id")?;
    let role: String = args.req("role")?;
    if role != "user" && role != "assistant" {
        return Err(format!(
            "role must be 'user' or 'assistant', not '{role}'"
        ));
    }
    let content: Value = args.req("content")?;
    let content = content_text(&content)?;
    // `INSERT OR IGNORE`: a plugin may append to a session id it minted itself,
    // and the row has to exist for History to list it.
    crate::ipc::history::update_session_meta(
        session_id.clone(),
        None,
        None,
        None,
        caller.state()?,
    )?;
    let row_id = crate::ipc::history::save_history(
        session_id.clone(),
        role.clone(),
        content,
        args.opt("tool_calls")?,
        args.opt("reasoning_content")?,
        args.opt("attachments")?,
        None,
        None,
        args.opt("status")?,
        None,
        None,
        caller.state()?,
    )?;
    crate::events::emit(
        caller.app()?,
        crate::events::HISTORY_CHANGED,
        json!({
            "session_id": session_id,
            "kind": "append",
            "job": caller.plugin,
            "role": role,
            "row_id": row_id,
        }),
    );
    Ok(json!({ "session_id": session_id, "row_id": row_id }))
}

/// `chat.send` — store one user message and start the turn that answers it.
///
/// ### Who owns the session (D8)
///
/// | `sessionId` | what happens |
/// |---|---|
/// | absent | a new session is minted, titled from the message, `created: true` |
/// | present, idle | the message joins that session, `created: false` |
/// | present, running **this plugin's** turn | appended to that turn, `appended: true` |
/// | present, running anyone else's turn | `session_busy`, and **nothing is written** |
///
/// The append row is how a chat *client* behaves: someone who sends a second
/// message while the answer is still streaming expects it to steer the answer,
/// not to bounce off a busy conversation. The text takes the path the window's
/// own composer takes mid-turn ([`crate::turn::LlmTurn::inject`]) — no second
/// user row, delivered at the next request boundary, recorded on the assistant
/// row — and the answer still arrives on the turn this plugin owns.
///
/// Only that turn. A turn the window or another plugin started is not this
/// plugin's to steer: its tokens go to its owner's stream, so the caller would
/// get no answer back, and pushing text into the user's own conversation from
/// the side is what `session_busy` exists to prevent.
///
/// The order below is the rule: the session is reserved *before* a single row
/// is stored, so a refused call can never leave a stray user message inside a
/// conversation that is mid-turn. The reservation is
/// [`crate::AppState::begin_turn_exclusive`], which refuses a running session
/// instead of superseding it — `begin_turn` would have stopped the user's own
/// turn, which is exactly what a plugin must not be able to do. An append that
/// loses that race (its turn ended and closed its inbox between the lookup and
/// the inject) wrote nothing, so the ordinary start below runs instead.
///
/// The turn is *spawned*, not awaited: the reply says where it lives and its
/// tokens arrive as `ipc/emit/chat-*`, like any other turn. `turn_id` is
/// `ipc:<plugin>:<uuid>` — provenance rides on the string the window already
/// filters by, so `TurnSnapshot` and `turn-state` keep their exact shape.
fn chat_send(caller: &Caller, args: &Args) -> Result<Value, String> {
    let requested: Option<String> = args.opt("session_id")?;
    let requested = requested
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty());
    let content: Value = args.req("content")?;
    let skill_ids: Vec<String> = args.opt("skill_ids")?.unwrap_or_default();
    let model: Option<String> = args.opt("model")?;

    let created = requested.is_none();
    let session_id = requested.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let app = caller.app()?;
    let state = caller.state()?;

    // A turn of this plugin's own that is still answering takes the text
    // mid-turn. `None` = there was nothing to append to, so the ordinary start
    // below decides the outcome (`session_busy`, or a fresh turn if it ended).
    if !created {
        if let Some(appended) = append_to_running_turn(caller, &state, &session_id, &content)? {
            return Ok(appended);
        }
    }

    let turn_id = format!("ipc:{}:{}", caller.plugin, uuid::Uuid::new_v4());
    // Only now is it known that this call starts a turn, so the turn budget is
    // charged here rather than at the gate (the append above started nothing).
    state.plugins.bridge().charge_turn(&caller.plugin)?;

    // Reserve first (see the table above). A failure here is `session_busy` and
    // leaves the session exactly as it was.
    let config = state
        .config
        .lock()
        .map_err(|_| "config lock poisoned".to_string())?
        .clone();
    let model_name = model
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(&config.model)
        .to_string();
    state
        .begin_turn_exclusive(app.clone(), &session_id, &turn_id, &model_name, config)
        .map_err(|err| {
            let err = err.to_string();
            // Keep the prefix the caller matches on, but say whose session it is.
            if err.starts_with(crate::turn::registry::SESSION_BUSY) {
                format!(
                    "{err} — that turn is not this plugin's to append to: retry when it ends, \
                     or call `chat.new` for a fresh session"
                )
            } else {
                err
            }
        })?;

    // From here on the session is ours; a failure below must hand it back.
    let outcome = write_send(caller, &session_id, created, content, &turn_id);
    let (row_id, messages) = match outcome {
        Ok(written) => written,
        Err(err) => {
            state.release_turn(&session_id, &turn_id);
            return Err(err);
        }
    };

    let app_for_task = app.clone();
    let session_for_task = session_id.clone();
    let turn_for_task = turn_id.clone();
    tauri::async_runtime::spawn(async move {
        let state = app_for_task.state::<crate::AppState>();
        let started = crate::llm_complete::chat_completion(
            app_for_task.clone(),
            messages,
            skill_ids,
            session_for_task.clone(),
            model,
            None,
            None,
            None,
            Some(turn_for_task.clone()),
            // The session is already reserved above, and only *that*
            // reservation may be replaced: if the user started a turn here in
            // the meantime, the session is theirs and this answers
            // `session_busy` instead of stopping it.
            crate::llm_complete::Startup::Reserved,
            state,
        )
        .await;
        // `chat_completion` answers once the turn is admitted and runs it on a
        // task of its own, so this is the one place the reservation can still
        // have to be handed back: a refused turn would otherwise keep the
        // session busy for good.
        let refusal = match started {
            Ok(crate::llm_complete::StartOutcome::Started { .. }) => return,
            Ok(refusal) => refusal.refusal_message(),
            Err(err) => err,
        };
        let state = app_for_task.state::<crate::AppState>();
        state.release_turn(&session_for_task, &turn_for_task);
        // The caller already has the turn id — `chat.send` answered with it — so
        // a turn that never ran has to say so on `chat-error`, or the plugin
        // waits for tokens that can never arrive. The base that would normally
        // emit it was never published (a refused start), or was handed back.
        crate::events::emit(
            &app_for_task,
            crate::events::CHAT_ERROR,
            crate::events::ChatError {
                turn_id: Some(turn_for_task.clone()),
                error: refusal.clone(),
            },
        );
        // The app log is where a turn that never ran is otherwise invisible.
        match state.logger.lock() {
            Ok(logger) => logger.log(
                LOG_WARN,
                &format!(
                    "plugin ipc turn failed: session_id={session_for_task}, turn_id={turn_for_task}, error={refusal}"
                ),
            ),
            Err(_) => (),
        };
    });

    Ok(json!({
        "session_id": session_id,
        "turn_id": turn_id,
        "created": created,
        "row_id": row_id,
    }))
}

/// The text of a message payload: a string as it is, a multimodal parts array as
/// its JSON text — which is what
/// [`crate::plugins::transcript::parse_stored_content`] reads back, so an array
/// renders like a window-sent message.
fn content_text(content: &Value) -> Result<String, String> {
    match content {
        Value::String(text) => Ok(text.clone()),
        other => serde_json::to_string(other)
            .map_err(|err| format!("content could not be encoded: {err}")),
    }
}

/// Does `turn_id` name a turn this plugin started?
///
/// Bridge turns are minted as `ipc:<plugin>:<uuid>` ([`chat_send`]), and the
/// colon is what keeps plugin ids that share a prefix (`chat` /
/// `chat-bridge`) apart.
fn owns_turn(turn_id: &str, plugin: &str) -> bool {
    if plugin.is_empty() {
        return false;
    }
    turn_id
        .strip_prefix("ipc:")
        .and_then(|rest| rest.strip_prefix(plugin))
        .is_some_and(|rest| rest.starts_with(':'))
}

/// Hand `content` to the turn this plugin already has running in `session_id`.
///
/// `Ok(None)` means nothing was appended and the caller starts a turn the
/// ordinary way. That one value covers every "not mine to answer" case: no turn
/// running, a turn owned by someone else, and an inbox that closed between the
/// lookup and the inject — the last is a turn that is winding down, where a
/// fresh turn is the right answer and the reservation decides whether it may
/// start.
fn append_to_running_turn(
    caller: &Caller,
    state: &crate::AppState,
    session_id: &str,
    content: &Value,
) -> Result<Option<Value>, String> {
    let Some(running) = state.turns.get(session_id) else {
        return Ok(None);
    };
    if !owns_turn(&running.turn_id, &caller.plugin) {
        return Ok(None);
    }
    let injection_id = format!("ipc:{}:{}", caller.plugin, uuid::Uuid::new_v4());
    if !running.inject(injection_id.clone(), content_text(content)?) {
        return Ok(None);
    }
    Ok(Some(json!({
        "session_id": session_id,
        "turn_id": running.turn_id.clone(),
        "created": false,
        "appended": true,
        "injection_id": injection_id,
    })))
}

/// The writes `chat.send` performs once the session is reserved: title (new
/// sessions only), the user row, the refresh hint, and the transcript the turn
/// will send. Split out so the reservation has exactly one release point.
fn write_send(
    caller: &Caller,
    session_id: &str,
    created: bool,
    content: Value,
    turn_id: &str,
) -> Result<(i64, Vec<crate::llm_client::ChatMessage>), String> {
    let text = content_text(&content)?;
    // Always touch the meta row: it is `INSERT OR IGNORE`, so this either names a
    // new session or merely guarantees that a session a plugin named itself
    // exists at all — `chat.send` into an id nobody created must still appear in
    // History, and the sidebar is built from this table.
    let title = created.then(|| title_from(&text, session_id));
    crate::ipc::history::update_session_meta(
        session_id.to_string(),
        title,
        None,
        None,
        caller.state()?,
    )?;
    let row_id = crate::ipc::history::save_history(
        session_id.to_string(),
        "user".to_string(),
        text,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        Some(turn_id.to_string()),
        caller.state()?,
    )?;
    crate::events::emit(
        caller.app()?,
        crate::events::HISTORY_CHANGED,
        json!({
            "session_id": session_id,
            "kind": if created { "created" } else { "send" },
            "job": caller.plugin,
            "role": "user",
            "row_id": row_id,
        }),
    );
    // The whole conversation, not just the new message: a turn sends the
    // transcript it continues, and the row above is already part of it.
    let records = crate::db::load_session_messages(session_id.to_string(), caller.state()?)?;
    Ok((row_id, crate::plugins::transcript::to_chat_messages(&records)))
}

/// A session's title from its first message: the first 40 characters, an
/// ellipsis when there was more. Same shape the window's own history list shows.
fn title_from(text: &str, fallback: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return fallback.to_string();
    }
    let mut title: String = trimmed.chars().take(40).collect();
    if trimmed.chars().count() > 40 {
        title.push('…');
    }
    title
}

/// `chat.stop` — stop the running turn of ONE session.
///
/// The other conversations, their background tasks and the maintenance pass are
/// untouched: this is the Stop button of a single row, not a global halt.
fn chat_stop(caller: &Caller, args: &Args) -> Result<Value, String> {
    let session_id: String = args.req("session_id")?;
    let stopped = crate::ipc::chat::stop_chat_completion(
        caller.app()?.clone(),
        session_id.clone(),
        caller.state()?,
    );
    Ok(json!({ "session_id": session_id, "stopped": stopped }))
}

// ─── Entry point for `events::emit` ─────────────────────────────────────────

/// Hand one backend event to the bridge.
///
/// Called from [`crate::events::emit`] for every event the backend emits, so it
/// must stay cheap when nothing subscribed: the state lookup is the whole cost
/// of an event no plugin asked for.
pub fn publish(app: &AppHandle, name: &str, payload: &Value) {
    let Some(state) = app.try_state::<crate::AppState>() else {
        return;
    };
    state.plugins.bridge().publish(name, payload);
}

// ─── Entry point (called from `Sink::instance_event`) ────────────────────────

/// Handle one frame from an instance in the reserved `ipc/` namespace.
///
/// Sync on purpose: it runs on the instance reader task, so it only takes the
/// gate (cheap, `std::sync`) and then hands the real work to a task — a slow
/// method must never stall the reader that also carries the plugin's replies.
pub fn submit(bridge: Arc<Bridge>, sink: Sink, caller: Caller, topic: &str, payload: Value) {
    let method = payload
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let id = payload.get("id").cloned().filter(|value| !value.is_null());
    let args = payload.get("args").cloned().unwrap_or(Value::Null);

    let normalized = topic.trim().trim_matches('/').to_ascii_lowercase();
    if normalized != TOPIC_CALL {
        let detail = format!(
            "unknown bridge topic '{topic}' (a call goes to '{TOPIC_CALL}')"
        );
        reject(&bridge, &sink, &caller, &method, &detail, id.as_ref());
        return;
    }

    let level = match bridge.gate(&caller.plugin, &method) {
        Ok(level) => level,
        Err(reason) => {
            reject(&bridge, &sink, &caller, &method, &reason, id.as_ref());
            return;
        }
    };

    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        // No executor (a unit test): the call is recorded, never run.
        bridge.record(IpcRecord {
            seq: 0,
            ts_ms: crate::util::now_ms_u64(),
            plugin: caller.plugin.clone(),
            instance: caller.instance.clone(),
            method,
            level,
            ok: false,
            duration_ms: None,
            detail: "no async runtime to run the call".to_string(),
        });
        return;
    };

    let method_for_task = method.clone();
    handle.spawn(async move {
        let started = std::time::Instant::now();
        let result = bridge
            .dispatch(&caller, &method_for_task, args)
            .await;
        bridge.record(IpcRecord {
            seq: 0,
            ts_ms: crate::util::now_ms_u64(),
            plugin: caller.plugin.clone(),
            instance: caller.instance.clone(),
            method: method_for_task.clone(),
            level,
            ok: result.is_ok(),
            duration_ms: Some(started.elapsed().as_millis() as u64),
            detail: match &result {
                Ok(_) => "ok".to_string(),
                Err(err) => err.clone(),
            },
        });
        if let Some(id) = id {
            let Some(instance) = bridge.instance_of(&caller.instance) else {
                sink.log(
                    &caller.plugin,
                    LOG_WARN,
                    format!(
                        "ipc reply for '{}' dropped: {} is gone",
                        method_for_task, caller.instance
                    ),
                );
                return;
            };
            let frame = reply_frame(&id, &method_for_task, &result);
            if let Err(err) = instance.send_line(&frame).await {
                sink.log(
                    &caller.plugin,
                    LOG_WARN,
                    format!("ipc reply for '{method_for_task}' not delivered: {err}"),
                );
            }
        }
    });
}

/// Record a refusal, answer it if the plugin asked with an id, and keep the
/// reader task moving.
fn reject(
    bridge: &Arc<Bridge>,
    sink: &Sink,
    caller: &Caller,
    method: &str,
    detail: &str,
    id: Option<&Value>,
) {
    bridge.record(IpcRecord {
        seq: 0,
        ts_ms: crate::util::now_ms_u64(),
        plugin: caller.plugin.clone(),
        instance: caller.instance.clone(),
        method: method.to_string(),
        level: Level::Denied,
        ok: false,
        duration_ms: None,
        detail: detail.to_string(),
    });
    let Some(id) = id.cloned() else {
        return;
    };
    let Some(instance) = bridge.instance_of(&caller.instance) else {
        return;
    };
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        return;
    };
    let frame = reply_frame(&id, method, &Err(detail.to_string()));
    let sink = sink.clone();
    let plugin = caller.plugin.clone();
    handle.spawn(async move {
        if let Err(err) = instance.send_line(&frame).await {
            sink.log(&plugin, LOG_WARN, format!("ipc refusal not delivered: {err}"));
        }
    });
}

/// The `ipc/reply` frame. Same `event` shape every other bus event uses, so the
/// plugin needs no new branch in its reader.
fn reply_frame(id: &Value, method: &str, result: &Result<Value, String>) -> Value {
    let mut payload = Map::new();
    payload.insert("id".to_string(), id.clone());
    payload.insert("method".to_string(), Value::String(method.to_string()));
    payload.insert("ok".to_string(), Value::Bool(result.is_ok()));
    match result {
        Ok(value) => {
            payload.insert("result".to_string(), value.clone());
        }
        Err(err) => {
            payload.insert("error".to_string(), Value::String(err.clone()));
        }
    }
    json!({
        "type": "event",
        "topic": TOPIC_REPLY,
        "sender": "host",
        "ts_ms": crate::util::now_ms_u64(),
        "payload": Value::Object(payload),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(allow: &[&str], turns: bool) -> IpcPolicy {
        IpcPolicy {
            enabled: true,
            allow: allow.iter().map(|value| value.to_string()).collect(),
            turns,
            ..IpcPolicy::default()
        }
    }

    fn caller() -> Caller {
        Caller::new(None, "clock", "clock#0")
    }

    #[test]
    fn the_reserved_namespace_is_exactly_ipc() {
        assert!(is_bridge_topic("ipc/call"));
        assert!(is_bridge_topic("ipc"));
        assert!(is_bridge_topic("/IPC/reply/"));
        assert!(is_bridge_topic("ipc/emit/chat-token"));
        assert!(!is_bridge_topic("ipcfoo/call"));
        assert!(!is_bridge_topic("clock/tick"));
        assert!(!is_bridge_topic(""));
    }

    #[test]
    fn a_plugin_without_a_policy_cannot_call() {
        let bridge = Bridge::new(None);
        let err = bridge.gate("clock", "list_history_sessions").unwrap_err();
        assert!(err.contains("not attached"), "{err}");
    }

    #[test]
    fn a_closed_plugin_cannot_call() {
        let bridge = Bridge::new(None);
        bridge.set_policy("clock", IpcPolicy::default());
        let err = bridge.gate("clock", "list_history_sessions").unwrap_err();
        assert!(err.contains("closed"), "{err}");
    }

    #[test]
    fn the_allow_list_is_a_prefix_match() {
        let bridge = Bridge::new(None);
        bridge.set_policy("clock", open(&["load_session_*"], false));
        assert_eq!(
            bridge.gate("clock", "load_session_messages").unwrap(),
            Level::Read
        );
        let err = bridge.gate("clock", "list_history_sessions").unwrap_err();
        assert!(err.contains("allow"), "{err}");
    }

    #[test]
    fn status_needs_no_allow_entry() {
        let bridge = Bridge::new(None);
        bridge.set_policy("clock", open(&[], false));
        assert_eq!(bridge.gate("clock", STATUS_METHOD).unwrap(), Level::Read);
    }

    #[test]
    fn a_permanently_denied_method_stays_denied_even_when_allowed() {
        let bridge = Bridge::new(None);
        bridge.set_policy("clock", open(&["*"], true));
        for name in ["save_config", "confirm_command", "save_skill"] {
            let err = bridge.gate("clock", name).unwrap_err();
            assert!(err.contains("never available"), "{name}: {err}");
        }
    }

    /// Every name the catalog mentions has to exist as a command: a typo in
    /// `HARD_DENY` would look like policy while denying nothing. The other
    /// direction — every command bridged or explicitly excused — is what P2
    /// turns green.
    #[test]
    fn every_catalogued_name_is_a_real_command() {
        let lib = include_str!("../lib.rs");
        let start = lib.find("tauri::generate_handler![").expect("handler list");
        let rest = &lib[start..];
        let end = rest.find("])").expect("handler list end");
        let commands: Vec<&str> = rest[..end]
            .split(',')
            .map(|entry| entry.trim().rsplit("::").next().unwrap_or("").trim())
            .filter(|name| !name.is_empty())
            .collect();
        for name in super::catalog::methods()
            .iter()
            .map(|info| info.name)
            .chain(HARD_DENY.iter().copied())
        {
            if name == STATUS_METHOD {
                continue; // bridge-native: not a frontend command
            }
            assert!(
                commands.contains(&name),
                "'{name}' is in the bridge catalog but not in generate_handler!"
            );
        }
    }

    #[test]
    fn an_unknown_method_names_itself() {
        let bridge = Bridge::new(None);
        bridge.set_policy("clock", open(&["*"], true));
        let err = bridge.gate("clock", "drop_database").unwrap_err();
        assert!(err.contains("unknown bridge method 'drop_database'"), "{err}");
    }

    /// Reading history is not writing it: the `*` in nobody's allow list, and a
    /// write needs its own entry. `chat.append` is bridged but native, so this
    /// also covers the verbs that are not commands.
    #[test]
    fn a_write_needs_its_own_allow_entry() {
        let bridge = Bridge::new(None);
        bridge.set_policy("clock", open(&["list_history_sessions"], false));
        assert!(bridge.gate("clock", "list_history_sessions").is_ok());
        for method in ["save_markdown_file", "chat.append"] {
            let err = bridge.gate("clock", method).unwrap_err();
            assert!(err.contains("not in the plugin's `ipc.allow` list"), "{err}");
        }
        assert_eq!(level_of("chat.append"), Some(Level::Write));
        assert_eq!(level_of("chat.new"), Some(Level::Write));
        assert_eq!(level_of("chat.messages"), Some(Level::Read));

        bridge.set_policy("clock", open(&["save_markdown_file", "chat.append"], false));
        assert_eq!(bridge.gate("clock", "save_markdown_file"), Ok(Level::Write));
        assert_eq!(bridge.gate("clock", "chat.append"), Ok(Level::Write));
    }

    #[test]
    fn the_call_budget_closes_the_window() {
        let bridge = Bridge::new(None);
        let mut policy = open(&["*"], false);
        policy.calls_per_minute = 2;
        bridge.set_policy("clock", policy);
        assert!(bridge.gate("clock", STATUS_METHOD).is_ok());
        assert!(bridge.gate("clock", STATUS_METHOD).is_ok());
        let err = bridge.gate("clock", STATUS_METHOD).unwrap_err();
        assert!(err.contains("per minute"), "{err}");
    }

    /// The turn level needs `ipc.turns`, not just the allow list: a plugin that
    /// never meant to spend tokens cannot reach one by widening `allow`.
    #[test]
    fn a_turn_needs_turns_true_in_the_manifest() {
        let bridge = Bridge::new(None);
        bridge.set_policy("clock", open(&["chat.send", "chat.stop"], false));
        for method in ["chat.send", "chat.stop"] {
            let err = bridge.gate("clock", method).unwrap_err();
            assert!(err.contains("ipc.turns: true"), "{err}");
        }
        assert_eq!(level_of("chat.send"), Some(Level::Turn));
        assert_eq!(level_of("chat.stop"), Some(Level::Turn));

        bridge.set_policy("clock", open(&["chat.send", "chat.stop"], true));
        assert_eq!(bridge.gate("clock", "chat.send"), Ok(Level::Turn));
        assert_eq!(bridge.gate("clock", "chat.stop"), Ok(Level::Turn));
    }

    /// A turn budget is not the call budget. The failure it prevents is a
    /// plugin that answers every `chat-done` with another turn — 120 calls a
    /// minute would fund that loop for a long time.
    #[test]
    fn the_turn_budget_is_separate_from_the_call_budget() {
        let bridge = Bridge::new(None);
        let mut policy = open(&["*"], true);
        policy.turns_per_minute = 1;
        policy.calls_per_minute = 0; // unlimited: the call budget is not the guard
        bridge.set_policy("clock", policy);

        // A raw `chat_completion` starts a turn unconditionally, so the gate
        // charges it.
        assert_eq!(bridge.gate("clock", "chat_completion"), Ok(Level::Turn));
        let err = bridge.gate("clock", "chat_completion").unwrap_err();
        assert!(err.contains("turn budget"), "{err}");

        // A spent turn slot must not close the call window, and stopping the
        // turn it just started must stay possible.
        assert!(bridge.gate("clock", "chat.messages").is_ok());
        assert!(bridge.gate("clock", "chat.append").is_ok());
        assert_eq!(bridge.gate("clock", "chat.stop"), Ok(Level::Turn));

        // `chat.send` is outside the gate charge: it may join a turn the plugin
        // already has running, which starts nothing. Charging itself is what
        // bounds the loop.
        assert_eq!(bridge.gate("clock", "chat.send"), Ok(Level::Turn));
        let err = bridge.charge_turn("clock").unwrap_err();
        assert!(err.contains("turn budget"), "{err}");
    }

    #[test]
    fn arguments_accept_the_camel_case_spelling() {
        let args = Args::new(json!({ "sessionId": "s1", "limit": 5 }));
        assert_eq!(args.req::<String>("session_id").unwrap(), "s1");
        let snake = Args::new(json!({ "session_id": "s2" }));
        assert_eq!(snake.req::<String>("sessionId").unwrap(), "s2");
        assert_eq!(args.opt::<i64>("limit").unwrap(), Some(5));
        assert_eq!(args.opt::<String>("keyword").unwrap(), None);
        let err = args.req::<String>("missing").unwrap_err();
        assert!(err.contains("missing argument 'missing'"), "{err}");
    }

    #[test]
    fn arguments_of_the_wrong_type_say_which_key() {
        let args = Args::new(json!({ "limit": "five" }));
        let err = args.opt::<i64>("limit").unwrap_err();
        assert!(err.contains("argument 'limit'"), "{err}");
    }

    #[tokio::test]
    async fn a_call_without_an_app_handle_says_so() {
        let bridge = Bridge::new(None);
        bridge.set_policy("clock", open(&["*"], false));
        let err = bridge
            .dispatch(&caller(), "list_history_sessions", json!({}))
            .await
            .unwrap_err();
        assert!(err.contains("app handle"), "{err}");
    }

    /// The turn verbs are wired: reaching them means passing the level gate and
    /// landing in their arm, which then needs a real app (a DB, a registry) and
    /// says so. `unknown bridge method` here would mean the arm is missing.
    #[tokio::test]
    async fn the_turn_verbs_reach_their_arms() {
        let bridge = Bridge::new(None);
        bridge.set_policy("clock", open(&["chat.send", "chat.stop"], true));
        for (method, args) in [
            ("chat.send", json!({ "content": "hello" })),
            ("chat.stop", json!({ "session_id": "s1" })),
        ] {
            let err = bridge
                .dispatch(&caller(), method, args)
                .await
                .unwrap_err();
            assert!(err.contains("app handle"), "{method}: {err}");
        }
    }

    #[tokio::test]
    async fn status_describes_the_catalog_and_the_policy() {
        let bridge = Bridge::new(None);
        bridge.set_policy("clock", open(&["list_history_sessions"], false));
        let status = bridge
            .dispatch(&caller(), STATUS_METHOD, json!({}))
            .await
            .unwrap();
        assert_eq!(status["enabled"], json!(true));
        assert_eq!(status["turns"], json!(false));
        let methods = status["methods"].as_array().unwrap();
        let names: Vec<&str> = methods
            .iter()
            .filter_map(|method| method["name"].as_str())
            .collect();
        assert!(names.contains(&"list_history_sessions"));
        let allowed: Vec<bool> = methods
            .iter()
            .filter_map(|method| method["allowed"].as_bool())
            .collect();
        assert_eq!(allowed.iter().filter(|value| **value).count(), 2);
        assert!(status["denied"]
            .as_array()
            .unwrap()
            .contains(&json!("save_config")));
    }

    #[test]
    fn the_catalog_has_no_denied_entry_and_no_duplicate() {
        assert_eq!(level_of("list_history_sessions"), Some(Level::Read));
        assert_eq!(level_of("save_config"), Some(Level::Denied));
        assert_eq!(level_of("not_a_command"), None);
        for info in super::catalog::methods() {
            assert_ne!(info.level, Level::Denied, "{}", info.name);
            assert_eq!(
                super::catalog::methods()
                    .iter()
                    .filter(|other| other.name == info.name)
                    .count(),
                1,
                "{}",
                info.name
            );
            assert!(!HARD_DENY.contains(&info.name), "{}", info.name);
        }
        for name in HARD_DENY {
            assert!(!name.trim().is_empty());
        }
    }

    #[test]
    fn a_policy_round_trips_and_its_default_stays_invisible() {
        let closed = IpcPolicy::default();
        assert!(closed.is_default());
        let mut opened = closed.clone();
        opened.enabled = true;
        opened.allow = vec!["chat.*".to_string()];
        assert!(!opened.is_default());
        let text = serde_json::to_string(&opened).unwrap();
        let back: IpcPolicy = serde_json::from_str(&text).unwrap();
        assert_eq!(back, opened);
        // An old manifest has no `ipc` block at all: that must parse as closed.
        let legacy: IpcPolicy = serde_json::from_str("{}").unwrap();
        assert!(!legacy.enabled);
    }

    /// `*` is a *suffix* wildcard, so a name like `chat*reply` can never match
    /// anything. Saving it would put a rule in the manifest that the gate
    /// silently ignores — the panel refuses it instead.
    #[test]
    fn a_saved_policy_refuses_rules_that_cannot_match() {
        let mut policy = IpcPolicy::default();
        assert!(policy.validate().is_ok(), "a closed policy is fine");

        for name in ["chat.append", "history.*", "*"] {
            policy.allow = vec![name.to_string()];
            assert!(policy.validate().is_ok(), "{name} should be accepted");
        }

        for name in ["", " chat.append", "chat.append ", "chat*reply", "chat/*", "chat app"] {
            policy.allow = vec![name.to_string()];
            let err = policy.validate().unwrap_err();
            assert!(err.contains("ipc.allow"), "{name:?}: {err}");
        }

        // The event list is the same grammar and gets the same treatment.
        policy.allow = vec!["history.*".to_string()];
        policy.events = vec!["chat-*".to_string(), "*x".to_string()];
        assert!(policy.validate().unwrap_err().contains("ipc.events"));
    }

    fn policy_map(entries: &[(&str, IpcPolicy)]) -> HashMap<String, Arc<IpcPolicy>> {
        entries
            .iter()
            .map(|(id, policy)| (id.to_string(), Arc::new(policy.clone())))
            .collect()
    }

    fn watching(events: &[&str]) -> IpcPolicy {
        let mut policy = open(&[], false);
        policy.events = events.iter().map(|name| name.to_string()).collect();
        policy
    }

    #[test]
    fn event_patterns_are_exact_or_one_trailing_star() {
        assert!(event_matches("chat-*", "chat-token"));
        assert!(event_matches("chat-token", "chat-token"));
        assert!(event_matches("*", "anything"));
        assert!(!event_matches("chat-token", "chat-"));
        assert!(!event_matches("turn-*", "turn_state"));
        assert!(!event_matches("", "chat-token"));
    }

    #[test]
    fn only_the_declared_event_names_reach_a_plugin() {
        let map = policy_map(&[
            ("clock", watching(&["chat-*", "turn-state"])),
            ("canvas", watching(&["turn-state"])),
        ]);
        assert_eq!(subscribers(&map, "chat-token"), vec!["clock".to_string()]);
        assert_eq!(
            subscribers(&map, "turn-state").len(),
            2,
            "both plugins asked for it"
        );
        assert!(subscribers(&map, "todo-state").is_empty());
        assert!(
            subscribers(&policy_map(&[("clock", watching(&[]))]), "chat-token").is_empty(),
            "an open bridge with no `ipc.events` watches nothing"
        );
    }

    #[test]
    fn a_closed_plugin_receives_no_events() {
        let mut closed = watching(&["*"]);
        closed.enabled = false;
        assert!(subscribers(&policy_map(&[("clock", closed)]), "chat-token").is_empty());
    }

    #[test]
    fn the_bridges_own_audit_events_never_reach_a_plugin() {
        let map = policy_map(&[("clock", watching(&["*"]))]);
        assert!(subscribers(&map, crate::events::PLUGIN_BUS).is_empty());
        assert!(subscribers(&map, crate::events::PLUGIN_IPC).is_empty());
        assert_eq!(subscribers(&map, "plugin-state"), vec!["clock".to_string()]);
    }

    /// A `chat.send` aimed at a session this plugin is still answering becomes
    /// an injection, and only its own turn qualifies: the window's turn (a
    /// frontend-minted id) and another plugin's are both somebody else's.
    #[test]
    fn only_the_plugin_that_started_a_turn_may_append_to_it() {
        assert!(owns_turn("ipc:clock:4b1f", "clock"));
        // Ids that share a prefix are not the same plugin.
        assert!(!owns_turn("ipc:clock-work:4b1f", "clock"));
        assert!(!owns_turn("ipc:clock:4b1f", "clock-work"));
        // A window turn is minted by the frontend, never under `ipc:`.
        assert!(!owns_turn("m1700000000000-r7", "clock"));
        // Nothing owns a turn under an empty plugin name, and the separator is
        // what decides — not a prefix glued straight onto the id.
        assert!(!owns_turn("ipc::4b1f", ""));
        assert!(!owns_turn("ipc:clock4b1f", "clock"));
    }

    #[test]
    fn content_text_keeps_a_parts_array_as_json_text() {
        assert_eq!(content_text(&json!("hi")).unwrap(), "hi");
        let parts = json!([{ "type": "text", "text": "hi" }]);
        assert_eq!(content_text(&parts).unwrap(), parts.to_string());
    }
}
