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

/// Take the entries nothing can finish any more (see `LlmTurn::is_abandoned`)
/// out of the map and hand them to the caller.
///
/// Run on the admission path — the one moment a slot is wanted — so the
/// registry heals itself instead of needing a sweeper that would have to poll
/// every turn. An abandoned entry costs a concurrency slot for the rest of the
/// session, and the symptom (new conversations refused while nothing runs) says
/// nothing about the cause, which is why the reclaim is logged by name.
///
/// Only the map is touched here, and the only other lock taken is the entry's
/// own liveness token: finishing the turn ([`reclaim_abandoned`]) writes to the
/// database, which the db layer does under the registry lock, so it has to
/// happen after the caller released it.
fn reap_abandoned(map: &mut HashMap<String, Arc<LlmTurn>>) -> Vec<Arc<LlmTurn>> {
    let mut lost = Vec::new();
    map.retain(|_, turn| {
        if turn.is_abandoned() {
            lost.push(turn.clone());
            false
        } else {
            true
        }
    });
    lost
}

/// Finish the turns a vanished task left behind, now that the slot is free.
///
/// Dropping the entry alone would trade a leaked slot for a lost answer: the
/// partial reply that had already streamed exists nowhere else, the on-disk
/// ledger row would make the NEXT launch explain an interruption this process
/// knew about, and the History badge would keep its running clock until a
/// sweep happened to look. So the reclaim runs the same tail the guard would
/// have run (see [`super::lifecycle::reclaim_abandoned`]).
fn reclaim_abandoned(turns: Vec<Arc<LlmTurn>>) {
    if turns.is_empty() {
        return;
    }
    let sessions: Vec<&str> = turns
        .iter()
        .map(|turn| turn.session_id.as_str())
        .collect();
    log_reclaimed(&turns[0].app_handle(), &sessions);
    for turn in &turns {
        super::lifecycle::reclaim_abandoned(turn);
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

/// What a caller is allowed to do to a session that already has a turn.
///
/// Three kinds of caller race for the same session and they must not share one
/// rule: the window starts a turn over whatever ran there, an outside caller
/// (the IPC bridge, a maintenance pass) must leave a running conversation
/// alone, and the same outside caller later replaces the reservation it
/// published itself.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Takeover {
    /// The window's own rule: the running turn of this session is stopped.
    Supersede,
    /// A running session is `session_busy`; it is never touched.
    Refuse,
    /// Replace this caller's own reservation, and refuse when the session moved
    /// on to a different turn in the meantime.
    Replace,
}

/// What publishing the new base does to the previous one.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum TakeoverEffect {
    /// The session was idle: a slot was free and is now spent.
    Fresh,
    /// A previous turn is stopped and told it was superseded.
    Supersede,
    /// The previous base is this caller's own reservation: it never ran, so
    /// nothing is stopped and nothing is announced on its turn id.
    Adopt,
}

/// The ownership decision behind [`TurnRegistry::publish`], split out so the
/// rule can be tested without an `AppHandle`: the atomicity (decide and insert
/// under one lock) is by construction in the caller, the *decision* is here.
fn takeover_effect(
    existing: Option<&str>,
    turn_id: &str,
    rule: Takeover,
    running: usize,
    max_concurrent: u32,
) -> Result<TakeoverEffect, Refusal> {
    let Some(existing) = existing else {
        admission(false, running, max_concurrent)?;
        return Ok(TakeoverEffect::Fresh);
    };
    // `Refuse` is excluded even here: an outsider is answered `session_busy`
    // whatever id it brought, so a second caller that invented a colliding id
    // can never be mistaken for the owner of the published base.
    if existing == turn_id && rule != Takeover::Refuse {
        // Our own reservation — or the very same turn started twice. Publishing
        // over it is not a supersede: no work has started on that base, and the
        // turn id it carries is the one the new base is about to use.
        return Ok(TakeoverEffect::Adopt);
    }
    match rule {
        Takeover::Supersede => Ok(TakeoverEffect::Supersede),
        // An outsider, and the `Replace` caller whose reservation is gone: the
        // session belongs to somebody else now.
        Takeover::Refuse | Takeover::Replace => Err(Refusal::Busy),
    }
}

