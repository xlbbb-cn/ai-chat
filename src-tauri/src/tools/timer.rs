//! Delayed "continue the task" timers.
//!
//! The LLM calls the `timer_set` tool when it has to wait for something slow —
//! a 30-minute log collection, a long build, a rate-limit window — instead of
//! busy-waiting or polling. It schedules a one-shot timer — after a delay or at
//! a local wall-clock time (`at`) — and ends its turn; the
//! app re-injects the timer's `message` into the chat as a new user turn when the
//! timer fires, so the assistant resumes the task with the full history.
//!
//! Timers live in a process-wide registry (managed Tauri state) that is mirrored
//! to `timers.json`, so they survive an app restart: [`restore_on_startup`]
//! re-arms every pending timer and fires overdue ones immediately.
//!
//! Two events keep the UI in sync:
//! - `timer-state` — the full list of pending timers (after every mutation).
//! - `timer-fired` — the entry that just fired, so the frontend can continue
//!   the conversation it belongs to.
//! - `sleep-lock` — the state of the cross-platform system-awake lock
//!   ([`SleepLock`]), held while any timer is pending and shared with the
//!   chat-turn path in `llm_complete.rs`; the timer bar badge reflects it.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Manager, State};

use crate::util::now_ms;

/// Emitted with the full list of pending timers whenever it changes. The event
/// name lives in [`crate::events`].

/// Shortest delay the model may request (seconds).
pub const MIN_DELAY_SECONDS: u64 = 1;
/// Longest delay the model may request (30 days, seconds).
pub const MAX_DELAY_SECONDS: u64 = 30 * 24 * 60 * 60;
/// How far out [`snooze`] puts a fired timer again (10 minutes).
pub const SNOOZE_SECONDS: u64 = 10 * 60;
/// How many fired timers are remembered for snoozing.
const MAX_FIRED_KEPT: usize = 8;

/// Timers that just fired, oldest first — what a snooze resolves against,
/// since `fire` has already taken the entry out of the registry.
static RECENT_FIRED: Mutex<Vec<TimerEntry>> = Mutex::new(Vec::new());

/// Remember one fired timer, keeping only the newest [`MAX_FIRED_KEPT`].
fn remember_fired(fired: &mut Vec<TimerEntry>, entry: TimerEntry) {
    fired.push(entry);
    while fired.len() > MAX_FIRED_KEPT {
        fired.remove(0);
    }
}

/// A single pending (or just-fired) timer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimerEntry {
    pub id: String,
    /// Chat session the timer belongs to. The message is injected there.
    #[serde(default)]
    pub session_id: String,
    /// Short human-readable label for the UI ("collect logs").
    #[serde(default)]
    pub label: String,
    /// Text injected into the chat when the timer fires.
    #[serde(default)]
    pub message: String,
    /// Creation time, milliseconds since the UNIX epoch.
    pub created_at: i64,
    /// Fire time, milliseconds since the UNIX epoch.
    pub fire_at: i64,
}

impl TimerEntry {
    /// Milliseconds left until this timer fires (0 when already due).
    pub fn remaining_ms(&self) -> i64 {
        (self.fire_at - now_ms()).max(0)
    }
}

/// Process-wide timer registry. Registered with `app.manage()` in `lib.rs`.
pub struct TimerRegistry {
    timers: Mutex<HashMap<String, TimerEntry>>,
    /// JSON mirror so pending timers survive an app restart. Re-pointed when the
    /// workspace changes (`rebase`), hence the interior mutability.
    path: Mutex<PathBuf>,
    /// Shared "system awake" lock, held while at least one timer is pending.
    sleep_lock: SleepLock,
    /// Parked guard for the sleep lock; exists exactly while the timer set is
    /// non-empty.
    sleep_guard: Mutex<Option<SleepGuard>>,
}

/// Human-readable duration, e.g. `30m 0s`, `1h 5m`, `2d 3h`.
pub fn format_delay(seconds: u64) -> String {
    if seconds >= 86_400 {
        format!("{}d {}h", seconds / 86_400, (seconds % 86_400) / 3600)
    } else if seconds >= 3600 {
        format!("{}h {}m", seconds / 3600, (seconds % 3600) / 60)
    } else if seconds >= 60 {
        format!("{}m {}s", seconds / 60, seconds % 60)
    } else {
        format!("{seconds}s")
    }
}

/// Local wall-clock rendering of a fire time, e.g. `2026-09-24 15:07:00`.
pub fn format_fire_at(fire_at_ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(fire_at_ms)
        .map(|dt| {
            dt.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M:%S")
                .to_string()
        })
        .unwrap_or_default()
}

// ─── Sleep lock ──────────────────────────────────────────────────────────────

/// Emitted with [`SleepLockState`] whenever the sleep-lock hold count changes.
/// The timer bar badge in the UI reflects this. The event name lives in
/// [`crate::events`].
#[cfg_attr(test, allow(dead_code))] // test builds never emit

/// Snapshot of the cross-platform "system awake" lock.
#[derive(Debug, Clone, Default, Serialize)]
pub struct SleepLockState {
    /// True while the OS has been asked not to idle-suspend.
    pub active: bool,
    /// Number of live holders (pending timers, running chat turns, …).
    pub holders: u32,
}

/// Platform mechanism that keeps the system awake. Acquire and release are
/// only invoked on the 0→1 and 1→0 transitions, serialized by [`SleepLock`]'s
/// mutex. Every backend is best-effort: a failure degrades to no sleep
/// prevention (logged), never to a broken app.
trait SleepBackend: Send + Sync {
    fn acquire(&self) -> Result<(), String>;
    fn release(&self) -> Result<(), String>;
}

/// One struct per target OS; the `SleepBackend` impls are cfg'd so exactly one
/// compiles per target.
struct OsBackend;

