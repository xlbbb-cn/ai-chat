//! Commands for `chat` — thin forwarders to the domain modules.
//!
//! Keep the argument names identical to `src/api.ts`: they are the wire names.
//!
//! The commands that reach `AppState::db` (`get_session_model`,
//! `list_session_activity`) are `async` and run on the blocking pool through
//! [`crate::ipc::off_ui`]; the rest only touch in-memory registries and stay
//! sync.

use crate::llm_client::ChatMessage;
use crate::tools;
use crate::tools::todos;
use crate::turn::commands::InjectUserMessageResult;
use crate::AppState;
use tauri::AppHandle;
use tauri::State;

#[tauri::command]
pub(crate) async fn chat_completion(
    app: AppHandle,
    messages: Vec<ChatMessage>,
    skill_ids: Vec<String>,
    session_id: String,
    model_override: Option<String>,
    use_agents: Option<bool>,
    auto_plan: Option<bool>,
    embedded_agent_ids: Option<Vec<String>>,
    // Composer `#` sub-workspace of a NEW conversation: the folder this
    // session's file tools are confined to. The backend freezes it on the
    // session's first send (`session_meta.sub_workspace`); later turns pass
    // nothing and read the stored folder instead.
    sub_workspace: Option<String>,
    turn_id: Option<String>,
    // Where this turn's context ends in the stored transcript: the user row the
    // window has just written. `Some` means the backend reads the conversation
    // itself (see `turn_context`), which is what keeps a switch from loading —
    // and re-sending — a whole multi-megabyte history; `None` keeps the older
    // contract, where the caller hands over the messages it holds (the plugin
    // bridge).
    context_row_id: Option<i64>,
    // The turn was dictated in the voice capsule (`sendMessage(..., { voiceUser:
    // true })`). A voice-originated turn applies the humanization layer by
    // default and asks for a short reply — see `llm_complete::chat_completion`.
    voice_input: Option<bool>,
    state: State<'_, AppState>,
) -> Result<crate::llm_complete::StartOutcome, String> {
    crate::llm_complete::chat_completion(
        app,
        messages,
        skill_ids,
        session_id,
        model_override,
        use_agents,
        auto_plan,
        embedded_agent_ids,
        sub_workspace,
        turn_id,
        context_row_id,
        voice_input,
        // The webview's own turn: a Send in that conversation starts over.
        crate::llm_complete::Startup::Window,
        state,
    )
    .await
}

/// The model a conversation is pinned to — the one its first request froze
/// (`session_meta.model`), or `null` for a conversation that never sent one.
///
/// A restored session has no other way to learn its own model: the composer's
/// pick is per-window state, so without this a conversation reopened after a
/// restart would answer with the global default and look — to the pin rule in
/// `run_chat_turn` — like a mid-session switch.
#[tauri::command]
pub(crate) async fn get_session_model(
    session_id: String,
    app: AppHandle,
) -> Option<String> {
    crate::ipc::off_ui::db(&app, move |_, state| {
        state
            .db
            .lock()
            .ok()
            .and_then(|db| crate::db::get_session_model(&db, &session_id))
    })
    .await
}

/// The composer `#` sub-workspace a conversation is pinned to (workspace
/// relative), or `null` when it uses the whole workspace.
///
/// A reopened conversation has no other way to learn its own folder: the
/// composer's choice lives in this window's state, which a restart drops. The
/// value is read-only for the UI — it is frozen by the session's first send.
#[tauri::command]
pub(crate) async fn get_session_sub_workspace(
    session_id: String,
    app: AppHandle,
) -> Option<String> {
    crate::ipc::off_ui::db(&app, move |_, state| {
        state
            .db
            .lock()
            .ok()
            .and_then(|db| crate::db::get_sub_workspace(&db, &session_id))
    })
    .await
}

/// The `+agent` roles embedded into a conversation — the snapshot its first
/// send froze (`session_meta.embedded_roles`), empty for a conversation that
/// never embedded one.
///
/// The transcript draws them above the thinking card of the current turn's
/// answer. A reopened conversation has no other way to learn them: the
/// composer's `+token` choice is per-window state, which a restart drops.
#[tauri::command]
pub(crate) async fn get_session_embedded_roles(
    session_id: String,
    app: AppHandle,
) -> Vec<crate::db::EmbeddedRole> {
    crate::ipc::off_ui::db(&app, move |_, state| {
        state
            .db
            .lock()
            .map(|db| crate::db::get_embedded_roles(&db, &session_id))
            .unwrap_or_default()
    })
    .await
}

