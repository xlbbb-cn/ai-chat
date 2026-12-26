//! `sweep` part of the memory tool (see `mod.rs`).
use crate::util::truncate_with_ellipsis;
use std::collections::HashSet;
use std::path::Path;

use super::*;

/// How many noise candidates the maintenance inventory lists. The sweep judges
/// every entry itself; these caps only bound the prompt.
pub const MAX_NOISE_CANDIDATES: usize = 40;
/// How many duplicate groups the maintenance inventory lists per pass.
pub const MAX_DUPLICATE_GROUPS: usize = 12;
/// A group larger than this is a consolidation cluster, not a merge.
pub(in crate::tools::memory) const MAX_DUPLICATE_GROUP_SIZE: usize = 4;
pub(in crate::tools::memory) const SWEEP_TITLE_CLIP: usize = 90;
pub(in crate::tools::memory) const SWEEP_BODY_CLIP: usize = 120;

/// Name fragments that make a note a status report instead of a fact.
///
/// A fact names its subject (`python-default`, `cargo-test-exe-locked`); a
/// progress note names what just happened (`报告已生成`, `完成task1`). Chinese
/// matches by substring, Latin by whole word (see `latin_words`), so
/// `autocomplete` never matches `complete`.
pub(in crate::tools::memory) const NOISE_PHRASES_CJK: &[&str] = &[
    "已生成",
    "已写好",
    "已写完",
    "已改好",
    "已改完",
    "已完成",
    "已提交",
    "已推送",
    "已发布",
    "已修复",
    "已合并",
    "改完了",
    "修好了",
    "跑通了",
    "测试全绿",
    "验证全绿",
    "全部通过",
    "都通过了",
    "看完了",
    "看过了",
    "查过了",
    "查清了",
    "定位到了",
    "读完了",
    "核对完毕",
    "当前进度",
    "当前状态",
    "报告已",
    "完成task",
    "完成 task",
    "任务完成",
    "收尾完成",
    "下一步",
    "待办事项",
];
pub(in crate::tools::memory) const NOISE_PHRASES_LATIN: &[&str] = &[
    "next step",
    "next up",
    "all green",
    "task complete",
    "task done",
    "tests pass",
    "report written",
];
pub(in crate::tools::memory) const NOISE_WORDS_LATIN: &[&str] =
    &["done", "finished", "completed", "todo", "wip"];

pub(in crate::tools::memory) fn latin_words(text: &str) -> HashSet<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty() && word.is_ascii())
        .map(str::to_string)
        .collect()
}

/// Why a note looks like a progress report (`None` = it may be a fact).
///
/// `name` is the note's title (the `# key` heading for a `user` / `repo` note);
/// `alias` is the sanitized file key, so a note whose heading was lost still
/// matches. A caller that only has a body (a session note) passes it as
/// `alias`.
pub fn noise_reason(name: &str, alias: &str) -> Option<&'static str> {
    let haystack = format!("{name} {alias}").to_lowercase();
    for phrase in NOISE_PHRASES_CJK {
        if haystack.contains(phrase) {
            return Some(phrase);
        }
    }
    for phrase in NOISE_PHRASES_LATIN {
        if haystack.contains(phrase) {
            return Some(phrase);
        }
    }
    let words = latin_words(&haystack);
    NOISE_WORDS_LATIN
        .iter()
        .copied()
        .find(|word| words.contains(*word))
}

/// One memory entry the nap may forget, with the reason it was flagged.
#[derive(Debug, Clone)]
pub struct NoiseCandidate {
    /// `evolution` | `user` | `repo`.
    pub scope: &'static str,
    pub key: String,
    pub title: String,
    pub body: String,
    /// The progress phrase that made it a candidate.
    pub reason: String,
}

/// One set of entries that state the same thing under different keys.
#[derive(Debug, Clone)]
pub struct DuplicateGroup {
    pub id: String,
    /// `(scope, key, title)` in listing order.
    pub entries: Vec<(String, String, String)>,
    /// The subject words every member shares.
    pub subject: String,
}

/// True when deleting this evolution entry cannot destroy reusable knowledge.
///
/// Every guard here is about evidence, not wording: a fact that was confirmed,
/// retrieved, pinned, marked as a recipe/pitfall/location, or written by the
/// user outranks a progress report and is never offered to the sweep.
///
/// `matched_phrase`: when an `auto` note matches an explicit progress phrase
/// (e.g. `"已完成"`, `"报告已生成"`), `uses >= 3` does **not** shield it —
/// historical broad searches used to inflate `uses` on auto noise notes and
/// make them permanently invisible to cleanup.
pub(in crate::tools::memory) fn forgettable_with_phrase(
    entry: &EvolutionEntry,
    matched_phrase: bool,
) -> bool {
    let meta = &entry.meta;
    let uses_ok = meta.uses < 3 || (matched_phrase && meta.source == "auto");
    meta.key != MAINTENANCE_PROGRESS_KEY
        && !meta.pinned
        && meta.source != "user"
        && meta.importance < 4
        && meta.confidence < 4
        && meta.evidence < 3
        && uses_ok
        && (meta.kind.is_empty() || meta.kind.eq_ignore_ascii_case("fact"))
}

