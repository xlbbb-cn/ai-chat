use serde_json::{json, Value};
use tauri::Manager;

use crate::plugins::LOG_WARN;
use super::args::*;

// ─── Native verbs ───────────────────────────────────────────────────────────

/// `chat.messages` — one session in the shape a turn sends upstream.
///
/// This is the read a plugin actually wants: `load_session_messages` hands back
/// storage rows (JSON-in-a-string columns, `dbId`s, display metadata), which is
/// fine for a log viewer and wrong for anything that reasons about a
/// conversation.
///
/// Paged: `limit` (default 200, at most 2000) newest messages; `before` is a
/// row id from `oldest_id` of the previous page. `has_more` says whether an
/// earlier page exists. A whole conversation is several calls, not one.
pub(super) fn chat_messages(caller: &Caller, args: &Args) -> Result<Value, String> {
    let session_id: String = args.req("session_id")?;
    let (limit, before) = super::catalog::page_args(args, super::catalog::HISTORY_DEFAULT_ROWS)?;
    let records = crate::db::load_session_messages(session_id.clone(), caller.state()?)?;
    let total = records.len();
    // The first row's id: a page that filled its limit still has an earlier
    // page iff its oldest row is not the conversation's first.
    let first_id = records.first().map(|row| row.id);
    // Newest `limit` rows below `before`, in stored order — the same page
    // `load_session_messages` hands a plugin, in the model-facing shape.
    let page = super::catalog::take_newest(records, limit, before);
    let oldest_id = page.first().map(|row| row.id);
    let messages = crate::turn_context::build_messages(&page);
    let has_more = oldest_id.zip(first_id).map_or(false, |(oldest, first)| oldest > first);
    Ok(json!({
        "session_id": session_id,
        "count": messages.len(),
        "total": total,
        "limit": limit,
        "oldest_id": oldest_id,
        "has_more": has_more,
        "messages": messages,
    }))
}

/// `chat.new` — create a session, or name one that already exists.
///
/// The window mints the id itself (`crypto.randomUUID()`) and the session exists
/// from the first stored row; `update_session_meta` upserts, so this is the same
/// act from the plugin side, with the title in the same step. A caller that
/// already has an id passes it and only sets the title.
pub(super) fn chat_new(caller: &Caller, args: &Args) -> Result<Value, String> {
    let session_id = match args.opt::<String>("session_id")? {
        Some(id) if !id.trim().is_empty() => id,
        _ => uuid::Uuid::new_v4().to_string(),
    };
    let title: Option<String> = args.opt("title")?;
    crate::db::update_session_meta(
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
/// exactly what [`crate::turn_context::parse_stored_content`] reads back,
/// so a plugin's image message renders like a window-sent one.
pub(super) fn chat_append(caller: &Caller, args: &Args) -> Result<Value, String> {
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
    crate::db::update_session_meta(
        session_id.clone(),
        None,
        None,
        None,
        caller.state()?,
    )?;
    let row_id = crate::db::save_history(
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
pub(super) fn chat_send(caller: &Caller, args: &Args) -> Result<Value, String> {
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
            // A plugin's turn runs in the whole workspace: the `#`
            // sub-workspace is a composer choice, and a session that already
            // carries one keeps reading it from `session_meta`.
            None,
            Some(turn_for_task.clone()),
            // The bridge assembled the transcript itself above (`prepare_send`
            // just read it): hand it over rather than make the backend read the
            // same rows again.
            None,
            // Not a voice-capsule turn: the plugin bridge has no microphone.
            None,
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
                session_id: Some(session_for_task.clone()),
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
/// [`crate::turn_context::parse_stored_content`] reads back, so an array
/// renders like a window-sent message.
pub(super) fn content_text(content: &Value) -> Result<String, String> {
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
pub(super) fn owns_turn(turn_id: &str, plugin: &str) -> bool {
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
pub(super) fn append_to_running_turn(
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
pub(super) fn write_send(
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
    crate::db::update_session_meta(
        session_id.to_string(),
        title,
        None,
        None,
        caller.state()?,
    )?;
    let row_id = crate::db::save_history(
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
    Ok((row_id, crate::turn_context::build_messages(&records)))
}

/// A session's title from its first message: the first 40 characters, an
/// ellipsis when there was more. Same shape the window's own history list shows.
pub(super) fn title_from(text: &str, fallback: &str) -> String {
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
pub(super) fn chat_stop(caller: &Caller, args: &Args) -> Result<Value, String> {
    let session_id: String = args.req("session_id")?;
    let stopped = crate::ipc::chat::stop_chat_completion(
        caller.app()?.clone(),
        session_id.clone(),
        caller.state()?,
    );
    Ok(json!({ "session_id": session_id, "stopped": stopped }))
}
