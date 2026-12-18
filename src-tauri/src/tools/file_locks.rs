//! Cross-conversation file race protection for `file_actions`.
//!
//! Several chat sessions can run turns at once in one workspace, and two of
//! them editing the same file blind is how silent overwrites happen. Two
//! complementary defences, both scoped to the structured `file_actions` tool:
//!
//! * **Path locks** — every mutating action (write / patch / delete / move)
//!   takes per-path async mutexes first, so two mutating calls on the same
//!   path can never interleave their backup + write + note sequence, and a
//!   `.bak` copy never snapshots a half-applied state. Multiple paths (move)
//!   are locked in sorted order, so two moves in opposite directions cannot
//!   deadlock.
//! * **Stale-write rejection** — the registry remembers, per path, who wrote
//!   it last and when, plus the last time each session read it. When a session
//!   writes a file that ANOTHER session modified after this session's last
//!   read, the write is refused with an explicit "re-read and retry" error
//!   instead of clobbering the other conversation's change. `patch` still has
//!   its own context matching as a second line of defence; `write` is a blind
//!   overwrite, so it is the case this guard exists for.
//!
//!   The verdict has two halves — "you must have read an existing file" and
//!   "it must not have changed since your read" — and which of them applies is
//!   [`StaleGate`]: `write` and an existing `move` destination take both
//!   (`Full`), `delete` and a `move` source take only the second
//!   (`ChangedSinceRead`: they destroy or relocate content without depending
//!   on it, and a binary file such as a PNG can never be read at all — `read`
//!   needs valid UTF-8 — so the read gate would make it undeletable forever).
//!
//! * **The file is its own witness** — a read stamp and a write record both
//!   carry a fingerprint of the content they refer to. Inside the lock, the
//!   guard compares the file's *current* fingerprint against the one the
//!   session read. A change made by anything that bypasses this registry
//!   (`run_shell`, the user's editor, `git checkout`, another app) therefore
//!   reads as stale too, instead of being overwritten blind. The registry is
//!   still in-memory and still clears on restart; what survives a restart is
//!   the "you have not read this file" half of the verdict, because that needs
//!   no memory — only the fact that the file exists.
//!
//! Both defences also report what they are doing to the shared
//! [`SessionActivityRegistry`](super::session_activity::SessionActivityRegistry),
//! which is how the *other* conversations can see a path is being edited
//! instead of only learning it from a refused write.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use super::session_activity::SessionActivityRegistry;

/// Identity of the writer behind a mutating call.
///
/// A sub-agent's tool calls run under the parent chat's `session_id`, so two
/// missions of one conversation used to count as one writer: their writes
/// were "our own" to each other and clobbered freely. The mission id (`task`
/// here) splits them. The feed and the peer notices still key on `session`,
/// so the UI keeps showing one conversation.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WriterId {
    pub session: String,
    /// Sub-agent mission / background task the call runs in, if any.
    pub task: Option<String>,
}

impl WriterId {
    /// `session` as the chat id and `mission_id` as the task; `None` for
    /// either means "no narrower identity known".
    pub fn new(session: Option<&str>, mission_id: Option<&str>) -> Self {
        Self {
            session: session.unwrap_or(ANONYMOUS_SESSION).to_string(),
            task: mission_id.map(str::to_string),
        }
    }

    /// Panel / maintenance callers carry no session and never take part in
    /// the staleness verdict.
    pub fn is_anonymous(&self) -> bool {
        self.session == ANONYMOUS_SESSION
    }

    /// The key every in-memory map is indexed by.
    fn key(&self) -> String {
        match &self.task {
            Some(task) => format!("{session}\u{1f}{task}", session = self.session),
            None => self.session.clone(),
        }
    }
}

/// How much of the staleness check applies to one path of a mutating call.
///
/// Two halves make up the verdict: "you must have read an existing file" and
/// "it must not have changed since your read". Which halves apply follows from
/// what the action does with the file:
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum StaleGate {
    /// Lock only, no verdict — `patch`, whose hunks carry their own proof of
    /// the content.
    Off,
    /// Refuse only a path that changed after THIS writer last read it; an
    /// unseen path is fine — `delete` and a `move` source, which destroy or
    /// relocate content without depending on it. A binary file (PNG, PDF, an
    /// archive) can never be read at all, so the read half would make it
    /// permanently undeletable.
    ChangedSinceRead,
    /// Refuse an unseen existing path too — `write` and a `move` destination,
    /// which overwrite content blind.
    Full,
}

/// Fingerprint of a file's content: FxHash-style 64-bit over the bytes, with
/// the length mixed in. Not cryptographic — it only has to notice that two
/// snapshots differ; a hash collision would need a deliberately crafted
/// pair, and the context matching of `patch` is the second line of defence.
/// `None` when the path does not exist or cannot be read.
pub(crate) fn fingerprint(path: &Path) -> Option<u64> {
    let bytes = std::fs::read(path).ok()?;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.len().hash(&mut hasher);
    hasher.write(&bytes);
    Some(hasher.finish())
}