/// Evolution and file-backed notes whose name reports progress.
///
/// Strong candidates (the name matches a progress phrase) come first, then the
/// weak ones, each ordered by scope and key and capped at
/// `MAX_NOISE_CANDIDATES`. The list is a hint, not a verdict: the maintenance
/// pass still reads each entry before it deletes anything.
pub fn noise_candidates(workspace_dir: &Path) -> Vec<NoiseCandidate> {
    // `0` = the name matches a progress phrase (strong), `1` = an automatic
    // note the recorder wrote at the lowest importance (weak, judge it
    // yourself). Strong candidates are listed first: when the cap cuts the
    // list short, the obvious noise must be the part that survives.
    let mut out: Vec<(u8, NoiseCandidate)> = Vec::new();

    for scored in ranked_evolution_entries(workspace_dir) {
        let entry = &scored.entry;
        let title = entry.display_title();
        let matched = noise_reason(&title, &entry.meta.key);
        if !forgettable_with_phrase(entry, matched.is_some()) {
            continue;
        }
        let (rank, reason) = match matched {
            Some(reason) => (0u8, reason.to_string()),
            // An `auto` note is a distilled conclusion the recorder wrote on
            // its own at importance 2: the pass reads it and keeps it only when
            // it holds something a later turn can reuse.
            None if entry.meta.source == "auto" && entry.meta.importance <= 2 => {
                (1, "auto note at importance 2 (no phrase match)".to_string())
            }
            None => continue,
        };
        out.push((
            rank,
            NoiseCandidate {
                scope: EVOLUTION_SCOPE,
                key: entry.meta.key.clone(),
                title: truncate_with_ellipsis(&title, SWEEP_TITLE_CLIP),
                body: one_line(&entry.body, SWEEP_BODY_CLIP),
                reason,
            },
        ));
    }

    for scope in MEMORY_HINT_SCOPES {
        for path in scope_note_paths(workspace_dir, scope) {
            let Some(ScopeNote {
                key: name,
                title,
                body,
                ..
            }) = read_scope_note(&path)
            else {
                continue;
            };
            let display = title.unwrap_or(name);
            let stem = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("");
            let Some(reason) = noise_reason(&display, stem) else {
                continue;
            };
            out.push((
                0,
                NoiseCandidate {
                    scope,
                    key: stem.to_string(),
                    title: truncate_with_ellipsis(&display, SWEEP_TITLE_CLIP),
                    body: one_line(&body, SWEEP_BODY_CLIP),
                    reason: reason.to_string(),
                },
            ));
        }
    }

    out.sort_by(|left, right| {
        left.0
            .cmp(&right.0)
            .then_with(|| left.1.scope.cmp(right.1.scope))
            .then_with(|| left.1.key.cmp(&right.1.key))
    });
    out.truncate(MAX_NOISE_CANDIDATES);
    out.into_iter().map(|(_, candidate)| candidate).collect()
}

/// Forget in-memory `session` notes that only report progress.
///
/// The session scope lives in `AppState`, not on disk, and the maintenance turn
/// runs under its own session id — the model can neither see nor delete the
/// user's session notes. This is therefore the one deterministic sweep: the nap
/// drops status lines ("报告已生成", "完成task1") that no later turn can reuse.
/// Returns `<session>:<key>` for every entry removed.
pub fn prune_session_noise(state: &crate::AppState) -> Vec<String> {
    let mut removed: Vec<String> = Vec::new();
    let workspace_dir = crate::util::lock_recover(&state.workspace_dir).clone();
    let mut memories = crate::util::lock_recover(&state.session_memories);
    for (session_id, entries) in memories.iter_mut() {
        let before = entries.len();
        entries.retain(|key, value| {
            let content = value
                .get("content")
                .and_then(|content| content.as_str())
                .unwrap_or("");
            if noise_reason(key, content).is_some() {
                removed.push(format!("{session_id}:{key}"));
                false
            } else {
                true
            }
        });
        if entries.len() != before {
            persist_session_memory(&workspace_dir, session_id, entries);
        }
    }
    removed
}

/// One note as the merge sweep sees it: identity plus the token views that
/// decide whether two notes state the same fact.
pub(in crate::tools::memory) struct SweepNote {
    pub(in crate::tools::memory) scope: &'static str,
    pub(in crate::tools::memory) key: String,
    pub(in crate::tools::memory) title: String,
    /// `key` + `title` + tags — what the note is *about*.
    pub(in crate::tools::memory) name_tokens: HashSet<String>,
    /// The whole note, body included.
    pub(in crate::tools::memory) tokens: HashSet<String>,
}

