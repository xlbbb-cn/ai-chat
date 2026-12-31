//! History rows: attachments, the transcript itself, sessions, meta, summaries and search.

use super::*;

#[derive(Serialize)]
pub struct HistoryRecord {
    pub id: i64,
    pub session_id: String,
    pub role: String,
    pub content: String,
    pub timestamp: String,
    pub tool_calls: Option<String>,
    pub reasoning_content: Option<String>,
    /// JSON-serialized `Attachment[]` for user messages — stores display
    /// metadata (name, kind, mime, data URL) for the files the user
    /// attached, so the chat history can re-render thumbnails/pills
    /// without re-reading the binary content from `content`.
    pub attachments: Option<String>,
    /// JSON-serialized list of the user's mid-turn injections for this
    /// assistant turn (see `TurnInboxItem` in `lib.rs`).
    pub injections: Option<String>,
    /// UI-only failure text for an interrupted assistant turn.
    pub error: Option<String>,
    /// `done` / `error` / `stopped`; `None` means a normal completed turn.
    pub status: Option<String>,
    /// JSON with the turn's duration / token totals / cache hit (see
    /// `TurnUsageMeta` in `src/types.ts`). `None` on legacy rows.
    pub usage_meta: Option<String>,
    /// Size of the row's thinking block, in characters, and the tail window the
    /// collapsed card reads its two peek lines from.
    ///
    /// Filled by the *transcript page* read from `turn_reasoning` instead of
    /// `reasoning_content`, so a page does not inflate ~10 KB of deflated
    /// thinking text per turn to draw a card that is closed (see `db::archive`).
    /// Absent everywhere else: the context read, exports and the plugin bridge
    /// take `reasoning_content` itself, byte for byte, because that is what the
    /// model is sent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning_chars: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning_peek: Option<String>,
    /// One `[status, kind, tool, action]` per tool call, and the newest call as
    /// a full entry — what a *closed* tool group draws (its counts, its kind
    /// strip and the row it previews).
    ///
    /// Filled by the transcript page read from `turn_toolcall` instead of
    /// `tool_calls`, and `tool_calls` itself is left `None` on that path: a page
    /// has no use for the list until the group is opened, and measured on this
    /// workspace's database the stored lists total 1.06 MB over 56 rows (one
    /// row: 191 calls, 170 KB). Opening the group asks
    /// `load_row_tool_calls` for the real thing. Absent everywhere else — the
    /// context read and exports take `tool_calls` byte for byte.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_calls_digest: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_calls_last: Option<String>,
    /// Per-call `[text_at, task_id, duration_ms]` anchors aligned with
    /// `tool_calls_digest`, derived from the stored call list on the blocking
    /// pool. They let the flow place tool rounds at their exact prose offsets
    /// without shipping (or inflating on the main thread) `outcome` payloads.
    /// `None` on full reads, where `tool_calls` itself is present.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_calls_anchors: Option<String>,
}

// ─── Attachment payload store ────────────────────────────────────────────────
//
// A user message that carries an image stores the same base64 twice: once as
// an `image_url` part inside `content` (that is what the model receives) and
// once as `data_url` in `attachments` (that is what the thumbnail renders). A
// 1 MB photo therefore costs ~2.7 MB in one row, and re-attaching the same
// picture in another session copies it again. Measured on a real database: a
// 45 MB transcript whose two base64 columns held 25 MB — the same few pictures,
// twice each, for images the user had on disk all along.
//
// The payloads therefore live in `<db dir>/attachments/<fnv1a>.dataurl`, stored
// *as text* — the exact `data:…;base64,…` string — so a read puts back a
// byte-identical value and the request the model sees is unchanged (no
// re-encoded pixels, no re-serialised JSON: prompt caching keeps working).
// `save_history` externalises on the way in, the two `query_*_session_messages`
// readers inflate on the way out, and `gc_attachments` drops what nothing
// references any more.

/// Scheme that marks a stored payload inside a JSON column.
pub(crate) const ATTACHMENT_SCHEME: &str = "attachment://";

/// Payloads below this length stay inline: a file per 2 KB is more directory
/// entries than saved bytes.
const ATTACHMENT_INLINE_MAX_CHARS: usize = 2048;

const ATTACHMENT_EXT: &str = ".dataurl";

/// Where this database keeps its payload files — next to itself, so a workspace
/// copy or backup carries the images with the rows.
pub(super) fn attachment_store(conn: &Connection) -> Option<std::path::PathBuf> {
    let path = conn.path()?;
    // An in-memory database has no directory to put files in.
    if path.is_empty() {
        return None;
    }
    std::path::Path::new(path)
        .parent()
        .map(|dir| dir.join("attachments"))
}

/// Every `attachment://<name>` a payload references, in order, deduplicated.
pub(super) fn sentinel_names(json: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let mut rest = json;
    while let Some(position) = rest.find(ATTACHMENT_SCHEME) {
        let after = &rest[position + ATTACHMENT_SCHEME.len()..];
        let end = after
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '.'))
            .unwrap_or(after.len());
        if end > 0 && !names.iter().any(|seen| seen == &after[..end]) {
            names.push(after[..end].to_string());
        }
        rest = &after[end..];
    }
    names
}

fn collect_json_strings(value: &serde_json::Value, out: &mut Vec<String>) {
    match value {
        serde_json::Value::String(text) => out.push(text.clone()),
        serde_json::Value::Array(items) => {
            for item in items {
                collect_json_strings(item, out);
            }
        }
        serde_json::Value::Object(map) => {
            for item in map.values() {
                collect_json_strings(item, out);
            }
        }
        _ => {}
    }
}

/// The exact bytes `value` occupies inside a JSON row, quotes included.
///
/// The substitutions below stay textual, and that is the point: a row has to
/// come back byte for byte, because it is message content the provider has
/// already seen. Re-serialising the whole container would reorder its keys and
/// respace it, and the prompt cache is keyed on those exact bytes. What the
/// literal form fixes is the *payload* side: `"…{payload}…"` only matched while
/// the escaped form of a payload equalled its decoded form, so a `data:` URL
/// holding a quote or a backslash silently stayed inline — a row far larger
/// than it should be, with no error anywhere.
pub(super) fn json_literal(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| format!("\"{value}\""))
}

/// Move every image-sized `data:` string of one JSON payload into the store and
/// return the rewritten payload.
///
/// A payload that is not JSON, or whose file cannot be written, comes back
/// untouched: a missing image is worse than a large row. Every other byte of the
/// row survives (see [`json_literal`]).
pub(super) fn externalize_json(store: &std::path::Path, json: &str) -> String {
    if !json.contains("data:") {
        return json.to_string();
    }
    let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else {
        return json.to_string();
    };
    let mut found: Vec<String> = Vec::new();
    collect_json_strings(&value, &mut found);
    let mut out = json.to_string();
    for payload in found {
        if payload.len() <= ATTACHMENT_INLINE_MAX_CHARS || !payload.starts_with("data:") {
            continue;
        }
        let name = format!("{}{ATTACHMENT_EXT}", payload_fingerprint(&payload));
        let path = store.join(&name);
        if !path.exists()
            && (std::fs::create_dir_all(store).is_err() || std::fs::write(&path, &payload).is_err())
        {
            continue;
        }
        out = out.replace(
            &json_literal(&payload),
            &json_literal(&format!("{ATTACHMENT_SCHEME}{name}")),
        );
    }
    out
}

/// Put stored payloads back into one JSON payload, byte for byte.
///
/// A reference whose file is gone stays a reference on purpose:
/// [`crate::llm_client::normalize_content_parts`] turns it into a text part
/// naming it, so a lost image degrades one message instead of failing the
/// session on every later turn.
pub(super) fn restore_json(store: &std::path::Path, json: &str) -> String {
    let names = sentinel_names(json);
    if names.is_empty() {
        return json.to_string();
    }
    let mut out = json.to_string();
    for name in names {
        // A name is a fingerprint, never a path: refuse one that would walk out
        // of the store (a hand-edited row must not read something else).
        if name.contains(['/', '\\', ':']) {
            continue;
        }
        let Ok(payload) = std::fs::read_to_string(store.join(&name)) else {
            continue;
        };
        out = out.replace(
            &json_literal(&format!("{ATTACHMENT_SCHEME}{name}")),
            &json_literal(payload.trim_end()),
        );
    }
    out
}

/// Inflate every stored payload of the rows a reader is about to hand out.
fn restore_records(conn: &Connection, mut rows: Vec<HistoryRecord>) -> Vec<HistoryRecord> {
    let Some(store) = attachment_store(conn) else {
        return rows;
    };
    for row in rows.iter_mut() {
        row.content = restore_json(&store, &row.content);
        if let Some(attachments) = row.attachments.as_deref() {
            row.attachments = Some(restore_json(&store, attachments));
        }
    }
    rows
}

/// Delete stored payloads no row references any more.
///
/// Nothing ties a file to a row (SQLite has no foreign key to the filesystem),
/// so a deleted session, a re-rolled message and a forked-then-deleted branch
/// all leave files behind. A file is referenced when its name appears in some
/// `content` or `attachments` payload; the scan is a `LIKE` over the history
/// table and runs once per launch, off the UI thread.
pub fn gc_attachments(conn: &Connection) -> usize {
    gc_attachments_older_than(conn, ATTACHMENT_GC_MIN_AGE)
}

/// A payload file younger than this is never collected.
///
/// `save_history` writes the payload file *before* inserting the row that
/// references it, and the reference set below comes from a `SELECT` that can
/// land inside that gap — a file judged orphaned here may be one the transcript
/// is about to point at, and deleting it is permanent: `restore_json` skips a
/// payload whose file is gone, so the user loses that image on every later
/// turn. Milliseconds wide within this process, wider across two windows on one
/// workspace; a young file simply waits for the next launch.
const ATTACHMENT_GC_MIN_AGE: std::time::Duration = std::time::Duration::from_secs(600);

/// [`gc_attachments`] with the grace period as an argument, so a test can
/// collect a file it wrote a moment ago.
pub(super) fn gc_attachments_older_than(conn: &Connection, min_age: std::time::Duration) -> usize {
    let Some(store) = attachment_store(conn) else {
        return 0;
    };
    let Ok(entries) = std::fs::read_dir(&store) else {
        return 0;
    };
    let mut referenced: std::collections::HashSet<String> = std::collections::HashSet::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT content, COALESCE(attachments, '') FROM history \
         WHERE content LIKE '%attachment://%' OR COALESCE(attachments, '') LIKE '%attachment://%'",
    ) {
        if let Ok(rows) = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        }) {
            for (content, attachments) in rows.filter_map(Result::ok) {
                referenced.extend(sentinel_names(&content));
                referenced.extend(sentinel_names(&attachments));
            }
        }
    }
    let mut removed = 0;
    let now = std::time::SystemTime::now();
    for entry in entries.filter_map(Result::ok) {
        let name = entry.file_name().to_string_lossy().into_owned();
        if referenced.contains(&name) {
            continue;
        }
        // An unreadable mtime counts as young: keeping a file costs disk,
        // deleting a referenced one costs an image.
        let age = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|modified| now.duration_since(modified).ok());
        match age {
            Some(age) if age >= min_age => {}
            _ => continue,
        }
        if std::fs::remove_file(entry.path()).is_ok() {
            removed += 1;
        }
    }
    removed
}

