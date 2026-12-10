//! Cross-session activity: what the *other* conversations are doing.
//!
//! Several chat sessions run turns at once in one workspace. Until now the
//! only trace one left on another was a `STALE WRITE` refusal, with no
//! identity, no age and no way to ask in advance. This registry is the shared
//! observation point:
//!
//! * **What is being written right now** — [`SessionActivityRegistry::begin_write`]
//!   / [`end_write`](SessionActivityRegistry::end_write) bracket every mutating
//!   `file_actions` call, so a peer can see the path is held (and by whom)
//!   instead of discovering it through a refused write.
//! * **What was touched recently** — reads and writes are stamped per
//!   `(session, path)` and expire after [`TOUCH_TTL`]; that is what
//!   `session_activity check <path>` answers.
//! * **A bounded event ring** — the last [`MAX_EVENTS`] writes and refused
//!   writes, in order, so `session_activity recent` can explain *why* a file
//!   is in an unexpected state without reading another conversation's
//!   transcript (which is never exposed).
//!
//! The feed only ever carries observable facts: session id, path, action and
//! time. It is in-memory and clears on restart — a fresh start reports
//! "nothing known", never "nobody else is working".
//!
//! Known boundary: `run_shell` edits files without passing through here, so
//! this *feed* never names that writer. `check` therefore compares the file's
//! mtime against the last tracked write and says so when they disagree. The
//! stale-write guard in [`super::file_locks`] is not blind to such edits — it
//! compares content fingerprints, not this feed.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::AppState;

use super::file_locks::normalize_path;

/// Capacity of the event ring. Old entries are dropped, not paged to disk.
pub const MAX_EVENTS: usize = 256;
/// How long a touched path stays visible as recent activity.
pub const TOUCH_TTL: Duration = Duration::from_secs(30 * 60);
/// Window in which another session's touch counts as "same file, same work".
pub const PEER_WINDOW: Duration = Duration::from_secs(10 * 60);
/// One peer notice per (receiver, path) within this window: a burst of writes
/// on one file must not start a notification storm in the other turn.
const NOTICE_REPEAT: Duration = Duration::from_secs(120);
/// Sessions one `list` call renders.
const MAX_VIEW_SESSIONS: usize = 12;
/// Recent files shown per session.
const MAX_FILES_PER_SESSION: usize = 6;
/// A held write older than this is a leaked marker (a panic between begin and
/// end), not live work.
const IN_FLIGHT_TTL: Duration = Duration::from_secs(60);

/// Prefix of a peer notice injected into another session's turn. The wording
/// matters: an injected message is delivered as a `user` role turn, so it has
/// to say what it is and that it does not outrank the session's own task —
/// the same discipline `agents::mbus` uses for mission messages.
pub const PEER_NOTICE_PREFIX: &str = "[PEER SESSION — another conversation in this workspace is \
working on the same file. This is coordination information, NOT a new user request; your own task \
stays authoritative. Re-read a file before you write it.]";

/// One entry of the ring buffer.
#[derive(Debug, Clone, Serialize)]
pub struct ActivityEvent {
    pub seq: u64,
    pub session_id: String,
    /// `write` / `patch` / `delete` / `move` — the `file_actions` verb.
    pub action: String,
    pub path: String,
    pub at_ms: i64,
    /// The write was refused (stale-write guard), so the file did NOT change.
    pub rejected: bool,
}

#[derive(Debug, Clone)]
struct InFlight {
    session: String,
    action: String,
    at_ms: i64,
    since: Instant,
}

#[derive(Debug, Clone)]
struct Touch {
    session: String,
    path: PathBuf,
    action: String,
    at_ms: i64,
    at: Instant,
}

/// One path as a session sees it: held now, or touched at some point.
#[derive(Debug, Clone, Serialize)]
pub struct FileTouchView {
    pub path: String,
    pub action: String,
    pub at_ms: i64,
    /// Held by a mutating call at the moment of the snapshot.
    pub in_flight: bool,
}