impl SleepBackend for OsBackend {
    fn acquire(&self) -> Result<(), String> {
        crate::platform::sleep_lock_apply(true)
    }
    fn release(&self) -> Result<(), String> {
        crate::platform::sleep_lock_apply(false)
    }
}

/// The backend matching the current target OS.
fn default_backend() -> Arc<dyn SleepBackend> {
    Arc::new(OsBackend)
}

/// Reference-counted handle around the platform sleep lock. `0→1` acquires
/// the OS mechanism, `1→0` releases it; the [`SleepGuard`] is RAII, so a panic
/// or an early return can never leak the lock. Cheap to clone.
#[derive(Clone)]
pub struct SleepLock {
    /// App handle for the `sleep-lock` event.
    ///
    /// Deliberately absent from test builds: the timer tests construct and
    /// clone this type, and carrying an `AppHandle<Wry>` would instantiate its
    /// deep clone/drop glue inside the unit-test binary. That glue walks into
    /// the whole Tauri window stack (`tao`/`muda`), whose comctl32 **v6**
    /// imports cannot load without an embedded manifest — a `cargo test` run
    /// would then die before `main` with STATUS_ENTRYPOINT_NOT_FOUND.
    #[cfg(not(test))]
    app: AppHandle,
    backend: Arc<dyn SleepBackend>,
    state: Arc<Mutex<u32>>,
}

impl SleepLock {
    /// Production lock: platform backend + event emission.
    #[cfg(not(test))]
    pub fn new(app: AppHandle) -> Self {
        Self {
            app,
            backend: default_backend(),
            state: Arc::default(),
        }
    }

    /// Test-build variant of [`SleepLock::new`]: `run()` is never executed by
    /// the test harness, so the handle is accepted and dropped without being
    /// stored (and its glue is stripped along with the unreferenced caller).
    #[cfg(test)]
    pub fn new(_app: AppHandle) -> Self {
        Self {
            backend: default_backend(),
            state: Arc::default(),
        }
    }

    /// Unit-test lock: no events, caller-supplied counting backend.
    #[cfg(test)]
    fn for_tests(backend: Arc<dyn SleepBackend>) -> Self {
        Self {
            backend,
            state: Arc::default(),
        }
    }

    /// Take one hold of the sleep lock. The returned guard releases it when
    /// dropped; failures to engage the OS mechanism are logged, not errors —
    /// the app keeps working either way.
    #[must_use]
    pub fn acquire(&self) -> SleepGuard {
        let holders = {
            let mut state = crate::util::lock_recover(&self.state);
            *state += 1;
            if *state == 1 {
                if let Err(err) = self.backend.acquire() {
                    self.log_failure(true, &err);
                }
            }
            *state
        };
        self.emit(holders);
        SleepGuard { lock: self.clone() }
    }

    /// Drop one hold. Runs when a [`SleepGuard`] is dropped.
    fn release_one(&self) {
        let holders = {
            let mut state = crate::util::lock_recover(&self.state);
            *state = state.saturating_sub(1);
            if *state == 0 {
                if let Err(err) = self.backend.release() {
                    self.log_failure(false, &err);
                }
            }
            *state
        };
        self.emit(holders);
    }

    #[cfg(not(test))]
    fn emit(&self, holders: u32) {
        crate::events::emit(
            &self.app,
            crate::events::SLEEP_LOCK,
            SleepLockState {
                active: holders > 0,
                holders,
            },
        );
    }

    #[cfg(test)]
    fn emit(&self, _holders: u32) {}

    /// Current state, for the UI's initial render (events only report
    /// changes, and the webview may subscribe after the lock was taken at
    /// startup — e.g. restored timers).
    pub fn snapshot(&self) -> SleepLockState {
        let holders = *crate::util::lock_recover(&self.state);
        SleepLockState {
            active: holders > 0,
            holders,
        }
    }

    /// Surface backend failures where they are actionable: the app log, or
    /// stderr when there is no app (tests).
    fn log_failure(&self, acquiring: bool, err: &str) {
        let message = format!(
            "sleep lock {} failed (system may suspend anyway): {err}",
            if acquiring { "acquire" } else { "release" }
        );
        #[cfg(not(test))]
        if let Some(state) = self.app.try_state::<crate::AppState>() {
            if let Ok(logger) = state.logger.lock() {
                logger.log("WARN", &message);
                return;
            }
        }
        eprintln!("sleep-lock: {message}");
    }
}

/// RAII handle: as long as this value lives, one hold on the sleep lock is
/// active. Dropping it is the only way to release.
#[must_use]
pub struct SleepGuard {
    lock: SleepLock,
}

impl Drop for SleepGuard {
    fn drop(&mut self) {
        self.lock.release_one();
    }
}

/// Read a `timers.json` mirror; a missing or corrupt file is an empty registry.
fn read_entries(path: &Path) -> HashMap<String, TimerEntry> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<Vec<TimerEntry>>(&raw).ok())
        .map(|entries| {
            entries
                .into_iter()
                .map(|entry| (entry.id.clone(), entry))
                .collect()
        })
        .unwrap_or_default()
}

impl TimerRegistry {
    /// Load the persisted timers (missing or corrupt file = empty registry).
    pub fn load(path: PathBuf, sleep_lock: SleepLock) -> Self {
        let timers = read_entries(&path);
        Self {
            timers: Mutex::new(timers),
            path: Mutex::new(path),
            sleep_lock,
            sleep_guard: Mutex::new(None),
        }
    }

