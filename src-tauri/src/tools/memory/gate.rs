//! `gate` part of the memory tool (see `mod.rs`).
//!
//! The admission gate a memory write has to pass: **it may not push a trusted
//! entry out of the hint**.
//!
//! Why this exists. A memory write is the only self-evolution step that runs
//! unattended and lands inside the prompt every later turn reads, and nothing
//! on the write path ever checked whether the result still answers the
//! questions it used to answer. The block a hint renders is tiny (200
//! characters, one line per entry), so an extra entry that merely *looks*
//! related can take the last slot from the entry a question is actually about —
//! a silent regression that grows with every write.
//!
//! The check is the cheap, LLM-free version of a held-out anchor set: each
//! anchor is a curated entry (never an `auto` note) asked for by its own title,
//! and it must still be **placed** in the hint after the candidate is added.
//! Anchors the corpus does not answer today are skipped — the gate guards
//! against a regression *this write* causes, it never tries to repair an
//! existing weakness.
//!
//! It is a filter, not an error handler: `None` admits the write, `Some(reason)`
//! rejects it with a sentence the writer can act on.

use std::path::Path;
use std::sync::Arc;

use super::*;

/// How many anchors one gate run replays. Each anchor costs two ranking passes
/// over the whole corpus, and the write path is not the place to spend more.
const GATE_ANCHORS: usize = 8;

/// Lowest confidence an anchor may have: below this the entry's own title is
/// not what the hint answers with, so it cannot anchor anything.
const GATE_ANCHOR_MIN_CONFIDENCE: u32 = 4;

/// Check one evolution entry about to be written.
///
/// `None` = admit. `Some(reason)` = refuse, and the reason names the anchor the
/// candidate would bury so the writer can merge into it instead.
///
/// Test-only entry point: the write path calls
/// `check_evolution_candidate_excluding` directly.
#[cfg(test)]
pub fn check_evolution_candidate(workspace_dir: &Path, entry: &EvolutionEntry) -> Option<String> {
    check_evolution_candidate_excluding(workspace_dir, entry, None)
}

/// Variant that excludes a key about to be deleted (e.g. a `conflict: true`
/// replacement) so the gate evaluates the real post-write state before the old
/// record is removed.
pub(in crate::tools::memory) fn check_evolution_candidate_excluding(
    workspace_dir: &Path,
    entry: &EvolutionEntry,
    exclude_key: Option<&str>,
) -> Option<String> {
    // A low-trust entry is never injected (`hint_candidates` skips it), so it
    // cannot take a slot from anything.
    if entry.meta.confidence <= LOW_TRUST_CONFIDENCE {
        return None;
    }
    if entry.meta.key == MAINTENANCE_PROGRESS_KEY {
        return None;
    }
    let anchors: Vec<(String, String)> = gate_anchors(workspace_dir)
        .into_iter()
        .filter(|(_, key)| exclude_key != Some(key.as_str()))
        .collect();
    if anchors.is_empty() {
        return None;
    }

    let candidate = HintCandidate {
        key: entry.meta.key.clone(),
        title: one_line(
            if entry.meta.title.is_empty() {
                &entry.meta.key
            } else {
                &entry.meta.title
            },
            MEMORY_HINT_ITEM_CHARS,
        ),
        confidence: entry.meta.confidence,
        importance: entry.meta.importance,
        score: 0,
        tier: 0,
        verified: entry.meta.source != "auto",
        views: Arc::new(EntryViews::from_texts(entry_field_texts(entry))),
    };

    // The corpus as a reader sees it today, minus the row this write replaces:
    // updating an entry is not adding one.
    let mut baseline = hint_candidates(workspace_dir, true);
    baseline.retain(|existing| {
        existing.key != candidate.key && exclude_key != Some(existing.key.as_str())
    });
    let mut with_candidate = baseline.clone();
    with_candidate.push(candidate.clone());

    for (query, key) in anchors {
        // The candidate *is* the anchor (a confirmation or a rewrite of it):
        // its slot is being kept, not taken.
        if key == candidate.key {
            continue;
        }
        let before = placed_keys(&baseline, &query);
        if !before.iter().any(|placed| placed == &key) {
            // Not findable today: a regression the gate did not cause and
            // cannot be blamed for.
            continue;
        }
        let after = placed_keys(&with_candidate, &query);
        if !after.iter().any(|placed| placed == &key) {
            return Some(format!(
                "memory gate: storing '{}' would push the trusted entry '{}' out of the hint \
                 for the query \"{}\" ({} characters of budget). Merge the fact into '{}' \
                 instead, or narrow '{}' so it stops competing for that slot.",
                candidate.key, key, query, MEMORY_HINT_BUDGET_CHARS, key, candidate.key
            ));
        }
    }
    None
}

/// The keys a hint would place for `query` over `candidates`.
fn placed_keys(candidates: &[HintCandidate], query: &str) -> Vec<String> {
    render_memory_hint(&rank_hint_candidates(candidates.to_vec(), query))
        .map(|hint| hint.keys)
        .unwrap_or_default()
}

/// The entries that stand in as anchors: curated (never `auto`), confident
/// enough that their own title is what the hint answers with.
///
/// Ordered so the set is stable between two writes — most trusted first, then
/// most used, then by key — because a gate whose anchor set reshuffles between
/// two writes would admit a pair of writes it rejects one at a time.
fn gate_anchors(workspace_dir: &Path) -> Vec<(String, String)> {
    let mut entries: Vec<EvolutionEntry> = load_evolution_entries(workspace_dir)
        .into_iter()
        .filter(|entry| entry.meta.key != MAINTENANCE_PROGRESS_KEY)
        .filter(|entry| entry.meta.source != "auto")
        .filter(|entry| entry.meta.confidence >= GATE_ANCHOR_MIN_CONFIDENCE)
        .filter(|entry| !entry.meta.title.trim().is_empty())
        .collect();
    entries.sort_by(|left, right| {
        right
            .meta
            .confidence
            .cmp(&left.meta.confidence)
            .then_with(|| right.meta.uses.cmp(&left.meta.uses))
            .then_with(|| left.meta.key.cmp(&right.meta.key))
    });
    entries.truncate(GATE_ANCHORS);
    entries
        .into_iter()
        .map(|entry| (entry.meta.title.trim().to_string(), entry.meta.key))
        .collect()
}
