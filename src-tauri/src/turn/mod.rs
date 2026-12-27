//! The LLM turn base: everything one executing chat turn owns.
//!
//! A turn is the unit of concurrency in this app. Several conversations can
//! run a turn at once in the same workspace (new chat while a reply streams),
//! so nothing turn-scoped may live in a global slot: each turn is an
//! [`LlmTurn`] base that owns its identity, its **frozen configuration
//! snapshot**, its cancel flag, its live progress snapshot, its injection
//! inbox, its request/tool budget, its turn-scoped event emission and its
//! **private MCP stdio process pool**. Configuration is just the base's
//! configuration — taken once at construction, never re-read mid-turn.
//!
//! Class family:
//! * [`LlmTurn`] — the base itself (this file).
//! * [`progress`] — [`TurnProgress`] / [`TurnUsage`] / the snapshot DTOs.
//! * [`registry`] — [`TurnRegistry`], the session → base map with concurrency
//!   admission and same-session supersede.
//! * [`guard`] — [`guard::TurnBudget`] / [`guard::ToolFailureGuard`].
//! * `lifecycle` — turn-end teardown (background tasks, serve processes, the
//!   private MCP pool), keyed on the registry's supersede check.
//! * [`commands`] — the IPC-facing turn operations (stop / inject / list /
//!   snapshot).
//!
//! The engine that RUNS on the base lives in `crate::llm_complete` (prompt
//! assembly, the ReAct loop, compression, background holds). What stays
//! outside the base is what outlives a turn: the workspace database, session
//! memories, todos, timers, the session-scoped tool-failure guard, and the
//! shared MCP pool the *panel* tests against. Background tool tasks and serve
//! processes are registered per session in `AppState` (a session has at most
//! one active turn, so session scope == turn scope for teardown) and torn
//! down by the base's turn-end cleanup.

pub mod commands;
pub mod guard;
pub(crate) mod lifecycle;
pub mod progress;
pub mod registry;

pub(crate) use lifecycle::end_turn_cleanup;
pub(crate) use lifecycle::TurnEndGuard;
pub use progress::{
    now_ms, TurnInboxItem, TurnProgress, TurnProgressSink, TurnSnapshot, TurnUsage,
};
pub use registry::{
    default_max_concurrent_turns, ActiveTurnInfo, TurnRegistry, DEFAULT_MAX_CONCURRENT_TURNS,
    MAX_CONCURRENT_TURNS, Refusal, StartRefused, TurnSpec,
};

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, Weak};

/// How a turn ended. The `ending` atomic on the base is the turn's **only**
/// record of whether its end left for the webview and of which one;
/// `announced()` is derived from it, because a separate flag could only ever
/// disagree with the ending by being written apart from it. The transcript the
/// backend stores on the way out needs to know *which* terminal event left (an
/// answer and a failure store different rows), so the distinction lives here
/// instead of in a boolean.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TurnEnding {
    /// The turn never announced an end: still running, or unwound.
    Unannounced,
    /// A terminal `chat-done`: the turn answered.
    Answered,
    /// A terminal `chat-error`, or an invoke rejection the frontend settles on.
    Failed,
}

const ENDING_UNANNOUNCED: u8 = 0;
const ENDING_ANSWERED: u8 = 1;
const ENDING_FAILED: u8 = 2;

use tauri::AppHandle;

use crate::{events, AppConfig};
use guard::{BudgetStop, TurnBudget};

/// Publish one turn's state: the `turn-state` event plus the platform hooks
/// that follow it (the macOS menu bar badge counts the sessions it leaves
/// running). Every publisher — the start in `llm_complete`, the Stop button in
/// `commands`, the end in `lifecycle` — goes through here so the badge, the
/// History panel and the toolbar counter always agree; the payload constructor
/// stays [`LlmTurn::turn_state`].
pub(crate) fn emit_turn_state(app: &AppHandle, turn: &LlmTurn, running: bool) {
    let payload = turn.turn_state(running);
    crate::events::emit(app, events::TURN_STATE, payload.clone());
    crate::platform::note_turn_state(app, &payload);
}

