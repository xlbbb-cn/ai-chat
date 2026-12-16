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
    let (id, written) = insert_history_row(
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
