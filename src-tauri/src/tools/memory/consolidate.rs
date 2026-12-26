//! `consolidate` part of the memory tool (see `mod.rs`).
use crate::util::{slugify, truncate_with_ellipsis};
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use super::super::truncate_tool_output;
use super::*;

/// One candidate group of memory entries that could become a skill.
#[derive(Debug, Clone)]
pub struct EvolutionCluster {
    pub id: String,
    pub suggested_skill: String,
    pub keys: Vec<String>,
    pub chars: usize,
    /// `(key, title)` in ranking order.
    pub titles: Vec<(String, String)>,
}

pub(in crate::tools::memory) fn cluster_similarity(
    left: &EvolutionEntry,
    right: &EvolutionEntry,
) -> bool {
    let left_tags: HashSet<String> = left.meta.tags.iter().map(|t| t.to_lowercase()).collect();
    let right_tags: HashSet<String> = right.meta.tags.iter().map(|t| t.to_lowercase()).collect();
    let tag_similarity = jaccard(&left_tags, &right_tags);
    if tag_similarity >= 0.5 {
        return true;
    }

    let left_tokens: HashSet<String> = tokenize(&format!("{} {}", left.meta.key, left.meta.title))
        .into_iter()
        .collect();
    let right_tokens: HashSet<String> =
        tokenize(&format!("{} {}", right.meta.key, right.meta.title))
            .into_iter()
            .collect();
    if jaccard(&left_tokens, &right_tokens) >= 0.4 {
        return true;
    }

    // Same category plus any shared tag is enough: two "recipe" facts about the
    // same machine belong together even when their wording differs.
    !left_tags.is_disjoint(&right_tags)
        && !left.meta.kind.is_empty()
        && left.meta.kind.eq_ignore_ascii_case(&right.meta.kind)
}

/// Group entries into candidate skill clusters (connected components above the
/// size threshold). Deterministic and LLM-free.
pub fn plan_clusters(ranked: &[ScoredEntry], budget_chars: usize) -> Vec<EvolutionCluster> {
    // The maintenance resume note is not knowledge to consolidate; keep it out
    // of every cluster so `plan`/`apply` can never archive it.
    let ranked: Vec<&ScoredEntry> = ranked
        .iter()
        .filter(|scored| scored.entry.meta.key != MAINTENANCE_PROGRESS_KEY)
        .collect();
    let count = ranked.len();
    if count == 0 {
        return Vec::new();
    }
    let mut parent: Vec<usize> = (0..count).collect();

    fn find(parent: &mut Vec<usize>, index: usize) -> usize {
        let mut root = index;
        while parent[root] != root {
            root = parent[root];
        }
        let mut current = index;
        while parent[current] != current {
            let next = parent[current];
            parent[current] = root;
            current = next;
        }
        root
    }

    for left in 0..count {
        for right in (left + 1)..count {
            if cluster_similarity(&ranked[left].entry, &ranked[right].entry) {
                let left_root = find(&mut parent, left);
                let right_root = find(&mut parent, right);
                if left_root != right_root {
                    parent[right_root] = left_root;
                }
            }
        }
    }

    let mut groups: HashMap<usize, Vec<usize>> = HashMap::new();
    for index in 0..count {
        let root = find(&mut parent, index);
        groups.entry(root).or_default().push(index);
    }
    // Deterministic order: group ids must not depend on hash-map iteration.
    let mut members_list: Vec<Vec<usize>> = groups.into_values().collect();
    members_list.sort_by(|left, right| left[0].cmp(&right[0]));

    let minimum_chars = budget_chars * CONSOLIDATE_MIN_SHARE_PCT / 100;
    let mut clusters: Vec<EvolutionCluster> = Vec::new();
    for members in members_list {
        if members.len() < CONSOLIDATE_MIN_ENTRIES {
            continue;
        }
        let chars: usize = members.iter().map(|&i| ranked[i].entry.chars()).sum();
        if chars < minimum_chars {
            continue;
        }
        let mut tag_counts: HashMap<String, usize> = HashMap::new();
        for &index in &members {
            for tag in &ranked[index].entry.meta.tags {
                *tag_counts.entry(tag.to_lowercase()).or_insert(0) += 1;
            }
        }
        let dominant_tag = tag_counts
            .into_iter()
            .max_by(|left, right| left.1.cmp(&right.1).then_with(|| right.0.cmp(&left.0)))
            .map(|(tag, _)| tag)
            .unwrap_or_default();
        let suggested_skill = if slugify(&dominant_tag, 0).len() >= 3 {
            format!("{}-archive", slugify(&dominant_tag, 0))
        } else {
            "memory-archive".to_string()
        };
        let titles = members
            .iter()
            .map(|&index| {
                (
                    ranked[index].entry.meta.key.clone(),
                    ranked[index].entry.display_title(),
                )
            })
            .collect();
        let keys = members
            .iter()
            .map(|&index| ranked[index].entry.meta.key.clone())
            .collect();
        clusters.push(EvolutionCluster {
            id: String::new(),
            suggested_skill,
            keys,
            chars,
            titles,
        });
    }

    clusters.sort_by(|left, right| right.chars.cmp(&left.chars));
    for (index, cluster) in clusters.iter_mut().enumerate() {
        cluster.id = format!("c{}", index + 1);
    }
    clusters
}