    /// Keep the sleep guard in sync with the registry contents: parked while
    /// at least one timer is pending, dropped once the set empties. Idempotent
    /// and cheap, so callers can invoke it after any mutation.
    fn sync_sleep_guard(&self) {
        let has_timers = !crate::util::lock_recover(&self.timers).is_empty();
        let mut slot = crate::util::lock_recover(&self.sleep_guard);
        if has_timers {
            if slot.is_none() {
                *slot = Some(self.sleep_lock.acquire());
            }
        } else if let Some(guard) = slot.take() {
            drop(guard);
        }
    }

    /// Write the registry to disk. Best effort — a failed write only costs the
    /// restart-survival guarantee, never the in-memory timer.
    fn persist(&self, timers: &HashMap<String, TimerEntry>) {
        let mut list: Vec<&TimerEntry> = timers.values().collect();
        list.sort_by_key(|entry| entry.fire_at);
        if let Ok(json) = serde_json::to_string_pretty(&list) {
            let path = crate::util::lock_recover(&self.path);
            let _ = std::fs::write(&*path, json);
        }
    }

    /// Every pending timer, soonest first.
    pub fn list(&self) -> Vec<TimerEntry> {
        let guard = crate::util::lock_recover(&self.timers);
        let mut list: Vec<TimerEntry> = guard.values().cloned().collect();
        list.sort_by_key(|entry| entry.fire_at);
        list
    }

    /// Number of pending timers belonging to one chat session. The goal loop
    /// reads this: a session that armed a timer is waiting for that
    /// notification, so unfinished todos must not force another round.
    pub fn count_for_session(&self, session_id: &str) -> usize {
        crate::util::lock_recover(&self.timers)
            .values()
            .filter(|entry| entry.session_id == session_id)
            .count()
    }

    /// Drop every pending timer of one chat session; returns how many went.
    ///
    /// Used when the conversation is deleted: the timer would otherwise resume
    /// a session that no longer has a transcript, re-injecting its message into
    /// a chat the user removed. Armed sleepers are detached — they look their id
    /// up in the registry when they wake up and become no-ops.
    pub fn remove_for_session(&self, session_id: &str) -> usize {
        let removed = {
            let mut guard = crate::util::lock_recover(&self.timers);
            let ids: Vec<String> = guard
                .values()
                .filter(|entry| entry.session_id == session_id)
                .map(|entry| entry.id.clone())
                .collect();
            if ids.is_empty() {
                return 0;
            }
            for id in &ids {
                guard.remove(id);
            }
            self.persist(&guard);
            ids.len()
        };
        self.sync_sleep_guard();
        removed
    }

    /// Existing pending timer in `session_id` with the same label and message,
    /// so `timer_set` can be idempotent instead of stacking duplicates.
    pub fn find_matching(
        &self,
        session_id: &str,
        label: &str,
        message: &str,
    ) -> Option<TimerEntry> {
        crate::util::lock_recover(&self.timers)
            .values()
            .find(|entry| {
                entry.session_id == session_id
                    && entry.label == label
                    && entry.message == message
            })
            .cloned()
    }

    fn insert(&self, entry: TimerEntry) {
        let mut guard = crate::util::lock_recover(&self.timers);
        guard.insert(entry.id.clone(), entry);
        self.persist(&guard);
        drop(guard);
        self.sync_sleep_guard();
    }

    fn remove(&self, id: &str) -> Option<TimerEntry> {
        let removed = {
            let mut guard = crate::util::lock_recover(&self.timers);
            let removed = guard.remove(id);
            if removed.is_some() {
                self.persist(&guard);
            }
            removed
        };
        if removed.is_some() {
            self.sync_sleep_guard();
        }
        removed
    }

    /// Point the mirror at another workspace's `timers.json`.
    ///
    /// Timers are workspace-scoped: each one resumes a session of the workspace
    /// that was open when it was created. A switch therefore flushes the current
    /// set back to the old file (it re-arms when that workspace is opened again)
    /// and replaces the in-memory set with the new file's entries. Sleepers that
    /// are already armed for the old set become no-ops when they wake up: they
    /// look their id up in the registry, which no longer holds it — the same
    /// mechanism `cancel` relies on.
    fn rebase(&self, path: PathBuf) {
        {
            let guard = crate::util::lock_recover(&self.timers);
            self.persist(&guard);
        }
        let loaded = read_entries(&path);
        *crate::util::lock_recover(&self.timers) = loaded;
        *crate::util::lock_recover(&self.path) = path;
        self.sync_sleep_guard();
    }
}

/// Push the current timer list to the UI.
fn emit_state(app: &AppHandle) {
    let list = app.state::<TimerRegistry>().list();
    crate::events::emit(&app, crate::events::TIMER_STATE, list);
    // The menu bar menu lists the pending timers from this same registry —
    // every mutation already lands here, so its rows cannot go stale.
    crate::platform::refresh_status_menu(app);
}

/// Wait until `entry.fire_at`, then fire it.
///
/// The task is detached: cancelling a timer only removes it from the registry,
/// and the (possibly already sleeping) task becomes a no-op when it wakes up.
pub fn arm(app: &AppHandle, entry: TimerEntry) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let delay = Duration::from_millis(entry.remaining_ms() as u64);
        if !delay.is_zero() {
            tokio::time::sleep(delay).await;
        }
        fire(&app, &entry.id);
    });
}

/// Remove a due timer and notify the UI.
fn fire(app: &AppHandle, id: &str) {
    let registry = app.state::<TimerRegistry>();
    let Some(entry) = registry.remove(id) else {
        // Cancelled while the sleeper was pending — nothing to do.
        return;
    };
    drop(registry);
    // Remember it for `snooze`: the registry no longer holds it, and the alarm
    // card names the timer by id when its button is clicked.
    remember_fired(&mut crate::util::lock_recover(&RECENT_FIRED), entry.clone());
    emit_state(app);

    let state = app.state::<crate::AppState>();
    if let Ok(logger) = state.logger.lock() {
        logger.log(
            "INFO",
            &format!(
                "timer fired: id={}, session={}, label={}",
                entry.id, entry.session_id, entry.label
            ),
        );
    }

    crate::events::emit(&app, crate::events::TIMER_FIRED, entry);
}

