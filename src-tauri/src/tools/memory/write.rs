//! `write` part of the memory tool (see `mod.rs`).
use crate::util::truncate_with_ellipsis;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use super::*;

#[derive(Debug)]
pub struct UpsertOutcome {
    /// State after the call. When [`Self::deleted`] is set this is the record
    /// that was removed (its last state), because there is nothing left on disk.
    pub entry: EvolutionEntry,
    pub merged_into: Option<String>,
    pub created: bool,
    /// Trust before this call, so the caller can report the delta.
    pub confidence_before: u32,
    /// The stored fact was refuted and removed from disk — together with every
    /// file that stated the same fact.
    pub deleted: bool,
    /// Keys of the files the refutation removed (more than one when the same
    /// fact lived in several copies).
    pub removed_keys: Vec<String>,
    /// One-line reason supplied with the conflict, echoed back: the file that
    /// would have carried it is gone.
    pub conflict_note: Option<String>,
    /// The corrected fact written in the same call, when `content` was given.
    pub replacement: Option<EvolutionEntry>,
}

/// The `TERM_GROUPS` topics an entry's *name* (key + title) belongs to, as
/// the group's English head word.
///
/// `tokenize` already expands every member of a group to the others (a title
/// saying `解释器` yields `interpreter` too), so this is a membership test
/// over the name's tokens, not a second vocabulary. The head word is the
/// group's first ASCII member — the form the English keys are written in, so
/// an inferred tag equals the tag a writer would have typed. Deduped, in
/// `TERM_GROUPS` order (stable: a set of tags must not reshuffle between
/// two writes of the same name).
pub(in crate::tools::memory) fn inferred_tags(name_texts: &[String]) -> Vec<String> {
    let tokens: HashSet<String> = name_texts.iter().flat_map(|text| tokenize(text)).collect();
    TERM_GROUPS
        .iter()
        .enumerate()
        .filter(|(id, _)| tokens.contains(&term_group_canonical(*id)))
        .filter_map(|(_, group)| group.iter().find(|term| term.is_ascii()).copied())
        .map(str::to_string)
        .collect()
}

pub(in crate::tools::memory) fn find_similar(
    entries: &[EvolutionEntry],
    title: &str,
    tags: &[String],
) -> Option<usize> {
    let title_norm = normalize_text(title);
    if title_norm.is_empty() {
        return None;
    }
    let incoming_tokens: HashSet<String> = tokenize(title).into_iter().collect();
    let incoming_tags: HashSet<String> = tags
        .iter()
        .map(|tag| tag.trim().to_lowercase())
        .filter(|tag| !tag.is_empty())
        .collect();

    let mut best: Option<(f64, usize)> = None;
    for (index, entry) in entries.iter().enumerate() {
        let candidate_title = normalize_text(&entry.meta.title);
        let candidate_tokens: HashSet<String> = tokenize(&entry.meta.title)
            .into_iter()
            .chain(tokenize(&entry.meta.key))
            .collect();
        let candidate_tags: HashSet<String> = entry
            .meta
            .tags
            .iter()
            .map(|tag| tag.trim().to_lowercase())
            .filter(|tag| !tag.is_empty())
            .collect();

        let exact_title = !candidate_title.is_empty() && candidate_title == title_norm;
        let token_similarity = jaccard(&incoming_tokens, &candidate_tokens);
        let tag_similarity = jaccard(&incoming_tags, &candidate_tags);
        let both_untagged = incoming_tags.is_empty() && candidate_tags.is_empty();
        let similarity = if exact_title {
            1.0
        } else if token_similarity >= 0.6 && tag_similarity >= 0.5 {
            token_similarity + tag_similarity / 2.0
        } else if both_untagged && token_similarity >= 0.75 {
            // Most stored entries carry no tags; require a higher title/key
            // overlap so near-duplicates still merge without conflating topics.
            token_similarity
        } else {
            continue;
        };

        if best.map(|(score, _)| similarity > score).unwrap_or(true) {
            best = Some((similarity, index));
        }
    }
    best.map(|(_, index)| index)
}