pub(in crate::tools::memory) fn plan_report(workspace_dir: &Path) -> String {
    let ranked = ranked_evolution_entries(workspace_dir);
    if ranked.is_empty() {
        return "No evolution memories to consolidate.".to_string();
    }
    let total_chars: usize = ranked.iter().map(|scored| scored.entry.chars()).sum();
    let clusters = plan_clusters(&ranked, EVOLUTION_CONTEXT_BUDGET_CHARS);

    let mut out = format!(
        "Memory consolidation plan — {} entries, {} chars.\n",
        ranked.len(),
        total_chars
    );
    if clusters.is_empty() {
        out.push_str(&format!(
            "No cluster is large enough yet (needs >= {} entries and >= {}% of the {} char prompt budget).\n",
            CONSOLIDATE_MIN_ENTRIES, CONSOLIDATE_MIN_SHARE_PCT, EVOLUTION_CONTEXT_BUDGET_CHARS
        ));
        return out;
    }

    for cluster in &clusters {
        let share = cluster.chars * 100 / EVOLUTION_CONTEXT_BUDGET_CHARS.max(1);
        out.push_str(&format!(
            "\n### Cluster {} — {} entries, {} chars ({}% of budget)\nSuggested skill name: {}\n",
            cluster.id,
            cluster.keys.len(),
            cluster.chars,
            share,
            cluster.suggested_skill
        ));
        let listed = cluster.titles.iter().take(12);
        for (key, title) in listed {
            out.push_str(&format!("- [{}] {}\n", key, title));
        }
        if cluster.titles.len() > 12 {
            out.push_str(&format!(
                "- (+{} more entries)\n",
                cluster.titles.len() - 12
            ));
        }
        out.push_str(&format!("Keys: {}\n", cluster.keys.join(", ")));
    }

    out.push_str(
        "\nNext: write a skill that covers the cluster (front matter `source-memory` must list \
         every key), then call `memory` with action `consolidate`, phase `apply`, `keys` and the \
         full `skill_md`. Nothing is removed from memory until that call succeeds.\n",
    );
    truncate_tool_output(out)
}

pub(in crate::tools::memory) fn string_array(args: &Value, field: &str) -> Vec<String> {
    args[field]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::trim).filter(|s| !s.is_empty()))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// Fold memory entries into a skill and archive them.
