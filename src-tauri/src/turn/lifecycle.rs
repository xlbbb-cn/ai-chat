//! Turn-end teardown for one [`super::LlmTurn`] base.
//!
//! This lives with the class it tears down, not in the engine: every exit path
//! of `chat_completion` calls it (final answer, upstream error, Stop). It stops
//! this session's serve processes (verifying the killed trees are gone), shuts
//! down its background tasks and kills its private MCP pool. Serve verification
//! runs in a blocking thread — it polls for up to a few seconds in the
//! pathological case, which must not stall the async runtime.
//!
//! Before the base disappears it also stores the turn's terminal assistant row.
//! That row is usually redundant — the webview writes the same turn from the
//! terminal event — and it is the only copy when the webview never got to.

use tauri::{AppHandle, Manager};

use super::LlmTurn;
use crate::{events, AppState};

use std::sync::Arc;

/// The failure a turn reports when it dies without announcing its end. It is
/// the one string the foreground settles on in that case, so it says what
/// happened in the user's terms: the turn is over, whatever arrived is kept.
const TURN_INTERRUPTED: &str =
    "the turn ended without a terminal event (it was interrupted before it could finish)";

fn log(state: &AppState, level: &str, message: String) {
    let _ = state.logger.lock().map(|logger| logger.log(level, &message));
}

/// The status the transcript gives a turn that ends this way.
///
/// These are the three words the transcript already renders markers for, so a
/// row written here reads like one the webview wrote: `stopped` is "Generation
/// stopped", `interrupted` is "cut off before it finished", and a turn with
/// neither a cancellation nor an answer is a failure. Getting this wrong is
/// visible, because the row nothing else settles — a background or plugin turn,
/// which has no window to write one — carries no `error` text: a bare `error`
/// shows the truncated reply with no marker at all.
fn transcript_status(ending: super::TurnEnding, cancelled: bool) -> Option<&'static str> {
    match ending {
        // A completed answer leaves no marker.
        super::TurnEnding::Answered => None,
        // Somebody asked this turn to stop: the Stop button, a newer turn
        // taking the conversation, the app closing. It did not fail.
        _ if cancelled => Some("stopped"),
        // Nothing ever announced the end — the guard unwound. That is not a Stop.
        super::TurnEnding::Unannounced => Some("interrupted"),
        super::TurnEnding::Failed => Some("error"),
    }
}

/// Store this turn's terminal assistant row before the turn base disappears.
///
/// The webview writes the row it renders once the terminal event reaches it.
/// This is the row that exists when that never happens: a reload, a crash, or
/// the process being killed after the last token. It is keyed by `turn_id`, so
/// the webview's own write later *replaces* it instead of adding a second copy
/// of the same reply (see [`crate::db::save_turn_transcript`]).
fn persist_transcript(state: &AppState, turn: &LlmTurn) {
    let snapshot = turn.snapshot();
    // A turn that produced no text and no tool call has nothing to keep: a Stop
    // during planning, a refusal before the first request.
    if snapshot.content.trim().is_empty() && snapshot.tool_calls.is_empty() {
        return;
    }
    let tool_calls = (!snapshot.tool_calls.is_empty())
        .then(|| serde_json::to_string(&snapshot.tool_calls).ok())
        .flatten();
    let injections = (!snapshot.injections.is_empty())
        .then(|| serde_json::to_string(&snapshot.injections).ok())
        .flatten();
    let usage = snapshot.usage;
    // Only when the provider reported usage: a row must not invent "0 tokens"
    // for an endpoint that says nothing, exactly like the frontend's own
    // `settleTurnStats`.
    let usage_meta = (usage.prompt_tokens + usage.completion_tokens > 0).then(|| {
        let mut meta = serde_json::json!({
            "duration_ms": (super::now_ms() - turn.started_at_ms).max(0),
            "prompt_tokens": usage.prompt_tokens,
            "completion_tokens": usage.completion_tokens,
            "total_tokens": usage.prompt_tokens + usage.completion_tokens,
        });
        if usage.cache_reported && usage.prompt_tokens > 0 {
            meta["cached_tokens"] = serde_json::json!(usage.cached_tokens);
            meta["hit_ratio"] = serde_json::json!(
                (usage.cached_tokens as f64 / usage.prompt_tokens as f64).clamp(0.0, 1.0)
            );
        }
        meta.to_string()
    });
    let status = transcript_status(turn.ending(), turn.is_cancelled());
    let reasoning = (!snapshot.reasoning.is_empty()).then_some(snapshot.reasoning.as_str());
    match crate::db::save_turn_transcript(
        state,
        &turn.session_id,
        &turn.turn_id,
        &snapshot.content,
        tool_calls.as_deref(),
        reasoning,
        injections.as_deref(),
        status,
        usage_meta.as_deref(),
    ) {
        // `Some(false)` is the healthy case: the webview stored this turn
        // before the row got here, and the row it stored is the one kept.
        Ok(Some(true)) => log(
            state,
            "INFO",
            format!(
                "turn transcript stored by the backend: session_id={}, turn_id={}",
                turn.session_id, turn.turn_id
            ),
        ),
        Ok(Some(false)) | Ok(None) => {}
        Err(err) => log(
            state,
            "WARN",
            format!(
                "could not store the turn transcript: session_id={}, error={err}",
                turn.session_id
            ),
        ),
    }
}