/// One `history` row, already reduced to the columns it is stored in.
///
/// The fields are `pub(super)` for the tests only: the storage-side entries
/// (`insert_history_row`, `save_history`) are the real constructors.
pub(super) struct HistoryRow<'a> {
    pub(super) session_id: &'a str,
    /// The turn this row belongs to. `None` outside a turn — a user message is
    /// written before its turn id exists — and NULL is distinct in the unique
    /// index, so such a row always appends.
    pub(super) turn_id: Option<&'a str>,
    pub(super) role: &'a str,
    pub(super) content: &'a str,
    pub(super) tool_calls: Option<&'a str>,
    pub(super) tool_calls_packed: Option<&'a [u8]>,
    pub(super) reasoning_content: Option<&'a str>,
    pub(super) reasoning_packed: Option<&'a [u8]>,
    pub(super) attachments: Option<&'a str>,
    pub(super) injections: Option<&'a str>,
    pub(super) error: Option<&'a str>,
    pub(super) status: Option<&'a str>,
    pub(super) usage_meta: Option<&'a str>,
}

/// What an insert does when the turn already has a row of this role.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum TurnConflict {
    /// No turn id: every write appends, exactly as before.
    Append,
    /// The backend's terminal write when the webview may have got there first
    /// with *less*. A turn whose terminal event never reached the UI is settled
    /// there from a partial mirror, and under [`Self::KeepExisting`] that
    /// truncated row then won the conflict for good — the complete text the
    /// backend had was dropped. The longer text is the better account of the
    /// same reply, so this replaces a row only when it strictly extends it;
    /// equal lengths keep the webview's row, which carries the reasoning, tool
    /// rows and usage the UI actually rendered.
    Complete,
    /// The webview's write of a turn: it replaces the backend's provisional row.
    Overwrite,
}

/// Report an archive projection the stored row did not wait for.
///
/// The write path deliberately tolerates a failed projection
/// ([`insert_history_row`] hands the error back instead of failing the turn), so
/// this is the only place a damaged archive becomes visible at all. `history`
/// already holds the row when this runs, and the message says so: "the archive
/// is broken" and "the turn is lost" are the two readings a log reader has to be
/// able to tell apart.
fn report_projection_failure(state: &crate::AppState, row_id: i64, error: Option<rusqlite::Error>) {
    let Some(error) = error else { return };
    crate::util::lock_recover(&state.logger).log(
        "WARN",
        &format!(
            "Turn archive projection failed for history row {row_id} \
             (the row is stored; the launch backfill repairs the archive): {error}"
        ),
    );
}

pub(super) fn insert_history_row(
    db: &Connection,
    row: &HistoryRow<'_>,
    conflict: TurnConflict,
) -> rusqlite::Result<(i64, bool, Option<rusqlite::Error>)> {
    const COLUMNS: &str = "session_id, turn_id, role, content, tool_calls, \
        reasoning_content, attachments, injections, error, status, usage_meta, \
        tool_calls_packed, reasoning_packed";
    // Every upsert writes the same columns; only the rule deciding *whether* it
    // fires differs (see [`TurnConflict`]).
    const UPDATABLE: &str = "content = excluded.content, \
        tool_calls = excluded.tool_calls, \
        tool_calls_packed = excluded.tool_calls_packed, \
        reasoning_content = excluded.reasoning_content, \
        reasoning_packed = excluded.reasoning_packed, \
        attachments = excluded.attachments, \
        injections = excluded.injections, \
        error = excluded.error, \
        status = excluded.status, \
        usage_meta = excluded.usage_meta";
    let upsert = match conflict {
        TurnConflict::Append => String::new(),
        TurnConflict::Overwrite => format!(
            " ON CONFLICT (session_id, turn_id, role) DO UPDATE SET {}",
            UPDATABLE
        ),
        TurnConflict::Complete => format!(
            " ON CONFLICT (session_id, turn_id, role) DO UPDATE SET {} \
             WHERE length(excluded.content) > length(history.content)",
            UPDATABLE
        ),
    };
    db.execute(
        &format!(
            "INSERT INTO history ({COLUMNS}) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13){upsert}"
        ),
        rusqlite::params![
            row.session_id,
            row.turn_id,
            row.role,
            row.content,
            row.tool_calls,
            row.reasoning_content,
            row.attachments,
            row.injections,
            row.error,
            row.status,
            row.usage_meta,
            row.tool_calls_packed,
            row.reasoning_packed,
        ],
    )?;
    // Whether the statement actually wrote: `DO NOTHING` leaves the row it
    // collided with untouched, which is how the backend's safety-net write
    // knows it has nothing new to say.
    let written = db.changes() > 0;
    // An upsert that updated leaves `last_insert_rowid()` pointing at whatever
    // this connection inserted before, so a keyed write reads its id back by
    // key instead — the caller stores that id and later deletes by it.
    let id = if conflict == TurnConflict::Append || row.turn_id.is_none() {
        db.last_insert_rowid()
    } else {
        db.query_row(
            "SELECT id FROM history WHERE session_id = ?1 AND turn_id = ?2 AND role = ?3",
            rusqlite::params![row.session_id, row.turn_id, row.role],
            |row| row.get(0),
        )?
    };
    // The archive is projected from what is now *stored*, never from these
    // arguments: a `Complete` conflict can leave an existing, longer row in
    // place, and projecting the caller's shorter text would describe something
    // the database does not hold.
    //
    // A projection failure must not fail the write (`history` is the record), so
    // it is handed back for the caller to log instead of being returned: an
    // unprojected row costs a card its numbers until the backfill repairs it, a
    // failed write costs the turn. The savepoint is what makes that safe rather
    // than lucky — a statement that fails inside the enclosing transaction can
    // leave the pager in a state that refuses the following `COMMIT`, and
    // rolling the projection back to its own savepoint returns the transaction
    // to the state the row was written in.
    let _ = db.execute_batch("SAVEPOINT turn_archive");
    let projection_error = project_row(db, id).err();
    let _ = db.execute_batch(if projection_error.is_some() {
        "ROLLBACK TO turn_archive; RELEASE turn_archive"
    } else {
        "RELEASE turn_archive"
    });
    Ok((id, written, projection_error))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn save_history(
    session_id: String,
    role: String,
    content: String,
    tool_calls: Option<String>,
    reasoning_content: Option<String>,
    attachments: Option<String>,
    injections: Option<String>,
    error: Option<String>,
    status: Option<String>,
    usage_meta: Option<String>,
    // The turn this row belongs to. Absent for a user message, which is stored
    // before its turn id exists; see `insert_history_row`.
    turn_id: Option<String>,
    state: tauri::State<'_, crate::AppState>,
) -> Result<i64, String> {
    let mut db = lock_db(&state);
    // Images live in the payload store, not in the row (see the section above).
    let (content, attachments) = match attachment_store(&db) {
        Some(store) => (
            externalize_json(&store, &content),
            attachments.map(|json| externalize_json(&store, &json)),
        ),
        None => (content, attachments),
    };
    // A reasoning block or a tool-call list is what makes an assistant row big;
    // deflating them loses nothing (`unpack_optional` puts them back verbatim).
    let (tool_calls, tool_calls_packed) = packed_optional(tool_calls.as_deref());
    let (reasoning_content, reasoning_packed) = packed_optional(reasoning_content.as_deref());
    // A turn-carrying row is the webview's own account of that turn: it wins
    // over the provisional row the backend wrote when the turn ended.
    let conflict = match turn_id.as_deref() {
        Some(_) => TurnConflict::Overwrite,
        None => TurnConflict::Append,
    };
    // The row and its archive land together: a page read that found one without
    // the other would either fall back for the whole page or draw a card with
    // no numbers, and a half-written turn is not worth the explanation.
    let tx = db.transaction().map_err(|e| e.to_string())?;
    let (id, _, projection_error) = insert_history_row(
        &tx,
        &HistoryRow {
            session_id: &session_id,
            turn_id: turn_id.as_deref(),
            role: &role,
            content: &content,
            tool_calls: tool_calls.as_deref(),
            tool_calls_packed: tool_calls_packed.as_deref(),
            reasoning_content: reasoning_content.as_deref(),
            reasoning_packed: reasoning_packed.as_deref(),
            attachments: attachments.as_deref(),
            injections: injections.as_deref(),
            error: error.as_deref(),
            status: status.as_deref(),
            usage_meta: usage_meta.as_deref(),
        },
        conflict,
    )
    .map_err(|e| e.to_string())?;
    report_projection_failure(&state, id, projection_error);
    tx.commit().map_err(|e| e.to_string())?;
    Ok(id)
}

/// Persist the terminal assistant row of a turn the backend itself ran.
///
/// The webview was the only writer of a transcript: a turn streamed its answer
/// and the frontend stored it once the terminal event arrived. Everything
/// between the last token and that write was therefore unrecoverable — a
/// reload, a crash or the process being killed in that window lost the whole
/// turn, with nothing on disk to say it had ever happened.
///
/// This writes the turn's row where the turn ends, from what the turn itself
/// accumulated ([`crate::turn::LlmTurn::snapshot`]), keyed by the `turn_id` the
/// webview minted and echoes on every event. The webview's own write of the
/// same turn then overwrites it with the exact row it renders, so a live turn
/// still stores what the UI shows and a dead one keeps what the backend saw.
///
/// `Ok(None)` means there was nothing worth keeping — a turn that produced
/// neither text nor a tool call. `Ok(Some(false))` means the turn already had a
/// row that says at least as much (the webview got there first, or this runs
/// twice on the same turn), which is the normal outcome on a healthy turn.
/// `Ok(Some(true))` on a turn that already had a row means it replaced a
/// *truncated* one: the webview settled that turn from a partial mirror because
/// its terminal event never arrived, and this is the complete text.
#[allow(clippy::too_many_arguments)]
pub(crate) fn save_turn_transcript(
    state: &crate::AppState,
    session_id: &str,
    turn_id: &str,
    content: &str,
    tool_calls: Option<&str>,
    reasoning_content: Option<&str>,
    injections: Option<&str>,
    status: Option<&str>,
    usage_meta: Option<&str>,
) -> Result<Option<bool>, String> {
    if content.trim().is_empty() && tool_calls.is_none() {
        return Ok(None);
    }
    let mut db = lock_db(state);
    let (tool_calls, tool_calls_packed) = packed_optional(tool_calls);
    let (reasoning_content, reasoning_packed) = packed_optional(reasoning_content);
    // Row and archive land together, exactly as in `save_history`.
    let tx = db.transaction().map_err(|e| e.to_string())?;
    let (row_id, written, projection_error) = insert_history_row(
        &tx,
        &HistoryRow {
            session_id,
            turn_id: Some(turn_id),
            role: "assistant",
            content,
            tool_calls: tool_calls.as_deref(),
            tool_calls_packed: tool_calls_packed.as_deref(),
            reasoning_content: reasoning_content.as_deref(),
            reasoning_packed: reasoning_packed.as_deref(),
            attachments: None,
            injections,
            error: None,
            status,
            usage_meta,
        },
        // `Complete`, not `KeepExisting`: the webview's row wins when it is the
        // fuller account, but a truncated one must not bury the real reply.
        TurnConflict::Complete,
    )
    .map_err(|e| e.to_string())?;
    report_projection_failure(state, row_id, projection_error);
    tx.commit().map_err(|e| e.to_string())?;
    Ok(Some(written))
}

/// One `+agent` role a conversation carries, as the history sidebar names it:
/// the snapshot's display name and `+token` — never its prompt, the largest
/// thing a snapshot holds and of no use to a list row.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct HistoryRole {
    pub id: String,
    pub name: String,
    pub token: String,
}