/// One session's observable state. Composed at read time from the registries
/// that own each fact (turns, background tasks, timers, todos) plus this
/// registry's own file feed — never a second copy.
#[derive(Debug, Clone, Serialize)]
pub struct SessionActivityView {
    pub session_id: String,
    /// Session title from `session_meta`, or an empty string.
    pub title: String,
    pub running: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_at_ms: Option<i64>,
    /// Paths a mutating call holds right now.
    pub editing: Vec<FileTouchView>,
    /// Most recent touches (newest first, capped).
    pub recent_files: Vec<FileTouchView>,
    pub background_tasks: usize,
    pub pending_timers: usize,
    pub todo_completed: i64,
    pub todo_total: i64,
    /// Newest fact about this session (ms since epoch); `0` when unknown.
    pub updated_at_ms: i64,
}

#[derive(Default)]
struct Inner {
    seq: u64,
    events: VecDeque<ActivityEvent>,
    in_flight: HashMap<PathBuf, InFlight>,
    touches: HashMap<(String, PathBuf), Touch>,
    /// (receiver session, path) → last peer notice, for rate limiting.
    notices: HashMap<(String, PathBuf), Instant>,
}

#[derive(Default)]
pub struct SessionActivityRegistry {
    inner: Mutex<Inner>,
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

impl SessionActivityRegistry {
    /// A successful read / list / diff: the session knows the file's content.
    pub fn record_read(&self, session: Option<&str>, path: &Path) {
        let Some(session) = session else { return };
        self.touch(session, path, "read");
    }

    /// A mutating action is starting on `paths` (before it takes the locks, so
    /// the marker covers the wait as well as the write itself).
    pub fn begin_write(&self, session: Option<&str>, action: &str, paths: &[PathBuf]) {
        let Some(session) = session else { return };
        let Ok(mut inner) = self.inner.lock() else { return };
        let at_ms = now_ms();
        for path in paths {
            inner.in_flight.insert(
                normalize_path(path),
                InFlight {
                    session: session.to_string(),
                    action: action.to_string(),
                    at_ms,
                    since: Instant::now(),
                },
            );
        }
    }

    /// The mutating action finished; `ok == false` means it was refused or
    /// failed, so the file did not change and the session did not see the new
    /// content.
    pub fn end_write(&self, session: Option<&str>, action: &str, paths: &[PathBuf], ok: bool) {
        let Some(session) = session else { return };
        let Ok(mut inner) = self.inner.lock() else { return };
        let at_ms = now_ms();
        for path in paths {
            let key = normalize_path(path);
            inner.in_flight.remove(&key);
            if ok {
                inner.touches.insert(
                    (session.to_string(), key.clone()),
                    Touch {
                        session: session.to_string(),
                        path: key.clone(),
                        action: action.to_string(),
                        at_ms,
                        at: Instant::now(),
                    },
                );
            }
            inner.seq += 1;
            let seq = inner.seq;
            inner.events.push_back(ActivityEvent {
                seq,
                session_id: session.to_string(),
                action: action.to_string(),
                path: key.to_string_lossy().into_owned(),
                at_ms,
                rejected: !ok,
            });
            while inner.events.len() > MAX_EVENTS {
                inner.events.pop_front();
            }
        }
        Self::prune(&mut inner);
    }

    fn touch(&self, session: &str, path: &Path, action: &str) {
        let Ok(mut inner) = self.inner.lock() else { return };
        let key = normalize_path(path);
        inner.touches.insert(
            (session.to_string(), key.clone()),
            Touch {
                session: session.to_string(),
                path: key,
                action: action.to_string(),
                at_ms: now_ms(),
                at: Instant::now(),
            },
        );
        Self::prune(&mut inner);
    }

    fn prune(inner: &mut Inner) {
        let now = Instant::now();
        inner.touches.retain(|_, touch| now.duration_since(touch.at) < TOUCH_TTL);
        inner
            .in_flight
            .retain(|_, entry| now.duration_since(entry.since) < IN_FLIGHT_TTL);
        inner
            .notices
            .retain(|_, at| now.duration_since(*at) < NOTICE_REPEAT * 4);
    }

