//! `review` part of the memory tool (see `mod.rs`).
//!
//! The review queue: a turn that failed somewhere, or that closed by declaring
//! `[goal:DONE]`, is appended to `<workspace>/.data/evolution/review-queue.jsonl`.
//! The maintenance pass reads the queue FIRST (its inventory puts it ahead of
//! the trace window), so a fresh failure is looked at without hunting the
//! newest hundred trace files; the queue is cleared when a pass completes and
//! an interrupted pass leaves it in place.
//!
//! It is a queue, not a second trace: one line per turn (identity, reason,
//! failed step count, injected keys, head of the user text), capped at
//! [`REVIEW_QUEUE_MAX_ITEMS`] lines, newest last. Best-effort like the trace:
//! a queue file that cannot be written must never fail a turn.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// Cap of items kept in the queue file — a bound on the file, not on the pass.
pub const REVIEW_QUEUE_MAX_ITEMS: usize = 50;

/// One queued turn waiting for a retrospective look.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewItem {
    pub session_id: String,
    pub turn_id: String,
    /// RFC 3339 timestamp when the turn was queued.
    pub queued_at: String,
    /// `failed` — the turn ended in an error or a failed tool step;
    /// `goal_done` — the turn closed with `[goal:DONE]`.
    pub reason: String,
    /// Number of failed tool steps in the turn.
    #[serde(default)]
    pub failed_steps: usize,
    /// Memory keys the turn was shown.
    #[serde(default)]
    pub injected: Vec<String>,
    /// Head of the user instruction.
    #[serde(default)]
    pub user_text: String,
}

/// Where the queue lives (`<workspace>/.data/evolution/review-queue.jsonl`).
pub fn review_queue_path(workspace_dir: &Path) -> PathBuf {
    crate::workspace::evolution_state_root(workspace_dir).join("review-queue.jsonl")
}

fn read_review_lines(path: &Path) -> Vec<String> {
    fs::read_to_string(path)
        .map(|raw| {
            raw.lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(String::from)
                .collect()
        })
        .unwrap_or_default()
}

/// Append one turn to the review queue (best-effort).
///
/// The same `(session_id, turn_id)` queued twice replaces its earlier line,
/// and the file is capped at [`REVIEW_QUEUE_MAX_ITEMS`] lines (oldest dropped).
pub fn enqueue_review(workspace_dir: &Path, item: &ReviewItem) {
    let path = review_queue_path(workspace_dir);
    if let Some(parent) = path.parent() {
        if fs::create_dir_all(parent).is_err() {
            return;
        }
    }
    let Ok(line) = serde_json::to_string(item) else {
        return;
    };
    let mut lines = read_review_lines(&path);
    lines.retain(|raw| {
        serde_json::from_str::<ReviewItem>(raw)
            .map(|queued| !(queued.session_id == item.session_id && queued.turn_id == item.turn_id))
            .unwrap_or(true)
    });
    lines.push(line);
    if lines.len() > REVIEW_QUEUE_MAX_ITEMS {
        let overflow = lines.len() - REVIEW_QUEUE_MAX_ITEMS;
        lines.drain(0..overflow);
    }
    let body = format!("{}\n", lines.join("\n"));
    let _ = crate::workspace::write_atomic(&path, body.as_bytes());
}

/// The queued turns, oldest first (file order); a line that does not parse is
/// skipped rather than poisoning the rest.
pub fn pending_reviews(workspace_dir: &Path) -> Vec<ReviewItem> {
    read_review_lines(&review_queue_path(workspace_dir))
        .into_iter()
        .filter_map(|line| serde_json::from_str::<ReviewItem>(&line).ok())
        .collect()
}

/// How many turns are waiting for a retrospective look.
pub fn pending_review_count(workspace_dir: &Path) -> usize {
    pending_reviews(workspace_dir).len()
}

/// Remove only the specified `(session_id, turn_id)` entries from the queue,
/// preserving items that were not shown or not yet reviewed in this pass.
/// Deletes the file when empty. Returns how many items were removed.
pub fn remove_reviews(workspace_dir: &Path, done: &[(String, String)]) -> usize {
    if done.is_empty() {
        return 0;
    }
    let path = review_queue_path(workspace_dir);
    let lines = read_review_lines(&path);
    if lines.is_empty() {
        return 0;
    }
    let before = lines.len();
    let kept: Vec<String> = lines
        .into_iter()
        .filter(|raw| {
            serde_json::from_str::<ReviewItem>(raw)
                .map(|queued| {
                    !done
                        .iter()
                        .any(|(s, t)| s == &queued.session_id && t == &queued.turn_id)
                })
                .unwrap_or(false)
        })
        .collect();
    let removed = before.saturating_sub(kept.len());
    if kept.is_empty() {
        let _ = fs::remove_file(&path);
    } else if removed > 0 {
        let body = format!("{}\n", kept.join("\n"));
        let _ = crate::workspace::write_atomic(&path, body.as_bytes());
    }
    removed
}

/// Clear the whole queue. Production maintenance calls `remove_reviews`, which
/// drops only the entries it showed; this stays as the test-only reset.
#[cfg(test)]
pub fn clear_review_queue(workspace_dir: &Path) {
    let _ = fs::remove_file(review_queue_path(workspace_dir));
}
