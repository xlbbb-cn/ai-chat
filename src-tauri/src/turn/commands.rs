//! IPC-facing operations on the turn family: stop, inject, list, snapshot.
//!
//! `ipc/chat.rs` forwards here; the bodies live with the class they operate
//! on instead of in `lib.rs`.

use serde::Serialize;
use tauri::{AppHandle, State};

use super::progress::TurnSnapshot;
use super::registry::ActiveTurnInfo;
use crate::{events, tools, AppState};

#[derive(Serialize)]
pub struct InjectUserMessageResult {
    /// `false` → no turn is running for this session (or its inbox already
    /// closed); the UI sends the text as a normal next-turn message instead
    /// of leaving it in the inbox.
    pub accepted: bool,
}

/// Stop one session's turn (the Stop button). Several sessions can run at
/// once, so Stop is addressed by session id; a session without a running turn
/// is a no-op (the next turn installs its own flag anyway).
pub(crate) fn stop_chat_completion(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
) -> bool {
    // The base this click stops, read before the cancel: a newer turn may take
    // the session over while this one unwinds, and the terminal event below has
    // to name the turn the user actually stopped.
    let stopping = state.turns.get(&session_id);
    // `false` = no turn was published for this session. The UI uses that to
    // drop a badge whose turn is already gone instead of pressing Stop into an
    // empty registry forever. The teardown below still runs: whatever a dying
    // turn left behind (background tasks, a hold, a half-done plan) must go.
    let found = state.turns.cancel(&session_id);
    // Tell the interface the turn is over NOW, not when it finishes unwinding.
    // Cancel only raises a flag the turn polls at its next loop boundary, and
    // the boundary it can be sitting in is minutes wide — a provider response to
    // a large request, a foreground tool call. Until this event the History
    // badge (fed by `list_active_turns`), its running clock and the snapshot a
    // window re-attaches to all kept reporting the turn as running, while the
    // composer was already back to Send. The turn's own terminal event repeats
    // this payload; the webview settles an entry once, so the repeat is a no-op.
    if let Some(turn) = stopping.filter(|_| found) {
        crate::events::emit(&app, events::TURN_STATE, turn.turn_state(false));
    }
    // Background tasks must die immediately, not at the next loop iteration:
    // a foreground tool may still be blocking the turn. Only this session's
    // tasks are touched.
    let cancelled = state.background_tasks.cancel_session(&session_id);
    // Broadcast before the turn unwinds. Stop is the one path where the
    // turn-end teardown may drop the entry before the runner can report it,
    // so the UI would otherwise keep the row (and its cancel button) alive
    // for a task that is already dying.
    for snapshot in &cancelled {
        crate::events::emit(&app, events::BACKGROUND_TASK_STATE, snapshot.clone());
    }
    crate::events::emit(
        &app,
        events::BACKGROUND_WAITING,
        events::BackgroundWaiting {
            session_id: session_id.clone(),
            pending: 0,
            round: None,
        },
    );
    if !cancelled.is_empty() {
        let count = cancelled.len();
        let _ = state.logger.lock().map(|logger| {
            logger.log(
                "INFO",
                &format!(
                    "Stop pressed: cancelled {count} background task(s) of session {session_id}"
                ),
            );
        });
    }
    // The plan is not running any more. While the `todos` tool is enabled the
    // unfinished list is archived and a fresh empty one activated, so the panel
    // hides, the next prompt carries no todo block and the goal loop has
    // nothing to resume. With the tool disabled the list is left for a later
    // re-enable; only the `in_progress` item, which would otherwise claim that
    // work is still underway, goes back to `pending`.
    let todos_enabled = todos_tool_enabled(&state);
    let plan_update = if todos_enabled {
        tools::todos::archive_on_stop(&app, &session_id)
    } else {
        tools::todos::settle_interrupted(&app, &session_id)
    };
    match plan_update {
        Ok(Some(summary)) => {
            let _ = state.logger.lock().map(|logger| {
                logger.log(
                    "INFO",
                    &format!(
                        "Stop pressed: {} todo plan of session {session_id}",
                        if todos_enabled { "archived the" } else { "settled the" }
                    ),
                );
            });
            crate::events::emit(
                &app,
                events::TODO_STATE,
                serde_json::json!({
                    // `TodoList.tsx` treats a summary in `todo_list_changed` as
                    // the new active list (here: empty, which hides the panel).
                    "type": if todos_enabled { "todo_list_changed" } else { "todo_state" },
                    "list_id": summary.list_id,
                    "session_id": summary.session_id,
                    "summary": &summary,
                }),
            );
        }
        Ok(None) => {}
        Err(err) => {
            let _ = state.logger.lock().map(|logger| {
                logger.log(
                    "WARN",
                    &format!(
                        "Stop pressed: could not update the todo list of session {session_id}: {err}"
                    ),
                );
            });
        }
    }
    found
}

/// Whether the `todos` tool is offered to the model in this configuration.
///
/// The tools panel stores the id as `todo_list`, while `tools/schema.rs` also
/// accepts the legacy `todo` alias; checking both keeps the Stop behaviour in
/// step with what the model is actually given. A poisoned config lock counts as
/// disabled, which keeps the conservative settle path.
fn todos_tool_enabled(state: &AppState) -> bool {
    state
        .config
        .lock()
        .map(|config| {
            config
                .effective_tools()
                .iter()
                .any(|tool| tool == "todo_list" || tool == "todo")
        })
        .unwrap_or(false)
}

/// Push a message into the turn that is currently running for this session,
/// so it reaches the model at the next request boundary (i.e. before the next
/// tool round or the final answer) instead of waiting for the turn to end.
///
/// Returns `accepted: false` when no turn is running for this session — the
/// UI then sends the text as a normal next-turn message, which is the only
/// other safe option: a turn that already finished will never make another
/// request, so an item left here would be drained by an unrelated later turn.
pub(crate) fn inject_user_message(
    session_id: String,
    id: String,
    text: String,
    state: State<'_, AppState>,
) -> InjectUserMessageResult {
    let accepted = state
        .turns
        .get(&session_id)
        .map(|turn| turn.inject(id, text))
        .unwrap_or(false);
    InjectUserMessageResult { accepted }
}

/// The turns currently executing in this window, oldest first — the History
/// panel's "running" badge source. A session switch never stops a turn, so the
/// panel needs this to mark the conversations that are still working.
pub(crate) fn list_active_turns(state: State<'_, AppState>) -> Vec<ActiveTurnInfo> {
    state.turns.list()
}

/// Live snapshot of one session's running turn (content, reasoning, settled
/// tool rows, delivered injections, usage totals), or `None` when the session
/// has no turn executing. The frontend re-attaches to a background turn with
/// this when the user switches back to it.
pub(crate) fn get_turn_snapshot(
    session_id: String,
    state: State<'_, AppState>,
) -> Option<TurnSnapshot> {
    state.turns.snapshot(&session_id)
}