/// Who wrote a path last, when, and what it looked like afterwards.
struct PathRecord {
    last_write: Option<(WriterId, Instant, u64)>,
}

#[derive(Default)]
pub struct FileLockRegistry {
    /// One lock per path, created on demand. The map itself is short-lived
    /// state (`std::sync::Mutex`); the values are `tokio` mutexes because the
    /// actions run inside async commands.
    locks: Mutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>,
    records: Mutex<HashMap<PathBuf, PathRecord>>,
    /// `(writer, path)` → last read: when, and the content as it was then.
    /// Pruned by writes and deletes; entries are small and bounded by
    /// sessions × paths actually touched.
    reads: Mutex<HashMap<(String, PathBuf), ReadStamp>>,
    /// Shared cross-session feed. `None` in unit tests and for a registry
    /// built without an `AppState`; every hook is then a no-op.
    activity: Option<Arc<SessionActivityRegistry>>,
}

/// What a session saw when it last read a path.
#[derive(Debug, Clone, Copy)]
struct ReadStamp {
    fingerprint: u64,
}

/// Stable key for a path: components instead of the raw spelling, so `a/b`,
/// `a//b` and `./a/b` share one entry. Paths that reach here already resolved
/// through `resolve_input_path` (absolute, workspace-contained); the
/// components pass is just the last normalisation step.
pub(crate) fn normalize_path(path: &Path) -> PathBuf {
    path.components()
        .filter(|c| !matches!(c, Component::CurDir))
        .collect()
}

/// Key for the registry's per-path maps. `normalize_path` plus the fold that
/// makes one file one entry across the two ways a path reaches the registry.
///
/// Key a path is recorded under: the platform folds what Windows would
/// otherwise spell two ways (`\\?\` verbatim prefix, drive-letter case).
fn lock_key(path: &Path) -> PathBuf {
    crate::platform::lock_key(path)
}

/// Session key used when the caller has no chat session (a panel-driven call,
/// a background task without one). Such callers do not participate in the
/// staleness check — their writes are recorded under this key and never count
/// as "another conversation modified the file".
const ANONYMOUS_SESSION: &str = "(no session)";

/// Fingerprint value for "the path did not exist when looked at".
const ABSENT: u64 = u64::MAX;

impl FileLockRegistry {
    /// A registry that publishes its locks and reads to `activity`, so the
    /// other conversations can observe what this one is editing.
    pub fn with_activity(activity: Arc<SessionActivityRegistry>) -> Self {
        Self {
            activity: Some(activity),
            ..Default::default()
        }
    }

    /// Record that `session` read `path` (a successful read / list / diff).
    /// Session-level only: fine for the authoring gates, which never run
    /// inside a sub-agent mission.
    pub fn record_read(&self, session: Option<&str>, path: &Path) {
        self.record_read_by(&WriterId::new(session, None), path);
    }

    /// Record that `writer` read `path`, stamping the content it saw.
    pub fn record_read_by(&self, writer: &WriterId, path: &Path) {
        if writer.is_anonymous() {
            return;
        }
        let stamp = match fingerprint(path) {
            Some(fingerprint) => ReadStamp { fingerprint },
            // The path does not exist (yet): a read of a missing file is
            // still a read, and the stamp must say "nothing was there".
            None => ReadStamp { fingerprint: ABSENT },
        };
        if let Ok(mut reads) = self.reads.lock() {
            reads.insert((writer.key(), lock_key(path)), stamp);
        }
        if let Some(activity) = &self.activity {
            activity.record_read(Some(&writer.session), path);
        }
    }

    /// Record that `session` successfully wrote `path`.
    pub fn note_write(&self, session: Option<&str>, path: &Path) {
        self.note_write_by(&WriterId::new(session, None), path);
    }

    /// Record that `writer` wrote `path`, stamping the content now on disk.
    pub fn note_write_by(&self, writer: &WriterId, path: &Path) {
        let key = lock_key(path);
        let now = Instant::now();
        let fingerprint = fingerprint(path).unwrap_or(ABSENT);
        if let Ok(mut records) = self.records.lock() {
            records.insert(
                key.clone(),
                PathRecord {
                    last_write: Some((writer.clone(), now, fingerprint)),
                },
            );
        }
        // The writer has seen the newest state of the path; its read stamp
        // would only age the comparison. Every OTHER reader's stamp stays, so
        // their next write is compared against the content they actually saw.
        if let Ok(mut reads) = self.reads.lock() {
            reads.remove(&(writer.key(), key));
        }
    }