pub(in crate::tools::memory) fn resolve_entry_index(
    entries: &[EvolutionEntry],
    key: &str,
) -> Option<usize> {
    let safe = safe_memory_key(key);
    entries.iter().position(|entry| {
        entry.meta.key == key
            || entry.meta.key == safe
            || entry
                .meta
                .aliases
                .iter()
                .any(|alias| alias == key || alias == &safe)
            || entry
                .path
                .as_ref()
                .and_then(|path| path.file_stem())
                .and_then(|stem| stem.to_str())
                .map(|stem| stem == safe)
                .unwrap_or(false)
    })
}

/// Insert or update an evolution entry.
///
/// The same key is an upsert (evidence += 1). A *similar* title/tag pair with a
/// different key is merged into the existing entry instead of creating a
/// second file — that is what keeps auto-recorded conclusions from piling up.
///
/// A plain re-add also counts as a **confirmation**: it raises `confidence` by
/// one. [`upsert_evolution_entry_trusted`] refutes a fact instead, which
/// **deletes** the stored record rather than keeping it at the lowest trust.
#[allow(clippy::too_many_arguments)]
pub fn upsert_evolution_entry(
    workspace_dir: &Path,
    key: &str,
    content: &str,
    title: &str,
    kind: &str,
    importance: Option<u32>,
    pinned: bool,
    tags: &[String],
    merge: bool,
) -> Result<UpsertOutcome, String> {
    upsert_evolution_entry_trusted(
        workspace_dir,
        key,
        content,
        title,
        kind,
        importance,
        pinned,
        tags,
        merge,
        TrustUpdate::confirming(),
    )
}

/// How one `add` treats the stored fact: a plain re-add confirms it, a
/// `conflict` refutes it.
#[derive(Debug, Clone, Default)]
pub struct TrustUpdate {
    /// Explicit trust (1–5). It **overwrites** the stored value, which is the
    /// only way trust may fall — `importance` keeps its `max` semantics.
    pub confidence: Option<u32>,
    /// The real result disagreed with the stored fact: the record is deleted
    /// (every file that states it), with the corrected `content` written as a
    /// fresh entry when one is supplied.
    pub conflict: bool,
    /// One-line reason of the conflict, stored as `last_conflict`.
    pub note: String,
    /// Count a plain re-add as a confirmation (+1 confidence). Off by default:
    /// an automatic recording is not evidence of anything.
    pub confirm: bool,
}

impl TrustUpdate {
    /// A plain re-add: one confirmation, no refutation.
    pub fn confirming() -> Self {
        Self {
            confirm: true,
            ..Self::default()
        }
    }
}

/// Insert or update an entry and calibrate its trust (see [`TrustUpdate`]).
///
/// Why the asymmetry: a confirmation earns one point of trust and is capped at
/// five, while a refutation costs the fact its whole record — a claim the real
/// result has contradicted is not worth the lowest rank, so it leaves memory at
/// once (deleted, not demoted). That is what keeps a stale fact from answering a
/// later search at all.
#[allow(clippy::too_many_arguments)]
pub fn upsert_evolution_entry_trusted(
    workspace_dir: &Path,
    key: &str,
    content: &str,
    title: &str,
    kind: &str,
    importance: Option<u32>,
    pinned: bool,
    tags: &[String],
    merge: bool,
    trust: TrustUpdate,
) -> Result<UpsertOutcome, String> {
    upsert_evolution_entry_with_source(
        workspace_dir,
        key,
        content,
        title,
        kind,
        importance,
        pinned,
        tags,
        merge,
        "verified",
        trust,
        &[],
    )
}

#[allow(clippy::too_many_arguments)]
pub fn upsert_evolution_entry_trusted_with_aliases(
    workspace_dir: &Path,
    key: &str,
    content: &str,
    title: &str,
    kind: &str,
    importance: Option<u32>,
    pinned: bool,
    tags: &[String],
    aliases: &[String],
    merge: bool,
    trust: TrustUpdate,
) -> Result<UpsertOutcome, String> {
    upsert_evolution_entry_with_source(
        workspace_dir,
        key,
        content,
        title,
        kind,
        importance,
        pinned,
        tags,
        merge,
        "verified",
        trust,
        aliases,
    )
}