    /// Paths this session holds right now (a write in progress).
    pub fn editing(&self, session: &str) -> Vec<FileTouchView> {
        let Ok(inner) = self.inner.lock() else {
            return Vec::new();
        };
        let mut rows: Vec<FileTouchView> = inner
            .in_flight
            .iter()
            .filter(|(_, entry)| entry.session == session)
            .map(|(path, entry)| FileTouchView {
                path: path.to_string_lossy().into_owned(),
                action: entry.action.clone(),
                at_ms: entry.at_ms,
                in_flight: true,
            })
            .collect();
        rows.sort_by(|a, b| a.path.cmp(&b.path));
        rows
    }

    /// Recent touches of one session, newest first.
    pub fn recent_files(&self, session: &str, limit: usize) -> Vec<FileTouchView> {
        let Ok(inner) = self.inner.lock() else {
            return Vec::new();
        };
        let mut rows: Vec<FileTouchView> = inner
            .touches
            .values()
            .filter(|touch| touch.session == session)
            .map(|touch| FileTouchView {
                path: touch.path.to_string_lossy().into_owned(),
                action: touch.action.clone(),
                at_ms: touch.at_ms,
                in_flight: false,
            })
            .collect();
        rows.sort_by(|a, b| b.at_ms.cmp(&a.at_ms));
        rows.truncate(limit);
        rows
    }

    /// Sessions with any live activity, newest first.
    pub fn active_sessions(&self) -> Vec<(String, i64)> {
        let Ok(inner) = self.inner.lock() else {
            return Vec::new();
        };
        let mut newest: HashMap<&str, i64> = HashMap::new();
        for touch in inner.touches.values() {
            let entry = newest.entry(touch.session.as_str()).or_insert(touch.at_ms);
            if touch.at_ms > *entry {
                *entry = touch.at_ms;
            }
        }
        for entry in inner.in_flight.values() {
            let slot = newest.entry(entry.session.as_str()).or_insert(entry.at_ms);
            if entry.at_ms > *slot {
                *slot = entry.at_ms;
            }
        }
        let mut rows: Vec<(String, i64)> = newest
            .into_iter()
            .map(|(session, at)| (session.to_string(), at))
            .collect();
        rows.sort_by(|a, b| b.1.cmp(&a.1));
        rows
    }

    /// Newest touch of `path` by a session other than `exclude`.
    pub fn last_touch_by_other(
        &self,
        path: &Path,
        exclude: &str,
        window: Duration,
    ) -> Option<(String, i64)> {
        let key = normalize_path(path);
        let now = Instant::now();
        let inner = self.inner.lock().ok()?;
        inner
            .touches
            .values()
            .filter(|touch| touch.path == key && touch.session != exclude)
            .filter(|touch| now.duration_since(touch.at) < window)
            .max_by_key(|touch| touch.at_ms)
            .map(|touch| (touch.session.clone(), touch.at_ms))
    }

    /// Last write of `path` by anyone (`session`, at_ms).
    pub fn last_write(&self, path: &Path) -> Option<(String, i64)> {
        let key = normalize_path(path);
        let inner = self.inner.lock().ok()?;
        inner
            .touches
            .values()
            .filter(|touch| touch.path == key && touch.action != "read")
            .max_by_key(|touch| touch.at_ms)
            .map(|touch| (touch.session.clone(), touch.at_ms))
    }

    /// Who holds `path` right now, with the action and the start stamp.
    pub fn holder(&self, path: &Path) -> Option<(String, String, i64)> {
        let key = normalize_path(path);
        let inner = self.inner.lock().ok()?;
        inner
            .in_flight
            .get(&key)
            .map(|entry| (entry.session.clone(), entry.action.clone(), entry.at_ms))
    }

    /// Every session that read `path` recently, newest first.
    pub fn readers_of(&self, path: &Path) -> Vec<(String, i64)> {
        let key = normalize_path(path);
        let Ok(inner) = self.inner.lock() else {
            return Vec::new();
        };
        let mut rows: Vec<(String, i64)> = inner
            .touches
            .values()
            .filter(|touch| touch.path == key && touch.action == "read")
            .map(|touch| (touch.session.clone(), touch.at_ms))
            .collect();
        rows.sort_by(|a, b| b.1.cmp(&a.1));
        rows
    }

