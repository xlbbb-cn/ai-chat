//! `trace` part of the memory tool (see `mod.rs`).
//!
//! The structured trace of one chat turn: which memory keys the harness
//! pointed at, which tools ran and which of them failed, and how the turn
//! ended. One JSON file per turn under `<workspace>/.data/evolution/trace/`.
//!
//! It also records every context-compression pass with the request-only
//! checkpoint note that followed it (`TraceCompression`): `obeyed` when the
//! model answered with a recall call, `lapsed` when the note ran out of
//! requests, `superseded` / `unresolved` otherwise. That is the measurement
//! the compression-recall guidance exists for — without it the guidance can
//! only be argued about, never checked.
//!
//! Why it exists. Memory could already be *written* and *maintained*, but not
//! *diagnosed*: the maintenance pass saw the corpus, never the turns it was
//! supposed to serve, so it could tidy a duplicate but never answer "which
//! memory made this turn worse". A trace is that missing evidence — it is what
//! turns "the memory feels noisy" into "entry X was injected in three turns
//! that failed at the same tool".
//!
//! It is a trace, not a transcript: keys, tool names and one line per step —
//! never a tool's output, never the model's prose. The bodies already live in
//! the corpus, and the request log already carries the rest.
//!
//! Only `self_evolution` asks for one (`llm_complete::engine` gates it), so a
//! workspace without the mode writes nothing here.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use super::*;

/// How many turn traces are kept on disk. The window is what the maintenance
/// pass reads, and a per-turn file grows without a bound otherwise.
pub const TRACE_KEEP_FILES: usize = 100;

/// Cap of the one-line step summary a trace stores.
const TRACE_STEP_SUMMARY_CHARS: usize = 160;

/// Cap of the user instruction a trace stores.
const TRACE_USER_TEXT_CHARS: usize = 200;

/// One tool step of a turn.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TraceStep {
    pub tool: String,
    pub ok: bool,
    /// The failure line of a failed call, the last line of the output when it
    /// worked. One line, truncated — the point is to recognise the step, not
    /// to replay it.
    pub summary: String,
}

/// One context-compression pass of a turn and the request-only checkpoint
/// note that followed it.
///
/// The checkpoint is the harness's imperative after a cut: verify what you
/// rely on against the stored transcript (`history_recall`) or the session
/// archive, starting with `recent`. Whether the model answered with such a
/// call is what the guidance is for — a turn that compressed and never looked
/// back leaves this entry `lapsed` or `unresolved` instead of `obeyed`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TraceCompression {
    /// `predictive` | `reactive` | `post-response` | `model-switch`.
    pub trigger: String,
    /// Total frontend messages the summary now stands in for.
    pub covered_messages: usize,
    /// The session-memory archive key the pass wrote (`session-archive-<n>`).
    pub archive_key: String,
    /// How many requests carried the checkpoint note.
    #[serde(default)]
    pub shown: u8,
    /// `pending` while in flight; then `obeyed` (the model answered with a
    /// recall call), `lapsed` (the note ran out of requests), `superseded`
    /// (a newer pass replaced it) or `unresolved` (the turn ended first).
    pub checkpoint: String,
    /// The call that obeyed it — `history_recall:recent`, `memory:search`, …
    #[serde(default)]
    pub recalled_by: Option<String>,
}

/// One turn's record (see the module docs).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TurnTrace {
    pub session_id: String,
    pub turn_id: String,
    pub started_at: String,
    /// Head of the user instruction this turn answered.
    pub user_text: String,
    /// Keys the memory layer pointed at, in injection order and without
    /// repeats. A hint is still not a use: this records what the model was
    /// *shown*, and `uses` keeps meaning "explicitly retrieved".
    pub injected: Vec<String>,
    pub steps: Vec<TraceStep>,
    /// Compression passes of this turn, in order (see `TraceCompression`).
    /// `#[serde(default)]` so traces written before compression was traced
    /// still parse.
    #[serde(default)]
    pub compressions: Vec<TraceCompression>,
    /// `completed` | `error` | `incomplete` (the turn never reached an end).
    pub outcome: String,
}