/// One row of the history sidebar: everything the session list needs, without
/// the (potentially huge) message bodies. Message content is fetched per
/// session via [`load_session_messages`] when the user opens it.
#[derive(Serialize)]
pub struct HistorySessionSummary {
    pub session_id: String,
    pub message_count: i64,
    /// Timestamp of the session's first message.
    pub created_at: String,
    /// Text of the session's first user message, clamped — used as the
    /// default session title when no custom title is set.
    pub first_user_content: String,
    /// The `+agent` roles the session's first send froze into it, in snapshot
    /// order. Empty when the conversation embeds none.
    pub roles: Vec<HistoryRole>,
}

/// Longest title snippet stored per session. Only ever used to render a
/// truncated one-line label, so the full message body is never needed.
pub(super) const SESSION_TITLE_SNIPPET_CHARS: usize = 512;

/// Escape `%`, `_` and the escape character itself so a keyword is matched
/// literally (a user typing `%` must not turn the search into a wildcard).
pub(crate) fn escape_like(keyword: &str) -> String {
    let mut escaped = String::with_capacity(keyword.len());
    for ch in keyword.chars() {
        if matches!(ch, '\\' | '%' | '_') {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped
}

/// List every session with its message count and title snippet.
///
/// The keyword filter selects whole sessions (never individual rows), so a
/// match inside one message still reports the session's true message count
/// and never cuts a session in half. Passing `None` returns every session —
/// this query has no row cap, which is what keeps older conversations
/// reachable from the sidebar.
pub(crate) fn query_history_sessions(
    conn: &Connection,
    keyword: Option<&str>,
) -> rusqlite::Result<Vec<HistorySessionSummary>> {
    let pattern = keyword
        .map(str::trim)
        .filter(|k| !k.is_empty())
        .map(|k| format!("%{}%", escape_like(k)));

    // The title snippet resolves to plain text even for multimodal rows:
    // their `content` is a JSON array, so the first `text` part is extracted
    // before clamping. `->>` / `json_each` need SQLite's JSON1 (built into
    // the bundled SQLite).
    let mut stmt = conn.prepare(
        "SELECT h.session_id, \
                COUNT(*), \
                COALESCE(MIN(h.timestamp), ''), \
                COALESCE(( \
                    SELECT substr( \
                        CASE WHEN json_valid(u.content) AND json_type(u.content) = 'array' \
                             THEN COALESCE(( \
                                 SELECT je.value ->> 'text' FROM json_each(u.content) je \
                                 WHERE je.value ->> 'type' = 'text' LIMIT 1 \
                             ), '') \
                             ELSE u.content END, 1, ?2) \
                    FROM history u \
                    WHERE u.session_id = h.session_id AND u.role = 'user' \
                    ORDER BY u.id ASC LIMIT 1 \
                ), ''), \
                COALESCE(( \
                    SELECT m.embedded_roles FROM session_meta m \
                    WHERE m.session_id = h.session_id \
                ), '') \
         FROM history h \
         WHERE ?1 IS NULL \
            OR h.session_id LIKE ?1 ESCAPE '\\' \
            OR EXISTS ( \
                   SELECT 1 FROM history m \
                   WHERE m.session_id = h.session_id AND m.content LIKE ?1 ESCAPE '\\' \
               ) \
         GROUP BY h.session_id \
         ORDER BY MAX(h.id) DESC",
    )?;

    let sessions = stmt
        .query_map(
            rusqlite::params![pattern, SESSION_TITLE_SNIPPET_CHARS as i64],
            |row| {
                let roles: String = row.get(4)?;
                Ok(HistorySessionSummary {
                    session_id: row.get(0)?,
                    message_count: row.get(1)?,
                    created_at: row.get(2)?,
                    first_user_content: row.get(3)?,
                    roles: parse_embedded_roles(&roles)
                        .into_iter()
                        .map(|role| HistoryRole {
                            id: role.id,
                            name: role.name,
                            token: role.token,
                        })
                        .collect(),
                })
            },
        )?
        .filter_map(Result::ok)
        .collect();

    Ok(sessions)
}

/// Load every message of one session, oldest first. Crucially this has no
/// row cap: opening a conversation must show it in full.
pub(crate) fn query_session_messages(
    conn: &Connection,
    session_id: &str,
) -> rusqlite::Result<Vec<HistoryRecord>> {
    let mut stmt = conn.prepare(
        "SELECT id, session_id, role, content, COALESCE(timestamp, ''), tool_calls, reasoning_content, attachments, injections, error, status, usage_meta, tool_calls_packed, reasoning_packed \
         FROM history WHERE session_id = ?1 ORDER BY id ASC",
    )?;

    let messages = stmt
        .query_map(rusqlite::params![session_id], history_record_from_row)?
        .filter_map(Result::ok)
        .collect();

    Ok(restore_records(conn, messages))
}

/// Load the most recent `limit` messages of a session, oldest first. Used by
/// the sub-agent main-agent helper, which only needs a bounded transcript and
/// must not read a multi-thousand-message history just to drop it again.
pub(crate) fn query_recent_session_messages(
    conn: &Connection,
    session_id: &str,
    limit: usize,
) -> rusqlite::Result<Vec<HistoryRecord>> {
    let mut stmt = conn.prepare(
        "SELECT id, session_id, role, content, COALESCE(timestamp, ''), tool_calls, reasoning_content, attachments, injections, error, status, usage_meta, tool_calls_packed, reasoning_packed \
         FROM history WHERE session_id = ?1 ORDER BY id DESC LIMIT ?2",
    )?;

    let mut messages: Vec<HistoryRecord> = stmt
        .query_map(
            rusqlite::params![session_id, limit as i64],
            history_record_from_row,
        )?
        .filter_map(Result::ok)
        .collect();
    messages.reverse();
    Ok(restore_records(conn, messages))
}

fn history_record_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<HistoryRecord> {
    Ok(HistoryRecord {
        id: row.get(0)?,
        session_id: row.get(1)?,
        role: row.get(2)?,
        content: row.get(3)?,
        timestamp: row.get(4)?,
        tool_calls: unpack_optional(row.get(5)?, row.get(12)?),
        reasoning_content: unpack_optional(row.get(6)?, row.get(13)?),
        attachments: row.get(7)?,
        injections: row.get(8)?,
        error: row.get(9)?,
        status: row.get(10)?,
        usage_meta: row.get(11)?,
        reasoning_chars: None,
        reasoning_peek: None,
        tool_calls_digest: None,
        tool_calls_last: None,
        tool_calls_anchors: None,
    })
}

/// Lightweight session list for the history sidebar. `keyword` filters by
/// session id, message content or the first user message.
pub(crate) fn list_history_sessions(
    keyword: Option<String>,
    state: tauri::State<'_, crate::AppState>,
) -> Result<Vec<HistorySessionSummary>, String> {
    let db = lock_db(&state);
    query_history_sessions(&db, keyword.as_deref()).map_err(|e| e.to_string())
}

/// One session's display label — the History panel's rule as a single query:
/// the custom title when one is set, otherwise the first user message's text
/// (a multimodal row resolves to its first `text` part), flattened to one
/// line. `None` when the session has neither: a conversation that was never
/// stored has nothing to be called.
///
/// The caller is the macOS menu bar menu, which names the running
/// conversations; it reads at most a few rows per conversation, never a list.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn session_label(conn: &Connection, session_id: &str) -> Option<String> {
    let title = conn
        .query_row(
            "SELECT COALESCE(title, '') FROM session_meta WHERE session_id = ?1",
            rusqlite::params![session_id],
            |row| row.get::<_, String>(0),
        )
        .ok()
        .map(|title| flatten_label(&title))
        .filter(|title| !title.is_empty());
    let raw = match title {
        Some(title) => title,
        None => conn
            .query_row(
                "SELECT substr( \
                     CASE WHEN json_valid(content) AND json_type(content) = 'array' \
                          THEN COALESCE(( \
                              SELECT je.value ->> 'text' FROM json_each(content) je \
                              WHERE je.value ->> 'type' = 'text' LIMIT 1 \
                          ), '') \
                          ELSE content END, 1, 200) \
                 FROM history WHERE session_id = ?1 AND role = 'user' \
                 ORDER BY id ASC LIMIT 1",
                rusqlite::params![session_id],
                |row| row.get::<_, String>(0),
            )
            .ok()?,
    };
    let flat = flatten_label(&raw);
    (!flat.is_empty()).then_some(flat)
}

/// Whitespace-collapse a label to one line (menu rows and tooltips are single
/// line: a pasted multi-line message would otherwise break the row).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn flatten_label(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Load all messages of one session (no truncation).
pub(crate) fn load_session_messages(
    session_id: String,
    state: tauri::State<'_, crate::AppState>,
) -> Result<Vec<HistoryRecord>, String> {
    let db = lock_db(&state);
    query_session_messages(&db, &session_id).map_err(|e| e.to_string())
}

/// Rows one transcript page asks for when the caller does not say.
///
/// A page is a screenful of turns — small enough to mount inside one frame.
/// Reading the whole conversation is what made opening a long one slow: a
/// 200-turn history was ~380k DOM nodes and ~19 s of mounting, and the same
/// rows over the IPC were a fixed cost on every switch.
const SESSION_PAGE_DEFAULT: usize = 12;
const SESSION_PAGE_MAX: usize = 200;

/// One page of a conversation, oldest row first.
#[derive(Serialize)]
pub struct SessionMessagesPage {
    pub messages: Vec<HistoryRecord>,
    /// Whether a row exists above the page — that is what makes the transcript
    /// ask for an earlier turn when the reader scrolls up.
    pub has_more: bool,
}

/// The rows a turn replays: everything up to and including `up_to_row_id`.
///
/// This is the read that replaced the webview handing its whole transcript to
/// `chat_completion` on every turn. `attachments` is deliberately not selected:
/// it repeats every image payload for rendering, no turn reads it, and
/// inflating it would copy a data URL per image per turn for nothing.
pub(crate) fn query_turn_context(
    conn: &Connection,
    session_id: &str,
    up_to_row_id: i64,
) -> rusqlite::Result<Vec<HistoryRecord>> {
    match read_turn_context(conn, session_id, up_to_row_id, true) {
        Ok(rows) => Ok(rows),
        // No archive tables at all (a database this build did not open): the
        // plain read, which is the same answer at the old cost.
        Err(err) if archive_unusable(&err) => {
            read_turn_context(conn, session_id, up_to_row_id, false)
        }
        Err(err) => Err(err),
    }
}

/// One turn's rows, optionally taking the archive's word on which call lists are
/// worth inflating.
fn read_turn_context(
    conn: &Connection,
    session_id: &str,
    up_to_row_id: i64,
    archive: bool,
) -> rusqlite::Result<Vec<HistoryRecord>> {
    // The tool-call column is the one heavy thing this read does not need in
    // full: `build_messages` derives `loaded_skills` from it and uses nothing
    // else (see `display_only_columns_do_not_reach_the_model`). The archive
    // answers *which* rows carry a skill, so only those lists are inflated; a
    // row with no anchor is not projected yet and keeps its own list, which is
    // the guard `m.row_id IS NOT NULL` and makes this read self-correcting.
    //
    // Measured on this workspace's database: 1.06 MB of call JSON over 56 rows,
    // and 14 of them carry a skill. The prompt itself is untouched — a row that
    // has skills hands over the identical string, so `loaded_skills` and every
    // byte that reaches the provider are what they were.
    let sql = if archive {
        "SELECT h.id, h.session_id, h.role, h.content, COALESCE(h.timestamp, ''), \
                CASE WHEN m.row_id IS NOT NULL AND c.loaded_skills IS NULL THEN NULL \
                     ELSE h.tool_calls END, \
                h.reasoning_content, NULL, h.injections, h.error, h.status, h.usage_meta, \
                CASE WHEN m.row_id IS NOT NULL AND c.loaded_skills IS NULL THEN NULL \
                     ELSE h.tool_calls_packed END, \
                h.reasoning_packed \
         FROM history h \
         LEFT JOIN turn_message m ON m.row_id = h.id \
         LEFT JOIN turn_context c ON c.row_id = h.id \
         WHERE h.session_id = ?1 AND h.id <= ?2 ORDER BY h.id ASC"
    } else {
        "SELECT h.id, h.session_id, h.role, h.content, COALESCE(h.timestamp, ''), \
                h.tool_calls, h.reasoning_content, NULL, h.injections, h.error, h.status, \
                h.usage_meta, h.tool_calls_packed, h.reasoning_packed \
         FROM history h WHERE h.session_id = ?1 AND h.id <= ?2 ORDER BY h.id ASC"
    };
    let mut stmt = conn.prepare(sql)?;
    let messages: Vec<HistoryRecord> = stmt
        .query_map(
            rusqlite::params![session_id, up_to_row_id],
            history_record_from_row,
        )?
        .filter_map(Result::ok)
        .collect();
    Ok(restore_records(conn, messages))
}

/// The id of the user row that opens the turn `before_id` belongs to.
fn previous_user_row_id(
    conn: &Connection,
    session_id: &str,
    before_id: i64,
) -> rusqlite::Result<Option<i64>> {
    match conn.query_row(
        "SELECT id FROM history WHERE session_id = ?1 AND id < ?2 AND role = 'user' \
         ORDER BY id DESC LIMIT 1",
        rusqlite::params![session_id, before_id],
        |row| row.get::<_, i64>(0),
    ) {
        Ok(id) => Ok(Some(id)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(err) => Err(err),
    }
}

/// The columns every transcript-page read selects.
///
/// The two reasoning slots are `NULL` unless the caller asked for the full
/// row: a page draws a collapsed thinking card, and inflating the text (or its
/// blob) to do that was most of what a page read cost. The sidecar columns are
/// filled from `turn_reasoning` afterwards (see [`fill_reasoning_sidecars`]).
fn page_columns(full: bool) -> &'static str {
    if full {
        "id, session_id, role, content, COALESCE(timestamp, ''), tool_calls, reasoning_content, attachments, injections, error, status, usage_meta, tool_calls_packed, reasoning_packed"
    } else {
        // Both reasoning slots and both tool-call slots are `NULL`: a page draws
        // a *closed* thinking card and a *closed* tool group, and inflating
        // either payload to do that was most of what a page read cost. The
        // sidecars are filled from the archive afterwards.
        "id, session_id, role, content, COALESCE(timestamp, ''), NULL, NULL, attachments, injections, error, status, usage_meta, NULL, NULL"
    }
}

/// Rows in `[from_id, to_id)`, oldest first.
fn query_rows_between(
    conn: &Connection,
    session_id: &str,
    from_id: i64,
    to_id: i64,
    full: bool,
) -> rusqlite::Result<Vec<HistoryRecord>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {} FROM history WHERE session_id = ?1 AND id >= ?2 AND id < ?3 ORDER BY id ASC",
        page_columns(full)
    ))?;
    let rows: Vec<HistoryRecord> = stmt
        .query_map(
            rusqlite::params![session_id, from_id, to_id],
            history_record_from_row,
        )?
        .filter_map(Result::ok)
        .collect();
    Ok(rows)
}