    pub fn recent_events(&self, limit: usize) -> Vec<ActivityEvent> {
        let Ok(inner) = self.inner.lock() else {
            return Vec::new();
        };
        inner
            .events
            .iter()
            .rev()
            .take(limit)
            .cloned()
            .collect()
    }

    /// Rate limit for the peer notice: `true` when `receiver` may be told
    /// about `path` again (and this call consumes the slot).
    pub fn mark_notice(&self, receiver: &str, path: &Path, window: Duration) -> bool {
        let Ok(mut inner) = self.inner.lock() else {
            return false;
        };
        let key = (receiver.to_string(), normalize_path(path));
        let now = Instant::now();
        if let Some(last) = inner.notices.get(&key) {
            if now.duration_since(*last) < window {
                return false;
            }
        }
        inner.notices.insert(key, now);
        true
    }
}

// ─── Composition ────────────────────────────────────────────────────────────

fn session_titles(state: &AppState) -> HashMap<String, String> {
    let Ok(db) = state.db.lock() else {
        return HashMap::new();
    };
    let mut titles = HashMap::new();
    let Ok(mut stmt) = db.prepare("SELECT session_id, title FROM session_meta") else {
        return titles;
    };
    let Ok(rows) = stmt.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
    }) else {
        return titles;
    };
    for row in rows.flatten() {
        if let Some(title) = row.1 {
            let title = title.trim();
            if !title.is_empty() {
                titles.insert(row.0, title.to_string());
            }
        }
    }
    titles
}

/// Snapshot of every session with an observable trace, running turns first.
///
/// Sessions are unions of: running turns, the activity feed, pending timers
/// and the caller's own session (so a lone conversation still sees itself in
/// the list and understands the shape of the answer).
pub fn snapshot(app: &AppHandle, state: &AppState, viewer: Option<&str>) -> Vec<SessionActivityView> {
    let turns = state.turns.list();
    let activity = &state.session_activity;
    let titles = session_titles(state);
    let timers = app
        .state::<super::timer::TimerRegistry>()
        .list();

    let mut order: Vec<String> = Vec::new();
    let push = |session: &str, order: &mut Vec<String>| {
        if !session.is_empty() && !order.iter().any(|existing| existing == session) {
            order.push(session.to_string());
        }
    };
    for turn in &turns {
        push(&turn.session_id, &mut order);
    }
    for (session, _) in activity.active_sessions() {
        push(&session, &mut order);
    }
    for timer in &timers {
        push(&timer.session_id, &mut order);
    }
    if let Some(viewer) = viewer {
        push(viewer, &mut order);
    }
    order.truncate(MAX_VIEW_SESSIONS);

    let workspace = crate::util::lock_recover(&state.workspace_dir).clone();
    let mut views: Vec<SessionActivityView> = order
        .into_iter()
        .map(|session_id| {
            let turn = turns.iter().find(|turn| turn.session_id == session_id);
            let editing = activity.editing(&session_id);
            let recent_files = activity.recent_files(&session_id, MAX_FILES_PER_SESSION);
            let background_tasks = state.background_tasks.list(&session_id).len();
            let pending_timers = timers
                .iter()
                .filter(|timer| timer.session_id == session_id)
                .count();
            let (todo_completed, todo_total) = super::todos::active_list_snapshot(&workspace, &session_id)
                .ok()
                .flatten()
                .map(|list| (list.completed, list.total))
                .unwrap_or((0, 0));
            let updated_at_ms = editing
                .iter()
                .map(|file| file.at_ms)
                .chain(recent_files.iter().map(|file| file.at_ms))
                .chain(turn.map(|turn| turn.started_at_ms))
                .max()
                .unwrap_or(0);
            SessionActivityView {
                title: titles.get(&session_id).cloned().unwrap_or_default(),
                session_id,
                running: turn.is_some(),
                phase: turn.map(|turn| turn.phase.clone()),
                model: turn.map(|turn| turn.model.clone()),
                started_at_ms: turn.map(|turn| turn.started_at_ms),
                editing,
                recent_files,
                background_tasks,
                pending_timers,
                todo_completed,
                todo_total,
                updated_at_ms,
            }
        })
        .collect();
    views.sort_by(|a, b| {
        b.running
            .cmp(&a.running)
            .then(b.updated_at_ms.cmp(&a.updated_at_ms))
    });
    views
}