///
/// Order is deliberate and never changes: parse + validate the skill, write it,
/// enable it, and only then move the memory files. A failure at any earlier
/// step leaves memory untouched.
pub fn apply_consolidation(
    workspace_dir: &Path,
    skill_md: &str,
    keys: &[String],
) -> Result<String, String> {
    if keys.is_empty() {
        return Err("'keys' is required for phase 'apply' — copy them from the plan.".to_string());
    }
    if keys.iter().any(|key| key == MAINTENANCE_PROGRESS_KEY) {
        return Err(format!(
            "The '{MAINTENANCE_PROGRESS_KEY}' entry is the maintenance resume note and cannot be archived. Finish the maintenance pass first."
        ));
    }

    let skill = crate::skills::parse_skill_md(skill_md)?;
    crate::skills::validate_skill_name(&skill.name)?;

    // Never clobber a skill the user authored in the Skills panel: pick another
    // name for the archive (a self-evolution skill is safe to extend).
    if crate::skills::skill_source(workspace_dir, &skill.name).as_deref()
        == Some(crate::skills::SKILL_SOURCE_USER)
    {
        return Err(format!(
            "skill '{}' was authored through the Skills panel; choose a different name for the memory archive.",
            skill.name
        ));
    }

    let missing: Vec<&String> = keys
        .iter()
        .filter(|key| !skill.source_memory.iter().any(|item| item == *key))
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "The skill's `source-memory` does not list these keys: {}. Add every key you archive.",
            missing
                .iter()
                .map(|key| key.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }

    let ranked = ranked_evolution_entries(workspace_dir);
    let mut to_archive: Vec<EvolutionEntry> = Vec::new();
    let mut unknown: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let all_entries: Vec<EvolutionEntry> =
        ranked.iter().map(|scored| scored.entry.clone()).collect();
    for key in keys {
        match resolve_entry_index(&all_entries, key) {
            Some(index) => {
                let entry = &ranked[index].entry;
                // A deduplicated entry is one file behind several keys; archive
                // it once.
                if seen.insert(entry.meta.key.clone()) {
                    to_archive.push(entry.clone());
                }
            }
            None => unknown.push(key.clone()),
        }
    }
    if !unknown.is_empty() {
        return Err(format!(
            "These memory keys do not exist (already archived?): {}",
            unknown.join(", ")
        ));
    }

    // 1) The skill must exist before anything is removed from memory.
    crate::skills::write_skill_with_backup(workspace_dir, &skill)?;
    crate::skills::enable_skill_for_workspace(workspace_dir, &skill.name)?;

    // 2) Park the source entries — plus any duplicate-body copies left on disk
    //    that `dedupe_cached` folded away during reading — in the archive.
    let archive_dir = evolution_archive_dir(workspace_dir).join(&skill.name);
    fs::create_dir_all(&archive_dir).map_err(|error| error.to_string())?;
    let target_paths: HashSet<PathBuf> = to_archive
        .iter()
        .filter_map(|entry| entry.path.clone())
        .collect();
    let target_signatures: HashSet<String> = to_archive
        .iter()
        .map(|entry| normalize_text(&entry.body))
        .filter(|sig| !sig.is_empty())
        .collect();
    let mut files_to_move: Vec<(PathBuf, usize)> = Vec::new();
    let mut moved_paths: HashSet<PathBuf> = HashSet::new();
    for cached in scan_entries(workspace_dir) {
        let Some(path) = cached.entry.path.clone() else {
            continue;
        };
        let is_target = target_paths.contains(&path);
        let is_dup = !cached.signature.is_empty() && target_signatures.contains(&cached.signature);
        if (is_target || is_dup) && moved_paths.insert(path.clone()) {
            files_to_move.push((path, cached.entry.chars()));
        }
    }
    let mut moved = 0usize;
    let mut freed = 0usize;
    for (path, entry_chars) in files_to_move {
        let file_name = path
            .file_name()
            .map(|name| name.to_owned())
            .ok_or_else(|| format!("invalid memory path: {}", path.display()))?;
        let target = archive_dir.join(file_name);
        if target.exists() {
            let _ = fs::remove_file(&target);
        }
        fs::rename(&path, &target)
            .map_err(|error| format!("failed to archive {}: {error}", path.display()))?;
        moved += 1;
        freed += entry_chars;
    }

    Ok(format!(
        "Archived {moved} entries ({freed} chars) into skill '{}' — the description is now the only \
         permanent prompt cost; load the skill with `use_skill`, or read its `skill.md` with \
         `file_actions` where `use_skill` is not offered (source-memory lists {} keys).",
        skill.name,
        skill.source_memory.len()
    ))
}