    /// Forget the write record of a path that no longer exists (delete / move
    /// source), so a recreated file does not inherit a stale-history verdict.
    pub fn forget(&self, path: &Path) {
        let key = lock_key(path);
        if let Ok(mut records) = self.records.lock() {
            records.remove(&key);
        }
        if let Ok(mut reads) = self.reads.lock() {
            reads.retain(|(_, p), _| p != &key);
        }
    }

    /// Lock `paths` (sorted, deadlock-free) and run `f` inside the guards
    /// after the staleness check passed for every path.
    ///
    /// The check-then-write happens entirely inside the locks: two sessions
    /// writing the same path are serialised, and the second one sees the
    /// first one's `note_write` — so the only way through is a fresh read.
    /// `f` must be synchronous file IO (no awaits between taking the guards
    /// and dropping them) and returns the tool result; a result that reads
    /// like an error (the same `tool_output_is_error` convention every tool
    /// layer uses) did NOT touch the file, so no new "last write" is
    /// published for it.
    pub async fn with_write_guard(
        &self,
        session: Option<&str>,
        paths: &[PathBuf],
        f: impl FnOnce() -> String,
    ) -> Result<String, String> {
        self.with_write_guard_labeled(session, "write", paths, f).await
    }

    /// Same guard with the full writer identity (session + mission).
    pub async fn with_write_guard_as(
        &self,
        writer: &WriterId,
        action: &str,
        paths: &[PathBuf],
        f: impl FnOnce() -> String,
    ) -> Result<String, String> {
        let gated: Vec<(PathBuf, StaleGate)> = paths
            .iter()
            .map(|p| (p.clone(), StaleGate::Full))
            .collect();
        self.with_guard_as(writer, action, &gated, f).await
    }

    /// Path lock only, no staleness check — for `patch`, whose hunks carry
    /// their own proof of the file's content (every old line must match, or
    /// the patch engine refuses). The lock still serialises two writers on
    /// the same path, and a successful patch is published as the writer's
    /// last write like any other.
    pub async fn with_path_lock_as(
        &self,
        writer: &WriterId,
        action: &str,
        paths: &[PathBuf],
        f: impl FnOnce() -> String,
    ) -> Result<String, String> {
        let gated: Vec<(PathBuf, StaleGate)> = paths
            .iter()
            .map(|p| (p.clone(), StaleGate::Off))
            .collect();
        self.with_guard_as(writer, action, &gated, f).await
    }

    /// Lock every path and run `f` under one [`StaleGate`] per path — the core
    /// the two wrappers above delegate to, and what `delete` (an unseen file
    /// is deletable) and `move` (source vs destination) call directly. A path
    /// listed twice keeps its strictest gate. Whatever its gate, every path is
    /// reported to the shared activity feed and recorded as the writer's last
    /// write when `f` succeeded.
    pub async fn with_guard_as(
        &self,
        writer: &WriterId,
        action: &str,
        paths: &[(PathBuf, StaleGate)],
        f: impl FnOnce() -> String,
    ) -> Result<String, String> {
        let plain: Vec<PathBuf> = paths.iter().map(|(p, _)| p.clone()).collect();
        if let Some(activity) = &self.activity {
            activity.begin_write(Some(&writer.session), action, &plain);
        }
        let result = self.guarded(writer, paths, f).await;
        if let Some(activity) = &self.activity {
            activity.end_write(Some(&writer.session), action, &plain, result.is_ok());
        }
        result
    }

    /// Same guard, carrying the `file_actions` verb (`patch` / `delete` /
    /// `move`) into the shared activity feed, so a peer sees *what* is being
    /// done to the path and not just that it is busy.
    pub async fn with_write_guard_labeled(
        &self,
        session: Option<&str>,
        action: &str,
        paths: &[PathBuf],
        f: impl FnOnce() -> String,
    ) -> Result<String, String> {
        self.with_write_guard_as(&WriterId::new(session, None), action, paths, f)
            .await
    }

