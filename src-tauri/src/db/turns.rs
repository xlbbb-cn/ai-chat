//! `open_turns`: the on-disk record of the turns that are running right now.
//!
//! The registry is a per-process `HashMap` and dies with the process, so a turn
//! killed mid-answer used to leave *nothing* behind: the next launch read a
//! transcript that simply stopped, and there was no way to tell a reply the
//! provider cut short from one the app itself interrupted. This table is the
//! missing ledger — a row when a turn is published, gone when it ends, and at
//! launch whatever is left over belongs to a process that no longer exists.
//!
//! `owner` is the owning process id, so a second window sharing the database
//! never reaps a turn the first one is still streaming: only the turns of a
//! dead owner are closed out.

use rusqlite::{params, Connection};

/// Age after which an entry is closed out even when its pid still answers.
///
/// A pid can be reused by an unrelated process, and a turn cannot run for half
/// a day (it holds the sleep lock and its own round budget), so a row this old
/// is a leftover by construction.
pub(crate) const STALE_TURN_MS: i64 = 12 * 60 * 60 * 1000;

/// Record a turn as running.
///
/// Idempotent on the turn id: a reservation (`begin_exclusive`) and the
/// `chat_completion` that adopts it are the same turn, and the second write must
/// not fail on the first one's row.
pub(crate) fn open_turn(
    db: &Connection,
    turn_id: &str,
    session_id: &str,
    model: &str,
    owner: u32,
    started_at_ms: i64,
) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO open_turns (turn_id, session_id, model, owner, started_at) \
         VALUES (?1, ?2, ?3, ?4, ?5) \
         ON CONFLICT (turn_id) DO UPDATE SET \
             session_id = excluded.session_id, \
             model = excluded.model, \
             owner = excluded.owner, \
             started_at = excluded.started_at",
        params![turn_id, session_id, model, owner, started_at_ms],
    )?;
    Ok(())
}

/// Forget a turn that ended.
///
/// Keyed by the turn id alone, never by session: a winding-down turn runs its
/// cleanup after a newer turn may already own the session, and it must erase
/// only its own row.
pub(crate) fn close_turn(db: &Connection, turn_id: &str) -> rusqlite::Result<usize> {
    db.execute("DELETE FROM open_turns WHERE turn_id = ?1", params![turn_id])
}

/// What [`reap_interrupted`] found.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Interrupted {
    /// Open turns whose owner is gone.
    pub(crate) turns: usize,
    /// Assistant rows re-labelled `interrupted`.
    pub(crate) rows: usize,
}