// ─── Wall-clock fire times ───────────────────────────────────────────────────

/// The local-time forms [`parse_wall_clock`] understands, spelled out in every
/// error message so a rejected value tells the caller what would have worked.
const WALL_CLOCK_FORMS: &str =
    "'HH:MM', 'HH:MM:SS', 'YYYY-MM-DD HH:MM' or 'YYYY-MM-DD HH:MM:SS' (local time)";

/// `HH:MM` or `HH:MM:SS` -> a time of day.
fn parse_clock_time(raw: &str) -> Option<chrono::NaiveTime> {
    let parts: Vec<&str> = raw.split(':').collect();
    if parts.len() != 2 && parts.len() != 3 {
        return None;
    }
    let hour: u32 = parts[0].trim().parse().ok()?;
    let minute: u32 = parts[1].trim().parse().ok()?;
    let second: u32 = match parts.get(2) {
        Some(raw) => raw.trim().parse().ok()?,
        None => 0,
    };
    chrono::NaiveTime::from_hms_opt(hour, minute, second)
}

/// Fire time (milliseconds since the UNIX epoch) for a local wall-clock
/// reading.
///
/// - `HH:MM` / `HH:MM:SS` — today at that time, or tomorrow when the moment
///   has already passed today.
/// - `YYYY-MM-DD HH:MM[:SS]` (a `T` separator works too) — that day; a moment
///   that is already past is an error, not silently rolled forward.
///
/// The reading is resolved **once**, here: a later timezone or DST change does
/// not reinterpret a timer that is already armed. A daylight-saving gap has no
/// instant and is an error; the ambiguous hour of a fall-back day takes the
/// earlier occurrence. The result must land between [`MIN_DELAY_SECONDS`] and
/// [`MAX_DELAY_SECONDS`] from `now` — the same window the delay form allows.
pub fn parse_wall_clock(spec: &str, now: chrono::DateTime<chrono::Local>) -> Result<i64, String> {
    use chrono::{LocalResult, NaiveDate, TimeZone};

    let spec = spec.trim();
    if spec.is_empty() {
        return Err(format!("at is empty: expected {WALL_CLOCK_FORMS}."));
    }
    // The date, when there is one, is separated from the clock by a space or a
    // `T` (the ISO 8601 form some models write).
    let (date_part, clock_part) = match spec.split_once(|c: char| c == ' ' || c == 'T' || c == 't')
    {
        Some((date, clock)) => (Some(date.trim()), clock.trim()),
        None => (None, spec),
    };
    let time = parse_clock_time(clock_part).ok_or_else(|| {
        format!("cannot read '{spec}' as a local time: expected {WALL_CLOCK_FORMS}.")
    })?;

    let date = match date_part {
        Some(raw) => NaiveDate::parse_from_str(raw, "%Y-%m-%d").map_err(|_| {
            format!("cannot read '{raw}' as a date: expected YYYY-MM-DD (forms: {WALL_CLOCK_FORMS}).")
        })?,
        None => {
            // "at 08:00" means the next 08:00: today, or tomorrow once today's
            // has passed. A reading that does not exist today (spring-forward
            // gap) counts as passed.
            let today = now.date_naive();
            let today_instant = match chrono::Local.from_local_datetime(&today.and_time(time)) {
                LocalResult::Single(dt) => Some(dt),
                LocalResult::Ambiguous(earlier, _) => Some(earlier),
                LocalResult::None => None,
            };
            let passed = today_instant.map(|dt| dt <= now).unwrap_or(true);
            if passed {
                today
                    .succ_opt()
                    .ok_or_else(|| format!("'{spec}' is past the last representable day."))?
            } else {
                today
            }
        }
    };

    let instant = match chrono::Local.from_local_datetime(&date.and_time(time)) {
        LocalResult::Single(dt) => dt,
        LocalResult::Ambiguous(earlier, _) => earlier,
        LocalResult::None => {
            return Err(format!(
                "'{spec}' does not exist in local time on {date} (daylight-saving transition)."
            ))
        }
    };
    let fire_at = instant.timestamp_millis();
    let now_ms = now.timestamp_millis();
    let earliest = now_ms + (MIN_DELAY_SECONDS as i64) * 1000;
    let latest = now_ms + (MAX_DELAY_SECONDS as i64) * 1000;
    if fire_at < earliest {
        return Err(format!(
            "'{spec}' is already past (it is now {}); pick a future time.",
            format_fire_at(now_ms)
        ));
    }
    if fire_at > latest {
        return Err(format!(
            "'{spec}' is more than {} days away; the latest allowed fire time is {}.",
            MAX_DELAY_SECONDS / 86_400,
            format_fire_at(latest)
        ));
    }
    Ok(fire_at)
}

/// Fire time for one `timer_set` call: `delay_seconds` counts from `now`, `at`
/// names a local clock time. Exactly one of the two is required — the tool
/// schema allows either, so both-given and neither-given are the model's
/// mistake and must come back as a readable error rather than a guess.
pub fn resolve_fire_at(
    delay_seconds: Option<u64>,
    at: Option<&str>,
    now: chrono::DateTime<chrono::Local>,
) -> Result<i64, String> {
    let at = at.map(str::trim).filter(|raw| !raw.is_empty());
    match (delay_seconds, at) {
        (Some(_), Some(_)) => Err(
            "give either delay_seconds or at, not both: delay_seconds waits that many seconds from now, at names a local clock time."
                .to_string(),
        ),
        (None, None) => Err(format!(
            "one of delay_seconds or at is required: delay_seconds waits that many seconds from now, at names a local clock time ({WALL_CLOCK_FORMS})."
        )),
        (Some(delay), None) => {
            validate_delay(delay)?;
            Ok(now.timestamp_millis() + (delay as i64) * 1000)
        }
        (None, Some(spec)) => parse_wall_clock(spec, now),
    }
}

