//! The plugin message bus (PMB).
//!
//! This is the middle hop of `LLM -> tool -> bus -> plugin instance x N`. It
//! owns the three things a fan-out channel needs and nothing else:
//!
//! * **Correlation** — one `request` gets one `reply`. A request id is minted
//!   here and the waiting task holds a `oneshot::Receiver`; the instance reader
//!   task resolves it when the line arrives (`complete`). A caller that gave up
//!   (`expire`) removes the entry, so a late reply is logged instead of waking
//!   nobody.
//! * **Topics** — `a/b/c` with MQTT-style `+` (one level) and `#` (the rest,
//!   terminal). Same semantics as the mission bus (`agents/mbus.rs`), because
//!   two different wildcard grammars in one app would be a trap.
//! * **Audit** — a bounded ring of records (`request` / `reply` / `event` /
//!   `timeout` / `rejected`) the UI can show and `plugin logs` can print. The
//!   bus never persists: a plugin's own state lives in its process.
//!
//! Deliberately synchronous (a `std::sync::Mutex` held only for hashmap /
//! ring edits, never across an `await`): every method is called from a reader
//! task that must not block the executor, and none of them do work that could
//! park.

use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use tokio::sync::oneshot;

/// How many requests may be outstanding across every plugin at once.
pub const MAX_PENDING_REQUESTS: usize = 256;
/// Audit ring size (oldest record dropped first).
pub const MAX_BUS_RECORDS: usize = 200;

/// One bus message class, as shown in the audit ring / the UI panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum BusKind {
    /// A tool call asked an instance something.
    Request,
    /// The instance answered.
    Reply,
    /// A fire-and-forget publish that reached at least one instance.
    Event,
    /// The caller stopped waiting before a reply arrived.
    Timeout,
    /// The bus refused the message (no instance, dead plugin, cap hit…).
    Rejected,
}

/// One line of the bus audit ring.
#[derive(Debug, Clone, Serialize)]
pub struct BusRecord {
    pub seq: u64,
    pub ts_ms: u64,
    pub kind: BusKind,
    pub plugin: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instance: Option<String>,
    pub topic: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ok: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub recipients: Vec<String>,
    pub detail: String,
}

/// What an instance sent back for one request.
#[derive(Debug, Clone)]
pub struct Reply {
    pub ok: bool,
    pub result: Value,
    pub error: Option<String>,
}

impl Reply {
    /// The text handed back to the model. A string result passes through
    /// unchanged (the common case: a plugin formats its own answer); anything
    /// else is rendered as pretty JSON so the model can read the structure.
    pub fn text(&self) -> String {
        if !self.ok {
            return format!(
                "Plugin error: {}",
                self.error
                    .clone()
                    .filter(|value| !value.trim().is_empty())
                    .unwrap_or_else(|| "the instance reported a failure".to_string())
            );
        }
        match &self.result {
            Value::String(text) => text.clone(),
            Value::Null => "OK".to_string(),
            other => serde_json::to_string_pretty(other).unwrap_or_else(|_| other.to_string()),
        }
    }
}

/// A request that is waiting for its reply.
pub struct PendingRequest {
    pub id: String,
    pub topic: String,
    pub rx: oneshot::Receiver<Reply>,
}

/// Expires a pending request when it goes out of scope unanswered.
///
/// `complete` and `expire` cover the paths that run to the end. This covers the
/// one that does not: the caller's future being dropped — a cancelled turn, a
/// torn-down task, a panic at an `await` point — or the reply channel closing
/// without a reply. Without it such a request keeps one of
/// `MAX_PENDING_REQUESTS` slots until the process exits, and enough of them
/// leave the bus permanently saturated: every plugin tool call would then
/// answer "bus saturated" until the app restarts.
///
/// Dropping the guard for an id the bus already resolved is a no-op, so the
/// normal paths are unaffected.
pub struct PendingGuard<'a> {
    bus: &'a PluginBus,
    id: String,
}

