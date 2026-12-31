//! Backend → frontend event contract.
//!
//! Every name and payload shape the webview listens to lives here instead of at
//! the emit call site. `src/api.ts` (`listen`) and `src/types.ts` are the other
//! half of the contract: a field renamed here must be renamed there too.
//!
//! Payloads are structs wherever the shape is fixed. A few events still carry
//! an ad-hoc `serde_json::Value` because their body is assembled incrementally
//! (`chat-usage` cache fields, `agent-task-tool` optional details) or nests a
//! domain type (`todo-state`, `risk-assessment`, `syntax-error`,
//! `agent-selection`, planner/mbus events). Those keep using `json!` at the
//! call site, but their names still come from this module so a typo cannot
//! silently split an event into two.
//!
//! Window delivery (`app.emit_to`) stays in this file so this remains the only
//! emit funnel (checked by `nothing_bypasses_the_emit_funnel`); the queue and
//! per-frame coalescing live in `crate::event_batch` (which calls no Tauri emit
//! APIs). Every merged item still goes to `plugins::bridge` exactly once on
//! flush. `bridge` may not call back in here for anything but the name
//! constants, or an event would echo forever.

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

/// The single Tauri event carrying one frame's events for `main` as an ordered
/// `Vec<BatchItem>`. `src/api/events.ts` (`listen`) is its only subscriber.
pub const APP_EVENT_BATCH: &str = "app-event-batch";

/// One item inside an [`APP_EVENT_BATCH`] array: the original contract name
/// and payload shape, so consumers keep their existing `listen(name, cb)` API.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchItem {
    pub name: String,
    pub payload: serde_json::Value,
}

/// The one way the backend speaks to the main webview.
///
/// Every broadcast goes through here: payloads are serialized once and
/// queued in `event_batch`, which merges adjacent token deltas of the same
/// stream and packs a frame of events into one [`APP_EVENT_BATCH`] per window.
/// Interactive/terminal barrier events wake the flush immediately. On flush
/// `plugins::bridge::publish` receives each (merged) item once, so plugin
/// `ipc.events` subscribers still see the original event names and fields at
/// the merged rate. The `notify` window only keeps native listeners for
/// `confirm-closed` / `todo-ask-closed`, which are forwarded directly on flush.
pub fn emit<S: Serialize + Clone>(app: &AppHandle, name: &str, payload: S) {
    match serde_json::to_value(&payload) {
        Ok(value) => crate::event_batch::push_broadcast(app, name, value),
        Err(_) => {
            // Still use the batch envelope so main's dispatcher sees a
            // well-formed array rather than an unhandled raw event name.
            let fallback = [BatchItem {
                name: name.to_string(),
                payload: serde_json::Value::Null,
            }];
            let _ = app.emit_to("main", APP_EVENT_BATCH, &fallback);
        }
    }
}

/// [`emit`] for a specific window label: `notify` keeps native Tauri delivery
/// (three low-frequency listeners on `notify.tsx`), any other target (e.g.
/// `main` from the macOS status menu) goes through the frame batch scheduler.
pub fn emit_to<S: Serialize + Clone>(app: &AppHandle, target: &str, name: &str, payload: S) {
    match serde_json::to_value(&payload) {
        Ok(value) if target == crate::notify::NOTIFY_WINDOW => {
            let _ = app.emit_to(target, name, &value);
            crate::plugins::bridge::publish(app, name, &value);
        }
        Ok(value) => crate::event_batch::push_explicit(app, target, name, value),
        Err(_) if target == crate::notify::NOTIFY_WINDOW => {
            let _ = app.emit_to(target, name, payload);
        }
        Err(_) => {
            let fallback = [BatchItem {
                name: name.to_string(),
                payload: serde_json::Value::Null,
            }];
            let _ = app.emit_to(target, APP_EVENT_BATCH, &fallback);
        }
    }
}

/// Called only from `event_batch`'s single flush task after it drains the FIFO,
/// so window batches and bridge publishes are emitted in strict FIFO order and
/// `publish` is called once per merged item (never once per window copy).
pub(crate) fn flush_event_batch(
    app: &AppHandle,
    drained: Vec<crate::event_batch::DrainedEvent>,
) {
    let mut per_window: Vec<(String, Vec<BatchItem>)> = Vec::new();
    for item in drained {
        if item.forward_to_notify {
            let _ = app.emit_to(crate::notify::NOTIFY_WINDOW, &item.name, &item.payload);
        }
        crate::plugins::bridge::publish(app, &item.name, &item.payload);
        for target in item.targets {
            let entry = BatchItem {
                name: item.name.clone(),
                payload: item.payload.clone(),
            };
            if let Some((_, batch)) = per_window.iter_mut().find(|(label, _)| label == &target) {
                batch.push(entry);
            } else {
                per_window.push((target, vec![entry]));
            }
        }
    }
    for (target, batch) in &per_window {
        if !batch.is_empty() {
            let _ = app.emit_to(target, APP_EVENT_BATCH, batch);
        }
    }
}

// ─── Chat / turn ─────────────────────────────────────────────────────────────