/// The base every chat turn runs on. See the module docs.
///
/// Cheap to share (`Arc<LlmTurn>`): the loop, the tool dispatcher and the
/// streaming tap all hold handles to the same cancel flag and progress.
pub struct LlmTurn {
    // ── Identity ────────────────────────────────────────────────────────────
    pub session_id: String,
    /// Monotonic window id used by the registry (`AppState::turn_seq`) to
    /// supersede a winding-down turn without removing a newer one.
    pub window_id: u64,
    /// Id the frontend minted for this turn; echoed on every `chat-*` event.
    pub turn_id: String,
    pub model: String,
    pub started_at_ms: i64,
    // ── The base's configuration: frozen at construction ───────────────────
    pub config: AppConfig,
    // ── Turn-owned state ────────────────────────────────────────────────────
    app: AppHandle,
    cancel: Arc<AtomicBool>,
    /// The soft half of the Stop button: set by
    /// [`super::commands::request_turn_stop_summary`], read at the next request
    /// boundary, where the turn stops calling tools and answers with a progress
    /// summary instead of being torn down. Separate from `cancel` because the
    /// two ends differ: `cancel` ends the turn wherever it is and reports
    /// nothing it was doing, this one still produces an answer.
    stop_summary: Arc<AtomicBool>,
    progress: Arc<Mutex<TurnProgress>>,
    inbox: Mutex<Inbox>,
    budget: Mutex<TurnBudget>,
    /// How the turn ended — the only record of whether its end ever left for
    /// the webview (a terminal `chat-done` / `chat-error`), and of which. One
    /// atomic rather than a flag beside an ending: the two are written by the
    /// same three call sites and would only ever drift apart. `TurnEndGuard`
    /// reads it on the unwind path: a turn that dies without announcing leaves
    /// the foreground waiting for an event that can never arrive, and nothing
    /// else would ever clear its streaming state. See [`TurnEnding`].
    ending: AtomicU8,
    /// Proof that something still works on this turn. See [`Liveness`].
    liveness: Mutex<Liveness>,
    /// Private MCP stdio pool: this turn's server processes are never shared
    /// with another turn (or with the panel's warmup pool). Spawned lazily on
    /// the first `tools/list` / `tools/call`, killed at turn-end cleanup;
    /// `McpSession::Drop` is the safety net for unwind paths.
    ///
    /// No outer mutex: the session locks per server internally, so two MCP
    /// calls of one parallel segment reach their own processes (or their own
    /// HTTP connections) at the same time.
    pub mcp: crate::mcp::McpSession,
}

/// Who is still working on this turn.
///
/// The registry entry is what admission counts and the turn's own cleanup is
/// what removes it. A task that disappears any other way — a panic the backstop
/// misses, a future dropped mid-await, a reservation nobody adopted — leaves
/// the entry behind and with it a concurrency slot, held until the app exits.
/// A few of those and every new conversation is refused ("too many running")
/// with nothing running at all, which is exactly the failure this token makes
/// impossible to hide: the owning task moves the `Arc` into its own future and
/// keeps it for its whole life, so "no strong reference left" means "nothing
/// will ever finish this turn".
///
/// The base holds the first copy, so a turn between `begin` and its task —
/// the reservation window — still reads as alive.
#[derive(Default)]
struct Liveness {
    /// Held here until the owning task claims it.
    token: Option<Arc<()>>,
    /// Set when the task claimed the token; `strong_count()` is the task's life.
    claim: Weak<()>,
}

/// The decision behind [`LlmTurn::is_abandoned`], split out so the rule can be
/// tested without an `AppHandle` (same reason as the registry's admission
/// functions): alive until claimed, dead once the claim is gone.
fn entry_is_abandoned(token_held: bool, task_alive: bool) -> bool {
    !token_held && !task_alive
}

/// The decision behind [`LlmTurn::request_stop_summary`], split out so the rule
/// can be tested without an `AppHandle` (same reason as `entry_is_abandoned`):
/// a cancelled turn takes no soft stop — it is already ending — and only the
/// first request counts.
fn mark_stop_requested(flag: &AtomicBool, cancelled: bool) -> bool {
    if cancelled {
        return false;
    }
    flag.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_ok()
}

#[derive(Default)]
struct Inbox {
    open: bool,
    items: Vec<TurnInboxItem>,
}

