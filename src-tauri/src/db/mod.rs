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

// ─── Launch-time health ──────────────────────────────────────────────────────

/// What `PRAGMA quick_check` found at launch, and what was done about it.
#[derive(Debug, Clone)]
pub enum Health {
    /// The file answered sound.
    Sound,
    /// The file complained, and the complaint was answered by rebuilding the
    /// archive: its four tables are a cache over `history`, so dropping and
    /// re-projecting them is a repair, not a loss.
    ArchiveRebuilt { problems: String, rows: usize },
    /// The file still complains after that. The damage is in `history` or the
    /// logs — user data — and this build has no repair for it beyond reading
    /// what is still readable.
    Damaged { problems: String },
}

/// Check the file and repair the one thing this build can repair.
///
/// `quick_check` walks every b-tree without verifying index contents: a few
/// milliseconds on a small `chat.db`, a few hundred on a 200 MB one, and exactly
/// wide enough to catch "a page is not what the schema says it is" — the failure
/// that started this (see `db::archive`, which carries the incident). It runs on
/// the launch pass's own blocking thread, never on the UI thread.
///
/// The repair is deliberately narrow. `history` is the record and the four
/// archive tables are derived, so unregistering them costs a re-projection and
/// nothing else; everything else in the file is left alone and reported.
///
/// They are unregistered in `sqlite_master`, not `DROP`ped: dropping a table
/// walks its b-tree to move the pages to the free list, and the pages are the
/// damaged part — a `DROP` fails with the very error being repaired (measured
/// against the real incident, and pinned by
/// `a_damaged_archive_is_rebuilt_from_history`). Editing the schema behind
/// SQLite's back leaves the damaged pages unreachable instead, which costs space
/// until the next full rewrite and costs nothing else.
pub fn heal_archive(db: &Connection) -> Health {
    let problems = match quick_check(db) {
        Ok(problems) => problems,
        Err(err) => {
            return Health::Damaged {
                problems: err.to_string(),
            }
        }
    };
    if problems.is_empty() {
        return Health::Sound;
    }
    let found = problems.join("; ");
    let detach_error = detach_archive_tables(db).err();
    // Recreate them even when the detach stopped halfway: a missing table reads
    // as "no such table", which every reader falls back for, but it would stay
    // missing until the next launch.
    let recreate_error = init_schema(db).err();
    if let Some(err) = detach_error.or(recreate_error) {
        return Health::Damaged {
            problems: format!("{found}; the archive could not be detached and rebuilt: {err}"),
        };
    }
    // The pages the damaged b-trees occupied are unreachable now, not freed. A
    // rewrite is the only thing that gives them back, and it is affordable
    // exactly where the launch pass would already do it — below the size at
    // which compaction is scheduled, run it here and leave the big files to
    // that pass. Best effort either way: the repair does not depend on it.
    if db_size_bytes(db) < SMALL_REWRITE_BYTES {
        let _ = db.execute_batch("VACUUM");
    }
    let after = match quick_check(db) {
        Ok(after) => after,
        Err(err) => {
            return Health::Damaged {
                problems: format!("{found}; {err}"),
            }
        }
    };
    if !after.is_empty() {
        return Health::Damaged {
            problems: after.join("; "),
        };
    }
    Health::ArchiveRebuilt {
        problems: found,
        rows: project_all(db).unwrap_or(0),
    }
}

/// Every `quick_check` line that is not `ok`.
fn quick_check(db: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut stmt = db.prepare("PRAGMA quick_check")?;
    let lines = stmt.query_map([], |row| row.get::<_, String>(0))?;
    Ok(lines
        .filter_map(Result::ok)
        .filter(|line| line != "ok")
        .collect())
}

/// Up to this size a repair may rewrite the file itself to reclaim what it
/// detached; above it the launch pass's compaction owns the rewrite.
const SMALL_REWRITE_BYTES: i64 = 256 * 1024 * 1024;

