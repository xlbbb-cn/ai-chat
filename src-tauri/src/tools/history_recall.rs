//! `history_recall` — read this session's own compressed messages back.
//!
//! Compression replaces older messages in the prompt with a summary; the rows
//! themselves stay in `history` untouched (`db/archive.rs`), so a detail the
//! summary lost — an exact path, a command, a number, the user's own wording —
//! is still there verbatim. This tool is the way back to it: `recent` lists the
//! newest stored messages of the session (id, role, timestamp and a one-line
//! preview) — the discovery move when there is no id and no query yet, which
//! is exactly the state a compression leaves behind; `grep` finds message ids
//! by literal text or a regular expression; `read` returns the messages of an
//! id range in full.
//!
//! The tool is read-only and pinned to the calling session by construction:
//! every statement filters on `session_id = ?1`, so it can never reach another
//! conversation's transcript (the same boundary `session_activity` states for
//! its feed — here it is enforced by the query rather than by what is stored).
//!
//! Results are capped on purpose: a recall result is appended at the tail of
//! the next prompt, i.e. it is pure uncached input, and the whole reason the
//! summary existed is that a prompt is expensive. A narrow question and a
//! narrow range beat one large dump.

use rusqlite::Connection;
use serde_json::Value;
use tauri::{AppHandle, Manager};

use crate::llm_client::content_to_text;
use crate::AppState;

/// The largest slice of one message `read` returns.
const MESSAGE_CHARS: usize = 1_500;
/// The whole output of one call, header included.
const OUTPUT_CHARS: usize = 6_000;
/// Most matches one `grep` reports.
const MAX_MATCHES: usize = 20;
/// Newest rows `grep` scans before giving up.
const SCAN_ROWS: i64 = 2_000;
/// Characters of context `grep` shows around a match.
const SNIPPET_CHARS: usize = 160;
/// Messages one `read` range may cover at most.
const MAX_RANGE: i64 = 40;
/// Characters of the one-line preview `recent` prints per message.
const PREVIEW_CHARS: usize = 120;

pub(crate) fn handle(app: &AppHandle, args: &Value, session_id: Option<&str>) -> String {
    let Some(session_id) = session_id else {
        return "Error: history_recall needs a chat session — it is only available inside a chat turn."
            .to_string();
    };
    let state = app.state::<AppState>();
    let db = crate::db::lock_db(&state);
    match args["action"].as_str().unwrap_or("") {
        "recent" => recent(&db, session_id, args),
        "grep" => grep(&db, session_id, args),
        "read" => read(&db, session_id, args),
        other => format!(
            "Error: unknown action `{other}` for history_recall — use \"recent\" (list the newest ids), \"grep\" (query) or \"read\" (id, or start/end)."
        ),
    }
}

/// The text a stored `history.content` carries: plain text, or a JSON part
/// array (`content_to_text` understands the parts).
fn flatten(content: &str) -> String {
    let trimmed = content.trim_start();
    if trimmed.starts_with('[') {
        if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
            return content_to_text(&value);
        }
    }
    content.to_string()
}

/// One stored row as `(id, role, content, timestamp)`.
fn history_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<(i64, String, String, String)> {
    Ok((
        row.get::<_, i64>(0)?,
        row.get::<_, String>(1)?,
        row.get::<_, Option<String>>(2)?.unwrap_or_default(),
        row.get::<_, String>(3)?,
    ))
}