/// Remove one evolution entry by key. Returns `false` when it did not exist.
///
/// Used by the maintenance turn to clear its own resume note after a completed
/// pass; the `memory` tool's `delete` action refuses the same key.
pub fn clear_evolution_entry(workspace_dir: &Path, key: &str) -> bool {
    let dir = evolution_dir(workspace_dir);
    let path = dir.join(format!("{}.md", safe_memory_key(key)));
    fs::remove_file(path).is_ok()
}

/// Which records a removal actually took with it.
#[derive(Debug, Default, Clone)]
pub struct RemovalReport {
    /// Keys of the deleted files, in scan order.
    pub keys: Vec<String>,
    pub files: usize,
}

/// Delete one memory record, and every file that states the same fact.
///
/// The dedupe path only folds identical bodies together *while reading*, so a
/// wrong fact can sit on disk as several files. Removing just the resolved one
/// would let a copy reappear on the next scan — the same fact, now with fresh
/// evidence — which is exactly the state a refutation is supposed to end.
///
/// `Err` carries the user-facing reason when the key resolves to no hot entry
/// (unknown, or already archived into a skill).
pub fn remove_evolution_records(workspace_dir: &Path, key: &str) -> Result<RemovalReport, String> {
    if key == MAINTENANCE_PROGRESS_KEY {
        return Err(format!(
            "The '{MAINTENANCE_PROGRESS_KEY}' entry is the maintenance resume note and is cleared \
             by the maintenance pass, not by a memory delete."
        ));
    }

    let entries: Vec<EvolutionEntry> = load_evolution_entries(workspace_dir);
    let Some(index) = resolve_entry_index(&entries, key) else {
        return Err(match find_archived_entry(workspace_dir, key) {
            Some((skill, _)) => format!(
                "Memory '{key}' is archived into skill '{skill}'; delete or edit that skill instead."
            ),
            None => format!("No evolution memory found for key '{key}'."),
        });
    };

    let target = &entries[index];
    let signature = normalize_text(&target.body);
    let target_path = target.path.clone();
    let mut report = RemovalReport::default();
    for cached in scan_entries(workspace_dir) {
        let same_file = target_path.is_some() && cached.entry.path == target_path;
        let same_fact = !signature.is_empty() && cached.signature == signature;
        if !same_file && !same_fact {
            continue;
        }
        let Some(path) = cached.entry.path.clone() else {
            continue;
        };
        if fs::remove_file(&path).is_ok() {
            report.files += 1;
            report.keys.push(cached.entry.meta.key.clone());
        }
    }
    if report.keys.is_empty() {
        return Err(format!("No evolution memory found for key '{key}'."));
    }
    Ok(report)
}