/// Move archived entries back into the hot area.
pub fn restore_consolidation(workspace_dir: &Path, skill_name: &str) -> Result<String, String> {
    crate::skills::validate_skill_name(skill_name)?;
    let skills_root = crate::workspace::skills_root(workspace_dir);
    let resolved = crate::skills::resolve_skill_by_name(&skills_root, skill_name)
        .map_err(|error| format!("skill '{skill_name}' not found: {error}"))?;

    let mut skill = resolved.skill;
    if skill.source_memory.is_empty() {
        return Err(format!(
            "skill '{skill_name}' has no `source-memory` entries to restore."
        ));
    }

    let archive_dir = evolution_archive_dir(workspace_dir).join(&skill.name);
    let hot_dir = evolution_dir(workspace_dir);
    fs::create_dir_all(&hot_dir).map_err(|error| error.to_string())?;

    let mut restored = 0usize;
    let mut still_archived: Vec<String> = Vec::new();
    for key in skill.source_memory.clone() {
        let safe = safe_memory_key(&key);
        let direct = archive_dir.join(format!("{safe}.md"));
        let source = if direct.is_file() {
            Some(direct)
        } else {
            // Fall back to scanning the archive directory so a key that was
            // stored under an alias or dedupe winner's filename still restores.
            fs::read_dir(&archive_dir).ok().and_then(|entries| {
                entries.flatten().find_map(|entry| {
                    let path = entry.path();
                    if path.extension().and_then(|ext| ext.to_str()) != Some("md") {
                        return None;
                    }
                    let parsed = parse_evolution_entry(&path)?;
                    (parsed.meta.key == key || parsed.meta.aliases.iter().any(|a| a == &key))
                        .then_some(path)
                })
            })
        };
        let Some(source) = source else {
            still_archived.push(key);
            continue;
        };
        let file_name = source
            .file_name()
            .map(|name| name.to_owned())
            .unwrap_or_else(|| std::ffi::OsString::from(format!("{safe}.md")));
        let target = hot_dir.join(file_name);
        if target.exists() {
            // A newer copy was recorded while the archive was parked: keep it
            // and drop the archive duplicate.
            let _ = fs::remove_file(&source);
            restored += 1;
            continue;
        }
        fs::rename(&source, &target)
            .map_err(|error| format!("failed to restore {key}: {error}"))?;
        restored += 1;
    }

    skill.source_memory = still_archived;
    crate::skills::write_skill_with_backup(workspace_dir, &skill)?;

    Ok(format!(
        "Restored {restored} entries from skill '{}' into evolution memory ({} still archived).",
        skill.name,
        skill.source_memory.len()
    ))
}

/// Summary of one archive directory, for the panel and `phase: list`.
#[derive(Debug, Clone, Serialize)]
pub struct ArchivedSkill {
    pub name: String,
    pub entries: usize,
    pub chars: usize,
    pub skill_exists: bool,
}

pub fn collect_archived_skills(workspace_dir: &Path) -> Vec<ArchivedSkill> {
    let root = evolution_archive_dir(workspace_dir);
    let Ok(dirs) = fs::read_dir(&root) else {
        return Vec::new();
    };
    let skills_root = crate::workspace::skills_root(workspace_dir);
    let mut out: Vec<ArchivedSkill> = Vec::new();
    for dir in dirs.flatten() {
        let path = dir.path();
        if !path.is_dir() {
            continue;
        }
        let name = match path.file_name().and_then(|name| name.to_str()) {
            Some(name) => name.to_string(),
            None => continue,
        };
        let mut entries = 0usize;
        let mut chars = 0usize;
        if let Ok(files) = fs::read_dir(&path) {
            for file in files.flatten() {
                let file_path = file.path();
                if file_path.extension().and_then(|ext| ext.to_str()) != Some("md") {
                    continue;
                }
                entries += 1;
                if let Some(parsed) = parse_evolution_entry(&file_path) {
                    chars += parsed.chars();
                }
            }
        }
        if entries == 0 {
            continue;
        }
        out.push(ArchivedSkill {
            skill_exists: crate::skills::resolve_skill_by_name(&skills_root, &name).is_ok(),
            name,
            entries,
            chars,
        });
    }
    out.sort_by(|left, right| right.chars.cmp(&left.chars));
    out
}

// ─── Consolidation plan → apply guard ────────────────────────────────────────

/// The clusters a session was last shown by `consolidate` phase `plan`.
///
/// `apply` is refused unless every key it archives appeared in that plan, so a
/// model cannot skip the plan (or archive keys it never inspected) and scatter
/// the memory pool. The slot is keyed by chat session and clears on restart.
#[derive(Default, Clone)]
pub(in crate::tools::memory) struct ConsolidationSlot {
    pub(in crate::tools::memory) keys: HashSet<String>,
    pub(in crate::tools::memory) clusters: Vec<(String, Vec<String>)>,
    /// Whether the user had explicitly asked to tidy memory when this plan was
    /// shown. `apply` requires it (or a fresh tidy request), because archiving
    /// is destructive and must follow the user's own choice.
    pub(in crate::tools::memory) user_asked: bool,
}

