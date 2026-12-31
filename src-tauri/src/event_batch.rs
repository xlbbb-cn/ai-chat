//! Frame- and window-level coalescing for backend → frontend events.
//!
//! Before this module existed, every `events::emit` called Tauri `emit` on its
//! own, and Tauri delivers an event to a webview by evaluating a JS script
//! (`webview.eval` → main-thread `ExecuteScript`). A streaming model emits one
//! SSE delta per token, so one turn alone produced hundreds of script evals a
//! second — and a second background turn doubled that on the same webview,
//! while the frontend's `turnFlush` (55 ms React commit batching) could not
//! touch the transport at all.
//!
//! This module is the queue between `events::emit` and the window. It owns:
//! - concatenation of the four high-frequency token streams by **adjacent
//!   run**: a delta merges only into the current tail entry when the event
//!   name and merge key match (`(turn_id, session_id)` for chat, `(task_id,
//!   session_id)` for sub-agent tasks). Nothing ever merges across another
//!   event, so every entry in the FIFO has the exact relative position of the
//!   first delta that created it — strict FIFO order is never rewritten;
//! - one FIFO queue drained by one flush task into per-window
//!   `app-event-batch` arrays at most once per frame (`FRAME_INTERVAL`);
//! - immediate wake-up on interactive/terminal barrier events so a confirm
//!   prompt, `chat-done` or `chat-retry` never waits out the frame.
//!
//! All Tauri window calls and `plugins::bridge::publish` calls live in
//! `events::flush_event_batch` — `events.rs` stays the single emit funnel
//! (checked by `events::tests::nothing_bypasses_the_emit_funnel`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serde_json::Value;
use tauri::AppHandle;

/// Target frame window: at most one batch per window per ~60 Hz frame.
pub(crate) const FRAME_INTERVAL: Duration = Duration::from_millis(16);

/// One merged string never grows past this; further tokens start a new entry
/// (still delivered in the same batch array).
const MAX_MERGE_BYTES: usize = 64 * 1024;

const MAIN_WINDOW_LABEL: &str = "main";

/// Broadcast names that `src/notify.tsx` also listens to via native Tauri
/// `listen` (the notify window deliberately does not run the batch
/// dispatcher). They are delivered to `main` in the batch envelope and also
/// forwarded once to `notify` by `events::flush_event_batch`.
const NOTIFY_BROADCAST_FORWARD: &[&str] = &[
    crate::events::CONFIRM_CLOSED,
    crate::events::TODO_ASK_CLOSED,
];

