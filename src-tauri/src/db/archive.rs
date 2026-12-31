//! The turn archive: a derived, read-shaped projection of `history`.
//!
//! A stored turn is one `history` row carrying four kinds of information that
//! are read by four different readers, at four different times:
//!
//! * **message** — the visible body. Every reader needs it, and it is what the
//!   transcript draws.
//! * **reasoning** — the thinking text. The transcript draws a *collapsed*
//!   card (a title and a two-line peek); the body only matters once the reader
//!   opens it. Measured on this workspace's own database: 589 KB of deflated
//!   text over 56 assistant rows, ~10 KB each — inflated for every page and
//!   every mounted bubble to render a card that is closed.
//! * **toolcall** — the calls of the turn, stored in `history` as one JSON
//!   array (measured: 247 KB deflated). Its display fields drive the tool card;
//!   the only field a *non-display* reader wants is `skill_name`, which
//!   `turn_context` re-derives by parsing every array on every turn.
//! * **context** — injections, attachments, usage, status, the skills the turn
//!   loaded. Small, but they sit in six columns of the same row and are
//!   deserialized one by one.
//!
//! This module gives each of them a table of its own so a reader can take the
//! one it needs. It is **additive by construction**, and that is a hard rule,
//! not a style choice: `history` is never altered, no column is added, and
//! every table here is `CREATE TABLE IF NOT EXISTS`. An older build opening
//! the same file ignores all of it, and every reader in this build falls back
//! to the row when an anchor is missing — so a database
//! written by another version is never wrong, only slower.
//!
//! **Nothing heavy is copied.** `turn_reasoning` keeps a character count and the
//! 900-character tail the collapsed card derives its two peek lines from; the
//! text stays in `history` and is read back by [`read_reasoning`] when the card
//! is opened. Copying it would double the largest payload in the database to
//! save one inflate. Only `turn_toolcall` duplicates anything, and only the
//! small display fields, one call per row.
//!
//! **Why this cannot disturb compression or the prompt cache:** the archive is
//! never a source for what is sent upstream. `db::query_turn_context` (the
//! model's context) and `load_session_messages` (exports, the plugin bridge)
//! keep reading `history` exactly as before, in `id ASC` order, byte for byte
//! — a request prefix that changed would cost the prompt cache, and the
//! compression ledger (`session_summaries.covered_messages` / `boundary_text`)
//! counts the messages of that same list. Only the transcript page, which is
//! display-only, reads a sidecar from here.

use rusqlite::{params, Connection, OptionalExtension};

use super::*;

/// Characters of a thinking block kept in the archive as the collapsed card's
/// peek.
///
/// The card derives its two lines from the *last* 900 characters of the trace
/// (`reasoningPeek` in `src/components/ChatMessage.tsx`), so the sidecar keeps
/// exactly that window: the collapsed card of a page read renders the same two
/// lines it rendered when the whole text was on the wire. 900 characters is far
/// below the 2 KB `PACK_MIN_BYTES` where storing a value would cost more than
/// it saves.
pub(crate) const REASONING_PEEK_CHARS: usize = 900;

/// Rows projected by one backfill step.
///
/// A launch projects at most this many rows per batch and reports progress
/// between batches: the projection is idempotent and keyed by row id, so an
/// interrupted backfill simply continues on the next launch.
pub(crate) const BACKFILL_BATCH: usize = 200;

/// The `history` row a projection is built from, already inflated.
struct StoredRow {
    session_id: String,
    turn_id: Option<String>,
    role: String,
    content: String,
    tool_calls: Option<String>,
    reasoning_content: Option<String>,
    attachments: Option<String>,
    injections: Option<String>,
    error: Option<String>,
    status: Option<String>,
    usage_meta: Option<String>,
}

/// Last `n` characters of `text` — the window the collapsed card reads.
fn peek_of(text: &str, n: usize) -> String {
    let total = text.chars().count();
    text.chars().skip(total.saturating_sub(n)).collect()
}