/// Tear down everything turn-scoped that the [`LlmTurn`] base owns or drives.
/// Silent when nothing existed.
pub(crate) async fn end_turn_cleanup(app: &AppHandle, turn: &LlmTurn) {
    let session_id = turn.session_id.as_str();
    let window_id = turn.window_id;
    // First, and before anything that can take seconds (serve verification
    // polls): the turn's own account of what it produced. `TurnEndGuard::finish`
    // calls this again on the unwind path, where cleanup never ran — the write
    // is idempotent, so the second call is silent.
    persist_transcript(&app.state::<AppState>(), turn);
    // The user may press Stop and send the next message before this turn has
    // finished unwinding. That newer turn owns the session by then, and its
    // background tasks and waiting chip belong to it — tearing them down here
    // killed exactly the work the user had just asked for. The newer turn runs
    // this cleanup of its own when it ends. Turns of OTHER sessions are never
    // a reason to skip: their state is keyed by their own session id.
    let superseded = app.state::<AppState>().turns.superseded(session_id, window_id);
    if superseded {
        log(
            &app.state::<AppState>(),
            "INFO",
            format!("turn ended (session {session_id}): a newer turn owns it now, leaving its state alone"),
        );
        // Except the MCP pool: it is this turn's own private process pool, not
        // session state, so the newer turn cannot be using it. `McpSession::Drop`
        // would kill it eventually; stopping it here is the explicit path and
        // leaves a log line saying the processes are gone.
        turn.shutdown_mcp(&app.state::<AppState>()).await;
        return;
    }

    // Background tool tasks are turn-scoped, exactly like serve processes: a
    // turn that ends (final answer, error or Stop) must not leave a runner
    // alive. `shutdown_session` sets every cancel flag — each runner then kills
    // its process tree — and drops the entries so nothing is injected into the
    // next turn.
    let removed = app
        .state::<AppState>()
        .background_tasks
        .shutdown_session(session_id);
    let removed_count = removed.len();
    // Broadcast a terminal snapshot for every dropped task *before*
    // `chat_completion` returns. The runner that dies now finds no entry to
    // report into, so this is the only thing that can flip the UI: without it
    // the panel keeps rendering the last `running` state forever and the
    // transcript row keeps offering a cancel button for a task that is gone.
    for snapshot in removed {
        crate::events::emit(&app, events::BACKGROUND_TASK_STATE, snapshot);
    }
    // The waiting chip is driven by `background-waiting`; zero it on every turn
    // end so a hold that was cut short (Stop, error, budget) cannot leave it
    // counting down a turn that no longer exists.
    crate::events::emit(
        &app,
        events::BACKGROUND_WAITING,
        events::BackgroundWaiting {
            session_id: session_id.to_string(),
            pending: 0,
            round: None,
        },
    );
    if removed_count > 0 {
        log(
            &app.state::<AppState>(),
            "INFO",
            format!("turn ended (session {session_id}): shut down {removed_count} background task(s)"),
        );
    }

    let session_id = session_id.to_string();
    // Only THIS session's serve processes: another conversation may still be
    // running and its servers belong to its own turn.
    let summary = tauri::async_runtime::spawn_blocking({
        let app = app.clone();
        let session_id = session_id.clone();
        move || {
            app.state::<AppState>()
                .serve_processes
                .shutdown_session(&session_id)
        }
    })
    .await
    .unwrap_or_else(|err| format!("Error: serve cleanup task failed: {err}"));

    if !summary.contains("No background serve processes") {
        log(
            &app.state::<AppState>(),
            "INFO",
            format!("turn ended (session {session_id}): {summary}"),
        );
    }

    // The base's private MCP pool: this turn's server processes die with it.
    // `McpSession::Drop` remains the safety net for unwind paths.
    turn.shutdown_mcp(&app.state::<AppState>()).await;
}