impl Drop for PendingGuard<'_> {
    fn drop(&mut self) {
        self.bus.expire(&self.id);
    }
}

struct PendingEntry {
    tx: oneshot::Sender<Reply>,
    plugin: String,
    instance: Option<String>,
    topic: String,
    tool: String,
    started: std::time::Instant,
}

struct BusInner {
    pending: HashMap<String, PendingEntry>,
    records: VecDeque<BusRecord>,
}

/// The in-process message bus shared by every plugin instance of the app.
pub struct PluginBus {
    seq: AtomicU64,
    inner: Mutex<BusInner>,
}

impl Default for PluginBus {
    fn default() -> Self {
        Self::new()
    }
}

impl PluginBus {
    pub fn new() -> Self {
        Self {
            seq: AtomicU64::new(1),
            inner: Mutex::new(BusInner {
                pending: HashMap::new(),
                records: VecDeque::with_capacity(MAX_BUS_RECORDS),
            }),
        }
    }

    fn next_seq(&self) -> u64 {
        self.seq.fetch_add(1, Ordering::SeqCst)
    }

    /// Mint a request id and register the reply slot.
    ///
    /// Returns `None` when the pending table is full — the caller answers the
    /// model with "bus saturated" instead of queueing unbounded work.
    pub fn begin(&self, plugin: &str, instance: &str, topic: &str, tool: &str) -> Option<PendingRequest> {
        let (tx, rx) = oneshot::channel();
        let id = format!("p{}", self.next_seq());
        let mut inner = crate::util::lock_recover(&self.inner);
        if inner.pending.len() >= MAX_PENDING_REQUESTS {
            return None;
        }
        inner.pending.insert(
            id.clone(),
            PendingEntry {
                tx,
                plugin: plugin.to_string(),
                instance: Some(instance.to_string()),
                topic: topic.to_string(),
                tool: tool.to_string(),
                started: std::time::Instant::now(),
            },
        );
        let record = BusRecord {
            seq: self.next_seq(),
            ts_ms: crate::util::now_ms_u64(),
            kind: BusKind::Request,
            plugin: plugin.to_string(),
            instance: Some(instance.to_string()),
            topic: topic.to_string(),
            tool: Some(tool.to_string()),
            ok: None,
            duration_ms: None,
            recipients: vec![],
            detail: format!("request {id}"),
        };
        self.push_record_locked(&mut inner, record);
        Some(PendingRequest {
            id,
            topic: topic.to_string(),
            rx,
        })
    }