/// Unregister the four archive tables and their indexes from the schema.
///
/// `DELETE FROM sqlite_master` under `writable_schema`, which touches no b-tree
/// page of the tables being removed — the reason this is not a `DROP`. Indexes
/// are matched by `tbl_name` so the table's `sqlite_autoindex_*` goes too.
fn detach_archive_tables(db: &Connection) -> rusqlite::Result<()> {
    const TABLES: [&str; 4] = [
        "turn_message",
        "turn_reasoning",
        "turn_toolcall",
        "turn_context",
    ];
    let names = TABLES
        .iter()
        .map(|name| format!("'{name}'"))
        .collect::<Vec<_>>()
        .join(",");
    db.execute_batch("PRAGMA writable_schema=ON;")?;
    db.execute(
        &format!("DELETE FROM sqlite_master WHERE name IN ({names}) OR tbl_name IN ({names})"),
        [],
    )?;
    db.execute_batch("PRAGMA writable_schema=OFF;")?;
    // This connection still holds the schema it read at prepare time, and the
    // edit did not move the cookie SQLite uses to notice. Bump it, then let the
    // library drop its cache; without this the very next `CREATE TABLE IF NOT
    // EXISTS` would be skipped and the reads would go back to the damaged pages.
    let version: i64 = db.query_row("PRAGMA schema_version", [], |row| row.get(0))?;
    db.execute_batch(&format!("PRAGMA schema_version={};", version + 1))?;
    let _ = db.execute_batch("PRAGMA writable_schema=RESET;");
    Ok(())
}

