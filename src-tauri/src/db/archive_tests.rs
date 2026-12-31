//! Tests for the turn archive (`db::archive`).
//!
//! Three things are defended here, in this order:
//!
//! 1. the four tables hold what the projection promises, and a re-projection
//!    replaces a row's calls instead of stacking them,
//! 2. the transcript page stops paying for the thinking text but still draws
//!    it, and falls back to the full read when a row is not projected yet,
//! 3. the *model's* context is untouched — same `reasoning_content`, same
//!    `tool_calls` string, same `loaded_skills`. That last one is the
//!    constraint the whole design is built around: a request prefix that
//!    changed would cost the prompt cache, and the compression ledger
//!    (`session_summaries.covered_messages`) counts this same message list.

use super::*;
use rusqlite::Connection;

/// A database with the shipped schema, archive tables included.
fn archive_conn() -> Connection {
    open_memory_db().unwrap()
}

/// Store one row the way the page functions read it, returning its id.
fn store_row(
    conn: &Connection,
    session: &str,
    role: &str,
    content: &str,
    tool_calls: Option<&str>,
    reasoning: Option<&str>,
) -> i64 {
    conn.execute(
        "INSERT INTO history (session_id, role, content, tool_calls, reasoning_content) \
         VALUES (?1, ?2, ?3, ?4, ?5)",
        rusqlite::params![session, role, content, tool_calls, reasoning],
    )
    .unwrap();
    conn.last_insert_rowid()
}

const TWO_CALLS: &str = r#"[{"task_id":"c1","tool":"run_shell","status":"done","description":"ls","skill_name":"code-review"},{"task_id":"c2","tool":"file_actions","status":"error","error":"boom"}]"#;