/// Whether a registered base still counts as *working* for the interface: its
/// answer is still streaming and nobody has asked it to stop.
///
/// The entry outlives both facts on purpose — it owns the turn-end teardown
/// (background tasks, serve processes, the private MCP pool) and it is what
/// `is_active` / `streaming` / the transcript guards read. What it must not do
/// is keep the History badge, its running clock or a re-attach alive after the
/// turn is over for the user. A turn that announced `chat-done` is only cleaning
/// up; a turn the user stopped is waiting for its last request or a blocking
/// tool to return. Either can take minutes, and the whole time the composer is
/// back to Send — a badge counting through that is the interface claiming
/// something is still happening.
fn turn_is_running(announced: bool, cancelled: bool) -> bool {
    !announced && !cancelled
}

#[derive(Default)]
pub struct TurnRegistry {
    inner: Mutex<HashMap<String, Arc<LlmTurn>>>,
}

/// Everything that makes a turn base, minus its admission limit.
///
/// Grouped rather than passed positionally: the three entry points, the private
/// `publish` and `LlmTurn::new` all take exactly these six values, and a
/// transposed pair of `&str`s (`session_id` / `turn_id`) would still compile.
pub struct TurnSpec<'a> {
    pub app: AppHandle,
    pub session_id: &'a str,
    /// Monotonic window id (`AppState::turn_seq`); see [`super::LlmTurn`].
    pub window_id: u64,
    pub turn_id: &'a str,
    pub model: &'a str,
    pub config: AppConfig,
}

