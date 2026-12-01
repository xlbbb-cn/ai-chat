use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use tauri::Manager;

/// Open the workspace database and bring its schema up to date.
///
/// The database follows the active workspace (`<workspace>/.data/chat.db`), so
/// this runs both at startup and whenever the workspace is switched. Every
/// statement is `IF NOT EXISTS` / lazy `ALTER TABLE`, so an existing database
/// upgrades in place and a fresh one is created empty.
pub fn open_db(path: &Path) -> rusqlite::Result<Connection> {
    let db = Connection::open(path)?;
    init_schema(&db)?;
    Ok(db)
}

/// A database with the same schema that lives only in memory.
///
/// The fallback for a workspace whose `chat.db` cannot be opened or brought up
/// to the current schema: a corrupt page left by a hard kill, a read-only or
/// full data directory. Every command needs a connection, so an unusable file
/// must cost this session's transcript instead of the whole program — the
/// caller logs which one it got.
pub fn open_memory_db() -> rusqlite::Result<Connection> {
    let db = Connection::open_in_memory()?;
    init_schema(&db)?;
    Ok(db)
}

/// How long a connection waits for another writer before reporting
/// `SQLITE_BUSY`.
///
/// Deliberately one value for every writer: the app's own connection, the
/// compaction rewrite and the quit-time purge. Three different numbers meant
/// the maintenance path could sit on the file for 30 seconds while the
/// transcript writer gave up after 5 — precisely the window in which a turn's
/// row was lost for good. Readers are unaffected: WAL lets them read the last
/// committed snapshot instead of queueing behind a writer.
const BUSY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// The pragmas and schema every `chat.db` carries, however the connection was
/// opened. Split out so the in-memory fallback above cannot drift from it.
fn init_schema(db: &Connection) -> rusqlite::Result<()> {
    db.busy_timeout(BUSY_TIMEOUT)?;
    // Referential integrity is per connection and off by default. Nothing here
    // declares a foreign key yet — a conversation is a group key
    // (`session_id`), not a parent row — so this is a no-op today; it is on so
    // that the first `REFERENCES` anyone adds is enforced instead of silently
    // ignored.
    let _ = db.execute_batch("PRAGMA foreign_keys=ON;");
    // Write-ahead logging, so a reader never blocks the transcript writer.
    //
    // The app keeps one connection behind a `Mutex`, but the maintenance paths
    // (`compact_logs_at`, the quit-time purge) open a second one on the same
    // file, and in the default rollback-journal mode a writer also freezes
    // every reader — which is the History panel and the Monitor going quiet in
    // the middle of a turn. WAL lifts exactly that.
    //
    // Deliberately not fatal: a directory that cannot provide the shared-memory
    // file (a network share, some sandboxed paths) keeps the old journal mode,
    // which is slower but correct. The `-wal` / `-shm` sidecars live and die
    // with the connection, and both backup paths are safe with them: export
    // takes a consistent `VACUUM INTO` snapshot, and restore never writes
    // `chat.db` at all.
    let _ = db.execute_batch("PRAGMA journal_mode=WAL;");
    db.execute("CREATE TABLE IF NOT EXISTS history (id INTEGER PRIMARY KEY, session_id TEXT, role TEXT, content TEXT, timestamp DATETIME DEFAULT CURRENT_TIMESTAMP)", [])?;
    let _ = db.execute("ALTER TABLE history ADD COLUMN tool_calls TEXT", []);
    let _ = db.execute("ALTER TABLE history ADD COLUMN reasoning_content TEXT", []);
    // Attachments column: JSON-serialized `Attachment[]` for user messages.
    // The column is added lazily via ALTER TABLE so older databases (without
    // the column) upgrade in place; new rows always include it.
    let _ = db.execute("ALTER TABLE history ADD COLUMN attachments TEXT", []);
    // Mid-turn injections: JSON-serialized list of the messages the user pushed
    // into this assistant turn while it was already running. They belong to the
    // assistant row (one turn = one row) but must be replayed as user input.
    let _ = db.execute("ALTER TABLE history ADD COLUMN injections TEXT", []);
    // Partial assistant turns: `error` keeps the UI-only failure text (never
    // sent as model content) and `status` distinguishes a completed turn from
    // an errored/stopped one whose visible output can still be continued.
    let _ = db.execute("ALTER TABLE history ADD COLUMN error TEXT", []);
    let _ = db.execute("ALTER TABLE history ADD COLUMN status TEXT", []);
    // Turn statistics: JSON with the wall-clock duration and the summed token
    // counts / cache hit of the turn that produced this assistant row. Kept on
    // the row (not recomputed from `api_requests`) so the transcript can show
    // it after a reload, including turns whose requests were pruned.
    let _ = db.execute("ALTER TABLE history ADD COLUMN usage_meta TEXT", []);
    // Deflated transcript fields (see `packed_columns`): the text column keeps a
    // readable head, the whole value lives in the blob beside it. Nothing is
    // truncated here — a transcript is the conversation itself — so this only
    // ever saves bytes.
    let _ = db.execute("ALTER TABLE history ADD COLUMN tool_calls_packed BLOB", []);
    let _ = db.execute("ALTER TABLE history ADD COLUMN reasoning_packed BLOB", []);
    // The chat turn a row belongs to: the id the webview minted for it and
    // echoes on every `chat-*` event. It is what lets the backend write the
    // turn's terminal row itself and the webview's own write become an upsert
    // over that row instead of a second copy (see [`save_history`]).
    let _ = db.execute("ALTER TABLE history ADD COLUMN turn_id TEXT", []);
    // One row per role per turn. NULLs are distinct in a SQLite unique index,
    // so every legacy row — and every user row, which carries no turn id —
    // stays free of the constraint.
    db.execute(
        "CREATE UNIQUE INDEX IF NOT EXISTS idx_history_turn \
         ON history (session_id, turn_id, role)",
        [],
    )?;
    // The sidebar lists sessions and loads one session at a time, both
    // filtered by `session_id`.
    db.execute(
        "CREATE INDEX IF NOT EXISTS idx_history_session_id ON history (session_id, id)",
        [],
    )?;
    // Columns of `api_requests` are added after its `CREATE TABLE` below, not
    // here: an `ALTER` that runs before the table exists fails with "no such
    // table" on a fresh database, and the column then never exists at all.
    // Session meta: per-session title / favorite / archived flags.
    // Kept in a separate table so history rows stay append-only.
    db.execute(
        "CREATE TABLE IF NOT EXISTS session_meta (\
            session_id TEXT PRIMARY KEY, \
            title TEXT, \
            favorite INTEGER NOT NULL DEFAULT 0, \
            archived INTEGER NOT NULL DEFAULT 0\
        )",
        [],
    )?;
    // Composer `+agent` roles embedded for the whole session: a JSON array of
    // `EmbeddedRole` snapshots taken when the session's first message is sent.
    // Lazy ALTER so existing databases upgrade in place.
    let _ = db.execute(
        "ALTER TABLE session_meta ADD COLUMN embedded_roles TEXT NOT NULL DEFAULT ''",
        [],
    );
    // The model this conversation is pinned to: frozen by its first request and
    // the ground truth for a later mid-session switch (one switch is one cold
    // prefill of the whole transcript for the new model, so a switch that keeps
    // the raw history costs far more than the equivalent cache hit). A session
    // restored from an older database reads as "unpinned".
    let _ = db.execute(
        "ALTER TABLE session_meta ADD COLUMN model TEXT NOT NULL DEFAULT ''",
        [],
    );

    db.execute(
        "CREATE TABLE IF NOT EXISTS session_summaries (\
            session_id TEXT PRIMARY KEY, \
            summary TEXT NOT NULL, \
            updated_at DATETIME DEFAULT CURRENT_TIMESTAMP\
        )",
        [],
    )?;
    // Coverage bookkeeping for cross-turn summary replacement: a compression
    // records how many UI history messages the summary stands in for
    // (`covered_messages`) and the flattened prefix of the last covered
    // message (`boundary_text`), which the next turn verifies before dropping
    // that prefix. Lazy ALTER so existing databases upgrade in place; NULL on
    // legacy rows means the old additive-only behavior.
    let _ = db.execute(
        "ALTER TABLE session_summaries ADD COLUMN covered_messages INTEGER NOT NULL DEFAULT 0",
        [],
    );
    let _ = db.execute(
        "ALTER TABLE session_summaries ADD COLUMN boundary_text TEXT NOT NULL DEFAULT ''",
        [],
    );
    db.execute(
        "CREATE TABLE IF NOT EXISTS api_requests (\
            id INTEGER PRIMARY KEY AUTOINCREMENT, \
            session_id TEXT, \
            timestamp DATETIME DEFAULT CURRENT_TIMESTAMP, \
            model TEXT, \
            request_body TEXT, \
            response_content TEXT, \
            tool_calls TEXT, \
            finish_reason TEXT, \
            reasoning_content TEXT, \
            prompt_tokens INTEGER DEFAULT 0, \
            completion_tokens INTEGER DEFAULT 0, \
            cached_tokens INTEGER, \
            reasoning_ms INTEGER, \
            first_token_ms INTEGER, \
            duration_ms INTEGER DEFAULT 0, \
            error TEXT\
        )",
        [],
    )?;
    // Upgrade columns, for a database created before they existed. They live
    // here — after the `CREATE TABLE`, never before it — and the fresh-database
    // column list above carries them too, so both paths converge on the schema
    // `verify_schema` checks.
    let _ = db.execute("ALTER TABLE api_requests ADD COLUMN reasoning_content TEXT", []);
    // Prompt-cache metrics (Phase 0): `cached_tokens` stays NULL when the
    // provider does not report caching, so a reported zero-hit request differs
    // from "no cache feedback" in every metric surface.
    let _ = db.execute(
        "ALTER TABLE api_requests ADD COLUMN cached_tokens INTEGER",
        [],
    );
    // Streamed phase timings (see `StreamTiming` in `llm_complete.rs`).
    // `reasoning_ms` stays NULL when the model answered without streaming
    // reasoning, so "thought for 0 ms" never stands in for "does not think".
    let _ = db.execute(
        "ALTER TABLE api_requests ADD COLUMN reasoning_ms INTEGER",
        [],
    );
    let _ = db.execute(
        "ALTER TABLE api_requests ADD COLUMN first_token_ms INTEGER",
        [],
    );
    db.execute(
        "CREATE TABLE IF NOT EXISTS interaction_log (\
            id INTEGER PRIMARY KEY AUTOINCREMENT, \
            session_id TEXT NOT NULL, \
            interaction_type TEXT NOT NULL, \
            timestamp DATETIME DEFAULT CURRENT_TIMESTAMP, \
            actor TEXT, \
            action_name TEXT, \
            input_data TEXT, \
            output_data TEXT, \
            error_message TEXT, \
            duration_ms INTEGER DEFAULT 0, \
            metadata TEXT, \
            prompt_base INTEGER, \
            input_packed BLOB, \
            output_packed BLOB\
        )",
        [],
    )?;
    // Lazy column add for databases written before prompts were stored as an
    // increment over the round before them: a NULL `prompt_base` means the row
    // carries its whole (capped) prompt itself, which is exactly how every row
    // of an older version reads, so an existing `chat.db` keeps working as it
    // is and is tightened by `chain_prompt_rows` on the next maintenance pass.
    let _ = db.execute("ALTER TABLE interaction_log ADD COLUMN prompt_base INTEGER", []);
    // Same for the deflated payload (`packed_columns`): the plain text column
    // keeps a readable head, so a row without a blob — every row an older
    // version wrote — keeps reading exactly as it always did.
    let _ = db.execute("ALTER TABLE interaction_log ADD COLUMN input_packed BLOB", []);
    let _ = db.execute("ALTER TABLE interaction_log ADD COLUMN output_packed BLOB", []);
    // Both log tables are filtered by `session_id` (Monitor list, session
    // report) and by `timestamp` (the retention prune that runs on every
    // launch). Without these indexes every one of those queries is a full
    // table scan: on a 200k-row `interaction_log` the prune alone measured
    // 89 ms against 0.3 ms with the index.
    for statement in [
        "CREATE INDEX IF NOT EXISTS idx_api_requests_session ON api_requests (session_id, id)",
        "CREATE INDEX IF NOT EXISTS idx_api_requests_timestamp ON api_requests (timestamp)",
        "CREATE INDEX IF NOT EXISTS idx_interaction_log_session ON interaction_log (session_id, id)",
        "CREATE INDEX IF NOT EXISTS idx_interaction_log_timestamp ON interaction_log (timestamp)",
    ] {
        db.execute(statement, [])?;
    }
    db.execute(
        "CREATE TABLE IF NOT EXISTS agent_missions (\
            mission_id TEXT PRIMARY KEY, \
            session_id TEXT, \
            parent_task_id TEXT, \
            agent_id TEXT NOT NULL, \
            root_task_description TEXT NOT NULL, \
            root_task_context TEXT NOT NULL DEFAULT '', \
            status TEXT NOT NULL DEFAULT 'running', \
            mission_accomplished INTEGER NOT NULL DEFAULT 0, \
            episodic_summary TEXT NOT NULL DEFAULT '', \
            final_report TEXT NOT NULL DEFAULT '', \
            help_notes TEXT NOT NULL DEFAULT '', \
            created_at DATETIME DEFAULT CURRENT_TIMESTAMP, \
            updated_at DATETIME DEFAULT CURRENT_TIMESTAMP\
        )",
        [],
    )?;
    // Legacy main-agent help log (one line per `ask_main_agent` exchange, a
    // tool that no longer exists). The column stays so old databases and the
    // snapshot query keep working; nothing writes to it any more.
    let _ = db.execute(
        "ALTER TABLE agent_missions ADD COLUMN help_notes TEXT NOT NULL DEFAULT ''",
        [],
    );
    // Mission message bus of the orchestration batch (NULL for direct
    // `call_subagent` runs and old rows). Added lazily like `help_notes`.
    let _ = db.execute("ALTER TABLE agent_missions ADD COLUMN bus_id TEXT", []);
    // Durable record of planner/agent bus traffic, shown in the Mission panel.
    // One row per publish (topic fan-out is summarised by `recipient_count`).
    db.execute(
        "CREATE TABLE IF NOT EXISTS agent_bus_messages (\
            id INTEGER PRIMARY KEY AUTOINCREMENT, \
            bus_id TEXT NOT NULL, \
            session_id TEXT NOT NULL, \
            from_id TEXT NOT NULL, \
            from_name TEXT NOT NULL, \
            target_kind TEXT NOT NULL, \
            target_id TEXT NOT NULL, \
            to_name TEXT NOT NULL DEFAULT '', \
            topic TEXT NOT NULL DEFAULT '', \
            body TEXT NOT NULL, \
            recipient_count INTEGER NOT NULL DEFAULT 0, \
            created_at DATETIME DEFAULT CURRENT_TIMESTAMP\
        )",
        [],
    )?;
    db.execute(
        "CREATE INDEX IF NOT EXISTS idx_agent_bus_messages_bus \
         ON agent_bus_messages (bus_id, id)",
        [],
    )?;
    db.execute(
        "CREATE TABLE IF NOT EXISTS agent_tasks (\
            task_id TEXT PRIMARY KEY, \
            mission_id TEXT NOT NULL, \
            name TEXT NOT NULL, \
            description TEXT NOT NULL, \
            status TEXT NOT NULL DEFAULT 'pending', \
            created_at DATETIME DEFAULT CURRENT_TIMESTAMP, \
            updated_at DATETIME DEFAULT CURRENT_TIMESTAMP, \
            completed_at DATETIME\
        )",
        [],
    )?;
    db.execute(
        "CREATE INDEX IF NOT EXISTS idx_agent_tasks_mission_status \
         ON agent_tasks (mission_id, status)",
        [],
    )?;
    verify_schema(db)?;
    Ok(())
}