/// Project every row still missing its anchor, a batch at a time.
///
/// Bounded: a repair that runs into a very large transcript leaves the rest to
/// the launch pass's ordinary backfill (the page read falls back meanwhile), and
/// never turns a launch into a full re-projection of a 200 MB database.
fn project_all(db: &Connection) -> rusqlite::Result<usize> {
    const REPAIR_BATCHES: usize = 50;
    let mut projected = 0;
    for _ in 0..REPAIR_BATCHES {
        let done = backfill(db, BACKFILL_BATCH)?;
        if done == 0 {
            break;
        }
        projected += done;
    }
    Ok(projected)
}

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
    // …and cap what a checkpoint *leaves* on disk. Without this a checkpoint
    // only marks the log's frames reusable and the `-wal` keeps its high-water
    // mark for the life of the file, which is how a 4 KB `chat.db` ended up
    // holding every page of the database in a 1.5 MB sidecar. Deliberately not
    // fatal: the pragma is an optimisation, and an unsupported one must not
    // stop the schema from being created.
    let _ = db.execute_batch("PRAGMA journal_size_limit=67108864;");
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
    // The turns running right now, on disk. The registry is memory-only, so
    // this table is the only thing that outlives a killed process: the launch
    // pass reads it to find the turns that never announced their end and marks
    // their partial rows `interrupted` (see `reap_interrupted`). `owner` is the
    // owning process id, so a second window sharing this database is never
    // mistaken for a corpse.
    db.execute(
        "CREATE TABLE IF NOT EXISTS open_turns (\
            turn_id TEXT PRIMARY KEY, \
            session_id TEXT NOT NULL, \
            model TEXT NOT NULL DEFAULT '', \
            owner INTEGER NOT NULL, \
            started_at INTEGER NOT NULL\
        )",
        [],
    )?;
    db.execute(
        "CREATE INDEX IF NOT EXISTS idx_open_turns_session ON open_turns (session_id)",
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
    // The composer `#` sub-workspace chosen for the session: a
    // workspace-relative folder that confines this conversation's file tools
    // (empty = the whole workspace). Frozen by the session's first send, like
    // `embedded_roles` above. Lazy ALTER so existing databases upgrade in
    // place.
    let _ = db.execute(
        "ALTER TABLE session_meta ADD COLUMN sub_workspace TEXT NOT NULL DEFAULT ''",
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
    // Plan mode of the conversation: when 1 every turn of this session runs
    // with the read-only tool set and the built-in `plan-mode` skill
    // (`crate::plan`). A session flag rather than a config field: the mode
    // belongs to one conversation and survives a restart with it. Lazy ALTER
    // so existing databases upgrade in place.
    let _ = db.execute(
        "ALTER TABLE session_meta ADD COLUMN plan_mode INTEGER NOT NULL DEFAULT 0",
        [],
    );
    // Research mode of the conversation: when 1 every turn of this session
    // carries the built-in `research-mode` skill and the `research` tool
    // (`crate::research`). Same per-conversation flag as plan mode — it
    // belongs to one conversation and survives a restart with it.
    let _ = db.execute(
        "ALTER TABLE session_meta ADD COLUMN research_mode INTEGER NOT NULL DEFAULT 0",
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
            user_chars INTEGER, \
            body_chars INTEGER, \
            prompt_estimate INTEGER, \
            prefix_break TEXT, \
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
    // Injection-check accounting (Settings → Security): the character counts of
    // what this app actually sent, taken while the request body was still in
    // hand. `request_body` is deliberately not persisted, so these cannot be
    // recomputed later — a NULL means the check was off (or the row predates
    // it), never "zero characters sent".
    let _ = db.execute(
        "ALTER TABLE api_requests ADD COLUMN user_chars INTEGER",
        [],
    );
    let _ = db.execute(
        "ALTER TABLE api_requests ADD COLUMN body_chars INTEGER",
        [],
    );
    let _ = db.execute(
        "ALTER TABLE api_requests ADD COLUMN prompt_estimate INTEGER",
        [],
    );
    // Where this round's prompt prefix first diverged from the previous round
    // of the same session (`cold` = no previous fingerprint was known, `None`
    // = the previous prompt was a pure prefix of this one — the cache-hit
    // case). Comes from `llm_complete::first_prefix_break`; NULL also covers
    // rows written before the column existed.
    let _ = db.execute(
        "ALTER TABLE api_requests ADD COLUMN prefix_break TEXT",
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
            root_task_objective TEXT NOT NULL DEFAULT '', \
            root_task_preconditions TEXT NOT NULL DEFAULT '', \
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
    // The task brief's target and starting facts (PATCH v2.22): the mission
    // snapshot repeats them every iteration, so they ride on the mission row.
    let _ = db.execute(
        "ALTER TABLE agent_missions ADD COLUMN root_task_objective TEXT NOT NULL DEFAULT ''",
        [],
    );
    let _ = db.execute(
        "ALTER TABLE agent_missions ADD COLUMN root_task_preconditions TEXT NOT NULL DEFAULT ''",
        [],
    );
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
    // Sub-agent threads (PATCH v2.23): one durable conversation per sub-agent
    // (`agent_id`), shared across chats and tasks. A message row stores the
    // exact OpenAI message object (content + tool_calls / tool_call_id), so a
    // run replays the thread verbatim; the summary row carries the id
    // watermark (`covered_until_id`) up to which the thread has been folded
    // into the summary. Additive only — chat sessions never read these tables
    // (threads are not `history` rows and never show up in the chat list).
    db.execute(
        "CREATE TABLE IF NOT EXISTS agent_threads (\
            agent_id TEXT PRIMARY KEY, \
            agent_name TEXT NOT NULL, \
            created_at DATETIME DEFAULT CURRENT_TIMESTAMP, \
            updated_at DATETIME DEFAULT CURRENT_TIMESTAMP\
        )",
        [],
    )?;
    db.execute(
        "CREATE TABLE IF NOT EXISTS agent_thread_messages (\
            id INTEGER PRIMARY KEY AUTOINCREMENT, \
            agent_id TEXT NOT NULL, \
            role TEXT NOT NULL, \
            kind TEXT NOT NULL, \
            content TEXT NOT NULL, \
            meta TEXT NOT NULL DEFAULT '', \
            created_at DATETIME DEFAULT CURRENT_TIMESTAMP\
        )",
        [],
    )?;
    db.execute(
        "CREATE INDEX IF NOT EXISTS idx_agent_thread_messages_agent \
         ON agent_thread_messages (agent_id, id)",
        [],
    )?;
    db.execute(
        "CREATE TABLE IF NOT EXISTS agent_thread_summaries (\
            agent_id TEXT PRIMARY KEY, \
            summary TEXT NOT NULL, \
            covered_until_id INTEGER NOT NULL DEFAULT 0, \
            boundary_text TEXT NOT NULL DEFAULT '', \
            updated_at DATETIME DEFAULT CURRENT_TIMESTAMP\
        )",
        [],
    )?;
    // ─── The turn archive: a derived, read-shaped projection of `history` ────
    //
    // `history` stays the write-of-record and is **never altered here**: an
    // older build opening this file simply ignores the four tables below, and
    // every reader in this build falls back to the row when an anchor is
    // missing (`db::archive`). What the projection buys is narrow and
    // deliberate — a stored turn keeps its thinking text as a deflated blob
    // (measured: ~10 KB each on this workspace's own database) and its
    // tool-call list as one JSON array, and both used to be inflated to draw a
    // *collapsed* card and to re-derive one list of skill names.
    //
    // Nothing heavy is copied. `turn_reasoning` keeps a character count and a
    // head (the collapsed card's peek) and the text itself stays in `history`;
    // `turn_message` is the anchor every other table hangs off, which is also
    // what makes "not archived yet" a single anti-join and the backfill
    // resumable. Only `turn_toolcall` duplicates data, and only the small
    // display fields of one call per row.
    //
    // Keep these four `CREATE TABLE IF NOT EXISTS` statements additive: no
    // `ALTER TABLE history`, no new column on an existing table. That rule is
    // what makes the archive safe to add to a database another build is using.
    db.execute(
        "CREATE TABLE IF NOT EXISTS turn_message (\
            row_id INTEGER PRIMARY KEY, \
            session_id TEXT NOT NULL, \
            turn_id TEXT, \
            role TEXT NOT NULL, \
            chars INTEGER NOT NULL DEFAULT 0, \
            parts INTEGER NOT NULL DEFAULT 0, \
            archived_at DATETIME DEFAULT CURRENT_TIMESTAMP\
        )",
        [],
    )?;
    db.execute(
        "CREATE INDEX IF NOT EXISTS idx_turn_message_session \
         ON turn_message (session_id, row_id)",
        [],
    )?;
    db.execute(
        "CREATE TABLE IF NOT EXISTS turn_reasoning (\
            row_id INTEGER PRIMARY KEY, \
            session_id TEXT NOT NULL, \
            turn_id TEXT, \
            chars INTEGER NOT NULL DEFAULT 0, \
            peek TEXT\
        )",
        [],
    )?;
    db.execute(
        "CREATE INDEX IF NOT EXISTS idx_turn_reasoning_session \
         ON turn_reasoning (session_id, row_id)",
        [],
    )?;
    db.execute(
        "CREATE TABLE IF NOT EXISTS turn_toolcall (\
            row_id INTEGER NOT NULL, \
            seq INTEGER NOT NULL, \
            session_id TEXT NOT NULL, \
            turn_id TEXT, \
            task_id TEXT, \
            agent_name TEXT, \
            agent_index INTEGER, \
            kind TEXT, \
            description TEXT, \
            status TEXT, \
            tool TEXT, \
            action TEXT, \
            blocked_reason TEXT, \
            summary TEXT, \
            error TEXT, \
            started_at INTEGER, \
            activity TEXT, \
            skill_name TEXT, \
            background INTEGER NOT NULL DEFAULT 0, \
            cwd TEXT, \
            mbus TEXT, \
            outcome TEXT, \
            PRIMARY KEY (row_id, seq)\
        )",
        [],
    )?;
    // `(session_id, row_id, seq)` is the page read. `skill_name` is stored but
    // not indexed yet: nothing in this build reads it (the model context still
    // derives `loaded_skills` from `history`, on purpose — see `db::archive`),
    // and an index no query uses is write cost for nothing.
    db.execute(
        "CREATE INDEX IF NOT EXISTS idx_turn_toolcall_session \
         ON turn_toolcall (session_id, row_id, seq)",
        [],
    )?;
    db.execute(
        "CREATE TABLE IF NOT EXISTS turn_context (\
            row_id INTEGER PRIMARY KEY, \
            session_id TEXT NOT NULL, \
            turn_id TEXT, \
            injections TEXT, \
            attachments TEXT, \
            error TEXT, \
            status TEXT, \
            usage_meta TEXT, \
            injected_count INTEGER NOT NULL DEFAULT 0, \
            loaded_skills TEXT\
        )",
        [],
    )?;
    db.execute(
        "CREATE INDEX IF NOT EXISTS idx_turn_context_session \
         ON turn_context (session_id, row_id)",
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
                "user_chars",
                "body_chars",
                "prompt_estimate",
                "prefix_break",
            ],
        ),
        (
            "interaction_log",
            &["prompt_base", "input_packed", "output_packed"],
        ),
        ("session_summaries", &["boundary_text"]),
        // The session list reads `embedded_roles` through a subquery (the
        // history sidebar names the sub-agent a conversation embeds), so a
        // missing column must fail at open time like the history ones do.
        (
            "session_meta",
            &[
                "title",
                "favorite",
                "archived",
                "embedded_roles",
                "model",
                "sub_workspace",
                "plan_mode",
                "research_mode",
            ],
        ),
        ("agent_missions", &["help_notes", "bus_id"]),
        ("open_turns", &["turn_id", "session_id", "model", "owner", "started_at"]),
        (
            "turn_message",
            &["row_id", "session_id", "turn_id", "role", "chars", "parts"],
        ),
        (
            "turn_reasoning",
            &["row_id", "session_id", "turn_id", "chars", "peek"],
        ),
        (
            "turn_toolcall",
            &[
                "row_id",
                "seq",
                "session_id",
                "tool",
                "status",
                "skill_name",
                "outcome",
            ],
        ),
        (
            "turn_context",
            &[
                "row_id",
                "session_id",
                "injections",
                "attachments",
                "loaded_skills",
            ],
        ),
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

mod history;
mod logs;
mod monitor;
mod turns;

mod archive;
pub(crate) use archive::*;
pub(crate) use history::*;
pub(crate) use logs::*;
pub(crate) use monitor::*;
pub(crate) use turns::*;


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
mod tests;

#[cfg(test)]
mod archive_tests;