/// Fill each row's sidecars from `turn_reasoning` and `turn_toolcall`.
///
/// Returns `false` when some row of the page still carries a thinking trace or
/// a call list that the archive has not projected: the caller then re-reads the
/// page the old way instead of handing over a tool group with no calls and a
/// card with no text behind it. That is the whole fallback — a database written
/// by another build, or one whose backfill has not run yet, reads exactly as it
/// did before this module existed.
fn fill_page_sidecars(
    conn: &Connection,
    session_id: &str,
    rows: &mut [HistoryRecord],
) -> rusqlite::Result<bool> {
    let (Some(first), Some(last)) = (rows.first().map(|r| r.id), rows.last().map(|r| r.id)) else {
        return Ok(true);
    };
    {
        let mut stmt = match conn.prepare(
            "SELECT row_id, chars, peek FROM turn_reasoning \
             WHERE session_id = ?1 AND row_id >= ?2 AND row_id <= ?3",
        ) {
            Ok(stmt) => stmt,
            // No archive table at all: a database this build did not open (a
            // read-only file, a fixture). Read the page the old way.
            Err(err) if archive_unusable(&err) => return Ok(false),
            Err(err) => return Err(err),
        };
        let sidecars: Vec<(i64, i64, Option<String>)> = stmt
            .query_map(
                rusqlite::params![session_id, first, last],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )?
            .filter_map(Result::ok)
            .collect();
        for (row_id, chars, peek) in sidecars {
            if let Some(row) = rows.iter_mut().find(|row| row.id == row_id) {
                row.reasoning_chars = Some(chars);
                row.reasoning_peek = peek;
            }
        }
    }
    {
        let digests = match page_digests(conn, session_id, first, last) {
            Ok(digests) => digests,
            Err(err) if archive_unusable(&err) => return Ok(false),
            Err(err) => return Err(err),
        };
        for row in rows.iter_mut() {
            if let Some(call) = digests.get(&row.id) {
                row.tool_calls_digest = Some(call.digest.clone());
                row.tool_calls_last = Some(call.last.clone());
            }
        }
    }
    // A row that carries a payload but has no anchor is the one case the
    // archive cannot answer for. The anchor is enough on its own: `project_row`
    // writes it last, after every sidecar. Either raw column — a head, or a blob
    // that only exists for a value big enough to deflate — is proof there is
    // something to read.
    let pending: i64 = match conn.query_row(
        "SELECT COUNT(*) FROM history h \
         LEFT JOIN turn_message m ON m.row_id = h.id \
         WHERE h.session_id = ?1 AND h.id >= ?2 AND h.id <= ?3 \
           AND m.row_id IS NULL \
           AND (length(trim(COALESCE(h.reasoning_content, ''))) > 0 \
                OR h.reasoning_packed IS NOT NULL \
                OR h.tool_calls IS NOT NULL \
                OR h.tool_calls_packed IS NOT NULL)",
        rusqlite::params![session_id, first, last],
        |row| row.get(0),
    ) {
        Ok(count) => count,
        Err(err) if archive_unusable(&err) => return Ok(false),
        Err(err) => return Err(err),
    };
    if pending != 0 {
        return Ok(false);
    }
    fill_tool_anchors(conn, rows)?;
    Ok(true)
}

/// Add `[text_at, task_id, duration_ms]` per call to each page row's digest.
///
/// The tuple digest only carries what a closed group counts (`status`, `kind`,
/// `tool`, `action`) — not `text_at`, which lives only in the stored call JSON.
/// Without the anchors the webview cannot place a tool round inside the reply
/// until it fetches the whole list (up to ~1 MB of `outcome` text for one row).
/// Running here on the blocking pool inside the page's existing lock costs one
/// deflate + parse per tool-bearing row (~20 KB of anchors sent to the window
/// instead of ~470 KB of full call JSON on open). `None` when the call list and
/// its `turn_toolcall` projection disagree on length: the row then falls back
/// to the legacy leading group, never a wrong anchor.
fn fill_tool_anchors(
    conn: &Connection,
    rows: &mut [HistoryRecord],
) -> rusqlite::Result<()> {
    let mut stmt = conn.prepare(
        "SELECT tool_calls, tool_calls_packed FROM history WHERE id = ?1",
    )?;
    for row in rows.iter_mut() {
        let Some(digest_raw) = row.tool_calls_digest.as_deref() else {
            continue;
        };
        let Ok(digest) = serde_json::from_str::<serde_json::Value>(digest_raw) else {
            continue;
        };
        let Some(tuples) = digest.as_array() else {
            continue;
        };
        let Ok((head, packed)) = stmt.query_row(rusqlite::params![row.id], |r| {
            Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<Vec<u8>>>(1)?))
        }) else {
            continue;
        };
        let Some(raw) = unpack_optional(head, packed) else {
            continue;
        };
        let Ok(calls) = serde_json::from_str::<Vec<serde_json::Value>>(&raw) else {
            continue;
        };
        if calls.len() != tuples.len() {
            continue;
        }
        let anchors: Vec<serde_json::Value> = calls
            .iter()
            .map(|call| {
                let number = |value: Option<&serde_json::Value>| -> serde_json::Value {
                    value
                        .filter(|v| v.is_number())
                        .cloned()
                        .unwrap_or(serde_json::Value::Null)
                };
                let task_id = call
                    .get("task_id")
                    .filter(|v| v.is_string())
                    .cloned()
                    .unwrap_or(serde_json::Value::Null);
                let duration = number(call.get("outcome").and_then(|o| o.get("duration_ms")));
                serde_json::Value::Array(vec![
                    number(call.get("text_at")),
                    task_id,
                    duration,
                ])
            })
            .collect();
        row.tool_calls_anchors =
            Some(serde_json::Value::Array(anchors).to_string());
    }
    Ok(())
}