/// Is this `content` a multimodal parts array rather than plain text?
///
/// Same `[`-sniff `turn_context::parse_stored_content` uses, and the same
/// `is_array` check: a message that merely starts with a bracket stays text.
fn is_parts(content: &str) -> bool {
    if !content.trim_start().starts_with('[') {
        return false;
    }
    matches!(
        serde_json::from_str::<serde_json::Value>(content),
        Ok(serde_json::Value::Array(_))
    )
}

/// The skills a tool-call list loaded, first-seen order, deduplicated.
///
/// The exact rule `turn_context::loaded_skills_of` applies, kept in step with
/// it on purpose: the archive's copy is only ever a cache of that derivation,
/// and a reader must not be able to tell which of the two it got.
fn skills_of(tool_calls: &[serde_json::Value]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for item in tool_calls {
        let Some(name) = item.get("skill_name").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let name = name.trim();
        if name.is_empty() || names.iter().any(|seen| seen == name) {
            continue;
        }
        names.push(name.to_string());
    }
    names
}

/// How many mid-turn injections a row carries.
fn injections_count(raw: Option<&str>) -> i64 {
    let Some(raw) = raw else { return 0 };
    match serde_json::from_str::<serde_json::Value>(raw) {
        Ok(serde_json::Value::Array(items)) => items.len() as i64,
        _ => 0,
    }
}

/// JSON of an optional string field from one tool-call entry.
fn field<'a>(entry: &'a serde_json::Value, key: &str) -> Option<&'a str> {
    entry.get(key).and_then(serde_json::Value::as_str)
}