    /// Every path whose gate is not [`StaleGate::Off`] runs
    /// [`Self::stale_reason`] before `f`; `Off` is `patch`, whose context
    /// match already refuses a file that changed under the hunks (see
    /// [`Self::with_path_lock_as`]).
    async fn guarded(
        &self,
        writer: &WriterId,
        paths: &[(PathBuf, StaleGate)],
        f: impl FnOnce() -> String,
    ) -> Result<String, String> {
        // Sorted by key, strictest gate first, so `dedup_by` keeps the
        // strictest gate for a path that appears twice (a move onto itself).
        let mut entries: Vec<(PathBuf, PathBuf, StaleGate)> = paths
            .iter()
            .map(|(p, gate)| (lock_key(p), p.clone(), *gate))
            .collect();
        entries.sort_by(|a, b| a.0.cmp(&b.0).then(b.2.cmp(&a.2)));
        entries.dedup_by(|a, b| a.0 == b.0);

        // Collect the locks in sorted order. Holding the map lock only while
        // looking up / inserting keeps contention off the actions; the Arcs
        // outlive their guards, so the guards can be held across the action.
        let pending: Vec<Arc<tokio::sync::Mutex<()>>> = {
            let mut map = self
                .locks
                .lock()
                .map_err(|_| "file lock registry is unavailable".to_string())?;
            entries
                .iter()
                .map(|(key, _, _)| map.entry(key.clone()).or_default().clone())
                .collect()
        };
        let mut guards: Vec<tokio::sync::MutexGuard<'_, ()>> =
            Vec::with_capacity(pending.len());
        for lock in &pending {
            guards.push(lock.lock().await);
        }

        for (key, path, gate) in &entries {
            if *gate == StaleGate::Off {
                continue;
            }
            if let Some(reason) = self.stale_reason(writer, key, path, *gate) {
                return Err(reason);
            }
        }

        let result = f();
        // A failed action leaves the file untouched (its result reads like an
        // error, the same convention `tool_output_is_error` uses everywhere),
        // so no new "last write" must be published for it.
        if !crate::turn_guard::tool_output_is_error(&result) {
            for (_, path, _) in &entries {
                self.note_write_by(writer, path);
            }
        }
        drop(guards);
        Ok(result)
    }

    /// Why this write must be refused, or `None` when it is safe.
    ///
    /// Two questions, in this order:
    ///
    /// 1. **Has this writer seen the file as it is now?** A session that
    ///    never read the path (no stamp, not the last writer) is refused for
    ///    an existing file — this is the half that needs no memory, so it
    ///    also holds after a restart, for a file written by `run_shell`, by
    ///    the user's editor, or by anyone else.
    /// 2. **Did it change since?** The read stamp's fingerprint is compared
    ///    with the file's current one. A difference means something wrote
    ///    the path after the read, whatever the writer was, and the blind
    ///    overwrite is refused.
    ///
    /// The in-memory record (who wrote last, when) is only consulted to
    /// name the other writer in the message; it is no longer the witness.
    ///
    /// `gate` decides whether question 1 is asked at all: under
    /// [`StaleGate::ChangedSinceRead`] (delete, a move source) an unseen path
    /// is fine and only a change after a read is refused.
    fn stale_reason(
        &self,
        writer: &WriterId,
        key: &Path,
        path: &Path,
        gate: StaleGate,
    ) -> Option<String> {
        if writer.is_anonymous() {
            return None;
        }
        let current = fingerprint(path).unwrap_or(ABSENT);
        let stamp = self.reads.lock().ok()?.get(&(writer.key(), key.to_path_buf())).copied();
        let last_writer = self
            .records
            .lock()
            .ok()
            .and_then(|records| records.get(key).and_then(|r| r.last_write.as_ref()).map(|w| w.0.clone()));
        if stamp.is_none() && last_writer.as_ref() == Some(writer) {
            // Our own last write: the writer already owns the newest state.
            return None;
        }
        let display = key.to_string_lossy().into_owned();
        // A path that does not exist now and was not deleted by someone
        // else's tracked write is a fresh file: creating it clobbers nothing.
        // (A stamp of ABSENT that no longer matches means it was created
        // since — that falls through to the stale verdict below.)
        if current == ABSENT && last_writer.is_none() {
            return None;
        }
        match stamp {
            Some(stamp) if stamp.fingerprint == current => return None,
            Some(_) => Some(format!(
                "Error: STALE WRITE — '{display}' changed after you last read it. Re-read the file and \
                 apply your change again; do not repeat the same write."
            )),
            // `ChangedSinceRead` never asks for a prior read: destroying or
            // relocating a file does not depend on knowing its content, and a
            // binary file could never satisfy that half anyway.
            None if gate == StaleGate::ChangedSinceRead => None,
            None => Some(format!(
                "Error: STALE WRITE — '{display}' exists and you have not read it in this session. Read \
                 the file first, then apply your change on top of its current content."
            )),
        }
    }

    /// Whether this session already knows the file's current content — either
    /// because it read the path, or because it wrote it last (a write clears
    /// that session's read stamp but leaves it owning the newest state).
    ///
    /// Anonymous callers are never tracked, so they report `true`; the guard
    /// exists for model-driven calls, not panels.
    pub fn has_read(&self, session: Option<&str>, path: &Path) -> bool {
        self.has_read_as(&WriterId::new(session, None), path)
    }

