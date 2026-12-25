//! `panel` part of the memory tool (see `mod.rs`).
use serde::Serialize;
use std::collections::HashSet;
use std::fs;
use std::path::Path;
use tauri::State;

use super::*;

/// One row of the read-only memory panel.
#[derive(Debug, Clone, Serialize)]
pub struct EvolutionMemoryView {
    pub rank: usize,
    pub key: String,
    pub title: String,
    pub kind: String,
    pub tags: Vec<String>,
    pub importance: u32,
    pub confidence: u32,
    /// Times a real result contradicted this fact (never reset).
    pub contradictions: u32,
    /// One-line reason of the most recent conflict.
    pub last_conflict: Option<String>,
    pub evidence: u32,
    pub uses: u32,
    /// Cumulative turns in which this entry was injected.
    pub trace_hits: u32,
    /// Of those, the turns that failed somewhere.
    pub trace_failed_hits: u32,
    pub pinned: bool,
    pub source: String,
    pub updated_at: String,
    pub chars: usize,
    pub score: f64,
    pub injected: bool,
}

/// Build the ranked panel view. Uses the same ranking and the same tiered
/// renderer as the prompt, so the panel literally shows what the model sees.
pub fn evolution_memory_view(workspace_dir: &Path) -> Vec<EvolutionMemoryView> {
    let ranked = ranked_evolution_entries(workspace_dir);
    let rendered = render_ranked_entries(&ranked, EVOLUTION_CONTEXT_BUDGET_CHARS);
    let injected: HashSet<&str> = rendered.injected.iter().map(|key| key.as_str()).collect();
    ranked
        .iter()
        .enumerate()
        .map(|(index, scored)| EvolutionMemoryView {
            rank: index + 1,
            key: scored.entry.meta.key.clone(),
            title: scored.entry.display_title(),
            kind: scored.entry.meta.kind.clone(),
            tags: scored.entry.meta.tags.clone(),
            importance: scored.entry.meta.importance,
            confidence: scored.entry.meta.confidence,
            contradictions: scored.entry.meta.contradictions,
            last_conflict: scored.entry.meta.last_conflict.clone(),
            evidence: scored.entry.meta.evidence,
            uses: scored.entry.meta.uses,
            trace_hits: scored.entry.meta.trace_hits,
            trace_failed_hits: scored.entry.meta.trace_failed_hits,
            pinned: scored.entry.meta.pinned,
            source: scored.entry.meta.source.clone(),
            updated_at: scored.entry.meta.updated_at.clone(),
            chars: scored.entry.chars(),
            score: (scored.score * 100.0).round() / 100.0,
            injected: injected.contains(scored.entry.meta.key.as_str()),
        })
        .collect()
}

pub(crate) fn list_evolution_memory(state: State<'_, crate::AppState>) -> Vec<EvolutionMemoryView> {
    let workspace_dir = crate::util::lock_recover(&state.workspace_dir).clone();
    let _ = persist_evolution_migration(&workspace_dir);
    evolution_memory_view(&workspace_dir)
}

pub(crate) fn read_evolution_entry(
    state: State<'_, crate::AppState>,
    key: String,
) -> Result<String, String> {
    let workspace_dir = crate::util::lock_recover(&state.workspace_dir).clone();
    let ranked = ranked_evolution_entries(&workspace_dir);
    if let Some(index) = resolve_entry_index(
        &ranked
            .iter()
            .map(|scored| scored.entry.clone())
            .collect::<Vec<_>>(),
        &key,
    ) {
        return Ok(evolution_entry_to_md(&ranked[index].entry));
    }
    if let Some((_, path)) = find_archived_entry(&workspace_dir, &key) {
        return fs::read_to_string(&path).map_err(|error| error.to_string());
    }
    Err(format!("No evolution memory found for key '{key}'."))
}

pub(crate) fn list_archived_skills(state: State<'_, crate::AppState>) -> Vec<ArchivedSkill> {
    let workspace_dir = crate::util::lock_recover(&state.workspace_dir).clone();
    collect_archived_skills(&workspace_dir)
}

// ─── Tests ───────────────────────────────────────────────────────────────────