#[allow(clippy::too_many_arguments)]
pub(in crate::tools::memory) fn upsert_evolution_entry_with_source(
    workspace_dir: &Path,
    key: &str,
    content: &str,
    title: &str,
    kind: &str,
    importance: Option<u32>,
    pinned: bool,
    tags: &[String],
    merge: bool,
    source: &str,
    trust: TrustUpdate,
    aliases: &[String],
) -> Result<UpsertOutcome, String> {
    let dir = evolution_dir(workspace_dir);
    fs::create_dir_all(&dir).map_err(|error| error.to_string())?;

    let mut existing_entries = load_evolution_entries(workspace_dir);
    let mut merged_into: Option<String> = None;

    // Infer topic tags from the incoming name *before* similarity matching so
    // an untagged write can still merge with a tagged entry on the same topic.
    let mut effective_tags: Vec<String> = tags
        .iter()
        .map(|t| t.trim())
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .collect();
    for inferred in inferred_tags(&[key.to_string(), title.to_string()]) {
        if !effective_tags
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(&inferred))
        {
            effective_tags.push(inferred);
        }
    }

    let mut index = resolve_entry_index(&existing_entries, key);
    // A refutation must target the entry its key names — never a merely similar
    // one — so the similarity merge is off for it.
    if index.is_none() && merge && !trust.conflict && !title.trim().is_empty() {
        if let Some(found) = find_similar(&existing_entries, title, &effective_tags) {
            // Never fold another fact into the maintenance resume note; it is
            // a task note, not knowledge. The maintenance turn writes it by
            // key, so the normal upsert path still works.
            if existing_entries[found].meta.key != MAINTENANCE_PROGRESS_KEY {
                if existing_entries[found].meta.key != key {
                    merged_into = Some(existing_entries[found].meta.key.clone());
                }
                index = Some(found);
            }
        }
    }

    // A conflict must name an entry that exists: refuting something never
    // retrieved would invent a fact at the lowest trust. The maintenance note
    // is a task note, not knowledge, so it has no trust to calibrate.
    if trust.conflict {
        if key == MAINTENANCE_PROGRESS_KEY
            || index
                .map(|found| existing_entries[found].meta.key == MAINTENANCE_PROGRESS_KEY)
                .unwrap_or(false)
        {
            return Err(format!(
                "The '{MAINTENANCE_PROGRESS_KEY}' entry is the maintenance resume note and has no trust to calibrate."
            ));
        }
        if index.is_none() {
            return Err(format!(
                "No evolution memory found for key '{key}': a conflict must target an entry you \
                 retrieved. Record a new fact with a plain add instead."
            ));
        }
    }

    // Capture the refuted entry first without deleting it yet: when a
    // replacement is supplied, it must pass the admission gate *before* the old
    // record is removed so a rejected replacement can never cause data loss.
    let mut conflict_note: Option<String> = None;
    let mut removed_entry: Option<EvolutionEntry> = None;
    let mut confidence_before = 3u32;
    let deleted = trust.conflict;
    if trust.conflict {
        let found = index.expect("the guards above reject an unknown key");
        let stored = existing_entries[found].clone();
        confidence_before = stored.meta.confidence.clamp(1, 5);
        let note = trust.note.trim();
        if !note.is_empty() {
            conflict_note = Some(truncate_with_ellipsis(note, EVOLUTION_CONFLICT_NOTE_MAX));
        }
        removed_entry = Some(stored);
        // The refuted record is neither an update nor a merge target any more.
        index = None;
        existing_entries.clear();
    }

    // A conflict with nothing to replace it with is a pure deletion.
    if deleted && content.trim().is_empty() {
        let stored = removed_entry.expect("a deletion always keeps the removed record");
        let report = remove_evolution_records(workspace_dir, &stored.meta.key)?;
        return Ok(UpsertOutcome {
            entry: stored,
            merged_into: None,
            created: false,
            confidence_before,
            deleted: true,
            removed_keys: report.keys,
            conflict_note,
            replacement: None,
        });
    }

    let now = chrono::Utc::now().to_rfc3339();
    let (mut entry, created, previous_path) = match index {
        Some(found) => {
            let existing = &existing_entries[found];
            (existing.clone(), false, existing.path.clone())
        }
        None => (
            EvolutionEntry {
                meta: EvolutionMeta {
                    format_version: EVOLUTION_FORMAT_VERSION,
                    key: key.to_string(),
                    title: String::new(),
                    kind: "fact".to_string(),
                    tags: Vec::new(),
                    importance: 3,
                    confidence: 3,
                    contradictions: 0,
                    last_conflict: None,
                    last_conflict_at: None,
                    evidence: 0,
                    uses: 0,
                    trace_hits: 0,
                    trace_failed_hits: 0,
                    pinned: false,
                    source: source.to_string(),
                    created_at: now.clone(),
                    updated_at: now.clone(),
                    last_used_at: None,
                    aliases: Vec::new(),
                },
                summary: String::new(),
                body: String::new(),
                path: None,
            },
            true,
            None,
        ),
    };

    let stored_confidence = entry.meta.confidence.clamp(1, 5);
    if !deleted {
        confidence_before = stored_confidence;
    }
    // What the hint can see of this entry *now*, before the write: a plain
    // confirmation changes nothing about the ranking, so the admission gate
    // below must not refuse a shape that was already on disk (see `gate.rs`).
    let gate_before: Option<(String, String, Vec<String>, Vec<String>, u32)> = if created {
        None
    } else {
        Some((
            entry.meta.title.clone(),
            entry.body.clone(),
            entry.meta.tags.clone(),
            entry.meta.aliases.clone(),
            entry.meta.confidence,
        ))
    };
    if created {
        entry.meta.evidence = 1;
    } else {
        entry.meta.evidence = entry.meta.evidence.max(1) + 1;
    }
    if deleted {
        // The corrected fact is a fresh observation, never a confirmation of the
        // record that was just removed.
        entry.meta.confidence = trust.confidence.map(|value| value.clamp(1, 5)).unwrap_or(2);
    } else if let Some(explicit) = trust.confidence.map(|value| value.clamp(1, 5)) {
        entry.meta.confidence = explicit;
    } else if !created && trust.confirm {
        // Slow to trust: a plain re-add is one confirmation, +1 capped at 5.
        entry.meta.confidence = (stored_confidence + 1).clamp(1, 5);
    }
    if let Some(importance) = importance {
        let clamped = importance.clamp(1, 5);
        entry.meta.importance = if created {
            clamped
        } else {
            entry.meta.importance.max(clamped)
        };
    }
    if !title.trim().is_empty() {
        entry.meta.title = title.trim().to_string();
    }
    if !kind.trim().is_empty() {
        entry.meta.kind = kind.trim().to_lowercase();
    }
    entry.meta.pinned |= pinned;
    // Tags the writer did not state, but the entry's own name does: a title
    // like "Default python interpreter" carries the `interpreter`→`python`
    // topic `TERM_GROUPS` already knows. Inferred from the *name* (key and
    // title) only, never from the body — a tag ranks as evidence that the
    // entry is *about* a topic, and a word that merely appears in the prose
    // has not earned that.
    let name_texts = entry_field_texts(&entry);
    let stated = tags.iter().map(|tag| tag.trim());
    for tag in stated.chain(inferred_tags(&name_texts[..2]).iter().map(String::as_str)) {
        if !tag.is_empty() && !entry.meta.tags.iter().any(|t| t.eq_ignore_ascii_case(tag)) {
            entry.meta.tags.push(tag.to_string());
        }
    }
    if merged_into.is_some()
        && key != entry.meta.key
        && !entry.meta.aliases.iter().any(|alias| alias == key)
    {
        entry.meta.aliases.push(key.to_string());
    }
    for alias in aliases {
        let alias = alias.trim();
        if !alias.is_empty()
            && alias != entry.meta.key
            && !entry.meta.aliases.iter().any(|existing| existing == alias)
        {
            entry.meta.aliases.push(alias.to_string());
        }
    }
    if !content.trim().is_empty() {
        entry.body = content.trim().to_string();
    }
    if entry.body.is_empty() {
        entry.body = entry.meta.title.clone();
    }
    if entry.meta.title.trim().is_empty() {
        entry.meta.title = first_sentence(&entry.body);
    }
    entry.summary = one_line(&entry.body, EVOLUTION_SUMMARY_MAX);
    entry.meta.format_version = EVOLUTION_FORMAT_VERSION;
    entry.meta.updated_at = now.clone();
    if entry.meta.created_at.is_empty() {
        entry.meta.created_at = now;
    }
    if entry.meta.confidence == 0 {
        entry.meta.confidence = 3;
    }

    // ── Admission gate ──────────────────────────────────────────────────────
    // Nothing on the write path used to ask whether the memory still answers
    // the questions it answered before: the hint budget fits two or three
    // titles, so an extra look-alike entry can take the slot an anchor needs.
    // A candidate that would do that is refused here, before it reaches disk;
    // the refusal names the anchor so the writer can merge into it instead.
    let visible_change = gate_before
        .as_ref()
        .map(|(title, body, tags, aliases, confidence)| {
            title != &entry.meta.title
                || body != &entry.body
                || tags != &entry.meta.tags
                || aliases != &entry.meta.aliases
                || *confidence != entry.meta.confidence
        })
        .unwrap_or(true);
    if visible_change {
        let exclude_key = removed_entry.as_ref().map(|old| old.meta.key.as_str());
        if let Some(reason) =
            check_evolution_candidate_excluding(workspace_dir, &entry, exclude_key)
        {
            return Err(reason);
        }
    }

    let mut removed_keys: Vec<String> = Vec::new();
    if deleted {
        if let Some(ref stored) = removed_entry {
            let report = remove_evolution_records(workspace_dir, &stored.meta.key)?;
            removed_keys = report.keys;
        }
    }

    let target = dir.join(format!("{}.md", safe_memory_key(&entry.meta.key)));
    write_atomic(&target, &evolution_entry_to_md(&entry)).map_err(|error| error.to_string())?;
    entry.path = Some(target.clone());

    // An entry merged into a different key leaves its old file behind; remove
    // it so the same fact does not appear twice.
    if let Some(previous) = previous_path {
        if previous != target && previous.exists() {
            let _ = fs::remove_file(previous);
        }
    }

    if deleted {
        return Ok(UpsertOutcome {
            entry: removed_entry.expect("a deletion always keeps the removed record"),
            merged_into: None,
            created: false,
            confidence_before,
            deleted: true,
            removed_keys,
            conflict_note,
            replacement: Some(entry),
        });
    }

    Ok(UpsertOutcome {
        entry,
        merged_into,
        created,
        confidence_before,
        deleted: false,
        removed_keys: Vec::new(),
        conflict_note: None,
        replacement: None,
    })
}