#[tauri::command]
pub(crate) fn stop_chat_completion(
    app: AppHandle,
    session_id: String,
    state: State<'_, AppState>,
) -> bool {
    crate::turn::commands::stop_chat_completion(app, state, session_id)
}

#[tauri::command]
pub(crate) fn list_active_turns(state: State<'_, AppState>) -> Vec<crate::turn::ActiveTurnInfo> {
    crate::turn::commands::list_active_turns(state)
}

/// The graceful half of the Stop button: end this session's turn at its next
/// request boundary with a progress summary instead of tearing it down now.
/// `false` = no turn (or one that is already being cancelled).
#[tauri::command]
pub(crate) fn request_turn_stop_summary(
    app: AppHandle,
    session_id: String,
    state: State<'_, AppState>,
) -> bool {
    crate::turn::commands::request_turn_stop_summary(app, state, session_id)
}

/// What every conversation of this workspace is doing right now: the running
/// turn, the files it holds, the ones it touched a moment ago, and its
/// background / timer / todo load. Shared by the History panel and the chat
/// header; `viewer` marks which row is this window's session.
#[tauri::command]
pub(crate) async fn list_session_activity(
    app: AppHandle,
    viewer: Option<String>,
) -> Vec<crate::tools::session_activity::SessionActivityView> {
    crate::ipc::off_ui::db(&app, move |app, state| {
        crate::tools::session_activity::snapshot(app, &state, viewer.as_deref())
    })
    .await
}

#[tauri::command]
pub(crate) fn get_turn_snapshot(
    session_id: String,
    state: State<'_, AppState>,
) -> Option<crate::turn::TurnSnapshot> {
    crate::turn::commands::get_turn_snapshot(session_id, state)
}

#[tauri::command]
pub(crate) fn inject_user_message(
    session_id: String,
    id: String,
    text: String,
    state: State<'_, AppState>,
) -> InjectUserMessageResult {
    crate::turn::commands::inject_user_message(session_id, id, text, state)
}

#[tauri::command]
pub(crate) fn confirm_command(
    app: AppHandle,
    state: State<'_, AppState>,
    request_id: String,
    confirmed: bool,
    username: Option<String>,
    password: Option<String>,
) {
    crate::confirm_command(app, state, request_id, confirmed, username, password)
}

#[tauri::command]
pub(crate) fn todo_ask_reply(
    app: AppHandle,
    state: State<'_, AppState>,
    request_id: String,
    answers: Option<Vec<todos::TodoAskAnswer>>,
) {
    crate::todo_ask_reply(app, state, request_id, answers)
}

#[tauri::command]
pub(crate) fn get_pending_todo_ask(
    state: State<'_, AppState>,
    session_id: Option<String>,
) -> Option<serde_json::Value> {
    crate::get_pending_todo_ask(state, session_id)
}

#[tauri::command]
pub(crate) fn get_pending_todo_asks(state: State<'_, AppState>) -> Vec<serde_json::Value> {
    crate::get_pending_todo_asks(state)
}

#[tauri::command]
pub(crate) fn get_pending_confirm(
    state: State<'_, AppState>,
    session_id: Option<String>,
) -> Option<serde_json::Value> {
    crate::get_pending_confirm(state, session_id)
}

#[tauri::command]
pub(crate) fn get_pending_confirms(state: State<'_, AppState>) -> Vec<serde_json::Value> {
    crate::get_pending_confirms(state)
}

#[tauri::command]
pub(crate) fn get_active_todo_list(
    app: AppHandle,
    session_id: String,
) -> Result<Option<todos::TodoListSummary>, String> {
    crate::get_active_todo_list(app, session_id)
}

#[tauri::command]
pub(crate) fn list_background_tasks(
    session_id: Option<String>,
    state: State<'_, AppState>,
) -> Vec<tools::background::BackgroundTaskSnapshot> {
    crate::list_background_tasks(session_id, state)
}

#[tauri::command]
pub(crate) fn cancel_background_task(
    task_id: String,
    state: State<'_, AppState>,
) -> Result<tools::background::BackgroundTaskSnapshot, String> {
    crate::cancel_background_task(task_id, state)
}