pub(in crate::tools::memory) fn consolidation_slots(
) -> &'static Mutex<HashMap<String, ConsolidationSlot>> {
    static SLOTS: OnceLock<Mutex<HashMap<String, ConsolidationSlot>>> = OnceLock::new();
    SLOTS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(in crate::tools::memory) fn consolidation_slot_key(session: Option<&str>) -> String {
    session.unwrap_or("(no session)").to_string()
}

// ─── Last user message per session ──────────────────────────────────────────

/// Newest user message per chat session, recorded at prompt-build time. Lets
/// `consolidate` `apply` verify the user actually asked to tidy memory.
pub(in crate::tools::memory) fn last_user_messages() -> &'static Mutex<HashMap<String, String>> {
    static LAST: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    LAST.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Remember the newest user message of `session_id` (called once per turn).
pub fn note_last_user_message(session_id: &str, text: &str) {
    if let Ok(mut map) = last_user_messages().lock() {
        if map.len() > 256 {
            map.clear();
        }
        map.insert(session_id.to_string(), text.to_string());
    }
}

pub(in crate::tools::memory) fn last_user_message_for(session: Option<&str>) -> Option<String> {
    let session = session?;
    last_user_messages()
        .lock()
        .ok()
        .and_then(|map| map.get(session).cloned())
}

/// Only the silent maintenance pass may consolidate without a live user
/// message requesting it; every other caller requires explicit consent.
fn is_maintenance_session(session: Option<&str>) -> bool {
    session == Some(crate::evolution_maintenance::MISSION_ID)
}

pub(in crate::tools::memory) fn record_consolidation_plan(
    session: Option<&str>,
    clusters: &[EvolutionCluster],
) {
    let mut slot = ConsolidationSlot::default();
    slot.user_asked = is_maintenance_session(session)
        || last_user_message_for(session)
            .map(|text| wants_memory_consolidation(&text))
            .unwrap_or(false);
    for cluster in clusters {
        for key in &cluster.keys {
            slot.keys.insert(key.clone());
        }
        slot.clusters
            .push((cluster.id.clone(), cluster.keys.clone()));
    }
    if let Ok(mut slots) = consolidation_slots().lock() {
        slots.insert(consolidation_slot_key(session), slot);
    }
}

/// Check `keys` against the plan the same session was shown. On a mismatch the
/// error is self-contained and includes the current plan summary.
pub(in crate::tools::memory) fn check_apply_keys(
    session: Option<&str>,
    workspace_dir: &Path,
    keys: &[String],
) -> Result<(), String> {
    let slot = consolidation_slots()
        .lock()
        .ok()
        .and_then(|slots| slots.get(&consolidation_slot_key(session)).cloned());
    let Some(slot) = slot else {
        return Err(format!(
            "No consolidation plan is on record for this session. Call the `memory` tool with action `consolidate`, phase `plan` first, then copy `keys` from that plan.\n\n{}",
            plan_report(workspace_dir)
        ));
    };
    let asked_now = is_maintenance_session(session)
        || last_user_message_for(session)
            .map(|text| wants_memory_consolidation(&text))
            .unwrap_or(false);
    if !slot.user_asked && !asked_now {
        return Err(format!(
            "Refusing to apply: archiving is destructive and the user did not explicitly ask to tidy memory (e.g. 「整理记忆」 / \"consolidate memory\"). Present the plan and ask the user first.\n\n{}",
            plan_report(workspace_dir)
        ));
    }
    if slot.keys.is_empty() {
        return Err(format!(
            "The last `plan` found no cluster large enough to consolidate, so there is nothing to apply.\n\n{}",
            plan_report(workspace_dir)
        ));
    }
    let mut unknown: Vec<String> = keys
        .iter()
        .filter(|key| !slot.keys.contains(*key))
        .cloned()
        .collect();
    if !unknown.is_empty() {
        unknown.sort();
        let known: Vec<String> = slot
            .clusters
            .iter()
            .map(|(id, keys)| format!("- {id}: {}", keys.join(", ")))
            .collect();
        return Err(format!(
            "Refusing to apply: key(s) not in the last `plan`: {}. Archive only keys the plan listed.\n\nPlanned clusters:\n{}",
            unknown.join(", "),
            known.join("\n")
        ));
    }
    Ok(())
}