/// One page of a session's transcript, oldest first.
///
/// `before_id` is the oldest row the caller already holds; `None` reads the
/// newest page. A page never opens in the middle of a turn: if its oldest row
/// is an assistant row, the question that turn belongs to is pulled in with it,
/// so the reader never sees an answer to a question that is above the window.
/// (A turn is normally two rows, so this widens a page by one at most — a turn
/// that wrote dozens of rows widens it by those, which is the point.)
pub(crate) fn query_session_messages_page(
    conn: &Connection,
    session_id: &str,
    before_id: Option<i64>,
    limit: usize,
) -> rusqlite::Result<SessionMessagesPage> {
    // Fast path: bodies and metadata only, thinking as a sidecar. When the page
    // holds a row the archive has not projected yet, the old full read answers
    // instead — never a page with half its cards empty.
    let (page, complete) = read_session_messages_page(conn, session_id, before_id, limit, false)?;
    if complete {
        return Ok(page);
    }
    read_session_messages_page(conn, session_id, before_id, limit, true).map(|(page, _)| page)
}

fn read_session_messages_page(
    conn: &Connection,
    session_id: &str,
    before_id: Option<i64>,
    limit: usize,
    full: bool,
) -> rusqlite::Result<(SessionMessagesPage, bool)> {
    let limit = limit.clamp(1, SESSION_PAGE_MAX);
    let mut stmt = conn.prepare(
        &format!(
            "SELECT {} FROM history WHERE session_id = ?1 AND (?2 IS NULL OR id < ?2) \
             ORDER BY id DESC LIMIT ?3",
            page_columns(full)
        ),
    )?;
    let newest_first: Vec<HistoryRecord> = stmt
        .query_map(
            rusqlite::params![session_id, before_id, limit as i64],
            history_record_from_row,
        )?
        .filter_map(Result::ok)
        .collect();
    drop(stmt);

    let mut page: Vec<HistoryRecord> = newest_first.into_iter().rev().collect();
    if let Some((oldest_id, role)) = page.first().map(|row| (row.id, row.role.clone())) {
        if role != "user" {
            if let Some(turn_start) = previous_user_row_id(conn, session_id, oldest_id)? {
                let mut head = query_rows_between(conn, session_id, turn_start, oldest_id, full)?;
                head.append(&mut page);
                page = head;
            }
        }
    }

    let has_more = match page.first() {
        Some(first) => {
            conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM history WHERE session_id = ?1 AND id < ?2)",
                rusqlite::params![session_id, first.id],
                |row| row.get::<_, i64>(0),
            )? != 0
        }
        None => false,
    };
    // The fast read fills each row's sidecars and reports whether it could
    // answer for every row; the full read always can.
    let complete = if full {
        true
    } else {
        fill_page_sidecars(conn, session_id, &mut page)?
    };
    Ok((
        SessionMessagesPage {
            messages: restore_records(conn, page),
            has_more,
        },
        complete,
    ))
}

/// One page of a conversation — what the chat view mounts (see
/// [`query_session_messages_page`]); `load_session_messages` stays the
/// "everything" read for exports and the plugin bridge.
pub(crate) fn load_session_messages_page(
    session_id: String,
    before_id: Option<i64>,
    limit: Option<usize>,
    state: tauri::State<'_, crate::AppState>,
) -> Result<SessionMessagesPage, String> {
    let db = lock_db(&state);
    query_session_messages_page(
        &db,
        &session_id,
        before_id,
        limit.unwrap_or(SESSION_PAGE_DEFAULT),
    )
    .map_err(|e| e.to_string())
}

/// Rows removed from each session-scoped table by [`purge_session_rows`].
#[derive(Debug, Default, Serialize)]
pub struct PurgeCounts {
    pub history: usize,
    pub summaries: usize,
    pub meta: usize,
    pub requests: usize,
    pub interactions: usize,
    pub missions: usize,
    pub tasks: usize,
    pub bus_messages: usize,
}

impl PurgeCounts {
    /// Monitor log rows (`api_requests` + `interaction_log`) removed.
    pub fn log_rows(&self) -> usize {
        self.requests + self.interactions
    }
}

/// Delete every row one session owns, in a single transaction.
///
/// A session is not only its transcript: the summary, the title/favorite/meta
/// row, the two Monitor log tables and the orchestration records all carry
/// `session_id`. There are no foreign keys and every writer prunes by age only,
/// so rows left behind are unreachable from the UI (the Monitor queries by the
/// *current* session) while still holding their disk space until the retention
/// window expires. Deleting the conversation therefore deletes all of it.
///
/// `agent_tasks` hang off `agent_missions` (no FK), so they go first; the
/// transaction keeps a failure from leaving a half-deleted session behind.
pub fn purge_session_rows(db: &mut Connection, session_id: &str) -> Result<PurgeCounts, String> {
    let tx = db.transaction().map_err(|e| e.to_string())?;
    let mut counts = PurgeCounts::default();

    counts.tasks = tx
        .execute(
            "DELETE FROM agent_tasks WHERE mission_id IN \
             (SELECT mission_id FROM agent_missions WHERE session_id = ?1)",
            rusqlite::params![session_id],
        )
        .map_err(|e| e.to_string())?;
    counts.missions = tx
        .execute(
            "DELETE FROM agent_missions WHERE session_id = ?1",
            rusqlite::params![session_id],
        )
        .map_err(|e| e.to_string())?;
    counts.bus_messages = tx
        .execute(
            "DELETE FROM agent_bus_messages WHERE session_id = ?1",
            rusqlite::params![session_id],
        )
        .map_err(|e| e.to_string())?;
    counts.history = tx
        .execute(
            "DELETE FROM history WHERE session_id = ?1",
            rusqlite::params![session_id],
        )
        .map_err(|e| e.to_string())?;
    // The archive is not part of `history` and has no foreign key to it, so a
    // deleted conversation deletes its projection here in the same transaction.
    forget_session(&tx, session_id).map_err(|e| e.to_string())?;
    counts.summaries = tx
        .execute(
            "DELETE FROM session_summaries WHERE session_id = ?1",
            rusqlite::params![session_id],
        )
        .map_err(|e| e.to_string())?;
    // Also drop the session's title/favorite/archived meta row.
    counts.meta = tx
        .execute(
            "DELETE FROM session_meta WHERE session_id = ?1",
            rusqlite::params![session_id],
        )
        .map_err(|e| e.to_string())?;
    counts.requests = tx
        .execute(
            "DELETE FROM api_requests WHERE session_id = ?1",
            rusqlite::params![session_id],
        )
        .map_err(|e| e.to_string())?;
    counts.interactions = tx
        .execute(
            "DELETE FROM interaction_log WHERE session_id = ?1",
            rusqlite::params![session_id],
        )
        .map_err(|e| e.to_string())?;

    tx.commit().map_err(|e| e.to_string())?;
    // The remembered prompt tails of this session now point at rows that no
    // longer exist. Keep them and the next round chains onto a deleted row,
    // which a reader silently degrades to showing only the fragment.
    forget_prompt_tails();
    Ok(counts)
}

/// `after_rows_deleted` runs once the rows are gone and before the session's
/// directories are touched. It is the seam through which the caller cancels
/// the session's pending timers (`ipc::history::delete_history`): the data
/// layer must not reach into the tools layer, but the cancellation has to sit
/// between the two halves of this delete.
pub(crate) fn delete_history(
    session_id: String,
    app: tauri::AppHandle,
    state: tauri::State<'_, crate::AppState>,
    after_rows_deleted: impl FnOnce(&str),
) -> Result<(), String> {
    // A running turn still writes this session's rows (and owns its exchange
    // batches); deleting underneath it would race the persistence and pull the
    // ground out from under its tools.
    if state.turns.is_active(&session_id) {
        return Err(
            "This conversation is still running. Stop it (or wait for it to finish) before deleting it."
                .to_string(),
        );
    }
    let counts = {
        let mut db = lock_db(&state);
        purge_session_rows(&mut db, &session_id)?
    };
    crate::util::lock_recover(&state.logger).log(
        "INFO",
        &format!(
            "Deleted session '{session_id}': {} history row(s), {} summary/meta row(s), {} log row(s), {} mission/bus/task row(s)",
            counts.history,
            counts.summaries + counts.meta,
            counts.log_rows(),
            counts.missions + counts.bus_messages + counts.tasks
        ),
    );

    // Workspace state owned by the session goes with it: the sub-agent exchange
    // batches it produced (`<ws>/.data/tmp/agents/<session-id>/`), the todo
    // lists are the plan it wrote (`<ws>/.data/todos/<session-id>/`) and the
    // plan-mode scratch scripts it ran (`<ws>/.data/tmp/plan/<session-id>/`).
    // All are plain directories, so a failure is logged and never blocks
    // deleting the conversation.
    let workspace_dir = crate::util::lock_recover(&state.workspace_dir).clone();
    for (label, dir) in [
        (
            "sub-agent exchange",
            crate::workspace::session_exchange_root(&workspace_dir, &session_id),
        ),
        (
            "todo lists",
            crate::workspace::session_todos_root(&workspace_dir, &session_id),
        ),
        (
            "plan scripts",
            crate::workspace::session_plan_scripts_root(&workspace_dir, &session_id),
        ),
    ] {
        // An invalid session id never created a directory, and its rows are
        // already gone, so there is nothing left to report.
        let Ok(dir) = dir else { continue };
        if let Err(err) = std::fs::remove_dir_all(&dir) {
            if err.kind() != std::io::ErrorKind::NotFound {
                crate::util::lock_recover(&state.logger).log(
                    "WARN",
                    &format!(
                        "Could not delete session {label} '{}': {err}",
                        dir.display()
                    ),
                );
            }
        }
    }

    // See `after_rows_deleted`: the caller's side effects that must not run
    // before the rows are gone (today, cancelling the session's timers).
    after_rows_deleted(&session_id);

    // Optional (Settings → Debug, off by default): give the rows just deleted
    // back to the filesystem. Deleting rows only moves pages to the free list,
    // so without this the file keeps its size until the next "Compact DB".
    // `compact_logs_at` opens its own connection and rewrites on a blocking
    // thread, so this command returns at once and the chat keeps working.
    if crate::util::lock_recover(&state.config).vacuum_after_session_delete {
        let reclaimable = reclaimable_bytes(&lock_db(&state));
        if reclaimable < MIN_AUTO_VACUUM_BYTES {
            crate::util::lock_recover(&state.logger).log(
                "INFO",
                &format!("Skipped the post-delete compaction: only {reclaimable} bytes are free"),
            );
        } else {
            let path = state.db_path();
            let (days, cap_kb, payload_days) = {
                let config = crate::util::lock_recover(&state.config);
                (
                    config.log_retention_days as i64,
                    config.log_payload_max_kb,
                    config.log_payload_retention_days as i64,
                )
            };
            let handle = app.clone();
            let _ = tauri::async_runtime::spawn_blocking(move || {
                let state = handle.state::<crate::AppState>();
                // The deleted session's own turn was refused above, but this
                // rewrite locks the whole file: another conversation that is
                // still streaming would lose its one and only transcript write
                // to it, because the webview persists a turn after it ends.
                // Skipping costs the free pages until a later compaction;
                // running would cost a turn.
                if state.turns.any() {
                    crate::util::lock_recover(&state.logger).log(
                        "INFO",
                        "Skipped the post-delete compaction: a conversation is running",
                    );
                    return;
                }
                match compact_logs_at(&path, days, cap_kb, payload_days) {
                    Ok(result) => crate::util::lock_recover(&state.logger).log(
                        "INFO",
                        &format!(
                            "Compacted after deleting a session: {} → {} bytes",
                            result.bytes_before, result.bytes_after
                        ),
                    ),
                    Err(err) => crate::util::lock_recover(&state.logger)
                        .log("WARN", &format!("Post-delete compaction failed: {err}")),
                }
            });
        }
    }
    Ok(())
}

