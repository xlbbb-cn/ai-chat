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

/// Why a turn was refused a slot.
///
/// Typed, because the answer decides what the caller does next: an `Admission`
/// refusal is transient — retry once a slot frees up — while `Busy` is a
/// conversation that must be left alone. Reporting both as one opaque `String`
/// forced every caller to read the message text to tell them apart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Every slot under `max_concurrent_turns` is taken.
    Admission { running: usize, limit: u32 },
    /// The session already runs a turn and this caller must not supersede it.
    Busy,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::Admission { limit, .. } => write!(
                f,
                "Too many conversations are running at once (limit {limit}). \
                 Wait for one to finish, stop it, or raise the limit in Settings → Advanced."
            ),
            // The prefix is the wire contract: a caller outside the window
            // matches on it instead of on prose (see `SESSION_BUSY`).
            Refusal::Busy => write!(
                f,
                "{SESSION_BUSY}: a turn is already running in this session"
            ),
        }
    }
}

/// Why [`TurnRegistry::begin`] produced no turn.
#[derive(Clone, Debug)]
pub enum StartRefused {
    /// A rule said no: nothing ran, nothing was superseded, nothing to clean up.
    Refused(Refusal),
    /// The registry itself could not be read.
    Internal(String),
}

impl std::fmt::Display for StartRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StartRefused::Refused(refusal) => refusal.fmt(f),
            StartRefused::Internal(err) => f.write_str(err),
        }
    }
}

/// Admission decision of the registry: a turn of a session that already runs
/// one supersedes it (always admitted, no new slot); a brand-new session needs
/// a free slot under the concurrency limit (`0` = unlimited).
fn admission(same_session: bool, running: usize, max_concurrent: u32) -> Result<(), Refusal> {
    if same_session {
        return Ok(());
    }
    let limit = max_concurrent.min(MAX_CONCURRENT_TURNS);
    if limit > 0 && running as u32 >= limit {
        return Err(Refusal::Admission { running, limit });
    }
    Ok(())
}

/// Drop the entries nothing can finish any more (see `LlmTurn::is_abandoned`)
/// and say so in the app log.
///
/// Run on the admission path — the one moment a slot is wanted — so the
/// registry heals itself instead of needing a sweeper that would have to poll
/// every turn. An abandoned entry costs a concurrency slot for the rest of the
/// session, and the symptom (new conversations refused while nothing runs) says
/// nothing about the cause, which is why the reclaim is logged by name.
///
/// The registry lock is held here and the only other lock taken is the entry's
/// own liveness token — never the database (the db layer reads the registry,
/// so the reverse order would be an inversion).
fn reap_abandoned(map: &mut HashMap<String, Arc<LlmTurn>>) {
    let lost: Vec<(String, String)> = map
        .iter()
        .filter(|(_, turn)| turn.is_abandoned())
        .map(|(session, turn)| (session.clone(), turn.turn_id.clone()))
        .collect();
    if lost.is_empty() {
        return;
    }
    let app = map.values().next().map(|turn| turn.app_handle());
    for (session, _) in &lost {
        map.remove(session);
    }
    let sessions: Vec<&str> = lost.iter().map(|(session, _)| session.as_str()).collect();
    if let Some(app) = app {
        log_reclaimed(&app, &sessions);
    }
}

/// One WARN line per reclaim pass: which conversations, and why it happened.
fn log_reclaimed(app: &AppHandle, sessions: &[&str]) {
    use tauri::Manager;
    let Some(state) = app.try_state::<crate::AppState>() else {
        return;
    };
    let Ok(logger) = state.logger.lock() else {
        return;
    };
    logger.log(
        "WARN",
        &format!(
            "Reclaimed {} abandoned turn(s): session_id={} — their owning task ended \
             without cleanup, so the entry would have held a concurrency slot forever",
            sessions.len(),
            sessions.join(",")
        ),
    );
}

/// Stable error prefix for "this session already runs a turn".
///
/// A caller *outside* the window (the IPC bridge, a background pass) must not
/// supersede the user's turn: the answer is an error it can match on, not a
/// silent takeover. A prefix, so the message can still explain itself.
pub const SESSION_BUSY: &str = "session_busy";