pub(in crate::tools::memory) fn consolidate_report(
    args: &Value,
    workspace_dir: &Path,
    session_id: Option<&str>,
) -> String {
    let phase = args["phase"].as_str().unwrap_or("plan");
    match phase {
        "plan" => {
            let ranked = ranked_evolution_entries(workspace_dir);
            let clusters = plan_clusters(&ranked, EVOLUTION_CONTEXT_BUDGET_CHARS);
            record_consolidation_plan(session_id, &clusters);
            plan_report(workspace_dir)
        }
        "apply" => {
            let skill_md = args["skill_md"].as_str().unwrap_or("");
            if skill_md.trim().is_empty() {
                return "Error: 'skill_md' is required for phase 'apply'.".to_string();
            }
            let mut keys = string_array(args, "keys");
            if keys.is_empty() {
                if let Some(cluster_id) = args["cluster_id"].as_str() {
                    let ranked = ranked_evolution_entries(workspace_dir);
                    let clusters = plan_clusters(&ranked, EVOLUTION_CONTEXT_BUDGET_CHARS);
                    if let Some(cluster) = clusters.into_iter().find(|c| c.id == cluster_id) {
                        keys = cluster.keys;
                    }
                }
            }
            if let Err(error) = check_apply_keys(session_id, workspace_dir, &keys) {
                return format!("Error: {error}");
            }
            match apply_consolidation(workspace_dir, skill_md, &keys) {
                Ok(message) => message,
                Err(error) => format!("Error: {error}"),
            }
        }
        "restore" => match args["skill"].as_str() {
            Some(skill) if !skill.trim().is_empty() => {
                match restore_consolidation(workspace_dir, skill.trim()) {
                    Ok(message) => message,
                    Err(error) => format!("Error: {error}"),
                }
            }
            _ => "Error: 'skill' is required for phase 'restore'.".to_string(),
        },
        "list" => {
            let archives = collect_archived_skills(workspace_dir);
            if archives.is_empty() {
                return "No archived memory skills.".to_string();
            }
            let mut out = String::from("Archived memory skills:\n");
            for archive in archives {
                out.push_str(&format!(
                    "- {} ({} entries, {} chars){}\n",
                    archive.name,
                    archive.entries,
                    archive.chars,
                    if archive.skill_exists {
                        ""
                    } else {
                        " — skill file missing"
                    }
                ));
            }
            out
        }
        other => {
            format!("Unknown consolidate phase '{other}'. Supported: plan, apply, restore, list.")
        }
    }
}

// ─── Auto conclusion distillation ────────────────────────────────────────────

/// Distill a final answer into a dense, single-fact entry.
///
/// The fallback recorder used to dump the whole answer, which is what made the
/// evolution area lose density. This keeps the first paragraph plus up to three
/// bullets, capped — a summary, never a transcript — and strips leading
/// Markdown markers so the derived title stays clean.
pub fn distill_conclusion(answer: &str) -> (String, String) {
    let mut paragraph: Vec<&str> = Vec::new();
    for line in answer.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if !paragraph.is_empty() {
                break;
            }
            continue;
        }
        if trimmed.starts_with("```") {
            continue;
        }
        let cleaned = strip_leading_markdown(trimmed);
        if !cleaned.is_empty() {
            paragraph.push(cleaned);
        }
        if paragraph.len() >= 4 {
            break;
        }
    }

    let mut bullets: Vec<&str> = Vec::new();
    for line in answer.lines() {
        let trimmed = line.trim();
        let is_bullet =
            trimmed.starts_with("- ") || trimmed.starts_with("* ") || trimmed.starts_with("• ");
        if is_bullet {
            bullets.push(
                trimmed
                    .trim_start_matches(|c: char| matches!(c, '-' | '*' | '•'))
                    .trim(),
            );
            if bullets.len() >= 3 {
                break;
            }
        }
    }

    let mut body = paragraph.join(" ");
    if !bullets.is_empty() {
        let mut bullet_text = String::new();
        for bullet in bullets {
            if bullet.is_empty() {
                continue;
            }
            if !bullet_text.is_empty() {
                bullet_text.push_str("; ");
            }
            bullet_text.push_str(bullet);
        }
        if !bullet_text.is_empty() && !body.contains(&bullet_text) {
            if !body.is_empty() {
                body.push_str(" — ");
            }
            body.push_str(&bullet_text);
        }
    }

    let body = truncate_with_ellipsis(body.trim(), 320);
    let title = first_sentence(&body);
    (title, body)
}

