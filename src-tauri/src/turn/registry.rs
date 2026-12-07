//! [`TurnRegistry`]: the running [`super::LlmTurn`] bases of one window,
//! keyed by session id.
//!
//! A new turn in the SAME session supersedes the old one (the previous cancel
//! flag goes permanently `true`, so a winding-down turn exits instead of
//! resurrecting); a turn in another session is never touched. The registry is
//! the source of truth for the History panel's running badge
//! (`list_active_turns` + the `turn-state` event) and for the snapshot a
//! webview re-attaches to (`get_turn_snapshot`).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde::Serialize;
use tauri::AppHandle;

use super::progress::TurnSnapshot;
use super::LlmTurn;
use crate::AppConfig;

/// Hard ceiling for `max_concurrent_turns`; configured values are clamped.
pub const MAX_CONCURRENT_TURNS: u32 = 16;
/// Default written into a fresh `config.json`.
pub const DEFAULT_MAX_CONCURRENT_TURNS: u32 = 4;

// `serde(default = "…")` needs a function path, not a constant.
pub fn default_max_concurrent_turns() -> u32 {
    DEFAULT_MAX_CONCURRENT_TURNS
}

/// One row of `list_active_turns` — everything the History badge needs.
#[derive(Debug, Clone, Serialize)]
pub struct ActiveTurnInfo {
    pub session_id: String,
    pub turn_id: String,
    pub model: String,
    /// Thinking depth the turn runs with; absent = the provider default.
    /// Frozen with the turn's config, so it is what the request sends.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<String>,
    pub started_at_ms: i64,
    pub phase: String,
}

/// Admission decision of the registry: a turn of a session that already runs
/// one supersedes it (always admitted, no new slot); a brand-new session needs
/// a free slot under the concurrency limit (`0` = unlimited).
fn admission(same_session: bool, running: usize, max_concurrent: u32) -> Result<(), String> {
    if same_session {
        return Ok(());
    }
    let limit = max_concurrent.min(MAX_CONCURRENT_TURNS);
    if limit > 0 && running as u32 >= limit {
        return Err(format!(
            "Too many conversations are running at once (limit {limit}). \
             Wait for one to finish, stop it, or raise the limit in Settings → Advanced."
        ));
    }
    Ok(())
}

/// Stable error prefix for "this session already runs a turn".
///
/// A caller *outside* the window (the IPC bridge, a background pass) must not
/// supersede the user's turn: the answer is an error it can match on, not a
/// silent takeover. A prefix, so the message can still explain itself.
pub const SESSION_BUSY: &str = "session_busy";

/// The exclusive variant of [`admission`]: a session that already runs a turn
/// is refused, not superseded.
///
/// Split out from [`TurnRegistry::begin_exclusive`] so the rule can be tested
/// without an `AppHandle` — the atomicity (check and insert under one lock, no
/// `await` between) is by construction in the caller, the *decision* is here.
fn admission_exclusive(
    session_running: bool,
    running: usize,
    max_concurrent: u32,
) -> Result<(), String> {
    if session_running {
        return Err(format!(
            "{SESSION_BUSY}: a turn is already running in this session"
        ));
    }
    admission(false, running, max_concurrent)
}

#[derive(Default)]
pub struct TurnRegistry {
    inner: Mutex<HashMap<String, Arc<LlmTurn>>>,
}

impl TurnRegistry {
    /// Construct and publish the base for a new turn. The configuration is
    /// frozen into the base here — the turn never re-reads live config.
    ///
    /// Refuses the turn when the concurrency limit is spent; a superseding
    /// turn of the same session does not count as a new slot.
    pub fn begin(
        &self,
        app: AppHandle,
        session_id: &str,
        window_id: u64,
        turn_id: &str,
        model: &str,
        config: AppConfig,
        max_concurrent: u32,
    ) -> Result<Arc<LlmTurn>, String> {
        let turn = Arc::new(LlmTurn::new(
            app,
            session_id,
            window_id,
            turn_id,
            model,
            config,
        ));
        let mut map = self
            .inner
            .lock()
            .map_err(|_| "turn registry lock poisoned".to_string())?;
        if let Some(previous) = map.get(session_id) {
            previous.stop();
        } else {
            admission(false, map.len(), max_concurrent)?;
        }
        map.insert(session_id.to_string(), turn.clone());
        Ok(turn)
    }

    /// Construct and publish the base for a turn that must **not** supersede a
    /// running one — a turn started from outside the window.
    ///
    /// [`Self::begin`] is the window's entry point and answers "start over in
    /// this session"; here the answer is "the session is busy, come back
    /// later". Check and insert share one lock, so two outsiders racing for the
    /// same free session cannot both win — which is why the caller cannot write
    /// this as `is_active()` followed by `begin()`. The concurrency limit still
    /// applies.
    ///
    /// The published base is a **reservation**: the caller either keeps it (the
    /// maintenance pass does) or hands the session to `chat_completion`, whose
    /// own `begin()` supersedes it — same session, so no slot is spent twice
    /// and nobody can have taken the session in between.
    pub fn begin_exclusive(
        &self,
        app: AppHandle,
        session_id: &str,
        window_id: u64,
        turn_id: &str,
        model: &str,
        config: AppConfig,
        max_concurrent: u32,
    ) -> Result<Arc<LlmTurn>, String> {
        let turn = Arc::new(LlmTurn::new(
            app,
            session_id,
            window_id,
            turn_id,
            model,
            config,
        ));
        let mut map = self
            .inner
            .lock()
            .map_err(|_| "turn registry lock poisoned".to_string())?;
        admission_exclusive(map.contains_key(session_id), map.len(), max_concurrent)?;
        map.insert(session_id.to_string(), turn.clone());
        Ok(turn)
    }