pub const CHAT_TOKEN: &str = "chat-token";
pub const CHAT_REASONING_TOKEN: &str = "chat-reasoning-token";
pub const CHAT_DONE: &str = "chat-done";
pub const CHAT_ERROR: &str = "chat-error";
pub const CHAT_RETRY: &str = "chat-retry";
pub const CHAT_USAGE: &str = "chat-usage";
pub const CHAT_NOTICE: &str = "chat-notice";
pub const CHAT_INJECTED: &str = "chat-injected";
/// A session's turn started or finished — drives the History panel's running
/// badge without polling. `running: false` is emitted after the turn's
/// cleanup, so a badge never outlives the work it marks.
pub const TURN_STATE: &str = "turn-state";
/// The stored history of a session changed from *outside* the window — right
/// now, a write through the plugin IPC bridge (`chat.new`, `chat.append`).
/// Payload: `{session_id, kind, job?, row_id?, role?}` with `kind` one of
/// `created` / `append` / `delete`.
///
/// The window is the only writer in the normal path and refreshes itself, so
/// this event exists for the other writer: the History list and the open
/// conversation reload without the user closing and reopening them.
pub const HISTORY_CHANGED: &str = "history-changed";
pub const TOOL_CALL: &str = "tool-call";
pub const SKILL_LOADED: &str = "skill-loaded";
pub const CONFIRM_REQUIRED: &str = "confirm-required";
/// The approval wait is over — answered (possibly in another window), timed
/// out, or cancelled with the turn. The gate closes on it, so a card can never
/// outlive the slot that backs it.
pub const CONFIRM_CLOSED: &str = "confirm-closed";
pub const RISK_ASSESSMENT: &str = "risk-assessment";
pub const SYNTAX_ERROR: &str = "syntax-error";

// ─── Status bar (macOS menu bar item) ───────────────────────────────────────

/// The menu bar rabbit's right click asked for a new conversation. Payload:
/// none (`null`). The webview runs the same path as its New chat button — a
/// running foreground turn is handed off to its driver, then the view resets.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub const TRAY_NEW_CHAT: &str = "tray-new-chat";
/// The menu bar menu's *Settings…* row: the backend already brought the window
/// forward; the webview opens the sidebar panel named in the payload.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub const TRAY_OPEN_PANEL: &str = "tray-open-panel";

/// Payload of [`TRAY_OPEN_PANEL`]: the sidebar panel to open (`settings`,
/// `history`, …) — the same names `plugin-ui`'s `open_panel` verb takes.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub struct TrayOpenPanel {
    pub panel: String,
}

// ─── Plugins ─────────────────────────────────────────────────────────────────

/// One plugin instance changed state (`starting` / `ready` / `failed` /
/// `stopped`). Payload: `{plugin_id, instance, state, pid}`.
pub const PLUGIN_STATE: &str = "plugin-state";
/// One message crossed the plugin bus (request / reply / event / timeout /
/// rejected). Payload is `plugins::bus::BusRecord`.
///
/// Only emitted when the host has no async runtime to batch on; the live path
/// is [`PLUGIN_BUS_BATCH`], which carries many records per event.
pub const PLUGIN_BUS: &str = "plugin-bus";
/// The records that crossed the plugin bus since the last flush, newest last.
/// Payload: `Vec<plugins::bus::BusRecord>` — one event per window instead of
/// one per message, because each emit is a serialization plus a JS eval on
/// every webview and the bus would otherwise be paced by the webview.
pub const PLUGIN_BUS_BATCH: &str = "plugin-bus-batch";
/// One line for a plugin's own log ring. Payload:
/// `{plugin_id, ts_ms, level, message}`.
pub const PLUGIN_LOG: &str = "plugin-log";
/// One call through the plugin IPC bridge (`ipc/call` → `ipc/reply`), allowed
/// or refused. Payload is `plugins::bridge::IpcRecord`.
pub const PLUGIN_IPC: &str = "plugin-ipc";
/// One streamed content delta of the user's own chat turn.
#[derive(Debug, Clone, Serialize)]
pub struct ChatToken {
    /// Absent for internal requests that are not a user chat turn.
    pub turn_id: Option<String>,
    /// The session the turn belongs to, so a subscriber that watches several
    /// chats (`ipc.events: ["chat-token"]`) can tell them apart. `None` only
    /// for a request that is not a chat turn at all (summary, planner).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    pub text: String,
}

/// The turn finished (final answer, or an early stop that still closes it).
#[derive(Debug, Clone, Serialize)]
pub struct ChatTurn {
    pub turn_id: String,
    /// See [`ChatToken::session_id`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
}

/// The turn failed terminally.
#[derive(Debug, Clone, Serialize)]
pub struct ChatError {
    pub turn_id: Option<String>,
    /// See [`ChatToken::session_id`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    pub error: String,
}

/// A streamed attempt failed and is about to be retried. The UI rewinds the
/// partial text it already received to `content` / `reasoning`.
#[derive(Debug, Clone, Serialize)]
pub struct ChatRetry {
    pub turn_id: Option<String>,
    /// See [`ChatToken::session_id`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    pub content: String,
    pub reasoning: String,
}

/// Token accounting of one request (`chat-usage`).
///
/// `max_tokens` and `session_id` are always serialised (possibly `null`) to
/// match the historical shape; the cache fields are only present when the
/// provider actually reported a cache dialect.
#[derive(Debug, Clone, Serialize)]
pub struct ChatUsage {
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub total_tokens: u32,
    pub max_tokens: Option<u32>,
    pub usage_ratio: f64,
    pub session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cached_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hit_ratio: Option<f64>,
    /// Thinking phase of this request: the time to the first *answer* token
    /// when the model streamed reasoning first (see
    /// [`crate::llm_client::StreamMeter`]). Absent for a request that never
    /// reasoned, so "did not think" stays distinguishable from "thought for
    /// 0 ms". The webview sums it over the turn and stores the total in the
    /// assistant row's `usage_meta`, which is what lets a restored
    /// conversation show the same thinking time the live card showed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning_ms: Option<u32>,
}