impl TurnTrace {
    pub fn new(session_id: &str, turn_id: &str, user_text: &str) -> Self {
        Self {
            session_id: session_id.to_string(),
            turn_id: turn_id.to_string(),
            started_at: chrono::Utc::now().to_rfc3339(),
            user_text: one_line(user_text, TRACE_USER_TEXT_CHARS),
            injected: Vec::new(),
            steps: Vec::new(),
            compressions: Vec::new(),
            outcome: "incomplete".to_string(),
        }
    }

    /// Record the keys a hint placed (the turn-start hint's keys are handed
    /// over by `build_initial_messages` without its rendered text).
    pub fn note_keys(&mut self, keys: &[String]) {
        for key in keys {
            if !self.injected.iter().any(|seen| seen == key) {
                self.injected.push(key.clone());
            }
        }
    }

    /// Record one tool step. `summary` is the failure line for a failed call
    /// and the last output line otherwise.
    pub fn note_step(&mut self, tool: &str, ok: bool, summary: Option<&str>) {
        self.steps.push(TraceStep {
            tool: tool.to_string(),
            ok,
            summary: one_line(summary.unwrap_or(""), TRACE_STEP_SUMMARY_CHARS),
        });
    }

    /// Record one compression pass and return its index for the checkpoint
    /// updates that follow (`shown` / `obeyed` / `lapsed`). A pass supersedes
    /// a checkpoint that was still pending: its note was replaced by the new
    /// one before the model ever answered it.
    pub fn note_compression(
        &mut self,
        trigger: &str,
        covered_messages: usize,
        archive_key: &str,
    ) -> usize {
        for entry in self.compressions.iter_mut() {
            if entry.checkpoint == "pending" {
                entry.checkpoint = "superseded".to_string();
            }
        }
        self.compressions.push(TraceCompression {
            trigger: trigger.to_string(),
            covered_messages,
            archive_key: archive_key.to_string(),
            shown: 0,
            checkpoint: "pending".to_string(),
            recalled_by: None,
        });
        self.compressions.len() - 1
    }

    /// One more request carried the checkpoint note.
    pub fn note_compression_shown(&mut self, index: usize) {
        if let Some(entry) = self.compressions.get_mut(index) {
            entry.shown = entry.shown.saturating_add(1);
        }
    }

    /// The model answered with a recall call (`by` = `tool:action`).
    pub fn note_compression_obeyed(&mut self, index: usize, by: &str) {
        if let Some(entry) = self.compressions.get_mut(index) {
            entry.checkpoint = "obeyed".to_string();
            entry.recalled_by = Some(by.to_string());
        }
    }

    /// The checkpoint ran out of requests without a recall call.
    pub fn note_compression_lapsed(&mut self, index: usize) {
        if let Some(entry) = self.compressions.get_mut(index) {
            entry.checkpoint = "lapsed".to_string();
        }
    }

    /// Called before a trace is written: a checkpoint still pending when the
    /// turn ended is `unresolved` — the model never got to answer it.
    pub fn seal_compression_checkpoints(&mut self) {
        for entry in self.compressions.iter_mut() {
            if entry.checkpoint == "pending" {
                entry.checkpoint = "unresolved".to_string();
            }
        }
    }

    /// Whether there is anything worth writing: a turn that neither looked a
    /// memory up nor ran a tool says nothing about the memory.
    pub fn has_evidence(&self) -> bool {
        !self.injected.is_empty() || !self.steps.is_empty() || !self.compressions.is_empty()
    }

    /// A turn that failed somewhere: it ended in an error, or one of its tool
    /// calls failed.
    pub fn failed(&self) -> bool {
        self.outcome != "completed" || self.steps.iter().any(|step| !step.ok)
    }

}

/// Where the traces live (`<workspace>/.data/evolution/trace`).
pub fn trace_dir(workspace_dir: &Path) -> PathBuf {
    crate::workspace::evolution_state_root(workspace_dir).join("trace")
}