impl TurnRegistry {
    /// Construct and publish the base for a new turn. The configuration is
    /// frozen into the base here — the turn never re-reads live config.
    ///
    /// Refuses the turn when the concurrency limit is spent; a superseding
    /// turn of the same session does not count as a new slot.
    pub fn begin(
        &self,
        spec: TurnSpec<'_>,
        max_concurrent: u32,
    ) -> Result<Arc<LlmTurn>, StartRefused> {
        self.publish(spec, max_concurrent, Takeover::Supersede)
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
    /// `adopt()` replaces it — same turn id, so no slot is spent twice.
    /// Adoption re-checks that the entry is still this reservation instead of
    /// trusting the order of two registry calls.
    pub fn begin_exclusive(
        &self,
        spec: TurnSpec<'_>,
        max_concurrent: u32,
    ) -> Result<Arc<LlmTurn>, StartRefused> {
        self.publish(spec, max_concurrent, Takeover::Refuse)
    }

    /// Adopt the reservation [`Self::begin_exclusive`] published under
    /// `turn_id`.
    ///
    /// A reservation holds the session but does not lock it: a `begin` of the
    /// same session — the user pressing Send in that very conversation — is
    /// legal and supersedes the reservation. So "the session is still ours" has
    /// to be **checked here**, under the same lock that publishes, instead of
    /// being assumed from the order of two registry calls. A session that moved
    /// on is refused (`session_busy`) rather than taken back: it belongs to the
    /// turn the user started.
    ///
    /// A reservation released in the meantime (see [`Self::release`]) is an
    /// ordinary fresh start, so the concurrency limit applies to it.
    pub fn adopt(
        &self,
        spec: TurnSpec<'_>,
        max_concurrent: u32,
    ) -> Result<Arc<LlmTurn>, StartRefused> {
        self.publish(spec, max_concurrent, Takeover::Replace)
    }

    /// The one place a base becomes the session's turn.
    ///
    /// The decision ([`takeover_effect`]), the stop of the base it replaces and
    /// the insert happen under ONE lock — the replaced turn is told and the
    /// turns reaped on the way in are finished after it is released, because
    /// both reach the database or emit events.
    fn publish(
        &self,
        spec: TurnSpec<'_>,
        max_concurrent: u32,
        takeover: Takeover,
    ) -> Result<Arc<LlmTurn>, StartRefused> {
        // Borrowed out before the spec moves into the base: both are read again
        // below, by the decision and by the map key.
        let session_id = spec.session_id;
        let turn_id = spec.turn_id;
        let turn = Arc::new(LlmTurn::new(spec));
        let mut map = self
            .inner
            .lock()
            .map_err(|_| StartRefused::Internal("turn registry lock poisoned".to_string()))?;
        // Free the slots nothing can finish any more first, so an entry leaked
        // by a dead task cannot make this very admission fail.
        let reclaimed = reap_abandoned(&mut map);
        let effect = takeover_effect(
            map.get(session_id).map(|turn| turn.turn_id.as_str()),
            turn_id,
            takeover,
            map.len(),
            max_concurrent,
        );
        let previous = map.get(session_id).cloned();
        if effect.is_ok() {
            // Stop before publishing, and for both effects that replace a base:
            // a turn that is about to be replaced must not get another token or
            // another tool call out. On a reservation `stop()` lands on a base
            // no task runs, which is why it costs nothing there.
            if let Some(previous) = previous.as_ref() {
                previous.stop();
            }
            map.insert(session_id.to_string(), turn.clone());
        }
        drop(map);
        // Both of these write to the database or emit an event: never under the
        // registry lock (the db layer reads the registry, so that is the
        // inversion this module is careful about).
        reclaim_abandoned(reclaimed);
        let effect = effect.map_err(StartRefused::Refused)?;
        if effect == TakeoverEffect::Supersede {
            if let Some(previous) = previous {
                // Tell the superseded window now instead of letting it guess:
                // its cancel flag only takes effect at the next boundary, and
                // its own terminal event may still be a tool call away. A
                // frontend settles a turn once, so the late `chat-done` is
                // ignored there.
                previous.emit_error(SUPERSEDED);
            }
        }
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

    /// Stop the session's running turn (Stop button) and hand back the base it
    /// stopped; `None` = no turn was published for this session.
    ///
    /// The base is read and stopped under ONE lock so the caller's terminal
    /// event names the turn that was actually stopped: with a `get` first and a
    /// `cancel` after, a turn taking the session over in between would be the
    /// one stopped, under the previous turn's name.
    pub fn cancel(&self, session_id: &str) -> Option<Arc<LlmTurn>> {
        let map = self.inner.lock().ok()?;
        let turn = map.get(session_id)?.clone();
        turn.stop();
        Some(turn)
    }

    /// Remove the session's entry when it is still the turn with `window_id`. A
    /// winding-down turn must never remove a newer turn that already took the
    /// session over. Returns the removed base.
    pub fn remove_if(&self, session_id: &str, window_id: u64) -> Option<Arc<LlmTurn>> {
        let mut map = self.inner.lock().ok()?;
        match map.get(session_id) {
            Some(turn) if turn.window_id == window_id => map.remove(session_id),
            _ => None,
        }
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

    /// The turns still working in this window, oldest first — the History
    /// panel's badge source.
    ///
    /// A base that announced its end or was stopped is left out (see
    /// [`turn_is_running`]): it may still be unwinding, but there is nothing
    /// left to watch, stop or re-attach to.
    pub fn list(&self) -> Vec<ActiveTurnInfo> {
        let Ok(map) = self.inner.lock() else {
            return Vec::new();
        };
        let mut turns: Vec<ActiveTurnInfo> = map
            .values()
            .filter(|turn| turn_is_running(turn.announced(), turn.is_cancelled()))
            .map(|turn| turn.info())
            .collect();
        turns.sort_by_key(|turn| turn.started_at_ms);
        turns
    }

    /// Full live snapshot of one session's running turn, or `None` — also when
    /// that turn is only unwinding. Re-attaching to a turn the user stopped
    /// would give the conversation a live bubble and a Stop button pointing at
    /// nothing (see [`turn_is_running`]).
    pub fn snapshot(&self, session_id: &str) -> Option<TurnSnapshot> {
        let turn = self.get(session_id)?;
        turn_is_running(turn.announced(), turn.is_cancelled()).then(|| turn.snapshot())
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

    #[test]
    fn a_refusal_renders_the_same_sentence_from_either_level() {
        // `llm_complete` formats the `StartRefused` it matched on instead of
        // rebuilding the `Refusal` inside it, which only holds while the outer
        // `Display` delegates to the inner one — and the `SESSION_BUSY` prefix a
        // plugin matches on has to survive that delegation too.
        let admission = Refusal::Admission {
            running: 3,
            limit: 2,
        };
        assert_eq!(
            StartRefused::Refused(Refusal::Admission {
                running: 3,
                limit: 2
            })
            .to_string(),
            admission.to_string()
        );
        assert!(StartRefused::Refused(Refusal::Busy)
            .to_string()
            .starts_with(SESSION_BUSY));
        // The internal refusal is an error string, not a rule.
        assert_eq!(
            StartRefused::Internal("lock poisoned".to_string()).to_string(),
            "lock poisoned"
        );
    }

    /// The three ownership rules, at the decision point `chat.send` relies on:
    /// a free session is admitted, a running one is `session_busy` (never
    /// superseded), and an outside turn still respects the concurrency limit.
    #[test]
    fn exclusive_takeover_refuses_a_running_session_instead_of_superseding_it() {
        assert_eq!(
            takeover_effect(None, "t1", Takeover::Refuse, 0, 4).unwrap(),
            TakeoverEffect::Fresh
        );
        assert_eq!(
            takeover_effect(None, "t1", Takeover::Refuse, 3, 4).unwrap(),
            TakeoverEffect::Fresh
        );

        let err = takeover_effect(Some("user"), "t1", Takeover::Refuse, 0, 4).unwrap_err();
        assert_eq!(err, Refusal::Busy);
        assert!(err.to_string().starts_with(SESSION_BUSY), "{err}");
        assert!(err.to_string().contains("already running"), "{err}");
        // Busy wins over the limit: a plugin retrying a busy session must not
        // be told to raise a setting.
        assert_eq!(
            takeover_effect(Some("user"), "t1", Takeover::Refuse, 99, 4).unwrap_err(),
            Refusal::Busy
        );

        // A free session still needs a slot.
        assert_eq!(
            takeover_effect(None, "t1", Takeover::Refuse, 4, 4).unwrap_err(),
            Refusal::Admission { running: 4, limit: 4 }
        );
        assert_eq!(
            takeover_effect(None, "t1", Takeover::Refuse, 100, 0).unwrap(),
            TakeoverEffect::Fresh
        );
    }

    /// A reservation is not a running turn: replacing it announces nothing. And
    /// a session the user took in the gap belongs to them — refusing is the
    /// whole point, because the reservation itself never locked anything.
    #[test]
    fn adopting_a_reservation_is_not_a_supersede_and_losing_it_is_busy() {
        // Still our reservation: replace it, tell nobody.
        assert_eq!(
            takeover_effect(Some("t1"), "t1", Takeover::Replace, 0, 4).unwrap(),
            TakeoverEffect::Adopt
        );
        // The same turn started twice is the same situation.
        assert_eq!(
            takeover_effect(Some("t1"), "t1", Takeover::Supersede, 0, 4).unwrap(),
            TakeoverEffect::Adopt
        );
        // Somebody else took the session between reserve and adopt.
        assert_eq!(
            takeover_effect(Some("user"), "t1", Takeover::Replace, 0, 4).unwrap_err(),
            Refusal::Busy
        );
        // An outsider is refused even when it brought the published turn's id:
        // only the two callers that own that base may replace it.
        assert_eq!(
            takeover_effect(Some("t1"), "t1", Takeover::Refuse, 0, 4).unwrap_err(),
            Refusal::Busy
        );
        // Released meanwhile: an ordinary fresh start, limit included.
        assert_eq!(
            takeover_effect(None, "t1", Takeover::Replace, 0, 4).unwrap(),
            TakeoverEffect::Fresh
        );
        // The window's own rule still supersedes another turn.
        assert_eq!(
            takeover_effect(Some("older"), "newer", Takeover::Supersede, 99, 4).unwrap(),
            TakeoverEffect::Supersede
        );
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

    /// A Stop — or an answered turn — ends the badge at that instant, even
    /// though the base stays published until its in-flight request or tool
    /// returns: `list_active_turns`, the reconcile merge and
    /// `get_turn_snapshot` all go through this rule, so no running clock can
    /// outlive the click that ended the turn.
    #[test]
    fn a_stopped_or_answered_turn_is_no_longer_running_for_the_interface() {
        // Still working: the only case the badge may count for.
        assert!(turn_is_running(false, false));
        // Stop pressed — the turn may still sit inside a provider request.
        assert!(!turn_is_running(false, true));
        // Answered, now only tearing down its own resources.
        assert!(!turn_is_running(true, false));
        // Answered and stopped: nothing is left to report either way.
        assert!(!turn_is_running(true, true));
    }
}