/// A turn-guard notice shown as a warning in the transcript.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind")]
pub enum ChatNotice {
    /// `tool_failure_limit` reached: the tool is disabled for this session.
    #[serde(rename = "tool_disabled")]
    ToolDisabled {
        session_id: String,
        tool: String,
        failures: u32,
        limit: u32,
    },
    /// The round / tool-call budget is spent: the model answers with what it has.
    #[serde(rename = "budget_exhausted")]
    BudgetExhausted {
        session_id: String,
        reason: String,
        rounds: u32,
        tool_calls: u32,
    },
    /// The user pressed Stop and chose "summarize, then stop": this turn stops
    /// calling tools and answers with the state of its plan. Informational —
    /// the turn is still running and nothing was rejected.
    #[serde(rename = "stop_summary")]
    StopSummary { session_id: String },
}

/// One item delivered into a running turn (mid-turn injection or a background
/// task result).
#[derive(Debug, Clone, Serialize)]
pub struct ChatInjectedItem {
    pub id: String,
    pub text: String,
    pub created_at_ms: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ChatInjected {
    pub session_id: String,
    pub items: Vec<ChatInjectedItem>,
}

/// Payload of [`TURN_STATE`]: one session's turn started (`running: true`)
/// or settled (`running: false`).
#[derive(Debug, Clone, Serialize)]
pub struct TurnState {
    pub session_id: String,
    /// The id the frontend minted for the turn (same as `chat-*` payloads).
    pub turn_id: String,
    pub running: bool,
    pub started_at_ms: i64,
    pub model: String,
    /// Thinking depth the turn runs with (frozen with its config); absent =
    /// the provider default. Lets the toolbar show what a background turn
    /// really uses, and restore it when the conversation comes back into front.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<String>,
}

/// One tool-progress line. `call_id` / `phase` / `ok` are absent on the legacy
/// "append a line and settle the previous row" form.
#[derive(Debug, Clone, Serialize)]
pub struct ToolCall {
    pub session_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub call_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ok: Option<bool>,
    /// What the finished call produced (line counts, exit code, error line,
    /// clipped preview). Only on `phase: "done"`: a progress line has nothing
    /// to report yet. See `tools::outcome`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome: Option<serde_json::Value>,
    /// The tool this line belongs to (`run_shell`, `file_actions`, …).
    ///
    /// `text` is a human-readable label (`*file_actions · read src/a.ts*`), so
    /// the name is not recoverable from it without parsing prose. The row needs
    /// it *before* the call runs, to pick the kind glyph and its hue (see
    /// `src/toolKinds.ts`) — a name only known at settlement would leave every
    /// running row grey.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    /// `file_actions`' action (`read`, `patch`, …). The same tool is a read or
    /// a write depending on it, and those two carry different kind hues.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    /// The call never ran: the guard or the turn's tool budget refused it. A
    /// blocked call is not a failure — the row says "not executed" in the
    /// warning hue instead of claiming the tool broke.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked: Option<bool>,
    /// Why it never ran, as a code the UI words itself: `"disabled"` (tool
    /// disabled for this session) or `"budget"` (the turn's tool budget is
    /// spent). Only sent with `blocked`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked_reason: Option<String>,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SkillLoaded {
    pub session_id: String,
    pub call_id: String,
    pub skill_name: String,
}

/// A risky command awaiting the user's confirmation. `session_id` routes the
/// payload: a background conversation's ask must not pop the dialog over the
/// chat the user is reading — it shows that session's waiting badge instead.
#[derive(Debug, Clone, Serialize)]
pub struct ConfirmRequired {
    pub request_id: String,
    pub call_id: Option<String>,
    pub session_id: Option<String>,
    pub reason: String,
    pub cmd_type: String,
    pub code: String,
    pub confirm_kind: String,
    pub requires_auth: String,
    /// The risk report of *this* command (the same JSON the asker already
    /// emitted as `risk-assessment`). Carried inside the request so the dialog
    /// can never show another command's score, and so a request restored
    /// after a webview reload still has its numbers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub risk: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ConfirmClosed {
    pub request_id: String,
    /// The conversation whose gate ended, so a window sitting on another chat
    /// drops just that entry instead of clearing the dialog of its own chat.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
}

// ─── Todos ───────────────────────────────────────────────────────────────────

pub const TODO_STATE: &str = "todo-state";
pub const TODO_ASK: &str = "todo-ask";
pub const TODO_ASK_CLOSED: &str = "todo-ask-closed";

// ─── Plan mode ───────────────────────────────────────────────────────────────

/// The session's plan file was written — by the `plan` tool or saved from the
/// review overlay. The window refreshes its plan strip / plan view.
pub const PLAN_UPDATED: &str = "plan-updated";

#[derive(Debug, Clone, Serialize)]
pub struct PlanUpdated {
    pub session_id: String,
    /// Workspace-relative path (`.data/plans/<session_id>.md`).
    pub path: String,
    pub revision: u32,
    pub lines: usize,
    pub updated_at_ms: i64,
}

// ─── Research mode ───────────────────────────────────────────────────────────

/// The session's research report file was written by the `research` tool. The
/// window refreshes its report button / report view.
pub const RESEARCH_UPDATED: &str = "research-updated";

#[derive(Debug, Clone, Serialize)]
pub struct ResearchUpdated {
    pub session_id: String,
    /// Workspace-relative path (`.data/research/<session_id>.md`).
    pub path: String,
    pub revision: u32,
    pub lines: usize,
    pub updated_at_ms: i64,
}

// ─── Background tasks / timers / sleep lock ──────────────────────────────────

pub const BACKGROUND_TASK_STATE: &str = "background-task-state";
pub const BACKGROUND_WAITING: &str = "background-waiting";
pub const TIMER_STATE: &str = "timer-state";
pub const TIMER_FIRED: &str = "timer-fired";
pub const SLEEP_LOCK: &str = "sleep-lock";

#[derive(Debug, Clone, Serialize)]
pub struct BackgroundWaiting {
    pub session_id: String,
    pub pending: usize,
    /// Only present while the turn is being held open for background work.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub round: Option<u32>,
}

// ─── Sub-agents / mission bus ────────────────────────────────────────────────

pub const AGENT_SELECTION: &str = "agent-selection";
pub const AGENT_PLAN_START: &str = "agent-plan-start";
pub const AGENT_TASK_START: &str = "agent-task-start";
pub const AGENT_TASK_TOKEN: &str = "agent-task-token";
pub const AGENT_TASK_REASONING: &str = "agent-task-reasoning";
pub const AGENT_TASK_TOOL: &str = "agent-task-tool";
pub const AGENT_TASK_DONE: &str = "agent-task-done";
pub const AGENT_TASK_ERROR: &str = "agent-task-error";
pub const AGENT_TASK_SKIPPED: &str = "agent-task-skipped";
pub const AGENT_TASK_STATE: &str = "agent-task-state";
pub const AGENT_AGGREGATE_DONE: &str = "agent-aggregate-done";
pub const AGENT_PLANNER_STATE: &str = "agent-planner-state";
pub const AGENT_PLANNER_ACTION: &str = "agent-planner-action";
pub const AGENT_PLANNER_TOKEN: &str = "agent-planner-token";
pub const AGENT_MBUS_MESSAGE: &str = "agent-mbus-message";
pub const AGENT_MBUS_DELIVERED: &str = "agent-mbus-delivered";
/// The mbus route channel (PATCH v2.26): ephemeral events fanned out to the
/// UI — stream tokens, thread rows, turn ends. Never persisted, never routed
/// to a peer's inbox, never counted against the bus message limits.
pub const AGENT_MBUS_ROUTE: &str = "agent-mbus-route";

#[derive(Debug, Clone, Serialize)]
pub struct AgentTaskStart {
    pub task_id: String,
    pub session_id: String,
    pub agent_id: String,
    pub agent_name: String,
    pub description: String,
    /// Workspace-relative working directory; `null` = workspace root.
    pub cwd: Option<String>,
}

/// Terminal task outcome. `status` is `success` or `stopped` — an error settles
/// through [`AgentTaskError`] instead.
#[derive(Debug, Clone, Serialize)]
pub struct AgentTaskDone {
    pub task_id: String,
    pub session_id: String,
    pub agent_id: String,
    pub agent_name: String,
    pub summary: String,
    pub status: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AgentTaskError {
    pub task_id: String,
    pub session_id: String,
    pub agent_id: String,
    pub error: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AgentTaskSkipped {
    pub task_id: String,
    pub session_id: String,
    pub agent_id: String,
    pub agent_name: String,
    pub reason: String,
}

/// Streamed delta of a sub-agent task (content or reasoning, depending on the
/// event name).
#[derive(Debug, Clone, Serialize)]
pub struct AgentTaskToken {
    pub task_id: String,
    pub session_id: Option<String>,
    pub token: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AgentTaskTool {
    pub task_id: String,
    pub session_id: Option<String>,
    pub phase: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ok: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AgentAggregateDone {
    pub task_count: usize,
    pub session_id: String,
}

/// One event on an mbus route (PATCH v2.26). The route is the transport the
/// UI subscribes to: `thread:<agent_id>` carries that agent's live stream
/// (`token` / `reasoning` deltas, `rewind` on a retry, `turn-start` /
/// `turn-end`) and the thread `row`s as they are appended.
#[derive(Debug, Clone, Serialize)]
pub struct AgentMbusRoute {
    pub session_id: String,
    /// `thread:<agent_id>` — see `agents::mbus::thread_route`.
    pub route: String,
    pub agent_id: String,
    /// `token` | `reasoning` | `row` | `turn-start` | `turn-end` | `rewind`
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    /// A `get_agent_thread`-shaped row when `kind == "row"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub row: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

// ─── Evolution maintenance ───────────────────────────────────────────────────

pub const EVOLUTION_MAINTENANCE_STATE: &str = "evolution-maintenance-state";
pub const EVOLUTION_MAINTENANCE_TOKEN: &str = "evolution-maintenance-token";

#[derive(Debug, Clone, Serialize)]
pub struct EvolutionMaintenanceState {
    pub running: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub round: Option<u32>,
    #[serde(rename = "toolCalls", skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

// ─── Launch ──────────────────────────────────────────────────────────────────

/// The launch-time database pass changed phase.
///
/// Carries the same payload as `get_startup_maintenance_state`, and that is
/// deliberate: the pass starts in `setup`, which can run before the webview has
/// attached its listener. A screen that has to wait for it therefore reads the
/// current phase once and follows it from there, instead of guessing from the
/// events alone.
pub const STARTUP_MAINTENANCE: &str = "startup-maintenance";

/// Where the launch-time [`STARTUP_MAINTENANCE`] pass stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MaintenancePhase {
    /// No pass in this launch: nothing needed one, or none has started yet.
    #[default]
    Idle,
    /// Collecting orphaned payloads, measuring the file and applying the
    /// payload window. Cheap, runs on every launch, and is where the pass ends
    /// when no rewrite is worth it.
    Checking,
    /// Rewriting the file: prune → chain → shrink → pack → `VACUUM`. Seconds.
    Compacting,
    /// A turn was running, so the rewrite waits for the next launch.
    Deferred,
    /// The pass finished — with or without a rewrite.
    Done,
    /// The pass could not finish; the next launch retries.
    Failed,
}

impl MaintenancePhase {
    /// Whether this phase ends the pass. A screen waiting for the launch stops
    /// on one of these and never on `checking` / `compacting`.
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Deferred | Self::Done | Self::Failed)
    }
}

/// Payload of [`STARTUP_MAINTENANCE`], and the return value of
/// `get_startup_maintenance_state`.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct StartupMaintenance {
    pub phase: MaintenancePhase,
    /// `chat.db` size before the rewrite, in bytes; `0` until measured.
    pub bytes_before: i64,
    /// … and after it; `0` until the rewrite finished.
    pub bytes_after: i64,
}

// ─── Backup / update / workspace / markdown / notify / MCP ───────────────────

pub const BACKUP_EXPORT_START: &str = "backup-export-start";
pub const BACKUP_EXPORT_STATUS: &str = "backup-export-status";
pub const BACKUP_EXPORT_DONE: &str = "backup-export-done";
pub const BACKUP_EXPORT_ERROR: &str = "backup-export-error";
/// Emitted by the automatic backup scheduler after each attempt; the payload is
/// `{ ok, key, error }`. Unlike the `backup-export-*` events it never drives
/// the export progress overlay (a scheduled backup must not lock the composer).
pub const BACKUP_AUTO_DONE: &str = "backup-auto-done";
pub const BACKUP_RESTORED: &str = "backup-restored";

pub const UPDATE_DOWNLOAD_PROGRESS: &str = "update-download-progress";
pub const WORKSPACE_CHANGED: &str = "workspace-changed";
pub const MARKDOWN_EDIT_OPEN: &str = "markdown-edit-open";
pub const MARKDOWN_EDIT_ERROR: &str = "markdown-edit-error";
pub const NOTIFY_SHOW: &str = "notify-show";
/// A click on the notification card, relayed to the main window: the
/// conversation the card was about comes to the front — including one that
/// already sits in the history.
pub const NOTIFY_OPEN_SESSION: &str = "notify-open-session";
/// A notification card's turn action (its Retry button), relayed to the main
/// window: the failed turn of that conversation should run again. Payload:
/// [`NotifyTurnAction`].
pub const NOTIFY_TURN_ACTION: &str = "notify-turn-action";
/// A plugin's `ui.*` verb (`plugins/bridge/ui.rs`), relayed to the main
/// window: open a conversation, open a sidebar panel, show a notice. The
/// bridge answers the call *before* the window has acted, so a verb that
/// names something the window cannot do is dropped silently there.
pub const PLUGIN_UI: &str = "plugin-ui";
pub const MCP_SERVERS_CHANGED: &str = "mcp-servers-changed";

/// Payload of [`NOTIFY_OPEN_SESSION`]: the conversation whose card was clicked.
#[derive(Debug, Clone, Serialize)]
pub struct NotifyOpen {
    pub session_id: String,
}

/// Payload of [`NOTIFY_TURN_ACTION`]: the conversation the card spoke for and
/// the verb it asked for (`retry` — re-run the last user message).
#[derive(Debug, Clone, Serialize)]
pub struct NotifyTurnAction {
    pub session_id: Option<String>,
    pub action: String,
}

/// Payload of [`PLUGIN_UI`]. `plugin` is for the window's log line only; the
/// window never trusts it for anything else.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "verb", rename_all = "snake_case")]
pub enum PluginUiCommand {
    /// Bring a conversation to the front — the same path a notification card
    /// click takes, including re-attaching a turn that is still running.
    OpenSession { plugin: String, session_id: String },
    /// Open a sidebar panel: `settings`, `skills`, `history`, `tools`, `mcp`
    /// or `agents`.
    OpenPanel { plugin: String, panel: String },
    /// Show the in-window notice bar. `tone` is `info` or `warning`.
    Toast { plugin: String, text: String, tone: String },
}

/// Payload of `markdown-edit-open`: the file the OS opened (or the titlebar
/// menu picked) and its full text.
#[derive(Debug, Clone, Serialize)]
pub struct MarkdownEditPayload {
    pub path: String,
    pub content: String,
}

/// One self-built MCP server whose registry entry changed.
#[derive(Debug, Clone, Serialize)]
pub struct McpServersChanged {
    pub id: String,
    pub name: String,
    pub action: String,
    pub enabled: bool,
    pub source: String,
    pub definition_path: String,
}

// ─── Voice input (local SenseVoice dictation) ───────────────────────────────

/// One transcription step from the local dictation engine (`crate::asr`).
/// `text` is the whole transcript of the listening round so far — what the
/// earlier VAD segment boundaries committed plus the interim text of the
/// sentence being spoken. `is_final` marks a segment boundary (a pause, or the
/// 8 s VAD cap), when `text` stops changing for that utterance.
pub const ASR_TEXT: &str = "asr-text";
/// The engine could not start or died mid-session (no microphone, model load
/// failure, device unplugged). The capsule shows `message`; the next `start`
/// retries from scratch.
pub const ASR_ERROR: &str = "asr-error";
/// Byte progress of the on-demand model download: one event per chunk, naming
/// the file and where the three-file set stands overall.
pub const ASR_MODEL_PROGRESS: &str = "asr-model-progress";
/// Model state of the local dictation engine for the voice capsule: emitted as
/// `initializing` when a fresh engine thread starts loading Python + SenseVoice,
/// then `ready` once the recognizer is loaded and the microphone stream is open.
pub const ASR_STATE: &str = "asr-state";

#[derive(Debug, Clone, Serialize)]
pub struct AsrText {
    pub text: String,
    pub is_final: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct AsrError {
    pub message: String,
}

/// Payload of [`ASR_STATE`].
#[derive(Debug, Clone, Serialize)]
pub struct AsrState {
    /// `initializing` / `ready`.
    pub state: String,
}

/// Payload of [`ASR_MODEL_PROGRESS`].
#[derive(Debug, Clone, Serialize)]
pub struct AsrModelProgress {
    /// File being written (`model.int8.onnx` / `tokens.txt` / `silero_vad.onnx`).
    pub file: String,
    /// Bytes written for this file so far.
    pub downloaded: u64,
    /// Expected byte size of this file.
    pub total: u64,
    /// 0-based position of the file in the set, and the set's size.
    pub index: u32,
    pub count: u32,
}

/// Python voice runtime deployment / dependency-install stage progress for the
/// local ASR engine (`speech_env`).
pub const SPEECH_ENV_PROGRESS: &str = "speech-env-progress";

/// Payload of [`SPEECH_ENV_PROGRESS`].
#[derive(Debug, Clone, Serialize)]
pub struct SpeechEnvProgress {
    /// `venv` / `deps` / `ready`.
    pub stage: String,
    pub percent: u8,
    pub message: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Every event name in the registry must be unique: a duplicate would split
    /// one channel into two and silently drop half the payloads.
    #[test]
    fn event_names_are_unique() {
        let names = [
            CHAT_TOKEN,
            CHAT_REASONING_TOKEN,
            CHAT_DONE,
            CHAT_ERROR,
            CHAT_RETRY,
            CHAT_USAGE,
            CHAT_NOTICE,
            CHAT_INJECTED,
            TOOL_CALL,
            SKILL_LOADED,
            CONFIRM_REQUIRED,
            CONFIRM_CLOSED,
            RISK_ASSESSMENT,
            SYNTAX_ERROR,
            TODO_STATE,
            TODO_ASK,
            TODO_ASK_CLOSED,
            BACKGROUND_TASK_STATE,
            BACKGROUND_WAITING,
            TIMER_STATE,
            TIMER_FIRED,
            SLEEP_LOCK,
            AGENT_SELECTION,
            AGENT_PLAN_START,
            AGENT_TASK_START,
            AGENT_TASK_TOKEN,
            AGENT_TASK_REASONING,
            AGENT_TASK_TOOL,
            AGENT_TASK_DONE,
            AGENT_TASK_ERROR,
            AGENT_TASK_SKIPPED,
            AGENT_TASK_STATE,
            AGENT_AGGREGATE_DONE,
            AGENT_PLANNER_STATE,
            AGENT_PLANNER_ACTION,
            AGENT_PLANNER_TOKEN,
            AGENT_MBUS_MESSAGE,
            AGENT_MBUS_DELIVERED,
            EVOLUTION_MAINTENANCE_STATE,
            EVOLUTION_MAINTENANCE_TOKEN,
            STARTUP_MAINTENANCE,
            BACKUP_EXPORT_START,
            BACKUP_EXPORT_STATUS,
            BACKUP_EXPORT_DONE,
            BACKUP_EXPORT_ERROR,
            BACKUP_AUTO_DONE,
            BACKUP_RESTORED,
            UPDATE_DOWNLOAD_PROGRESS,
            WORKSPACE_CHANGED,
            MARKDOWN_EDIT_OPEN,
            MARKDOWN_EDIT_ERROR,
            NOTIFY_SHOW,
            MCP_SERVERS_CHANGED,
            ASR_TEXT,
            ASR_ERROR,
            ASR_MODEL_PROGRESS,
            ASR_STATE,
            SPEECH_ENV_PROGRESS,
            PLAN_UPDATED,
            RESEARCH_UPDATED,
            APP_EVENT_BATCH,
            AGENT_MBUS_ROUTE,
        ];
        let unique: std::collections::HashSet<_> = names.iter().collect();
        assert_eq!(unique.len(), names.len(), "duplicate event name");
        assert_eq!(names.len(), 62);
    }

    /// The batch envelope is half of `src/api/events.ts`'s contract: name and
    /// field keys must match `APP_EVENT_BATCH` / `BatchItem` there verbatim.
    #[test]
    fn app_event_batch_contract_is_pinned() {
        assert_eq!(APP_EVENT_BATCH, "app-event-batch");
        let item = BatchItem {
            name: CHAT_TOKEN.to_string(),
            payload: json!({ "turn_id": "t1", "text": "hi" }),
        };
        assert_eq!(
            serde_json::to_value(&item).unwrap(),
            json!({ "name": "chat-token", "payload": { "turn_id": "t1", "text": "hi" } })
        );
    }

    #[test]
    fn chat_usage_keeps_the_historical_null_fields() {
        let payload = ChatUsage {
            prompt_tokens: 10,
            completion_tokens: 2,
            total_tokens: 12,
            max_tokens: None,
            usage_ratio: 0.0,
            session_id: None,
            cached_tokens: None,
            hit_ratio: None,
            reasoning_ms: None,
        };
        assert_eq!(
            serde_json::to_value(payload).unwrap(),
            json!({
                "prompt_tokens": 10,
                "completion_tokens": 2,
                "total_tokens": 12,
                "max_tokens": null,
                "usage_ratio": 0.0,
                "session_id": null,
            })
        );
    }

    #[test]
    fn chat_usage_reports_the_thinking_phase_when_measured() {
        let payload = ChatUsage {
            prompt_tokens: 1,
            completion_tokens: 1,
            total_tokens: 2,
            max_tokens: None,
            usage_ratio: 0.0,
            session_id: None,
            cached_tokens: None,
            hit_ratio: None,
            reasoning_ms: Some(12_430),
        };
        let value = serde_json::to_value(payload).unwrap();
        assert_eq!(value["reasoning_ms"], json!(12_430));
    }

    #[test]
    fn chat_usage_omits_an_unmeasured_thinking_phase() {
        let payload = ChatUsage {
            prompt_tokens: 1,
            completion_tokens: 1,
            total_tokens: 2,
            max_tokens: None,
            usage_ratio: 0.0,
            session_id: None,
            cached_tokens: None,
            hit_ratio: None,
            reasoning_ms: None,
        };
        let value = serde_json::to_value(payload).unwrap();
        assert!(value.get("reasoning_ms").is_none());
    }

    #[test]
    fn chat_notice_is_tagged_by_kind() {
        assert_eq!(
            serde_json::to_value(ChatNotice::ToolDisabled {
                session_id: "s".into(),
                tool: "run_cmd".into(),
                failures: 3,
                limit: 3,
            })
            .unwrap(),
            json!({
                "kind": "tool_disabled",
                "session_id": "s",
                "tool": "run_cmd",
                "failures": 3,
                "limit": 3,
            })
        );
    }

    #[test]
    fn background_waiting_only_carries_the_round_while_holding() {
        let idle = BackgroundWaiting {
            session_id: "s".into(),
            pending: 0,
            round: None,
        };
        assert_eq!(
            serde_json::to_value(idle).unwrap(),
            json!({ "session_id": "s", "pending": 0 })
        );
    }

    #[test]
    fn tool_call_omits_the_legacy_optional_fields() {
        let legacy = ToolCall {
            session_id: "s".into(),
            call_id: None,
            phase: None,
            ok: None,
            outcome: None,
            tool: None,
            action: None,
            blocked: None,
            blocked_reason: None,
            text: "done".into(),
        };
        assert_eq!(
            serde_json::to_value(legacy).unwrap(),
            json!({ "session_id": "s", "text": "done" })
        );
    }

    /// A queued row carries the tool name and, for `file_actions`, its action:
    /// that pair is what picks the kind glyph before the call runs.
    #[test]
    fn tool_call_carries_the_tool_and_action_a_row_needs() {
        let queued = ToolCall {
            session_id: "s".into(),
            call_id: Some("c".into()),
            phase: Some("queued".into()),
            ok: None,
            outcome: None,
            tool: Some("file_actions".into()),
            action: Some("read".into()),
            blocked: None,
            blocked_reason: None,
            text: "*file_actions · read src/a.ts*".into(),
        };
        let value = serde_json::to_value(queued).unwrap();
        assert_eq!(value["tool"], json!("file_actions"));
        assert_eq!(value["action"], json!("read"));
        assert!(value.get("blocked").is_none());
        assert!(value.get("blocked_reason").is_none());
    }

    /// A blocked call travels as a settled non-failure: `ok: false` keeps old
    /// readers on the "not done" side, `blocked` is what stops the UI from
    /// calling it a failure.
    #[test]
    fn blocked_tool_call_is_settled_and_labelled() {
        let blocked = ToolCall {
            session_id: "s".into(),
            call_id: Some("c".into()),
            phase: Some("done".into()),
            ok: Some(false),
            outcome: None,
            tool: Some("run_shell".into()),
            action: None,
            blocked: Some(true),
            blocked_reason: Some("budget".into()),
            text: "*run_shell · ls*".into(),
        };
        let value = serde_json::to_value(blocked).unwrap();
        assert_eq!(value["blocked"], json!(true));
        assert_eq!(value["blocked_reason"], json!("budget"));
    }

    /// The toolbar restores the depth a turn runs with from this payload, so it
    /// must travel when set and disappear (not become `null`) when the provider
    /// default applies.
    #[test]
    fn turn_state_carries_the_frozen_depth_only_when_set() {
        let running = TurnState {
            session_id: "s".into(),
            turn_id: "t".into(),
            running: true,
            started_at_ms: 7,
            model: "m".into(),
            reasoning_effort: Some("high".into()),
        };
        assert_eq!(
            serde_json::to_value(running).unwrap(),
            json!({
                "session_id": "s",
                "turn_id": "t",
                "running": true,
                "started_at_ms": 7,
                "model": "m",
                "reasoning_effort": "high",
            })
        );

        let settled = TurnState {
            session_id: "s".into(),
            turn_id: "t".into(),
            running: false,
            started_at_ms: 7,
            model: "m".into(),
            reasoning_effort: None,
        };
        assert_eq!(
            serde_json::to_value(settled).unwrap(),
            json!({
                "session_id": "s",
                "turn_id": "t",
                "running": false,
                "started_at_ms": 7,
                "model": "m",
            })
        );
    }

    /// The phase names are half the contract: `src/types.ts` and the boot veil
    /// switch on these strings, so a rename must break this test instead of
    /// silently reading as "no maintenance" on the other side.
    #[test]
    fn maintenance_phases_travel_as_pinned_strings() {
        let wire = |phase| serde_json::to_value(phase).unwrap();
        assert_eq!(wire(MaintenancePhase::Idle), json!("idle"));
        assert_eq!(wire(MaintenancePhase::Checking), json!("checking"));
        assert_eq!(wire(MaintenancePhase::Compacting), json!("compacting"));
        assert_eq!(wire(MaintenancePhase::Deferred), json!("deferred"));
        assert_eq!(wire(MaintenancePhase::Done), json!("done"));
        assert_eq!(wire(MaintenancePhase::Failed), json!("failed"));
    }

    /// Only a settled phase releases the wait: `checking` and `compacting` are
    /// the two a boot veil has to hold for.
    #[test]
    fn only_terminal_phases_end_the_wait() {
        assert!(!MaintenancePhase::Idle.is_terminal());
        assert!(!MaintenancePhase::Checking.is_terminal());
        assert!(!MaintenancePhase::Compacting.is_terminal());
        assert!(MaintenancePhase::Deferred.is_terminal());
        assert!(MaintenancePhase::Done.is_terminal());
        assert!(MaintenancePhase::Failed.is_terminal());
    }

    /// The payload shape the boot veil reads, and the one the command returns:
    /// both sizes always travel, so a reader never has to test for absence.
    #[test]
    fn startup_maintenance_carries_both_sizes() {
        let compacted = StartupMaintenance {
            phase: MaintenancePhase::Done,
            bytes_before: 525_000_000,
            bytes_after: 96_000_000,
        };
        assert_eq!(
            serde_json::to_value(compacted).unwrap(),
            json!({
                "phase": "done",
                "bytes_before": 525_000_000,
                "bytes_after": 96_000_000,
            })
        );

        let untouched = StartupMaintenance {
            phase: MaintenancePhase::Idle,
            bytes_before: 0,
            bytes_after: 0,
        };
        assert_eq!(
            serde_json::to_value(untouched).unwrap(),
            json!({ "phase": "idle", "bytes_before": 0, "bytes_after": 0 })
        );
    }

    /// Every chat-turn event names its session, and the four payloads keep the
    /// same key so a plugin filters one field. The window's listeners are
    /// unchanged: the field is additive and `None` leaves it out entirely, so
    /// a non-chat request serialises exactly as before.
    #[test]
    fn chat_turn_events_carry_the_session_id() {
        let session = Some("s1".to_string());
        let token = ChatToken { turn_id: Some("t".into()), session_id: session.clone(), text: "a".into() };
        let done = ChatTurn { turn_id: "t".into(), session_id: session.clone() };
        let error = ChatError { turn_id: Some("t".into()), session_id: session.clone(), error: "e".into() };
        let retry = ChatRetry { turn_id: Some("t".into()), session_id: session, content: String::new(), reasoning: String::new() };
        for value in [
            serde_json::to_value(&token).unwrap(),
            serde_json::to_value(&done).unwrap(),
            serde_json::to_value(&error).unwrap(),
            serde_json::to_value(&retry).unwrap(),
        ] {
            assert_eq!(value["session_id"], json!("s1"), "{value}");
        }
        // A request without a chat session omits the key rather than sending
        // `null`, which is what the window's listeners already tolerate.
        let internal = ChatToken { turn_id: None, session_id: None, text: "a".into() };
        let value = serde_json::to_value(&internal).unwrap();
        assert!(value.get("session_id").is_none(), "{value}");
    }

    /// The funnel is the contract: an emit that bypasses [`super::emit`] still
    /// reaches the webview but never the IPC bridge, and nothing would say so.
    /// A slipped `app.emit(...)` has to fail the build, not disappear.
    #[test]
    fn nothing_bypasses_the_emit_funnel() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut offenders = Vec::new();
        walk(&src, &mut offenders);
        assert!(
            offenders.is_empty(),
            "emit outside events.rs: {offenders:#?}"
        );
    }

    fn walk(dir: &std::path::Path, offenders: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).expect("read_dir") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                walk(&path, offenders);
                continue;
            }
            if path.extension().and_then(|value| value.to_str()) != Some("rs") {
                continue;
            }
            if path.file_name().and_then(|value| value.to_str()) == Some("events.rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).expect("read");
            for (index, line) in text.lines().enumerate() {
                let code = line.split("//").next().unwrap_or("");
                let emit = code.contains(".emit(") || code.contains(".emit_to(");
                // `self.emit(...)` is a domain method (the sleep lock tells its
                // holders), not Tauri's `Emitter`.
                if emit && !code.contains("self.emit(") {
                    offenders.push(format!("{}:{}: {}", path.display(), index + 1, line.trim()));
                }
            }
        }
    }
}
