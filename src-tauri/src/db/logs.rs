//! The interaction log: payload packing, the prompt chain, compaction and retention.

use super::*;
use crate::events::{MaintenancePhase, StartupMaintenance};

/// Mark a row whose text was pruned. The `payload` block the write path left in
/// `metadata` (real character count + fingerprint) is kept, so the Monitor can
/// still say how large a round was after its text is gone.
pub(super) fn pruned_metadata(metadata: &str) -> String {
    let mut root = serde_json::from_str::<serde_json::Value>(metadata)
        .ok()
        .filter(serde_json::Value::is_object)
        .unwrap_or_else(|| serde_json::json!({}));
    if let Some(map) = root.as_object_mut() {
        map.insert("payload_pruned".to_string(), serde_json::json!(true));
    }
    root.to_string()
}

/// Minimum age before a row whose session is gone counts as garbage: a turn
/// logs its first request before its user message is persisted, and the UI can
/// re-create a just-deleted session id, so only older rows are removed.
pub const ORPHAN_ROW_MIN_AGE_MINUTES: i64 = 60;

/// Delete log and orchestration rows whose session no longer exists.
///
/// `delete_history` purges a session's own rows, so this only repairs what the
/// older behaviour (and any external edit of the database) left behind: rows
/// whose `session_id` has no `history` row at all. They are invisible in the UI
/// — the Monitor queries by the current session — yet still occupy disk until
/// the retention window expires, and a deleted session's log can be most of
/// what its conversation ever wrote.
///
/// Rows younger than `min_age_minutes` are kept (see
/// [`ORPHAN_ROW_MIN_AGE_MINUTES`]). Returns the number of removed rows.
pub fn prune_orphan_session_rows(
    db: &rusqlite::Connection,
    min_age_minutes: i64,
) -> Result<usize, String> {
    if min_age_minutes < 0 {
        return Ok(0);
    }
    let cutoff = format!("-{min_age_minutes} minutes");
    let mut removed = 0usize;

    for table in ["api_requests", "interaction_log"] {
        removed += db
            .execute(
                &format!(
                    "DELETE FROM {table} WHERE session_id IS NOT NULL \
                     AND timestamp IS NOT NULL AND timestamp < datetime('now', ?1) \
                     AND NOT EXISTS (SELECT 1 FROM history h WHERE h.session_id = {table}.session_id)"
                ),
                rusqlite::params![cutoff],
            )
            .map_err(|e| e.to_string())?;
    }
    // Orchestration records hang off the session too (`agent_tasks` off
    // `agent_missions`, no FK), so the tasks of an orphaned mission go first.
    removed += db
        .execute(
            "DELETE FROM agent_tasks WHERE mission_id IN (\
                 SELECT mission_id FROM agent_missions \
                 WHERE created_at IS NOT NULL AND created_at < datetime('now', ?1) \
                 AND NOT EXISTS (SELECT 1 FROM history h WHERE h.session_id = agent_missions.session_id)\
             )",
            rusqlite::params![cutoff],
        )
        .map_err(|e| e.to_string())?;
    removed += db
        .execute(
            "DELETE FROM agent_missions WHERE created_at IS NOT NULL \
             AND created_at < datetime('now', ?1) \
             AND NOT EXISTS (SELECT 1 FROM history h WHERE h.session_id = agent_missions.session_id)",
            rusqlite::params![cutoff],
        )
        .map_err(|e| e.to_string())?;
    removed += db
        .execute(
            "DELETE FROM agent_bus_messages WHERE created_at IS NOT NULL \
             AND created_at < datetime('now', ?1) \
             AND NOT EXISTS (SELECT 1 FROM history h WHERE h.session_id = agent_bus_messages.session_id)",
            rusqlite::params![cutoff],
        )
        .map_err(|e| e.to_string())?;

    if removed > 0 {
        forget_prompt_tails();
    }
    Ok(removed)
}

/// Logical database size (page count × page size). After `VACUUM` this equals
/// the on-disk file size.
pub(super) fn db_size_bytes(db: &rusqlite::Connection) -> i64 {
    db.query_row(
        "SELECT page_count * page_size FROM pragma_page_count(), pragma_page_size()",
        [],
        |row| row.get(0),
    )
    .unwrap_or(0)
}

/// Free pages in the file, in bytes: what a `VACUUM` could hand back now.
pub fn reclaimable_bytes(db: &rusqlite::Connection) -> i64 {
    db.query_row(
        "SELECT freelist_count * page_size FROM pragma_freelist_count(), pragma_page_size()",
        [],
        |row| row.get(0),
    )
    .unwrap_or(0)
}

/// Smallest amount of free space that makes a post-delete `VACUUM` worth it.
///
/// The rewrite is a full copy of the file, so below this it costs more than it
/// returns; the free pages are simply reused by later writes.
pub(super) const MIN_AUTO_VACUUM_BYTES: i64 = 32 * 1024 * 1024;

#[derive(Serialize)]
pub struct CompactResult {
    /// Log rows dropped by the retention policy during this run.
    pub rows_pruned: usize,
    /// Log rows that kept their row but lost their text, because the payload
    /// window is shorter than the retention window.
    pub rows_payload_pruned: usize,
    /// Retention window that was applied (`0` = pruning disabled).
    pub retention_days: i64,
    /// Log rows whose payload was rewritten down to the budget.
    pub rows_shrunk: usize,
    /// Prompt rows rewritten to keep only what the round before them did not
    /// already hold.
    pub rows_shared: usize,
    /// Log rows whose payload moved into a deflated blob.
    pub rows_packed: usize,
    /// Transcript rows whose reasoning block or tool-call list was deflated.
    pub rows_history_packed: usize,
    /// History rows whose attachment payload moved into the store.
    pub rows_externalised: usize,
    /// Sidecar rows dropped because their transcript row no longer exists.
    pub rows_archive_pruned: usize,
    pub bytes_before: i64,
    pub bytes_after: i64,
}

/// Rows per transaction while rewriting payloads: keeps the rollback journal
/// small and lets the app's own inserts through between batches.
pub(super) const SHRINK_BATCH: usize = 200;

