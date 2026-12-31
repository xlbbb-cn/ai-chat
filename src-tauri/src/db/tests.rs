use super::*;

use crate::events::MaintenancePhase;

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
            model TEXT NOT NULL DEFAULT '', \
            sub_workspace TEXT NOT NULL DEFAULT ''\
        )",
        [],
    )
    .unwrap();
    // The turn archive is deliberately *not* created here: this schema is the
    // one a reader has to cope with when the projection is missing (a database
    // an older build wrote, a backfill that has not run yet), and the page read
    // must fall back rather than fail. Archive tests open `open_memory_db()`.
    conn
}

fn insert(conn: &Connection, session_id: &str, role: &str, content: &str) {
    conn.execute(
        "INSERT INTO history (session_id, role, content) VALUES (?1, ?2, ?3)",
        rusqlite::params![session_id, role, content],
    )
    .unwrap();
}

/// Same as [`insert`], returning the row id a paging caller would hold.
fn insert_id(conn: &Connection, session_id: &str, role: &str, content: &str) -> i64 {
    insert(conn, session_id, role, content);
    conn.last_insert_rowid()
}

/// A page is the newest rows, oldest first — the order the transcript mounts —
/// and it says whether an older page exists above it.
#[test]
fn a_transcript_page_is_the_newest_rows_oldest_first() {
    let conn = test_conn();
    // All user rows on purpose: this test is about paging, not turn alignment.
    for index in 1..=6 {
        insert(&conn, "s1", "user", &format!("m{index}"));
    }

    let page = query_session_messages_page(&conn, "s1", None, 3).unwrap();
    let texts: Vec<&str> = page.messages.iter().map(|row| row.content.as_str()).collect();
    assert_eq!(texts, vec!["m4", "m5", "m6"]);
    assert!(page.has_more);

    let head = query_session_messages_page(&conn, "s1", Some(page.messages[0].id), 3).unwrap();
    let texts: Vec<&str> = head.messages.iter().map(|row| row.content.as_str()).collect();
    assert_eq!(texts, vec!["m1", "m2", "m3"]);
    assert!(!head.has_more);

    // A conversation that fits in one page, and an unknown session.
    assert!(!query_session_messages_page(&conn, "s1", None, 50).unwrap().has_more);
    let empty = query_session_messages_page(&conn, "nope", None, 5).unwrap();
    assert!(empty.messages.is_empty() && !empty.has_more);
}

/// A page never opens with an answer whose question is above the window: the
/// user row that started that turn is pulled in with it.
#[test]
fn a_page_pulls_in_the_question_of_its_first_turn() {
    let conn = test_conn();
    insert_id(&conn, "s1", "user", "u1");
    insert_id(&conn, "s1", "assistant", "a1");
    insert_id(&conn, "s1", "user", "u2");
    insert_id(&conn, "s1", "assistant", "a2");
    insert_id(&conn, "s1", "user", "u3");
    insert_id(&conn, "s1", "assistant", "a3");

    // The newest three rows start on `a2`; `u2` comes with it.
    let page = query_session_messages_page(&conn, "s1", None, 3).unwrap();
    let texts: Vec<&str> = page.messages.iter().map(|row| row.content.as_str()).collect();
    assert_eq!(texts, vec!["u2", "a2", "u3", "a3"]);
    assert!(page.has_more);
}

/// Walking the pages up must cover the transcript exactly once, in order.
#[test]
fn walking_pages_up_covers_every_row_once() {
    let conn = test_conn();
    let mut expected: Vec<i64> = Vec::new();
    for turn in 0..7 {
        expected.push(insert_id(&conn, "s1", "user", &format!("u{turn}")));
        expected.push(insert_id(&conn, "s1", "assistant", &format!("a{turn}")));
    }

    let mut seen: Vec<i64> = Vec::new();
    let mut before: Option<i64> = None;
    for _ in 0..20 {
        let page = query_session_messages_page(&conn, "s1", before, 3).unwrap();
        assert!(!page.messages.is_empty(), "a page with has_more must not be empty");
        seen.splice(0..0, page.messages.iter().map(|row| row.id));
        if !page.has_more {
            break;
        }
        before = page.messages.first().map(|row| row.id);
    }
    assert_eq!(seen, expected);
}