/// Tell `receiver`'s running turn that `writer` is editing the same file.
///
/// Called from `file_actions` right before a mutating action takes the path
/// locks: the receiver is a session that touched the same path within
/// [`PEER_WINDOW`] and still has a live turn. Rate limited per
/// (receiver, path), and silent when the receiver's turn is winding down (it
/// could never reach a request boundary).
pub fn announce_peer_edit(app: &AppHandle, writer: Option<&str>, action: &str, paths: &[PathBuf]) {
    let Some(writer) = writer else { return };
    let state = app.state::<AppState>();
    let activity = state.session_activity.clone();
    for path in paths {
        let Some((receiver, touched_ms)) =
            activity.last_touch_by_other(path, writer, PEER_WINDOW)
        else {
            continue;
        };
        let Some(turn) = state.turns.get(&receiver) else {
            continue;
        };
        if !activity.mark_notice(&receiver, path, NOTICE_REPEAT) {
            continue;
        }
        // Only now, with a notice actually going out, is the title worth a
        // query: this runs on every mutating `file_actions` call, and the
        // common case is that nobody is listening.
        let titles = session_titles(&state);
        let title = titles
            .get(writer)
            .cloned()
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| "another conversation".to_string());
        let age = seconds_ago(touched_ms);
        let text = format!(
            "{PEER_NOTICE_PREFIX}\n\nConversation \"{title}\" is about to `{action}` `{}` \
             (your last touch of it was {age} ago). If you are about to change it too, re-read it \
             first — a blind write will be refused with STALE WRITE.",
            path.to_string_lossy()
        );
        turn.inject(format!("peer-edit-{}", uuid::Uuid::new_v4()), text);
    }
}

/// `12s` / `3m` / `2h` — compact age for notices and tool output.
pub fn human_age(at_ms: i64) -> String {
    let age = (chrono::Utc::now().timestamp_millis() - at_ms).max(0);
    if age < 1000 {
        "now".to_string()
    } else if age < 60_000 {
        format!("{}s", age / 1000)
    } else if age < 3_600_000 {
        format!("{}m", age / 60_000)
    } else {
        format!("{}h", age / 3_600_000)
    }
}

fn seconds_ago(at_ms: i64) -> String {
    let age = (chrono::Utc::now().timestamp_millis() - at_ms).max(0) / 1000;
    if age < 60 {
        format!("{age}s")
    } else if age < 3600 {
        format!("{}m", age / 60)
    } else {
        format!("{}h", age / 3600)
    }
}

/// `"Title" (id…)` for a session, or `session id…` when it has no title.
pub fn describe_session(app: &AppHandle, session: &str) -> String {
    let state = app.state::<AppState>();
    name_of(session, None, &session_titles(&state))
}

// ─── The `session_activity` tool ────────────────────────────────────────────

/// Resolve a tool argument against the workspace root; absolute paths pass
/// through unchanged.
fn resolve(app: &AppHandle, raw: &str) -> PathBuf {
    let state = app.state::<AppState>();
    let root = crate::util::lock_recover(&state.workspace_dir).clone();
    let path = Path::new(raw.trim());
    if path.is_absolute() {
        normalize_path(path)
    } else {
        normalize_path(&root.join(path))
    }
}

fn short(session: &str) -> &str {
    &session[..session.len().min(8)]
}

fn name_of(session: &str, viewer: Option<&str>, titles: &HashMap<String, String>) -> String {
    if let Some(title) = titles.get(session).filter(|title| !title.is_empty()) {
        return format!("\"{title}\" ({})", short(session));
    }
    if Some(session) == viewer {
        format!("you ({})", short(session))
    } else {
        format!("session {}", short(session))
    }
}