/// Terminal message of a turn that a newer turn of the same session replaced.
///
/// The superseded turn stops at its next boundary, which can be a foreground
/// tool or a confirmation wait away; announcing it here is what keeps that
/// window from showing a live bubble and a Stop button pointing at nothing.
pub const SUPERSEDED: &str =
    "A newer turn started in this conversation, so this reply stopped.";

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
) -> Result<(), Refusal> {
    if session_running {
        return Err(Refusal::Busy);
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
    ) -> Result<Arc<LlmTurn>, StartRefused> {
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
            .map_err(|_| StartRefused::Internal("turn registry lock poisoned".to_string()))?;
        reap_abandoned(&mut map);
        if let Some(previous) = map.get(session_id) {
            previous.stop();
            // Tell the superseded window now instead of letting it guess: its
            // cancel flag only takes effect at the next boundary, and its own
            // terminal event may still be a tool call away. A frontend settles
            // a turn once, so the late `chat-done` is ignored there.
            previous.emit_error(SUPERSEDED);
        } else {
            admission(false, map.len(), max_concurrent).map_err(StartRefused::Refused)?;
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
    ) -> Result<Arc<LlmTurn>, StartRefused> {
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
            .map_err(|_| StartRefused::Internal("turn registry lock poisoned".to_string()))?;
        reap_abandoned(&mut map);
        admission_exclusive(map.contains_key(session_id), map.len(), max_concurrent)
            .map_err(StartRefused::Refused)?;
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
        assert_eq!(err, Refusal::Admission { running: 4, limit: 4 });
        assert!(err.to_string().contains("limit 4"), "{err}");
        // 0 means unlimited; the hard ceiling clamps a hand-edited config.
        assert!(admission(false, 100, 0).is_ok());
        let err = admission(false, 16, 999).unwrap_err();
        assert_eq!(err, Refusal::Admission { running: 16, limit: 16 });
        assert!(err.to_string().contains("limit 16"), "{err}");
    }

    /// The three ownership rules, at the decision point `chat.send` relies on:
    /// a free session is admitted, a running one is `session_busy` (never
    /// superseded), and an outside turn still respects the concurrency limit.
    #[test]
    fn exclusive_admission_refuses_a_running_session_instead_of_superseding_it() {
        assert!(admission_exclusive(false, 0, 4).is_ok());
        assert!(admission_exclusive(false, 3, 4).is_ok());

        let err = admission_exclusive(true, 0, 4).unwrap_err();
        assert_eq!(err, Refusal::Busy);
        assert!(err.to_string().starts_with(SESSION_BUSY), "{err}");
        assert!(err.to_string().contains("already running"), "{err}");
        // Busy wins over the limit: a plugin retrying a busy session must not
        // be told to raise a setting.
        let err = admission_exclusive(true, 99, 4).unwrap_err();
        assert_eq!(err, Refusal::Busy);

        // A free session still needs a slot.
        let err = admission_exclusive(false, 4, 4).unwrap_err();
        assert_eq!(err, Refusal::Admission { running: 4, limit: 4 });
        assert!(admission_exclusive(false, 100, 0).is_ok());
    }

    /// A turn whose task is gone must not keep its slot: it would be counted by
    /// every later admission until the app exits, and the only symptom would be
    /// "too many conversations are running" with nothing running.
    #[test]
    fn an_abandoned_entry_is_reclaimable_but_a_reservation_and_a_live_task_are_not() {
        // Published, task not started yet (a reservation): the base holds the
        // token, so this is alive — never reclaim it.
        assert!(!super::super::entry_is_abandoned(true, false));
        // Claimed, and the task still holds it: a running turn.
        assert!(!super::super::entry_is_abandoned(false, true));
        // Both alive at once cannot happen, but must never read as dead.
        assert!(!super::super::entry_is_abandoned(true, true));
        // Claimed and the token is gone: nothing will ever finish this turn.
        assert!(super::super::entry_is_abandoned(false, false));
    }
}