/// One entry's text field, trimmed to `None` when empty or missing.
fn text_field(entry: &serde_json::Value, key: &str) -> Option<String> {
    field(entry, key)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

/// Project one stored row into the four archive tables.
///
/// Idempotent and re-runnable: every write is an upsert keyed by `row_id`, and
/// the tool calls are replaced wholesale (a re-projection must not leave the
/// rows of a previous, longer list behind). A row that no longer exists is a
/// no-op — the projection can run after a concurrent delete.
pub(crate) fn project_row(conn: &Connection, row_id: i64) -> rusqlite::Result<()> {
    let stored = conn
        .query_row(
            "SELECT session_id, turn_id, role, content, tool_calls, reasoning_content, \
                    attachments, injections, error, status, usage_meta, \
                    tool_calls_packed, reasoning_packed \
             FROM history WHERE id = ?1",
            params![row_id],
            |row| {
                Ok(StoredRow {
                    session_id: row.get(0)?,
                    turn_id: row.get(1)?,
                    role: row.get(2)?,
                    content: row.get(3)?,
                    tool_calls: unpack_optional(row.get(4)?, row.get(11)?),
                    reasoning_content: unpack_optional(row.get(5)?, row.get(12)?),
                    attachments: row.get(6)?,
                    injections: row.get(7)?,
                    error: row.get(8)?,
                    status: row.get(9)?,
                    usage_meta: row.get(10)?,
                })
            },
        )
        .optional()?;
    let Some(stored) = stored else { return Ok(()) };

    // The thinking block: count + head only. An empty or whitespace-only trace
    // is no trace — sending one was already impossible (`build_messages` drops
    // it), and a card for it would be a lie.
    match stored.reasoning_content.as_deref().map(str::trim) {
        Some(text) if !text.is_empty() => {
            let chars = stored
                .reasoning_content
                .as_deref()
                .map(|raw| raw.chars().count())
                .unwrap_or(0) as i64;
            conn.execute(
                "INSERT INTO turn_reasoning (row_id, session_id, turn_id, chars, peek) \
                 VALUES (?1, ?2, ?3, ?4, ?5) \
                 ON CONFLICT (row_id) DO UPDATE SET \
                     session_id = excluded.session_id, turn_id = excluded.turn_id, \
                     chars = excluded.chars, peek = excluded.peek",
                params![
                    row_id,
                    stored.session_id,
                    stored.turn_id,
                    chars,
                    peek_of(text, REASONING_PEEK_CHARS),
                ],
            )?;
        }
        _ => {
            conn.execute(
                "DELETE FROM turn_reasoning WHERE row_id = ?1",
                params![row_id],
            )?;
        }
    }

    // The tool calls, parsed once. A malformed column projects as no calls:
    // the same thing every reader of it already concludes.
    let calls: Vec<serde_json::Value> = stored
        .tool_calls
        .as_deref()
        .and_then(|raw| serde_json::from_str::<Vec<serde_json::Value>>(raw).ok())
        .unwrap_or_default();
    let skills = skills_of(&calls);
    let injected_count = injections_count(stored.injections.as_deref());

    // Context: everything about the turn that is not its body, its thinking or
    // its calls. `loaded_skills` is derived here once so the per-turn
    // `use_skill` question is an index lookup instead of a JSON parse over the
    // whole transcript (see `db::loaded_skills`).
    conn.execute(
        "INSERT INTO turn_context (row_id, session_id, turn_id, injections, attachments, \
                                   error, status, usage_meta, injected_count, loaded_skills) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10) \
         ON CONFLICT (row_id) DO UPDATE SET \
             session_id = excluded.session_id, turn_id = excluded.turn_id, \
             injections = excluded.injections, attachments = excluded.attachments, \
             error = excluded.error, status = excluded.status, \
             usage_meta = excluded.usage_meta, injected_count = excluded.injected_count, \
             loaded_skills = excluded.loaded_skills",
        params![
            row_id,
            stored.session_id,
            stored.turn_id,
            stored.injections,
            stored.attachments,
            stored.error,
            stored.status,
            stored.usage_meta,
            injected_count,
            (!skills.is_empty()).then(|| serde_json::to_string(&skills).ok()).flatten(),
        ],
    )?;

    // Replace the call rows wholesale: a re-projection of a shorter list must
    // not leave the tail of the previous one behind.
    conn.execute(
        "DELETE FROM turn_toolcall WHERE row_id = ?1",
        params![row_id],
    )?;
    for (seq, entry) in calls.iter().enumerate() {
        conn.execute(
            "INSERT INTO turn_toolcall (row_id, seq, session_id, turn_id, task_id, \
                                        agent_name, agent_index, kind, description, status, \
                                        tool, action, blocked_reason, summary, error, \
                                        started_at, activity, skill_name, background, cwd, \
                                        mbus, outcome) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, \
                     ?16, ?17, ?18, ?19, ?20, ?21, ?22)",
            params![
                row_id,
                seq as i64,
                stored.session_id,
                stored.turn_id,
                text_field(entry, "task_id"),
                text_field(entry, "agent_name"),
                entry.get("agent_index").and_then(serde_json::Value::as_i64),
                text_field(entry, "kind"),
                text_field(entry, "description"),
                text_field(entry, "status"),
                text_field(entry, "tool"),
                text_field(entry, "action"),
                text_field(entry, "blocked_reason"),
                text_field(entry, "summary"),
                text_field(entry, "error"),
                entry.get("started_at").and_then(serde_json::Value::as_i64),
                text_field(entry, "activity"),
                text_field(entry, "skill_name"),
                i64::from(entry.get("background").and_then(serde_json::Value::as_bool).unwrap_or(false)),
                text_field(entry, "cwd"),
                // The two nested objects stay JSON: their shape belongs to the
                // webview (`ToolCallMbus` / `ToolCallOutcome`), and copying a
                // field list here would silently drop whatever is added next.
                entry
                    .get("mbus")
                    .filter(|value| !value.is_null())
                    .map(serde_json::Value::to_string),
                entry
                    .get("outcome")
                    .filter(|value| !value.is_null())
                    .map(serde_json::Value::to_string),
            ],
        )?;
    }

    // The anchor is written last, on purpose: a projection that crashes halfway
    // must not leave an anchor saying "this row is archived" over sidecars that
    // never landed. Every page read treats "has an anchor" as "the sidecars are
    // there", and `backfill` looks for rows without one — so writing it last
    // makes an interrupted projection self-healing instead of quietly
    // incomplete.
    conn.execute(
        "INSERT INTO turn_message (row_id, session_id, turn_id, role, chars, parts) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
         ON CONFLICT (row_id) DO UPDATE SET \
             session_id = excluded.session_id, turn_id = excluded.turn_id, \
             role = excluded.role, chars = excluded.chars, parts = excluded.parts, \
             archived_at = CURRENT_TIMESTAMP",
        params![
            row_id,
            stored.session_id,
            stored.turn_id,
            stored.role,
            stored.content.chars().count() as i64,
            i64::from(is_parts(&stored.content)),
        ],
    )?;

    Ok(())
}

/// Project every not-yet-archived row of one session.
///
/// Used after a fork, which copies rows with new ids it never projected.
pub(crate) fn project_session(conn: &Connection, session_id: &str) -> rusqlite::Result<usize> {
    let ids: Vec<i64> = {
        let mut stmt = conn.prepare(
            "SELECT h.id FROM history h \
             LEFT JOIN turn_message m ON m.row_id = h.id \
             WHERE h.session_id = ?1 AND m.row_id IS NULL ORDER BY h.id ASC",
        )?;
        let rows = stmt.query_map(params![session_id], |row| row.get::<_, i64>(0))?;
        rows.filter_map(Result::ok).collect()
    };
    let mut projected = 0;
    for id in &ids {
        match project_row(conn, *id) {
            Ok(()) => projected += 1,
            // An archive that cannot be written is not the fork's problem: the
            // rows are copied and kept, their anchors stay missing, and the next
            // backfill projects them (see [`archive_unusable`]).
            Err(err) if archive_unusable(&err) => return Ok(projected),
            Err(err) => return Err(err),
        }
    }
    Ok(projected)
}

/// Is the archive unable to answer on this database?
///
/// Two cases, one answer, because no caller can act on the difference: `history`
/// is the record and the four tables are a cache over it.
///
/// * The tables are not there at all — a read-only file opened elsewhere, a
///   fixture built by hand, a file an older build wrote.
/// * They are there and cannot be read or written: a damaged page
///   (`SQLITE_CORRUPT`), a file that is no longer a database, a storage error.
///
/// The second case used to be a hard error on both paths, and that turned a
/// little damage into a whole-app failure: nine damaged pages holding nothing
/// but the four archive tables made every transcript page unreadable and every
/// turn unsavable, with all 117 `history` rows intact. Falling back costs a
/// slower read and an unprojected row (the backfill retries it, the anchor is
/// written last so nothing claims to be archived); refusing costs the whole
/// transcript, and it is the one thing this module is built not to do.
pub(crate) fn archive_unusable(err: &rusqlite::Error) -> bool {
    if err.to_string().contains("no such table") {
        return true;
    }
    matches!(
        err,
        rusqlite::Error::SqliteFailure(inner, _)
            if matches!(
                inner.code,
                rusqlite::ErrorCode::DatabaseCorrupt
                    | rusqlite::ErrorCode::NotADatabase
                    | rusqlite::ErrorCode::SystemIoFailure
            )
    )
}

/// Delete from all four tables with the same `WHERE`, stopping quietly when the
/// archive simply is not there.
fn delete_from_tables(
    conn: &Connection,
    clause: &str,
    args: &[&dyn rusqlite::ToSql],
) -> rusqlite::Result<usize> {
    let mut removed = 0;
    for table in ["turn_message", "turn_reasoning", "turn_toolcall", "turn_context"] {
        match conn.execute(&format!("DELETE FROM {table} WHERE {clause}"), args) {
            Ok(count) => removed += count,
            Err(err) if archive_unusable(&err) => return Ok(removed),
            Err(err) => return Err(err),
        }
    }
    Ok(removed)
}

/// Drop the archive of one row. Silent when there is none.
pub(crate) fn forget_row(conn: &Connection, row_id: i64) -> rusqlite::Result<usize> {
    delete_from_tables(conn, "row_id = ?1", params![row_id])
}

/// Drop the archive of every row of a session stored after `after_row_id`.
pub(crate) fn forget_rows_after(
    conn: &Connection,
    session_id: &str,
    after_row_id: i64,
) -> rusqlite::Result<usize> {
    delete_from_tables(
        conn,
        "session_id = ?1 AND row_id > ?2",
        params![session_id, after_row_id],
    )
}

/// Drop everything the archive holds for a session.
pub(crate) fn forget_session(conn: &Connection, session_id: &str) -> rusqlite::Result<usize> {
    delete_from_tables(conn, "session_id = ?1", params![session_id])
}

/// Drop archive rows whose `history` row is gone.
///
/// The archive has no foreign key (a conversation is a group key, not a parent
/// row), so a row removed by a path that predates this module — or by an older
/// build sharing the file — leaves its projection behind. The maintenance pass
/// sweeps those; returns how many anchor rows went with them.
pub(crate) fn prune_orphans(conn: &Connection) -> rusqlite::Result<usize> {
    let mut removed = 0;
    for table in ["turn_message", "turn_reasoning", "turn_toolcall", "turn_context"] {
        match conn.execute(
            &format!(
                "DELETE FROM {table} WHERE NOT EXISTS \
                 (SELECT 1 FROM history h WHERE h.id = {table}.row_id)"
            ),
            [],
        ) {
            Ok(count) => removed += count,
            Err(err) if archive_unusable(&err) => return Ok(removed),
            Err(err) => return Err(err),
        }
    }
    Ok(removed)
}

/// Rows of `history` with no archive row yet.
pub(crate) fn missing_rows(conn: &Connection, limit: usize) -> rusqlite::Result<Vec<i64>> {
    let mut stmt = conn.prepare(
        "SELECT h.id FROM history h \
         LEFT JOIN turn_message m ON m.row_id = h.id \
         WHERE m.row_id IS NULL ORDER BY h.id ASC LIMIT ?1",
    )?;
    let rows = stmt.query_map(params![limit as i64], |row| row.get::<_, i64>(0))?;
    Ok(rows.filter_map(Result::ok).collect())
}

/// How many stored rows still wait for their projection.
pub(crate) fn pending_rows(conn: &Connection) -> rusqlite::Result<i64> {
    conn.query_row(
        "SELECT COUNT(*) FROM history h \
         LEFT JOIN turn_message m ON m.row_id = h.id WHERE m.row_id IS NULL",
        [],
        |row| row.get(0),
    )
}

/// Project one batch of not-yet-archived rows. Returns how many it wrote.
///
/// Idempotent: a row is projected only while its anchor is missing, so an
/// interrupted pass simply resumes, and a conversation written by this build
/// needs no backfill at all.
pub(crate) fn backfill(conn: &Connection, limit: usize) -> rusqlite::Result<usize> {
    let ids = missing_rows(conn, limit)?;
    let mut projected = 0;
    for id in &ids {
        match project_row(conn, *id) {
            Ok(()) => projected += 1,
            // A damaged archive stops this pass, not the launch: `history` is
            // the record, the rows stay unprojected and every reader falls back
            // to them until a later pass (or a rebuild) can write again.
            Err(err) if archive_unusable(&err) => return Ok(projected),
            Err(err) => return Err(err),
        }
    }
    Ok(projected)
}

/// The full thinking text of one row, inflated from `history`.
///
/// This is what the transcript asks for when the reader opens the card. The
/// archive deliberately does not keep a second copy of it (see the module doc),
/// so the read is the same inflate the page used to pay for every row.
pub(crate) fn read_reasoning(conn: &Connection, row_id: i64) -> rusqlite::Result<Option<String>> {
    let row: Option<(Option<String>, Option<Vec<u8>>)> = conn
        .query_row(
            "SELECT reasoning_content, reasoning_packed FROM history WHERE id = ?1",
            params![row_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(row.and_then(|(head, packed)| unpack_optional(head, packed)))
}

/// Thinking text for several stored rows in one call (`IN` chunks of 400 to
/// stay under SQLite's default 999 bound-parameter limit).
///
/// A transcript page's thinking cards all ask for their trace on mount. One
/// batched read holds `lock_db` once and returns every row's text together, so
/// the window renders them in a single update instead of one wave per row.
/// Rows with no stored thinking text are omitted from the result; callers cache
/// the miss as empty so they do not ask again.
pub(crate) fn read_reasoning_many(
    conn: &Connection,
    row_ids: &[i64],
) -> rusqlite::Result<Vec<(i64, String)>> {
    const CHUNK: usize = 400;
    let mut unique: Vec<i64> = row_ids.to_vec();
    unique.sort_unstable();
    unique.dedup();
    let mut out = Vec::new();
    for chunk in unique.chunks(CHUNK) {
        if chunk.is_empty() {
            continue;
        }
        let placeholders = std::iter::repeat("?")
            .take(chunk.len())
            .collect::<Vec<_>>()
            .join(",");
        let sql = format!(
            "SELECT id, reasoning_content, reasoning_packed FROM history \
             WHERE id IN ({placeholders})"
        );
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query(rusqlite::params_from_iter(chunk.iter()))?;
        while let Some(row) = rows.next()? {
            let id: i64 = row.get(0)?;
            let text = unpack_optional(row.get(1)?, row.get(2)?);
            if let Some(text) = text {
                out.push((id, text));
            }
        }
    }
    Ok(out)
}

/// The full tool-call list of one row, inflated from `history`.
///
/// A page read sends a digest instead (see [`page_digests`]); this is what the
/// transcript asks for the first time the group is opened. It hands back the
/// *stored* string rather than rebuilding it from `turn_toolcall`: the webview
/// parsed it into `ToolCallEntry[]`, and a field a later build adds to an entry
/// has to survive a reload without this module learning about it.
pub(crate) fn read_tool_calls(conn: &Connection, row_id: i64) -> rusqlite::Result<Option<String>> {
    let row: Option<(Option<String>, Option<Vec<u8>>)> = conn
        .query_row(
            "SELECT tool_calls, tool_calls_packed FROM history WHERE id = ?1",
            params![row_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(row.and_then(|(head, packed)| unpack_optional(head, packed)))
}

/// What a transcript page needs to know about one row's tool calls.
///
/// `digest` is one `[status, kind, tool, action]` per call, in call order — the
/// four fields a *closed* tool card reads (counts, the kind strip, and which
/// row is the preview). `last` is the newest call as a full entry: the collapsed
/// card also reports the outcome of the row it is showing (`✓ lines 40–80 ·
/// 0.8s`), and that needs `outcome`, not just its status.
///
/// Measured on this workspace's database: 56 rows hold 1.06 MB of call JSON, one
/// of them 191 calls and 170 KB. The digest of that row is ~7 KB, and the list
/// itself is one open away.
pub(crate) struct CallDigest {
    /// JSON array of `[status, kind, tool, action]`, one per call.
    pub digest: String,
    /// JSON of the last call, in the shape the webview wrote.
    pub last: String,
}

/// One `turn_toolcall` row, read back into the shapes the webview consumes.
struct ToolCallRow {
    status: Option<String>,
    kind: Option<String>,
    tool: Option<String>,
    action: Option<String>,
    task_id: Option<String>,
    agent_name: Option<String>,
    agent_index: Option<i64>,
    description: Option<String>,
    blocked_reason: Option<String>,
    summary: Option<String>,
    error: Option<String>,
    started_at: Option<i64>,
    activity: Option<String>,
    skill_name: Option<String>,
    background: bool,
    cwd: Option<String>,
    mbus: Option<String>,
    outcome: Option<String>,
}

impl ToolCallRow {
    /// The four fields the collapsed card needs, as a tuple.
    fn tuple(&self) -> serde_json::Value {
        let text = |value: &Option<String>| {
            value
                .as_deref()
                .map(|text| serde_json::Value::String(text.to_string()))
                .unwrap_or(serde_json::Value::Null)
        };
        serde_json::Value::Array(vec![
            text(&self.status),
            text(&self.kind),
            text(&self.tool),
            text(&self.action),
        ])
    }

    /// The entry the webview wrote: every field it set, and nothing it did not
    /// (an absent field stays absent rather than becoming `null`).
    fn entry(&self) -> serde_json::Value {
        let mut map = serde_json::Map::new();
        let mut put = |key: &str, value: Option<&str>| {
            if let Some(value) = value {
                map.insert(key.to_string(), serde_json::Value::String(value.to_string()));
            }
        };
        put("task_id", self.task_id.as_deref());
        put("agent_name", self.agent_name.as_deref());
        put("kind", self.kind.as_deref());
        put("description", self.description.as_deref());
        put("status", self.status.as_deref());
        put("tool", self.tool.as_deref());
        put("action", self.action.as_deref());
        put("blocked_reason", self.blocked_reason.as_deref());
        put("summary", self.summary.as_deref());
        put("error", self.error.as_deref());
        put("activity", self.activity.as_deref());
        put("skill_name", self.skill_name.as_deref());
        put("cwd", self.cwd.as_deref());
        if let Some(index) = self.agent_index {
            map.insert("agent_index".to_string(), serde_json::Value::from(index));
        }
        if let Some(started) = self.started_at {
            map.insert("started_at".to_string(), serde_json::Value::from(started));
        }
        if self.background {
            map.insert("background".to_string(), serde_json::Value::Bool(true));
        }
        for (key, raw) in [("mbus", &self.mbus), ("outcome", &self.outcome)] {
            if let Some(value) = raw
                .as_deref()
                .and_then(|text| serde_json::from_str::<serde_json::Value>(text).ok())
            {
                map.insert(key.to_string(), value);
            }
        }
        serde_json::Value::Object(map)
    }
}

/// Read one `turn_toolcall` row. Column order matches [`page_digests`].
fn tool_call_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ToolCallRow> {
    Ok(ToolCallRow {
        status: row.get(0)?,
        kind: row.get(1)?,
        tool: row.get(2)?,
        action: row.get(3)?,
        task_id: row.get(4)?,
        agent_name: row.get(5)?,
        agent_index: row.get(6)?,
        description: row.get(7)?,
        blocked_reason: row.get(8)?,
        summary: row.get(9)?,
        error: row.get(10)?,
        started_at: row.get(11)?,
        activity: row.get(12)?,
        skill_name: row.get(13)?,
        background: row.get::<_, i64>(14)? != 0,
        cwd: row.get(15)?,
        mbus: row.get(16)?,
        outcome: row.get(17)?,
    })
}

/// The digests of every archived row in `[from_id, to_id]`.
///
/// One indexed range read over the page, no history payload touched. Rows with
/// no calls are simply absent, which is how the page tells "no tool calls" from
/// "not archived" (the anchor answers the second question).
pub(crate) fn page_digests(
    conn: &Connection,
    session_id: &str,
    from_id: i64,
    to_id: i64,
) -> rusqlite::Result<std::collections::HashMap<i64, CallDigest>> {
    let mut stmt = conn.prepare(
        "SELECT status, kind, tool, action, task_id, agent_name, agent_index, description, \
                blocked_reason, summary, error, started_at, activity, skill_name, background, \
                cwd, mbus, outcome, row_id \
         FROM turn_toolcall WHERE session_id = ?1 AND row_id >= ?2 AND row_id <= ?3 \
         ORDER BY row_id ASC, seq ASC",
    )?;
    let mut rows = stmt.query(params![session_id, from_id, to_id])?;
    let mut tuples: std::collections::HashMap<i64, Vec<serde_json::Value>> =
        std::collections::HashMap::new();
    let mut last: std::collections::HashMap<i64, serde_json::Value> =
        std::collections::HashMap::new();
    while let Some(row) = rows.next()? {
        let call = tool_call_row(row)?;
        let row_id: i64 = row.get(18)?;
        tuples.entry(row_id).or_default().push(call.tuple());
        // Ordered by `seq`, so the entry written last is the newest one.
        last.insert(row_id, call.entry());
    }
    Ok(tuples
        .into_iter()
        .map(|(row_id, list)| {
            let digest = CallDigest {
                digest: serde_json::Value::Array(list).to_string(),
                last: last
                    .remove(&row_id)
                    .unwrap_or(serde_json::Value::Null)
                    .to_string(),
            };
            (row_id, digest)
        })
        .collect())
}