/// Close out every turn a dead process left open.
///
/// A leftover row is a turn that never announced its end, so the assistant row
/// it left is a partial one. It keeps the text the user already saw and gains
/// `status = 'interrupted'` — which is the only place the transcript can say
/// "this reply was cut off by the app going away" rather than showing a normal
/// answer that happens to stop mid-sentence.
///
/// A row that already carries a terminal status is left exactly as it is: the
/// backend's `error` and the user's own `stopped` are both accurate, and
/// re-labelling them would invent a different history.
///
/// `owner_alive` is a parameter so the rule can be tested without a real pid.
pub(crate) fn reap_interrupted(
    db: &Connection,
    now_ms: i64,
    owner_alive: &dyn Fn(u32) -> bool,
) -> rusqlite::Result<Interrupted> {
    let open: Vec<(String, String, u32, i64)> = {
        let mut stmt = db.prepare("SELECT turn_id, session_id, owner, started_at FROM open_turns")?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, u32>(2)?,
                row.get::<_, i64>(3)?,
            ))
        })?;
        rows.filter_map(Result::ok).collect()
    };
    let mut report = Interrupted::default();
    for (turn_id, session_id, owner, started_at) in open {
        // A live owner is another window still streaming this turn; its row
        // stays and a later launch closes it out. The age check is the escape
        // hatch for a reused pid.
        if owner_alive(owner) && now_ms - started_at < STALE_TURN_MS {
            continue;
        }
        report.turns += 1;
        let marked = db.execute(
            "UPDATE history SET status = 'interrupted' \
             WHERE session_id = ?1 AND turn_id = ?2 AND role = 'assistant' \
               AND (status IS NULL OR status = '')",
            params![session_id, turn_id],
        )?;
        if marked > 0 {
            report.rows += 1;
        } else if db.execute(
            // Nothing on disk: the process died before the turn stored a word.
            // Without a row the conversation would just stop on a user message
            // with no explanation, so a bare marker says what happened. Empty
            // content keeps it out of the model's context (`hasContextContent`
            // in the webview skips it) while the transcript renders the status.
            "INSERT INTO history (session_id, turn_id, role, content, status) \
             VALUES (?1, ?2, 'assistant', '', 'interrupted') \
             ON CONFLICT (session_id, turn_id, role) DO NOTHING",
            params![session_id, turn_id],
        )? > 0
        {
            // The marker is a row like any other, so it gets an archive anchor
            // too: without one the page would fall back to the full read for
            // every transcript that ever lost a turn.
            let _ = super::project_row(db, db.last_insert_rowid());
            report.rows += 1;
        }
        close_turn(db, &turn_id)?;
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::init_schema;

    fn row(db: &Connection, session: &str, turn: &str, content: &str, status: Option<&str>) {
        db.execute(
            "INSERT INTO history (session_id, turn_id, role, content, status) \
             VALUES (?1, ?2, 'assistant', ?3, ?4)",
            params![session, turn, content, status],
        )
        .unwrap();
    }

    fn status_of(db: &Connection, turn: &str) -> Option<String> {
        db.query_row(
            "SELECT status FROM history WHERE turn_id = ?1 AND role = 'assistant'",
            params![turn],
            |row| row.get(0),
        )
        .unwrap()
    }

    fn open_count(db: &Connection) -> i64 {
        db.query_row("SELECT COUNT(*) FROM open_turns", [], |row| row.get(0))
            .unwrap()
    }

    /// The whole point: a turn a dead process left open is marked, and its row
    /// is not touched otherwise — the text the user saw stays.
    #[test]
    fn a_turn_left_open_by_a_dead_process_is_marked_interrupted() {
        let db = Connection::open_in_memory().unwrap();
        init_schema(&db).unwrap();
        open_turn(&db, "t-dead", "s-1", "m", 4242, 1_000).unwrap();
        row(&db, "s-1", "t-dead", "half an answ", None);

        let report = reap_interrupted(&db, 2_000, &|_| false).unwrap();

        assert_eq!(report, Interrupted { turns: 1, rows: 1 });
        assert_eq!(status_of(&db, "t-dead").as_deref(), Some("interrupted"));
        assert_eq!(open_count(&db), 0, "the ledger is cleared");
        let content: String = db
            .query_row("SELECT content FROM history WHERE turn_id = 't-dead'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(content, "half an answ", "the partial text is kept as it was");
    }

    /// A turn another live window is still streaming is not this launch's
    /// business: its row stays for whoever outlives it.
    #[test]
    fn a_turn_whose_owner_is_alive_is_left_alone() {
        let db = Connection::open_in_memory().unwrap();
        init_schema(&db).unwrap();
        let now = 1_000 + STALE_TURN_MS + 1;
        // A live window's turn: young, so the pid check decides on its own.
        open_turn(&db, "t-live", "s-1", "m", 1234, now - 1_000).unwrap();
        row(&db, "s-1", "t-live", "streaming", None);

        // Reused pid: alive, but the row is older than any turn can be.
        open_turn(&db, "t-stale", "s-2", "m", 1234, 1_000).unwrap();
        row(&db, "s-2", "t-stale", "old", None);

        let report = reap_interrupted(&db, now, &|_| true).unwrap();

        assert_eq!(report, Interrupted { turns: 1, rows: 1 }, "only the stale one");
        assert_eq!(status_of(&db, "t-live"), None, "a live turn is spared");
        assert_eq!(status_of(&db, "t-stale").as_deref(), Some("interrupted"));
        assert_eq!(open_count(&db), 1, "the live row keeps its entry");
    }

    /// `error` and `stopped` already say what happened; a crash after they were
    /// written must not overwrite them with a vaguer word.
    #[test]
    fn an_existing_terminal_status_is_not_relabelled() {
        let db = Connection::open_in_memory().unwrap();
        init_schema(&db).unwrap();
        open_turn(&db, "t-err", "s-1", "m", 7, 1_000).unwrap();
        row(&db, "s-1", "t-err", "boom", Some("error"));

        let report = reap_interrupted(&db, 2_000, &|_| false).unwrap();

        assert_eq!(report.turns, 1);
        assert_eq!(report.rows, 0, "nothing was re-labelled");
        assert_eq!(status_of(&db, "t-err").as_deref(), Some("error"));
        assert_eq!(open_count(&db), 0, "the entry is still closed out");
    }

    /// A turn that got no further than its user row leaves no assistant row.
    /// The ledger writes a bare marker instead, so the conversation says the
    /// reply was cut off rather than ending on a user message with no
    /// explanation.
    #[test]
    fn a_turn_with_no_row_at_all_gets_a_bare_marker() {
        let db = Connection::open_in_memory().unwrap();
        init_schema(&db).unwrap();
        open_turn(&db, "t-quiet", "s-1", "m", 9, 1_000).unwrap();

        let report = reap_interrupted(&db, 2_000, &|_| false).unwrap();

        assert_eq!(report, Interrupted { turns: 1, rows: 1 });
        let (content, status): (String, Option<String>) = db
            .query_row(
                "SELECT content, status FROM history WHERE turn_id = 't-quiet'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(content, "", "an empty marker never reaches the model");
        assert_eq!(status.as_deref(), Some("interrupted"));
        assert_eq!(open_count(&db), 0);
    }

    /// Opening the same turn twice (a reservation, then the turn that adopts
    /// it) is one entry, and closing it once is enough.
    #[test]
    fn open_is_idempotent_on_the_turn_id() {
        let db = Connection::open_in_memory().unwrap();
        init_schema(&db).unwrap();
        open_turn(&db, "t-1", "s-1", "m", 1, 1_000).unwrap();
        open_turn(&db, "t-1", "s-1", "m", 1, 1_500).unwrap();

        assert_eq!(open_count(&db), 1);
        assert_eq!(close_turn(&db, "t-1").unwrap(), 1);
        assert_eq!(close_turn(&db, "t-1").unwrap(), 0, "closing twice is silent");
        assert_eq!(open_count(&db), 0);
    }
}