/// An assistant-only prefix (a transcript whose first user row was deleted) has
/// no turn to pull in — the page is handed over as it stands.
#[test]
fn a_missing_turn_start_does_not_swallow_the_page() {
    let conn = test_conn();
    insert_id(&conn, "s1", "assistant", "orphan-a");
    insert_id(&conn, "s1", "assistant", "orphan-b");

    let page = query_session_messages_page(&conn, "s1", None, 5).unwrap();
    let texts: Vec<&str> = page.messages.iter().map(|row| row.content.as_str()).collect();
    assert_eq!(texts, vec!["orphan-a", "orphan-b"]);
    assert!(!page.has_more);
}

/// The turn context is every row up to and including the user message being
/// answered — no row after it, and nothing missing.
#[test]
fn the_turn_context_stops_at_the_row_it_names() {
    let conn = test_conn();
    insert_id(&conn, "s1", "user", "u1");
    insert_id(&conn, "s1", "assistant", "a1");
    let up_to = insert_id(&conn, "s1", "user", "u2");
    insert_id(&conn, "s1", "assistant", "a2");
    insert_id(&conn, "other", "user", "elsewhere");

    let rows = query_turn_context(&conn, "s1", up_to).unwrap();
    let texts: Vec<&str> = rows.iter().map(|row| row.content.as_str()).collect();
    assert_eq!(texts, vec!["u1", "a1", "u2"]);
}