#[test]
fn a_projected_row_fills_the_four_archive_tables() {
    let conn = archive_conn();
    let id = store_row(
        &conn,
        "s1",
        "assistant",
        "the answer",
        Some(TWO_CALLS),
        Some("thinking hard"),
    );

    project_row(&conn, id).unwrap();

    let (role, chars, parts): (String, i64, i64) = conn
        .query_row(
            "SELECT role, chars, parts FROM turn_message WHERE row_id = ?1",
            rusqlite::params![id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!((role.as_str(), chars, parts), ("assistant", 10, 0));

    let (thinking_chars, peek): (i64, String) = conn
        .query_row(
            "SELECT chars, peek FROM turn_reasoning WHERE row_id = ?1",
            rusqlite::params![id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!((thinking_chars, peek.as_str()), (13, "thinking hard"));

    let calls: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM turn_toolcall WHERE row_id = ?1",
            rusqlite::params![id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(calls, 2, "one row per call");
    let (tool, status, outcome): (String, String, Option<String>) = conn
        .query_row(
            "SELECT tool, status, outcome FROM turn_toolcall WHERE row_id = ?1 AND seq = 1",
            rusqlite::params![id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        (tool.as_str(), status.as_str(), outcome),
        ("file_actions", "error", None)
    );

    let (skills, injected): (Option<String>, i64) = conn
        .query_row(
            "SELECT loaded_skills, injected_count FROM turn_context WHERE row_id = ?1",
            rusqlite::params![id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(skills.as_deref(), Some(r#"["code-review"]"#));
    assert_eq!(injected, 0);
}

/// The projection runs once per write of a row, and a row can be written twice
/// (the backend's provisional row, then the webview's own). The second write
/// must replace the first, not add to it.
#[test]
fn projecting_twice_replaces_the_tool_rows_instead_of_stacking_them() {
    let conn = archive_conn();
    let id = store_row(&conn, "s1", "assistant", "a", Some(TWO_CALLS), Some("t"));
    let calls = |conn: &Connection| {
        conn.query_row(
            "SELECT COUNT(*) FROM turn_toolcall WHERE row_id = ?1",
            rusqlite::params![id],
            |row| row.get::<_, i64>(0),
        )
        .unwrap()
    };

    project_row(&conn, id).unwrap();
    project_row(&conn, id).unwrap();
    assert_eq!(calls(&conn), 2, "re-projection is idempotent");

    // The same turn, rewritten with one call.
    conn.execute(
        "UPDATE history SET tool_calls = ?1 WHERE id = ?2",
        rusqlite::params![r#"[{"task_id":"c1","status":"done"}]"#, id],
    )
    .unwrap();
    project_row(&conn, id).unwrap();
    assert_eq!(calls(&conn), 1, "the shorter list replaces the longer one");
}

/// A row written through the storage entry point is projected as part of the
/// write — including a thinking block big enough to be deflated, whose sidecar
/// still counts and heads the *whole* text rather than the stored head.
#[test]
fn a_stored_turn_is_projected_as_it_is_written() {
    let conn = archive_conn();
    let thinking = "x".repeat(4_000);
    let (id, written, _) = insert_history_row(
        &conn,
        &HistoryRow {
            session_id: "s1",
            turn_id: Some("t1"),
            role: "assistant",
            content: "answer",
            tool_calls: None,
            tool_calls_packed: None,
            reasoning_content: Some(&thinking),
            reasoning_packed: None,
            attachments: None,
            injections: None,
            error: None,
            status: None,
            usage_meta: None,
        },
        TurnConflict::Append,
    )
    .unwrap();
    assert!(written);

    let (chars, peek): (i64, String) = conn
        .query_row(
            "SELECT chars, peek FROM turn_reasoning WHERE row_id = ?1",
            rusqlite::params![id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(chars, 4_000);
    assert_eq!(peek.chars().count(), REASONING_PEEK_CHARS);
    // The text itself is still in `history`, whole.
    assert_eq!(
        read_reasoning(&conn, id).unwrap().as_deref(),
        Some(thinking.as_str())
    );
}

/// The page hands over a size and a head; the text is one call away.
#[test]
fn the_page_stops_inflating_the_thinking_text() {
    let conn = archive_conn();
    let id = store_row(
        &conn,
        "s1",
        "assistant",
        "body",
        None,
        Some("thought it through"),
    );
    project_row(&conn, id).unwrap();

    let page = query_session_messages_page(&conn, "s1", None, 10).unwrap();
    let row = &page.messages[0];
    assert_eq!(row.reasoning_content, None, "no body on the page");
    assert_eq!(row.reasoning_chars, Some(18));
    assert_eq!(row.reasoning_peek.as_deref(), Some("thought it through"));
    // …and the body is exactly what was stored, not a re-serialised copy.
    assert_eq!(
        read_reasoning(&conn, id).unwrap().as_deref(),
        Some("thought it through")
    );
}

/// A row the archive has not projected yet makes the whole page fall back: a
/// page whose first card had a size and no text would be a worse answer than
/// the slower one.
#[test]
fn a_page_with_an_unprojected_row_falls_back_to_the_full_read() {
    let conn = archive_conn();
    let projected = store_row(&conn, "s1", "assistant", "archived", None, Some("one"));
    project_row(&conn, projected).unwrap();
    store_row(&conn, "s1", "assistant", "unarchived", None, Some("two"));

    let page = query_session_messages_page(&conn, "s1", None, 10).unwrap();
    let bodies: Vec<Option<&str>> = page
        .messages
        .iter()
        .map(|row| row.reasoning_content.as_deref())
        .collect();
    assert_eq!(
        bodies,
        vec![Some("one"), Some("two")],
        "the whole page reads the old way"
    );
    assert!(page.messages.iter().all(|row| row.reasoning_chars.is_none()));
}

/// Deleting rows deletes their archive with them, and the launch backfill fills
/// in what a database written by an older build is missing.
#[test]
fn the_archive_follows_deletes_and_backfills_what_it_missed() {
    let conn = archive_conn();
    let kept = store_row(&conn, "s1", "assistant", "keep", None, Some("a"));
    let dropped = store_row(&conn, "s1", "assistant", "drop", None, Some("b"));
    // Nothing projected yet — the state a database written by an older build
    // is in.
    assert_eq!(pending_rows(&conn).unwrap(), 2);

    assert_eq!(backfill(&conn, 10).unwrap(), 2);
    assert_eq!(pending_rows(&conn).unwrap(), 0);
    assert_eq!(backfill(&conn, 10).unwrap(), 0, "a second pass finds nothing");

    forget_row(&conn, dropped).unwrap();
    let left: Vec<i64> = {
        let mut stmt = conn
            .prepare("SELECT row_id FROM turn_message ORDER BY row_id")
            .unwrap();
        let rows = stmt.query_map([], |row| row.get::<_, i64>(0)).unwrap();
        rows.filter_map(Result::ok).collect()
    };
    assert_eq!(left, vec![kept]);

    forget_session(&conn, "s1").unwrap();
    // Both rows still exist; only their projection is gone, so both are
    // waiting again — that is what makes the backfill the repair path.
    assert_eq!(conn.query_row("SELECT COUNT(*) FROM history", [], |row| row
        .get::<_, i64>(0))
        .unwrap(), 2);
    assert_eq!(pending_rows(&conn).unwrap(), 2);
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM turn_message", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
}

/// The archive must never become a source for what is sent upstream: the same
/// turn read for the model carries the whole thinking text, the exact
/// `tool_calls` string and the same `loaded_skills`, whether or not it was
/// projected. This is the prompt-cache (and compression) invariant.
#[test]
fn the_model_context_never_takes_the_archive() {
    let conn = archive_conn();
    let id = store_row(
        &conn,
        "s1",
        "assistant",
        "done",
        Some(TWO_CALLS),
        Some("thought"),
    );
    let before = query_turn_context(&conn, "s1", id).unwrap();

    project_row(&conn, id).unwrap();
    let after = query_turn_context(&conn, "s1", id).unwrap();

    assert_eq!(after[0].reasoning_content.as_deref(), Some("thought"));
    assert_eq!(after[0].tool_calls.as_deref(), Some(TWO_CALLS));
    // Byte for byte the messages the provider is sent.
    assert_eq!(
        serde_json::to_vec(&crate::turn_context::build_messages(&before)).unwrap(),
        serde_json::to_vec(&crate::turn_context::build_messages(&after)).unwrap()
    );
    let messages = crate::turn_context::build_messages(&after);
    assert_eq!(
        messages[0].loaded_skills,
        Some(vec!["code-review".to_string()]),
        "the skill is still derived from the stored tool calls"
    );
}

/// A call list with both nested objects, the two fields a page does not carry.
const FULL_CALLS: &str = r#"[{"task_id":"c1","kind":"tool","tool":"run_shell","action":"run","status":"done","description":"ls","outcome":{"tool":"run_shell","exit_code":0,"duration_ms":12,"lines":3}},{"task_id":"c2","kind":"tool","tool":"file_actions","action":"write","status":"error","description":"write the file","error":"boom","outcome":{"tool":"file_actions","exit_code":1,"duration_ms":5,"preview":"denied"}}]"#;

#[test]
fn the_context_read_does_not_inflate_lists_no_skill_can_come_from() {
    let conn = archive_conn();
    let plain = r#"[{"task_id":"c1","tool":"run_shell","status":"done","description":"ls"}]"#;
    let id = store_row(&conn, "s1", "assistant", "the answer", Some(plain), None);
    let before = crate::turn_context::build_messages(&query_turn_context(&conn, "s1", id).unwrap());

    project_row(&conn, id).unwrap();
    let after = query_turn_context(&conn, "s1", id).unwrap();

    // Nothing in that list can reach the model, so it is not read at all.
    assert_eq!(after[0].tool_calls, None);
    assert_eq!(
        serde_json::to_vec(&before).unwrap(),
        serde_json::to_vec(&crate::turn_context::build_messages(&after)).unwrap(),
        "the request bytes are what they were"
    );
}

#[test]
fn an_unprojected_row_keeps_its_own_call_list() {
    let conn = archive_conn();
    // A skill in a row the archive has not seen must still be found: the guard
    // is the anchor, never "the archive has no skills for it".
    let id = store_row(&conn, "s1", "assistant", "x", Some(TWO_CALLS), None);
    let rows = query_turn_context(&conn, "s1", id).unwrap();
    assert_eq!(rows[0].tool_calls.as_deref(), Some(TWO_CALLS));
    assert_eq!(
        crate::turn_context::build_messages(&rows)[0].loaded_skills,
        Some(vec!["code-review".to_string()])
    );
}

#[test]
fn a_page_sends_a_digest_instead_of_the_call_list() {
    let conn = archive_conn();
    let id = store_row(&conn, "s1", "assistant", "the answer", Some(FULL_CALLS), None);
    project_row(&conn, id).unwrap();

    let page = query_session_messages_page(&conn, "s1", None, 12).unwrap();
    let row = &page.messages[0];
    assert_eq!(row.tool_calls, None, "the list is one open away");

    let digest: serde_json::Value =
        serde_json::from_str(row.tool_calls_digest.as_deref().unwrap()).unwrap();
    let tuples = digest.as_array().unwrap();
    assert_eq!(tuples.len(), 2, "one tuple per call, in call order");
    assert_eq!(tuples[0], serde_json::json!(["done", "tool", "run_shell", "run"]));
    // The newest call arrives whole: the closed card reports its outcome.
    let last: serde_json::Value =
        serde_json::from_str(row.tool_calls_last.as_deref().unwrap()).unwrap();
    assert_eq!(last["task_id"], serde_json::json!("c2"));
    assert_eq!(last["outcome"]["exit_code"], serde_json::json!(1));
}

#[test]
fn opening_a_row_hands_back_the_stored_list() {
    let conn = archive_conn();
    let id = store_row(&conn, "s1", "assistant", "a", Some(FULL_CALLS), None);
    project_row(&conn, id).unwrap();
    assert_eq!(
        read_tool_calls(&conn, id).unwrap().as_deref(),
        Some(FULL_CALLS),
        "what the group shows when it opens is the stored string, verbatim"
    );
}

#[test]
fn a_page_falls_back_when_a_call_list_has_no_anchor() {
    let conn = archive_conn();
    let projected = store_row(&conn, "s1", "assistant", "a", Some(TWO_CALLS), Some("t"));
    project_row(&conn, projected).unwrap();
    store_row(&conn, "s1", "assistant", "b", Some(TWO_CALLS), None);

    let page = query_session_messages_page(&conn, "s1", None, 12).unwrap();
    // The whole page is read the old way, so even the projected row keeps its
    // list: a page never mixes two contracts halfway down.
    assert!(page.messages.iter().all(|row| row.tool_calls.is_some()));
    assert!(page.messages.iter().all(|row| row.tool_calls_digest.is_none()));
}

/// A file-backed database with one projected turn, and `turn_message`'s root
/// page overwritten by bytes that are not a b-tree page at all.
///
/// This is the damage a torn copy leaves, and the shape of the incident these
/// tests defend against: the four archive tables are the *last* pages of the
/// file, so that is where damage lands, and their root pages are exactly what
/// the schema points at. Checkpointed into the file first, so the patched byte
/// is the one the next connection reads.
fn damaged_archive_database() -> (std::path::PathBuf, std::path::PathBuf) {
    use std::io::{Seek, SeekFrom, Write};

    let dir = std::env::temp_dir().join(format!("rabbit-archive-damage-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("chat.db");
    let (rootpage, page_size) = {
        let conn = open_db(&path).unwrap();
        let id = store_row(
            &conn,
            "s1",
            "assistant",
            "body",
            Some(TWO_CALLS),
            Some("thinking"),
        );
        project_row(&conn, id).unwrap();
        let rootpage: i64 = conn
            .query_row(
                "SELECT rootpage FROM sqlite_master WHERE name = 'turn_message'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let page_size: i64 = conn
            .query_row("PRAGMA page_size", [], |row| row.get(0))
            .unwrap();
        conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")
            .unwrap();
        (rootpage, page_size)
    };
    for sidecar in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(dir.join(format!("chat.db{sidecar}")));
    }
    let mut file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.seek(SeekFrom::Start(((rootpage - 1) * page_size) as u64))
        .unwrap();
    file.write_all(&[0xFF; 32]).unwrap();
    file.sync_all().unwrap();
    (dir, path)
}

/// A damaged archive must cost the cache, never the transcript.
///
/// The regression test for the incident behind [`archive_unusable`]: nine
/// damaged pages holding nothing but the four archive tables made every
/// transcript page unreadable and every turn unsavable, while every `history`
/// row — 117 of them — was intact. Both paths must still answer: the page falls
/// back to the full column, and the write stores its row while handing the
/// projection error back instead of returning it.
#[test]
fn a_damaged_archive_page_costs_the_cache_and_not_the_transcript() {
    let (dir, path) = damaged_archive_database();

    // The open survives: the four tables are still *there*, they just cannot be
    // read (`verify_schema` answers from the schema, not from their pages).
    let conn = open_db(&path).expect("a damaged archive must not fail the open");

    // The read: the page falls back to the full column and draws its thinking
    // card from the row, instead of taking the whole transcript down with it.
    let page = query_session_messages_page(&conn, "s1", None, 10).unwrap();
    assert_eq!(page.messages.len(), 1);
    assert_eq!(
        page.messages[0].reasoning_content.as_deref(),
        Some("thinking")
    );
    assert!(
        page.messages[0].reasoning_chars.is_none(),
        "the archive could not answer, so the row did"
    );

    // The write: the row is the record, so it lands, and the projection failure
    // is reported for the log rather than returned. A `?` here rolled the whole
    // turn back, which is what "cannot save" looked like from the UI.
    let (id, written, projection_error) = insert_history_row(
        &conn,
        &HistoryRow {
            session_id: "s1",
            turn_id: Some("t2"),
            role: "assistant",
            content: "after the damage",
            tool_calls: Some(TWO_CALLS),
            tool_calls_packed: None,
            reasoning_content: Some("more thinking"),
            reasoning_packed: None,
            attachments: None,
            injections: None,
            error: None,
            status: None,
            usage_meta: None,
        },
        TurnConflict::Append,
    )
    .unwrap();
    assert!(written);
    assert!(projection_error.is_some(), "the archive was not writable");
    let stored: String = conn
        .query_row(
            "SELECT content FROM history WHERE id = ?1",
            rusqlite::params![id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(stored, "after the damage");
    // And it reads back: this is the assertion that fails when a projection
    // failure takes the enclosing transaction down with it.
    let page = query_session_messages_page(&conn, "s1", None, 10).unwrap();
    assert!(page
        .messages
        .iter()
        .any(|row| row.content == "after the damage"));

    drop(conn);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The launch repair: `heal_archive` drops the four tables and projects them
/// again from `history`, so the numbers come back without the damaged pages.
#[test]
fn a_damaged_archive_is_rebuilt_from_history() {
    let (dir, path) = damaged_archive_database();
    let conn = open_db(&path).expect("a damaged archive must not fail the open");

    match heal_archive(&conn) {
        Health::ArchiveRebuilt { problems, rows } => {
            assert!(!problems.is_empty(), "the report names what was found");
            assert_eq!(rows, 1, "the stored row was projected again");
        }
        other => panic!("expected the archive to be rebuilt, got {other:?}"),
    }

    // The archive answers again: the page reads its sidecars instead of falling
    // back to the row, which is what tells a repair apart from a swallow.
    let page = query_session_messages_page(&conn, "s1", None, 10).unwrap();
    assert_eq!(page.messages.len(), 1);
    assert!(
        page.messages[0].reasoning_chars.is_some(),
        "the rebuilt archive answers the page read"
    );
    // …and the file is sound afterwards, so the next launch has nothing to do.
    assert!(matches!(heal_archive(&conn), Health::Sound));

    drop(conn);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A database written before the turn archive existed opens, upgrades in place
/// and serves its transcript.
///
/// Not part of the normal run: it needs a real file from an older install.
/// `RABBIT_LEGACY_DB=<path> cargo test --lib legacy_database -- --ignored --nocapture`
/// runs it against a **copy** — the open itself is the upgrade: the lazy
/// `ALTER`s add the columns the older build did not have, `init_schema` creates
/// the tables it did not have, and the archive starts empty (the launch backfill
/// fills it).
#[test]
#[ignore = "needs RABBIT_LEGACY_DB pointing at a database from an older build"]
fn a_database_from_an_older_build_opens_and_serves_its_transcript() {
    let Ok(source) = std::env::var("RABBIT_LEGACY_DB") else {
        panic!("set RABBIT_LEGACY_DB to a database from an older build");
    };
    let dir = std::env::temp_dir().join(format!("rabbit-legacy-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("chat.db");
    std::fs::copy(&source, &path).unwrap();

    let conn = open_db(&path).expect("an older database must open");
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM history", [], |row| row.get(0))
        .unwrap();
    println!("legacy database: {rows} history row(s)");
    assert!(rows > 0, "the copy holds history");
    // An older file is sound as it is: no repair is attempted on the way in.
    assert!(
        matches!(heal_archive(&conn), Health::Sound),
        "an older database must not read as damaged"
    );

    // The first thing a user does with it: open an old conversation.
    let session_id: String = conn
        .query_row(
            "SELECT session_id FROM history WHERE session_id IS NOT NULL ORDER BY id DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let page = query_session_messages_page(&conn, &session_id, None, 20).unwrap();
    println!(
        "session {session_id}: {} message(s) on the first page",
        page.messages.len()
    );
    assert!(!page.messages.is_empty());

    // And a write, which an upgraded file has to keep accepting: the row lands
    // and the archive the open just created takes its projection.
    let (_, written, projection_error) = insert_history_row(
        &conn,
        &HistoryRow {
            session_id: session_id.as_str(),
            turn_id: Some("after-upgrade"),
            role: "user",
            content: "written after the upgrade",
            tool_calls: None,
            tool_calls_packed: None,
            reasoning_content: None,
            reasoning_packed: None,
            attachments: None,
            injections: None,
            error: None,
            status: None,
            usage_meta: None,
        },
        TurnConflict::Append,
    )
    .unwrap();
    assert!(written);
    assert!(
        projection_error.is_none(),
        "the open created the archive, so the projection must land: {projection_error:?}"
    );
    let page = query_session_messages_page(&conn, &session_id, None, 40).unwrap();
    assert!(page
        .messages
        .iter()
        .any(|row| row.content == "written after the upgrade"));

    drop(conn);
    let _ = std::fs::remove_dir_all(&dir);
}

/// `skill_usage` counts turns per loaded skill across the archive and keeps
/// the newest timestamp — the aggregate the Skills panel and the maintenance
/// inventory read.
#[test]
fn skill_usage_aggregates_loaded_skills_across_turns() {
    let conn = archive_conn();
    let insert = |content: &str, skills: &str, stamp: &str| {
        conn.execute(
            "INSERT INTO history (session_id, role, content, timestamp) \
             VALUES ('s1', 'assistant', ?1, ?2)",
            rusqlite::params![content, stamp],
        )
        .unwrap();
        let id = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO turn_context (row_id, session_id, loaded_skills) VALUES (?1, 's1', ?2)",
            rusqlite::params![id, skills],
        )
        .unwrap();
    };
    insert("one", r#"["code-review","deploy"]"#, "2026-12-20 10:00:00");
    insert("two", r#"["code-review"]"#, "2026-12-20 11:00:00");
    insert("three", r#"["code-review"]"#, "2026-12-21 09:00:00");

    let usage = skill_usage(&conn);
    let review = usage
        .iter()
        .find(|row| row.name == "code-review")
        .expect("code-review is counted");
    assert_eq!(review.turns, 3);
    assert_eq!(review.last_used.as_deref(), Some("2026-12-21 09:00:00"));
    let deploy = usage
        .iter()
        .find(|row| row.name == "deploy")
        .expect("deploy is counted");
    assert_eq!(deploy.turns, 1);
    assert_eq!(deploy.last_used.as_deref(), Some("2026-12-20 10:00:00"));
}

#[test]
fn read_reasoning_many_returns_packed_and_plain_traces_in_one_read() {
    use super::logs::packed_optional;
    let conn = archive_conn();
    let small_id = store_row(&conn, "s1", "assistant", "a", None, Some("short trace"));
    let big_trace = format!("plan the work\n\n{}", "x".repeat(6_000));
    let big_id = store_row(&conn, "s1", "assistant", "b", None, Some(&big_trace));
    let (head, blob) = packed_optional(Some(&big_trace));
    assert!(blob.is_some(), "a multi-kB trace should pack");
    conn.execute(
        "UPDATE history SET reasoning_content = ?1, reasoning_packed = ?2 WHERE id = ?3",
        rusqlite::params![head, blob, big_id],
    )
    .unwrap();
    let no_trace_id = store_row(&conn, "s1", "user", "q", None, None);

    let batch = read_reasoning_many(
        &conn,
        &[big_id, small_id, no_trace_id, 999_999],
    )
    .unwrap();
    let map: std::collections::HashMap<i64, String> = batch.into_iter().collect();
    assert_eq!(map.get(&small_id).map(String::as_str), Some("short trace"));
    assert_eq!(map.get(&big_id).map(String::as_str), Some(big_trace.as_str()));
    assert!(!map.contains_key(&no_trace_id), "rows with no trace are omitted");
    assert_eq!(
        read_reasoning(&conn, big_id).unwrap().as_deref(),
        map.get(&big_id).map(String::as_str),
        "batch read and single-row read agree byte for byte"
    );
    assert!(read_reasoning_many(&conn, &[]).unwrap().is_empty());

    // Past SQLite's legacy 999 bind-parameter ceiling, in chunks.
    let many: Vec<i64> = (0..900).map(|i| small_id + 1000 + i).chain(std::iter::once(small_id)).chain(std::iter::once(small_id)).collect();
    let large_batch = read_reasoning_many(&conn, &many).unwrap();
    assert_eq!(
        large_batch.into_iter().filter(|(id, _)| *id == small_id).count(),
        1,
        "duplicate ids are deduped and yield one row for the row"
    );
}

#[test]
fn a_projected_page_sends_flow_anchors_alongside_the_digest() {
    let calls = r#"[
        {"task_id":"c1","kind":"tool","tool":"run_shell","status":"done","text_at":5,"outcome":{"duration_ms":12,"lines":3}},
        {"task_id":"c2","kind":"tool","tool":"file_actions","status":"done","text_at":5,"outcome":{"duration_ms":5}},
        {"task_id":"c3","kind":"tool","tool":"read_file","status":"done","text_at":18,"outcome":{"duration_ms":2}}
    ]"#;
    let conn = archive_conn();
    let row_id = store_row(&conn, "s1", "assistant", "hello world and then the answer", Some(calls), None);
    project_row(&conn, row_id).unwrap();
    let page = query_session_messages_page(&conn, "s1", None, 12).unwrap();
    let row = &page.messages[0];
    assert_eq!(row.tool_calls, None);
    let anchors: serde_json::Value =
        serde_json::from_str(row.tool_calls_anchors.as_deref().unwrap()).unwrap();
    assert_eq!(
        anchors,
        serde_json::json!([[5, "c1", 12], [5, "c2", 5], [18, "c3", 2]])
    );
}