/// Interactive gates, terminal/rewind events and navigation actions that must
/// flush immediately instead of waiting out `FRAME_INTERVAL`.
pub(crate) fn is_urgent_event(name: &str) -> bool {
    matches!(
        name,
        crate::events::CHAT_DONE
            | crate::events::CHAT_ERROR
            | crate::events::CHAT_RETRY
            | crate::events::CONFIRM_REQUIRED
            | crate::events::CONFIRM_CLOSED
            | crate::events::TODO_ASK
            | crate::events::TODO_ASK_CLOSED
            | crate::events::TURN_STATE
            | crate::events::TRAY_NEW_CHAT
            | crate::events::TRAY_OPEN_PANEL
            | crate::events::NOTIFY_SHOW
            | crate::events::NOTIFY_OPEN_SESSION
            | crate::events::NOTIFY_TURN_ACTION
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct MergeKey {
    kind: u8,
    primary: String,
    session: Option<String>,
}

#[derive(Debug, Clone)]
struct MergeMeta {
    key: MergeKey,
    field: &'static str,
}

/// One event in the pending FIFO (or already merged text for an adjacent run
/// of token deltas with the same key). `events::flush_event_batch` reads the
/// delivery fields; `merge` stays internal to this module.
pub(crate) struct DrainedEvent {
    pub(crate) name: String,
    pub(crate) payload: Value,
    pub(crate) targets: Vec<String>,
    pub(crate) forward_to_notify: bool,
    merge: Option<MergeMeta>,
}

/// Pure queue + merge policy, separated from `AppHandle` so unit tests cover
/// every ordering rule without a running webview.
#[derive(Default)]
pub(crate) struct Coalescer {
    queue: Vec<DrainedEvent>,
}

impl Coalescer {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    pub(crate) fn push_broadcast(&mut self, name: &str, payload: Value) {
        let forward = NOTIFY_BROADCAST_FORWARD.contains(&name);
        self.push_inner(name, payload, vec![MAIN_WINDOW_LABEL.to_string()], forward);
    }

    pub(crate) fn push_explicit(&mut self, target: &str, name: &str, payload: Value) {
        self.push_inner(name, payload, vec![target.to_string()], false);
    }

    pub(crate) fn drain(&mut self) -> Vec<DrainedEvent> {
        std::mem::take(&mut self.queue)
    }

    fn push_inner(
        &mut self,
        name: &str,
        payload: Value,
        targets: Vec<String>,
        forward: bool,
    ) {
        if let Some(meta) = merge_meta(name, &payload) {
            if let Some(last) = self.queue.last_mut() {
                let same_key = last
                    .merge
                    .as_ref()
                    .is_some_and(|m| m.key == meta.key);
                let can_merge = same_key && {
                    let cur = last
                        .payload
                        .get(meta.field)
                        .and_then(Value::as_str)
                        .map(str::len)
                        .unwrap_or(0);
                    let add = payload
                        .get(meta.field)
                        .and_then(Value::as_str)
                        .map(str::len)
                        .unwrap_or(0);
                    cur.saturating_add(add) <= MAX_MERGE_BYTES
                };
                if can_merge {
                    if let (Some(Value::String(buf)), Some(new_text)) = (
                        last.payload.get_mut(meta.field),
                        payload.get(meta.field).and_then(Value::as_str),
                    ) {
                        buf.push_str(new_text);
                        return;
                    }
                }
            }
        }

        let merge = merge_meta(name, &payload);
        self.queue.push(DrainedEvent {
            name: name.to_string(),
            payload,
            targets,
            forward_to_notify: forward,
            merge,
        });
    }
}

fn ident<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
}

/// Only these four event shapes are mathematically append-equivalent for every
/// consumer. `chat-usage` is additive across rounds in the UI, and `tool-call`
/// progress derives its label/summary from each payload's lines — neither is
/// merged. `agent-mbus-route` is intentionally not here either: its payloads
/// carry `kind` / `route` / `agent_id` semantics owned by its own listener.
fn merge_meta(name: &str, value: &Value) -> Option<MergeMeta> {
    let (kind, primary_field, field) = match name {
        crate::events::CHAT_TOKEN => (1u8, "turn_id", "text"),
        crate::events::CHAT_REASONING_TOKEN => (2, "turn_id", "text"),
        crate::events::AGENT_TASK_TOKEN => (3, "task_id", "token"),
        crate::events::AGENT_TASK_REASONING => (4, "task_id", "token"),
        _ => return None,
    };
    let obj = value.as_object()?;
    let primary = obj
        .get(primary_field)?
        .as_str()
        .filter(|s| !s.is_empty())?;
    obj.get(field)?.as_str()?;
    let session_id = ident(value, "session_id").map(str::to_owned);
    Some(MergeMeta {
        key: MergeKey {
            kind,
            primary: primary.to_string(),
            session: session_id,
        },
        field,
    })
}

// ─── Process-wide scheduler ─────────────────────────────────────────────────

struct Shared {
    coalescer: Mutex<Coalescer>,
    wake: tokio::sync::Notify,
    urgent_wake: tokio::sync::Notify,
    urgent_flag: AtomicBool,
    started: AtomicBool,
}

fn shared() -> &'static Shared {
    static SHARED: OnceLock<Shared> = OnceLock::new();
    SHARED.get_or_init(|| Shared {
        coalescer: Mutex::new(Coalescer::new()),
        wake: tokio::sync::Notify::new(),
        urgent_wake: tokio::sync::Notify::new(),
        urgent_flag: AtomicBool::new(false),
        started: AtomicBool::new(false),
    })
}

fn ensure_task(app: &AppHandle) {
    if shared().started.load(Ordering::Acquire) {
        return;
    }
    if !shared().started.swap(true, Ordering::AcqRel) {
        let app = app.clone();
        tauri::async_runtime::spawn(flush_loop(app));
    }
}

/// Called from `lib.rs` `setup` so the drain task exists before the webview
/// boots. Also called lazily by `push_*` in case anything emits earlier.
pub(crate) fn start(app: &AppHandle) {
    ensure_task(app);
}