/// Every column the statements in this module rely on, per table.
///
/// The `ALTER TABLE … ADD COLUMN` lines above are all `let _ = …` on purpose:
/// re-running one on an upgraded database fails with "duplicate column name",
/// which is the normal outcome, not an error. The cost of that tolerance is
/// that a *real* failure (read-only file, full disk, a locked page) looked
/// exactly the same, and the database then opened "successfully" while every
/// later `INSERT` failed with `no such column`. Checking the result once here
/// turns that into an error at open time, which the caller reports and falls
/// back from.
fn verify_schema(db: &Connection) -> rusqlite::Result<()> {
    const REQUIRED: &[(&str, &[&str])] = &[
        (
            "history",
            &[
                "session_id",
                "role",
                "content",
                "tool_calls",
                "reasoning_content",
                "attachments",
                "injections",
                "error",
                "status",
                "usage_meta",
                "tool_calls_packed",
                "reasoning_packed",
                "turn_id",
            ],
        ),
        (
            "api_requests",
            &[
                "reasoning_content",
                "cached_tokens",
                "reasoning_ms",
                "first_token_ms",
            ],
        ),
        (
            "interaction_log",
            &["prompt_base", "input_packed", "output_packed"],
        ),
        ("session_summaries", &["boundary_text"]),
        ("agent_missions", &["help_notes", "bus_id"]),
    ];

    for (table, columns) in REQUIRED {
        let mut stmt = db.prepare(&format!("PRAGMA table_info({table})"))?;
        let present: std::collections::HashSet<String> = stmt
            .query_map([], |row| row.get::<_, String>(1))?
            .filter_map(Result::ok)
            .collect();
        for column in *columns {
            if !present.contains(*column) {
                return Err(rusqlite::Error::SqliteFailure(
                    rusqlite::ffi::Error::new(1),
                    Some(format!(
                        "schema is incomplete: {table}.{column} is missing (the migration that adds it failed)"
                    )),
                ));
            }
        }
    }
    Ok(())
}