/// Bump the usage counters of the entries a `get` / `search` actually reached.
pub(in crate::tools::memory) fn bump_uses(workspace_dir: &Path, keys: &[String]) {
    if keys.is_empty() {
        return;
    }
    let wanted: HashSet<&str> = keys.iter().map(|key| key.as_str()).collect();
    let now = chrono::Utc::now().to_rfc3339();
    for entry in load_evolution_entries(workspace_dir) {
        if !wanted.contains(entry.meta.key.as_str()) {
            continue;
        }
        let Some(path) = entry.path.clone() else {
            continue;
        };
        let mut updated = entry;
        updated.meta.uses = updated.meta.uses.saturating_add(1);
        updated.meta.last_used_at = Some(now.clone());
        let _ = write_atomic(&path, &evolution_entry_to_md(&updated));
    }
}

// ─── Archive lookup ──────────────────────────────────────────────────────────

/// Find an archived entry: returns `(skill name, file path)`.
pub fn find_archived_entry(workspace_dir: &Path, key: &str) -> Option<(String, PathBuf)> {
    let safe = safe_memory_key(key);
    let root = evolution_archive_dir(workspace_dir);
    let entries = fs::read_dir(&root).ok()?;
    for entry in entries.flatten() {
        let skill_dir = entry.path();
        if !skill_dir.is_dir() {
            continue;
        }
        let candidate = skill_dir.join(format!("{safe}.md"));
        if candidate.is_file() {
            let skill = skill_dir
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("archive")
                .to_string();
            return Some((skill, candidate));
        }
        // Also match by the entry's internal key (the file may be named after
        // an alias added during a merge).
        if let Ok(files) = fs::read_dir(&skill_dir) {
            for file in files.flatten() {
                let path = file.path();
                if path.extension().and_then(|ext| ext.to_str()) != Some("md") {
                    continue;
                }
                if let Some(parsed) = parse_evolution_entry(&path) {
                    if parsed.meta.key == key || parsed.meta.aliases.iter().any(|a| a == key) {
                        let skill = skill_dir
                            .file_name()
                            .and_then(|name| name.to_str())
                            .unwrap_or("archive")
                            .to_string();
                        return Some((skill, path));
                    }
                }
            }
        }
    }
    None
}

// ─── Consolidation (memory → skill) ──────────────────────────────────────────