    /// [`Self::has_read`] with the full writer identity.
    pub fn has_read_as(&self, writer: &WriterId, path: &Path) -> bool {
        if writer.is_anonymous() {
            return true;
        }
        let key = lock_key(path);
        let current = fingerprint(path).unwrap_or(ABSENT);
        if let Ok(reads) = self.reads.lock() {
            if let Some(stamp) = reads.get(&(writer.key(), key.clone())) {
                return stamp.fingerprint == current;
            }
        }
        if let Ok(records) = self.records.lock() {
            if let Some(record) = records.get(&key) {
                if let Some((last, _, fingerprint)) = &record.last_write {
                    if last == writer && *fingerprint == current {
                        return true;
                    }
                }
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(name: &str) -> PathBuf {
        PathBuf::from("/ws").join(name)
    }

    /// A private scratch dir per test; the test removes it itself.
    fn scratch(tag: &str) -> PathBuf {
        let base = std::env::temp_dir().join(format!(
            "rabbit-file-locks-{tag}-{}-{}",
            tag,
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        base
    }

    fn write(p: &Path, text: &str) {
        std::fs::write(p, text).unwrap();
    }

    /// The same file must yield one key however it was spelled: a read is
    /// recorded under the canonicalised (`\\?\E:\…`) path that
    /// `resolve_safe_path` returns, while the authoring gates look up the
    /// plain `workspace.join(…)` path. Distinct keys made every gated
    /// `save` answer "read the manual first" regardless of what was read.
    #[test]
    fn read_recorded_under_a_verbatim_path_is_found_by_its_plain_spelling() {
        let registry = FileLockRegistry::default();
        #[cfg(windows)]
        let (recorded, looked_up) = (
            PathBuf::from(r"\\?\E:\ws\manuals\create-subagent.md"),
            PathBuf::from(r"E:\ws\manuals\create-subagent.md"),
        );
        #[cfg(not(windows))]
        // `Path` equality already normalises a `.` inside a path and repeated
        // separators, so those cannot stand in for "two spellings of one file"
        // here: the pair that differs as *paths* but not as *lock keys* is a
        // leading `./`, which `lock_key` drops as a `CurDir` component.
        let (recorded, looked_up) = (
            PathBuf::from("ws/manuals/create-subagent.md"),
            PathBuf::from("./ws/manuals/create-subagent.md"),
        );

        assert_ne!(recorded, looked_up, "the two spellings must start out distinct");
        assert!(!registry.has_read(Some("a"), &looked_up));
        registry.record_read(Some("a"), &recorded);
        assert!(
            registry.has_read(Some("a"), &looked_up),
            "a read under the canonical spelling must satisfy a lookup by the plain one"
        );
    }

    /// `patch` takes the path lock without the staleness check: its hunks
    /// are their own proof of the file's content. An unread file must be
    /// patchable, and a file changed elsewhere since the read must stay
    /// patchable — while `write` on the same file is still refused.
    #[tokio::test]
    async fn path_lock_skips_the_staleness_check_but_write_keeps_it() {
        let dir = scratch("path-lock");
        let file = dir.join("a.txt");
        write(&file, "one\ntwo\n");
        let registry = FileLockRegistry::default();
        let a = WriterId::new(Some("a"), None);

        let via_path_lock = registry
            .with_path_lock_as(&a, "patch", std::slice::from_ref(&file), || "patched".into())
            .await;
        assert_eq!(via_path_lock.as_deref(), Ok("patched"), "an unread file is patchable");

        // A different session then changes the file: for `a` that is a stale
        // blind write and must be refused (no fresh read), while `patch` by
        // `a` still goes through — the hunks decide.
        let b = WriterId::new(Some("b"), None);
        registry.record_read_by(&b, &file);
        registry
            .with_write_guard_as(&b, "write", std::slice::from_ref(&file), || {
                write(&file, "one\nTWO\n");
                "written".into()
            })
            .await
            .unwrap();
        let via_write = registry
            .with_write_guard_as(&a, "write", std::slice::from_ref(&file), || "written".into())
            .await;
        assert!(via_write.is_err(), "a stale blind write is still refused");
        let via_path_lock = registry
            .with_path_lock_as(&a, "patch", std::slice::from_ref(&file), || "patched again".into())
            .await;
        assert_eq!(
            via_path_lock.as_deref(),
            Ok("patched again"),
            "a changed file stays patchable: the hunks decide"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `delete` and a `move` source use `ChangedSinceRead`: an unseen file is
    /// deletable (a PNG can never be read — `read` needs valid UTF-8, so the
    /// `Full` gate made it undeletable forever), while a whole-file `write` of
    /// the very same file is still refused.
    #[tokio::test]
    async fn an_unread_file_can_be_deleted() {
        let dir = scratch("delete-unread");
        let file = dir.join("notice.png");
        // A few bytes that are not valid UTF-8, so `read` can never stamp it.
        std::fs::write(&file, [0x89u8, b'P', b'N', b'G', 0x0d, 0x00, 0xff]).unwrap();
        let registry = FileLockRegistry::default();
        let a = WriterId::new(Some("a"), None);

        let via_write = registry
            .with_write_guard_as(&a, "write", std::slice::from_ref(&file), || "written".into())
            .await;
        assert!(via_write.is_err(), "an unread file is still not writable blind");

        let via_delete = registry
            .with_guard_as(
                &a,
                "delete",
                &[(file.clone(), StaleGate::ChangedSinceRead)],
                || {
                    std::fs::remove_file(&file).unwrap();
                    "deleted".into()
                },
            )
            .await;
        assert_eq!(via_delete.as_deref(), Ok("deleted"), "an unread binary file is deletable");
        assert!(!file.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The half `delete` keeps: a file this session DID read and that then
    /// changed under it is still refused, until a fresh read clears it.
    #[tokio::test]
    async fn delete_is_refused_when_the_file_changed_after_the_read() {
        let dir = scratch("delete-stale");
        let file = dir.join("a.txt");
        write(&file, "one\n");
        let registry = FileLockRegistry::default();
        let a = WriterId::new(Some("a"), None);
        let b = WriterId::new(Some("b"), None);

        registry.record_read_by(&a, &file);
        registry.record_read_by(&b, &file);
        registry
            .with_write_guard_as(&b, "write", std::slice::from_ref(&file), || {
                write(&file, "one\ntwo\n");
                "written".into()
            })
            .await
            .unwrap();

        let refused = registry
            .with_guard_as(
                &a,
                "delete",
                &[(file.clone(), StaleGate::ChangedSinceRead)],
                || "deleted".into(),
            )
            .await
            .unwrap_err();
        assert!(
            refused.contains("changed after you last read it"),
            "a change after the read still refuses the delete: {refused}"
        );

        registry.record_read_by(&a, &file);
        let allowed = registry
            .with_guard_as(
                &a,
                "delete",
                &[(file.clone(), StaleGate::ChangedSinceRead)],
                || {
                    std::fs::remove_file(&file).unwrap();
                    "deleted".into()
                },
            )
            .await;
        assert_eq!(allowed.as_deref(), Ok("deleted"), "a fresh read clears the verdict");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `move` is not one gate but two: the source is relocated, not
    /// overwritten, so an unseen source moves; a destination that already
    /// exists would be overwritten blind, so it keeps the `Full` gate.
    #[tokio::test]
    async fn move_allows_an_unread_source_but_an_existing_destination_still_needs_a_read() {
        let dir = scratch("move-gates");
        let src = dir.join("a.png");
        let dst = dir.join("b.png");
        std::fs::write(&src, [0x89u8, b'P', b'N', b'G', 0, 0xff]).unwrap();
        let registry = FileLockRegistry::default();
        let a = WriterId::new(Some("a"), None);
        let gates = |s: &PathBuf, d: &PathBuf| {
            vec![
                (s.clone(), StaleGate::ChangedSinceRead),
                (d.clone(), StaleGate::Full),
            ]
        };

        let moved = registry
            .with_guard_as(&a, "move", &gates(&src, &dst), || {
                std::fs::rename(&src, &dst).unwrap();
                "moved".into()
            })
            .await;
        assert_eq!(moved.as_deref(), Ok("moved"), "an unread source moves to a free name");

        let c = dir.join("c.png");
        std::fs::write(&c, [0x01u8, 0x02, 0xff]).unwrap();
        let b = WriterId::new(Some("b"), None);
        let refused = registry
            .with_guard_as(&b, "move", &gates(&c, &dst), || "moved".into())
            .await
            .unwrap_err();
        assert!(
            refused.contains("have not read it"),
            "an existing unread destination is still refused: {refused}"
        );
        assert!(c.exists() && dst.exists(), "the refused move touched nothing");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Drive letters are case-insensitive on Windows, so the two spellings
    /// are one file and must share one entry.
    #[cfg(windows)]
    #[test]
    fn drive_letter_case_does_not_split_the_key() {
        let registry = FileLockRegistry::default();
        let (lower, upper) = (
            PathBuf::from(r"e:\ws\file.txt"),
            PathBuf::from(r"E:\ws\file.txt"),
        );
        registry.record_read(Some("a"), &lower);
        assert!(registry.has_read(Some("a"), &upper));
    }

    #[test]
    fn has_read_is_scoped_to_the_reading_session_and_survives_its_write() {
        let registry = FileLockRegistry::default();
        let p = path("read-check");

        assert!(!registry.has_read(Some("a"), &p));
        registry.record_read(Some("a"), &p);
        assert!(registry.has_read(Some("a"), &p));
        // Another session has not read it.
        assert!(!registry.has_read(Some("b"), &p));
        // Anonymous callers are never tracked and stay allowed.
        assert!(registry.has_read(None, &p));

        // A write by the same session keeps patching allowed.
        registry.note_write(Some("a"), &p);
        assert!(registry.has_read(Some("a"), &p));
    }

    #[tokio::test]
    async fn stale_write_is_refused_and_a_fresh_read_clears_it() {
        let root = scratch("stale");
        let registry = FileLockRegistry::default();
        let p = root.join("doc.md");
        write(&p, "v1");
        registry.record_read(Some("a"), &p);
        // Session b writes after a's read.
        registry.record_read(Some("b"), &p);
        registry
            .with_write_guard(Some("b"), &[p.clone()], || {
                write(&p, "v2");
                String::new()
            })
            .await
            .unwrap();

        // a writes blind → refused, with a re-read instruction.
        let err = registry
            .with_write_guard(Some("a"), &[p.clone()], || "nope".to_string())
            .await
            .unwrap_err();
        assert!(err.contains("STALE WRITE"), "{err}");
        assert!(err.contains("Re-read"), "{err}");
        // The refusal is backed by the file itself, not by memory: a fresh
        // registry (app restart) with the same read gives the same verdict.
        let fresh = FileLockRegistry::default();
        fresh.record_read(Some("a"), &p);
        write(&p, "v3");
        assert!(
            fresh
                .with_write_guard(Some("a"), &[p.clone()], || String::new())
                .await
                .unwrap_err()
                .contains("STALE WRITE")
        );

        // After re-reading, the write goes through and becomes the newest.
        registry.record_read(Some("a"), &p);
        let result = registry
            .with_write_guard(Some("a"), &[p.clone()], || "ok".to_string())
            .await
            .unwrap();
        assert_eq!(result, "ok");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn a_sessions_own_writes_never_count_as_stale() {
        let root = scratch("own");
        let registry = FileLockRegistry::default();
        let p = root.join("own.md");
        write(&p, "v1");
        registry.record_read(Some("a"), &p);
        registry
            .with_write_guard(Some("a"), &[p.clone()], || {
                write(&p, "v2");
                String::new()
            })
            .await
            .unwrap();
        // Same session writes again without re-reading: allowed.
        registry
            .with_write_guard(Some("a"), &[p.clone()], || String::new())
            .await
            .unwrap();
        // A different path the session never read is also allowed (new file).
        registry
            .with_write_guard(Some("a"), &[path("new.md")], || String::new())
            .await
            .unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn deleting_forgets_the_history_and_anonymous_never_blocked() {
        let root = scratch("gone");
        let registry = FileLockRegistry::default();
        let p = root.join("gone.md");
        write(&p, "v1");
        registry.record_read(Some("a"), &p);
        registry.record_read(Some("b"), &p);
        registry
            .with_write_guard(Some("b"), &[p.clone()], || String::new())
            .await
            .unwrap();
        registry.forget(&p);
        // The path is gone (deleted), so a recreated file starts clean: a
        // write of a path that does not exist is never stale.
        std::fs::remove_file(&p).unwrap();
        registry
            .with_write_guard(Some("a"), &[p.clone()], || String::new())
            .await
            .unwrap();
        // Panel calls (no session) are never refused.
        registry
            .with_write_guard(None, &[p.clone()], || String::new())
            .await
            .unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The case the old registry missed: the file exists, this session never
    /// read it, and nobody in this app run wrote it (it was there before the
    /// app started). A blind overwrite is refused.
    #[tokio::test]
    async fn an_existing_file_the_session_never_read_cannot_be_overwritten() {
        let root = scratch("blind");
        let registry = FileLockRegistry::default();
        let p = root.join("pre-existing.md");
        write(&p, "written before the app started");
        let err = registry
            .with_write_guard(Some("a"), &[p.clone()], || String::new())
            .await
            .unwrap_err();
        assert!(err.contains("STALE WRITE"), "{err}");
        assert!(err.contains("have not read it"), "{err}");
        assert!(!registry.has_read(Some("a"), &p));
        // Reading it is the whole remedy.
        registry.record_read(Some("a"), &p);
        assert!(registry.has_read(Some("a"), &p));
        registry
            .with_write_guard(Some("a"), &[p.clone()], || String::new())
            .await
            .unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    /// `run_shell`, the user's editor or `git checkout` change a file behind
    /// the registry's back. The read stamp still names the old content, so
    /// the next write is refused — without any registry record of the change.
    #[tokio::test]
    async fn an_edit_made_outside_the_registry_still_makes_the_next_write_stale() {
        let root = scratch("outside");
        let registry = FileLockRegistry::default();
        let p = root.join("edited-elsewhere.rs");
        write(&p, "fn a() {}");
        registry.record_read(Some("a"), &p);
        // Something outside `file_actions` rewrites it.
        write(&p, "fn a() { /* changed by run_shell */ }");
        assert!(
            !registry.has_read(Some("a"), &p),
            "has_read must see the file changed since the stamp"
        );
        let err = registry
            .with_write_guard(Some("a"), &[p.clone()], || String::new())
            .await
            .unwrap_err();
        assert!(err.contains("STALE WRITE"), "{err}");
        assert!(err.contains("changed after you last read it"), "{err}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Two missions of ONE conversation are two writers. Before the mission
    /// id joined the identity, the second one's write counted as "our own"
    /// and clobbered the first freely.
    #[tokio::test]
    async fn two_sub_agents_of_one_session_do_not_clobber_each_other() {
        let root = scratch("missions");
        let registry = FileLockRegistry::default();
        let p = root.join("shared.md");
        write(&p, "v1");
        let m1 = WriterId::new(Some("s"), Some("task-1"));
        let m2 = WriterId::new(Some("s"), Some("task-2"));
        registry.record_read_by(&m1, &p);
        registry.record_read_by(&m2, &p);
        registry
            .with_write_guard_as(&m1, "write", &[p.clone()], || {
                write(&p, "v2 by task-1");
                String::new()
            })
            .await
            .unwrap();
        let err = registry
            .with_write_guard_as(&m2, "write", &[p.clone()], || String::new())
            .await
            .unwrap_err();
        assert!(err.contains("STALE WRITE"), "{err}");
        // Re-reading clears it for task-2 only; task-1 keeps owning its state.
        registry.record_read_by(&m2, &p);
        registry
            .with_write_guard_as(&m2, "write", &[p.clone()], || String::new())
            .await
            .unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A failed action (its result reads like an error) publishes no write,
    /// so the file's fingerprint and the writer's stamp stay as they were.
    #[tokio::test]
    async fn a_failed_action_does_not_count_as_a_write() {
        let root = scratch("failed");
        let registry = FileLockRegistry::default();
        let p = root.join("kept.md");
        write(&p, "v1");
        registry.record_read(Some("a"), &p);
        registry.record_read(Some("b"), &p);
        registry
            .with_write_guard(Some("b"), &[p.clone()], || "Error: nothing written".to_string())
            .await
            .unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "v1");
        // a's read is still valid: the file was never touched.
        registry
            .with_write_guard(Some("a"), &[p.clone()], || String::new())
            .await
            .unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn concurrent_writes_serialise_and_the_later_one_is_the_newest() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let registry = Arc::new(FileLockRegistry::default());
        let p = path("shared.md");
        let inside = Arc::new(AtomicUsize::new(0));
        let max_inside = Arc::new(AtomicUsize::new(0));

        // Two writers without reads between them: the first write records
        // itself, so the second one MUST be refused instead of interleaving.
        let r1 = registry.clone();
        let p1 = p.clone();
        let i1 = inside.clone();
        let m1 = max_inside.clone();
        let first = tokio::spawn(async move {
            r1.with_write_guard(Some("a"), &[p1], move || {
                let now = i1.fetch_add(1, Ordering::SeqCst) + 1;
                m1.fetch_max(now, Ordering::SeqCst);
                std::thread::sleep(std::time::Duration::from_millis(20));
                i1.fetch_sub(1, Ordering::SeqCst);
                String::new()
            })
            .await
        });
        let r2 = registry.clone();
        let p2 = p.clone();
        let second = tokio::spawn(async move {
            r2.with_write_guard(Some("b"), &[p2], || String::new())
                .await
        });
        let (a, b) = tokio::join!(first, second);
        let a = a.unwrap();
        let b = b.unwrap();
        // Exactly one of the two succeeded; whichever failed did so with the
        // stale error, never by racing inside the guard.
        assert!(a.is_ok() ^ b.is_ok(), "a={a:?} b={b:?}");
        if let Err(err) = a {
            assert!(err.contains("STALE WRITE"), "{err}");
        }
        if let Err(err) = b {
            assert!(err.contains("STALE WRITE"), "{err}");
        }
        assert_eq!(max_inside.load(Ordering::SeqCst), 1, "guards overlapped");
    }

    #[tokio::test]
    async fn opposite_moves_lock_in_sorted_order_and_do_not_deadlock() {
        let registry = Arc::new(FileLockRegistry::default());
        let a = path("one");
        let b = path("two");

        let r1 = registry.clone();
        let (a1, b1) = (a.clone(), b.clone());
        let first = tokio::spawn(async move {
            r1.with_write_guard(Some("s1"), &[a1, b1], || String::new()).await
        });
        let r2 = registry.clone();
        let (a2, b2) = (a, b);
        let second = tokio::spawn(async move {
            r2.with_write_guard(Some("s2"), &[b2, a2], || String::new()).await
        });
        // The join resolves on both sides: sorted locking prevents the
        // lock-order inversion a naive two-lock take would create.
        let (x, y) = tokio::join!(first, second);
        let x = x.unwrap();
        let y = y.unwrap();
        // The first mover wins; the second one is refused (both paths carry
        // the first mover's write) — exactly the staleness verdict, never a
        // deadlock. Either task may run first, so assert the shape, not the
        // winner.
        assert!(x.is_ok() ^ y.is_ok(), "x={x:?} y={y:?}");
        if let Err(err) = x {
            assert!(err.contains("STALE WRITE"), "{err}");
        }
        if let Err(err) = y {
            assert!(err.contains("STALE WRITE"), "{err}");
        }
    }
}