/// Lock the shared connection, recovering a poisoned mutex instead of panicking.
///
/// One `Mutex<Connection>` serves every history command, so a panic while some
/// command held it poisoned the lock and every command after that panicked on
/// its own `.unwrap()` — one crash left the History panel dead until restart,
/// with nothing in the log to say why, and the webview shows only a failed
/// promise.
///
/// Recovering is the right trade here rather than a louder panic: a
/// `Connection` survives an unwind intact because an unfinished statement never
/// commits, and every multi-statement write in this module runs inside a
/// `Transaction` whose `Drop` rolls it back. The one case that could still
/// leave an open transaction is a panic between a hand-written `BEGIN` and its
/// `COMMIT`; no path here is written that way (`rusqlite::Connection::transaction`
/// is used instead), and SQLite discards a leftover transaction as soon as the
/// next one starts.
///
/// The `match state.db.lock()` / `if let Ok(db)` call sites are left alone on
/// purpose: they already treat a poisoned lock as "skip this maintenance",
/// which is correct for work that can wait for the next launch.
pub fn lock_db(state: &crate::AppState) -> std::sync::MutexGuard<'_, Connection> {
    state
        .db
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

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
fn attachment_store(conn: &Connection) -> Option<std::path::PathBuf> {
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
fn sentinel_names(json: &str) -> Vec<String> {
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
fn json_literal(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| format!("\"{value}\""))
}

/// Move every image-sized `data:` string of one JSON payload into the store and
/// return the rewritten payload.
///
/// A payload that is not JSON, or whose file cannot be written, comes back
/// untouched: a missing image is worse than a large row. Every other byte of the
/// row survives (see [`json_literal`]).
fn externalize_json(store: &std::path::Path, json: &str) -> String {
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
fn restore_json(store: &std::path::Path, json: &str) -> String {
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
fn gc_attachments_older_than(conn: &Connection, min_age: std::time::Duration) -> usize {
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
struct HistoryRow<'a> {
    session_id: &'a str,
    /// The turn this row belongs to. `None` outside a turn — a user message is
    /// written before its turn id exists — and NULL is distinct in the unique
    /// index, so such a row always appends.
    turn_id: Option<&'a str>,
    role: &'a str,
    content: &'a str,
    tool_calls: Option<&'a str>,
    tool_calls_packed: Option<&'a [u8]>,
    reasoning_content: Option<&'a str>,
    reasoning_packed: Option<&'a [u8]>,
    attachments: Option<&'a str>,
    injections: Option<&'a str>,
    error: Option<&'a str>,
    status: Option<&'a str>,
    usage_meta: Option<&'a str>,
}

/// What an insert does when the turn already has a row of this role.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TurnConflict {
    /// No turn id: every write appends, exactly as before.
    Append,
    /// The backend's own terminal write of a turn. It must never clobber a row
    /// the webview stored: that one carries what the UI actually rendered.
    KeepExisting,
    /// The webview's write of a turn: it replaces the backend's provisional row.
    Overwrite,
}

fn insert_history_row(
    db: &Connection,
    row: &HistoryRow<'_>,
    conflict: TurnConflict,
) -> rusqlite::Result<(i64, bool)> {
    const COLUMNS: &str = "session_id, turn_id, role, content, tool_calls, \
        reasoning_content, attachments, injections, error, status, usage_meta, \
        tool_calls_packed, reasoning_packed";
    let upsert = match conflict {
        TurnConflict::Append => "",
        TurnConflict::KeepExisting => " ON CONFLICT (session_id, turn_id, role) DO NOTHING",
        TurnConflict::Overwrite => {
            " ON CONFLICT (session_id, turn_id, role) DO UPDATE SET \
                content = excluded.content, \
                tool_calls = excluded.tool_calls, \
                tool_calls_packed = excluded.tool_calls_packed, \
                reasoning_content = excluded.reasoning_content, \
                reasoning_packed = excluded.reasoning_packed, \
                attachments = excluded.attachments, \
                injections = excluded.injections, \
                error = excluded.error, \
                status = excluded.status, \
                usage_meta = excluded.usage_meta"
        }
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
    if conflict == TurnConflict::Append || row.turn_id.is_none() {
        return Ok((db.last_insert_rowid(), written));
    }
    let id = db.query_row(
        "SELECT id FROM history WHERE session_id = ?1 AND turn_id = ?2 AND role = ?3",
        rusqlite::params![row.session_id, row.turn_id, row.role],
        |row| row.get(0),
    )?;
    Ok((id, written))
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
    let db = lock_db(&state);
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
    insert_history_row(
        &db,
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
    .map(|(id, _)| id)
    .map_err(|e| e.to_string())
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
/// row (the webview got there first, or this runs twice on the same turn),
/// which is the normal outcome on a healthy turn.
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
    let db = lock_db(state);
    let (tool_calls, tool_calls_packed) = packed_optional(tool_calls);
    let (reasoning_content, reasoning_packed) = packed_optional(reasoning_content);
    insert_history_row(
        &db,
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
        TurnConflict::KeepExisting,
    )
    .map(|(_, written)| Some(written))
    .map_err(|e| e.to_string())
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
}

/// Longest title snippet stored per session. Only ever used to render a
/// truncated one-line label, so the full message body is never needed.
const SESSION_TITLE_SNIPPET_CHARS: usize = 512;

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
                Ok(HistorySessionSummary {
                    session_id: row.get(0)?,
                    message_count: row.get(1)?,
                    created_at: row.get(2)?,
                    first_user_content: row.get(3)?,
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

/// Load all messages of one session (no truncation).
pub(crate) fn load_session_messages(
    session_id: String,
    state: tauri::State<'_, crate::AppState>,
) -> Result<Vec<HistoryRecord>, String> {
    let db = lock_db(&state);
    query_session_messages(&db, &session_id).map_err(|e| e.to_string())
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

pub(crate) fn delete_history(
    session_id: String,
    app: tauri::AppHandle,
    state: tauri::State<'_, crate::AppState>,
) -> Result<(), String> {
    // A running turn still writes this session's rows (and owns its
    // deliverables directory); deleting underneath it would race the
    // persistence and pull the ground out from under its tools.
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
    state.logger.lock().unwrap().log(
        "INFO",
        &format!(
            "Deleted session '{session_id}': {} history row(s), {} summary/meta row(s), {} log row(s), {} mission/bus/task row(s)",
            counts.history,
            counts.summaries + counts.meta,
            counts.log_rows(),
            counts.missions + counts.bus_messages + counts.tasks
        ),
    );

    // Workspace state owned by the session goes with it: deliverables are the
    // user output it produced (`<ws>/.data/deliver/<session-id>/`) and the todo
    // lists are the plan it wrote (`<ws>/.data/todos/<session-id>/`). Both are
    // plain directories, so a failure is logged and never blocks deleting the
    // conversation.
    let workspace_dir = state.workspace_dir.lock().unwrap().clone();
    for (label, dir) in [
        (
            "deliverables",
            crate::workspace::session_deliver_root(&workspace_dir, &session_id),
        ),
        (
            "todo lists",
            crate::workspace::session_todos_root(&workspace_dir, &session_id),
        ),
    ] {
        // An invalid session id never created a directory, and its rows are
        // already gone, so there is nothing left to report.
        let Ok(dir) = dir else { continue };
        if let Err(err) = std::fs::remove_dir_all(&dir) {
            if err.kind() != std::io::ErrorKind::NotFound {
                state.logger.lock().unwrap().log(
                    "WARN",
                    &format!(
                        "Could not delete session {label} '{}': {err}",
                        dir.display()
                    ),
                );
            }
        }
    }

    // A pending timer resumes its session by re-injecting `message` as a new
    // user turn; on a deleted conversation that would resurrect it as a chat
    // with no transcript. The detached sleeper becomes a no-op once its id is
    // gone from the registry.
    let cancelled = crate::tools::timer::cancel_for_session(&app, &session_id);
    if cancelled > 0 {
        state.logger.lock().unwrap().log(
            "INFO",
            &format!("Cancelled {cancelled} pending timer(s) of the deleted session"),
        );
    }

    // Optional (Settings → Debug, off by default): give the rows just deleted
    // back to the filesystem. Deleting rows only moves pages to the free list,
    // so without this the file keeps its size until the next "Compact DB".
    // `compact_logs_at` opens its own connection and rewrites on a blocking
    // thread, so this command returns at once and the chat keeps working.
    if state.config.lock().unwrap().vacuum_after_session_delete {
        let reclaimable = reclaimable_bytes(&lock_db(&state));
        if reclaimable < MIN_AUTO_VACUUM_BYTES {
            state.logger.lock().unwrap().log(
                "INFO",
                &format!(
                    "Skipped the post-delete compaction: only {reclaimable} bytes are free"
                ),
            );
        } else {
            let path = state.db_path();
            let (days, cap_kb, payload_days) = {
                let config = state.config.lock().unwrap();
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
                    state.logger.lock().unwrap().log(
                        "INFO",
                        "Skipped the post-delete compaction: a conversation is running",
                    );
                    return;
                }
                match compact_logs_at(&path, days, cap_kb, payload_days) {
                    Ok(result) => state.logger.lock().unwrap().log(
                        "INFO",
                        &format!(
                            "Compacted after deleting a session: {} → {} bytes",
                            result.bytes_before, result.bytes_after
                        ),
                    ),
                    Err(err) => state
                        .logger
                        .lock()
                        .unwrap()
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
        return Err(
            "This conversation is still answering. Stop it before retrying.".to_string(),
        );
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
    // Same for the pinned model: the fork continues the transcript, so it
    // continues on the model that transcript was built for — otherwise its next
    // turn looks like a mid-session switch and pays a cold re-prefill.
    copy_session_model(&tx, &source_session_id, &new_session_id)?;

    // The whole copy lands or none of it does; see the function doc.
    tx.commit().map_err(|e| e.to_string())?;
    Ok(count)
}

// ─── Session Meta (title / favorite / archived) ─────────────────────────────

#[derive(Serialize)]
pub struct SessionMeta {
    pub session_id: String,
    pub title: Option<String>,
    pub favorite: bool,
    pub archived: bool,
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
    #[serde(default)]
    pub prompt: String,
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
    raw.filter(|s| !s.trim().is_empty())
        .and_then(|s| serde_json::from_str::<Vec<EmbeddedRole>>(&s).ok())
        .unwrap_or_default()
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

/// List all session meta rows. Sessions without a meta row are simply absent
/// from the result (the frontend treats missing meta as defaults).
pub(crate) fn list_session_meta(
    state: tauri::State<'_, crate::AppState>,
) -> Result<Vec<SessionMeta>, String> {
    let db = lock_db(&state);
    let mut stmt = db
        .prepare("SELECT session_id, title, favorite, archived FROM session_meta")
        .map_err(|e| e.to_string())?;
    let metas = stmt
        .query_map([], |row| {
            Ok(SessionMeta {
                session_id: row.get(0)?,
                title: row.get(1)?,
                favorite: row.get::<_, i64>(2)? != 0,
                archived: row.get::<_, i64>(3)? != 0,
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

/// Mark a row whose text was pruned. The `payload` block the write path left in
/// `metadata` (real character count + fingerprint) is kept, so the Monitor can
/// still say how large a round was after its text is gone.
fn pruned_metadata(metadata: &str) -> String {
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
fn db_size_bytes(db: &rusqlite::Connection) -> i64 {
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
const MIN_AUTO_VACUUM_BYTES: i64 = 32 * 1024 * 1024;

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
    pub bytes_before: i64,
    pub bytes_after: i64,
}

/// Rows per transaction while rewriting payloads: keeps the rollback journal
/// small and lets the app's own inserts through between batches.
const SHRINK_BATCH: usize = 200;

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
const STARTUP_MAINTENANCE_MIN_BYTES: i64 = 256 * 1024 * 1024;

/// Free-page bytes worth rewriting the whole file for.
const STARTUP_VACUUM_MIN_RECLAIM_BYTES: i64 = 32 * 1024 * 1024;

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
fn should_startup_vacuum(
    size_bytes: i64,
    free_bytes: i64,
    cap_kb: u32,
    prunable_bytes: i64,
) -> bool {
    prunable_bytes >= MIN_AUTO_VACUUM_BYTES
        || free_bytes >= STARTUP_VACUUM_MIN_RECLAIM_BYTES
        || (cap_kb > 0 && size_bytes >= STARTUP_MAINTENANCE_MIN_BYTES)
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
pub fn startup_maintenance(app: tauri::AppHandle) {
    let state = app.state::<crate::AppState>();
    let (db_path, days, cap_kb, payload_days) = {
        let config = state.config.lock().unwrap();
        (
            state.db_path(),
            config.log_retention_days as i64,
            config.log_payload_max_kb,
            config.log_payload_retention_days as i64,
        )
    };
    drop(state);
    let _ = tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<crate::AppState>();
        {
            let removed = match state.db.lock() {
                Ok(db) => gc_attachments(&db),
                Err(_) => 0,
            };
            if removed > 0 {
                state.logger.lock().unwrap().log(
                    "INFO",
                    &format!("Attachment store: removed {removed} orphaned payload file(s)"),
                );
            }
        }
        let (size, reclaimable, prunable) = match state.db.lock() {
            Ok(db) => (
                db_size_bytes(&db),
                reclaimable_bytes(&db),
                prunable_payload_bytes(&db, payload_days),
            ),
            Err(_) => return,
        };
        // The payload window is a policy, not part of the compaction. It used
        // to run only inside `compact_logs_at`, so a database below the
        // compaction threshold — or one whose launch kept finding a running
        // turn — never honoured `log_payload_retention_days` at all. The purge
        // is a bounded rewrite with no VACUUM, so it runs on every launch; the
        // space itself comes back with the next compaction.
        // `prunable` was measured before it, so the threshold check below still
        // sees what is about to be dropped.
        let purged = match state.db.lock() {
            Ok(db) => prune_log_payloads(&db, payload_days),
            Err(_) => Ok(0),
        };
        match purged {
            Ok(0) => {}
            Ok(removed) => state.logger.lock().unwrap().log(
                "INFO",
                &format!(
                    "Log payload retention: dropped the text of {removed} row(s) older than {payload_days} day(s)"
                ),
            ),
            Err(err) => state
                .logger
                .lock()
                .unwrap()
                .log("WARN", &format!("Log payload retention failed: {err}")),
        }
        if !should_startup_vacuum(size, reclaimable, cap_kb, prunable) {
            return;
        }
        if state.turns.any() {
            state.logger.lock().unwrap().log(
                "INFO",
                "Log maintenance deferred to the next launch: a turn is running",
            );
            return;
        }
        match compact_logs_at(&db_path, days, cap_kb, payload_days) {
            Ok(result) => state.logger.lock().unwrap().log(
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
            ),
            Err(err) => state
                .logger
                .lock()
                .unwrap()
                .log("WARN", &format!("Log maintenance failed: {err}")),
        }
    });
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
        let config = state.config.lock().unwrap();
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
const PACK_MIN_BYTES: usize = 2048;

/// Characters of a packed payload that stay in the plain text column.
///
/// The column keeps a head, so the Monitor list (`substr(input_data,1,150)`),
/// the prompt chain's fallback and an *older version of the app* all read
/// something meaningful without knowing that a blob exists.
const PACK_HEAD_CHARS: usize = 300;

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
fn packed_optional(value: Option<&str>) -> (Option<String>, Option<Vec<u8>>) {
    match value {
        Some(text) => {
            let (head, packed) = packed_columns(text);
            (Some(head), packed)
        }
        None => (None, None),
    }
}

/// The text of an optional transcript field, with its blob inflated.
fn unpack_optional(head: Option<String>, packed: Option<Vec<u8>>) -> Option<String> {
    head.map(|head| unpack_payload(Some(head), packed))
}

/// The text a stored payload stands for: the blob when the row has one, the
/// plain column otherwise.
fn unpack_payload(head: Option<String>, packed: Option<Vec<u8>>) -> String {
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
const PROMPT_CHAIN_MAX: usize = 24;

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
fn forget_prompt_tails() {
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
fn prompt_text(db: &rusqlite::Connection, part: &str, base: i64, metadata: &str) -> String {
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

/// One sub-agent tool/MCP call as it goes into the interaction log.
pub struct AgentToolLog<'a> {
    /// The *parent* conversation: the Monitor is opened on a chat, and a
    /// mission's work belongs to the chat that asked for it.
    pub session_id: &'a str,
    pub agent_name: &'a str,
    pub mission_id: &'a str,
    pub task_id: &'a str,
    pub tool: &'a str,
    pub input: &'a str,
    pub output: &'a str,
    pub failed: bool,
    /// The call went to an MCP server, so its row is `mcp_response` /
    /// `mcp_call` instead of `tool_output` / `tool_error`.
    pub is_mcp: bool,
    pub duration_ms: i64,
}

/// Interaction type of one sub-agent call, in the vocabulary of the main chat's
/// dispatch path (see `TOOL_INTERACTION_TYPES`): `mcp_response` is the success
/// row of an MCP call and `mcp_call` its failure row.
fn agent_tool_interaction_type(is_mcp: bool, failed: bool) -> &'static str {
    match (is_mcp, failed) {
        (true, false) => "mcp_response",
        (true, true) => "mcp_call",
        (false, false) => "tool_output",
        (false, true) => "tool_error",
    }
}

/// Record one sub-agent tool/MCP call in the interaction log.
///
/// A mission's calls never pass through the main chat's dispatch path, so
/// without this the Monitor lists only main-chat tools while a mission's work
/// stays invisible — even with recording on. The row reuses the same types, so
/// the session report's tool count, failure count and ranking include missions;
/// `actor` is `agent:<name>` so the list still says who ran the call.
pub fn save_agent_tool_log(db: &Connection, call: &AgentToolLog<'_>) {
    let interaction_type = agent_tool_interaction_type(call.is_mcp, call.failed);
    let actor = format!("agent:{}", call.agent_name);
    let metadata = serde_json::json!({
        "agent": call.agent_name,
        "mission_id": call.mission_id,
        "task_id": call.task_id,
    })
    .to_string();
    let _ = save_interaction_log(
        db,
        call.session_id,
        interaction_type,
        &actor,
        call.tool,
        call.input,
        call.output,
        call.failed.then_some(call.output),
        call.duration_ms,
        Some(&metadata),
    );
}

/// Preview width of a list row. The Monitor shows one clamped line per side;
/// `get_interaction` carries the full payload for the detail pane.
const PREVIEW_CHARS: i64 = 150;
/// Error text shown under a row (the full text stays in the detail view).
const ERROR_PREVIEW_CHARS: i64 = 500;
/// Rows per session in the Monitor list.
const INTERACTION_PAGE: i64 = 500;

/// The Monitor's list query.
///
/// The previews are cut **in SQL** (`substr` counts characters for TEXT, so CJK
/// payloads are never split): reading the whole `input_data` / `output_data`
/// first and truncating in Rust pulled up to tens of megabytes per session and
/// held the shared connection for the whole copy.
pub fn query_interactions(
    conn: &rusqlite::Connection,
    session_id: &str,
) -> Result<Vec<InteractionLogRecord>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, COALESCE(session_id,''), COALESCE(interaction_type,''), \
             COALESCE(timestamp,''), COALESCE(actor,''), COALESCE(action_name,''), \
             substr(COALESCE(error_message,''),1,?2), COALESCE(duration_ms,0), \
             substr(COALESCE(input_data,''),1,?3), substr(COALESCE(output_data,''),1,?3), \
             substr(COALESCE(metadata,'{}'),1,4000) \
             FROM interaction_log \
             WHERE session_id = ?1 \
             ORDER BY id DESC LIMIT ?4",
        )
        .map_err(|e| e.to_string())?;

    let records = stmt
        .query_map(
            rusqlite::params![
                session_id,
                ERROR_PREVIEW_CHARS,
                PREVIEW_CHARS,
                INTERACTION_PAGE
            ],
            |row| {
                Ok(InteractionLogRecord {
                    id: row.get(0)?,
                    session_id: row.get(1)?,
                    interaction_type: row.get(2)?,
                    timestamp: row.get(3)?,
                    actor: row.get(4)?,
                    action_name: row.get(5)?,
                    error_message: row.get(6)?,
                    duration_ms: row.get(7)?,
                    input_preview: row.get(8)?,
                    output_preview: row.get(9)?,
                    metadata: row.get(10)?,
                })
            },
        )
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .collect();

    Ok(records)
}

pub(crate) fn list_interactions(
    session_id: String,
    state: tauri::State<'_, crate::AppState>,
) -> Result<Vec<InteractionLogRecord>, String> {
    let db = state.db.lock().map_err(|e| e.to_string())?;
    query_interactions(&db, &session_id)
}

/// One row of the Monitor's detail pane, with the shared prompt head put back
/// in front of the part the row itself stores.
pub(crate) fn interaction_detail(
    db: &rusqlite::Connection,
    id: i64,
) -> Result<InteractionLogDetail, String> {
    let mut stmt = db
        .prepare(
            "SELECT id, COALESCE(session_id,''), COALESCE(interaction_type,''), \
             COALESCE(timestamp,''), COALESCE(actor,''), COALESCE(action_name,''), \
             COALESCE(input_data,''), COALESCE(output_data,''), \
             COALESCE(error_message,''), COALESCE(duration_ms,0), COALESCE(metadata,'{}'), \
             COALESCE(prompt_base,0), input_packed, output_packed \
             FROM interaction_log WHERE id = ?1",
        )
        .map_err(|e| e.to_string())?;

    let (mut detail, base, input_packed, output_packed): (
        InteractionLogDetail,
        i64,
        Option<Vec<u8>>,
        Option<Vec<u8>>,
    ) = stmt
        .query_row(rusqlite::params![id], |row| {
            Ok((
                InteractionLogDetail {
                    id: row.get(0)?,
                    session_id: row.get(1)?,
                    interaction_type: row.get(2)?,
                    timestamp: row.get(3)?,
                    actor: row.get(4)?,
                    action_name: row.get(5)?,
                    input_data: row.get(6)?,
                    output_data: row.get(7)?,
                    error_message: row.get(8)?,
                    duration_ms: row.get(9)?,
                    metadata: row.get(10)?,
                },
                row.get(11)?,
                row.get(12)?,
                row.get(13)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    detail.input_data = unpack_payload(Some(detail.input_data), input_packed);
    detail.output_data = unpack_payload(Some(detail.output_data), output_packed);
    detail.input_data = prompt_text(db, &detail.input_data, base, &detail.metadata);
    Ok(detail)
}

pub(crate) fn get_interaction(
    id: i64,
    state: tauri::State<'_, crate::AppState>,
) -> Result<InteractionLogDetail, String> {
    let db = lock_db(&state);
    interaction_detail(&db, id)
}

// ─── Session report (Monitor → bottom strip) ─────────────────────────────────

/// Interaction types written by the tool dispatch path in `llm_complete`.
/// `mcp_response` is the success row of an MCP call and `mcp_call` its failure
/// row — the naming is historical, so both the membership list and the failure
/// predicate have to spell them out.
const TOOL_INTERACTION_TYPES: &str = "('tool_output','tool_error','mcp_response','mcp_call')";
const TOOL_FAILURE_TYPES: &str = "('tool_error','mcp_call')";

/// How many tools the report's ranking list keeps.
const TOOL_RANKING_LIMIT: usize = 8;

/// One tool's activity inside a session, for the report's ranking list.
#[derive(Debug, Default, Serialize)]
pub struct ToolUsageStat {
    /// Tool name as logged in `action_name`.
    pub name: String,
    pub calls: i64,
    /// Calls that ended in an error row.
    pub failures: i64,
    /// Summed wall clock of those calls.
    pub duration_ms: i64,
}

/// Aggregated analysis of one chat session.
///
/// Token counters read `api_requests` instead of the `interaction_log`
/// metadata: the metadata only carries usage when the provider reported prompt
/// caching, while every successful request stores its usage in `api_requests`.
#[derive(Debug, Default, Serialize)]
pub struct SessionStats {
    pub requests: i64,
    /// Requests that ended with an error row.
    pub failed_requests: i64,
    pub prompt_tokens: i64,
    pub completion_tokens: i64,
    /// Prompt tokens served from the provider cache — the report's "hit" amount.
    pub hit_tokens: i64,
    /// Prompt tokens that had to be processed (`prompt_tokens - hit_tokens`).
    pub miss_tokens: i64,
    /// Requests that reported cache metrics at all. Endpoints without a cache
    /// dialect report nothing, which is not the same as a 0 % hit.
    pub cache_reported_requests: i64,
    /// Requests whose prompt was at least partly served from the cache.
    pub cache_hit_requests: i64,
    /// Prompt tokens of the newest successful request — the context in use.
    pub context_tokens: i64,
    /// Context window of the model behind that request (`0` = unknown).
    pub context_window: i64,
    pub tool_calls: i64,
    pub tool_failures: i64,
    pub llm_errors: i64,
    /// Interaction rows recorded for the session, all types.
    pub interactions: i64,
    pub total_request_ms: i64,
    pub total_tool_ms: i64,
    /// Rounds that reported a thinking phase (the model streamed reasoning
    /// before its answer). Non-thinking models report none — the average must
    /// not be diluted by rounds that never had a thinking phase.
    pub reasoning_requests: i64,
    /// Summed thinking phase over those rounds.
    pub reasoning_ms_total: i64,
    /// Rounds that reported a first-token latency, and its total.
    pub first_token_requests: i64,
    pub first_token_ms_total: i64,
    /// Busiest tools, at most [`TOOL_RANKING_LIMIT`] rows.
    pub tools: Vec<ToolUsageStat>,
}

/// Aggregate the session's request and interaction logs. `context_window` is
/// resolved by the caller — it depends on the configured model, not on the DB.
pub fn session_stats(
    db: &rusqlite::Connection,
    session_id: &str,
    context_window: i64,
) -> Result<SessionStats, String> {
    let mut stats = SessionStats {
        context_window,
        ..Default::default()
    };

    db.query_row(
        "SELECT COUNT(*), \
         COALESCE(SUM(prompt_tokens),0), COALESCE(SUM(completion_tokens),0), \
         COALESCE(SUM(COALESCE(cached_tokens,0)),0), \
         COALESCE(SUM(CASE WHEN cached_tokens IS NOT NULL THEN 1 ELSE 0 END),0), \
         COALESCE(SUM(CASE WHEN cached_tokens > 0 THEN 1 ELSE 0 END),0), \
         COALESCE(SUM(CASE WHEN error IS NOT NULL AND error <> '' THEN 1 ELSE 0 END),0), \
         COALESCE(SUM(duration_ms),0), \
         COALESCE(SUM(CASE WHEN reasoning_ms IS NOT NULL THEN 1 ELSE 0 END),0), \
         COALESCE(SUM(COALESCE(reasoning_ms,0)),0), \
         COALESCE(SUM(CASE WHEN first_token_ms IS NOT NULL THEN 1 ELSE 0 END),0), \
         COALESCE(SUM(COALESCE(first_token_ms,0)),0) \
         FROM api_requests WHERE session_id = ?1",
        rusqlite::params![session_id],
        |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, i64>(5)?,
                row.get::<_, i64>(6)?,
                row.get::<_, i64>(7)?,
                row.get::<_, i64>(8)?,
                row.get::<_, i64>(9)?,
                row.get::<_, i64>(10)?,
                row.get::<_, i64>(11)?,
            ))
        },
    )
    .map(
        |(
            requests,
            prompt,
            completion,
            hit,
            reported,
            hit_requests,
            failed,
            total_ms,
            reasoning_requests,
            reasoning_ms,
            first_token_requests,
            first_token_ms,
        )| {
            stats.requests = requests;
            stats.prompt_tokens = prompt;
            stats.completion_tokens = completion;
            stats.hit_tokens = hit;
            stats.miss_tokens = (prompt - hit).max(0);
            stats.cache_reported_requests = reported;
            stats.cache_hit_requests = hit_requests;
            stats.failed_requests = failed;
            stats.total_request_ms = total_ms;
            stats.reasoning_requests = reasoning_requests;
            stats.reasoning_ms_total = reasoning_ms;
            stats.first_token_requests = first_token_requests;
            stats.first_token_ms_total = first_token_ms;
        },
    )
    .map_err(|e| e.to_string())?;

    // Failed requests store no usage, so the context in use is the prompt of the
    // newest row that actually reported one.
    stats.context_tokens = db
        .query_row(
            "SELECT COALESCE(prompt_tokens,0) FROM api_requests \
             WHERE session_id = ?1 AND prompt_tokens > 0 ORDER BY id DESC LIMIT 1",
            rusqlite::params![session_id],
            |row| row.get(0),
        )
        .unwrap_or(0);

    db.query_row(
        &format!(
            "SELECT COUNT(*), \
             COALESCE(SUM(CASE WHEN interaction_type = 'llm_error' THEN 1 ELSE 0 END),0), \
             COALESCE(SUM(CASE WHEN interaction_type IN {TOOL_INTERACTION_TYPES} THEN 1 ELSE 0 END),0), \
             COALESCE(SUM(CASE WHEN interaction_type IN {TOOL_FAILURE_TYPES} THEN 1 ELSE 0 END),0), \
             COALESCE(SUM(CASE WHEN interaction_type IN {TOOL_INTERACTION_TYPES} \
                 THEN duration_ms ELSE 0 END),0) \
             FROM interaction_log WHERE session_id = ?1"
        ),
        rusqlite::params![session_id],
        |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
            ))
        },
    )
    .map(|(interactions, llm_errors, tool_calls, tool_failures, tool_ms)| {
        stats.interactions = interactions;
        stats.llm_errors = llm_errors;
        stats.tool_calls = tool_calls;
        stats.tool_failures = tool_failures;
        stats.total_tool_ms = tool_ms;
    })
    .map_err(|e| e.to_string())?;

    let mut stmt = db
        .prepare(&format!(
            "SELECT COALESCE(action_name,''), COUNT(*), \
             COALESCE(SUM(CASE WHEN interaction_type IN {TOOL_FAILURE_TYPES} THEN 1 ELSE 0 END),0), \
             COALESCE(SUM(duration_ms),0) \
             FROM interaction_log WHERE session_id = ?1 \
             AND interaction_type IN {TOOL_INTERACTION_TYPES} \
             GROUP BY COALESCE(action_name,'') ORDER BY 2 DESC, 1 ASC LIMIT {TOOL_RANKING_LIMIT}"
        ))
        .map_err(|e| e.to_string())?;
    stats.tools = stmt
        .query_map(rusqlite::params![session_id], |row| {
            Ok(ToolUsageStat {
                name: row.get(0)?,
                calls: row.get(1)?,
                failures: row.get(2)?,
                duration_ms: row.get(3)?,
            })
        })
        .map_err(|e| e.to_string())?
        .filter_map(|row| row.ok())
        .collect();

    Ok(stats)
}

/// Session analysis for the Monitor panel's bottom strip.
pub(crate) fn get_session_stats(
    session_id: String,
    state: tauri::State<'_, crate::AppState>,
) -> Result<SessionStats, String> {
    let (mut stats, model) = {
        let db = lock_db(&state);
        let model: String = db
            .query_row(
                "SELECT COALESCE(model,'') FROM api_requests WHERE session_id = ?1 \
                 AND prompt_tokens > 0 ORDER BY id DESC LIMIT 1",
                rusqlite::params![session_id],
                |row| row.get(0),
            )
            .unwrap_or_default();
        (session_stats(&db, &session_id, 0)?, model)
    };
    // The config guard is taken *after* the database guard is dropped: chat
    // completion holds `config` while it locks `db`, so nesting them the other
    // way round could deadlock two threads.
    stats.context_window = {
        let config = state.config.lock().unwrap();
        let model = if model.is_empty() {
            config.model.clone()
        } else {
            model
        };
        config
            .model_context_lengths
            .get(&model)
            .copied()
            .or_else(|| {
                config
                    .model_metadata
                    .get(&model)
                    .and_then(|meta| meta.context_length)
            })
            .unwrap_or(0) as i64
    };
    Ok(stats)
}

/// The payload budget and the recording gate are process-global (the real call
/// sites have no config handle), so every test that changes one serialises on
/// this lock — including the ones outside this module that assert on what a
/// transcript row keeps.
#[cfg(test)]
pub(crate) static BUDGET_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Wait for [`BUDGET_LOCK`] without dying when an earlier test panicked while
/// holding it: that failure is reported once, by the test that caused it,
/// instead of poisoning every test that runs after it.
#[cfg(test)]
pub(crate) fn budget_guard() -> std::sync::MutexGuard<'static, ()> {
    BUDGET_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_conn() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute(
            "CREATE TABLE history (\
                id INTEGER PRIMARY KEY, \
                session_id TEXT, \
                role TEXT, \
                content TEXT, \
                timestamp DATETIME DEFAULT CURRENT_TIMESTAMP, \
                tool_calls TEXT, \
                reasoning_content TEXT, \
                attachments TEXT, \
                injections TEXT, \
                error TEXT, \
                status TEXT, \
                usage_meta TEXT, \
                tool_calls_packed BLOB, \
                reasoning_packed BLOB\
            )",
            [],
        )
        .unwrap();
        conn.execute(
            "CREATE TABLE session_meta (\
                session_id TEXT PRIMARY KEY, \
                title TEXT, \
                favorite INTEGER NOT NULL DEFAULT 0, \
                archived INTEGER NOT NULL DEFAULT 0, \
                embedded_roles TEXT NOT NULL DEFAULT '', \
                model TEXT NOT NULL DEFAULT ''\
            )",
            [],
        )
        .unwrap();
        conn
    }

    fn insert(conn: &Connection, session_id: &str, role: &str, content: &str) {
        conn.execute(
            "INSERT INTO history (session_id, role, content) VALUES (?1, ?2, ?3)",
            rusqlite::params![session_id, role, content],
        )
        .unwrap();
    }

    /// The session-scoped tables `purge_session_rows` walks, in the shape
    /// `open_db` creates them (only the columns the purge touches).
    fn test_conn_with_session_tables() -> Connection {
        let conn = test_conn();
        for statement in [
            "CREATE TABLE session_summaries (\
                session_id TEXT PRIMARY KEY, summary TEXT NOT NULL)",
            "CREATE TABLE api_requests (\
                id INTEGER PRIMARY KEY, session_id TEXT, \
                timestamp DATETIME DEFAULT CURRENT_TIMESTAMP)",
            "CREATE TABLE interaction_log (\
                id INTEGER PRIMARY KEY, session_id TEXT NOT NULL, \
                timestamp DATETIME DEFAULT CURRENT_TIMESTAMP)",
            "CREATE TABLE agent_missions (\
                mission_id TEXT PRIMARY KEY, session_id TEXT, \
                created_at DATETIME DEFAULT CURRENT_TIMESTAMP)",
            "CREATE TABLE agent_bus_messages (\
                id INTEGER PRIMARY KEY, session_id TEXT NOT NULL, \
                created_at DATETIME DEFAULT CURRENT_TIMESTAMP)",
            "CREATE TABLE agent_tasks (\
                task_id TEXT PRIMARY KEY, mission_id TEXT NOT NULL)",
        ] {
            conn.execute(statement, []).unwrap();
        }
        conn
    }

    /// One row per table for `session`, so a purge can be recognised by the
    /// difference between the two sets.
    fn insert_session_everywhere(conn: &Connection, session: &str) {
        insert(conn, session, "user", "hi");
        conn.execute(
            "INSERT INTO session_meta (session_id) VALUES (?1)",
            rusqlite::params![session],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO session_summaries (session_id, summary) VALUES (?1, 's')",
            rusqlite::params![session],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO api_requests (session_id) VALUES (?1)",
            rusqlite::params![session],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO interaction_log (session_id) VALUES (?1)",
            rusqlite::params![session],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO agent_bus_messages (session_id) VALUES (?1)",
            rusqlite::params![session],
        )
        .unwrap();
        let mission = format!("mission-{session}");
        conn.execute(
            "INSERT INTO agent_missions (mission_id, session_id) VALUES (?1, ?2)",
            rusqlite::params![mission, session],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO agent_tasks (task_id, mission_id) VALUES (?1, ?2)",
            rusqlite::params![format!("task-{session}"), mission],
        )
        .unwrap();
    }

    /// Deleting a conversation must not leave a single row behind — the log
    /// tables and the orchestration records are the ones an older build kept
    /// forever, and they are the bulk of `chat.db`.
    #[test]
    fn purge_session_rows_clears_every_session_table_and_spares_others() {
        let mut conn = test_conn_with_session_tables();
        insert_session_everywhere(&conn, "gone");
        insert_session_everywhere(&conn, "kept");

        let counts = purge_session_rows(&mut conn, "gone").unwrap();
        assert_eq!(counts.history, 1);
        assert_eq!(counts.summaries, 1);
        assert_eq!(counts.meta, 1);
        assert_eq!(counts.requests, 1);
        assert_eq!(counts.interactions, 1);
        assert_eq!(counts.bus_messages, 1);
        assert_eq!(counts.missions, 1);
        assert_eq!(counts.tasks, 1);
        assert_eq!(counts.log_rows(), 2);

        for table in [
            "history",
            "session_meta",
            "session_summaries",
            "api_requests",
            "interaction_log",
            "agent_bus_messages",
        ] {
            let count = |session: &str| -> i64 {
                conn.query_row(
                    &format!("SELECT COUNT(*) FROM {table} WHERE session_id = ?1"),
                    rusqlite::params![session],
                    |row| row.get(0),
                )
                .unwrap()
            };
            assert_eq!(count("gone"), 0, "{table} kept a row of the deleted session");
            assert_eq!(count("kept"), 1, "{table} lost the surviving session's row");
        }

        let surviving: String = conn
            .query_row("SELECT mission_id FROM agent_tasks", [], |row| row.get(0))
            .unwrap();
        assert_eq!(surviving, "mission-kept", "the purge crossed sessions");
        let missions: i64 = conn
            .query_row("SELECT COUNT(*) FROM agent_missions", [], |row| row.get(0))
            .unwrap();
        assert_eq!(missions, 1);
    }

    /// The one-shot repair for rows a pre-fix build left behind: only rows of a
    /// session with no history row *and* older than the grace window go, and a
    /// live session's log is never touched.
    #[test]
    fn prune_orphan_session_rows_spares_live_and_young_rows() {
        let conn = test_conn_with_session_tables();
        insert(&conn, "alive", "user", "still here");
        for (table, session, age) in [
            ("api_requests", "gone", "-2 hours"),
            ("interaction_log", "gone", "-2 hours"),
            ("interaction_log", "starting", "-1 minutes"),
            ("interaction_log", "alive", "-2 hours"),
        ] {
            conn.execute(
                &format!(
                    "INSERT INTO {table} (session_id, timestamp) VALUES (?1, datetime('now', ?2))"
                ),
                rusqlite::params![session, age],
            )
            .unwrap();
        }
        // Orchestration records of the deleted session, plus one of the live one.
        for (mission, session, age) in
            [("m-gone", "gone", "-3 hours"), ("m-alive", "alive", "-3 hours")]
        {
            conn.execute(
                "INSERT INTO agent_missions (mission_id, session_id, created_at) \
                 VALUES (?1, ?2, datetime('now', ?3))",
                rusqlite::params![mission, session, age],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO agent_tasks (task_id, mission_id) VALUES (?1, ?2)",
                rusqlite::params![format!("t-{mission}"), mission],
            )
            .unwrap();
        }

        let removed = prune_orphan_session_rows(&conn, 60).unwrap();
        assert_eq!(removed, 4, "two log rows, one mission, one task");

        let count = |table: &str, session: &str| -> i64 {
            conn.query_row(
                &format!("SELECT COUNT(*) FROM {table} WHERE session_id = ?1"),
                rusqlite::params![session],
                |row| row.get(0),
            )
            .unwrap()
        };
        assert_eq!(count("api_requests", "gone"), 0);
        assert_eq!(count("interaction_log", "gone"), 0);
        assert_eq!(count("interaction_log", "starting"), 1, "young row kept");
        assert_eq!(count("interaction_log", "alive"), 1, "live session kept");
        assert_eq!(count("agent_missions", "gone"), 0);
        assert_eq!(count("agent_missions", "alive"), 1);
        let tasks: i64 = conn
            .query_row("SELECT COUNT(*) FROM agent_tasks", [], |row| row.get(0))
            .unwrap();
        assert_eq!(tasks, 1, "only the live mission's task survives");
    }

    /// Regression: the sidebar must list sessions that start past any fixed
    /// row offset (the old `ORDER BY id ASC LIMIT 500` dropped them).
    #[test]
    fn session_list_is_not_capped_by_row_offset() {
        let conn = test_conn();
        for session in 0..60 {
            for message in 0..12 {
                insert(
                    &conn,
                    &format!("session-{session:02}"),
                    "user",
                    &format!("m{message}"),
                );
            }
        }

        let sessions = query_history_sessions(&conn, None).unwrap();
        assert_eq!(sessions.len(), 60, "every session must be listed");
        assert!(sessions.iter().all(|s| s.message_count == 12));
        assert!(sessions.iter().any(|s| s.session_id == "session-00"));
        assert!(sessions.iter().any(|s| s.session_id == "session-59"));
    }

    /// Sessions are ordered by most recent activity, so a resumed
    /// conversation moves back to the top.
    #[test]
    fn session_list_orders_by_last_activity() {
        let conn = test_conn();
        insert(&conn, "old", "user", "old first");
        insert(&conn, "new", "user", "new first");
        insert(&conn, "old", "assistant", "old resumed");

        let sessions = query_history_sessions(&conn, None).unwrap();
        assert_eq!(
            sessions
                .iter()
                .map(|s| s.session_id.as_str())
                .collect::<Vec<_>>(),
            vec!["old", "new"]
        );
    }

    /// A keyword hit in one message must not shrink the session's count nor
    /// hide the other messages of that session.
    #[test]
    fn keyword_filter_returns_whole_session() {
        let conn = test_conn();
        insert(&conn, "hit", "user", "first message");
        insert(&conn, "hit", "assistant", "buried needle here");
        insert(&conn, "hit", "user", "last message");
        insert(&conn, "miss", "user", "unrelated");

        let sessions = query_history_sessions(&conn, Some("needle")).unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].session_id, "hit");
        assert_eq!(
            sessions[0].message_count, 3,
            "count covers the whole session"
        );

        let messages = query_session_messages(&conn, "hit").unwrap();
        assert_eq!(messages.len(), 3, "opening the session shows every message");
    }

    /// `%` and `_` typed by the user are literal, not wildcards.
    #[test]
    fn keyword_wildcards_are_literal() {
        let conn = test_conn();
        insert(&conn, "literal", "user", "100% done");
        insert(&conn, "other", "user", "nothing to see");

        let sessions = query_history_sessions(&conn, Some("%")).unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].session_id, "literal");
    }

    /// Retrying a failed turn deletes what the attempt produced after the user
    /// message, and nothing else: the retried message itself survives, earlier
    /// turns stay, and another session's history is untouched.
    #[test]
    fn delete_history_after_keeps_the_cutoff_and_other_sessions() {
        let conn = test_conn();
        insert(&conn, "retry", "user", "first question");
        insert(&conn, "retry", "assistant", "first answer");
        insert(&conn, "retry", "user", "retried question");
        insert(&conn, "retry", "assistant", "failed attempt 1");
        insert(&conn, "retry", "assistant", "failed attempt 2");
        insert(&conn, "other", "user", "other question");
        insert(&conn, "other", "assistant", "other answer");

        let cutoff: i64 = conn
            .query_row(
                "SELECT id FROM history WHERE session_id = 'retry' AND content = 'retried question'",
                [],
                |row| row.get(0),
            )
            .unwrap();

        let removed = delete_history_after(&conn, "retry", cutoff).unwrap();
        assert_eq!(removed, 2, "both failed assistant rows are removed");

        let kept = query_session_messages(&conn, "retry").unwrap();
        assert_eq!(kept.len(), 3, "earlier turns and the retried message stay");
        assert_eq!(kept[2].content, "retried question");
        assert_eq!(
            query_session_messages(&conn, "other").unwrap().len(),
            2,
            "another session is never touched"
        );
    }

    /// The list payload carries a title snippet only — never the full row.
    #[test]
    fn session_list_extracts_title_text_from_multimodal_content() {
        let conn = test_conn();
        let multimodal = r#"[{"type":"image_url","image_url":{"url":"data:image/png;base64,AAAA"}},{"type":"text","text":"describe this chart"}]"#;
        insert(&conn, "multi", "user", multimodal);
        insert(&conn, "multi", "assistant", "a chart");
        insert(&conn, "plain", "user", "plain title");

        let sessions = query_history_sessions(&conn, None).unwrap();
        let multi = sessions.iter().find(|s| s.session_id == "multi").unwrap();
        assert_eq!(multi.first_user_content, "describe this chart");
        assert!(
            !multi.first_user_content.contains("base64"),
            "base64 payloads must not leak into the sidebar payload"
        );

        let plain = sessions.iter().find(|s| s.session_id == "plain").unwrap();
        assert_eq!(plain.first_user_content, "plain title");
    }

    /// The title snippet is clamped so a huge first message cannot bloat the
    /// session list.
    #[test]
    fn session_list_clamps_title_snippet() {
        let conn = test_conn();
        insert(&conn, "long", "user", &"x".repeat(5_000));

        let sessions = query_history_sessions(&conn, None).unwrap();
        assert_eq!(
            sessions[0].first_user_content.chars().count(),
            SESSION_TITLE_SNIPPET_CHARS
        );
    }

    /// Regression: opening a session must load all of its messages, even when
    /// the session alone exceeds the old global 500-row window.
    #[test]
    fn session_messages_load_completely_beyond_500_rows() {
        let conn = test_conn();
        for i in 0..550 {
            insert(&conn, "big", "user", &format!("message {i}"));
        }
        for i in 0..40 {
            insert(&conn, "small", "user", &format!("other {i}"));
        }

        let messages = query_session_messages(&conn, "big").unwrap();
        assert_eq!(messages.len(), 550);
        assert_eq!(messages.first().unwrap().content, "message 0");
        assert_eq!(messages.last().unwrap().content, "message 549");
    }

    #[test]
    fn escape_like_escapes_wildcards_and_backslash() {
        assert_eq!(escape_like("100%"), "100\\%");
        assert_eq!(escape_like("a_b"), "a\\_b");
        assert_eq!(escape_like("c\\d"), "c\\\\d");
    }

    #[test]
    fn prune_old_logs_drops_expired_rows_and_keeps_history() {
        let conn = test_conn();
        conn.execute(
            "CREATE TABLE api_requests (id INTEGER PRIMARY KEY, timestamp DATETIME)",
            [],
        )
        .unwrap();
        conn.execute(
            "CREATE TABLE interaction_log (id INTEGER PRIMARY KEY, timestamp DATETIME)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO api_requests (timestamp) VALUES (datetime('now', '-100 days'))",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO api_requests (timestamp) VALUES (datetime('now', '-10 days'))",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO interaction_log (timestamp) VALUES (datetime('now', '-200 days'))",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO interaction_log (timestamp) VALUES (datetime('now'))",
            [],
        )
        .unwrap();
        insert(&conn, "keep", "user", "conversation must survive");

        let removed = prune_old_logs(&conn, 90).unwrap();
        assert_eq!(removed, 2, "one expired row per log table");

        let count = |table: &str| {
            conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap()
        };
        assert_eq!(count("api_requests"), 1);
        assert_eq!(count("interaction_log"), 1);
        assert_eq!(
            query_session_messages(&conn, "keep").unwrap().len(),
            1,
            "history must never be pruned by the log retention"
        );
    }

    /// Mid-turn injections ride on the assistant row (`history.injections`), so
    /// the column must survive the full save → load round trip; the UI parses
    /// it straight back into the transcript.
    #[test]
    fn session_messages_round_trip_mid_turn_injections() {
        let conn = test_conn();
        let stored = r#"[{"id":"inj-1","text":"build finished","created_at_ms":1700000000000}]"#;
        conn.execute(
            "INSERT INTO history (session_id, role, content, injections) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params!["s", "assistant", "done", stored],
        )
        .unwrap();

        let messages = query_session_messages(&conn, "s").unwrap();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].injections.as_deref(), Some(stored));
    }

    /// Partial turns persist their visible output together with the UI-only
    /// error/status so a reload can keep the reply and offer continuation,
    /// while the error text stays out of the model context.
    #[test]
    fn partial_assistant_rows_round_trip_error_and_status() {
        let conn = test_conn();
        conn.execute(
            "INSERT INTO history (session_id, role, content, reasoning_content, error, status) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![
                "s",
                "assistant",
                "partial answer",
                "partial thought",
                "rate limited",
                "error"
            ],
        )
        .unwrap();

        let messages = query_session_messages(&conn, "s").unwrap();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].content, "partial answer");
        assert_eq!(messages[0].reasoning_content.as_deref(), Some("partial thought"));
        assert_eq!(messages[0].error.as_deref(), Some("rate limited"));
        assert_eq!(messages[0].status.as_deref(), Some("error"));
    }

    #[test]
    fn prune_old_logs_is_a_no_op_for_nonpositive_window() {
        let conn = test_conn();
        conn.execute(
            "CREATE TABLE api_requests (id INTEGER PRIMARY KEY, timestamp DATETIME)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO api_requests (timestamp) VALUES (datetime('now', '-999 days'))",
            [],
        )
        .unwrap();

        assert_eq!(prune_old_logs(&conn, 0).unwrap(), 0);
        assert_eq!(
            conn.query_row("SELECT COUNT(*) FROM api_requests", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            1
        );
    }

    /// A log table with the columns `save_interaction_log` writes.
    fn test_conn_with_log() -> Connection {
        let conn = test_conn();
        conn.execute(
            "CREATE TABLE interaction_log (\
                id INTEGER PRIMARY KEY, session_id TEXT NOT NULL, interaction_type TEXT, \
                actor TEXT, action_name TEXT, input_data TEXT, output_data TEXT, \
                error_message TEXT, duration_ms INTEGER, metadata TEXT, prompt_base INTEGER, \
                input_packed BLOB, output_packed BLOB, \
                timestamp DATETIME DEFAULT CURRENT_TIMESTAMP)",
            [],
        )
        .unwrap();
        conn
    }

    /// The prompt a log row really holds, with its deflated payload unpacked.
    fn stored_text(conn: &Connection, id: i64) -> String {
        let (head, packed): (String, Option<Vec<u8>>) = conn
            .query_row(
                "SELECT COALESCE(input_data,''), input_packed FROM interaction_log \
                 WHERE id = ?1",
                rusqlite::params![id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        unpack_payload(Some(head), packed)
    }

    /// A reasoning block and a tool-call list are deflated into the blob beside
    /// the row, and the transcript reader hands back exactly what was stored.
    #[test]
    fn transcript_payloads_are_deflated_and_read_back_verbatim() {
        let conn = test_conn();
        let reasoning = "thinking about the file layout\n".repeat(800);
        let tool_calls = format!("[{}]", r#"{"name":"read_file"}"#.repeat(400));
        conn.execute(
            "INSERT INTO history (session_id, role, content, tool_calls, reasoning_content) \
             VALUES ('chat-deflate', 'assistant', 'done', ?1, ?2)",
            rusqlite::params![tool_calls, reasoning],
        )
        .unwrap();

        assert_eq!(pack_history_payloads(&conn, PACK_MIN_BYTES).unwrap(), 1);
        assert_eq!(
            pack_history_payloads(&conn, PACK_MIN_BYTES).unwrap(),
            0,
            "a second run is a no-op"
        );

        let (head, packed): (String, Option<Vec<u8>>) = conn
            .query_row(
                "SELECT reasoning_content, reasoning_packed FROM history \
                 WHERE session_id = 'chat-deflate'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert!(packed.is_some(), "the reasoning block is deflated");
        assert!(head.chars().count() <= PACK_HEAD_CHARS);
        assert!(
            head.len() < reasoning.len(),
            "the column keeps a head, not the text"
        );

        let messages = query_session_messages(&conn, "chat-deflate").unwrap();
        assert_eq!(messages.len(), 1);
        assert_eq!(
            messages[0].reasoning_content.as_deref(),
            Some(reasoning.as_str()),
            "the reader inflates the blob back to the exact text"
        );
        assert_eq!(messages[0].tool_calls.as_deref(), Some(tool_calls.as_str()));
    }

    /// A field that was never set stays NULL, and an empty one is not worth a
    /// blob.
    #[test]
    fn an_empty_transcript_field_stays_plain() {
        assert_eq!(packed_optional(None), (None, None));
        let (head, packed) = packed_optional(Some(""));
        assert_eq!(head.as_deref(), Some(""));
        assert!(packed.is_none());
    }

    /// A round appends to the round before it, so only the appended text is
    /// stored; the detail view still returns the whole prompt.
    #[test]
    fn prompt_rounds_store_only_their_increment() {
        let _guard = budget_guard();
        let conn = test_conn_with_log();
        set_log_interactions(true);
        set_log_payload_max_kb(DEFAULT_LOG_PAYLOAD_MAX_KB);
        forget_prompt_tails();

        let head = "S".repeat(20_000);
        let first = format!("{head}round one");
        let second = format!("{first} and round two");
        let third = format!("{second} and round three");
        for text in [&first, &second, &third] {
            save_interaction_log(
                &conn,
                "chat-share",
                "llm_api",
                "model",
                "chat_completion",
                text,
                "",
                None,
                1,
                None,
            )
            .unwrap();
        }

        let rows: Vec<(i64, String, i64)> = {
            let mut stmt = conn
                .prepare(
                    "SELECT id, input_data, COALESCE(prompt_base,0) FROM interaction_log \
                     ORDER BY id",
                )
                .unwrap();
            let rows = stmt
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
                .unwrap();
            rows.map(Result::unwrap).collect()
        };

        assert_eq!(
            stored_text(&conn, rows[0].0),
            first,
            "the first round is the anchor, deflated"
        );
        assert_eq!(rows[0].2, 0);
        assert_eq!(rows[1].1, " and round two", "only the new text is stored");
        assert_eq!(rows[1].2, rows[0].0, "the second round continues the first");
        assert_eq!(rows[2].1, " and round three");
        assert_eq!(rows[2].2, rows[1].0, "the chain grows by one row per round");
        assert_eq!(
            interaction_detail(&conn, rows[2].0).unwrap().input_data,
            third,
            "the reader walks the chain back to the anchor"
        );
        set_log_interactions(false);
    }

    /// A big payload moves into a blob: the text column keeps a readable head,
    /// the deflated rest lives beside the row, and the detail view returns the
    /// whole text again.
    #[test]
    fn big_payloads_are_stored_deflated() {
        let _guard = budget_guard();
        let conn = test_conn_with_log();
        set_log_interactions(true);
        set_log_payload_max_kb(DEFAULT_LOG_PAYLOAD_MAX_KB);

        // Under the 32 KiB budget, so the payload reaches the reader whole; well
        // over `PACK_MIN_BYTES`, so it is deflated.
        let body = "the model saw this line\n".repeat(800);
        save_interaction_log(
            &conn,
            "chat-pack",
            "tool_output",
            "tool_executor",
            "read_file",
            "{\"path\":\"a.txt\"}",
            &body,
            None,
            5,
            None,
        )
        .unwrap();

        let (head, packed, out_head, out_packed): (
            String,
            Option<Vec<u8>>,
            String,
            Option<Vec<u8>>,
        ) = conn
            .query_row(
                "SELECT COALESCE(input_data,''), input_packed, COALESCE(output_data,''), \
                 output_packed FROM interaction_log WHERE session_id = 'chat-pack'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .unwrap();
        assert!(packed.is_none(), "the small argument payload stays plain");
        assert!(out_packed.is_some(), "the tool output is deflated");
        assert!(out_head.chars().count() <= PACK_HEAD_CHARS);
        assert!(
            out_head.len() < body.len(),
            "the column keeps a head, not the payload"
        );
        assert_eq!(head, "{\"path\":\"a.txt\"}");

        let id: i64 = conn
            .query_row(
                "SELECT id FROM interaction_log WHERE session_id = 'chat-pack'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(
            interaction_detail(&conn, id).unwrap().output_data,
            body,
            "the reader unpacks the blob"
        );
        set_log_interactions(false);
    }

    /// The maintenance pass deflates what is already on disk, and a second run
    /// has nothing left to do.
    #[test]
    fn pack_log_payloads_rewrites_rows_already_on_disk() {
        let conn = test_conn_with_log();
        let body = "x".repeat(8_000);
        conn.execute(
            "INSERT INTO interaction_log \
             (session_id, interaction_type, actor, action_name, input_data, output_data, metadata) \
             VALUES ('old-pack', 'llm_api', 'model', 'chat_completion', ?1, '', '{}')",
            rusqlite::params![body],
        )
        .unwrap();
        assert_eq!(pack_log_payloads(&conn, 0).unwrap(), 1);
        let id: i64 = conn
            .query_row("SELECT MAX(id) FROM interaction_log", [], |row| row.get(0))
            .unwrap();
        assert_eq!(stored_text(&conn, id), body, "nothing is lost");
        assert_eq!(
            pack_log_payloads(&conn, 0).unwrap(),
            0,
            "a row that already has its blob is left alone"
        );
    }

    /// The payload window drops the blob as well: a deflated payload is part of
    /// the text, not a copy that outlives the prune.
    #[test]
    fn payload_pruning_drops_the_blob_too() {
        let conn = test_conn_with_log();
        let body = "y".repeat(8_000);
        conn.execute(
            "INSERT INTO interaction_log \
             (session_id, interaction_type, actor, action_name, input_data, output_data, \
             metadata, timestamp) \
             VALUES ('old-prune', 'tool_output', 'tool_executor', 'read_file', '', ?1, '{}', \
             datetime('now','-40 days'))",
            rusqlite::params![body],
        )
        .unwrap();
        assert_eq!(pack_log_payloads(&conn, 0).unwrap(), 1);
        let id: i64 = conn
            .query_row("SELECT MAX(id) FROM interaction_log", [], |row| row.get(0))
            .unwrap();
        let packed: Option<Vec<u8>> = conn
            .query_row(
                "SELECT output_packed FROM interaction_log WHERE id = ?1",
                rusqlite::params![id],
                |row| row.get(0),
            )
            .unwrap();
        assert!(packed.is_some(), "the row is packed before the prune");

        assert_eq!(prune_log_payloads(&conn, 30).unwrap(), 1);
        let (packed, head): (Option<Vec<u8>>, String) = conn
            .query_row(
                "SELECT output_packed, COALESCE(output_data,'') FROM interaction_log \
                 WHERE id = ?1",
                rusqlite::params![id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert!(packed.is_none(), "the blob goes with the text");
        assert!(head.is_empty());
    }

    /// Expired rows keep everything the Monitor counts and lose only the text:
    /// the row, its type, actor and duration stay, and the size + fingerprint
    /// the write path recorded in `metadata` survive the pruning.
    #[test]
    fn payload_pruning_keeps_the_row_and_its_numbers() {
        let _guard = budget_guard();
        let conn = test_conn_with_log();
        set_log_interactions(true);
        set_log_payload_max_kb(DEFAULT_LOG_PAYLOAD_MAX_KB);
        forget_prompt_tails();

        let prompt = format!("PROMPT-{}", "p".repeat(16 * 1024));
        save_interaction_log(
            &conn,
            "chat-old",
            "llm_api",
            "model",
            "chat_completion",
            &prompt,
            "ANSWER",
            None,
            1234,
            Some(r#"{"round":7}"#),
        )
        .unwrap();
        conn.execute(
            "UPDATE interaction_log SET timestamp = datetime('now', '-20 days')",
            [],
        )
        .unwrap();

        assert!(
            prunable_payload_bytes(&conn, 14) > 0,
            "the text counts as droppable"
        );
        assert_eq!(prune_log_payloads(&conn, 14).unwrap(), 1);

        let (input, output, actor, duration, metadata): (String, String, String, i64, String) = conn
            .query_row(
                "SELECT input_data, output_data, actor, duration_ms, metadata FROM interaction_log",
                [],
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
            .unwrap();
        assert_eq!(input, "", "the prompt text is gone");
        assert_eq!(output, "", "the response text is gone");
        assert_eq!(actor, "model", "the row is still the row");
        assert_eq!(duration, 1234);
        let metadata: serde_json::Value = serde_json::from_str(&metadata).unwrap();
        assert_eq!(metadata["payload_pruned"], serde_json::json!(true));
        assert_eq!(
            metadata["round"],
            serde_json::json!(7),
            "the row's own metadata survives"
        );
        assert_eq!(
            metadata["payload"]["input_chars"],
            serde_json::json!(prompt.chars().count()),
            "how big the round was is still readable"
        );

        assert_eq!(prunable_payload_bytes(&conn, 14), 0, "nothing left to drop");
        assert_eq!(
            prune_log_payloads(&conn, 0).unwrap(),
            0,
            "0 keeps the text for as long as the row lives"
        );
        set_log_interactions(false);
    }

    /// Pruning an anchor detaches the round that continued it, so a surviving
    /// row never claims to continue text that is gone.
    #[test]
    fn pruning_an_anchor_detaches_the_round_after_it() {
        let _guard = budget_guard();
        let conn = test_conn_with_log();
        set_log_interactions(true);
        set_log_payload_max_kb(DEFAULT_LOG_PAYLOAD_MAX_KB);
        forget_prompt_tails();

        let head = "S".repeat(4_000);
        let first = format!("{head}round one");
        let second = format!("{first} and round two");
        for text in [&first, &second] {
            save_interaction_log(
                &conn,
                "chat-detach",
                "llm_api",
                "model",
                "chat_completion",
                text,
                "",
                None,
                1,
                None,
            )
            .unwrap();
        }
        let ids: Vec<i64> = {
            let mut stmt = conn
                .prepare("SELECT id FROM interaction_log ORDER BY id")
                .unwrap();
            let rows = stmt.query_map([], |row| row.get(0)).unwrap();
            rows.map(Result::unwrap).collect()
        };
        let (first_id, second_id) = (ids[0], ids[1]);
        assert_ne!(
            conn.query_row(
                "SELECT COALESCE(prompt_base,0) FROM interaction_log WHERE id = ?1",
                rusqlite::params![second_id],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
            0,
            "the second round continues the first"
        );

        // Only the first round is old enough to lose its text.
        conn.execute(
            "UPDATE interaction_log SET timestamp = datetime('now', '-20 days') WHERE id = ?1",
            rusqlite::params![first_id],
        )
        .unwrap();
        assert_eq!(prune_log_payloads(&conn, 14).unwrap(), 1);

        let (base, part): (i64, String) = conn
            .query_row(
                "SELECT COALESCE(prompt_base,0), input_data FROM interaction_log WHERE id = ?1",
                rusqlite::params![second_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(base, 0, "it stops pointing at an emptied anchor");
        assert_eq!(part, " and round two");
        assert_eq!(
            interaction_detail(&conn, second_id).unwrap().input_data,
            " and round two",
            "the surviving round still reads back what it kept"
        );
        set_log_interactions(false);
    }

    /// The chain is bounded: past `PROMPT_CHAIN_MAX` a round anchors again, so
    /// reading a row never walks further than that.
    #[test]
    fn the_chain_anchors_again_past_the_limit() {
        let _guard = budget_guard();
        let conn = test_conn_with_log();
        set_log_interactions(true);
        set_log_payload_max_kb(DEFAULT_LOG_PAYLOAD_MAX_KB);
        forget_prompt_tails();

        let mut text = "H".repeat(4_000);
        for round in 0..PROMPT_CHAIN_MAX + 2 {
            text.push_str(&format!("\nround {round}"));
            save_interaction_log(
                &conn,
                "chat-deep",
                "llm_api",
                "model",
                "chat_completion",
                &text,
                "",
                None,
                1,
                None,
            )
            .unwrap();
        }

        let bases: Vec<i64> = {
            let mut stmt = conn
                .prepare("SELECT COALESCE(prompt_base,0) FROM interaction_log ORDER BY id")
                .unwrap();
            let rows = stmt.query_map([], |row| row.get(0)).unwrap();
            rows.map(Result::unwrap).collect()
        };
        assert_eq!(bases[0], 0, "the first round anchors");
        assert_ne!(bases[PROMPT_CHAIN_MAX], 0, "the chain reaches the limit");
        assert_eq!(
            bases[PROMPT_CHAIN_MAX + 1],
            0,
            "the round past the limit anchors again"
        );
        let last: i64 = conn
            .query_row("SELECT MAX(id) FROM interaction_log", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert!(interaction_detail(&conn, last)
            .unwrap()
            .input_data
            .starts_with('H'));
        set_log_interactions(false);
    }

    /// A changed prefix (a skill block, a new summary) starts a new anchor
    /// instead of appending to a head that no longer matches.
    #[test]
    fn changed_prompt_head_starts_a_new_anchor() {
        let _guard = budget_guard();
        let conn = test_conn_with_log();
        set_log_interactions(true);
        set_log_payload_max_kb(DEFAULT_LOG_PAYLOAD_MAX_KB);
        forget_prompt_tails();

        let a = format!("{}round one", "A".repeat(20_000));
        let b = format!("{}round two", "B".repeat(20_000));
        for text in [&a, &b] {
            save_interaction_log(
                &conn,
                "chat-head-change",
                "llm_api",
                "model",
                "chat_completion",
                text,
                "",
                None,
                1,
                None,
            )
            .unwrap();
        }
        let (base, id): (i64, i64) = conn
            .query_row(
                "SELECT COALESCE(prompt_base,0), id FROM interaction_log \
                 ORDER BY id DESC LIMIT 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(base, 0);
        assert_eq!(
            stored_text(&conn, id),
            b,
            "a changed prefix is a new anchor, and its blob unpacks to it"
        );
        assert_eq!(interaction_detail(&conn, id).unwrap().input_data, b);
        set_log_interactions(false);
    }

    /// Rows written before `prompt_base` existed carry their own prompt and
    /// must keep reading back unchanged.
    #[test]
    fn rows_without_a_base_read_back_unchanged() {
        let _guard = budget_guard();
        let conn = test_conn_with_log();
        forget_prompt_tails();
        conn.execute(
            "INSERT INTO interaction_log (session_id, interaction_type, input_data, output_data) \
             VALUES ('legacy','llm_api','legacy prompt','answer')",
            [],
        )
        .unwrap();
        let detail = interaction_detail(&conn, 1).unwrap();
        assert_eq!(detail.input_data, "legacy prompt");
        assert_eq!(detail.output_data, "answer");
    }

    /// The maintenance pass gives old rows the same saving: the second round of
    /// a stored conversation keeps only what it added, and reading it back still
    /// yields what was written.
    #[test]
    fn chain_prompt_rows_rewrites_rows_already_on_disk() {
        let _guard = budget_guard();
        let conn = test_conn_with_log();
        forget_prompt_tails();
        let head = "H".repeat(20_000);
        let first = format!("{head}round one");
        let second = format!("{first} and round two");
        for text in [&first, &second] {
            conn.execute(
                "INSERT INTO interaction_log (session_id, interaction_type, input_data, output_data) \
                 VALUES ('old-chat','llm_api',?1,'')",
                rusqlite::params![text],
            )
            .unwrap();
        }

        assert_eq!(chain_prompt_rows(&conn, DEFAULT_LOG_PAYLOAD_MAX_KB).unwrap(), 1);
        assert_eq!(
            chain_prompt_rows(&conn, DEFAULT_LOG_PAYLOAD_MAX_KB).unwrap(),
            0,
            "a second pass has nothing left to do"
        );
        assert_eq!(interaction_detail(&conn, 2).unwrap().input_data, second);
        assert_eq!(interaction_detail(&conn, 1).unwrap().input_data, first);
    }

    fn stored_log_row(conn: &Connection) -> (String, String, String) {
        conn.query_row(
            "SELECT input_data, output_data, COALESCE(metadata, '{}') \
             FROM interaction_log ORDER BY id LIMIT 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap()
    }

    /// A mission's calls land in the same table as the main chat's, under the
    /// parent session and with the agent in `actor`: that is what makes the
    /// Monitor list them and the session report count them.
    #[test]
    fn agent_tool_log_reuses_the_dispatch_vocabulary() {
        let _guard = budget_guard();
        let conn = test_conn_with_log();
        set_log_interactions(true);
        set_log_payload_max_kb(DEFAULT_LOG_PAYLOAD_MAX_KB);
        let base = AgentToolLog {
            session_id: "chat-1",
            agent_name: "researcher",
            mission_id: "m-1",
            task_id: "t-1",
            tool: "file_actions",
            input: r#"{"action":"read","path":"a.rs"}"#,
            output: "line one\nline two",
            failed: false,
            is_mcp: false,
            duration_ms: 12,
        };
        save_agent_tool_log(&conn, &base);
        save_agent_tool_log(
            &conn,
            &AgentToolLog {
                tool: "srv__search",
                output: "Error: boom",
                failed: true,
                is_mcp: true,
                ..base
            },
        );

        let rows: Vec<(String, String, String, String, String, String)> = conn
            .prepare(
                "SELECT session_id, interaction_type, actor, action_name, \
                 COALESCE(error_message,''), COALESCE(metadata,'{}') \
                 FROM interaction_log ORDER BY id",
            )
            .unwrap()
            .query_map([], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            })
            .unwrap()
            .filter_map(Result::ok)
            .collect();

        assert_eq!(rows.len(), 2);
        // A successful tool call keeps no error text, and the actor names the
        // mission's agent while the session stays the parent conversation.
        assert_eq!(rows[0].0, "chat-1");
        assert_eq!(rows[0].1, "tool_output");
        assert_eq!(rows[0].2, "agent:researcher");
        assert_eq!(rows[0].3, "file_actions");
        assert_eq!(rows[0].4, "");
        // An MCP failure is `mcp_call` — the same type the main chat writes, so
        // `TOOL_FAILURE_TYPES` counts it.
        assert_eq!(rows[1].1, "mcp_call");
        assert_eq!(rows[1].3, "srv__search");
        assert_eq!(rows[1].4, "Error: boom");
        assert!(rows[1].5.contains("\"mission_id\":\"m-1\""), "{}", rows[1].5);
        assert!(rows[1].5.contains("\"task_id\":\"t-1\""), "{}", rows[1].5);

        set_log_interactions(false);
    }

    /// One `llm_api` row holds a whole prompt. The budget keeps its head and
    /// tail and moves the real size + fingerprint into the metadata, so a
    /// capped row stays explainable instead of looking like a cut request.
    #[test]
    fn save_interaction_log_caps_the_payload_but_keeps_its_fingerprint() {
        let _guard = budget_guard();
        let conn = test_conn_with_log();
        forget_prompt_tails();
        let body = format!("HEAD-{}-TAIL", "x".repeat(8 * 1024));
        set_log_interactions(true);

        set_log_payload_max_kb(1);
        save_interaction_log(
            &conn,
            "s",
            "llm_api",
            "m",
            "chat_completion",
            &body,
            "",
            None,
            1,
            None,
        )
        .unwrap();
        set_log_payload_max_kb(DEFAULT_LOG_PAYLOAD_MAX_KB);

        let (stored, _, metadata) = stored_log_row(&conn);
        assert!(
            stored.len() < body.len() / 4,
            "the body is cut down: {} bytes",
            stored.len()
        );
        assert!(stored.starts_with("HEAD-"), "head survives");
        assert!(stored.ends_with("-TAIL"), "tail survives");
        assert!(stored.contains("chars cut from the log"));

        let meta: serde_json::Value = serde_json::from_str(&metadata).unwrap();
        let payload = &meta["payload"];
        assert_eq!(payload["input_cut"], serde_json::json!(true));
        assert_eq!(payload["cap_kb"], serde_json::json!(1));
        assert_eq!(
            payload["input_chars"],
            serde_json::json!(body.chars().count()),
            "the real size survives the cut"
        );
        assert_eq!(
            payload["input_fnv1a"],
            serde_json::json!(payload_fingerprint(&body)),
            "the fingerprint identifies the full payload"
        );
    }

    /// "Record interactions" is opt-in because one row carries the whole
    /// prompt of the round it belongs to. With it off the write path must not
    /// touch `interaction_log` at all; with it on the row must land unchanged.
    #[test]
    fn interaction_log_gate_stops_writes_and_resumes_them() {
        let _guard = budget_guard();
        let previous = log_interactions();
        let conn = test_conn_with_log();

        set_log_interactions(false);
        save_interaction_log(
            &conn,
            "s",
            "llm_api",
            "m",
            "chat_completion",
            "off",
            "",
            None,
            1,
            None,
        )
        .unwrap();
        let stored: i64 = conn
            .query_row("SELECT COUNT(*) FROM interaction_log", [], |row| row.get(0))
            .unwrap();
        assert_eq!(stored, 0, "recording is off: no row is written");

        set_log_interactions(true);
        save_interaction_log(
            &conn,
            "s",
            "llm_api",
            "m",
            "chat_completion",
            "on",
            "",
            None,
            1,
            None,
        )
        .unwrap();
        let stored: i64 = conn
            .query_row("SELECT COUNT(*) FROM interaction_log", [], |row| row.get(0))
            .unwrap();
        assert_eq!(stored, 1, "recording is on: the row is written");

        set_log_interactions(previous);
    }

    /// A `VACUUM` copies the whole file, so it must be skipped when there is
    /// nothing to give back: a 525 MB database that already follows the budget
    /// measured 5.2 s of rewrite for 0 bytes reclaimed.
    #[test]
    fn startup_vacuum_needs_something_to_reclaim() {
        // Pruning and payload shrinking only move pages onto the free list, so
        // "size is big" and "there are free pages" are the two reasons to rewrite.
        assert!(
            !should_startup_vacuum(0, 0, 32, 0),
            "a small file with no free pages is not worth copying"
        );
        assert!(
            !should_startup_vacuum(STARTUP_MAINTENANCE_MIN_BYTES, 0, 0, 0),
            "an unlimited budget means there is nothing to shrink either"
        );
        assert!(
            should_startup_vacuum(STARTUP_MAINTENANCE_MIN_BYTES, 0, 32, 0),
            "a large file is worth compacting"
        );
        assert!(
            should_startup_vacuum(0, STARTUP_VACUUM_MIN_RECLAIM_BYTES, 32, 0),
            "free pages are worth giving back"
        );
        assert!(
            should_startup_vacuum(0, STARTUP_VACUUM_MIN_RECLAIM_BYTES, 0, 0),
            "free pages are worth giving back even with an unlimited budget"
        );
        assert!(
            should_startup_vacuum(0, 0, 0, MIN_AUTO_VACUUM_BYTES),
            "expired payload text is worth rewriting the file for"
        );
        assert!(
            !should_startup_vacuum(0, 0, 32, MIN_AUTO_VACUUM_BYTES - 1),
            "a few expired rows are not"
        );
    }

    /// The quit-time purge drops the log rows of a conversation that no longer
    /// has history, and keeps the ones a restart can still open — those carry
    /// the token/context stats the monitor shows.
    #[test]
    fn quit_purge_keeps_live_conversations_and_drops_deleted_ones() {
        let dir = std::env::temp_dir().join(format!(
            "chat-purge-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("chat.db");
        {
            let conn = Connection::open(&path).unwrap();
            for table in ["history", "interaction_log", "api_requests"] {
                conn.execute(
                    &format!("CREATE TABLE {table} (id INTEGER PRIMARY KEY, session_id TEXT)"),
                    [],
                )
                .unwrap();
            }
            // `live` still has history; `gone` was deleted, and one row never
            // had a session at all.
            conn.execute("INSERT INTO history (session_id) VALUES ('live')", [])
                .unwrap();
            conn.execute(
                "INSERT INTO interaction_log (session_id) \
                 VALUES ('live'), ('gone'), ('gone'), (NULL)",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO api_requests (session_id) \
                 VALUES ('live'), ('live'), ('gone')",
                [],
            )
            .unwrap();
        }

        let outcome = purge_orphaned_logs_at(&path).unwrap();
        assert_eq!(
            outcome.removed_interactions, 3,
            "two rows of the deleted conversation and the session-less one"
        );
        assert_eq!(outcome.removed_api_requests, 1);

        let conn = Connection::open(&path).unwrap();
        let kept: i64 = conn
            .query_row(
                "SELECT (SELECT COUNT(*) FROM interaction_log) \
                 + (SELECT COUNT(*) FROM api_requests)",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(kept, 3, "the live conversation keeps every row it wrote");
        let history: i64 = conn
            .query_row("SELECT COUNT(*) FROM history", [], |row| row.get(0))
            .unwrap();
        assert_eq!(history, 1, "history itself is never touched");
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A payload inside the budget is stored verbatim, metadata included: the
    /// cap must not add a byte to the common (small) row.
    #[test]
    fn save_interaction_log_keeps_small_payloads_verbatim() {
        let _guard = budget_guard();
        let conn = test_conn_with_log();
        forget_prompt_tails();
        set_log_interactions(true);
        save_interaction_log(
            &conn,
            "s",
            "tool",
            "tools",
            "read",
            "{\"path\":\"a\"}",
            "ok",
            None,
            3,
            Some("{\"k\":1}"),
        )
        .unwrap();
        let (input, output, metadata) = stored_log_row(&conn);
        assert_eq!(input, "{\"path\":\"a\"}");
        assert_eq!(output, "ok");
        assert_eq!(metadata, "{\"k\":1}", "small payloads pay no metadata tax");
    }

    /// Rows written before the budget existed are rewritten in place: the row
    /// count and every small row are untouched, only the middle of an oversized
    /// payload goes away (and a second run has nothing left to do).
    #[test]
    fn shrink_log_payloads_rewrites_oversized_rows_only() {
        let _guard = budget_guard();
        let conn = test_conn_with_log();
        forget_prompt_tails();
        let big = format!("HEAD{}-TAIL", "y".repeat(64 * 1024));
        conn.execute(
            "INSERT INTO interaction_log \
             (session_id, interaction_type, input_data, output_data, metadata) \
             VALUES ('s', 'llm_api', ?1, '', '{}')",
            rusqlite::params![big],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO interaction_log \
             (session_id, interaction_type, input_data, output_data, metadata) \
             VALUES ('s', 'tool', 'small', 'small', '{}')",
            [],
        )
        .unwrap();

        assert_eq!(
            shrink_log_payloads(&conn, 1).unwrap(),
            1,
            "only the oversized row is rewritten"
        );

        let rows: Vec<(String, String)> = {
            let mut stmt = conn
                .prepare(
                    "SELECT input_data, COALESCE(metadata, '{}') \
                     FROM interaction_log ORDER BY id",
                )
                .unwrap();
            let mapped = stmt
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .unwrap();
            mapped.filter_map(Result::ok).collect()
        };
        assert_eq!(rows.len(), 2, "a rewrite never deletes a row");
        assert!(rows[0].0.starts_with("HEAD"));
        assert!(rows[0].0.ends_with("-TAIL"));
        assert!(rows[0].0.contains("chars cut from the log"));
        assert_eq!(rows[1].0, "small");
        let meta: serde_json::Value = serde_json::from_str(&rows[0].1).unwrap();
        assert_eq!(meta["payload"]["input_cut"], serde_json::json!(true));
        assert_eq!(meta["payload"]["cap_kb"], serde_json::json!(1));
        assert_eq!(
            shrink_log_payloads(&conn, 1).unwrap(),
            0,
            "a second run is a no-op"
        );
    }

    /// The maintenance path must hand the space back: shrinking rows leaves the
    /// file size unchanged until the `VACUUM`, which is why both live in
    /// `compact_logs_at`.
    #[test]
    fn compact_logs_at_shrinks_the_file_on_disk() {
        let dir = std::env::temp_dir().join(format!(
            "chat-compact-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("chat.db");
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute(
                "CREATE TABLE interaction_log (\
                    id INTEGER PRIMARY KEY, session_id TEXT NOT NULL, interaction_type TEXT, \
                    actor TEXT, action_name TEXT, input_data TEXT, output_data TEXT, \
                    error_message TEXT, duration_ms INTEGER, metadata TEXT, \
                    timestamp DATETIME DEFAULT CURRENT_TIMESTAMP)",
                [],
            )
            .unwrap();
            let body = "z".repeat(2 * 1024 * 1024);
            for _ in 0..2 {
                conn.execute(
                    "INSERT INTO interaction_log \
                     (session_id, interaction_type, input_data, output_data, metadata) \
                     VALUES ('s', 'llm_api', ?1, '', '{}')",
                    rusqlite::params![body],
                )
                .unwrap();
            }
            // One transcript row with an inline image: the compaction moves the
            // base64 into the attachment store next to the database.
            conn.execute(
                "CREATE TABLE history (\
                    id INTEGER PRIMARY KEY, session_id TEXT NOT NULL, role TEXT, \
                    content TEXT, attachments TEXT)",
                [],
            )
            .unwrap();
            let picture = format!("data:image/png;base64,{}", "A".repeat(1024 * 1024));
            conn.execute(
                "INSERT INTO history (session_id, role, content) VALUES ('s', 'user', ?1)",
                rusqlite::params![format!(
                    r#"[{{"type":"image_url","image_url":{{"url":"{picture}"}}}}]"#
                )],
            )
            .unwrap();
        }

        // A 32 KiB budget: the anchor is cut to it and then deflated, which is
        // exactly the order `compact_logs_at` runs its passes in.
        let result = compact_logs_at(&path, 0, 32, 0).unwrap();
        assert_eq!(
            result.rows_shared, 1,
            "the second round keeps only what it added"
        );
        assert_eq!(
            result.rows_shrunk, 1,
            "the anchor is the one row the budget still has to cut"
        );
        assert_eq!(
            result.rows_packed, 1,
            "and that row's payload moves into a deflated blob"
        );
        assert_eq!(result.rows_externalised, 1);
        let store = dir.join("attachments");
        assert!(
            std::fs::read_dir(&store)
                .map(|entries| entries.count())
                .unwrap_or(0)
                == 1,
            "the transcript's picture now lives in the store"
        );
        assert!(
            result.bytes_before > 3_000_000,
            "the file starts big: {}",
            result.bytes_before
        );
        assert!(
            result.bytes_after * 4 < result.bytes_before,
            "…and ends small: {} -> {}",
            result.bytes_before,
            result.bytes_after
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A stored payload must come back byte for byte — the model has to see the
    /// same `data:` URL it saw before the row was externalised, and every other
    /// byte of the row (key order, spacing) has to survive.
    #[test]
    fn externalised_payload_round_trips_byte_for_byte() {
        let dir = std::env::temp_dir().join(format!(
            "chat-attachment-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let store = dir.join("attachments");
        let payload = format!("data:image/png;base64,{}", "A".repeat(4096));
        let content = format!(
            r#"[{{"type":"text","text":"看图"}},{{"type":"image_url","image_url":{{"url":"{payload}"}}}}]"#
        );

        let stored = externalize_json(&store, &content);
        assert!(!stored.contains(&payload), "the base64 left the row");
        let names = sentinel_names(&stored);
        assert_eq!(names.len(), 1);
        assert_eq!(
            std::fs::read_to_string(store.join(&names[0])).unwrap(),
            payload,
            "the stored file is the exact data URL"
        );

        assert_eq!(restore_json(&store, &stored), content, "round trip is exact");

        // Below the inline threshold nothing is externalised: a file per 2 KB
        // would be more directory entries than saved bytes.
        let small = r#"{"data_url":"data:image/png;base64,AAAA"}"#;
        assert_eq!(externalize_json(&store, small), small);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The reader inflates stored payloads, and the collector keeps exactly the
    /// files some row still references.
    #[test]
    fn session_messages_inflate_payloads_and_gc_keeps_referenced_files() {
        let dir = std::env::temp_dir().join(format!(
            "chat-attachment-db-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("chat.db");
        let store = dir.join("attachments");
        let payload = format!("data:image/jpeg;base64,{}", "B".repeat(3000));
        let content = format!(r#"[{{"type":"image_url","image_url":{{"url":"{payload}"}}}}]"#);
        let stored = externalize_json(&store, &content);
        std::fs::write(store.join("orphan.dataurl"), "data:image/png;base64,AAAA").unwrap();
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute(
                "CREATE TABLE history (\
                    id INTEGER PRIMARY KEY, session_id TEXT NOT NULL, role TEXT, content TEXT, \
                    timestamp DATETIME DEFAULT CURRENT_TIMESTAMP, tool_calls TEXT, \
                    reasoning_content TEXT, attachments TEXT, injections TEXT, error TEXT, \
                    status TEXT, usage_meta TEXT, tool_calls_packed BLOB, reasoning_packed BLOB)",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO history (session_id, role, content) VALUES ('s', 'user', ?1)",
                rusqlite::params![stored],
            )
            .unwrap();

            let messages = query_session_messages(&conn, "s").unwrap();
            assert_eq!(
                messages[0].content, content,
                "the reader restores the data URL"
            );

            assert_eq!(
                gc_attachments_older_than(&conn, std::time::Duration::from_secs(600)),
                0,
                "a payload written moments ago is spared: its row may not exist yet"
            );
            assert_eq!(
                gc_attachments_older_than(&conn, std::time::Duration::ZERO),
                1,
                "only the orphan goes away"
            );
            assert!(
                store.join("orphan.dataurl").exists() == false,
                "the unreferenced file is gone"
            );
            assert_eq!(queries_plain_content(&conn), 1);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Number of rows whose stored `content` still holds a payload reference.
    fn queries_plain_content(conn: &Connection) -> usize {
        conn.query_row(
            "SELECT COUNT(*) FROM history WHERE content LIKE '%attachment://%'",
            [],
            |row| row.get::<_, i64>(0),
        )
        .unwrap_or(0) as usize
    }

    /// The Monitor's session report must read token usage from `api_requests`
    /// (always written) and tool traffic from `interaction_log`, without
    /// counting a session's rows from a different session.
    #[test]
    fn session_stats_aggregates_tokens_cache_and_tool_rows() {
        let conn = test_conn();
        conn.execute(
            "CREATE TABLE api_requests (\
                id INTEGER PRIMARY KEY, session_id TEXT, model TEXT, \
                prompt_tokens INTEGER DEFAULT 0, completion_tokens INTEGER DEFAULT 0, \
                cached_tokens INTEGER, reasoning_ms INTEGER, first_token_ms INTEGER, \
                duration_ms INTEGER DEFAULT 0, error TEXT)",
            [],
        )
        .unwrap();
        conn.execute(
            "CREATE TABLE interaction_log (\
                id INTEGER PRIMARY KEY, session_id TEXT NOT NULL, interaction_type TEXT NOT NULL, \
                action_name TEXT, duration_ms INTEGER DEFAULT 0)",
            [],
        )
        .unwrap();

        let request = |session: &str,
                       prompt: i64,
                       completion: i64,
                       cached: Option<i64>,
                       reasoning: Option<i64>,
                       first_token: Option<i64>,
                       ms: i64| {
            conn.execute(
                "INSERT INTO api_requests \
                 (session_id, model, prompt_tokens, completion_tokens, cached_tokens, \
                  reasoning_ms, first_token_ms, duration_ms) \
                 VALUES (?1, 'gpt-test', ?2, ?3, ?4, ?5, ?6, ?7)",
                rusqlite::params![session, prompt, completion, cached, reasoning, first_token, ms],
            )
            .unwrap();
        };
        request("s", 1000, 100, Some(800), Some(2400), Some(2100), 500);
        request("s", 2000, 200, Some(1000), Some(3600), Some(2800), 700);
        // A round without a thinking phase (non-reasoning model / tool round)
        // must not be counted as a 0 ms think.
        request("s", 500, 50, Some(0), None, Some(400), 200);
        request("other", 9999, 999, Some(9999), Some(1), Some(1), 1);
        // A failed request reports no usage, so it must not reset the context.
        conn.execute(
            "INSERT INTO api_requests (session_id, model, error) VALUES ('s', 'gpt-test', 'boom')",
            [],
        )
        .unwrap();

        let interaction = |session: &str, kind: &str, tool: &str, ms: i64| {
            conn.execute(
                "INSERT INTO interaction_log (session_id, interaction_type, action_name, duration_ms) \
                 VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![session, kind, tool, ms],
            )
            .unwrap();
        };
        interaction("s", "llm_api", "chat_completion", 500);
        interaction("s", "tool_output", "read_file", 30);
        interaction("s", "tool_output", "read_file", 20);
        interaction("s", "tool_error", "read_file", 10);
        interaction("s", "mcp_call", "mcp_search", 40);
        interaction("s", "llm_error", "chat_completion", 90);
        interaction("other", "tool_output", "read_file", 10);

        let stats = session_stats(&conn, "s", 128_000).unwrap();

        assert_eq!(stats.requests, 4, "only this session's requests");
        assert_eq!(stats.failed_requests, 1);
        assert_eq!(stats.prompt_tokens, 3500);
        assert_eq!(stats.completion_tokens, 350);
        assert_eq!(stats.hit_tokens, 1800);
        assert_eq!(stats.miss_tokens, 1700);
        assert_eq!(stats.cache_reported_requests, 3);
        assert_eq!(stats.cache_hit_requests, 2);
        assert_eq!(stats.context_tokens, 500, "newest request that reported usage");
        assert_eq!(stats.context_window, 128_000);
        assert_eq!(stats.reasoning_requests, 2, "a round without thinking is not a 0 ms think");
        assert_eq!(stats.reasoning_ms_total, 6000);
        assert_eq!(stats.first_token_requests, 3);
        assert_eq!(stats.first_token_ms_total, 5300);
        assert_eq!(stats.interactions, 6);
        assert_eq!(stats.llm_errors, 1);
        assert_eq!(stats.tool_calls, 4);
        assert_eq!(stats.tool_failures, 2);
        assert_eq!(stats.total_tool_ms, 100);
        assert_eq!(stats.tools.len(), 2);
        assert_eq!(stats.tools[0].name, "read_file");
        assert_eq!(stats.tools[0].calls, 3);
        assert_eq!(stats.tools[0].failures, 1);
        assert_eq!(stats.tools[0].duration_ms, 60);
        assert_eq!(stats.tools[1].name, "mcp_search");
        assert_eq!(stats.tools[1].failures, 1);
    }

    fn role(id: &str, prompt: &str) -> EmbeddedRole {
        EmbeddedRole {
            id: id.to_string(),
            name: format!("role-{id}"),
            description: String::new(),
            prompt: prompt.to_string(),
        }
    }

    #[test]
    fn embedded_roles_round_trip_and_ignore_blank_state() {
        let conn = test_conn();

        // No meta row at all reads as "no roles", never an error.
        assert!(get_embedded_roles(&conn, "s").is_empty());

        let roles = vec![role("a", "You are A."), role("b", "You are B.")];
        set_embedded_roles(&conn, "s", &roles).unwrap();
        assert_eq!(get_embedded_roles(&conn, "s"), roles);

        // Title/favorite updates must not clobber the snapshot.
        conn.execute(
            "UPDATE session_meta SET title = 'kept', favorite = 1 WHERE session_id = 's'",
            [],
        )
        .unwrap();
        assert_eq!(get_embedded_roles(&conn, "s"), roles);

        // An empty snapshot clears the roles but keeps the row.
        set_embedded_roles(&conn, "s", &[]).unwrap();
        assert!(get_embedded_roles(&conn, "s").is_empty());

        // Malformed JSON degrades to "no roles" instead of failing a turn.
        conn.execute(
            "UPDATE session_meta SET embedded_roles = 'not json' WHERE session_id = 's'",
            [],
        )
        .unwrap();
        assert!(get_embedded_roles(&conn, "s").is_empty());
    }

    #[test]
    fn embedded_roles_copy_to_a_forked_session() {
        let conn = test_conn();
        let roles = vec![role("a", "You are A.")];
        set_embedded_roles(&conn, "source", &roles).unwrap();

        copy_embedded_roles(&conn, "source", "fork").unwrap();
        assert_eq!(get_embedded_roles(&conn, "fork"), roles);

        // Copying a session without roles leaves the target untouched.
        copy_embedded_roles(&conn, "plain", "other").unwrap();
        assert!(get_embedded_roles(&conn, "other").is_empty());
    }

    #[test]
    fn conversation_model_freezes_and_survives_meta_updates() {
        let conn = test_conn();

        // A session that never sent a turn (or one from before the column) reads
        // as unpinned, so its first request only records the model.
        assert_eq!(get_session_model(&conn, "s"), None);

        set_session_model(&conn, "s", "model-a").unwrap();
        assert_eq!(get_session_model(&conn, "s").as_deref(), Some("model-a"));

        // Freezing must not disturb the rest of the meta row.
        conn.execute(
            "UPDATE session_meta SET title = 'kept', favorite = 1 WHERE session_id = 's'",
            [],
        )
        .unwrap();
        assert_eq!(get_session_model(&conn, "s").as_deref(), Some("model-a"));

        // A later turn may move the conversation legitimately (a switch that was
        // compacted first), so the write is last-value-wins.
        set_session_model(&conn, "s", "model-b").unwrap();
        assert_eq!(get_session_model(&conn, "s").as_deref(), Some("model-b"));

        // A blank model never overwrites a recorded one.
        set_session_model(&conn, "s", "  ").unwrap();
        assert_eq!(get_session_model(&conn, "s").as_deref(), Some("model-b"));

        // A fork continues on the same model; forking an unpinned session leaves
        // the target unpinned instead of inventing one.
        copy_session_model(&conn, "s", "fork").unwrap();
        assert_eq!(get_session_model(&conn, "fork").as_deref(), Some("model-b"));
        copy_session_model(&conn, "plain", "other").unwrap();
        assert_eq!(get_session_model(&conn, "other"), None);
    }

    /// The Monitor must transfer a bounded preview per row, not the payload:
    /// the previews are cut in SQL, so a huge (CJK) body can neither bloat the
    /// query result nor be split mid-character.
    #[test]
    fn interaction_list_carries_only_a_bounded_preview() {
        let conn = test_conn();
        conn.execute(
            "CREATE TABLE interaction_log (\
                id INTEGER PRIMARY KEY, session_id TEXT NOT NULL, interaction_type TEXT NOT NULL, \
                timestamp DATETIME, actor TEXT, action_name TEXT, input_data TEXT, \
                output_data TEXT, error_message TEXT, duration_ms INTEGER DEFAULT 0, metadata TEXT)",
            [],
        )
        .unwrap();

        let body = "工".repeat(10_000);
        conn.execute(
            "INSERT INTO interaction_log \
             (session_id, interaction_type, timestamp, actor, action_name, input_data, \
              output_data, error_message, duration_ms, metadata) \
             VALUES ('s', 'tool_output', datetime('now'), 'tool', 'read_file', ?1, ?1, ?1, 12, '{}')",
            rusqlite::params![body],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO interaction_log \
             (session_id, interaction_type, actor, action_name, input_data, output_data) \
             VALUES ('other', 'llm_api', 'assistant', 'chat_completion', 'x', 'y')",
            [],
        )
        .unwrap();

        let rows = query_interactions(&conn, "s").unwrap();
        assert_eq!(rows.len(), 1, "only this session's rows");
        let row = &rows[0];
        assert_eq!(row.input_preview.chars().count(), 150);
        assert_eq!(row.output_preview.chars().count(), 150);
        assert_eq!(row.error_message.chars().count(), 500);
        assert!(row.input_preview.chars().all(|c| c == '工'), "no split character");
        assert_eq!(row.action_name, "read_file");
        assert_eq!(row.duration_ms, 12);
    }

    /// The startup fallback for an unusable `chat.db` must still carry every
    /// table the commands write, or "the app opens" would just be a different
    /// kind of broken.
    #[test]
    fn the_in_memory_fallback_carries_the_same_schema() {
        let db = open_memory_db().unwrap();
        db.execute(
            "INSERT INTO history (session_id, role, content) VALUES ('s', 'user', 'hi')",
            [],
        )
        .unwrap();
        assert_eq!(query_session_messages(&db, "s").unwrap().len(), 1);
        for table in [
            "session_meta",
            "session_summaries",
            "api_requests",
            "interaction_log",
        ] {
            let probe = format!("SELECT COUNT(*) FROM {table}");
            let count: i64 = db.query_row(&probe, [], |row| row.get(0)).unwrap();
            assert_eq!(count, 0, "{table} exists and starts empty");
        }
    }

    /// The whole point of the pragma is that a second connection can read while
    /// a writer holds the file, so a silently ineffective `journal_mode` buys
    /// nothing. Asserting the mode it reports catches exactly that; a machine
    /// where WAL is genuinely unavailable (a network share) falls back and this
    /// test says so in its own failure message.
    #[test]
    fn a_file_database_runs_in_write_ahead_logging() {
        let dir = std::env::temp_dir().join(format!(
            "chat-journal-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("chat.db");
        let mode = {
            let db = open_db(&path).unwrap();
            db.query_row("PRAGMA journal_mode", [], |row| row.get::<_, String>(0))
                .unwrap()
        };
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            mode.to_lowercase(),
            "wal",
            "`PRAGMA journal_mode=WAL` did not take effect on a local directory"
        );
    }

    /// A row of one turn, as the backend and then the webview write it.
    fn turn_row<'a>(
        turn_id: Option<&'a str>,
        content: &'a str,
        status: Option<&'a str>,
    ) -> HistoryRow<'a> {
        HistoryRow {
            session_id: "s",
            turn_id,
            role: "assistant",
            content,
            tool_calls: None,
            tool_calls_packed: None,
            reasoning_content: None,
            reasoning_packed: None,
            attachments: None,
            injections: None,
            error: None,
            status,
            usage_meta: None,
        }
    }

    fn history_state(conn: &Connection) -> (i64, String) {
        conn.query_row("SELECT COUNT(*), COALESCE(MAX(content), '') FROM history", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap()
    }

    /// The whole point of the turn id: a turn that ends is stored once, even
    /// though two writers store it. The backend writes the terminal row when the
    /// turn ends; the webview then writes the same turn with what it renders.
    #[test]
    fn a_turn_is_one_row_however_many_writers_store_it() {
        let conn = Connection::open_in_memory().unwrap();
        init_schema(&conn).unwrap();

        // The backend's provisional row (partial text, so it is visibly not the
        // final one).
        let (provisional, inserted) = insert_history_row(
            &conn,
            &turn_row(Some("turn-1"), "half an ans", Some("error")),
            TurnConflict::KeepExisting,
        )
        .unwrap();
        assert!(inserted, "the backend's write is the first row of this turn");
        // The webview's write of the same turn: richer, and it must win.
        let (stored, replaced) = insert_history_row(
            &conn,
            &turn_row(Some("turn-1"), "the whole answer", None),
            TurnConflict::Overwrite,
        )
        .unwrap();
        assert!(replaced, "the webview's write updates that row in place");

        assert_eq!(provisional, stored, "both writes name the same row");
        assert_eq!(history_state(&conn), (1, "the whole answer".to_string()));
        // The row keeps the id a caller already handed to the UI for deleting.
        let (content, status): (String, Option<String>) = conn
            .query_row("SELECT content, status FROM history WHERE id = ?1", [stored], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        assert_eq!(content, "the whole answer");
        assert_eq!(status, None, "a completed turn clears the failure marker");
    }

    /// The backend's write is the safety net, never the authority: a turn the
    /// webview already stored keeps the webview's row.
    #[test]
    fn the_backend_never_overwrites_the_webviews_row() {
        let conn = Connection::open_in_memory().unwrap();
        init_schema(&conn).unwrap();
        insert_history_row(
            &conn,
            &turn_row(Some("turn-2"), "what the UI shows", None),
            TurnConflict::Overwrite,
        )
        .unwrap();
        let (_, replaced) = insert_history_row(
            &conn,
            &turn_row(Some("turn-2"), "what the backend saw", None),
            TurnConflict::KeepExisting,
        )
        .unwrap();
        assert!(!replaced, "a `DO NOTHING` collision writes nothing");
        assert_eq!(history_state(&conn), (1, "what the UI shows".to_string()));
    }

    /// Every legacy row, and every user message, has no turn id — and must keep
    /// appending, including a second row of the same role in the same session.
    #[test]
    fn rows_without_a_turn_id_still_append() {
        let conn = Connection::open_in_memory().unwrap();
        init_schema(&conn).unwrap();
        for content in ["first", "second"] {
            insert_history_row(&conn, &turn_row(None, content, None), TurnConflict::Append).unwrap();
        }
        let rows: i64 = conn
            .query_row("SELECT COUNT(*) FROM history", [], |row| row.get(0))
            .unwrap();
        assert_eq!(rows, 2, "NULL turn ids are distinct in the unique index");
    }

    /// The lazily added columns are `let _ =` on purpose, so the one thing that
    /// can catch a migration that never ran is this check. Without it the
    /// database opens "successfully" and every later insert fails with
    /// `no such column`.
    #[test]
    fn an_incomplete_schema_is_reported_at_open_time() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute("CREATE TABLE history (id INTEGER PRIMARY KEY)", []).unwrap();
        let err = verify_schema(&conn).unwrap_err().to_string();
        assert!(
            err.contains("history.session_id"),
            "the error must name the missing column: {err}"
        );
    }

    /// A payload whose JSON form is escaped (`"` and `\`) is externalised too;
    /// the old textual `"{payload}"` search only matched payloads that needed no
    /// escaping, and silently left the rest inline.
    #[test]
    fn a_payload_that_needs_escaping_is_externalised_and_rounded_trips() {
        let dir = std::env::temp_dir().join(format!(
            "chat-attachment-escape-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let store = dir.join("attachments");
        // A data URL with the two characters JSON has to escape at both ends.
        let payload = format!("data:text/plain,\"{}\"", "x\\y".repeat(1000));
        let content = format!(r#"[{{"type":"text","text":{}}}]"#, json_literal(&payload));

        let stored = externalize_json(&store, &content);
        assert!(
            !stored.contains("data:text/plain"),
            "the payload must leave the row: {stored}"
        );
        assert!(serde_json::from_str::<serde_json::Value>(&stored).is_ok());
        assert_eq!(restore_json(&store, &stored), content, "round trip is exact");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