/// Validate a requested delay, returning a user-facing error message.
pub fn validate_delay(delay_seconds: u64) -> Result<(), String> {
    if !(MIN_DELAY_SECONDS..=MAX_DELAY_SECONDS).contains(&delay_seconds) {
        return Err(format!(
            "delay_seconds must be between {MIN_DELAY_SECONDS} and {MAX_DELAY_SECONDS} (got {delay_seconds})."
        ));
    }
    Ok(())
}

/// Validate an absolute fire time against the same window as the delay form,
/// with one second of slack at the far end: the wall-clock parse happens a few
/// milliseconds earlier, and a value that was legal then must not be rejected
/// now.
fn validate_fire_at(fire_at: i64, now: i64) -> Result<(), String> {
    if fire_at <= now {
        return Err(format!(
            "The fire time {} is already past (it is now {}).",
            format_fire_at(fire_at),
            format_fire_at(now)
        ));
    }
    if fire_at > now + (MAX_DELAY_SECONDS as i64) * 1000 + 1000 {
        return Err(format!(
            "The fire time {} is more than {} days away; the latest allowed is {}.",
            format_fire_at(fire_at),
            MAX_DELAY_SECONDS / 86_400,
            format_fire_at(now + (MAX_DELAY_SECONDS as i64) * 1000)
        ));
    }
    Ok(())
}

/// Schedule a new one-shot timer for an absolute fire time and arm it. Returns
/// the stored entry.
///
/// The idempotency rule is the delay form's: a pending timer of the same
/// session, label and message is returned instead of stacking a duplicate — the
/// caller sees its `fire_at` in the result and cancels it first to move it.
pub fn schedule_at(
    app: &AppHandle,
    session_id: &str,
    fire_at: i64,
    label: &str,
    message: &str,
) -> Result<TimerEntry, String> {
    let now = now_ms();
    validate_fire_at(fire_at, now)?;
    let message = message.trim();
    if message.is_empty() {
        return Err(
            "message is required: write the instruction the assistant should follow when the timer fires."
                .to_string(),
        );
    }

    let label = {
        let label = label.trim();
        if label.is_empty() {
            "timer".to_string()
        } else {
            label.to_string()
        }
    };

    // Idempotent: re-arming the same wait in the same session returns the
    // timer already scheduled instead of stacking a duplicate.
    if let Some(existing) = app
        .state::<TimerRegistry>()
        .find_matching(session_id, &label, message)
    {
        return Ok(existing);
    }

    let entry = TimerEntry {
        id: uuid::Uuid::new_v4().to_string(),
        session_id: session_id.to_string(),
        label,
        message: message.to_string(),
        created_at: now,
        fire_at,
    };

    app.state::<TimerRegistry>().insert(entry.clone());
    emit_state(app);
    arm(app, entry.clone());
    Ok(entry)
}

/// Schedule a new one-shot timer `delay_seconds` from now and arm it. Returns
/// the stored entry.
pub fn schedule(
    app: &AppHandle,
    session_id: &str,
    delay_seconds: u64,
    label: &str,
    message: &str,
) -> Result<TimerEntry, String> {
    validate_delay(delay_seconds)?;
    schedule_at(
        app,
        session_id,
        now_ms() + (delay_seconds as i64) * 1000,
        label,
        message,
    )
}

/// Cancel a pending timer. Returns the entry that was removed.
pub fn cancel(app: &AppHandle, id: &str) -> Result<TimerEntry, String> {
    let removed = app
        .state::<TimerRegistry>()
        .remove(id)
        .ok_or_else(|| format!("No pending timer with id '{id}'."))?;
    emit_state(app);
    Ok(removed)
}

/// Put a timer that just fired back on the clock: a new timer with the same
/// session, label and message, [`SNOOZE_SECONDS`] out. The alarm card's
/// snooze action — the conversation already resumed when it fired, so this is
/// a second nudge, not a delay of the first. The fired entry is dropped from
/// the remembered list, so one alarm is snoozed once.
pub fn snooze(app: &AppHandle, timer_id: &str) -> Result<TimerEntry, String> {
    let entry = {
        let mut fired = crate::util::lock_recover(&RECENT_FIRED);
        let at = fired
            .iter()
            .position(|entry| entry.id == timer_id)
            .ok_or_else(|| format!("No recently fired timer with id '{timer_id}'."))?;
        fired.remove(at)
    };
    schedule(
        app,
        &entry.session_id,
        SNOOZE_SECONDS,
        &entry.label,
        &entry.message,
    )
}

/// Cancel every pending timer of one chat session (its conversation is being
/// deleted). Returns how many were removed.
pub fn cancel_for_session(app: &AppHandle, session_id: &str) -> usize {
    let removed = app.state::<TimerRegistry>().remove_for_session(session_id);
    if removed > 0 {
        emit_state(app);
    }
    removed
}

/// Re-arm the timers persisted by a previous run. Timers whose fire time has
/// already passed fire immediately, so a restart never silently drops a
/// "continue the task" prompt.
pub fn restore_on_startup(app: &AppHandle) {
    let registry = app.state::<TimerRegistry>();
    let pending = registry.list();
    if pending.is_empty() {
        return;
    }
    // Re-take the sleep lock: the registry was refilled from disk directly,
    // not through `insert`, so nothing else has parked the guard yet.
    registry.sync_sleep_guard();

    let overdue = pending
        .iter()
        .filter(|entry| entry.remaining_ms() == 0)
        .count();
    if let Ok(logger) = app.state::<crate::AppState>().logger.lock() {
        logger.log(
            "INFO",
            &format!(
                "restored {} pending timer(s) ({overdue} already due)",
                pending.len()
            ),
        );
    }

    for entry in pending {
        arm(app, entry);
    }
}