/// The newest stored messages of this session, oldest first, each as
/// `#id [role] timestamp` plus a one-line preview: the discovery move after a
/// compression, when there is neither an id nor a query to start from. Pass
/// `before` with the oldest id shown to walk further back.
fn recent(db: &Connection, session_id: &str, args: &Value) -> String {
    let limit = args["limit"].as_u64().unwrap_or(12).clamp(1, MAX_MATCHES as u64) as usize;
    let before = args["before"].as_i64();
    let sql = if before.is_some() {
        "SELECT id, role, content, COALESCE(timestamp, '') FROM history \
         WHERE session_id = ?1 AND id < ?2 ORDER BY id DESC LIMIT ?3"
    } else {
        "SELECT id, role, content, COALESCE(timestamp, '') FROM history \
         WHERE session_id = ?1 ORDER BY id DESC LIMIT ?2"
    };
    let mut stmt = match db.prepare(sql) {
        Ok(stmt) => stmt,
        Err(err) => return format!("Error: {err}"),
    };
    let rows = if let Some(before_id) = before {
        stmt.query_map(
            rusqlite::params![session_id, before_id, limit as i64],
            history_row,
        )
    } else {
        stmt.query_map(rusqlite::params![session_id, limit as i64], history_row)
    };
    let mut rows = match rows {
        Ok(rows) => rows.filter_map(Result::ok).collect::<Vec<_>>(),
        Err(err) => return format!("Error: {err}"),
    };
    if rows.is_empty() {
        return match before {
            Some(before_id) => format!(
                "No stored message of this session has an id below #{before_id} (this tool only sees this session's own history)."
            ),
            None => "This session has no stored message yet.".to_string(),
        };
    }
    rows.reverse();
    let mut out = format!(
        "{} newest stored message(s) of this session, oldest first — read one back with action \"read\" and its id:\n",
        rows.len()
    );
    for (id, role, content, timestamp) in rows {
        let preview = preview_line(&flatten(&content), PREVIEW_CHARS);
        let block = format!("#{id} [{role}] {timestamp}\n{preview}\n\n");
        if out.chars().count() + block.chars().count() > OUTPUT_CHARS {
            out.push_str(
                "[… output budget reached — pass `before` with the oldest id shown to go further back …]\n",
            );
            break;
        }
        out.push_str(&block);
    }
    out.trim_end().to_string()
}

/// One-line head of a stored message: whitespace collapsed, cut at `max_chars`.
fn preview_line(text: &str, max_chars: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max_chars {
        return flat;
    }
    let head: String = flat.chars().take(max_chars).collect();
    format!("{head}…")
}

fn grep(db: &Connection, session_id: &str, args: &Value) -> String {
    let query = args["query"].as_str().unwrap_or("").trim();
    if query.is_empty() {
        return "Error: `query` is required for history_recall action \"grep\".".to_string();
    }
    let limit = args["limit"].as_u64().unwrap_or(8).clamp(1, MAX_MATCHES as u64) as usize;
    let pattern = match regex::RegexBuilder::new(query)
        .case_insensitive(true)
        .size_limit(1 << 20)
        .build()
    {
        Ok(pattern) => pattern,
        Err(err) => return format!("Error: invalid regular expression: {err}"),
    };

    let mut stmt = match db.prepare(
        "SELECT id, role, content, COALESCE(timestamp, '') FROM history \
         WHERE session_id = ?1 ORDER BY id DESC LIMIT ?2",
    ) {
        Ok(stmt) => stmt,
        Err(err) => return format!("Error: {err}"),
    };
    let rows = stmt.query_map(rusqlite::params![session_id, SCAN_ROWS], |row| {
        let content: Option<String> = row.get(2)?;
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            content.unwrap_or_default(),
            row.get::<_, String>(3)?,
        ))
    });
    let mut matches: Vec<String> = Vec::new();
    let mut scanned = 0usize;
    let rows = match rows {
        Ok(rows) => rows,
        Err(err) => return format!("Error: {err}"),
    };
    for row in rows.filter_map(Result::ok) {
        scanned += 1;
        let (id, role, content, timestamp) = row;
        let text = flatten(&content);
        let Some(found) = pattern.find(&text) else {
            continue;
        };
        let line = snippet_line(&text, found.start(), found.end());
        let head = format!("#{id} [{role}] {timestamp}");
        let line = format!("{head}\n{line}");
        if matches.iter().map(|m| m.chars().count()).sum::<usize>() + line.chars().count()
            > OUTPUT_CHARS
        {
            break;
        }
        matches.push(line);
        if matches.len() >= limit {
            break;
        }
    }

    if matches.is_empty() {
        return format!(
            "No message of this session matches /{query}/ (scanned {scanned} stored message(s); this tool only sees this session's own history)."
        );
    }
    matches.reverse();
    let mut out = format!(
        "{n} match(es) for /{query}/ in this session's stored history, oldest first — \
         read one back with action \"read\" and its id:\n\n",
        n = matches.len()
    );
    out.push_str(&matches.join("\n\n"));
    out
}

/// One line of context around a match, bounded to `SNIPPET_CHARS`.
fn snippet_line(text: &str, start: usize, end: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= SNIPPET_CHARS {
        return chars.iter().collect::<String>().replace('\n', " ");
    }
    let start_char = text[..start].chars().count();
    let end_char = text[..end].chars().count();
    let half = SNIPPET_CHARS / 2;
    let from = start_char.saturating_sub(half);
    let to = (end_char + half).min(chars.len());
    let mut snippet: String = chars[from..to].iter().collect();
    snippet = snippet.replace('\n', " ");
    if from > 0 {
        snippet = format!("…{snippet}");
    }
    if to < chars.len() {
        snippet.push('…');
    }
    snippet
}