    /// A scope guard that expires `request` if its reply never arrives.
    pub fn guard<'a>(&'a self, request: &PendingRequest) -> PendingGuard<'a> {
        PendingGuard {
            bus: self,
            id: request.id.clone(),
        }
    }

    /// Resolve a pending request. Returns the audit record to emit, or `None`
    /// when the id is unknown (a reply that arrived after the caller gave up).
    pub fn complete(&self, id: &str, reply: Reply) -> Option<BusRecord> {
        let entry = {
            let mut inner = crate::util::lock_recover(&self.inner);
            inner.pending.remove(id)
        }?;
        let duration_ms = entry.started.elapsed().as_millis() as u64;
        let ok = reply.ok;
        let tx = entry.tx;
        let _ = tx.send(reply);
        let mut inner = crate::util::lock_recover(&self.inner);
        let record = BusRecord {
            seq: self.next_seq(),
            ts_ms: crate::util::now_ms_u64(),
            kind: BusKind::Reply,
            plugin: entry.plugin,
            instance: entry.instance,
            topic: entry.topic,
            tool: Some(entry.tool),
            ok: Some(ok),
            duration_ms: Some(duration_ms),
            recipients: vec![],
            detail: format!("reply {id}"),
        };
        self.push_record_locked(&mut inner, record.clone());
        Some(record)
    }

    /// Drop a pending request because the caller timed out. A late reply for
    /// this id is discarded by [`PluginBus::complete`] returning `None`.
    pub fn expire(&self, id: &str) -> Option<BusRecord> {
        let entry = {
            let mut inner = crate::util::lock_recover(&self.inner);
            inner.pending.remove(id)
        }?;
        let duration_ms = entry.started.elapsed().as_millis() as u64;
        let mut inner = crate::util::lock_recover(&self.inner);
        let record = BusRecord {
            seq: self.next_seq(),
            ts_ms: crate::util::now_ms_u64(),
            kind: BusKind::Timeout,
            plugin: entry.plugin,
            instance: entry.instance,
            topic: entry.topic,
            tool: Some(entry.tool),
            ok: Some(false),
            duration_ms: Some(duration_ms),
            recipients: vec![],
            detail: format!("no reply for {id} within {duration_ms} ms"),
        };
        self.push_record_locked(&mut inner, record.clone());
        Some(record)
    }

    /// Record a fan-out publish.
    pub fn record_event(
        &self,
        plugin: &str,
        topic: &str,
        recipients: &[String],
        detail: String,
    ) -> BusRecord {
        let record = BusRecord {
            seq: self.next_seq(),
            ts_ms: crate::util::now_ms_u64(),
            kind: BusKind::Event,
            plugin: plugin.to_string(),
            instance: None,
            topic: topic.to_string(),
            tool: None,
            ok: Some(!recipients.is_empty()),
            duration_ms: None,
            recipients: recipients.to_vec(),
            detail,
        };
        let mut inner = crate::util::lock_recover(&self.inner);
        self.push_record_locked(&mut inner, record.clone());
        record
    }

    /// Record a message the bus refused to route.
    pub fn record_rejected(&self, plugin: &str, topic: &str, detail: String) -> BusRecord {
        let record = BusRecord {
            seq: self.next_seq(),
            ts_ms: crate::util::now_ms_u64(),
            kind: BusKind::Rejected,
            plugin: plugin.to_string(),
            instance: None,
            topic: topic.to_string(),
            tool: None,
            ok: Some(false),
            duration_ms: None,
            recipients: vec![],
            detail,
        };
        let mut inner = crate::util::lock_recover(&self.inner);
        self.push_record_locked(&mut inner, record.clone());
        record
    }

    fn push_record_locked(&self, inner: &mut BusInner, record: BusRecord) {
        if inner.records.len() >= MAX_BUS_RECORDS {
            inner.records.pop_front();
        }
        inner.records.push_back(record);
    }

    /// Newest-last slice of the audit ring (`limit` = 0 → everything).
    pub fn records(&self, limit: usize) -> Vec<BusRecord> {
        let inner = crate::util::lock_recover(&self.inner);
        let all: Vec<BusRecord> = inner.records.iter().cloned().collect();
        if limit == 0 || limit >= all.len() {
            return all;
        }
        all[all.len() - limit..].to_vec()
    }

    pub fn pending_len(&self) -> usize {
        crate::util::lock_recover(&self.inner).pending.len()
    }
}

/// Normalise a topic: lowercase, `/`-separated, `[A-Za-z0-9._-]` per level.
///
/// The shape — levels, wildcard placement, length — is the grammar both in-app
/// buses share and comes from `crate::topic`. What stays here is this bus's
/// character policy: a plugin topic is an identifier, not model prose, so a
/// space or a stray punctuation mark is a mistake worth naming. `allow_wildcards`
/// is on for subscriptions (`+` / `#` levels) and off for a published topic —
/// publishing *to* a wildcard would fan out to an arbitrary set of peers, which
/// is what `publish` already does explicitly.
pub fn normalize_topic(raw: &str, allow_wildcards: bool) -> Result<String, String> {
    let levels = crate::topic::levels(raw, allow_wildcards)?;
    for level in &levels {
        if level == "+" || level == "#" {
            continue;
        }
        if !level
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
        {
            return Err(format!(
                "Topic level '{level}' may only use letters, digits, '.', '_' and '-'."
            ));
        }
    }
    Ok(levels.join("/"))
}