/// Re-point the registry after a workspace switch and re-arm that workspace's
/// pending timers (overdue ones fire immediately, as on a restart).
///
/// Called from `apply_config`: the timers of the workspace being left stay in
/// its own `timers.json` and come back the next time it is opened.
pub fn rebase_workspace(app: &AppHandle, path: PathBuf) {
    let registry = app.state::<TimerRegistry>();
    registry.rebase(path);
    let pending = registry.list();
    if pending.is_empty() {
        emit_state(app);
        return;
    }
    if let Ok(logger) = app.state::<crate::AppState>().logger.lock() {
        logger.log(
            "INFO",
            &format!("Re-armed {} timer(s) for the new workspace", pending.len()),
        );
    }
    for entry in pending {
        arm(app, entry);
    }
    emit_state(app);
}

/// Move the pre-workspace timer mirror into the workspace layout.
///
/// Timers used to be mirrored to the app data directory, where every workspace
/// shared one file (so a timer could resume a session id that the open database
/// does not contain). The file moves into the active workspace's `.data` once;
/// if the target already exists the old file is parked as `timers.json.migrated`
/// — renamed, never deleted — and the reason is returned for the app log.
pub fn migrate_legacy_file(legacy: &Path, target: &Path) -> Result<(), String> {
    if !legacy.exists() {
        return Ok(());
    }
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
    }
    if !target.exists() {
        // `rename` fails across volumes; fall back to copy + remove.
        if std::fs::rename(legacy, target).is_err() {
            std::fs::copy(legacy, target)
                .map_err(|e| format!("failed to copy '{}': {e}", legacy.display()))?;
            let _ = std::fs::remove_file(legacy);
        }
        return Ok(());
    }
    let parked = legacy.with_extension("json.migrated");
    std::fs::rename(legacy, &parked)
        .map_err(|e| format!("failed to park '{}': {e}", legacy.display()))?;
    Err(format!(
        "'{}' already exists; the legacy file was kept as '{}'",
        target.display(),
        parked.display()
    ))
}

// ─── Commands ────────────────────────────────────────────────────────────────

/// List every pending timer (soonest first) for the timer bar in the UI.
pub(crate) fn list_timers(state: State<'_, TimerRegistry>) -> Vec<TimerEntry> {
    state.list()
}

/// Current sleep-lock state, so the timer bar badge is correct on first
/// render (the `sleep-lock` event only reports changes).
pub(crate) fn get_sleep_lock_state(state: State<'_, SleepLock>) -> SleepLockState {
    state.snapshot()
}