pub(crate) fn push_broadcast(app: &AppHandle, name: &str, payload: Value) {
    let urgent = is_urgent_event(name);
    {
        let mut guard = crate::util::lock_recover(&shared().coalescer);
        guard.push_broadcast(name, payload);
    }
    if urgent {
        shared().urgent_flag.store(true, Ordering::Release);
        shared().urgent_wake.notify_one();
    }
    shared().wake.notify_one();
    ensure_task(app);
}

pub(crate) fn push_explicit(app: &AppHandle, target: &str, name: &str, payload: Value) {
    {
        let mut guard = crate::util::lock_recover(&shared().coalescer);
        guard.push_explicit(target, name, payload);
    }
    shared().urgent_flag.store(true, Ordering::Release);
    shared().urgent_wake.notify_one();
    shared().wake.notify_one();
    ensure_task(app);
}

async fn wait_urgent() {
    loop {
        if shared().urgent_flag.swap(false, Ordering::AcqRel) {
            break;
        }
        shared().urgent_wake.notified().await;
    }
}

async fn flush_loop(app: AppHandle) {
    loop {
        // Park while nothing is queued. `notify_one` keeps a permit when no
        // future is waiting yet, so a push between the check and `await`
        // cannot be missed.
        loop {
            let has_pending = {
                !crate::util::lock_recover(&shared().coalescer).is_empty()
            };
            if has_pending {
                break;
            }
            shared().wake.notified().await;
        }

        tokio::select! {
            _ = tokio::time::sleep(FRAME_INTERVAL) => {}
            _ = wait_urgent() => {}
        }

        let drained = {
            let mut guard = crate::util::lock_recover(&shared().coalescer);
            guard.drain()
        };
        if !drained.is_empty() {
            crate::events::flush_event_batch(&app, drained);
        }
    }
}