/// Delete a single message by its database id.
///
/// The id names no session, so the row is read first. That makes the delete
/// reachable only inside the conversation it belongs to (a stray id cannot
/// reach another one), and lets it be refused while that conversation is still
/// answering: a running turn writes its own row when it ends, so dropping a
/// message underneath it leaves the stored transcript disagreeing with what the
/// model was actually sent.
pub(crate) fn delete_message(
    message_id: i64,
    state: tauri::State<'_, crate::AppState>,
) -> Result<(), String> {
    let db = lock_db(&state);
    let session_id: Option<String> = db
        .query_row(
            "SELECT session_id FROM history WHERE id = ?1",
            rusqlite::params![message_id],
            |row| row.get(0),
        )
        .ok()
        .flatten();
    if session_id
        .as_deref()
        .is_some_and(|session| state.turns.streaming(session))
    {
        return Err(
            "This conversation is still answering. Stop it before deleting one of its messages."
                .to_string(),
        );
    }
    // Scoped by the session just read: a row that moved in the meantime is then
    // simply not found, rather than deleted out of another conversation.
    match &session_id {
        Some(session) => db
            .execute(
                "DELETE FROM history WHERE id = ?1 AND session_id = ?2",
                rusqlite::params![message_id, session],
            )
            .map_err(|e| e.to_string())?,
        None => db
            .execute(
                "DELETE FROM history WHERE id = ?1",
                rusqlite::params![message_id],
            )
            .map_err(|e| e.to_string())?,
    };
    // The archive of a deleted row would otherwise outlive it (no foreign key
    // ties the two), and a stale anchor is worse than none: the page would draw
    // a card for a message that is gone.
    forget_row(&db, message_id).map_err(|e| e.to_string())?;
    Ok(())
}

/// Delete every message a session stored after `after_message_id`.
///
/// Retrying a failed turn removes what the failed attempt produced, and the
/// transcript alone is not enough: the partial assistant row is persisted too,
/// so a reload would bring it back. The cutoff is scoped to one session, and
/// rows before it (the user message being retried) stay untouched.
pub(crate) fn delete_history_after(
    db: &Connection,
    session_id: &str,
    after_message_id: i64,
) -> Result<usize, String> {
    forget_rows_after(db, session_id, after_message_id).map_err(|e| e.to_string())?;
    db.execute(
        "DELETE FROM history WHERE session_id = ?1 AND id > ?2",
        rusqlite::params![session_id, after_message_id],
    )
    .map_err(|e| e.to_string())
}

/// Backend of `deleteMessagesAfter` — see [`delete_history_after`].
pub(crate) fn delete_messages_after(
    session_id: String,
    after_message_id: i64,
    state: tauri::State<'_, crate::AppState>,
) -> Result<usize, String> {
    // A retry rolls the transcript back to before the attempt that produced it,
    // so the attempt has to be over: while tokens are still arriving the turn
    // writes its own row when it ends and the rows deleted here come straight
    // back. Retrying a turn that has announced its end stays allowed — that is
    // the normal case, and its row is already on disk.
    if state.turns.streaming(&session_id) {
        return Err("This conversation is still answering. Stop it before retrying.".to_string());
    }
    let db = lock_db(&state);
    delete_history_after(&db, &session_id, after_message_id)
}

/// Fork a session: copy all messages up to and including `up_to_message_id`
/// from `source_session_id` into a new session `new_session_id`.
/// Returns the number of messages copied.
///
/// Refused while the source is still answering (the copy would be of a
/// transcript that is about to grow) and into a session that already has rows
/// (a retried invoke would otherwise double the whole conversation). The copy
/// is one transaction, so a failure halfway leaves no half-fork behind — the
/// same rule [`purge_session_rows`] follows.
pub(crate) fn fork_session(
    source_session_id: String,
    new_session_id: String,
    up_to_message_id: i64,
    state: tauri::State<'_, crate::AppState>,
) -> Result<i64, String> {
    if state.turns.streaming(&source_session_id) {
        return Err(
            "This conversation is still answering. Wait for it to finish before forking it."
                .to_string(),
        );
    }
    let mut db = lock_db(&state);
    let already_there: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM history WHERE session_id = ?1",
            rusqlite::params![new_session_id],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    if already_there > 0 {
        return Err(format!(
            "The target conversation already holds {already_there} message(s); a fork only copies into an empty one."
        ));
    }

    let tx = db.transaction().map_err(|e| e.to_string())?;

    // Find the position (id) of the cutoff message in the source session
    let cutoff_id: i64 = tx
        .query_row(
            "SELECT id FROM history WHERE id = ?1 AND session_id = ?2",
            rusqlite::params![up_to_message_id, source_session_id],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;

    // Copy all messages from the source session up to and including the cutoff.
    // The deflated columns travel with the row: a fork that copied only the
    // readable head would lose the text behind it.
    let mut stmt = tx
        .prepare(
            "SELECT role, content, tool_calls, reasoning_content, attachments, injections, error, status, usage_meta, tool_calls_packed, reasoning_packed FROM history \
             WHERE session_id = ?1 AND id <= ?2 ORDER BY id ASC",
        )
        .map_err(|e| e.to_string())?;

    let messages: Vec<(
        String,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<Vec<u8>>,
        Option<Vec<u8>>,
    )> = stmt
        .query_map(rusqlite::params![source_session_id, cutoff_id], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
                row.get(7)?,
                row.get(8)?,
                row.get(9)?,
                row.get(10)?,
            ))
        })
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .collect();
    // The read statement borrows the transaction that `commit` below consumes,
    // so it has to go first — the rows are all collected by now.
    drop(stmt);

    let count = messages.len() as i64;
    for (
        role,
        content,
        tool_calls,
        reasoning_content,
        attachments,
        injections,
        error,
        status,
        usage_meta,
        tool_calls_packed,
        reasoning_packed,
    ) in messages
    {
        tx.execute(
            "INSERT INTO history (session_id, role, content, tool_calls, reasoning_content, attachments, injections, error, status, usage_meta, tool_calls_packed, reasoning_packed) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            rusqlite::params![new_session_id, role, content, tool_calls, reasoning_content, attachments, injections, error, status, usage_meta, tool_calls_packed, reasoning_packed],
        )
        .map_err(|e| e.to_string())?;
    }

    // A fork is a copy of the conversation, so it inherits the roles embedded
    // at its first send and keeps answering in the same voice.
    copy_embedded_roles(&tx, &source_session_id, &new_session_id)?;
    // Same for the composer `#` sub-workspace: the branch keeps working in the
    // folder the conversation was pinned to.
    copy_sub_workspace(&tx, &source_session_id, &new_session_id)?;
    // Same for the pinned model: the fork continues the transcript, so it
    // continues on the model that transcript was built for — otherwise its next
    // turn looks like a mid-session switch and pays a cold re-prefill.
    copy_session_model(&tx, &source_session_id, &new_session_id)?;
    // … and for plan mode: the branch continues the same planning
    // conversation (the plan file is copied below, after the commit).
    copy_plan_mode(&tx, &source_session_id, &new_session_id)?;
    // … and for research mode: the branch continues the same research
    // conversation (the report file is copied below, after the commit).
    copy_research_mode(&tx, &source_session_id, &new_session_id)?;
    // The copied rows carry new ids and therefore no projection; their archive
    // is built here so the fork's first page read does not fall back to the
    // full read for every row.
    project_session(&tx, &new_session_id).map_err(|e| e.to_string())?;

    // The whole copy lands or none of it does; see the function doc.
    tx.commit().map_err(|e| e.to_string())?;
    // The plan file lives in the workspace, not the database: copy it outside
    // the transaction, and after releasing the database lock so the two
    // mutexes are never held in both orders.
    drop(db);
    let workspace = crate::util::lock_recover(&state.workspace_dir).clone();
    crate::plan::copy_plan(&workspace, &source_session_id, &new_session_id);
    crate::research::copy_research(&workspace, &source_session_id, &new_session_id);
    Ok(count)
}

// ─── Session Meta (title / favorite / archived) ─────────────────────────────

#[derive(Serialize)]
pub struct SessionMeta {
    pub session_id: String,
    pub title: Option<String>,
    pub favorite: bool,
    pub archived: bool,
    /// The session's frozen `#` sub-workspace (workspace-relative, `""` when the
    /// conversation uses the whole workspace).
    pub sub_workspace: String,
}

/// One sub-agent role embedded into a chat session with `+agent`.
///
/// This is a **snapshot** taken when the session's first message is sent, not a
/// live reference: editing or enabling/disabling the agent definition later
/// must never change a conversation that already started, and a deleted agent
/// must not break an existing session. `prompt` is the agent's `system_prompt`
/// at snapshot time.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct EmbeddedRole {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// The `+token` the composer inserted for this role. Recorded so the
    /// transcript can hide the token in the user bubble and still name the role
    /// in the reply's context strip; empty for a snapshot taken before the
    /// field existed.
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub prompt: String,
}

/// Parse a `session_meta.embedded_roles` column value.
///
/// An empty column (the lazy `ALTER TABLE` default) and malformed JSON both
/// read as "no roles": a broken snapshot must never fail a chat turn or the
/// history list.
pub(crate) fn parse_embedded_roles(raw: &str) -> Vec<EmbeddedRole> {
    if raw.trim().is_empty() {
        return Vec::new();
    }
    serde_json::from_str::<Vec<EmbeddedRole>>(raw).unwrap_or_default()
}

/// Read the embedded-role snapshot of a session.
///
/// A missing meta row, an empty column (the lazy `ALTER TABLE` default) and
/// malformed JSON all read as "no roles": a broken snapshot must never fail a
/// chat turn.
pub fn get_embedded_roles(db: &Connection, session_id: &str) -> Vec<EmbeddedRole> {
    let raw: Option<String> = db
        .query_row(
            "SELECT embedded_roles FROM session_meta WHERE session_id = ?1",
            rusqlite::params![session_id],
            |row| row.get(0),
        )
        .ok();
    raw.map(|s| parse_embedded_roles(&s)).unwrap_or_default()
}