/// Read and mapping together: what the model receives for a stored turn is the
/// transcript the window used to assemble by hand — the stop marker gone, the
/// injection replayed as a user message ahead of its turn, the skill named, an
/// interrupted turn that produced nothing dropped, and the attachments column
/// (never read by a turn) absent.
#[test]
fn the_turn_context_reaches_the_model_in_the_window_shape() {
    let conn = test_conn();
    insert_id(&conn, "s1", "user", "draw it");
    conn.execute(
        "INSERT INTO history (session_id, role, content, reasoning_content, tool_calls, injections) VALUES (?1, 'assistant', ?2, ?3, ?4, ?5)",
        rusqlite::params![
            "s1",
            "half an answer\n\n[Generation stopped]",
            "",
            r#"[{"name":"use_skill","skill_name":"code-review"}]"#,
            r#"[{"id":"i1","text":"and make it blue"}]"#,
        ],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO history (session_id, role, content, status) VALUES (?1, 'assistant', '', 'error')",
        rusqlite::params!["s1"],
    )
    .unwrap();
    let up_to = insert_id(&conn, "s1", "user", "thanks");

    let rows = query_turn_context(&conn, "s1", up_to).unwrap();
    let messages = crate::turn_context::build_messages(&rows);
    let shape: Vec<(String, String)> = messages
        .iter()
        .map(|message| {
            let text = match &message.content {
                serde_json::Value::String(text) => text.clone(),
                other => other.to_string(),
            };
            (message.role.clone(), text)
        })
        .collect();
    assert_eq!(
        shape,
        vec![
            ("user".to_string(), "draw it".to_string()),
            ("user".to_string(), "and make it blue".to_string()),
            ("assistant".to_string(), "half an answer".to_string()),
            ("user".to_string(), "thanks".to_string()),
        ]
    );
    assert_eq!(
        messages[2].loaded_skills.as_deref(),
        Some(["code-review".to_string()].as_slice())
    );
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

/// One session's label for the menu bar: the custom title wins, otherwise the
/// first user message (multimodal rows resolve to their text part), flattened
/// to one line; nothing stored means no label.
#[test]
fn session_label_prefers_the_title_then_the_first_message() {
    let conn = test_conn();
    insert(&conn, "first-msg", "user", "  hello\n  world  ");
    insert(&conn, "titled", "user", "first message");
    conn.execute(
        "INSERT INTO session_meta (session_id, title) VALUES (?1, ?2)",
        rusqlite::params!["titled", "My thread"],
    )
    .unwrap();
    let multimodal = r#"[{"type":"image_url","image_url":{"url":"data:image/png;base64,AAAA"}},{"type":"text","text":"describe this chart"}]"#;
    insert(&conn, "multi", "user", multimodal);
    insert(&conn, "assistant-only", "assistant", "no user row");

    assert_eq!(session_label(&conn, "titled").as_deref(), Some("My thread"));
    assert_eq!(session_label(&conn, "first-msg").as_deref(), Some("hello world"));
    assert_eq!(session_label(&conn, "multi").as_deref(), Some("describe this chart"));
    // No user message and no title: nothing to call the conversation.
    assert_eq!(session_label(&conn, "assistant-only"), None);
    assert_eq!(session_label(&conn, "never-stored"), None);
}

/// A blank title does not shadow the first message.
#[test]
fn session_label_ignores_a_blank_title() {
    let conn = test_conn();
    insert(&conn, "s", "user", "the real title");
    conn.execute(
        "INSERT INTO session_meta (session_id, title) VALUES (?1, ?2)",
        rusqlite::params!["s", "   "],
    )
    .unwrap();
    assert_eq!(session_label(&conn, "s").as_deref(), Some("the real title"));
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

/// The launch pass works on its own connection, so the app's stays free while
/// it runs: every step (the attachment scan, `quick_check`, the payload prune)
/// used to hold the window's one connection for as long as it took.
///
/// That only works if a second connection really can read and write the file
/// while the app's connection is open on it. Here the app holds an open read
/// snapshot — a window reading its transcript — the pass prunes an expired
/// payload beside it, and each connection keeps to its own consistent picture.
#[test]
fn the_launch_pass_runs_on_its_own_connection() {
    let dir = std::env::temp_dir().join(format!(
        "chat-launch-pass-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("chat.db");
    // The connection `setup` opens for the window.
    let app = crate::db::open_db(&path).unwrap();
    app.execute(
        "INSERT INTO interaction_log (session_id, interaction_type, timestamp, input_data) \
         VALUES ('s1', 'chat', datetime('now', '-40 days'), 'a payload past the window')",
        [],
    )
    .unwrap();

    app.execute_batch("BEGIN").unwrap();
    let before: i64 = app
        .query_row("SELECT length(input_data) FROM interaction_log", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert!(before > 0);

    let pass = maintenance_connection(&path).unwrap();
    let removed = gc_attachments(&pass);
    let purged = prune_log_payloads(&pass, 30).unwrap();
    assert_eq!(
        (removed, purged),
        (0, 1),
        "the expired payload is the pass's to drop"
    );
    assert!(
        db_size_bytes(&pass) > 0,
        "the size the pass reports is measured on its own connection"
    );
    let _ = (reclaimable_bytes(&pass), prunable_payload_bytes(&pass, 30));

    // The app's snapshot is untouched; the prune the pass committed on its own
    // connection is what the app reads once that snapshot ends.
    let still_there: i64 = app
        .query_row("SELECT length(input_data) FROM interaction_log", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(still_there, before);
    app.execute_batch("COMMIT").unwrap();
    let after: i64 = app
        .query_row(
            "SELECT COALESCE(length(input_data), 0) FROM interaction_log",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(after, 0, "the prune is visible to the app connection");

    let _ = std::fs::remove_dir_all(&dir);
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
            duration_ms INTEGER DEFAULT 0, error TEXT, prefix_break TEXT)",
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
    // A compression pass writes the summarizer's own request row (prefix_break
    // `summary`). It is real spend and counts in the totals, but it is not the
    // conversation's newest round and must not become "context in use".
    conn.execute(
        "INSERT INTO api_requests (session_id, model, prompt_tokens, prefix_break) \
         VALUES ('s', 'gpt-test', 90000, 'summary')",
        [],
    )
    .unwrap();
    let after_summary = session_stats(&conn, "s", 128_000).unwrap();
    assert_eq!(after_summary.context_tokens, 500);
    assert_eq!(after_summary.requests, 5);
    assert_eq!(after_summary.prompt_tokens, 93_500);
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
        token: format!("role-{id}"),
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

/// The history sidebar names the roles a conversation embedded, without their
/// prompts: the list reads `session_meta.embedded_roles` and keeps only id /
/// name / token. A session with no snapshot — or a malformed one — still
/// lists, with no roles.
#[test]
fn session_list_carries_embedded_role_names() {
    let conn = test_conn();
    insert(&conn, "with-role", "user", "q");
    insert(&conn, "with-role", "assistant", "a");
    insert(&conn, "plain", "user", "hi");
    insert(&conn, "broken", "user", "hey");

    let roles = vec![role("a", "secret prompt"), role("b", "another prompt")];
    set_embedded_roles(&conn, "with-role", &roles).unwrap();
    conn.execute(
        "INSERT INTO session_meta (session_id, embedded_roles) VALUES ('broken', 'not json')",
        [],
    )
    .unwrap();

    let sessions = query_history_sessions(&conn, None).unwrap();
    let by_id = |sid: &str| {
        sessions
            .iter()
            .find(|s| s.session_id == sid)
            .unwrap_or_else(|| panic!("session {sid} missing from the list"))
    };

    let listed = by_id("with-role");
    assert_eq!(
        listed
            .roles
            .iter()
            .map(|r| r.name.as_str())
            .collect::<Vec<_>>(),
        vec!["role-a", "role-b"],
    );
    assert_eq!(listed.roles[0].token, "role-a");
    assert!(by_id("plain").roles.is_empty());
    assert!(by_id("broken").roles.is_empty());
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

/// Plan mode is a per-conversation flag in `session_meta.plan_mode`: off by
/// default, written by the composer's switch, and untouched by everything else
/// that updates the meta row.
#[test]
fn session_plan_mode_defaults_off_and_round_trips() {
    // `open_memory_db` runs the real schema, lazy ALTER included — this is the
    // upgrade path an existing database takes.
    let conn = open_memory_db().unwrap();

    // A session that never set it (or predates the column) reads as off.
    assert!(!get_session_plan_mode(&conn, "s"));

    assert!(set_session_plan_mode(&conn, "s", true).unwrap());
    assert!(get_session_plan_mode(&conn, "s"));

    // Switching must not disturb the rest of the meta row.
    conn.execute(
        "UPDATE session_meta SET title = 'kept', favorite = 1 WHERE session_id = 's'",
        [],
    )
    .unwrap();
    assert!(!set_session_plan_mode(&conn, "s", false).unwrap());
    assert!(!get_session_plan_mode(&conn, "s"));
    let (title, favorite): (String, i64) = conn
        .query_row(
            "SELECT title, favorite FROM session_meta WHERE session_id = 's'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(title, "kept");
    assert_eq!(favorite, 1);

    // Another session is untouched.
    assert!(!get_session_plan_mode(&conn, "other"));
}

/// A fork continues the same planning conversation: it inherits the switch (and
/// the plan file copy hangs off the same `fork_session` step, outside SQL).
#[test]
fn fork_copies_plan_mode() {
    let conn = open_memory_db().unwrap();
    set_session_plan_mode(&conn, "source", true).unwrap();
    copy_plan_mode(&conn, "source", "fork").unwrap();
    assert!(get_session_plan_mode(&conn, "fork"));

    // Copying a session without the mode leaves the target off.
    copy_plan_mode(&conn, "plain", "other").unwrap();
    assert!(!get_session_plan_mode(&conn, "other"));
}

/// Research mode is the same kind of per-conversation flag in
/// `session_meta.research_mode`: off by default, independent of plan mode,
/// and untouched by everything else that updates the meta row.
#[test]
fn session_research_mode_defaults_off_and_round_trips() {
    let conn = open_memory_db().unwrap();

    assert!(!get_session_research_mode(&conn, "s"));

    assert!(set_session_research_mode(&conn, "s", true).unwrap());
    assert!(get_session_research_mode(&conn, "s"));

    // The two modes are separate columns: research mode never flips plan mode.
    assert!(!get_session_plan_mode(&conn, "s"));

    conn.execute(
        "UPDATE session_meta SET title = 'kept', favorite = 1 WHERE session_id = 's'",
        [],
    )
    .unwrap();
    assert!(!set_session_research_mode(&conn, "s", false).unwrap());
    assert!(!get_session_research_mode(&conn, "s"));
    let (title, favorite): (String, i64) = conn
        .query_row(
            "SELECT title, favorite FROM session_meta WHERE session_id = 's'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(title, "kept");
    assert_eq!(favorite, 1);

    assert!(!get_session_research_mode(&conn, "other"));
}

/// A fork continues the same research conversation: it inherits the switch
/// (and the report file copy hangs off the same `fork_session` step, outside
/// SQL).
#[test]
fn fork_copies_research_mode() {
    let conn = open_memory_db().unwrap();
    set_session_research_mode(&conn, "source", true).unwrap();
    copy_research_mode(&conn, "source", "fork").unwrap();
    assert!(get_session_research_mode(&conn, "fork"));
    assert!(!get_session_plan_mode(&conn, "fork"));

    copy_research_mode(&conn, "plain", "other").unwrap();
    assert!(!get_session_research_mode(&conn, "other"));
}

/// The composer `#` sub-workspace is written once and read back untouched by
/// everything else in the meta row; a fork inherits it.
#[test]
fn sub_workspace_round_trips_and_copies_to_a_fork() {
    let conn = test_conn();

    // A session that never picked one (or predates the column) reads as none.
    assert_eq!(get_sub_workspace(&conn, "s"), None);

    set_sub_workspace(&conn, "s", "workspace/project").unwrap();
    assert_eq!(
        get_sub_workspace(&conn, "s").as_deref(),
        Some("workspace/project")
    );

    // Title/favorite/roles updates must not clobber it.
    conn.execute(
        "UPDATE session_meta SET title = 'kept', favorite = 1 WHERE session_id = 's'",
        [],
    )
    .unwrap();
    assert_eq!(
        get_sub_workspace(&conn, "s").as_deref(),
        Some("workspace/project")
    );

    // A blank value never overwrites a pinned folder.
    set_sub_workspace(&conn, "s", "   ").unwrap();
    assert_eq!(
        get_sub_workspace(&conn, "s").as_deref(),
        Some("workspace/project")
    );

    // The branch continues in the same folder; forking an unpinned session
    // leaves the target unpinned instead of inventing one.
    copy_sub_workspace(&conn, "s", "fork").unwrap();
    assert_eq!(
        get_sub_workspace(&conn, "fork").as_deref(),
        Some("workspace/project")
    );
    copy_sub_workspace(&conn, "plain", "other").unwrap();
    assert_eq!(get_sub_workspace(&conn, "other"), None);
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
    let (provisional, inserted, _) = insert_history_row(
        &conn,
        &turn_row(Some("turn-1"), "half an ans", Some("error")),
        TurnConflict::Complete,
    )
    .unwrap();
    assert!(inserted, "the backend's write is the first row of this turn");
    // The webview's write of the same turn: richer, and it must win.
    let (stored, replaced, _) = insert_history_row(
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
/// webview already stored with at least as much text keeps the webview's row,
/// because that one carries what the UI actually rendered.
#[test]
fn the_backend_keeps_a_row_that_says_at_least_as_much() {
    let conn = Connection::open_in_memory().unwrap();
    init_schema(&conn).unwrap();
    insert_history_row(
        &conn,
        &turn_row(Some("turn-2"), "what the UI rendered, in full", None),
        TurnConflict::Overwrite,
    )
    .unwrap();
    let (_, replaced, _) = insert_history_row(
        &conn,
        &turn_row(Some("turn-2"), "what the backend saw", None),
        TurnConflict::Complete,
    )
    .unwrap();
    assert!(!replaced, "a shorter row must not replace the webview's");
    assert_eq!(
        history_state(&conn),
        (1, "what the UI rendered, in full".to_string())
    );
}

/// A turn settled from a partial mirror (its terminal event was lost) leaves a
/// truncated row behind, and that row used to win the conflict for good. The
/// complete text replaces it — status included, because the reply did finish
/// and the `stopped` marker was the app's own guess.
#[test]
fn a_complete_row_replaces_a_truncated_one() {
    let conn = Connection::open_in_memory().unwrap();
    init_schema(&conn).unwrap();
    insert_history_row(
        &conn,
        &turn_row(Some("turn-3"), "half an ans", Some("stopped")),
        TurnConflict::Overwrite,
    )
    .unwrap();
    let (_, replaced, _) = insert_history_row(
        &conn,
        &turn_row(Some("turn-3"), "the whole answer", None),
        TurnConflict::Complete,
    )
    .unwrap();
    assert!(replaced, "the complete text wins over the truncated one");
    assert_eq!(history_state(&conn), (1, "the whole answer".to_string()));
    let status: Option<String> = conn
        .query_row(
            "SELECT status FROM history WHERE turn_id = 'turn-3'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(status, None, "a finished turn carries no failure marker");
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

/// The launch pass is followed by a screen that closes on a settled phase, so
/// the state has to move forward only: a late step of a finished run must not
/// be able to reopen the wait, while a *new* pass (a workspace switch) starts
/// from `begin` and may go through the same steps again.
#[test]
fn the_launch_pass_only_moves_forward() {
    let mut state = MaintenanceState::default();
    assert_eq!(state.phase, MaintenancePhase::Idle);

    state.begin();
    assert_eq!(state.phase, MaintenancePhase::Checking);
    state.work(MaintenancePhase::Compacting);
    assert_eq!(state.phase, MaintenancePhase::Compacting);

    state.settle(MaintenancePhase::Done, 525_000_000, 96_000_000);
    assert_eq!(state.phase, MaintenancePhase::Done);
    // A stale "still compacting" from the thread that already settled.
    state.work(MaintenancePhase::Compacting);
    assert_eq!(state.phase, MaintenancePhase::Done);

    // The next pass clears the previous numbers.
    state.begin();
    assert_eq!(
        (state.phase, state.bytes_before, state.bytes_after),
        (MaintenancePhase::Checking, 0, 0)
    );
}

/// A database created before PATCH v2.22 has an `agent_missions` table without
/// the task brief's two columns; opening the schema adds them lazily (like
/// `help_notes` / `bus_id`) and the old rows read as empty strings.
#[test]
fn agent_missions_gains_the_objective_and_preconditions_columns_on_an_old_db() {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE agent_missions (\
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
    )
    .unwrap();
    db.execute(
        "INSERT INTO agent_missions (mission_id, session_id, agent_id, root_task_description) \
         VALUES ('old', 's1', 'a', 'an old mission')",
        [],
    )
    .unwrap();

    init_schema(&db).unwrap();

    let mut stmt = db
        .prepare("PRAGMA table_info(agent_missions)")
        .expect("pragma");
    let columns: Vec<String> = stmt
        .query_map([], |row| row.get::<_, String>(1))
        .expect("query")
        .collect::<Result<_, _>>()
        .expect("columns");
    assert!(columns.contains(&"root_task_objective".to_string()));
    assert!(columns.contains(&"root_task_preconditions".to_string()));

    let (objective, preconditions): (String, String) = db
        .query_row(
            "SELECT root_task_objective, root_task_preconditions FROM agent_missions \
             WHERE mission_id = 'old'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("old row reads with empty defaults");
    assert_eq!(objective, "");
    assert_eq!(preconditions, "");
}