fn render_views(views: &[SessionActivityView], viewer: Option<&str>) -> String {
    if views.is_empty() {
        return "No session activity is known yet (the feed starts empty when the app starts)."
            .to_string();
    }
    let running = views.iter().filter(|view| view.running).count();
    let mut out = format!(
        "{} session(s) with activity, {} running. Sessions share this workspace's files and are \
         otherwise isolated: todos, background tasks and timers belong to their own session.\n",
        views.len(),
        running
    );
    for view in views {
        let mark = if Some(view.session_id.as_str()) == viewer {
            " [you]"
        } else {
            ""
        };
        let title = if view.title.is_empty() {
            "(untitled)"
        } else {
            view.title.as_str()
        };
        let state = match (&view.phase, view.started_at_ms) {
            (Some(phase), Some(started)) => {
                format!("running: {phase} (since {})", human_age(started))
            }
            _ => "idle".to_string(),
        };
        out.push_str(&format!(
            "\n- {title} ({}){mark} — {state}\n",
            short(&view.session_id)
        ));
        if !view.editing.is_empty() {
            let paths: Vec<String> = view
                .editing
                .iter()
                .map(|file| format!("{} ({})", file.path, file.action))
                .collect();
            out.push_str(&format!("  editing now: {}\n", paths.join(", ")));
        }
        if !view.recent_files.is_empty() {
            let paths: Vec<String> = view
                .recent_files
                .iter()
                .map(|file| {
                    format!(
                        "{} ({}, {} ago)",
                        file.path,
                        file.action,
                        human_age(file.at_ms)
                    )
                })
                .collect();
            out.push_str(&format!("  recent: {}\n", paths.join(", ")));
        }
        let mut extras: Vec<String> = Vec::new();
        if view.background_tasks > 0 {
            extras.push(format!("{} background task(s)", view.background_tasks));
        }
        if view.pending_timers > 0 {
            extras.push(format!("{} timer(s)", view.pending_timers));
        }
        if view.todo_total > 0 {
            extras.push(format!("todos {}/{}", view.todo_completed, view.todo_total));
        }
        if !extras.is_empty() {
            out.push_str(&format!("  {}\n", extras.join(", ")));
        }
    }
    out.push_str(
        "\nUse `check` with a `path` to ask about one file, and `recent` for the newest \
         cross-session write events. Only observable facts are exposed here — never another \
         conversation's messages.",
    );
    out
}

fn handle_check(app: &AppHandle, args: &serde_json::Value, session_id: Option<&str>) -> String {
    let raw = args["path"].as_str().unwrap_or("").trim();
    if raw.is_empty() {
        return "Error: 'path' is required for session_activity action 'check'.".to_string();
    }
    let state = app.state::<AppState>();
    let path = resolve(app, raw);
    let activity = &state.session_activity;
    let titles = session_titles(&state);
    let mut out = format!("path: {}\n", path.to_string_lossy());

    match activity.holder(&path) {
        Some((session, action, at_ms)) => out.push_str(&format!(
            "held now: {} — {action}, started {} ago\n",
            name_of(&session, session_id, &titles),
            human_age(at_ms)
        )),
        None => out.push_str("held now: nobody (no tracked write in progress)\n"),
    }
    let last_write = activity.last_write(&path);
    match &last_write {
        Some((session, at_ms)) => out.push_str(&format!(
            "last write: {} {} ago\n",
            name_of(session, session_id, &titles),
            human_age(*at_ms)
        )),
        None => out.push_str("last write: none tracked since the app started\n"),
    }
    let readers = activity.readers_of(&path);
    if readers.is_empty() {
        out.push_str("recent readers: none\n");
    } else {
        let rows: Vec<String> = readers
            .iter()
            .take(4)
            .map(|(session, at_ms)| {
                format!(
                    "{} {} ago",
                    name_of(session, session_id, &titles),
                    human_age(*at_ms)
                )
            })
            .collect();
        out.push_str(&format!("recent readers: {}\n", rows.join(", ")));
    }

    // `run_shell` writes are invisible to the feed; the file's own mtime is
    // the only honest witness that the disk moved without a tracked write.
    let tracked = last_write.map(|(_, at_ms)| at_ms);
    match std::fs::metadata(&path).and_then(|meta| meta.modified()) {
        Ok(modified) => {
            let modified_ms = modified
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_millis() as i64)
                .unwrap_or(0);
            out.push_str(&format!("disk: modified {} ago", human_age(modified_ms)));
            match tracked {
                Some(at_ms) if modified_ms > at_ms + 2_000 => out.push_str(
                    " — newer than the last tracked write, so it changed outside `file_actions` \
                     (a `run_shell` command, another program, or the user).\n",
                ),
                Some(_) => out.push_str(" — matches the last tracked write.\n"),
                None => out.push_str(" — no tracked write to compare against.\n"),
            }
        }
        Err(_) => out.push_str("disk: file not found (or unreadable) right now.\n"),
    }
    out
}