impl Inbox {
    fn inject(&mut self, id: String, text: String, kind: Option<String>) -> bool {
        let text = text.trim().to_string();
        if text.is_empty() || !self.open {
            return false;
        }
        self.items.push(TurnInboxItem {
            id,
            text,
            created_at_ms: now_ms(),
            kind,
        });
        true
    }

    fn drain(&mut self) -> Vec<TurnInboxItem> {
        std::mem::take(&mut self.items)
    }

    fn close(&mut self) {
        self.open = false;
        self.items.clear();
    }
}

impl LlmTurn {
    pub(crate) fn new(spec: registry::TurnSpec<'_>) -> Self {
        let registry::TurnSpec {
            app,
            session_id,
            window_id,
            turn_id,
            model,
            config,
        } = spec;
        let budget = TurnBudget::new(
            config.main_agent_max_rounds,
            config.main_agent_max_tool_calls,
        );
        Self {
            session_id: session_id.to_string(),
            window_id,
            turn_id: turn_id.to_string(),
            model: model.to_string(),
            started_at_ms: now_ms(),
            config,
            app,
            cancel: Arc::new(AtomicBool::new(false)),
            stop_summary: Arc::new(AtomicBool::new(false)),
            progress: Arc::new(Mutex::new(TurnProgress::default())),
            inbox: Mutex::new(Inbox {
                open: true,
                items: Vec::new(),
            }),
            budget: Mutex::new(budget),
            ending: AtomicU8::new(ENDING_UNANNOUNCED),
            liveness: Mutex::new(Liveness {
                token: Some(Arc::new(())),
                claim: Weak::new(),
            }),
            mcp: crate::mcp::McpSession::new(),
        }
    }

    // ── Cancellation ────────────────────────────────────────────────────────