/// Rewrite the payload of one log row down to `cap_kb`.
///
/// `Ok(false)` when the row already fits (nothing to do).
fn shrink_log_row(db: &rusqlite::Connection, id: i64, cap_kb: u32) -> Result<bool, String> {
    let cap_bytes = cap_kb as usize * 1024;
    let (input_head, input_packed, output_head, output_packed, metadata): (
        String,
        Option<Vec<u8>>,
        String,
        Option<Vec<u8>>,
        String,
    ) = db
        .query_row(
            "SELECT COALESCE(input_data,''), input_packed, COALESCE(output_data,''), \
             output_packed, COALESCE(metadata, '{}') \
             FROM interaction_log WHERE id = ?1",
            rusqlite::params![id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )
        .map_err(|e| e.to_string())?;
    // The budget is measured against the text, not against the blob: a packed
    // row is inflated before it can be cut. The rewrite stores plain text, so
    // `pack_log_payloads` — which runs right after this pass — deflates whatever
    // is left, and the two counts stay separate.
    let input = unpack_payload(Some(input_head), input_packed);
    let output = unpack_payload(Some(output_head), output_packed);
    let input_cut = cap_payload(&input, cap_bytes);
    let output_cut = cap_payload(&output, cap_bytes);
    if input_cut.is_none() && output_cut.is_none() {
        return Ok(false);
    }
    let metadata = payload_metadata(
        &metadata,
        cap_kb,
        &input,
        input_cut.is_some(),
        &output,
        output_cut.is_some(),
    );
    db.execute(
        "UPDATE interaction_log SET input_data = ?1, input_packed = NULL, \
         output_data = ?2, output_packed = NULL, metadata = ?3 WHERE id = ?4",
        rusqlite::params![
            input_cut.as_deref().unwrap_or(&input),
            output_cut.as_deref().unwrap_or(&output),
            metadata,
            id
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(true)
}

/// Rewrite the oversized payloads already sitting in `interaction_log`.
///
/// The write path caps *new* rows; this makes the rows on disk obey the same
/// budget without deleting anything: the head and the tail of every prompt stay
/// readable in the Monitor, the middle is replaced by the marker, and the real
/// size + fingerprint move into the row's metadata. Batched so a multi-gigabyte
/// rewrite never holds the write lock for long. Returns the rewritten count.
pub fn shrink_log_payloads(db: &rusqlite::Connection, cap_kb: u32) -> Result<usize, String> {
    if cap_kb == 0 {
        return Ok(0);
    }
    let cap_bytes = cap_kb as usize * 1024;
    // `length()` on TEXT counts characters, so this prefilter under-estimates
    // the byte size and lets every candidate through; `cap_payload` decides.
    let prefilter = (cap_bytes / 4).max(1) as i64;
    let ids: Vec<i64> = {
        let mut stmt = db
            .prepare(
                "SELECT id FROM interaction_log \
                 WHERE length(input_data) > ?1 OR length(output_data) > ?1",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(rusqlite::params![prefilter], |row| row.get::<_, i64>(0))
            .map_err(|e| e.to_string())?;
        rows.filter_map(Result::ok).collect()
    };

    let mut shrunk = 0usize;
    for chunk in ids.chunks(SHRINK_BATCH) {
        let own_transaction = db.is_autocommit();
        if own_transaction {
            db.execute_batch("BEGIN IMMEDIATE")
                .map_err(|e| e.to_string())?;
        }
        let mut outcome: Result<(), String> = Ok(());
        for id in chunk {
            match shrink_log_row(db, *id, cap_kb) {
                Ok(true) => shrunk += 1,
                Ok(false) => {}
                Err(err) => {
                    outcome = Err(err);
                    break;
                }
            }
        }
        if own_transaction {
            if outcome.is_ok() {
                if let Err(err) = db.execute_batch("COMMIT") {
                    outcome = Err(err.to_string());
                }
            } else {
                let _ = db.execute_batch("ROLLBACK");
            }
        }
        outcome?;
    }
    Ok(shrunk)
}

/// Deflate the payloads already sitting in `interaction_log`.
///
/// The write path packs new rows; this brings the rows written before it to the
/// same shape, so an existing `chat.db` shrinks without losing a byte: the plain
/// column keeps a readable head and the whole payload moves into the blob beside
/// it. The budget is applied first, so `log_payload_max_kb` still means what it
/// says. A row that already carries a blob is left alone, so a second run is a
/// no-op, and batches keep the write lock from being held for long.
pub fn pack_log_payloads(db: &rusqlite::Connection, cap_kb: u32) -> Result<usize, String> {
    let cap_bytes = if cap_kb == 0 {
        0
    } else {
        cap_kb as usize * 1024
    };
    let ids: Vec<i64> = {
        let mut stmt = db
            .prepare(
                "SELECT id FROM interaction_log \
                 WHERE input_packed IS NULL AND output_packed IS NULL \
                 AND (length(input_data) >= ?1 OR length(output_data) >= ?1)",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(rusqlite::params![PACK_MIN_BYTES as i64], |row| {
                row.get::<_, i64>(0)
            })
            .map_err(|e| e.to_string())?;
        rows.filter_map(Result::ok).collect()
    };

    let mut packed_rows = 0usize;
    for chunk in ids.chunks(SHRINK_BATCH) {
        let own_transaction = db.is_autocommit();
        if own_transaction {
            db.execute_batch("BEGIN IMMEDIATE")
                .map_err(|e| e.to_string())?;
        }
        let mut outcome: Result<(), String> = Ok(());
        for id in chunk {
            match pack_log_row(db, *id, cap_bytes) {
                Ok(true) => packed_rows += 1,
                Ok(false) => {}
                Err(err) => {
                    outcome = Err(err);
                    break;
                }
            }
        }
        if own_transaction {
            if outcome.is_ok() {
                if let Err(err) = db.execute_batch("COMMIT") {
                    outcome = Err(err.to_string());
                }
            } else {
                let _ = db.execute_batch("ROLLBACK");
            }
        }
        outcome?;
    }
    Ok(packed_rows)
}

/// Pack one log row; `false` when there is nothing to gain.
fn pack_log_row(db: &Connection, id: i64, cap_bytes: usize) -> Result<bool, String> {
    let (input, output): (String, String) = db
        .query_row(
            "SELECT COALESCE(input_data,''), COALESCE(output_data,'') \
             FROM interaction_log WHERE id = ?1",
            rusqlite::params![id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|e| e.to_string())?;
    let input = cap_payload(&input, cap_bytes).unwrap_or(input);
    let output = cap_payload(&output, cap_bytes).unwrap_or(output);
    let (input_head, input_packed) = packed_columns(&input);
    let (output_head, output_packed) = packed_columns(&output);
    if input_packed.is_none() && output_packed.is_none() {
        return Ok(false);
    }
    db.execute(
        "UPDATE interaction_log SET input_data = ?1, input_packed = ?2, \
         output_data = ?3, output_packed = ?4 WHERE id = ?5",
        rusqlite::params![input_head, input_packed, output_head, output_packed, id],
    )
    .map_err(|e| e.to_string())?;
    Ok(true)
}

/// Deflate the transcript payloads that are still plain text.
/// Whether `table` has a column named `column`. The maintenance passes run
/// against files that `open_db` has not necessarily shaped yet.
fn has_column(db: &rusqlite::Connection, table: &str, column: &str) -> bool {
    db.query_row(
        "SELECT COUNT(*) FROM pragma_table_info(?1) WHERE name = ?2",
        rusqlite::params![table, column],
        |row| row.get::<_, i64>(0),
    )
    .map(|count| count > 0)
    .unwrap_or(false)
}

/// Deflate the transcript payloads that are still plain text.
///
/// A reasoning block or a tool-call list is what makes a `history` row big, and
/// both are text — deflate shrinks them about 2.5x and loses nothing (a
/// transcript is the conversation itself, so unlike the log it is never
/// truncated). Same shape as the log: the column keeps a readable head, the whole
/// value moves into the blob beside it, and `history_record_from_row` inflates it
/// again, so the prompt the frontend rebuilds from the transcript stays byte for
/// byte the same. Idempotent: a row that already carries a blob is left alone.
pub fn pack_history_payloads(
    db: &rusqlite::Connection,
    min_bytes: usize,
) -> Result<usize, String> {
    // A database that never went through `open_db` (a test fixture, or a file
    // from a version that had no transcript columns at all) has nothing to pack.
    if !has_column(db, "history", "tool_calls") || !has_column(db, "history", "reasoning_content") {
        return Ok(0);
    }
    let ids: Vec<i64> = {
        let mut stmt = db
            .prepare(
                "SELECT id FROM history \
                 WHERE (tool_calls_packed IS NULL AND length(COALESCE(tool_calls,'')) >= ?1) \
                    OR (reasoning_packed IS NULL AND length(COALESCE(reasoning_content,'')) >= ?1)",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(rusqlite::params![min_bytes as i64], |row| {
                row.get::<_, i64>(0)
            })
            .map_err(|e| e.to_string())?;
        rows.filter_map(Result::ok).collect()
    };

    let mut packed_rows = 0usize;
    for chunk in ids.chunks(SHRINK_BATCH) {
        let own_transaction = db.is_autocommit();
        if own_transaction {
            db.execute_batch("BEGIN IMMEDIATE")
                .map_err(|e| e.to_string())?;
        }
        let mut outcome: Result<(), String> = Ok(());
        for id in chunk {
            match pack_history_row(db, *id) {
                Ok(true) => packed_rows += 1,
                Ok(false) => {}
                Err(err) => {
                    outcome = Err(err);
                    break;
                }
            }
        }
        if own_transaction {
            if outcome.is_ok() {
                if let Err(err) = db.execute_batch("COMMIT") {
                    outcome = Err(err.to_string());
                }
            } else {
                let _ = db.execute_batch("ROLLBACK");
            }
        }
        outcome?;
    }
    Ok(packed_rows)
}

/// Pack one transcript row; `false` when there is nothing to gain.
fn pack_history_row(db: &Connection, id: i64) -> Result<bool, String> {
    let (tool_calls, reasoning): (Option<String>, Option<String>) = db
        .query_row(
            "SELECT tool_calls, reasoning_content FROM history WHERE id = ?1",
            rusqlite::params![id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|e| e.to_string())?;
    let (tool_head, tool_packed) = packed_optional(tool_calls.as_deref());
    let (reason_head, reason_packed) = packed_optional(reasoning.as_deref());
    if tool_packed.is_none() && reason_packed.is_none() {
        return Ok(false);
    }
    db.execute(
        "UPDATE history SET tool_calls = ?1, tool_calls_packed = ?2, \
         reasoning_content = ?3, reasoning_packed = ?4 WHERE id = ?5",
        rusqlite::params![tool_head, tool_packed, reason_head, reason_packed, id],
    )
    .map_err(|e| e.to_string())?;
    Ok(true)
}

/// Move the inline payloads of rows written before the store existed.
///
/// A rewrite, never a delete: the row keeps its text, its ordering and every
/// byte of JSON, only the base64 leaves it. Rows that are already externalised
/// (or whose payloads stay inline) are untouched, so a second run is a no-op.
pub fn externalize_history_payloads(conn: &Connection) -> Result<usize, String> {
    let Some(store) = attachment_store(conn) else {
        return Ok(0);
    };
    let ids: Vec<i64> = {
        let mut stmt = conn
            .prepare(
                "SELECT id FROM history \
                 WHERE content LIKE '%data:%' OR COALESCE(attachments, '') LIKE '%data:%'",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |row| row.get::<_, i64>(0))
            .map_err(|e| e.to_string())?;
        rows.filter_map(Result::ok).collect()
    };
    let mut moved = 0usize;
    for chunk in ids.chunks(SHRINK_BATCH) {
        let transactional = conn.is_autocommit();
        if transactional {
            conn.execute_batch("BEGIN IMMEDIATE")
                .map_err(|e| e.to_string())?;
        }
        let mut batch: Result<(), String> = Ok(());
        for id in chunk {
            match externalize_history_row(conn, &store, *id) {
                Ok(true) => moved += 1,
                Ok(false) => {}
                Err(err) => {
                    batch = Err(err);
                    break;
                }
            }
        }
        if transactional {
            match &batch {
                Ok(()) => {
                    if let Err(err) = conn.execute_batch("COMMIT") {
                        batch = Err(err.to_string());
                    }
                }
                Err(_) => {
                    let _ = conn.execute_batch("ROLLBACK");
                }
            }
        }
        batch?;
    }
    Ok(moved)
}

fn externalize_history_row(
    conn: &Connection,
    store: &std::path::Path,
    id: i64,
) -> Result<bool, String> {
    let (content, attachments): (String, Option<String>) = conn
        .query_row(
            "SELECT content, attachments FROM history WHERE id = ?1",
            rusqlite::params![id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|e| e.to_string())?;
    let next_content = externalize_json(store, &content);
    let next_attachments = attachments
        .as_deref()
        .map(|json| externalize_json(store, json));
    if next_content == content && next_attachments == attachments {
        return Ok(false);
    }
    conn.execute(
        "UPDATE history SET content = ?1, attachments = ?2 WHERE id = ?3",
        rusqlite::params![next_content, next_attachments, id],
    )
    .map_err(|e| e.to_string())?;
    Ok(true)
}

/// Database size above which a launch runs the log maintenance in the
/// background. A database that follows the budget sits far below this.
pub(super) const STARTUP_MAINTENANCE_MIN_BYTES: i64 = 256 * 1024 * 1024;

/// Free-page bytes worth rewriting the whole file for.
pub(super) const STARTUP_VACUUM_MIN_RECLAIM_BYTES: i64 = 32 * 1024 * 1024;

/// Whether a launch is worth rewriting the whole database file.
///
/// A `VACUUM` copies the entire database, so it should run only when there is
/// real space to give back: free pages worth the rewrite ([`reclaimable_bytes`]
/// — left by pruning, by a deleted conversation or by the quit-time purge), or
/// a file already large enough for the payload budget to shrink it. Otherwise
/// the rewrite costs seconds and returns nothing (measured at 5.2 s for a
/// 525 MB file, reclaiming 0 bytes).
///
/// `cap_kb == 0` keeps full payloads, so the size branch has nothing to shrink
/// into — but free pages still deserve the rewrite.
///
/// `prunable_bytes` is the text [`prune_log_payloads`] would drop: a database
/// under the size threshold can still hold months of expired payload, and that
/// is space the rewrite gets back without deleting a single row.
pub(super) fn should_startup_vacuum(
    size_bytes: i64,
    free_bytes: i64,
    cap_kb: u32,
    prunable_bytes: i64,
) -> bool {
    prunable_bytes >= MIN_AUTO_VACUUM_BYTES
        || free_bytes >= STARTUP_VACUUM_MIN_RECLAIM_BYTES
        || (cap_kb > 0 && size_bytes >= STARTUP_MAINTENANCE_MIN_BYTES)
}

// ─── Launch-time pass: the state the boot veil reads ─────────────────────────

/// Where the launch-time pass stands, mirrored in
/// `AppState.startup_maintenance` so the webview can *read* it
/// (`get_startup_maintenance_state`) instead of waiting for the next event — the
/// pass starts in `setup`, before the webview may exist. In-memory only: a
/// launch's pass means nothing after the launch.
#[derive(Debug, Clone, Copy, Default)]
pub struct MaintenanceState {
    pub phase: MaintenancePhase,
    pub bytes_before: i64,
    pub bytes_after: i64,
}

impl MaintenanceState {
    /// Claim the pass (`checking`) and drop a previous run's numbers.
    pub fn begin(&mut self) {
        self.phase = MaintenancePhase::Checking;
        self.bytes_before = 0;
        self.bytes_after = 0;
    }

    /// Move to a working phase. A settled pass is final until [`Self::begin`],
    /// so a late step of a finished run cannot reopen the wait.
    pub fn work(&mut self, phase: MaintenancePhase) {
        if !self.phase.is_terminal() {
            self.phase = phase;
        }
    }

    /// Settle the pass, keeping what the rewrite reported.
    pub fn settle(&mut self, phase: MaintenancePhase, bytes_before: i64, bytes_after: i64) {
        self.phase = phase;
        self.bytes_before = bytes_before;
        self.bytes_after = bytes_after;
    }

    pub fn snapshot(&self) -> StartupMaintenance {
        StartupMaintenance {
            phase: self.phase,
            bytes_before: self.bytes_before,
            bytes_after: self.bytes_after,
        }
    }
}

/// The pass as it stands, for `get_startup_maintenance_state`.
pub fn startup_maintenance_state(state: &crate::AppState) -> StartupMaintenance {
    state
        .startup_maintenance
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .snapshot()
}

/// Announce one step of the pass: store it first — a webview that loads *now*
/// reads the command — then emit, so one that is already listening never has to
/// poll.
fn publish(app: &tauri::AppHandle, step: MaintenancePhase, bytes_before: i64, bytes_after: i64) {
    let state = app.state::<crate::AppState>();
    let payload = {
        let mut maintenance = state
            .startup_maintenance
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match step {
            MaintenancePhase::Checking => maintenance.begin(),
            settled if settled.is_terminal() => {
                maintenance.settle(settled, bytes_before, bytes_after)
            }
            working => maintenance.work(working),
        }
        maintenance.snapshot()
    };
    crate::events::emit(&app, crate::events::STARTUP_MAINTENANCE, payload);
}

/// Fold the write-ahead log back into `chat.db` and truncate it.
///
/// Two launches in a row that were killed — the normal way this app goes down
/// when the machine reboots, and the only way a `cp chat.db` ever gets taken —
/// leave every page in `-wal`: the file itself stays at its first page, so a
/// copy of it is an *empty database*. That is exactly how one backup of this
/// database turned out to be 4 KB. A truncating checkpoint makes the file
/// self-contained again, and `journal_size_limit` keeps the sidecar from
/// keeping its high-water mark afterwards.
///
/// Best effort: a turn that is reading holds the log open, which is a `busy`
/// answer rather than an error, and the next launch tries again.
fn checkpoint_wal(db: &Connection, state: &crate::AppState) {
    match db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, i64>(2)?,
        ))
    }) {
        Ok((0, _, 0)) => {}
        Ok((0, total, moved)) => crate::util::lock_recover(&state.logger).log(
            "INFO",
            &format!("WAL checkpoint: folded {moved} of {total} frame(s) into chat.db"),
        ),
        Ok((_, _, _)) => crate::util::lock_recover(&state.logger).log(
            "INFO",
            "WAL checkpoint deferred: a reader held the log open, the next launch tries again",
        ),
        Err(err) => crate::util::lock_recover(&state.logger)
            .log("WARN", &format!("WAL checkpoint failed: {err}")),
    }
}

/// Batches of rows one launch projects into the turn archive.
///
/// A batch is a handful of small statements per row, so this many stays well
/// inside a launch. It is bounded on purpose: the page read falls back for
/// whatever is still missing, so the backfill never has to finish in one go.
const ARCHIVE_BACKFILL_BATCHES: usize = 10;

/// Project what the transcript has not archived yet, bounded per launch.
///
/// Idempotent (a row is projected only while its anchor is missing) and
/// interruptible: a batch that does not finish is simply re-read next time, and
/// a conversation still waiting keeps reading exactly as it did before this
/// build — slower, never wrong.
fn archive_backfill(db: &Connection, state: &crate::AppState) {
    // Repair before filling: `backfill` cannot write into a damaged page, so a
    // launch that skipped this would leave the archive broken for good and log
    // the same failure every time. Costs one `quick_check` per launch; a sound
    // file answers `ok` and nothing else happens. See `db::heal_archive`.
    match crate::db::heal_archive(db) {
        crate::db::Health::Sound => {}
        crate::db::Health::ArchiveRebuilt { problems, rows } => {
            crate::util::lock_recover(&state.logger).log(
                "WARN",
                &format!(
                    "Database check: the turn archive was damaged and has been rebuilt from history \
                     ({rows} row(s) projected; history and logs are not affected). Reported: {problems}"
                ),
            );
        }
        crate::db::Health::Damaged { problems } => {
            crate::util::lock_recover(&state.logger).log(
                "ERROR",
                &format!(
                    "Database check: chat.db reports damage outside the turn archive, which this build \
                     cannot repair; whatever pages history still has are readable. Reported: {problems}"
                ),
            );
        }
    }
    let mut projected = 0usize;
    for _ in 0..ARCHIVE_BACKFILL_BATCHES {
        // A turn that is writing gets the connection back: its own projection is
        // the one that must not queue behind a backlog.
        if state.turns.any() {
            break;
        }
        match crate::db::backfill(db, crate::db::BACKFILL_BATCH) {
            Ok(0) => break,
            Ok(done) => projected += done,
            Err(err) => {
                crate::util::lock_recover(&state.logger)
                    .log("WARN", &format!("Turn archive backfill failed: {err}"));
                return;
            }
        }
    }
    if projected > 0 {
        let pending = crate::db::pending_rows(db).unwrap_or(0);
        crate::util::lock_recover(&state.logger).log(
            "INFO",
            &format!(
                "Turn archive: projected {projected} row(s), {pending} row(s) still on the old read"
            ),
        );
    }
}

/// Reclaim what an over-long log left behind, once per launch.
///
/// Two things inflate `chat.db`: rows past the retention window (pruned at
/// startup) and single rows holding a whole prompt (`shrink_log_payloads`
/// brings the existing ones down to the budget). Both only move pages to the
/// free list, so the `VACUUM` is what actually returns the space. Runs on its
/// own connection in a blocking thread — never on the UI thread — and skips the
/// rewrite while a turn is running instead of fighting it for the write lock.
///
/// The same pass collects orphaned attachment payloads ([`gc_attachments`]),
/// which is cheap enough to run on every launch, whether or not the database
/// needs compaction.
///
/// It is also the launch's only long-running background job, so it reports
/// itself: `checking` → (`compacting`) → `done` / `deferred` / `failed`. The
/// first phase is published *synchronously*, before the blocking thread exists,
/// so a webview that loads in parallel with `setup` reads `checking` rather than
/// `idle`.
pub fn startup_maintenance(app: tauri::AppHandle) {
    // Claim the pass *before* the blocking thread exists. The webview loads in
    // parallel with `setup`, so a query that lands first must read `checking`:
    // `idle` would tell the boot veil that nothing is coming, and it would
    // close on a pass that is merely queued.
    publish(&app, MaintenancePhase::Checking, 0, 0);
    let _ = tauri::async_runtime::spawn_blocking(move || {
        let (phase, bytes_before, bytes_after) = run_launch_pass(&app);
        publish(&app, phase, bytes_before, bytes_after);
    });
}

/// The pass's own connection to the workspace database.
///
/// The pass used to take `AppState::db` — the one connection the whole window
/// shares — for every step it took: the attachment scan, a `quick_check` over
/// the file, the payload scan, the prune. Each of those held that lock for as
/// long as it ran, so every command the webview sent meanwhile queued behind
/// them. WAL is built for this: this connection reads and writes next to the
/// app's, SQLite serialises the writers, and `BUSY_TIMEOUT` covers the wait.
///
/// `open_db` rather than a bare `Connection::open`, for the reason the
/// compaction brings its own schema along: the steps below assume the current
/// shape (`prune_log_payloads` reads `prompt_base`, the backfill needs the
/// archive tables), and this is a second connection that may be the first to
/// see a file written by an older build.
pub(super) fn maintenance_connection(path: &std::path::Path) -> rusqlite::Result<Connection> {
    crate::db::open_db(path)
}

/// The blocking half of [`startup_maintenance`]: one pass over the database,
/// returning the phase it settled on. Every exit goes through the return value,
/// because the caller publishes it — an early `return` here would leave the
/// pass looking busy forever, which is now a boot veil that never opens.
fn run_launch_pass(app: &tauri::AppHandle) -> (MaintenancePhase, i64, i64) {
    let state = app.state::<crate::AppState>();
    let (db_path, days, cap_kb, payload_days) = {
        let config = crate::util::lock_recover(&state.config);
        (
            state.db_path(),
            config.log_retention_days as i64,
            config.log_payload_max_kb,
            config.log_payload_retention_days as i64,
        )
    };
    // The pass works on its own connection, not on `state.db`: the window's
    // connection stays free while this runs, so a command the webview sends
    // during the pass never queues behind a `quick_check` or a prune.
    let db = match maintenance_connection(&db_path) {
        Ok(db) => db,
        Err(err) => {
            crate::util::lock_recover(&state.logger)
                .log("WARN", &format!("Launch database pass skipped: {err}"));
            return (MaintenancePhase::Failed, 0, 0);
        }
    };
    {
        let removed = gc_attachments(&db);
        if removed > 0 {
            crate::util::lock_recover(&state.logger).log(
                "INFO",
                &format!("Attachment store: removed {removed} orphaned payload file(s)"),
            );
        }
    }
    // The turns the last run never finished: their owner is gone, so whatever
    // they left on disk is a partial reply. Mark it before anything reads the
    // transcript, so a killed turn reads as interrupted instead of as a normal
    // answer that happens to stop mid-sentence. Cheap enough for every launch —
    // the table holds the running turns and nothing else.
    let reaped = {
        // This process has no turns yet — the pass runs before the window
        // exists — so its own pid is not evidence that a row's owner is
        // alive: a reused pid would otherwise hide a dead turn for a day.
        let mine = std::process::id();
        crate::db::reap_interrupted(&db, crate::util::now_ms(), &|pid| {
            pid != mine && crate::instance::pid_is_alive(pid)
        })
    };
    match reaped {
        Ok(report) if report.turns > 0 => crate::util::lock_recover(&state.logger).log(
            "INFO",
            &format!(
                "Interrupted turns: closed {} turn(s) the last shutdown left open, {} row(s) marked",
                report.turns, report.rows
            ),
        ),
        Ok(_) => {}
        Err(err) => crate::util::lock_recover(&state.logger)
            .log("WARN", &format!("Could not close the turns left open: {err}")),
    }
    // Project whatever the transcript has not archived yet: a conversation
    // written by an older build, or a turn whose projection lost a race with a
    // hard kill. Bounded per launch and idempotent — anything still missing
    // reads the old way, so a large backlog costs speed, never correctness.
    archive_backfill(&db, &state);
    // Fold what the last killed launch left in the sidecar into the file itself,
    // before the sizes below are measured: `db_size_bytes` is meant to describe
    // `chat.db`, not "chat.db plus whatever sits next to it".
    checkpoint_wal(&db, &state);
    let (size, reclaimable, prunable) = (
        db_size_bytes(&db),
        reclaimable_bytes(&db),
        prunable_payload_bytes(&db, payload_days),
    );
        // The payload window is a policy, not part of the compaction. It used
        // to run only inside `compact_logs_at`, so a database below the
        // compaction threshold — or one whose launch kept finding a running
        // turn — never honoured `log_payload_retention_days` at all. The purge
        // is a bounded rewrite with no VACUUM, so it runs on every launch; the
        // space itself comes back with the next compaction.
    // `prunable` was measured before it, so the threshold check below still
    // sees what is about to be dropped.
    let purged = prune_log_payloads(&db, payload_days);
    match purged {
        Ok(0) => {}
        Ok(removed) => crate::util::lock_recover(&state.logger).log(
            "INFO",
            &format!(
                "Log payload retention: dropped the text of {removed} row(s) older than {payload_days} day(s)"
            ),
        ),
        Err(err) => crate::util::lock_recover(&state.logger)
            .log("WARN", &format!("Log payload retention failed: {err}")),
    }
    if !should_startup_vacuum(size, reclaimable, cap_kb, prunable) {
        return (MaintenancePhase::Done, size, size);
    }
    if state.turns.any() {
        crate::util::lock_recover(&state.logger).log(
            "INFO",
            "Log maintenance deferred to the next launch: a turn is running",
        );
        return (MaintenancePhase::Deferred, size, size);
    }
    // The rewrite opens a connection of its own and wants the file to itself,
    // so this one goes first: a reader left open is what makes its `VACUUM`
    // wait out `BUSY_TIMEOUT`.
    drop(db);
    // The rewrite is the only long step, so it is the one worth announcing
    // before it starts rather than after it ends.
    publish(app, MaintenancePhase::Compacting, size, size);
    match compact_logs_at(&db_path, days, cap_kb, payload_days) {
        Ok(result) => {
            crate::util::lock_recover(&state.logger).log(
                "INFO",
                &format!(
                    "Log maintenance: dropped the text of {} expired log row(s), rewrote {} oversized row(s), chained {} prompt row(s), deflated {} log payload row(s) and {} transcript payload row(s), moved {} attachment payload(s) out of the transcript, compacted {} → {} bytes",
                    result.rows_payload_pruned,
                    result.rows_shrunk,
                    result.rows_shared,
                    result.rows_packed,
                    result.rows_history_packed,
                    result.rows_externalised,
                    result.bytes_before,
                    result.bytes_after
                ),
            );
            (
                MaintenancePhase::Done,
                result.bytes_before,
                result.bytes_after,
            )
        }
        Err(err) => {
            crate::util::lock_recover(&state.logger)
                .log("WARN", &format!("Log maintenance failed: {err}"));
            (MaintenancePhase::Failed, size, size)
        }
    }
}

/// Apply the retention policy, then `VACUUM` so the freed space actually
/// returns to the filesystem (deleting rows alone leaves the file size
/// unchanged). Runs on its own connection in a blocking thread because a
/// 1 GB+ `VACUUM` takes seconds and must not freeze the UI; the app's own
/// connection is left untouched.
///
/// Four payload sources are brought down before the rewrite: log rows past the
/// retention window are pruned, expired payload *text* is dropped while the
/// rows stay ([`prune_log_payloads`]), oversized payloads are cut to the budget,
/// and inline image payloads already in the transcript move into the attachment
/// store.
pub fn compact_logs_at(
    path: &std::path::Path,
    days: i64,
    cap_kb: u32,
    payload_days: i64,
) -> Result<CompactResult, String> {
    let conn = Connection::open(path).map_err(|e| e.to_string())?;
    // Same wait as the app's own connection: the rewrite and a transcript write
    // must not be able to starve each other (see `BUSY_TIMEOUT`).
    conn.busy_timeout(BUSY_TIMEOUT)
        .map_err(|e| e.to_string())?;
    // This path opens the file directly, so it brings an old database up to the
    // current shape itself instead of relying on `open_db` having run first.
    let _ = conn.execute("ALTER TABLE interaction_log ADD COLUMN prompt_base INTEGER", []);
    let _ = conn.execute("ALTER TABLE interaction_log ADD COLUMN input_packed BLOB", []);
    let _ = conn.execute("ALTER TABLE interaction_log ADD COLUMN output_packed BLOB", []);
    let _ = conn.execute("ALTER TABLE history ADD COLUMN tool_calls_packed BLOB", []);
    let _ = conn.execute("ALTER TABLE history ADD COLUMN reasoning_packed BLOB", []);

    let rows_pruned = prune_old_logs(&conn, days)?;
    // Expired text goes before the chaining pass, so a row that is about to
    // lose its text is never chained first.
    let rows_payload_pruned = prune_log_payloads(&conn, payload_days)?;
    // Before the budget rewrite: the chaining pass works on each prompt as it
    // stands, and a row it shortens is then already inside the budget.
    let rows_shared = chain_prompt_rows(&conn, cap_kb)?;
    let rows_shrunk = shrink_log_payloads(&conn, cap_kb)?;
    // Deflate what the two passes left behind: the plain text is what the
    // budget is measured against, so packing comes last.
    let rows_packed = pack_log_payloads(&conn, cap_kb)?;
    // The transcript too, but losslessly: `history` is the conversation, so it
    // is never cut to the budget, only deflated.
    let rows_history_packed = pack_history_payloads(&conn, PACK_MIN_BYTES)?;
    let rows_externalised = externalize_history_payloads(&conn)?;
    // Sidecars whose transcript row is gone. Nothing ties the two tables
    // together (a conversation is a group key, not a parent row), so a session
    // deleted by a path that predates the projection — or by an older build
    // sharing this file — would leave its archive behind for good. A missing
    // table is not an error here: this pass opens the file directly and an
    // archive-free database is a valid one.
    let rows_archive_pruned = crate::db::prune_orphans(&conn).unwrap_or(0);
    let bytes_before = db_size_bytes(&conn);
    conn.execute("VACUUM", []).map_err(|e| e.to_string())?;
    let bytes_after = db_size_bytes(&conn);

    Ok(CompactResult {
        rows_pruned,
        rows_payload_pruned,
        rows_shared,
        rows_packed,
        rows_history_packed,
        rows_shrunk,
        rows_externalised,
        rows_archive_pruned,
        retention_days: days,
        bytes_before,
        bytes_after,
    })
}

/// Delete every log row. The space is only reclaimed by a later `VACUUM`
/// ([`compact_database`]).
pub(crate) fn clear_logs(state: tauri::State<'_, crate::AppState>) -> Result<usize, String> {
    let db = lock_db(&state);
    let mut removed = 0usize;
    for table in ["api_requests", "interaction_log"] {
        removed += db
            .execute(&format!("DELETE FROM {table}"), [])
            .map_err(|e| e.to_string())?;
    }
    // The tails the write path remembers point at rows that no longer exist.
    forget_prompt_tails();
    Ok(removed)
}

/// Prune expired logs, bring every stored payload down to the budget and
/// compact the database file. Both knobs come from the user's settings
/// (`log_retention_days`, `log_payload_max_kb`).
///
/// Refuses while any conversation runs; see the check inside for why a rewrite
/// and a turn cannot share this window.
pub(crate) async fn compact_database(
    app: tauri::AppHandle,
    state: tauri::State<'_, crate::AppState>,
) -> Result<CompactResult, String> {
    let db_path = state.db_path();
    let (days, cap_kb, payload_days) = {
        let config = crate::util::lock_recover(&state.config);
        (
            config.log_retention_days as i64,
            config.log_payload_max_kb,
            config.log_payload_retention_days as i64,
        )
    };
    tauri::async_runtime::spawn_blocking(move || {
        // Checked here rather than in the command, so the queue wait for a
        // blocking slot cannot itself let a turn start first: `compact_logs_at`
        // needs the whole file for its `VACUUM` (seconds on a 1 GB+ database),
        // while the app's own connection stops waiting after 5 seconds. The
        // transcript of a turn is written by the webview through that
        // connection once, with no retry — a write that loses this race is
        // gone for good. `startup_maintenance` defers for the same reason.
        let state = app.state::<crate::AppState>();
        if state.turns.any() {
            return Err(
                "A conversation is still running. Wait for it to finish (or stop it) and compact again — the rewrite locks the whole database, and a running turn's transcript write would be lost."
                    .to_string(),
            );
        }
        compact_logs_at(&db_path, days, cap_kb, payload_days)
    })
        .await
        .map_err(|e| e.to_string())?
}

/// What the last exit-time purge removed.
#[derive(Clone, Copy, Default)]
pub struct PurgeOutcome {
    pub removed_interactions: usize,
    pub removed_api_requests: usize,
    /// Free pages the `DELETE` left behind, which the next launch rewrites away.
    pub freed_bytes: i64,
}

/// How long the quit-time purge waits for the app's own connection.
///
/// The other maintenance paths can afford 30 seconds of waiting; this one runs
/// while the process is going down, so a turn that is still writing must not
/// hold the quit for that long — a purge that gives up only leaves rows for the
/// next launch.
const PURGE_BUSY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// Drop the logged interactions of conversations that no longer exist.
///
/// Interaction data is a debugging aid rather than user data — backups leave it
/// out and nothing but the monitor reads it back — but it is still *this*
/// conversation's data: what must survive a restart is the history the user can
/// reopen. So the purge deletes only the rows whose `session_id` has no
/// `history` row any more, which empties a deleted conversation completely
/// while a conversation that is resumed keeps its token/context stats.
///
/// The file itself is not rewritten here: [`startup_maintenance`] does that on
/// its own connection and blocking thread once the free pages are worth it, so
/// a quit never waits seconds for a `VACUUM`.
pub fn purge_orphaned_logs_at(path: &Path) -> Result<PurgeOutcome, String> {
    let mut db = Connection::open(path).map_err(|e| e.to_string())?;
    db.busy_timeout(PURGE_BUSY_TIMEOUT)
        .map_err(|e| e.to_string())?;
    let free_before = reclaimable_bytes(&db);
    let (removed_interactions, removed_api_requests) = {
        let tx = db.transaction().map_err(|e| e.to_string())?;
        let interactions = tx
            .execute(
                "DELETE FROM interaction_log WHERE NOT EXISTS \
                 (SELECT 1 FROM history WHERE history.session_id = interaction_log.session_id)",
                [],
            )
            .map_err(|e| e.to_string())?;
        let api_requests = tx
            .execute(
                "DELETE FROM api_requests WHERE NOT EXISTS \
                 (SELECT 1 FROM history WHERE history.session_id = api_requests.session_id)",
                [],
            )
            .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        (interactions, api_requests)
    };
    Ok(PurgeOutcome {
        removed_interactions,
        removed_api_requests,
        freed_bytes: (reclaimable_bytes(&db) - free_before).max(0),
    })
}

// ─── Interaction Log Monitor ──────────────────────────────────────────────────

#[derive(Serialize)]
pub struct InteractionLogRecord {
    pub id: i64,
    pub session_id: String,
    pub interaction_type: String,
    pub timestamp: String,
    pub actor: String,
    pub action_name: String,
    pub error_message: String,
    pub duration_ms: i64,
    // Truncated preview (first 150 chars)
    pub input_preview: String,
    pub output_preview: String,
    /// Metadata JSON (`"{}"` when absent). `llm_api` rows carry the
    /// prompt-cache metrics (`prompt_tokens` / `cached_tokens` / `hit_ratio`)
    /// here, so the Monitor list can render a per-row hit chip and an
    /// aggregate without re-fetching details.
    pub metadata: String,
}

#[derive(Serialize)]
pub struct InteractionLogDetail {
    pub id: i64,
    pub session_id: String,
    pub interaction_type: String,
    pub timestamp: String,
    pub actor: String,
    pub action_name: String,
    pub input_data: String,
    pub output_data: String,
    pub error_message: String,
    pub duration_ms: i64,
    pub metadata: String,
}

// ─── Log payload budget ──────────────────────────────────────────────────────
//
// Every `llm_api` row carries the *whole* prompt of its round, and a prompt
// grows with the conversation, so the same history is written again on each
// round. Measured on a real database: 10 674 rounds held 4.3 GB — 94 % of
// `chat.db` — while the transcript itself was 45 MB. The request path never
// reads this table (the prompt is rebuilt from `history`), so capping a log row
// costs no reasoning quality, and `save_interaction_log` is the single choke
// point every producer (API rounds, tool output, MCP traffic) goes through.

/// Default per-payload budget in KiB: the head and the tail of a payload are
/// kept, the middle is replaced by a marker.
pub const DEFAULT_LOG_PAYLOAD_MAX_KB: u32 = 32;

/// Live budget, pushed in from `AppConfig::log_payload_max_kb` at startup and
/// on every config save (`0` = unlimited, the pre-budget behaviour). A global
/// rather than a parameter because the log call sites (`llm_client`, the
/// engine, the tool layer) have no config handle of their own.
static LOG_PAYLOAD_MAX_KB: AtomicU32 = AtomicU32::new(DEFAULT_LOG_PAYLOAD_MAX_KB);

/// Serde default for `AppConfig::log_payload_max_kb`.
pub fn default_log_payload_max_kb() -> u32 {
    DEFAULT_LOG_PAYLOAD_MAX_KB
}

pub fn set_log_payload_max_kb(kb: u32) {
    LOG_PAYLOAD_MAX_KB.store(kb, Ordering::Relaxed);
}

pub fn log_payload_max_kb() -> u32 {
    LOG_PAYLOAD_MAX_KB.load(Ordering::Relaxed)
}

fn log_payload_max_bytes() -> usize {
    log_payload_max_kb() as usize * 1024
}

/// Interaction log recording gate, pushed in from `AppConfig::log_interactions` at
/// startup and on every config write. Off by default: one `interaction_log` row keeps
/// the whole prompt of the round it belongs to, which is what inflates `chat.db`, and
/// nothing but the interaction monitor reads it back. Session history and the
/// `api_requests` row of each round — response text plus usage counters — keep being
/// written either way, so switching this off narrows what is stored, it does not
/// make the turn's own data disappear.
static LOG_INTERACTIONS: AtomicBool = AtomicBool::new(DEFAULT_LOG_INTERACTIONS);

/// Serde default for `AppConfig::log_interactions`: recording is opt-in.
pub const DEFAULT_LOG_INTERACTIONS: bool = false;

/// Serde default for `AppConfig::log_interactions`.
pub fn default_log_interactions() -> bool {
    DEFAULT_LOG_INTERACTIONS
}

/// Turn interaction-log recording on or off for the whole process.
pub fn set_log_interactions(enabled: bool) {
    LOG_INTERACTIONS.store(enabled, Ordering::Relaxed);
}

/// Whether interaction rounds are being recorded.
pub fn log_interactions() -> bool {
    LOG_INTERACTIONS.load(Ordering::Relaxed)
}

/// Text dropped in place of a cut middle. Plain text, not JSON, on purpose: the
/// Monitor's pretty-printer then falls back to showing the raw body instead of
/// hiding a payload that no longer parses.
fn truncation_marker(removed_chars: usize) -> String {
    format!("\n…[{removed_chars} chars cut from the log: log_payload_max_kb caps one row]…\n")
}

/// `None` when the payload fits the budget, otherwise head + marker + tail, cut
/// on character boundaries so a CJK prompt is never mangled.
fn cap_payload(text: &str, cap_bytes: usize) -> Option<String> {
    if cap_bytes == 0 || text.len() <= cap_bytes {
        return None;
    }
    // The marker itself must fit inside the budget, otherwise a second pass
    // over an already capped row would cut it again and eat the payload.
    const MARKER_RESERVE: usize = 160;
    let mut keep = cap_bytes.saturating_sub(MARKER_RESERVE).max(2);
    loop {
        // 3/4 head, 1/4 tail: the system prompt and the newest messages — the
        // two ends a debugging session actually looks at — survive the cut.
        let head_bytes = keep * 3 / 4;
        let tail_bytes = keep - head_bytes;
        let head_end = floor_boundary(text, head_bytes);
        let tail_start = ceil_boundary(text, text.len() - tail_bytes);
        let head = &text[..head_end];
        let tail = &text[tail_start..];
        let removed = text.chars().count() - head.chars().count() - tail.chars().count();
        let capped = format!("{head}{}{tail}", truncation_marker(removed));
        if capped.len() <= cap_bytes {
            return Some(capped);
        }
        // A big removed count made the marker longer than the reserve: give it
        // that room back and retry (converges in one or two passes).
        let over = capped.len() - cap_bytes;
        if keep <= over + 2 {
            return Some(capped);
        }
        keep -= over;
    }
}

fn floor_boundary(text: &str, mut index: usize) -> usize {
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

fn ceil_boundary(text: &str, mut index: usize) -> usize {
    while index < text.len() && !text.is_char_boundary(index) {
        index += 1;
    }
    index
}

/// FNV-1a (64 bit) of the full payload, as hex.
///
/// It is what still identifies a payload whose middle was cut, and it lets two
/// rounds that sent the same prompt be recognised without storing it. FNV is
/// enough for identification (this is not a security boundary) and saves
/// pulling a hashing crate in for four bytes of real state.
pub fn payload_fingerprint(text: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// Metadata for a stored row: the payload's real size and fingerprint ride
/// along, so the Monitor can say "capped, 3.5 MB total" instead of showing a
/// body that silently stops mid-sentence. Only added when it earns its bytes —
/// a small payload stored verbatim keeps the caller's metadata untouched.
fn payload_metadata(
    metadata: &str,
    cap_kb: u32,
    input: &str,
    input_cut: bool,
    output: &str,
    output_cut: bool,
) -> String {
    if !input_cut && !output_cut && input.len() < 4096 && output.len() < 4096 {
        return metadata.to_string();
    }
    let mut root = serde_json::from_str::<serde_json::Value>(metadata)
        .ok()
        .filter(serde_json::Value::is_object)
        .unwrap_or_else(|| serde_json::json!({}));
    if let Some(map) = root.as_object_mut() {
        map.insert(
            "payload".to_string(),
            serde_json::json!({
                "cap_kb": cap_kb,
                "input_chars": input.chars().count(),
                "input_fnv1a": payload_fingerprint(input),
                "input_cut": input_cut,
                "output_chars": output.chars().count(),
                "output_fnv1a": payload_fingerprint(output),
                "output_cut": output_cut,
            }),
        );
    }
    root.to_string()
}

// ─── Deflated payloads ───────────────────────────────────────────────────────

/// Below this size a payload is stored as it is: a deflate header plus a head
/// costs more than deflating it would save.
pub(super) const PACK_MIN_BYTES: usize = 2048;

/// Characters of a packed payload that stay in the plain text column.
///
/// The column keeps a head, so the Monitor list (`substr(input_data,1,150)`),
/// the prompt chain's fallback and an *older version of the app* all read
/// something meaningful without knowing that a blob exists.
pub(super) const PACK_HEAD_CHARS: usize = 300;

fn take_chars(text: &str, n: usize) -> String {
    text.chars().take(n).collect()
}

/// Deflate one payload. `None` when deflating would not pay for itself.
fn pack_payload(text: &str) -> Option<Vec<u8>> {
    use std::io::Write;
    let mut encoder =
        flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::new(6));
    encoder.write_all(text.as_bytes()).ok()?;
    let packed = encoder.finish().ok()?;
    // The head stays inline, so its bytes are part of the cost.
    (packed.len() + PACK_HEAD_CHARS * 3 / 4 < text.len()).then_some(packed)
}

/// The `(column text, blob)` pair a payload is stored as: the whole text while
/// it is small, a readable head plus the deflated rest once it is not.
fn packed_columns(text: &str) -> (String, Option<Vec<u8>>) {
    if text.len() < PACK_MIN_BYTES {
        return (text.to_string(), None);
    }
    match pack_payload(text) {
        Some(packed) => (take_chars(text, PACK_HEAD_CHARS), Some(packed)),
        None => (text.to_string(), None),
    }
}

/// `(column text, blob)` for an optional transcript field: `None` stays `None`,
/// so a row that never had a reasoning block keeps its NULL.
pub(super) fn packed_optional(value: Option<&str>) -> (Option<String>, Option<Vec<u8>>) {
    match value {
        Some(text) => {
            let (head, packed) = packed_columns(text);
            (Some(head), packed)
        }
        None => (None, None),
    }
}

/// The text of an optional transcript field, with its blob inflated.
pub(super) fn unpack_optional(head: Option<String>, packed: Option<Vec<u8>>) -> Option<String> {
    head.map(|head| unpack_payload(Some(head), packed))
}

/// The text a stored payload stands for: the blob when the row has one, the
/// plain column otherwise.
pub(super) fn unpack_payload(head: Option<String>, packed: Option<Vec<u8>>) -> String {
    let head = head.unwrap_or_default();
    let Some(packed) = packed else {
        return head;
    };
    use std::io::Read;
    let mut text = String::new();
    match flate2::read::DeflateDecoder::new(packed.as_slice()).read_to_string(&mut text) {
        Ok(_) => text,
        // A damaged blob must not hide the row: the head is still readable.
        Err(_) => head,
    }
}

// ─── Prompt rows: a round stores only what the one before it did not ─────────

/// Interaction types whose `input_data` is the prompt of a round.
fn is_prompt_row(interaction_type: &str) -> bool {
    matches!(interaction_type, "llm_api" | "llm_error")
}

/// Number of leading characters two prompts have in common.
fn shared_prefix_chars(left: &str, right: &str) -> usize {
    left.chars()
        .zip(right.chars())
        .take_while(|(a, b)| a == b)
        .count()
}

/// Longest chain a reader walks before it stops and shows what it has.
pub(super) const PROMPT_CHAIN_MAX: usize = 24;

/// Shortest shared prefix that makes a round worth storing as an increment.
const PROMPT_CHAIN_MIN_CHARS: usize = 2048;

/// `(row id, prompt, depth)` of the newest prompt row of a conversation.
///
/// The prompt of the previous round is what an increment is measured against,
/// so it is kept in memory: the alternative is walking the chain back to its
/// anchor on every write. A miss rebuilds it from the log, so a restart costs
/// one walk instead of a second copy of anything.
static PROMPT_TAILS: std::sync::Mutex<Vec<(String, i64, String, usize)>> =
    std::sync::Mutex::new(Vec::new());

/// Conversations whose tail is remembered. Dropping the oldest costs one walk
/// on the next round, never correctness.
const PROMPT_TAIL_SESSIONS: usize = 4;

fn cached_tail(session_id: &str) -> Option<(i64, String, usize)> {
    let cache = PROMPT_TAILS.lock().ok()?;
    cache
        .iter()
        .find(|entry| entry.0 == session_id)
        .map(|entry| (entry.1, entry.2.clone(), entry.3))
}

fn remember_tail(session_id: &str, row_id: i64, prompt: &str, depth: usize) {
    let Ok(mut cache) = PROMPT_TAILS.lock() else {
        return;
    };
    if let Some(slot) = cache.iter_mut().find(|entry| entry.0 == session_id) {
        *slot = (session_id.to_string(), row_id, prompt.to_string(), depth);
        return;
    }
    if cache.len() >= PROMPT_TAIL_SESSIONS {
        cache.remove(0);
    }
    cache.push((session_id.to_string(), row_id, prompt.to_string(), depth));
}

/// Forget every remembered tail: the rows they point at are gone or rewritten.
pub(super) fn forget_prompt_tails() {
    if let Ok(mut cache) = PROMPT_TAILS.lock() {
        cache.clear();
    }
}

/// The prompt a stored row stands for: its own fragment on top of whatever the
/// row it continues holds, all the way down to an anchor.
fn resolve_prompt(db: &rusqlite::Connection, id: i64) -> Option<(String, usize)> {
    let (mut text, mut base) = prompt_row_text(db, id)?;
    let mut hops = 0;
    while base != 0 && hops < PROMPT_CHAIN_MAX {
        let (fragment, next) = prompt_row_text(db, base)?;
        text = format!("{fragment}{text}");
        base = next;
        hops += 1;
    }
    Some((text, hops))
}

/// `(fragment, prompt_base)` of one row, with the deflated payload unpacked.
fn prompt_row_text(db: &rusqlite::Connection, id: i64) -> Option<(String, i64)> {
    let (head, packed, base): (String, Option<Vec<u8>>, i64) = db
        .query_row(
            "SELECT COALESCE(input_data,''), input_packed, COALESCE(prompt_base,0) \
             FROM interaction_log WHERE id = ?1",
            rusqlite::params![id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .ok()?;
    Some((unpack_payload(Some(head), packed), base))
}

/// `(row id, prompt, depth)` of the newest prompt row of a conversation.
fn chain_tail(db: &rusqlite::Connection, session_id: &str) -> Option<(i64, String, usize)> {
    if let Some(hit) = cached_tail(session_id) {
        return Some(hit);
    }
    let id: i64 = db
        .query_row(
            "SELECT id FROM interaction_log WHERE session_id = ?1 \
             AND interaction_type IN ('llm_api','llm_error') ORDER BY id DESC LIMIT 1",
            rusqlite::params![session_id],
            |row| row.get(0),
        )
        .ok()?;
    let (text, hops) = resolve_prompt(db, id)?;
    Some((id, text, hops))
}

/// What one prompt row stores: the part of this round's prompt the chain does
/// not already hold, the row it continues, and the depth to carry on from.
///
/// `None` means self-contained — the row keeps the capped prompt itself, which
/// is also what every row written before `prompt_base` existed does.
fn prompt_fragment(
    db: &rusqlite::Connection,
    session_id: &str,
    interaction_type: &str,
    input: &str,
) -> (String, Option<i64>, usize) {
    if !is_prompt_row(interaction_type) {
        return (input.to_string(), None, 0);
    }
    let Some((prev_id, prev, depth)) = chain_tail(db, session_id) else {
        return (input.to_string(), None, 0);
    };
    if depth >= PROMPT_CHAIN_MAX {
        return (input.to_string(), None, 0);
    }
    let shared = shared_prefix_chars(&prev, input);
    if shared < PROMPT_CHAIN_MIN_CHARS {
        // The prefix changed (a skill block, a new summary, a re-rendered
        // system prompt), or this round does not continue the last one.
        return (input.to_string(), None, 0);
    }
    let fragment: String = input.chars().skip(shared).collect();
    (fragment, Some(prev_id), depth + 1)
}

/// How many characters of the anchor the first shared-head version put in front
/// of a row. Only rows written by it carry the marker; the chain needs none.
fn head_marker(metadata: &str) -> Option<u64> {
    serde_json::from_str::<serde_json::Value>(metadata)
        .ok()
        .and_then(|value| value.get("prompt_head").and_then(serde_json::Value::as_u64))
}

/// The prompt a row stands for, with the chain put back together.
pub(super) fn prompt_text(db: &rusqlite::Connection, part: &str, base: i64, metadata: &str) -> String {
    if base == 0 {
        return part.to_string();
    }
    // Rows written by the first shared-head version keep only their head in the
    // anchor; the marker says how many characters of it belong in front.
    if let Some(head_chars) = head_marker(metadata) {
        let head = prompt_row_text(db, base)
            .map(|(text, _)| take_chars(&text, head_chars as usize))
            .unwrap_or_default();
        let text = format!("{head}{part}");
        return cap_payload(&text, log_payload_max_bytes()).unwrap_or(text);
    }
    match resolve_prompt(db, base) {
        Some((text, _)) => {
            let text = format!("{text}{part}");
            cap_payload(&text, log_payload_max_bytes()).unwrap_or(text)
        }
        // The rest of the chain was pruned with its conversation: the row's own
        // fragment is still readable.
        None => part.to_string(),
    }
}

/// Drop the marker the first shared-head version wrote; the chain needs none.
fn strip_head_marker(metadata: &str) -> String {
    let Ok(mut root) = serde_json::from_str::<serde_json::Value>(metadata) else {
        return metadata.to_string();
    };
    let Some(map) = root.as_object_mut() else {
        return metadata.to_string();
    };
    if map.remove("prompt_head").is_none() {
        return metadata.to_string();
    }
    root.to_string()
}

/// Re-encode the prompt rows already on disk into increments.
///
/// Rows written before `prompt_base` existed carry their whole prompt; this
/// pass walks each conversation in order, resolves what every round actually
/// held, and rewrites the rounds whose prompt the one before already covers, so
/// an existing `chat.db` gets the same saving as new data. Every text is
/// resolved before the first row is touched — a fragment reads the rows below
/// it — and the pass is committed per conversation, so an interrupted run keeps
/// what it already wrote.
pub fn chain_prompt_rows(db: &rusqlite::Connection, cap_kb: u32) -> Result<usize, String> {
    if cap_kb == 0 {
        return Ok(0);
    }
    let cap_bytes = cap_kb as usize * 1024;
    let sessions: Vec<String> = {
        let mut stmt = db
            .prepare(
                "SELECT DISTINCT session_id FROM interaction_log \
                 WHERE interaction_type IN ('llm_api','llm_error')",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        rows.filter_map(Result::ok).collect()
    };

    let mut rewritten = 0usize;
    for session_id in sessions {
        let rows: Vec<(i64, String, i64, String, Option<Vec<u8>>)> = {
            let mut stmt = db
                .prepare(
                    "SELECT id, COALESCE(input_data,''), COALESCE(prompt_base,0), \
                     COALESCE(metadata,'{}'), input_packed FROM interaction_log \
                     WHERE session_id = ?1 AND interaction_type IN ('llm_api','llm_error') \
                     ORDER BY id",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(rusqlite::params![session_id], |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                })
                .map_err(|e| e.to_string())?;
            rows.filter_map(Result::ok).collect()
        };
        let texts: Vec<String> = rows
            .iter()
            .map(|(_, part, base, metadata, packed)| {
                let part = unpack_payload(Some(part.clone()), packed.clone());
                prompt_text(db, &part, *base, metadata)
            })
            .collect();

        let own_transaction = db.is_autocommit();
        if own_transaction {
            db.execute_batch("BEGIN IMMEDIATE")
                .map_err(|e| e.to_string())?;
        }
        let mut outcome: Result<(), String> = Ok(());
        let mut prev: Option<(i64, String, usize)> = None;
        for ((id, stored, base, metadata, stored_packed), text) in rows.iter().zip(texts) {
            let (fragment, next_base, depth) = match &prev {
                Some((prev_id, prev_text, prev_depth)) if *prev_depth < PROMPT_CHAIN_MAX => {
                    let shared = shared_prefix_chars(prev_text, &text);
                    if shared >= PROMPT_CHAIN_MIN_CHARS {
                        let rest: String = text.chars().skip(shared).collect();
                        let kept = cap_payload(&rest, cap_bytes).unwrap_or(rest);
                        (kept, Some(*prev_id), prev_depth + 1)
                    } else {
                        // A new chain: the anchor keeps its prompt, and the
                        // budget pass right after this one cuts it if it is
                        // over.
                        (text.clone(), None, 0)
                    }
                }
                _ => (text.clone(), None, 0),
            };
            let base_now = next_base.unwrap_or(0);
            // Compare against what the row really holds — the blob unpacked —
            // so an unchanged row is left alone whether it is packed or plain.
            let current = unpack_payload(Some(stored.clone()), stored_packed.clone());
            if current != fragment || *base != base_now {
                let metadata = strip_head_marker(metadata);
                // The chain pass writes plain text; `pack_log_payloads` runs
                // right after it in the maintenance pass and deflates what is
                // left, so the two counts stay separate and meaningful.
                if let Err(err) = db.execute(
                    "UPDATE interaction_log SET input_data = ?1, prompt_base = ?2, \
                     metadata = ?3, input_packed = NULL WHERE id = ?4",
                    rusqlite::params![fragment, next_base, metadata, id],
                ) {
                    outcome = Err(err.to_string());
                    break;
                }
                rewritten += 1;
            }
            prev = Some((*id, text, depth));
        }
        if own_transaction {
            match outcome {
                Ok(()) => db
                    .execute_batch("COMMIT")
                    .map_err(|e| e.to_string())?,
                Err(err) => {
                    let _ = db.execute_batch("ROLLBACK");
                    return Err(err);
                }
            }
        } else {
            outcome?;
        }
    }
    // The rows the cached tails point at may have been rewritten.
    forget_prompt_tails();
    Ok(rewritten)
}

pub fn save_interaction_log(
    db: &rusqlite::Connection,
    session_id: &str,
    interaction_type: &str,
    actor: &str,
    action_name: &str,
    input_data: &str,
    output_data: &str,
    error_message: Option<&str>,
    duration_ms: i64,
    metadata: Option<&str>,
) -> Result<(), String> {
    if !log_interactions() {
        return Ok(());
    }
    let cap_bytes = log_payload_max_bytes();
    // A prompt row keeps only what this round added to the conversation; every
    // other payload is stored whole, capped on its own.
    let (fragment, prompt_base, depth) =
        prompt_fragment(db, session_id, interaction_type, input_data);
    let input_cut = cap_payload(&fragment, cap_bytes);
    let stored_input = input_cut.as_deref().unwrap_or(&fragment);
    let output_cut = cap_payload(output_data, cap_bytes);
    let stored_output = output_cut.as_deref().unwrap_or(output_data);
    // Big payloads move into a blob next to the row; the text column keeps a
    // readable head (see `packed_columns`).
    let (input_head, input_packed) = packed_columns(stored_input);
    let (output_head, output_packed) = packed_columns(stored_output);
    let metadata = payload_metadata(
        metadata.unwrap_or("{}"),
        log_payload_max_kb(),
        input_data,
        input_cut.is_some(),
        output_data,
        output_cut.is_some(),
    );
    db.execute(
        "INSERT INTO interaction_log (session_id, interaction_type, actor, action_name, \
         input_data, output_data, error_message, duration_ms, metadata, prompt_base, \
         input_packed, output_packed) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        rusqlite::params![
            session_id,
            interaction_type,
            actor,
            action_name,
            input_head,
            output_head,
            error_message.unwrap_or(""),
            duration_ms,
            metadata,
            prompt_base,
            input_packed,
            output_packed
        ],
    )
    .map_err(|e| e.to_string())?;
    if is_prompt_row(interaction_type) {
        remember_tail(session_id, db.last_insert_rowid(), input_data, depth);
    }
    Ok(())
}