// ─── Tests ──────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn field_strings(items: &[DrainedEvent], name: &str, field: &str) -> Vec<String> {
        items
            .iter()
            .filter(|e| e.name == name)
            .filter_map(|e| e.payload.get(field).and_then(Value::as_str))
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn adjacent_chat_tokens_concat_for_same_turn_and_session() {
        let mut c = Coalescer::new();
        c.push_broadcast(
            crate::events::CHAT_TOKEN,
            json!({ "turn_id": "t1", "session_id": "s1", "text": "Hello" }),
        );
        c.push_broadcast(
            crate::events::CHAT_TOKEN,
            json!({ "turn_id": "t1", "session_id": "s1", "text": " world" }),
        );
        c.push_broadcast(
            crate::events::CHAT_TOKEN,
            json!({ "turn_id": "t1", "session_id": "s1", "text": "!" }),
        );
        let out = c.drain();
        assert_eq!(out.len(), 1);
        assert_eq!(
            field_strings(&out, crate::events::CHAT_TOKEN, "text"),
            vec!["Hello world!"]
        );
        assert_eq!(out[0].targets, vec!["main".to_string()]);
    }

    #[test]
    fn tokens_never_cross_turn_session_or_event_boundaries_including_none() {
        let mut c = Coalescer::new();
        for (turn, sess, text) in [
            ("t1", Some("s1"), "a"),
            ("t2", Some("s2"), "b"),
            ("t1", Some("s1"), "c"),
            ("t1", None, "d"),
            ("t1", Some("s1"), "e"),
        ] {
            let mut v = json!({ "turn_id": turn, "text": text });
            if let Some(s) = sess {
                v["session_id"] = json!(s);
            }
            c.push_broadcast(crate::events::CHAT_TOKEN, v);
        }
        // Identity-less internal requests (turn_id omitted / null) never merge.
        c.push_broadcast(crate::events::CHAT_TOKEN, json!({ "text": "x" }));
        c.push_broadcast(crate::events::CHAT_TOKEN, json!({ "text": "y" }));

        let out = c.drain();
        assert_eq!(
            field_strings(&out, crate::events::CHAT_TOKEN, "text"),
            vec!["a", "b", "c", "d", "e", "x", "y"]
        );
    }

    #[test]
    fn interleaved_streams_keep_exact_fifo_order_never_reordered() {
        let mut c = Coalescer::new();
        // r1 and r2 are adjacent reasoning deltas and merge; token "a" and "b"
        // are separated by reasoning and stay in their exact FIFO slots.
        c.push_broadcast(crate::events::CHAT_TOKEN, json!({ "turn_id": "t1", "session_id": "s1", "text": "a" }));
        c.push_broadcast(crate::events::CHAT_REASONING_TOKEN, json!({ "turn_id": "t1", "session_id": "s1", "text": "r1" }));
        c.push_broadcast(crate::events::CHAT_REASONING_TOKEN, json!({ "turn_id": "t1", "session_id": "s1", "text": "r2" }));
        c.push_broadcast(crate::events::CHAT_TOKEN, json!({ "turn_id": "t1", "session_id": "s1", "text": "b" }));

        let out = c.drain();
        assert_eq!(out.len(), 3);
        assert_eq!(out[0].name, crate::events::CHAT_TOKEN);
        assert_eq!(out[0].payload["text"], "a");
        assert_eq!(out[1].name, crate::events::CHAT_REASONING_TOKEN);
        assert_eq!(out[1].payload["text"], "r1r2");
        assert_eq!(out[2].name, crate::events::CHAT_TOKEN);
        assert_eq!(out[2].payload["text"], "b");
    }

    #[test]
    fn non_adjacent_tokens_stay_in_fifo_slots_and_tool_call_breaks_runs() {
        let mut c = Coalescer::new();
        c.push_broadcast(crate::events::CHAT_TOKEN, json!({ "turn_id": "t1", "session_id": "s1", "text": "before" }));
        c.push_broadcast(crate::events::CHAT_TOKEN, json!({ "turn_id": "t2", "session_id": "s2", "text": "other1" }));
        c.push_broadcast(crate::events::TOOL_CALL, json!({ "session_id": "s1", "text": "*run_shell*" }));
        c.push_broadcast(crate::events::CHAT_TOKEN, json!({ "turn_id": "t1", "session_id": "s1", "text": "after" }));
        c.push_broadcast(crate::events::CHAT_TOKEN, json!({ "turn_id": "t2", "session_id": "s2", "text": "other2" }));

        let out = c.drain();
        assert_eq!(out.len(), 5);
        assert_eq!(
            field_strings(&out, crate::events::CHAT_TOKEN, "text"),
            vec!["before", "other1", "after", "other2"]
        );
        assert_eq!(out[2].name, crate::events::TOOL_CALL);
    }

    #[test]
    fn retry_and_done_are_urgent_and_break_merging_before_and_after() {
        let mut c = Coalescer::new();
        assert!(is_urgent_event(crate::events::CHAT_RETRY));
        assert!(is_urgent_event(crate::events::CHAT_DONE));
        assert!(is_urgent_event(crate::events::CONFIRM_REQUIRED));
        assert!(!is_urgent_event(crate::events::CHAT_TOKEN));

        c.push_broadcast(crate::events::CHAT_TOKEN, json!({ "turn_id": "t1", "session_id": "s1", "text": "old" }));
        c.push_broadcast(crate::events::CHAT_RETRY, json!({ "turn_id": "t1", "session_id": "s1", "content": "", "reasoning": "" }));
        c.push_broadcast(crate::events::CHAT_TOKEN, json!({ "turn_id": "t1", "session_id": "s1", "text": "new" }));

        let out = c.drain();
        assert_eq!(out.len(), 3);
        assert_eq!(
            field_strings(&out, crate::events::CHAT_TOKEN, "text"),
            vec!["old", "new"]
        );
        assert_eq!(out[1].name, crate::events::CHAT_RETRY);
    }

    #[test]
    fn non_additive_events_are_never_merged_even_adjacent() {
        let mut c = Coalescer::new();
        let u = json!({ "prompt_tokens": 1, "completion_tokens": 2, "total_tokens": 3, "session_id": "s1" });
        c.push_broadcast(crate::events::CHAT_USAGE, u.clone());
        c.push_broadcast(crate::events::CHAT_USAGE, u);
        c.push_broadcast(crate::events::TOOL_CALL, json!({ "session_id": "s1", "phase": "progress", "text": "*a*\n" }));
        c.push_broadcast(crate::events::TOOL_CALL, json!({ "session_id": "s1", "phase": "progress", "text": "*b*\n" }));
        c.push_broadcast(crate::events::AGENT_MBUS_ROUTE, json!({ "session_id": "s1", "route": "thread:a", "agent_id": "a", "kind": "token", "token": "x" }));
        c.push_broadcast(crate::events::AGENT_MBUS_ROUTE, json!({ "session_id": "s1", "route": "thread:a", "agent_id": "a", "kind": "token", "token": "y" }));

        let out = c.drain();
        assert_eq!(out.len(), 6);
        assert_eq!(out[0].payload["prompt_tokens"], 1);
        assert_eq!(out[2].payload["text"], "*a*\n");
        assert_eq!(out[4].payload["token"], "x");
        assert_eq!(out[5].payload["token"], "y");
    }

    #[test]
    fn agent_task_tokens_concat_token_field_but_only_when_token_is_a_string() {
        let mut c = Coalescer::new();
        c.push_broadcast(crate::events::AGENT_TASK_TOKEN, json!({ "task_id": "a1", "session_id": "s1", "token": "hi" }));
        c.push_broadcast(crate::events::AGENT_TASK_TOKEN, json!({ "task_id": "a1", "session_id": "s1", "token": "!" }));
        c.push_broadcast(crate::events::AGENT_TASK_REASONING, json!({ "task_id": "a1", "session_id": "s1", "token": "r1" }));
        c.push_broadcast(crate::events::AGENT_TASK_REASONING, json!({ "task_id": "a1", "session_id": "s1", "token": "r2" }));
        // Wrong shape (no `token` string): pass through unmerged, FIFO intact.
        c.push_broadcast(crate::events::AGENT_TASK_REASONING, json!({ "task_id": "a1", "text": "alt1" }));
        c.push_broadcast(crate::events::AGENT_TASK_REASONING, json!({ "task_id": "a1", "text": "alt2" }));

        let out = c.drain();
        assert_eq!(out.len(), 4);
        assert_eq!(out[0].payload["token"], "hi!");
        assert_eq!(out[1].payload["token"], "r1r2");
        assert_eq!(out[2].payload["text"], "alt1");
        assert_eq!(out[3].payload["text"], "alt2");
    }

    #[test]
    fn merged_entry_splits_at_byte_cap_without_losing_text() {
        let mut c = Coalescer::new();
        let a = "a".repeat(MAX_MERGE_BYTES - 10);
        let b = "b".repeat(20);
        c.push_broadcast(crate::events::CHAT_TOKEN, json!({ "turn_id": "t1", "text": a }));
        c.push_broadcast(crate::events::CHAT_TOKEN, json!({ "turn_id": "t1", "text": b }));
        c.push_broadcast(crate::events::CHAT_TOKEN, json!({ "turn_id": "t1", "text": "!" }));
        let out = c.drain();
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].payload["text"].as_str().unwrap().len(), MAX_MERGE_BYTES - 10);
        assert_eq!(out[1].payload["text"], format!("{}!", b));
    }

    #[test]
    fn routing_and_notify_forward_flags_match_window_listeners() {
        let mut c = Coalescer::new();
        c.push_broadcast(crate::events::CONFIRM_CLOSED, json!({}));
        c.push_broadcast(crate::events::TODO_ASK_CLOSED, json!({}));
        c.push_broadcast(crate::events::CHAT_DONE, json!({ "turn_id": "t1" }));
        c.push_explicit("main", crate::events::NOTIFY_OPEN_SESSION, json!({ "session_id": "s1" }));

        let out = c.drain();
        assert_eq!(out.len(), 4);
        assert!(out[0].forward_to_notify);
        assert!(out[1].forward_to_notify);
        assert!(!out[2].forward_to_notify);
        assert_eq!(out[3].targets, vec!["main".to_string()]);
        assert!(!out[3].forward_to_notify);
        // Non-main explicit target routes only to that label.
        c.push_explicit("other-window", "test-event", json!({}));
        let out = c.drain();
        assert_eq!(out[0].targets, vec!["other-window".to_string()]);
    }

    #[test]
    fn after_drain_new_tokens_start_fresh_merge_entry() {
        let mut c = Coalescer::new();
        c.push_broadcast(crate::events::CHAT_TOKEN, json!({ "turn_id": "t1", "text": "a" }));
        assert!(!c.is_empty());
        let first = c.drain();
        assert!(c.is_empty());
        c.push_broadcast(crate::events::CHAT_TOKEN, json!({ "turn_id": "t1", "text": "b" }));
        let second = c.drain();
        assert_eq!(
            field_strings(&first, crate::events::CHAT_TOKEN, "text"),
            vec!["a"]
        );
        assert_eq!(
            field_strings(&second, crate::events::CHAT_TOKEN, "text"),
            vec!["b"]
        );
    }
}