/// Write one trace and keep the newest [`TRACE_KEEP_FILES`] of them.
///
/// Best-effort by design: a trace that cannot be written must never fail a
/// turn. Returns the path when the file landed.
pub fn write_turn_trace(workspace_dir: &Path, trace: &TurnTrace) -> Option<PathBuf> {
    if !trace.has_evidence() {
        return None;
    }
    let dir = trace_dir(workspace_dir);
    fs::create_dir_all(&dir).ok()?;
    let name = format!(
        "{}_{}.json",
        safe_memory_key(&trace.session_id),
        safe_memory_key(&trace.turn_id)
    );
    let path = dir.join(name);
    let body = serde_json::to_string_pretty(trace).ok()?;
    crate::workspace::write_atomic(&path, body.as_bytes()).ok()?;
    prune_traces(&dir);
    Some(path)
}

/// Drop the oldest traces past the window.
fn prune_traces(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("json"))
        .filter_map(|path| {
            let modified = fs::metadata(&path).ok()?.modified().ok()?;
            Some((modified, path))
        })
        .collect();
    if files.len() <= TRACE_KEEP_FILES {
        return;
    }
    files.sort_by(|left, right| left.0.cmp(&right.0).then_with(|| left.1.cmp(&right.1)));
    let drop_count = files.len() - TRACE_KEEP_FILES;
    for (_, path) in files.into_iter().take(drop_count) {
        let _ = fs::remove_file(path);
    }
}

/// The retained traces, newest first, at most `limit`.
pub fn recent_traces(workspace_dir: &Path, limit: usize) -> Vec<TurnTrace> {
    let dir = trace_dir(workspace_dir);
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("json"))
        .filter_map(|path| {
            let modified = fs::metadata(&path).ok()?.modified().ok()?;
            Some((modified, path))
        })
        .collect();
    files.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| right.1.cmp(&left.1)));
    files
        .into_iter()
        .take(limit)
        .filter_map(|(_, path)| {
            let raw = fs::read_to_string(&path).ok()?;
            serde_json::from_str::<TurnTrace>(&raw).ok()
        })
        .collect()
}

/// How often one memory key was pointed at across the retained traces.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyUsage {
    /// Traces in which the key was injected.
    pub hits: u32,
    /// Of those, the ones that failed somewhere (`TurnTrace::failed`).
    pub failed_hits: u32,
}

/// Per-key usage over every retained trace, plus how many traces were read.
///
/// The window size is part of the result on purpose: "no hits" only means
/// something when the window is not empty, and the caller prints both.
pub fn key_usage(workspace_dir: &Path) -> (HashMap<String, KeyUsage>, usize) {
    let traces = recent_traces(workspace_dir, TRACE_KEEP_FILES);
    let total = traces.len();
    let mut usage: HashMap<String, KeyUsage> = HashMap::new();
    for trace in &traces {
        let failed = trace.failed();
        for key in &trace.injected {
            let entry = usage.entry(key.clone()).or_default();
            entry.hits = entry.hits.saturating_add(1);
            if failed {
                entry.failed_hits = entry.failed_hits.saturating_add(1);
            }
        }
    }
    (usage, total)
}

/// Add one finished turn's usage to the entries it was shown.
///
/// `key_usage` counts over the retained traces, so a key's count disappears
/// as soon as its trace rotates out. The same numbers are therefore written
/// into the entry's front matter (`trace_hits` / `trace_failed_hits`,
/// cumulative): the panel and the maintenance inventory can read "this entry
/// was in front of the model in N turns, M of them failed" long after the
/// trace is gone.
///
/// Only the injected entries are rewritten; a turn that injected nothing
/// touches no file. Best-effort — a failed write never fails the turn.
pub fn record_trace_usage(workspace_dir: &Path, keys: &[String], failed: bool) -> usize {
    if keys.is_empty() {
        return 0;
    }
    let wanted: HashSet<&str> = keys.iter().map(|key| key.as_str()).collect();
    let mut updated = 0;
    for entry in load_evolution_entries(workspace_dir) {
        if !wanted.contains(entry.meta.key.as_str()) {
            continue;
        }
        let Some(path) = entry.path.clone() else {
            continue;
        };
        let mut updated_entry = entry;
        updated_entry.meta.trace_hits = updated_entry.meta.trace_hits.saturating_add(1);
        if failed {
            updated_entry.meta.trace_failed_hits =
                updated_entry.meta.trace_failed_hits.saturating_add(1);
        }
        if write_atomic(&path, &evolution_entry_to_md(&updated_entry)).is_ok() {
            updated += 1;
        }
    }
    updated
}