/// Cancel a pending timer by id.
pub(crate) fn cancel_timer(app: AppHandle, id: String) -> Result<TimerEntry, String> {
    cancel(&app, &id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A unique `timers.json` path inside the OS temp directory.
    fn temp_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rabbit-chat-studio-timer-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("timers.json")
    }

    /// Test backend counting acquire/release calls without touching the OS.
    struct CountingBackend(Arc<AtomicU32>);

    impl SleepBackend for CountingBackend {
        fn acquire(&self) -> Result<(), String> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }

        fn release(&self) -> Result<(), String> {
            self.0.fetch_sub(1, Ordering::SeqCst);
            Ok(())
        }
    }

    /// A counting backend pair: (lock backend, live-transition counter).
    fn counting_backend() -> (Arc<dyn SleepBackend>, Arc<AtomicU32>) {
        let count = Arc::new(AtomicU32::new(0));
        (Arc::new(CountingBackend(count.clone())), count)
    }

    fn entry(id: &str, fire_at: i64) -> TimerEntry {
        TimerEntry {
            id: id.to_string(),
            session_id: "session-a".to_string(),
            label: "collect logs".to_string(),
            message: "check the log file".to_string(),
            created_at: now_ms(),
            fire_at,
        }
    }

    #[test]
    fn format_delay_is_human_readable() {
        assert_eq!(format_delay(45), "45s");
        assert_eq!(format_delay(60), "1m 0s");
        assert_eq!(format_delay(1800), "30m 0s");
        assert_eq!(format_delay(3900), "1h 5m");
        assert_eq!(format_delay(180_000), "2d 2h");
    }

    #[test]
    fn validate_delay_enforces_bounds() {
        assert!(validate_delay(0).is_err());
        assert!(validate_delay(MAX_DELAY_SECONDS + 1).is_err());
        assert!(validate_delay(MIN_DELAY_SECONDS).is_ok());
        assert!(validate_delay(1800).is_ok());
    }

    /// A local wall-clock reading, `now` for the wall-clock tests. `.earliest()`
    /// rather than `.single()` so a machine whose zone has a DST gap on this
    /// date picks the existing side instead of panicking.
    fn local_at(
        year: i32,
        month: u32,
        day: u32,
        hour: u32,
        minute: u32,
        second: u32,
    ) -> chrono::DateTime<chrono::Local> {
        use chrono::TimeZone;
        chrono::Local
            .with_ymd_and_hms(year, month, day, hour, minute, second)
            .earliest()
            .expect("a local wall time")
    }

    /// `HH:MM` means the next occurrence of that time: today while it is still
    /// ahead, tomorrow once it has passed.
    #[test]
    fn wall_clock_time_of_day_rolls_over_to_tomorrow() {
        let now = local_at(2025, 6, 12, 23, 41, 0);
        assert_eq!(
            format_fire_at(parse_wall_clock("08:00", now).unwrap()),
            "2025-06-13 08:00:00"
        );
        assert_eq!(
            format_fire_at(parse_wall_clock("23:59", now).unwrap()),
            "2025-06-12 23:59:00"
        );
        // Seconds and a one-digit hour are accepted too.
        assert_eq!(
            format_fire_at(parse_wall_clock("8:30:15", now).unwrap()),
            "2025-06-13 08:30:15"
        );
        // Exactly the current moment has, by then, passed.
        assert_eq!(
            format_fire_at(parse_wall_clock("23:41", now).unwrap()),
            "2025-06-13 23:41:00"
        );
    }

    /// A date pins the day: a past moment is an error (rolling it forward a
    /// year would fire at a time nobody asked for), and the 30-day ceiling of
    /// the delay form applies to the wall-clock form as well.
    #[test]
    fn wall_clock_date_must_be_future_and_within_the_bound() {
        let now = local_at(2025, 6, 12, 23, 41, 0);
        assert_eq!(
            format_fire_at(parse_wall_clock("2025-06-20 07:15", now).unwrap()),
            "2025-06-20 07:15:00"
        );
        assert_eq!(
            format_fire_at(parse_wall_clock("2025-06-20T07:15:30", now).unwrap()),
            "2025-06-20 07:15:30"
        );

        let past = parse_wall_clock("2025-06-01 07:15", now).unwrap_err();
        assert!(past.contains("already past"), "{past}");

        let far = parse_wall_clock("2025-09-01 07:15", now).unwrap_err();
        assert!(far.contains("30 days"), "{far}");
    }

    /// Every rejected spelling comes back as a message that names the accepted
    /// forms — the model has to be able to correct itself from the error.
    #[test]
    fn wall_clock_rejects_unreadable_input() {
        let now = local_at(2025, 6, 12, 12, 0, 0);
        for bad in [
            "",
            "noon",
            "12",
            "25:00",
            "12:60",
            "2025-13-01 08:00",
            "06/12 08:00",
        ] {
            let err = parse_wall_clock(bad, now).unwrap_err();
            assert!(
                err.contains("HH:MM"),
                "'{bad}' error should list the accepted forms: {err}"
            );
        }
    }

    /// `delay_seconds` and `at` are mutually exclusive: both or neither is the
    /// model's mistake and must be reported, not guessed around.
    #[test]
    fn resolve_fire_at_wants_exactly_one_of_the_two_forms() {
        let now = local_at(2025, 6, 12, 12, 0, 0);
        assert!(resolve_fire_at(None, None, now)
            .unwrap_err()
            .contains("one of delay_seconds or at"));
        assert!(resolve_fire_at(Some(60), Some("08:00"), now)
            .unwrap_err()
            .contains("not both"));

        assert_eq!(
            resolve_fire_at(Some(60), None, now).unwrap(),
            now.timestamp_millis() + 60_000
        );
        assert_eq!(
            resolve_fire_at(None, Some(" 2025-06-20 07:15 "), now).unwrap(),
            parse_wall_clock("2025-06-20 07:15", now).unwrap()
        );
        // An empty `at` is an absent `at` — a model sending `at: ""` alongside
        // a delay meant the delay form.
        assert_eq!(
            resolve_fire_at(Some(30), Some("   "), now).unwrap(),
            now.timestamp_millis() + 30_000
        );
        assert!(resolve_fire_at(None, Some("   "), now).is_err());
    }

    /// The absolute-time guard mirrors the delay window, with a second of slack
    /// at the far end so the parse-then-schedule race cannot reject a time that
    /// was legal a moment earlier.
    #[test]
    fn validate_fire_at_mirrors_the_delay_window() {
        let now = now_ms();
        assert!(validate_fire_at(now - 5_000, now).is_err());
        assert!(validate_fire_at(now, now).is_err());
        assert!(validate_fire_at(now + 1_000, now).is_ok());
        assert!(validate_fire_at(now + (MAX_DELAY_SECONDS as i64) * 1000, now).is_ok());
        assert!(validate_fire_at(now + (MAX_DELAY_SECONDS as i64) * 1000 + 5_000, now).is_err());
    }

    #[test]
    fn registry_persists_and_reloads_soonest_first() {
        let path = temp_path("reload");
        let _ = std::fs::remove_file(&path);

        let registry =
            TimerRegistry::load(path.clone(), SleepLock::for_tests(counting_backend().0));
        registry.insert(entry("later", now_ms() + 60_000));
        registry.insert(entry("sooner", now_ms() + 1_000));

        let reloaded =
            TimerRegistry::load(path.clone(), SleepLock::for_tests(counting_backend().0));
        let ids: Vec<String> = reloaded.list().into_iter().map(|t| t.id).collect();
        assert_eq!(ids, vec!["sooner".to_string(), "later".to_string()]);
        assert_eq!(reloaded.count_for_session("session-a"), 2);

        assert!(reloaded.remove("sooner").is_some());
        assert!(reloaded.remove("sooner").is_none());
        assert_eq!(
            TimerRegistry::load(path.clone(), SleepLock::for_tests(counting_backend().0))
                .list()
                .len(),
            1
        );

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn find_matching_returns_the_pending_duplicate_in_the_same_session() {
        let path = temp_path("match");
        let _ = std::fs::remove_file(&path);
        let registry =
            TimerRegistry::load(path.clone(), SleepLock::for_tests(counting_backend().0));
        registry.insert(entry("one", now_ms() + 60_000));

        assert_eq!(
            registry
                .find_matching("session-a", "collect logs", "check the log file")
                .map(|existing| existing.id),
            Some("one".to_string())
        );
        assert!(registry
            .find_matching("session-a", "collect logs", "other")
            .is_none());
        assert!(registry
            .find_matching("session-b", "collect logs", "check the log file")
            .is_none());

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn remaining_ms_clamps_overdue_timers_to_zero() {
        assert_eq!(entry("overdue", now_ms() - 5_000).remaining_ms(), 0);
        assert!(entry("future", now_ms() + 60_000).remaining_ms() > 0);
    }

    /// Deleting a conversation drops its timers only: a wake-up for a session
    /// that no longer exists would re-inject its message into a dead chat, while
    /// another session's timer must keep running.
    #[test]
    fn remove_for_session_leaves_other_sessions_alone() {
        let path = temp_path("remove-session");
        let _ = std::fs::remove_file(&path);
        let registry =
            TimerRegistry::load(path.clone(), SleepLock::for_tests(counting_backend().0));
        registry.insert(entry("a1", now_ms() + 60_000));
        registry.insert(entry("a2", now_ms() + 120_000));
        registry.insert(TimerEntry {
            session_id: "session-b".to_string(),
            ..entry("b1", now_ms() + 180_000)
        });

        assert_eq!(registry.remove_for_session("session-a"), 2);
        assert_eq!(registry.remove_for_session("session-a"), 0);
        let remaining: Vec<String> = registry.list().into_iter().map(|t| t.id).collect();
        assert_eq!(remaining, vec!["b1".to_string()]);

        // The removal is persisted, so a restart cannot re-arm the deleted chat.
        let reloaded =
            TimerRegistry::load(path.clone(), SleepLock::for_tests(counting_backend().0));
        assert_eq!(reloaded.count_for_session("session-a"), 0);
        assert_eq!(reloaded.count_for_session("session-b"), 1);

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn corrupt_registry_file_loads_empty() {
        let path = temp_path("corrupt");
        std::fs::write(&path, "{ not json").unwrap();
        assert!(
            TimerRegistry::load(path.clone(), SleepLock::for_tests(counting_backend().0))
                .list()
                .is_empty()
        );
        let _ = std::fs::remove_file(&path);
    }

    /// Guards on one lock share the OS acquire: it happens on the first hold
    /// and releases only when the last guard drops.
    #[test]
    fn sleep_lock_refcounts_across_guards() {
        let (backend, transitions) = counting_backend();
        let lock = SleepLock::for_tests(backend);

        let first = lock.acquire();
        assert_eq!(transitions.load(Ordering::SeqCst), 1);
        let second = lock.acquire();
        assert_eq!(transitions.load(Ordering::SeqCst), 1);

        drop(first);
        assert_eq!(transitions.load(Ordering::SeqCst), 1);
        drop(second);
        assert_eq!(transitions.load(Ordering::SeqCst), 0);
    }

    /// The registry parks the sleep guard exactly while timers are pending.
    #[test]
    fn timer_registry_parks_the_sleep_lock_while_timers_pending() {
        let (backend, transitions) = counting_backend();
        let lock = SleepLock::for_tests(backend);
        let registry = TimerRegistry::load(temp_path(crate::events::SLEEP_LOCK), lock);

        registry.insert(entry("a", now_ms() + 60_000));
        registry.insert(entry("b", now_ms() + 60_000));
        assert_eq!(transitions.load(Ordering::SeqCst), 1);

        registry.remove("a");
        assert_eq!(transitions.load(Ordering::SeqCst), 1);
        registry.remove("b");
        assert_eq!(transitions.load(Ordering::SeqCst), 0);
    }

    /// A workspace switch moves the mirror: the old workspace keeps its own
    /// file, and only the new workspace's pending timers stay in memory.
    #[test]
    fn rebase_moves_the_mirror_between_workspaces() {
        let (backend, _) = counting_backend();
        let lock = SleepLock::for_tests(backend);
        let old_path = temp_path("rebase-old");
        let registry = TimerRegistry::load(old_path.clone(), lock);
        registry.insert(entry("old", now_ms() + 60_000));

        let new_dir = std::env::temp_dir().join(format!(
            "rabbit-chat-studio-timer-rebase-new-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&new_dir).unwrap();
        let new_path = new_dir.join("timers.json");
        let pending = vec![entry("new", now_ms() + 60_000)];
        std::fs::write(&new_path, serde_json::to_string_pretty(&pending).unwrap()).unwrap();

        registry.rebase(new_path);
        let ids: Vec<String> = registry.list().into_iter().map(|entry| entry.id).collect();
        assert_eq!(ids, vec!["new".to_string()]);

        // The timer created in the old workspace stays in its own file…
        let old = read_entries(&old_path);
        assert!(old.contains_key("old"));
        assert!(!old.contains_key("new"));

        // …and comes back when that workspace is opened again.
        registry.rebase(old_path.clone());
        let ids: Vec<String> = registry.list().into_iter().map(|entry| entry.id).collect();
        assert_eq!(ids, vec!["old".to_string()]);
        let _ = std::fs::remove_dir_all(&new_dir);
        let _ = std::fs::remove_file(&old_path);
    }

    /// The legacy app-data mirror is moved once; a later one is parked instead
    /// of overwriting the workspace copy.
    #[test]
    fn legacy_mirror_is_migrated_once() {
        let dir = std::env::temp_dir().join(format!(
            "rabbit-chat-studio-timer-migrate-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let legacy = dir.join("timers.json");
        let target = dir.join(".data").join("timers.json");
        std::fs::write(&legacy, "[]").unwrap();

        assert!(migrate_legacy_file(&legacy, &target).is_ok());
        assert!(target.exists());
        assert!(!legacy.exists());

        std::fs::write(&legacy, "[]").unwrap();
        assert!(
            migrate_legacy_file(&legacy, &target).is_err(),
            "an existing workspace mirror is never replaced"
        );
        assert!(dir.join("timers.json.migrated").exists());
        assert!(target.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