/// Replace the embedded-role snapshot of a session, creating its meta row when
/// needed. Title/favorite/archived are left untouched.
pub fn set_embedded_roles(
    db: &Connection,
    session_id: &str,
    roles: &[EmbeddedRole],
) -> Result<(), String> {
    let json = serde_json::to_string(roles).map_err(|e| e.to_string())?;
    db.execute(
        "INSERT OR IGNORE INTO session_meta (session_id) VALUES (?1)",
        rusqlite::params![session_id],
    )
    .map_err(|e| e.to_string())?;
    db.execute(
        "UPDATE session_meta SET embedded_roles = ?2 WHERE session_id = ?1",
        rusqlite::params![session_id, json],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Copy the role snapshot when a session is forked, so a branch keeps the roles
/// that shaped its transcript.
pub fn copy_embedded_roles(db: &Connection, from: &str, to: &str) -> Result<(), String> {
    let roles = get_embedded_roles(db, from);
    if roles.is_empty() {
        return Ok(());
    }
    set_embedded_roles(db, to, &roles)
}

/// The composer `#` sub-workspace this session is confined to, or `None` when
/// the session uses the whole workspace (the column's lazy-ALTER default).
///
/// The value is a workspace-relative folder with `/` separators. It is written
/// once, by the session's first send, and never changes afterwards.
pub fn get_sub_workspace(db: &Connection, session_id: &str) -> Option<String> {
    let raw: Option<String> = db
        .query_row(
            "SELECT sub_workspace FROM session_meta WHERE session_id = ?1",
            rusqlite::params![session_id],
            |row| row.get(0),
        )
        .ok();
    raw.filter(|path| !path.trim().is_empty())
}

/// Freeze a session's sub-workspace, creating its meta row when needed (like
/// `set_embedded_roles`). Title/favorite/archived/roles are left untouched.
pub fn set_sub_workspace(db: &Connection, session_id: &str, path: &str) -> Result<(), String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    db.execute(
        "INSERT OR IGNORE INTO session_meta (session_id) VALUES (?1)",
        rusqlite::params![session_id],
    )
    .map_err(|e| e.to_string())?;
    db.execute(
        "UPDATE session_meta SET sub_workspace = ?2 WHERE session_id = ?1",
        rusqlite::params![session_id, trimmed],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Carry the sub-workspace across when a session is forked: the branch is the
/// same conversation continuing in the same folder.
pub fn copy_sub_workspace(db: &Connection, from: &str, to: &str) -> Result<(), String> {
    match get_sub_workspace(db, from) {
        Some(path) => set_sub_workspace(db, to, &path),
        None => Ok(()),
    }
}

/// The model a conversation is pinned to, or `None` when it never sent a turn
/// (or its row predates the column).
pub fn get_session_model(db: &Connection, session_id: &str) -> Option<String> {
    let raw: Option<String> = db
        .query_row(
            "SELECT model FROM session_meta WHERE session_id = ?1",
            rusqlite::params![session_id],
            |row| row.get(0),
        )
        .ok();
    raw.filter(|model| !model.trim().is_empty())
}

/// Freeze the model of a conversation, creating its meta row when needed
/// (like `set_embedded_roles`). Everything else in the row is left untouched.
pub fn set_session_model(db: &Connection, session_id: &str, model: &str) -> Result<(), String> {
    if model.trim().is_empty() {
        return Ok(());
    }
    db.execute(
        "INSERT OR IGNORE INTO session_meta (session_id) VALUES (?1)",
        rusqlite::params![session_id],
    )
    .map_err(|e| e.to_string())?;
    db.execute(
        "UPDATE session_meta SET model = ?2 WHERE session_id = ?1",
        rusqlite::params![session_id, model],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Carry the pinned model across when a session is forked, so the branch
/// continues the transcript on the model that transcript was built for.
pub fn copy_session_model(db: &Connection, from: &str, to: &str) -> Result<(), String> {
    match get_session_model(db, from) {
        Some(model) => set_session_model(db, to, &model),
        None => Ok(()),
    }
}

/// Whether this conversation is in plan mode (read-only planning): the
/// `session_meta.plan_mode` column, `false` for a session that never set it
/// (or whose row predates the column).
pub fn get_session_plan_mode(db: &Connection, session_id: &str) -> bool {
    db.query_row(
        "SELECT plan_mode FROM session_meta WHERE session_id = ?1",
        rusqlite::params![session_id],
        |row| row.get::<_, i64>(0),
    )
    .map(|value| value != 0)
    .unwrap_or(false)
}

/// Turn plan mode on or off for one conversation, creating its meta row when
/// needed (like `set_embedded_roles`). Everything else in the row is left
/// untouched. Returns the stored value.
pub fn set_session_plan_mode(
    db: &Connection,
    session_id: &str,
    enabled: bool,
) -> Result<bool, String> {
    db.execute(
        "INSERT OR IGNORE INTO session_meta (session_id) VALUES (?1)",
        rusqlite::params![session_id],
    )
    .map_err(|e| e.to_string())?;
    db.execute(
        "UPDATE session_meta SET plan_mode = ?2 WHERE session_id = ?1",
        rusqlite::params![session_id, if enabled { 1i64 } else { 0i64 }],
    )
    .map_err(|e| e.to_string())?;
    Ok(enabled)
}

/// Carry plan mode across when a session is forked: the branch continues the
/// same planning conversation.
pub fn copy_plan_mode(db: &Connection, from: &str, to: &str) -> Result<(), String> {
    if get_session_plan_mode(db, from) {
        set_session_plan_mode(db, to, true)?;
    }
    Ok(())
}

/// Whether this conversation is in research mode (deep research + report): the
/// `session_meta.research_mode` column, `false` for a session that never set it
/// (or whose row predates the column).
pub fn get_session_research_mode(db: &Connection, session_id: &str) -> bool {
    db.query_row(
        "SELECT research_mode FROM session_meta WHERE session_id = ?1",
        rusqlite::params![session_id],
        |row| row.get::<_, i64>(0),
    )
    .map(|value| value != 0)
    .unwrap_or(false)
}

/// Turn research mode on or off for one conversation, creating its meta row
/// when needed (like `set_session_plan_mode`). Everything else in the row is
/// left untouched. Returns the stored value.
pub fn set_session_research_mode(
    db: &Connection,
    session_id: &str,
    enabled: bool,
) -> Result<bool, String> {
    db.execute(
        "INSERT OR IGNORE INTO session_meta (session_id) VALUES (?1)",
        rusqlite::params![session_id],
    )
    .map_err(|e| e.to_string())?;
    db.execute(
        "UPDATE session_meta SET research_mode = ?2 WHERE session_id = ?1",
        rusqlite::params![session_id, if enabled { 1i64 } else { 0i64 }],
    )
    .map_err(|e| e.to_string())?;
    Ok(enabled)
}

/// Carry research mode across when a session is forked: the branch continues
/// the same research conversation.
pub fn copy_research_mode(db: &Connection, from: &str, to: &str) -> Result<(), String> {
    if get_session_research_mode(db, from) {
        set_session_research_mode(db, to, true)?;
    }
    Ok(())
}

/// List all session meta rows. Sessions without a meta row are simply absent
/// from the result (the frontend treats missing meta as defaults).
pub(crate) fn list_session_meta(
    state: tauri::State<'_, crate::AppState>,
) -> Result<Vec<SessionMeta>, String> {
    let db = lock_db(&state);
    let mut stmt = db
        .prepare(
            "SELECT session_id, title, favorite, archived, sub_workspace FROM session_meta",
        )
        .map_err(|e| e.to_string())?;
    let metas = stmt
        .query_map([], |row| {
            Ok(SessionMeta {
                session_id: row.get(0)?,
                title: row.get(1)?,
                favorite: row.get::<_, i64>(2)? != 0,
                archived: row.get::<_, i64>(3)? != 0,
                sub_workspace: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
            })
        })
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .collect();
    Ok(metas)
}

/// Upsert session meta fields. `None` leaves the field unchanged, so the
/// frontend can update title / favorite / archived independently.
pub(crate) fn update_session_meta(
    session_id: String,
    title: Option<String>,
    favorite: Option<bool>,
    archived: Option<bool>,
    state: tauri::State<'_, crate::AppState>,
) -> Result<(), String> {
    let db = lock_db(&state);

    // Ensure the row exists first (INSERT OR IGNORE keeps existing values).
    db.execute(
        "INSERT OR IGNORE INTO session_meta (session_id) VALUES (?1)",
        rusqlite::params![session_id],
    )
    .map_err(|e| e.to_string())?;

    if let Some(t) = title {
        db.execute(
            "UPDATE session_meta SET title = ?2 WHERE session_id = ?1",
            rusqlite::params![session_id, t],
        )
        .map_err(|e| e.to_string())?;
    }
    if let Some(f) = favorite {
        db.execute(
            "UPDATE session_meta SET favorite = ?2 WHERE session_id = ?1",
            rusqlite::params![session_id, f as i64],
        )
        .map_err(|e| e.to_string())?;
    }
    if let Some(a) = archived {
        db.execute(
            "UPDATE session_meta SET archived = ?2 WHERE session_id = ?1",
            rusqlite::params![session_id, a as i64],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// A persisted session summary plus the coverage bookkeeping written by the
/// context compressor (`llm_complete.rs`): `covered_messages` counts the UI
/// history messages the summary replaces and `boundary_text` is the flattened
/// prefix of the last covered message, re-verified before that prefix is
/// dropped from a later turn's history.
#[derive(Debug, Clone)]
pub struct SessionSummaryRow {
    pub body: String,
    pub covered_messages: i64,
    pub boundary_text: String,
}

pub fn get_session_summary(
    db: &Connection,
    session_id: &str,
) -> Result<Option<SessionSummaryRow>, String> {
    let mut stmt = db
        .prepare(
            "SELECT summary, covered_messages, boundary_text \
             FROM session_summaries WHERE session_id = ?1 LIMIT 1",
        )
        .map_err(|e| e.to_string())?;

    let result = stmt.query_row(rusqlite::params![session_id], |row| {
        // Rows written before the coverage columns existed report NULL —
        // the legacy "additive summary" shape (never trim history).
        let covered: Option<i64> = row.get(1)?;
        let boundary: Option<String> = row.get(2)?;
        Ok(SessionSummaryRow {
            body: row.get(0)?,
            covered_messages: covered.unwrap_or(0),
            boundary_text: boundary.unwrap_or_default(),
        })
    });
    match result {
        Ok(summary) => Ok(Some(summary)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

pub fn save_session_summary(
    db: &Connection,
    session_id: &str,
    body: &str,
    covered_messages: i64,
    boundary_text: &str,
) -> Result<(), String> {
    db.execute(
        "INSERT INTO session_summaries (session_id, summary, covered_messages, boundary_text, updated_at) \
         VALUES (?1, ?2, ?3, ?4, CURRENT_TIMESTAMP) \
         ON CONFLICT(session_id) DO UPDATE SET \
             summary = excluded.summary, \
             covered_messages = excluded.covered_messages, \
             boundary_text = excluded.boundary_text, \
             updated_at = CURRENT_TIMESTAMP",
        rusqlite::params![session_id, body, covered_messages, boundary_text],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn delete_session_summary(db: &Connection, session_id: &str) -> Result<(), String> {
    db.execute(
        "DELETE FROM session_summaries WHERE session_id = ?1",
        rusqlite::params![session_id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

// ─── Session History Search (for memory tool) ────────────────────────────────

#[derive(Serialize)]
pub struct HistoryMatch {
    pub session_id: String,
    pub role: String,
    pub content: String,
    pub timestamp: String,
}

/// Search past chat history messages across all sessions (excluding the current one)
/// using LIKE-based substring matching. Results are ordered most-recent-first.
pub fn search_history_messages(
    db: &Connection,
    current_session_id: &str,
    query: &str,
    limit: usize,
) -> Result<Vec<HistoryMatch>, String> {
    let pattern = format!("%{}%", query.replace('%', "\\%").replace('_', "\\_"));
    let mut stmt = db
        .prepare(
            "SELECT session_id, role, content, COALESCE(timestamp, '') \
             FROM history \
             WHERE session_id != ?1 AND content LIKE ?2 ESCAPE '\\' \
             ORDER BY id DESC \
             LIMIT ?3",
        )
        .map_err(|e| e.to_string())?;

    let results = stmt
        .query_map(
            rusqlite::params![current_session_id, pattern, limit as i64],
            |row| {
                Ok(HistoryMatch {
                    session_id: row.get(0)?,
                    role: row.get(1)?,
                    content: row.get(2)?,
                    timestamp: row.get(3)?,
                })
            },
        )
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .collect();

    Ok(results)
}

/// Search session summaries across all sessions (excluding the current one)
/// for summaries matching the query.
pub fn search_session_summaries(
    db: &Connection,
    current_session_id: &str,
    query: &str,
    limit: usize,
) -> Result<Vec<HistoryMatch>, String> {
    let pattern = format!("%{}%", query.replace('%', "\\%").replace('_', "\\_"));
    let mut stmt = db
        .prepare(
            "SELECT session_id, summary, COALESCE(updated_at, '') \
             FROM session_summaries \
             WHERE session_id != ?1 AND summary LIKE ?2 ESCAPE '\\' \
             ORDER BY updated_at DESC \
             LIMIT ?3",
        )
        .map_err(|e| e.to_string())?;

    let results = stmt
        .query_map(
            rusqlite::params![current_session_id, pattern, limit as i64],
            |row| {
                Ok(HistoryMatch {
                    session_id: row.get(0)?,
                    role: "summary".to_string(),
                    content: row.get(1)?,
                    timestamp: row.get(2)?,
                })
            },
        )
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .collect();

    Ok(results)
}

// ─── Log retention / database compaction ─────────────────────────────────────

/// Default log retention window. The effective value comes from
/// `AppConfig::log_retention_days`; this is only the fallback for configs
/// written before the setting existed. Each request stores its full prompt
/// body, so unbounded growth here is what inflates `chat.db` (a heavy agent
/// day can add ~80 MB).
pub const DEFAULT_LOG_RETENTION_DAYS: i64 = 90;

/// Serde default for `AppConfig::log_retention_days`.
pub fn default_log_retention_days() -> u32 {
    DEFAULT_LOG_RETENTION_DAYS as u32
}

/// Default window for keeping the *text* of a log row.
///
/// A row is what the Monitor's numbers are made of (type, actor, tool name,
/// duration, token counts, the real size and fingerprint in `metadata`); its
/// payload is only what a human reads when a round looks wrong. Two weeks of
/// text covers that, while the row itself lives on for the full retention
/// window — so the session report stays exact either way.
pub const DEFAULT_LOG_PAYLOAD_RETENTION_DAYS: i64 = 14;

/// Serde default for `AppConfig::log_payload_retention_days`.
pub fn default_log_payload_retention_days() -> u32 {
    DEFAULT_LOG_PAYLOAD_RETENTION_DAYS as u32
}

/// Delete log rows older than `days`. Returns the number of removed rows.
pub fn prune_old_logs(db: &rusqlite::Connection, days: i64) -> Result<usize, String> {
    if days <= 0 {
        return Ok(0);
    }

    let cutoff = format!("-{days} days");
    let mut removed = 0usize;
    for table in ["api_requests", "interaction_log"] {
        removed += db
            .execute(
                &format!(
                    "DELETE FROM {table} WHERE timestamp IS NOT NULL AND timestamp < datetime('now', ?1)"
                ),
                rusqlite::params![cutoff],
            )
            .map_err(|e| e.to_string())?;
    }
    if removed > 0 {
        // Same reason as in `purge_session_rows`: a tail remembered for a
        // dropped row is a chain that no longer resolves.
        forget_prompt_tails();
    }
    Ok(removed)
}

/// Drop the *text* of log rows older than `days`, keeping the rows.
///
/// This is the knob that actually bounds a long-lived database: a round stores
/// its prompt, its output and its tool traffic, and text is nearly all of the
/// file. Past the window the row keeps what the Monitor's numbers are made of —
/// interaction type, actor, tool name, duration, timestamp, and the real size
/// plus fingerprint the write path put in `metadata` — and loses only what a
/// human would read. Counts, token totals and the tool ranking therefore stay
/// exact for the whole retention window while the bytes go early.
///
/// A pruned row also drops its `prompt_base` (it has nothing left to continue),
/// and a round that pointed at it is detached, so a surviving row never claims
/// to continue a payload that no longer exists. Returns the row count.
pub fn prune_log_payloads(db: &rusqlite::Connection, days: i64) -> Result<usize, String> {
    if days <= 0 {
        return Ok(0);
    }
    let cutoff = format!("-{days} days");
    let rows: Vec<(i64, String)> = {
        let mut stmt = db
            .prepare(
                "SELECT id, COALESCE(metadata,'{}') FROM interaction_log \
                 WHERE timestamp IS NOT NULL AND timestamp < datetime('now', ?1) \
                 AND (length(COALESCE(input_data,'')) > 0 \
                      OR length(COALESCE(output_data,'')) > 0 \
                      OR input_packed IS NOT NULL OR output_packed IS NOT NULL \
                      OR COALESCE(prompt_base,0) <> 0)",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(rusqlite::params![cutoff], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .map_err(|e| e.to_string())?;
        rows.filter_map(Result::ok).collect()
    };
    if rows.is_empty() {
        return Ok(0);
    }
    db.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS pruned_payloads (id INTEGER PRIMARY KEY); \
         DELETE FROM pruned_payloads",
    )
    .map_err(|e| e.to_string())?;

    let mut pruned = 0usize;
    for chunk in rows.chunks(SHRINK_BATCH) {
        let own_transaction = db.is_autocommit();
        if own_transaction {
            db.execute_batch("BEGIN IMMEDIATE")
                .map_err(|e| e.to_string())?;
        }
        let mut outcome: Result<(), String> = Ok(());
        for (id, metadata) in chunk {
            let metadata = pruned_metadata(metadata);
            if let Err(err) = db.execute(
                "UPDATE interaction_log SET input_data = '', output_data = '', \
                 input_packed = NULL, output_packed = NULL, \
                 prompt_base = NULL, metadata = ?1 WHERE id = ?2",
                rusqlite::params![metadata, id],
            ) {
                outcome = Err(err.to_string());
                break;
            }
            if let Err(err) = db.execute(
                "INSERT OR IGNORE INTO pruned_payloads (id) VALUES (?1)",
                rusqlite::params![id],
            ) {
                outcome = Err(err.to_string());
                break;
            }
            pruned += 1;
        }
        if own_transaction {
            match &outcome {
                Ok(()) => db.execute_batch("COMMIT").map_err(|e| e.to_string())?,
                Err(_) => {
                    let _ = db.execute_batch("ROLLBACK");
                }
            }
        }
        outcome?;
    }

    db.execute(
        "UPDATE interaction_log SET prompt_base = NULL \
         WHERE prompt_base IN (SELECT id FROM pruned_payloads)",
        [],
    )
    .map_err(|e| e.to_string())?;
    let _ = db.execute_batch("DROP TABLE IF EXISTS pruned_payloads");
    // The write path remembers the last prompt of a conversation; pruning may
    // have emptied exactly that row.
    forget_prompt_tails();
    Ok(pruned)
}

/// Characters of log text that [`prune_log_payloads`] would drop right now.
///
/// Feeds the launch decision instead of guessing from the file size: a small
/// database can hold a lot of expired text and a large one can be all fresh.
/// `length()` on TEXT counts characters, so this under-estimates the bytes —
/// fine for a threshold.
pub fn prunable_payload_bytes(db: &rusqlite::Connection, days: i64) -> i64 {
    if days <= 0 {
        return 0;
    }
    let cutoff = format!("-{days} days");
    db.query_row(
        "SELECT COALESCE(SUM(length(COALESCE(input_data,'')) + length(COALESCE(output_data,''))), 0) \
         FROM interaction_log WHERE timestamp IS NOT NULL AND timestamp < datetime('now', ?1)",
        rusqlite::params![cutoff],
        |row| row.get(0),
    )
    .unwrap_or(0)
}

/// One skill's usage across the turn archive.
#[derive(Debug, Clone, Default, Serialize)]
pub struct SkillUsageRow {
    pub name: String,
    /// Turns whose `turn_context.loaded_skills` named this skill.
    pub turns: u32,
    /// Timestamp of the newest turn that loaded it.
    pub last_used: Option<String>,
}

/// Aggregate `turn_context.loaded_skills` over the whole archive: how many
/// turns loaded each skill and when the latest of them ran.
///
/// `loaded_skills` is a JSON array of names written by the archive projection
/// (`db::archive`), so each row's array is parsed in Rust — a LIKE over the
/// column would count `review` inside `code-review`.
pub(crate) fn skill_usage(conn: &Connection) -> Vec<SkillUsageRow> {
    let mut out: std::collections::HashMap<String, SkillUsageRow> =
        std::collections::HashMap::new();
    let Ok(mut stmt) = conn.prepare(
        "SELECT c.loaded_skills, h.timestamp FROM turn_context c \
         JOIN history h ON h.id = c.row_id \
         WHERE c.loaded_skills IS NOT NULL",
    ) else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, Option<String>>(1)?,
        ))
    }) else {
        return Vec::new();
    };
    for (raw, timestamp) in rows.flatten() {
        let Ok(serde_json::Value::Array(items)) = serde_json::from_str::<serde_json::Value>(&raw)
        else {
            continue;
        };
        for item in items {
            let Some(name) = item
                .as_str()
                .map(str::trim)
                .filter(|name| !name.is_empty())
            else {
                continue;
            };
            let entry = out
                .entry(name.to_string())
                .or_insert_with(|| SkillUsageRow {
                    name: name.to_string(),
                    turns: 0,
                    last_used: None,
                });
            entry.turns = entry.turns.saturating_add(1);
            if let Some(stamp) = timestamp.as_deref() {
                let newer = entry
                    .last_used
                    .as_deref()
                    .map(|current| stamp > current)
                    .unwrap_or(true);
                if newer {
                    entry.last_used = Some(stamp.to_string());
                }
            }
        }
    }
    let mut list: Vec<SkillUsageRow> = out.into_values().collect();
    list.sort_by(|left, right| {
        right
            .turns
            .cmp(&left.turns)
            .then_with(|| left.name.cmp(&right.name))
    });
    list
}