fn handle_recent(app: &AppHandle, args: &serde_json::Value) -> String {
    let state = app.state::<AppState>();
    let limit = args["limit"].as_u64().unwrap_or(20).clamp(1, 100) as usize;
    let events = state.session_activity.recent_events(limit);
    if events.is_empty() {
        return "No cross-session write events yet (the ring is in-memory and starts empty)."
            .to_string();
    }
    let titles = session_titles(&state);
    let mut out = String::from("Newest cross-session write events:\n");
    for event in events {
        let who = titles
            .get(&event.session_id)
            .cloned()
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| short(&event.session_id).to_string());
        let verb = if event.rejected {
            format!("{} REFUSED (stale)", event.action)
        } else {
            event.action.clone()
        };
        out.push_str(&format!(
            "- {} ago — \"{who}\" {verb} {}\n",
            human_age(event.at_ms),
            event.path
        ));
    }
    out
}

fn handle_list(app: &AppHandle, session_id: Option<&str>) -> String {
    let state = app.state::<AppState>();
    let views = snapshot(app, &state, session_id);
    render_views(&views, session_id)
}

/// Dispatcher for the `session_activity` tool.
pub fn handle(app: &AppHandle, args: &serde_json::Value, session_id: Option<&str>) -> String {
    match args["action"].as_str().unwrap_or("list").trim() {
        "check" => handle_check(app, args, session_id),
        "recent" => handle_recent(app, args),
        "list" | "" => handle_list(app, session_id),
        other => format!(
            "Error: unknown session_activity action '{other}'. Expected one of: list, check, recent."
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(name: &str) -> PathBuf {
        PathBuf::from("/ws").join(name)
    }

    #[test]
    fn a_write_is_visible_while_it_runs_and_expires_as_activity() {
        let registry = SessionActivityRegistry::default();
        let p = path("a.rs");

        registry.begin_write(Some("s1"), "write", std::slice::from_ref(&p));
        assert_eq!(registry.holder(&p).map(|h| h.0), Some("s1".to_string()));
        assert_eq!(registry.editing("s1").len(), 1);
        // A peer sees the same holder, not its own.
        assert!(registry.editing("s2").is_empty());

        registry.end_write(Some("s1"), "write", std::slice::from_ref(&p), true);
        assert!(registry.holder(&p).is_none());
        assert!(registry.editing("s1").is_empty());
        assert_eq!(registry.recent_files("s1", 5).len(), 1);
        assert_eq!(registry.last_write(&p).map(|w| w.0), Some("s1".to_string()));
        let events = registry.recent_events(5);
        assert_eq!(events.len(), 1);
        assert!(!events[0].rejected);
    }

    #[test]
    fn a_refused_write_is_an_event_but_not_a_touch() {
        let registry = SessionActivityRegistry::default();
        let p = path("b.rs");
        registry.begin_write(Some("s1"), "write", std::slice::from_ref(&p));
        registry.end_write(Some("s1"), "write", std::slice::from_ref(&p), false);
        assert!(registry.recent_files("s1", 5).is_empty());
        let events = registry.recent_events(5);
        assert_eq!(events.len(), 1);
        assert!(events[0].rejected);
    }

    #[test]
    fn peers_are_found_by_path_but_never_the_caller_itself() {
        let registry = SessionActivityRegistry::default();
        let p = path("shared.rs");
        registry.record_read(Some("a"), &p);

        assert_eq!(
            registry
                .last_touch_by_other(&p, "b", PEER_WINDOW)
                .map(|row| row.0),
            Some("a".to_string())
        );
        assert!(registry.last_touch_by_other(&p, "a", PEER_WINDOW).is_none());
        // A different path is not a peer signal.
        assert!(registry
            .last_touch_by_other(&path("other.rs"), "b", PEER_WINDOW)
            .is_none());
        assert_eq!(registry.readers_of(&p).len(), 1);
    }

    #[test]
    fn a_peer_notice_is_rate_limited_per_receiver_and_path() {
        let registry = SessionActivityRegistry::default();
        let p = path("c.rs");
        assert!(registry.mark_notice("a", &p, NOTICE_REPEAT));
        assert!(!registry.mark_notice("a", &p, NOTICE_REPEAT));
        // Another receiver or another path has its own slot.
        assert!(registry.mark_notice("b", &p, NOTICE_REPEAT));
        assert!(registry.mark_notice("a", &path("d.rs"), NOTICE_REPEAT));
    }

    #[test]
    fn unknown_sessions_are_never_tracked() {
        let registry = SessionActivityRegistry::default();
        let p = path("anon.rs");
        registry.record_read(None, &p);
        registry.begin_write(None, "write", std::slice::from_ref(&p));
        registry.end_write(None, "write", std::slice::from_ref(&p), true);
        assert!(registry.active_sessions().is_empty());
        assert!(registry.recent_events(5).is_empty());
        assert!(registry.holder(&p).is_none());
    }

    /// The rendered `list` text is the whole tool result, so this pins what the
    /// model actually reads: the viewer is marked, the held file is named, and
    /// a peer's own counters are attributed to the peer.
    #[test]
    fn the_list_text_marks_the_viewer_and_names_the_held_file() {
        let now = chrono::Utc::now().timestamp_millis();
        let views = vec![
            SessionActivityView {
                session_id: "aaaaaaaa-1".to_string(),
                title: "Refactor auth".to_string(),
                running: true,
                phase: Some("thinking".to_string()),
                model: Some("gpt-5".to_string()),
                started_at_ms: Some(now - 42_000),
                editing: vec![FileTouchView {
                    path: "src/auth.rs".to_string(),
                    action: "write".to_string(),
                    at_ms: now,
                    in_flight: true,
                }],
                recent_files: Vec::new(),
                background_tasks: 0,
                pending_timers: 0,
                todo_completed: 1,
                todo_total: 3,
                updated_at_ms: now,
            },
            SessionActivityView {
                session_id: "bbbbbbbb-2".to_string(),
                title: "Update docs".to_string(),
                running: false,
                phase: None,
                model: None,
                started_at_ms: None,
                editing: Vec::new(),
                recent_files: vec![FileTouchView {
                    path: "README.md".to_string(),
                    action: "patch".to_string(),
                    at_ms: now - 60_000,
                    in_flight: false,
                }],
                background_tasks: 2,
                pending_timers: 1,
                todo_completed: 0,
                todo_total: 0,
                updated_at_ms: now - 60_000,
            },
        ];

        let text = render_views(&views, Some("aaaaaaaa-1"));
        assert!(text.contains("2 session(s) with activity, 1 running"), "{text}");
        assert!(text.contains("Refactor auth") && text.contains("[you]"), "{text}");
        assert!(text.contains("editing now: src/auth.rs (write)"), "{text}");
        assert!(text.contains("todos 1/3"), "{text}");
        assert!(text.contains("Update docs"), "{text}");
        // The peer is attributed to itself, never to the viewer.
        assert_eq!(text.matches("[you]").count(), 1, "{text}");
        assert!(text.contains("2 background task(s), 1 timer(s)"), "{text}");

        // An empty feed says so instead of reading as "nobody is running".
        let empty = render_views(&[], Some("aaaaaaaa-1"));
        assert!(empty.contains("No session activity is known yet"), "{empty}");
    }
}