/// True when a distilled conclusion reads like a transient status update, plan,
/// or confirmation rather than a reusable fact.
pub fn is_transient_conclusion(title: &str, body: &str) -> bool {
    if noise_reason(title, "").is_some() {
        return true;
    }
    let head = title.trim();
    const STATUS_PREFIXES: &[&str] = &[
        "计划",
        "方案",
        "本轮",
        "上一轮",
        "当前进度",
        "进展",
        "先读",
        "好，",
        "好的，",
        "已按",
        "已经",
        "我已",
        "已定位",
        "已确认",
        "已提交",
        "没有需要",
        "现状梳理",
        "根因已定位",
        "上下文已明确",
        "前置事实已够",
        "两处都",
        "开始实施",
        "现在我",
        "摸清了",
        "诊断完成",
        "诊断已完成",
        "调研完成",
        "完成：",
        "完成:",
    ];
    if STATUS_PREFIXES.iter().any(|prefix| head.starts_with(prefix)) {
        return true;
    }
    let body_head = body.trim();
    body_head.starts_with("目前还未") || body_head.starts_with("我目前还未")
}

/// Persist one automatically distilled conclusion into the evolution area.
///
/// Returns the entry key when something was written. Automatic notes are
/// stored at `confidence: 2` (below the hint injection threshold) so they stay
/// searchable on demand without crowding out verified facts; their keys never
/// contain `…`, and transient progress/plan replies are skipped outright.
pub fn record_auto_conclusion(
    workspace_dir: &Path,
    _session_id: &str,
    answer: &str,
) -> Option<String> {
    let (title, body) = distill_conclusion(answer);
    if body.chars().count() < 40 {
        return None;
    }
    if is_transient_conclusion(&title, &body) {
        return None;
    }
    let slug = slugify(&title, 0);
    let trimmed_slug = crate::util::truncate_chars(&slug, 60)
        .trim_end_matches('-')
        .to_string();
    let key = if trimmed_slug.chars().count() >= 4 {
        format!("auto-{trimmed_slug}")
    } else {
        format!("auto-{}", chrono::Utc::now().format("%Y%m%d-%H%M%S"))
    };

    let outcome = upsert_evolution_entry_with_source(
        workspace_dir,
        &key,
        &body,
        &title,
        "fact",
        Some(2),
        false,
        &[],
        true,
        "auto",
        TrustUpdate {
            confidence: Some(2),
            confirm: false,
            ..TrustUpdate::default()
        },
        &[],
    )
    .ok()?;

    prune_auto_entries(workspace_dir);
    Some(outcome.entry.meta.key)
}

/// Keep only the highest-ranked `EVOLUTION_AUTO_LIMIT` automatic entries.
pub(in crate::tools::memory) fn prune_auto_entries(workspace_dir: &Path) {
    let ranked = ranked_evolution_entries(workspace_dir);
    let auto: Vec<&ScoredEntry> = ranked
        .iter()
        .filter(|scored| scored.entry.meta.source == "auto")
        .collect();
    if auto.len() <= EVOLUTION_AUTO_LIMIT {
        return;
    }
    for scored in auto.iter().skip(EVOLUTION_AUTO_LIMIT) {
        if let Some(path) = &scored.entry.path {
            let _ = fs::remove_file(path);
        }
    }
}

/// Does the user explicitly ask for a memory tidy-up?
///
/// Multilingual on purpose: the instruction that drives consolidation is a
/// user sentence, and the model should not have to guess the trigger.
pub fn wants_memory_consolidation(text: &str) -> bool {
    let lower = text.to_lowercase();
    const PHRASES: &[&str] = &[
        "整理记忆",
        "整理記憶",
        "归档记忆",
        "歸檔記憶",
        "沉淀记忆",
        "consolidate memory",
        "consolidate the memory",
        "tidy memory",
        "tidy up memory",
        "organize memory",
        "organise memory",
        "archive memory",
        "memory cleanup",
    ];
    PHRASES.iter().any(|phrase| lower.contains(phrase))
}

// ─── Nap sweep: forget noise, merge duplicates ───────────────────────────────