    /// Drop the session's entry when it is still the turn with `turn_id`.
    ///
    /// Cleanup for a caller that reserved a session with
    /// [`Self::begin_exclusive`] and then failed before — or inside — the turn
    /// meant to replace the reservation. A different `turn_id` means the
    /// session has since moved on to someone else's turn, which is never ours
    /// to remove.
    pub fn release(&self, session_id: &str, turn_id: &str) -> bool {
        let Ok(mut map) = self.inner.lock() else {
            return false;
        };
        match map.get(session_id) {
            Some(turn) if turn.turn_id == turn_id => {
                map.remove(session_id);
                true
            }
            _ => false,
        }
    }

    /// Stop the session's running turn (Stop button). Returns whether a turn
    /// was found.
    pub fn cancel(&self, session_id: &str) -> bool {
        match self.inner.lock() {
            Ok(map) => map
                .get(session_id)
                .map(|turn| {
                    turn.stop();
                })
                .is_some(),
            Err(_) => false,
        }
    }

    /// Remove the entry whose window id is `window_id`, if it is still the
    /// published one. A winding-down turn must never remove a newer turn that
    /// already took the session over. Returns the removed base.
    pub fn remove_if(&self, window_id: u64) -> Option<Arc<LlmTurn>> {
        let mut map = self.inner.lock().ok()?;
        let session = map
            .iter()
            .find(|(_, turn)| turn.window_id == window_id)
            .map(|(session, _)| session.clone())?;
        map.remove(&session)
    }

    pub fn get(&self, session_id: &str) -> Option<Arc<LlmTurn>> {
        self.inner.lock().ok()?.get(session_id).cloned()
    }

    pub fn is_active(&self, session_id: &str) -> bool {
        self.inner
            .lock()
            .map(|map| map.contains_key(session_id))
            .unwrap_or(false)
    }

    /// Whether the session has a turn that is still producing output: a
    /// registered turn whose end has not been announced to the webview yet.
    ///
    /// [`Self::is_active`] cannot answer this. `chat-done` is emitted from inside
    /// the turn, and the entry here only goes away afterwards, once
    /// [`super::end_turn_cleanup`] and the guard's `finish` have run. Editing or
    /// retrying a transcript during that cleanup window is legitimate — the model
    /// is finished and the interface is writing the row — while doing it while
    /// tokens are still arriving is not, so those callers ask here.
    pub fn streaming(&self, session_id: &str) -> bool {
        self.get(session_id)
            .map(|turn| !turn.announced())
            .unwrap_or(false)
    }

    pub fn any(&self) -> bool {
        self.inner
            .lock()
            .map(|map| !map.is_empty())
            .unwrap_or(false)
    }

    /// Whether a newer turn already owns `session_id` — the winding-down turn
    /// must then leave the session's background tasks and serve processes
    /// alone (they belong to the newer turn).
    pub fn superseded(&self, session_id: &str, window_id: u64) -> bool {
        self.inner
            .lock()
            .ok()
            .and_then(|map| map.get(session_id).map(|turn| turn.window_id > window_id))
            .unwrap_or(false)
    }

    /// Running turns, oldest first — the History panel's badge source.
    pub fn list(&self) -> Vec<ActiveTurnInfo> {
        let Ok(map) = self.inner.lock() else {
            return Vec::new();
        };
        let mut turns: Vec<ActiveTurnInfo> = map.values().map(|turn| turn.info()).collect();
        turns.sort_by_key(|turn| turn.started_at_ms);
        turns
    }

    /// Full live snapshot of one session's running turn, or `None`.
    pub fn snapshot(&self, session_id: &str) -> Option<TurnSnapshot> {
        Some(self.get(session_id)?.snapshot())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admission_supersedes_same_session_but_limits_new_ones() {
        // A same-session turn always supersedes, even at the limit.
        assert!(admission(true, 4, 4).is_ok());
        // New sessions need a free slot.
        assert!(admission(false, 3, 4).is_ok());
        let err = admission(false, 4, 4).unwrap_err();
        assert!(err.contains("limit 4"), "{err}");
        // 0 means unlimited; the hard ceiling clamps a hand-edited config.
        assert!(admission(false, 100, 0).is_ok());
        let err = admission(false, 16, 999).unwrap_err();
        assert!(err.contains("limit 16"), "{err}");
    }

    /// The three ownership rules, at the decision point `chat.send` relies on:
    /// a free session is admitted, a running one is `session_busy` (never
    /// superseded), and an outside turn still respects the concurrency limit.
    #[test]
    fn exclusive_admission_refuses_a_running_session_instead_of_superseding_it() {
        assert!(admission_exclusive(false, 0, 4).is_ok());
        assert!(admission_exclusive(false, 3, 4).is_ok());

        let err = admission_exclusive(true, 0, 4).unwrap_err();
        assert!(err.starts_with(SESSION_BUSY), "{err}");
        assert!(err.contains("already running"), "{err}");
        // Busy wins over the limit: a plugin retrying a busy session must not
        // be told to raise a setting.
        let err = admission_exclusive(true, 99, 4).unwrap_err();
        assert!(err.starts_with(SESSION_BUSY), "{err}");

        // A free session still needs a slot.
        let err = admission_exclusive(false, 4, 4).unwrap_err();
        assert!(err.contains("limit 4"), "{err}");
        assert!(admission_exclusive(false, 100, 0).is_ok());
    }
}