pub(in crate::tools::memory) fn sweep_notes(workspace_dir: &Path) -> Vec<SweepNote> {
    let mut notes: Vec<SweepNote> = Vec::new();

    for scored in ranked_evolution_entries(workspace_dir) {
        let entry = &scored.entry;
        if entry.meta.key == MAINTENANCE_PROGRESS_KEY {
            continue;
        }
        // A deletion target is not a merge target.
        let matched = noise_reason(&entry.display_title(), &entry.meta.key);
        if forgettable_with_phrase(entry, matched.is_some()) && matched.is_some() {
            continue;
        }
        notes.push(SweepNote {
            scope: EVOLUTION_SCOPE,
            key: entry.meta.key.clone(),
            title: truncate_with_ellipsis(&entry.display_title(), SWEEP_TITLE_CLIP),
            name_tokens: tokenize(&format!(
                "{} {} {}",
                entry.meta.key,
                entry.meta.title,
                entry.meta.tags.join(" ")
            ))
            .into_iter()
            .collect(),
            tokens: tokenize(&format!("{} {}", entry.meta.title, entry.body))
                .into_iter()
                .collect(),
        });
    }

    for scope in MEMORY_HINT_SCOPES {
        for path in scope_note_paths(workspace_dir, scope) {
            let Some(ScopeNote {
                key: name,
                title,
                body,
                tags,
                ..
            }) = read_scope_note(&path)
            else {
                continue;
            };
            let display = title.unwrap_or_else(|| name.clone());
            let stem = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("");
            if noise_reason(&display, stem).is_some() {
                continue;
            }
            notes.push(SweepNote {
                scope,
                key: stem.to_string(),
                title: truncate_with_ellipsis(&display, SWEEP_TITLE_CLIP),
                name_tokens: tokenize(&format!("{name} {display} {}", tags.join(" ")))
                    .into_iter()
                    .collect(),
                tokens: tokenize(&format!("{name} {display} {body}"))
                    .into_iter()
                    .collect(),
            });
        }
    }

    notes
}

/// Do two notes state the same fact? Uses Jaccard similarity with a minimum
/// shared-token floor instead of raw overlap (`intersection / min`), so a
/// short 2-word title can no longer falsely match every longer entry sharing
/// those words.
pub(in crate::tools::memory) fn same_fact(left: &SweepNote, right: &SweepNote) -> bool {
    if left.key == right.key && left.scope == right.scope {
        return false;
    }
    let name = jaccard(&left.name_tokens, &right.name_tokens);
    let body = jaccard(&left.tokens, &right.tokens);
    let shared_name = left.name_tokens.intersection(&right.name_tokens).count();
    let shared_body = left.tokens.intersection(&right.tokens).count();
    (name >= 0.5 && shared_name >= 2)
        || (body >= 0.45 && shared_body >= 3)
        || (name >= 0.3 && body >= 0.3 && shared_name >= 2)
}

pub(in crate::tools::memory) fn shared_subject(notes: &[&SweepNote]) -> String {
    let Some(first) = notes.first() else {
        return String::new();
    };
    let mut shared: Vec<String> = first.name_tokens.iter().cloned().collect();
    for note in notes.iter().skip(1) {
        shared.retain(|token| note.name_tokens.contains(token));
    }
    shared.sort();
    if shared.is_empty() {
        return first.title.clone();
    }
    shared.truncate(4);
    shared.join(" ")
}

/// Groups of notes that say the same thing under different keys, largest
/// first. Deterministic and LLM-free: the maintenance pass reads each group and
/// decides whether the members really are one fact.
pub fn duplicate_groups(workspace_dir: &Path) -> Vec<DuplicateGroup> {
    let notes = sweep_notes(workspace_dir);
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (index, note) in notes.iter().enumerate() {
        if note.tokens.is_empty() && note.name_tokens.is_empty() {
            continue;
        }
        let mut placed = false;
        for group in groups.iter_mut() {
            if group.len() >= MAX_DUPLICATE_GROUP_SIZE {
                continue;
            }
            // Star-cluster against the group anchor rather than transitive
            // chaining, so unrelated notes cannot be pulled together via a
            // bridging entry.
            if same_fact(&notes[group[0]], note) {
                group.push(index);
                placed = true;
                break;
            }
        }
        if !placed {
            groups.push(vec![index]);
        }
    }

    let mut out: Vec<DuplicateGroup> = Vec::new();
    for (number, group) in groups.into_iter().enumerate() {
        if group.len() < 2 {
            continue;
        }
        let members: Vec<&SweepNote> = group.iter().map(|&index| &notes[index]).collect();
        out.push(DuplicateGroup {
            id: format!("dup-{}", number + 1),
            subject: shared_subject(&members),
            entries: members
                .iter()
                .map(|note| (note.scope.to_string(), note.key.clone(), note.title.clone()))
                .collect(),
        });
    }
    out.sort_by(|left, right| {
        right
            .entries
            .len()
            .cmp(&left.entries.len())
            .then_with(|| left.entries[0].1.cmp(&right.entries[0].1))
    });
    out.truncate(MAX_DUPLICATE_GROUPS);
    out
}

// ─── Memory tool handler ─────────────────────────────────────────────────────