    /// The flag the turn loop, its tools and its streams poll.
    pub fn cancel_flag(&self) -> Arc<AtomicBool> {
        self.cancel.clone()
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    /// Stop this turn (the Stop button, addressed by session id).
    pub fn stop(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    /// Ask this turn to stop at its next request boundary, with an answer.
    ///
    /// The second half of the Stop button ("summarize, then stop"): unlike
    /// [`Self::stop`] the turn is not torn down, so the request that goes out
    /// after this flag is read still comes back — with the progress summary the
    /// user asked for. `false` when the request cannot change anything (the
    /// turn is already being cancelled, or was already asked), so a second
    /// click does not read as a second decision.
    pub fn request_stop_summary(&self) -> bool {
        mark_stop_requested(&self.stop_summary, self.is_cancelled())
    }

    /// Whether [`Self::request_stop_summary`] was called on this turn. The
    /// engine polls it at every request boundary.
    pub fn stop_summary_requested(&self) -> bool {
        self.stop_summary.load(Ordering::SeqCst)
    }

    // ── Injection inbox ─────────────────────────────────────────────────────

    /// Queue a user message for the next request boundary. `false` once the
    /// inbox is closed (the turn is winding down) — the UI then sends the text
    /// as a normal next-turn message instead of stranding it here.
    pub fn inject(&self, id: String, text: String) -> bool {
        self.inject_with_kind(id, text, None)
    }

    /// Queue an item that is not the user speaking. `kind` rides along through
    /// delivery: `"peer_message"` marks another conversation's note
    /// (`tools::session_activity::PEER_MESSAGE_KIND`), which the engine
    /// delivers without the user-update wrapper and the UI keeps as the
    /// injected note's kind.
    pub fn inject_with_kind(&self, id: String, text: String, kind: Option<&str>) -> bool {
        self.inbox
            .lock()
            .map(|mut inbox| inbox.inject(id, text, kind.map(str::to_string)))
            .unwrap_or(false)
    }

    /// How many items wait in this turn's inbox (mid-turn user injections and
    /// peer notes alike) — the receiver-side inbox cap of the session message bus
    /// reads this (`tools::session_activity`).
    pub fn inbox_len(&self) -> usize {
        self.inbox.lock().map(|inbox| inbox.items.len()).unwrap_or(0)
    }

    /// Take the queued injections — called at a request boundary, right
    /// before the next request is built.
    pub fn drain_injections(&self) -> Vec<TurnInboxItem> {
        self.inbox
            .lock()
            .map(|mut inbox| inbox.drain())
            .unwrap_or_default()
    }

    /// Close the inbox before announcing the end of the turn: nothing
    /// accepted after this point could ever reach a request. Undelivered
    /// items are dropped; the UI re-sends its own pending chips.
    pub fn close_inbox(&self) {
        if let Ok(mut inbox) = self.inbox.lock() {
            inbox.close();
        }
    }

    // ── Live progress ───────────────────────────────────────────────────────

    pub fn set_phase(&self, phase: &str) {
        if let Ok(mut progress) = self.progress.lock() {
            progress.phase = phase.to_string();
        }
    }

    /// One settled tool row for a re-attaching webview. The row shape matches
    /// the frontend's `ToolCallEntry`; it is written here, not by the loop
    /// reaching into the snapshot.
    pub fn record_tool_row(&self, row: serde_json::Value) {
        if let Ok(mut progress) = self.progress.lock() {
            progress.tool_calls.push(row);
        }
    }

    /// One delivered injection (`chat-injected`) for the snapshot.
    pub fn record_injection(&self, item: serde_json::Value) {
        if let Ok(mut progress) = self.progress.lock() {
            progress.injections.push(item);
        }
    }

    /// Accumulate one request's usage totals into the snapshot.
    pub fn record_usage(&self, prompt: u64, completion: u64, cached: Option<u64>) {
        if let Ok(mut progress) = self.progress.lock() {
            progress.usage.requests = progress.usage.requests.saturating_add(1);
            progress.usage.prompt_tokens += prompt;
            progress.usage.completion_tokens += completion;
            if let Some(cached) = cached {
                progress.usage.cached_tokens += cached;
                progress.usage.cache_reported = true;
            }
        }
    }

    // ── Turn-scoped emission ────────────────────────────────────────────────

    /// The `turn-state` payload for this turn: `running: true` when it starts,
    /// `false` when it settles.
    ///
    /// One constructor for every publisher — the start in `llm_complete`, the
    /// end in [`super::lifecycle`], and the Stop button in [`super::commands`] —
    /// because the webview pairs the two halves by `turn_id` and settles an
    /// entry once: a terminal payload whose id, model or start disagreed with
    /// the running one would leave the entry (and its clock) standing.
    pub fn turn_state(&self, running: bool) -> events::TurnState {
        events::TurnState {
            session_id: self.session_id.clone(),
            turn_id: self.turn_id.clone(),
            running,
            started_at_ms: self.started_at_ms,
            model: self.model.clone(),
            reasoning_effort: self.reasoning_effort(),
        }
    }

    /// Emit a `chat-token` delta, accumulating it into the live snapshot on
    /// the way out (system notices take this path; streamed model tokens go
    /// through [`TurnProgressSink`] so there is one writer).
    pub fn emit_token(&self, text: String) {
        self.append_content(&text);
        crate::events::emit(
            &self.app,
            events::CHAT_TOKEN,
            events::ChatToken {
                turn_id: Some(self.turn_id.clone()),
                session_id: Some(self.session_id.clone()),
                text,
            },
        );
    }

    /// Emit `chat-done` for this turn. The inbox closes first: nothing
    /// accepted after this point could reach another request.
    pub fn emit_done(&self) {
        self.seal(ENDING_ANSWERED);
        crate::events::emit(
            &self.app,
            events::CHAT_DONE,
            events::ChatTurn {
                turn_id: self.turn_id.clone(),
                session_id: Some(self.session_id.clone()),
            },
        );
    }

    /// Emit `chat-error` for this turn. Like `emit_done`, this is an end-of-turn
    /// announcement, so the inbox closes before the UI drops the row.
    pub fn emit_error(&self, error: &str) {
        self.seal(ENDING_FAILED);
        crate::events::emit(
            &self.app,
            events::CHAT_ERROR,
            events::ChatError {
                turn_id: Some(self.turn_id.clone()),
                session_id: Some(self.session_id.clone()),
                error: error.to_string(),
            },
        );
    }

    /// Close the turn for good: nothing more can be injected, and the ending is
    /// recorded before the terminal event leaves, so a reader that sees the
    /// event also sees how the turn ended.
    fn seal(&self, ending: u8) {
        self.close_inbox();
        self.ending.store(ending, Ordering::SeqCst);
    }

    /// True once this turn's end was announced to the webview — the same fact
    /// as "the ending is not `Unannounced`", which is why it is derived instead
    /// of stored. The guard that closes a turn reads it to tell "ended" from
    /// "died without a word".
    pub fn announced(&self) -> bool {
        self.ending() != TurnEnding::Unannounced
    }

    /// How this turn ended. See [`TurnEnding`].
    pub fn ending(&self) -> TurnEnding {
        match self.ending.load(Ordering::SeqCst) {
            ENDING_ANSWERED => TurnEnding::Answered,
            ENDING_FAILED => TurnEnding::Failed,
            _ => TurnEnding::Unannounced,
        }
    }

    // ── Liveness ────────────────────────────────────────────────────────────

    /// Hand the owning task the token that says "this turn is still running".
    ///
    /// Called once, at the top of the future that runs the turn; the token is
    /// dropped with that future, which is what [`Self::is_abandoned`] reads.
    /// `None` means someone already claimed it (a second task for the same
    /// turn), which never happens by construction.
    pub fn claim_liveness(&self) -> Option<Arc<()>> {
        let mut live = self.liveness.lock().ok()?;
        let token = live.token.take()?;
        live.claim = Arc::downgrade(&token);
        Some(token)
    }

    /// Whether nothing can finish this turn any more: its task claimed the
    /// token and has since dropped it, so the registry entry will never be
    /// removed by the turn's own cleanup.
    ///
    /// A reservation (published, task not started yet) is NOT abandoned — the
    /// base still holds the token.
    pub fn is_abandoned(&self) -> bool {
        let Ok(live) = self.liveness.lock() else {
            return false;
        };
        entry_is_abandoned(live.token.is_some(), live.claim.strong_count() > 0)
    }

    /// The window handle this turn was built for. The registry needs it to log
    /// what it reclaimed; the turn itself always emits to it.
    pub fn app_handle(&self) -> tauri::AppHandle {
        self.app.clone()
    }

    // ── Budget ──────────────────────────────────────────────────────────────

    /// Count the request that is about to be sent (`None` = within budget).
    pub fn begin_round(&self) -> Option<BudgetStop> {
        self.budget.lock().ok()?.begin_round()
    }

    /// Count one tool call that is about to run.
    pub fn record_tool_call(&self) -> Option<BudgetStop> {
        self.budget.lock().ok()?.record_tool_call()
    }

    /// `(rounds, tool_calls)` used so far.
    pub fn budget_snapshot(&self) -> (u32, u32) {
        self.budget
            .lock()
            .map(|budget| budget.snapshot())
            .unwrap_or((0, 0))
    }

    // ── Lifecycle ───────────────────────────────────────────────────────────

    /// The thinking depth this turn actually runs with.
    ///
    /// The base freezes its `AppConfig` at construction, so this is the value
    /// the request builder sends — not whatever the config says now. The
    /// frontend shows it for a running turn (a turn cannot be re-parameterised)
    /// and restores it with the model when the conversation returns to the
    /// foreground.
    pub fn reasoning_effort(&self) -> Option<String> {
        crate::llm_client::resolve_reasoning_effort(&self.config, &self.model).map(str::to_string)
    }

    /// Kill this turn's private MCP server processes. Called by turn-end
    /// cleanup; `McpSession::Drop` covers the unwind paths.
    pub async fn shutdown_mcp(&self, state: &crate::AppState) {
        self.mcp.shutdown(state).await;
    }

    pub fn info(&self) -> ActiveTurnInfo {
        ActiveTurnInfo {
            session_id: self.session_id.clone(),
            turn_id: self.turn_id.clone(),
            model: self.model.clone(),
            reasoning_effort: self.reasoning_effort(),
            started_at_ms: self.started_at_ms,
            phase: self
                .progress
                .lock()
                .map(|progress| progress.phase.clone())
                .unwrap_or_default(),
        }
    }

    pub fn snapshot(&self) -> TurnSnapshot {
        let progress = self.progress.lock();
        let (phase, content, reasoning, tool_calls, injections, usage) = match progress {
            Ok(progress) => (
                progress.phase.clone(),
                progress.content.clone(),
                progress.reasoning.clone(),
                progress.tool_calls.clone(),
                progress.injections.clone(),
                progress.usage,
            ),
            Err(_) => (
                String::new(),
                String::new(),
                String::new(),
                Vec::new(),
                Vec::new(),
                TurnUsage::default(),
            ),
        };
        TurnSnapshot {
            session_id: self.session_id.clone(),
            turn_id: self.turn_id.clone(),
            model: self.model.clone(),
            reasoning_effort: self.reasoning_effort(),
            started_at_ms: self.started_at_ms,
            stop_summary_requested: self.stop_summary_requested(),
            phase,
            content,
            reasoning,
            tool_calls,
            injections,
            usage,
        }
    }
}

impl TurnProgressSink for LlmTurn {
    fn append_content(&self, text: &str) {
        if let Ok(mut progress) = self.progress.lock() {
            progress.content.push_str(text);
        }
    }

    fn append_reasoning(&self, text: &str) {
        if let Ok(mut progress) = self.progress.lock() {
            progress.reasoning.push_str(text);
        }
    }

    fn rewind_attempt(&self, content: &str, reasoning: &str) {
        if let Ok(mut progress) = self.progress.lock() {
            if !content.is_empty() && progress.content.ends_with(content) {
                let keep = progress.content.len() - content.len();
                progress.content.truncate(keep);
            }
            if !reasoning.is_empty() && progress.reasoning.ends_with(reasoning) {
                let keep = progress.reasoning.len() - reasoning.len();
                progress.reasoning.truncate(keep);
            }
        }
    }
}

/// Closes a turn's injection inbox on drop, on EVERY exit path: final answer,
/// upstream error, Stop, or an unwind. The explicit `emit_done` / `emit_error`
/// close still runs first so the window shuts before the end is announced;
/// this guard is the backstop for paths that announce nothing.
pub(crate) struct InboxGuard<'a>(&'a LlmTurn);

impl<'a> InboxGuard<'a> {
    pub(crate) fn new(turn: &'a LlmTurn) -> Self {
        InboxGuard(turn)
    }
}

impl Drop for InboxGuard<'_> {
    fn drop(&mut self) {
        self.0.close_inbox();
    }
}