fn read(db: &Connection, session_id: &str, args: &Value) -> String {
    let (mut start, mut end) = match args["id"].as_i64() {
        Some(id) => (id, id),
        None => match (args["start"].as_i64(), args["end"].as_i64()) {
            (Some(start), Some(end)) if end >= start => (start, end),
            (Some(start), None) => (start, start + MAX_RANGE - 1),
            (None, Some(end)) => (end - MAX_RANGE + 1, end),
            _ => {
                return "Error: history_recall action \"read\" needs `id`, or `start` and `end` (the ids `recent` or `grep` print)."
                    .to_string();
            }
        },
    };
    if end - start >= MAX_RANGE {
        end = start + MAX_RANGE - 1;
    }
    if start > end {
        std::mem::swap(&mut start, &mut end);
    }
    let mut stmt = match db.prepare(
        "SELECT id, role, content, COALESCE(timestamp, '') FROM history \
         WHERE session_id = ?1 AND id >= ?2 AND id <= ?3 ORDER BY id ASC LIMIT ?4",
    ) {
        Ok(stmt) => stmt,
        Err(err) => return format!("Error: {err}"),
    };
    let rows = stmt.query_map(
        rusqlite::params![session_id, start, end, MAX_RANGE],
        |row| {
            let content: Option<String> = row.get(2)?;
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                content.unwrap_or_default(),
                row.get::<_, String>(3)?,
            ))
        },
    );
    let rows = match rows {
        Ok(rows) => rows.filter_map(Result::ok).collect::<Vec<_>>(),
        Err(err) => return format!("Error: {err}"),
    };
    if rows.is_empty() {
        return format!(
            "No stored message of this session has an id in #{start}–#{end}. Ids are the ones `recent` or `grep` print; this tool only sees this session's own history."
        );
    }

    let mut out = format!(
        "{} stored message(s) of this session, verbatim (#{start}–#{end}, ids printed by \"recent\" or \"grep\"):\n",
        rows.len()
    );
    for (id, role, content, timestamp) in rows {
        let text = flatten(&content);
        let full: Vec<char> = text.chars().collect();
        let clipped = full.len() > MESSAGE_CHARS;
        let body: String = full.iter().take(MESSAGE_CHARS).collect();
        let tail = if clipped {
            format!("\n[… {} more character(s) in this message …]", full.len() - MESSAGE_CHARS)
        } else {
            String::new()
        };
        let block = format!("#{id} [{role}] {timestamp}\n{body}{tail}");
        if out.chars().count() + block.chars().count() > OUTPUT_CHARS {
            out.push_str("\n[… output budget reached — read a narrower range or grep for the detail …]");
            break;
        }
        out.push_str(&block);
        out.push_str("\n\n");
    }
    out.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_db() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE history (id INTEGER PRIMARY KEY, session_id TEXT, role TEXT, \
             content TEXT, timestamp DATETIME DEFAULT CURRENT_TIMESTAMP);",
        )
        .unwrap();
        db.execute_batch(
            "INSERT INTO history (id, session_id, role, content) VALUES \
             (1, 's1', 'user', 'rename src/retry.rs to src/backoff.rs'), \
             (2, 's1', 'assistant', 'done — the retry loop now lives in src/backoff.rs'), \
             (3, 's2', 'user', 'another conversation: retry.rs is unrelated');",
        )
        .unwrap();
        db
    }

    #[test]
    fn grep_only_sees_the_callers_session() {
        let db = test_db();
        let args = serde_json::json!({ "action": "grep", "query": "retry\\.rs" });
        let out = grep(&db, "s1", &args);
        assert!(out.contains("#1 [user]"), "{out}");
        // The other session's message has the same words and must not appear.
        assert!(!out.contains("#3 [user]"), "{out}");
        assert!(!out.contains("unrelated"), "{out}");
    }

    #[test]
    fn grep_treats_the_query_as_a_regular_expression() {
        let db = test_db();
        let args = serde_json::json!({ "action": "grep", "query": "backoff\\.rs$" });
        let out = grep(&db, "s1", &args);
        assert!(out.contains("#2 [assistant]"), "{out}");
        // A broken pattern is reported, not silently matched as a literal.
        let bad = grep(&db, "s1", &serde_json::json!({ "action": "grep", "query": "(" }));
        assert!(bad.starts_with("Error: invalid regular expression"), "{bad}");
    }

    #[test]
    fn recent_lists_the_newest_messages_and_pages_back() {
        let db = test_db();
        let out = recent(&db, "s1", &serde_json::json!({ "action": "recent" }));
        // Only this session's rows; oldest first; ids and a preview line.
        assert!(out.contains("#1 [user]"), "{out}");
        assert!(out.contains("#2 [assistant]"), "{out}");
        assert!(!out.contains("#3 [user]"), "{out}");
        assert!(out.contains("rename src/retry.rs"), "{out}");
        assert!(
            out.find("#1 [user]").unwrap() < out.find("#2 [assistant]").unwrap(),
            "{out}"
        );

        // `limit` keeps the newest rows, still printed oldest first.
        let one = recent(
            &db,
            "s1",
            &serde_json::json!({ "action": "recent", "limit": 1 }),
        );
        assert!(one.contains("#2 [assistant]"), "{one}");
        assert!(!one.contains("#1 [user]"), "{one}");

        // `before` walks further back: strictly older than the given id.
        let older = recent(
            &db,
            "s1",
            &serde_json::json!({ "action": "recent", "before": 2 }),
        );
        assert!(older.contains("#1 [user]"), "{older}");
        assert!(!older.contains("#2 [assistant]"), "{older}");

        // Nothing older is a sentence, not an error.
        let none = recent(
            &db,
            "s1",
            &serde_json::json!({ "action": "recent", "before": 1 }),
        );
        assert!(none.starts_with("No stored message"), "{none}");
    }

    #[test]
    fn recent_previews_are_one_line_and_bounded() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE history (id INTEGER PRIMARY KEY, session_id TEXT, role TEXT, \
             content TEXT, timestamp DATETIME DEFAULT CURRENT_TIMESTAMP);",
        )
        .unwrap();
        let long = format!("first line\n\n{}\ntail", "x".repeat(400));
        db.execute(
            "INSERT INTO history (id, session_id, role, content) VALUES (1, 's1', 'assistant', ?1)",
            rusqlite::params![long],
        )
        .unwrap();
        let out = recent(&db, "s1", &serde_json::json!({ "action": "recent" }));
        let preview = out.lines().nth(2).unwrap_or("");
        assert!(preview.chars().count() <= PREVIEW_CHARS + 1, "{preview}");
        assert!(preview.ends_with('…'), "{preview}");
        assert!(
            !out.contains("tail"),
            "the far end of the message is not in the preview: {out}"
        );
    }

    #[test]
    fn read_returns_the_range_verbatim_and_stays_in_the_session() {
        let db = test_db();
        let out = read(&db, "s1", &serde_json::json!({ "action": "read", "start": 1, "end": 3 }));
        assert!(out.contains("#1 [user]"), "{out}");
        assert!(out.contains("rename src/retry.rs to src/backoff.rs"), "{out}");
        assert!(out.contains("#2 [assistant]"), "{out}");
        // id 3 belongs to s2: the range reaches over it and gets nothing.
        assert!(!out.contains("#3 [user]"), "{out}");

        let single = read(&db, "s1", &serde_json::json!({ "action": "read", "id": 2 }));
        assert!(single.contains("#2 [assistant]"), "{single}");
        assert!(!single.contains("#1 [user]"), "{single}");

        // No id and no range: an error that says how to call it.
        let refused = read(&db, "s1", &serde_json::json!({ "action": "read" }));
        assert!(refused.starts_with("Error: history_recall"), "{refused}");
    }

    #[test]
    fn a_large_range_is_capped_to_the_output_budget() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE history (id INTEGER PRIMARY KEY, session_id TEXT, role TEXT, \
             content TEXT, timestamp DATETIME DEFAULT CURRENT_TIMESTAMP);",
        )
        .unwrap();
        let big = "x".repeat(5_000);
        for id in 1..=30 {
            db.execute(
                "INSERT INTO history (id, session_id, role, content) VALUES (?1, 's1', 'user', ?2)",
                rusqlite::params![id, format!("message {id} {big}")],
            )
            .unwrap();
        }
        let out = read(&db, "s1", &serde_json::json!({ "action": "read", "start": 1, "end": 30 }));
        // The budget, not the range, decides: the tail says so.
        assert!(out.contains("output budget reached"), "{out}");
        assert!(out.chars().count() <= OUTPUT_CHARS + 200, "{}", out.chars().count());
        // A clipped message is marked, never silently shortened.
        assert!(out.contains("more character(s) in this message"), "{out}");
    }
}