/// Unpublishes a turn's base and announces its end — on EVERY exit path.
///
/// `chat_completion` calls [`TurnEndGuard::finish`] once [`end_turn_cleanup`]
/// has returned. The `Drop` body is the backstop for a path that never reaches
/// it: a panic inside the turn (a tool's `unwrap`, an assertion, an index) or a
/// task aborted while it awaited. Without that backstop the registry kept a
/// dead base forever — the History panel showed a permanent Running badge,
/// Stop set a cancel flag nobody read any more, and the conversation produced
/// no output at all until the app restarted.
///
/// Not having a base in the registry is only half of what the webview needs:
/// the foreground settles its composer on a terminal `chat-done` /
/// `chat-error`, so a turn that unwinds without announcing one leaves it
/// streaming forever (no request, no Stop that can do anything, sleep no
/// longer blocked). The backstop therefore also announces the failure itself
/// when the base says nothing ever left.
pub(crate) struct TurnEndGuard {
    app: AppHandle,
    /// The base this guard ends. Everything the terminal `turn-state` carries
    /// lives on it, and `turn.announced()` is the only record of whether the
    /// webview was ever told the turn ended.
    turn: Arc<LlmTurn>,
    finished: bool,
}

impl TurnEndGuard {
    pub(crate) fn new(app: AppHandle, turn: Arc<LlmTurn>) -> Self {
        Self {
            app,
            turn,
            finished: false,
        }
    }

    /// Unpublish the base, then announce the end. Idempotent, and safe to call
    /// from `Drop` (the emit is best effort).
    pub(crate) fn finish(&mut self) {
        if self.finished {
            return;
        }
        self.finished = true;
        // Before the base is unpublished and long before the webview may have
        // written anything: the turn's own account of what it produced. Safe on
        // both paths — an explicit `finish` and the `Drop` backstop.
        persist_transcript(&self.app.state::<AppState>(), &self.turn);
        self.app
            .state::<AppState>()
            .turns
            .remove_if(self.turn.window_id);
        announce_end(&self.app, &self.turn);
    }
}

/// The tail every exit path shares: forget the on-disk ledger row and tell the
/// UI the turn is over.
///
/// Always after [`persist_transcript`]: an entry that disappears before its row
/// exists leaves a window in which the conversation looks idle with nothing on
/// disk to show for it.
fn announce_end(app: &AppHandle, turn: &LlmTurn) {
    let state = app.state::<AppState>();
    // Keyed by the turn id, so a winding-down turn erases only its own row: the
    // newer turn that took the session over keeps its own entry, and so does
    // every turn of another session.
    state.close_open_turn(&turn.turn_id);
    crate::events::emit(
        app,
        events::TURN_STATE,
        events::TurnState {
            session_id: turn.session_id.clone(),
            turn_id: turn.turn_id.clone(),
            running: false,
            started_at_ms: turn.started_at_ms,
            model: turn.model.clone(),
            reasoning_effort: turn.reasoning_effort(),
        },
    );
}

/// Finish a turn whose owning task disappeared (see
/// [`super::LlmTurn::is_abandoned`]), after the registry took its slot away.
///
/// Dropping the entry alone trades a leaked slot for a lost answer: the partial
/// reply that already streamed exists nowhere else, and the ledger row left
/// behind would make the NEXT launch explain an interruption this process
/// already knew about, while the History badge kept its running clock until a
/// sweep happened to look. So this runs the same tail the guard runs, minus
/// unpublishing — the registry did that on its way in.
pub(crate) fn reclaim_abandoned(turn: &LlmTurn) {
    let app = turn.app_handle();
    // The guard's order, minus unpublishing — the registry did that on its way
    // in: the row first, then the ledger and the event.
    persist_transcript(&app.state::<AppState>(), turn);
    announce_end(&app, turn);
}

impl Drop for TurnEndGuard {
    fn drop(&mut self) {
        // A turn that unwinds without announcing its end is invisible to the
        // webview: `streaming` stays set, the Stop button cancels nothing, the
        // conversation makes no request ever again — while the sleep lock the
        // turn held is already released. Announce the failure here, before the
        // base is unpublished, so the foreground settles instead of hanging.
        if !self.turn.announced() {
            log(
                &self.app.state::<AppState>(),
                "WARN",
                format!(
                    "turn ended without a terminal event, announcing a failure: session_id={}",
                    self.turn.session_id
                ),
            );
            self.turn.emit_error(TURN_INTERRUPTED);
        }
        self.finish();
    }
}

#[cfg(test)]
mod tests {
    use super::transcript_status;
    use crate::turn::TurnEnding;

    /// The three markers the transcript knows, and which ending earns which. The
    /// interesting case is a cancelled turn that also unwound: it is still a
    /// stop, so it must not read as a crash.
    #[test]
    fn a_stopped_turn_is_not_labelled_a_failure() {
        assert_eq!(transcript_status(TurnEnding::Answered, false), None);
        assert_eq!(transcript_status(TurnEnding::Answered, true), None);
        assert_eq!(transcript_status(TurnEnding::Failed, true), Some("stopped"));
        assert_eq!(
            transcript_status(TurnEnding::Unannounced, true),
            Some("stopped")
        );
        assert_eq!(
            transcript_status(TurnEnding::Unannounced, false),
            Some("interrupted")
        );
        assert_eq!(transcript_status(TurnEnding::Failed, false), Some("error"));
    }
}