#[cfg(test)]
mod tests {
    use super::progress::TurnUsage;
    use super::*;

    #[test]
    fn inbox_accepts_until_closed() {
        let mut inbox = Inbox {
            open: true,
            items: Vec::new(),
        };
        assert!(inbox.inject("1".into(), "  hello  ".into(), None));
        assert!(!inbox.inject("2".into(), "   ".into(), None));
        let drained = inbox.drain();
        assert_eq!(drained.len(), 1);
        assert_eq!(drained[0].text, "hello");
        assert!(inbox.drain().is_empty());
        assert!(inbox.inject("3".into(), "queued".into(), None));
        inbox.close();
        // A closed inbox accepts nothing and drops what was queued.
        assert!(!inbox.inject("4".into(), "late".into(), None));
        assert!(inbox.drain().is_empty());
    }

    #[test]
    fn a_peer_message_keeps_its_kind_through_the_inbox() {
        let mut inbox = Inbox {
            open: true,
            items: Vec::new(),
        };
        assert!(inbox.inject("p1".into(), "note".into(), Some("peer_message".into())));
        assert!(inbox.inject("u1".into(), "user".into(), None));
        let drained = inbox.drain();
        assert_eq!(drained.len(), 2);
        assert_eq!(drained[0].kind.as_deref(), Some("peer_message"));
        assert_eq!(drained[1].kind, None);
    }

    #[test]
    fn usage_snapshot_defaults_to_no_cache_report() {
        let usage = TurnUsage::default();
        assert!(!usage.cache_reported);
        assert_eq!(usage.requests, 0);
    }

    #[test]
    fn stop_summary_request_is_idempotent_and_skips_a_cancelled_turn() {
        let flag = AtomicBool::new(false);
        assert!(mark_stop_requested(&flag, false));
        assert!(flag.load(Ordering::SeqCst));
        // A second click is not a second decision.
        assert!(!mark_stop_requested(&flag, false));

        // Stop already tore the turn down: there is nothing left to summarize,
        // and the flag must stay down so a later reader cannot think otherwise.
        let cancelled = AtomicBool::new(false);
        assert!(!mark_stop_requested(&cancelled, true));
        assert!(!cancelled.load(Ordering::SeqCst));
    }
}
