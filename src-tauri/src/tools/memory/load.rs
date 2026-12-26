//! `load` part of the memory tool (see `mod.rs`).
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use super::*;

pub(in crate::tools::memory) fn parse_ts(raw: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    chrono::DateTime::parse_from_rfc3339(raw)
        .ok()
        .map(|stamp| stamp.with_timezone(&chrono::Utc))
}

/// Recency of an entry: when it was last written or re-confirmed
/// (`updated_at`), falling back to its creation stamp.
///
/// This is the primary order of a `search` result list — a memory search
/// answers "what did I learn most recently" — so it must be readable without a
/// file access. An entry that carries neither stamp sorts as the oldest one.
pub(in crate::tools::memory) fn entry_time(
    entry: &EvolutionEntry,
) -> chrono::DateTime<chrono::Utc> {
    parse_ts(&entry.meta.updated_at)
        .or_else(|| parse_ts(&entry.meta.created_at))
        .unwrap_or_else(|| chrono::DateTime::<chrono::Utc>::from(std::time::UNIX_EPOCH))
}

/// `YYYY-MM-DD HH:MM` (UTC) of one stamp, the time column of a search line.
///
/// Both result lists are ordered by recency, so the stamp has to be visible to
/// explain the order.
pub(in crate::tools::memory) fn stamp_of(time: chrono::DateTime<chrono::Utc>) -> String {
    time.format("%Y-%m-%d %H:%M").to_string()
}

/// `YYYY-MM-DD HH:MM` (UTC) of [`entry_time`], for an evolution search line.
pub(in crate::tools::memory) fn search_stamp(entry: &EvolutionEntry) -> String {
    if entry.meta.updated_at.trim().is_empty() && entry.meta.created_at.trim().is_empty() {
        return "time unknown".to_string();
    }
    stamp_of(entry_time(entry))
}

/// Age in days of the last proven usefulness (or the last update).
pub(in crate::tools::memory) fn entry_age_days(entry: &EvolutionEntry) -> f64 {
    let raw = entry
        .meta
        .last_used_at
        .as_deref()
        .filter(|stamp| !stamp.is_empty())
        .unwrap_or(&entry.meta.updated_at);
    parse_ts(raw)
        .map(|stamp| (chrono::Utc::now() - stamp).num_seconds() as f64 / 86_400.0)
        .unwrap_or(30.0)
        .max(0.0)
}

/// Ranking score: importance, confidence, how often it was confirmed and used,
/// and how recently it proved useful. Pinned entries float above everything.
///
/// The recency term is bucketed to **whole days**: the ranked render lands in
/// the panel and in on-demand `list` output, so a fractional-day wall-clock
/// drift would silently reorder entries between two looks at the same data.
/// With whole-day buckets the order only changes at day boundaries or on
/// explicit `uses`/`evidence` bumps — never click by click of the clock.
pub fn score_evolution_entry(entry: &EvolutionEntry) -> f64 {
    let meta = &entry.meta;
    let age_days = entry_age_days(entry).floor();
    let mut score = 2.0 * meta.importance as f64
        + meta.confidence as f64
        + 1.5 * ((1 + meta.evidence) as f64).ln()
        + 1.2 * ((1 + meta.uses) as f64).ln()
        + 3.0 * (-age_days / 30.0).exp();
    if meta.pinned || meta.importance >= 5 {
        score += 100.0;
    }
    score
}

/// Merge entries whose normalized body is identical.
///
/// The survivor keeps its identity (key/path) and accumulates the evidence and
/// usage of its duplicates, so repeated auto-recorded conclusions stop
/// competing for prompt space without deleting anything from disk.
pub(in crate::tools::memory) fn dedupe_entries(
    entries: Vec<EvolutionEntry>,
) -> Vec<EvolutionEntry> {
    let mut by_body: HashMap<String, usize> = HashMap::new();
    let mut out: Vec<EvolutionEntry> = Vec::new();

    for entry in entries {
        let signature = normalize_text(&entry.body);
        if !signature.is_empty() {
            if let Some(&index) = by_body.get(&signature) {
                let keep_incoming =
                    score_evolution_entry(&entry) > score_evolution_entry(&out[index]);
                let mut merged = if keep_incoming {
                    entry.clone()
                } else {
                    out[index].clone()
                };
                let loser = if keep_incoming { &out[index] } else { &entry };
                merge_evidence(&mut merged, loser);
                out[index] = merged;
                continue;
            }
            by_body.insert(signature, out.len());
        }
        out.push(entry);
    }

    out
}

/// Fold a duplicate's evidence into the survivor.
///
/// Shared by the owned and the cached loader so the two cannot disagree about
/// what merging an entry means.
pub(in crate::tools::memory) fn merge_evidence(
    merged: &mut EvolutionEntry,
    loser: &EvolutionEntry,
) {
    merged.meta.evidence = merged.meta.evidence.max(1) + loser.meta.evidence.max(1);
    merged.meta.uses = merged.meta.uses.saturating_add(loser.meta.uses);
    merged.meta.pinned |= loser.meta.pinned;
    merged.meta.importance = merged.meta.importance.max(loser.meta.importance);
    for tag in &loser.meta.tags {
        if !merged.meta.tags.iter().any(|t| t.eq_ignore_ascii_case(tag)) {
            merged.meta.tags.push(tag.clone());
        }
    }
    if loser.meta.key != merged.meta.key && !merged.meta.aliases.contains(&loser.meta.key) {
        merged.meta.aliases.push(loser.meta.key.clone());
    }
}

/// Everything one entry derives from a pass over its text: the token bags both
/// the matchers and the relevance scorer read.
///
/// The hint builds these for every entry on every user message, and `search`
/// used to derive them up to three more times per entry. They are computed once
/// when the file is parsed and shared by both paths.
#[derive(Debug)]
pub(in crate::tools::memory) struct EntryViews {
    /// `tokenize` (canonical concepts) of each `[key, title, tags+aliases, summary+body]`.
    pub(in crate::tools::memory) fields: [Vec<String>; 4],
    /// `tokenize_multi` (canonical concepts, repeats kept) for TF-IDF `tf` and `doc_len`.
    pub(in crate::tools::memory) multi: [Vec<String>; 4],
    /// Raw ordered tokens of `[key, title]` without bilingual inline expansion,
    /// used strictly by `phrase_match` so a single word never forms a fake bigram.
    pub(in crate::tools::memory) raw_name: Vec<String>,
}

impl EntryViews {
    pub(in crate::tools::memory) fn of(entry: &EvolutionEntry) -> Self {
        Self::from_texts(entry_field_texts(entry))
    }

    /// The one place the four fields are tokenized: the entry path and the
    /// `user` / `repo` note path both come through here, so neither can drift
    /// from the other's notion of a word.
    pub(in crate::tools::memory) fn from_texts(texts: [String; 4]) -> Self {
        let fields = [
            tokenize(&texts[0]),
            tokenize(&texts[1]),
            tokenize(&texts[2]),
            tokenize(&texts[3]),
        ];
        let multi = [
            tokenize_multi(&texts[0]),
            tokenize_multi(&texts[1]),
            tokenize_multi(&texts[2]),
            tokenize_multi(&texts[3]),
        ];
        let mut raw_name = tokenize_raw_multi(&texts[0]);
        raw_name.extend(tokenize_raw_multi(&texts[1]));
        Self {
            fields,
            multi,
            raw_name,
        }
    }
}

/// One parsed entry plus everything derived from it by a pass over its text:
/// the views above and the body signature the dedupe groups on.
pub(in crate::tools::memory) struct CachedEntry {
    /// File identity the cache validates against. A rewrite changes at least one
    /// of the two — a `confidence`/`uses` bump changes the length, an edited body
    /// changes both — so an entry on disk can never be served stale.
    pub(in crate::tools::memory) length: u64,
    pub(in crate::tools::memory) modified: Option<std::time::SystemTime>,
    pub(in crate::tools::memory) entry: EvolutionEntry,
    pub(in crate::tools::memory) views: Arc<EntryViews>,
    pub(in crate::tools::memory) signature: String,
}

pub(in crate::tools::memory) fn entry_cache() -> &'static Mutex<HashMap<PathBuf, Arc<CachedEntry>>>
{
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Arc<CachedEntry>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Every hot entry, reusing the cached parse for any file whose `(mtime, len)`
/// did not change.
///
/// The hint runs once per user message and used to re-read, re-parse and
/// re-tokenize the whole scope every time; at a few thousand entries that is
/// seconds of work for a 200-character block. A warm call now costs one
/// `metadata` per file plus a hash lookup, and the `Arc`s it returns are shared
/// rather than cloned.
pub(in crate::tools::memory) fn scan_entries(workspace_dir: &Path) -> Vec<Arc<CachedEntry>> {
    let dir = evolution_dir(workspace_dir);
    let Ok(read_dir) = fs::read_dir(&dir) else {
        return Vec::new();
    };

    let mut cache = entry_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut out: Vec<Arc<CachedEntry>> = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();

    for dirent in read_dir.flatten() {
        let name = dirent.file_name().to_string_lossy().to_string();
        if !name.ends_with(".md") || name.contains(".bak.") {
            continue;
        }
        // `DirEntry::metadata` reuses the handle `read_dir` already opened on
        // Windows, unlike `path.metadata()`, which resolves the path again.
        let Ok(metadata) = dirent.metadata() else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }
        let path = dirent.path();
        let length = metadata.len();
        let modified = metadata.modified().ok();
        seen.insert(path.clone());

        if let Some(cached) = cache.get(&path) {
            if cached.length == length && cached.modified == modified {
                out.push(Arc::clone(cached));
                continue;
            }
        }

        let Some(entry) = parse_evolution_entry(&path) else {
            continue;
        };
        let views = Arc::new(EntryViews::of(&entry));
        let signature = normalize_text(&entry.body);
        let cached = Arc::new(CachedEntry {
            length,
            modified,
            entry,
            views,
            signature,
        });
        cache.insert(path, Arc::clone(&cached));
        out.push(cached);
    }

    // A deleted entry must stop answering: drop everything this directory no
    // longer lists, while keeping other workspaces' warmed entries.
    cache.retain(|path, _| !path.starts_with(&dir) || seen.contains(path));

    out
}

/// The entries after body-dedupe, kept as shared handles so the hint does not
/// clone a few thousand bodies per turn.
pub(in crate::tools::memory) fn dedupe_cached(
    entries: Vec<Arc<CachedEntry>>,
) -> Vec<Arc<CachedEntry>> {
    let mut by_body: HashMap<String, usize> = HashMap::new();
    let mut out: Vec<Arc<CachedEntry>> = Vec::new();

    for cached in entries {
        if !cached.signature.is_empty() {
            if let Some(&index) = by_body.get(cached.signature.as_str()) {
                let keep_incoming =
                    score_evolution_entry(&cached.entry) > score_evolution_entry(&out[index].entry);
                let (winner, loser) = if keep_incoming {
                    (&cached, &out[index])
                } else {
                    (&out[index], &cached)
                };
                let mut merged = winner.entry.clone();
                merge_evidence(&mut merged, &loser.entry);
                out[index] = Arc::new(CachedEntry {
                    // A merged entry is synthesized in memory and never written,
                    // so it carries no file identity to validate.
                    length: 0,
                    modified: None,
                    views: Arc::new(EntryViews::of(&merged)),
                    signature: cached.signature.clone(),
                    entry: merged,
                });
                continue;
            }
            by_body.insert(cached.signature.clone(), out.len());
        }
        out.push(cached);
    }

    out
}

/// Load every hot entry (migration is **not** performed here).
pub fn load_evolution_entries(workspace_dir: &Path) -> Vec<EvolutionEntry> {
    dedupe_entries(
        scan_entries(workspace_dir)
            .into_iter()
            .map(|cached| cached.entry.clone())
            .collect(),
    )
}

/// Read, parse and tokenize the whole hot scope, discarding the result.
///
/// Called on a background thread at app start. The first turn of a session
/// builds the hint from every entry, so on a large scope (a few thousand
/// entries) the cold pass is seconds of latency the user would otherwise feel
/// before the model even starts. Warming moves that work off the request path;
/// the cache still validates by `(mtime, len)`, so a warmed scan can never
/// serve stale text.
pub fn warm_memory_cache(workspace_dir: &Path) {
    let _ = scan_entries(workspace_dir);
}

/// Load + rank. The single read entry point shared by `memory list`, the
/// consolidation planner and the panel.
pub fn ranked_evolution_entries(workspace_dir: &Path) -> Vec<ScoredEntry> {
    let mut scored: Vec<ScoredEntry> = dedupe_cached(scan_entries(workspace_dir))
        .into_iter()
        .map(|cached| ScoredEntry {
            score: score_evolution_entry(&cached.entry),
            entry: cached.entry.clone(),
            views: Arc::clone(&cached.views),
        })
        .collect();
    scored.sort_by(|left, right| {
        right
            .score
            .partial_cmp(&left.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| left.entry.meta.key.cmp(&right.entry.meta.key))
    });
    scored
}

// ─── Prompt rendering ────────────────────────────────────────────────────────

/// Result of the tiered renderer: the rendered text plus the keys that made it
/// into the top tier (the panel marks those rows).
pub struct RenderedEvolution {
    /// Rendered block. Nothing injects it into a request any more (the model
    /// searches the scope on demand and only a ≤200-char hint is prefixed), so
    /// only the reference tests read it.
    #[cfg_attr(not(test), allow(dead_code))]
    pub text: String,
    pub injected: Vec<String>,
}

/// Three tiers: full distilled entries, title-only entries, then a pointer line.
///
/// Deterministic: it never writes to disk, and ties break on `key`, so two
/// consecutive builds produce byte-identical text (prompt-cache friendly).
///
/// Every measurement is in **characters**: `EVOLUTION_CONTEXT_BUDGET_CHARS` is
/// a character budget, and a CJK line costs ~3 bytes per character, so byte
/// accounting would silently fill only a third of it.
///
/// Pinned / importance-5 entries are protected: their +100 score always ranks
/// them above every other entry, so they fill the tiers first and their lines
/// are the last ones dropped when a budget tightens.
pub fn render_ranked_entries(ranked: &[ScoredEntry], budget_chars: usize) -> RenderedEvolution {
    if ranked.is_empty() {
        return RenderedEvolution {
            text: String::new(),
            injected: Vec::new(),
        };
    }

    let tail_reserve = EVOLUTION_TAIL_RESERVE.min(budget_chars / 10);
    let hard_budget = budget_chars.saturating_sub(tail_reserve);
    let tier1_budget = hard_budget * 85 / 100;

    // One rendered line per entry, kept in rank order. `tier1` is the full
    // summary line, `tier2` the title-only fallback (the two sections are
    // concatenated below, as before).
    struct Placed {
        key: String,
        line: String,
        chars: usize,
        tier1: bool,
    }

    let char_len = |text: &str| text.chars().count();
    let mut placed: Vec<Placed> = Vec::new();
    let mut tier1_chars = 0usize;
    let mut tier2_chars = 0usize;
    let mut pending: Vec<&ScoredEntry> = Vec::new();

    // Tier 1: full distilled summaries in rank order.
    for scored in ranked {
        let key = scored.entry.meta.key.clone();
        let summary = one_line(&scored.entry.summary, EVOLUTION_SUMMARY_MAX);
        if summary.is_empty() {
            pending.push(scored);
            continue;
        }
        let line = format!("- {key}: {summary}\n");
        let line_chars = char_len(&line);
        if tier1_chars + line_chars <= tier1_budget {
            tier1_chars += line_chars;
            placed.push(Placed {
                key,
                line,
                chars: line_chars,
                tier1: true,
            });
        } else {
            pending.push(scored);
        }
    }

    // Tier 2: title-only fallback lines, still in rank order — protected
    // entries (pinned / importance 5) come first because only they carry the
    // +100 score bonus.
    let mut omitted = 0usize;
    for scored in pending {
        let key = scored.entry.meta.key.clone();
        let title = scored.entry.display_title();
        if title.is_empty() {
            omitted += 1;
            continue;
        }
        let line = format!("- {key}: {title}\n");
        let line_chars = char_len(&line);
        if tier1_chars + tier2_chars + line_chars <= hard_budget {
            tier2_chars += line_chars;
            placed.push(Placed {
                key,
                line,
                chars: line_chars,
                tier1: false,
            });
        } else {
            omitted += 1;
        }
    }

    // The pointer line must also fit the budget. The reserve usually absorbs
    // it; with very small budgets it may not, so drop the lowest-ranked placed
    // line (the end of the rank-ordered list) until the render fits exactly.
    // Every drop frees at least a few characters while the omitted digit count
    // can grow by one, so the loop terminates.
    let tail_line = |omitted: usize| -> String {
        if omitted > 0 {
            format!("+ {omitted} lower-ranked facts — memory search scope=evolution")
        } else {
            String::new()
        }
    };
    loop {
        let tail_chars = char_len(&tail_line(omitted));
        if tier1_chars + tier2_chars + tail_chars <= budget_chars {
            break;
        }
        let Some(last) = placed.pop() else {
            // Nothing left to drop; a tail-only render is as small as this
            // gets (only reachable with a degenerate budget).
            break;
        };
        if last.tier1 {
            tier1_chars -= last.chars;
        } else {
            tier2_chars -= last.chars;
        }
        omitted += 1;
    }

    let mut text = String::new();
    for entry in placed.iter().filter(|entry| entry.tier1) {
        text.push_str(&entry.line);
    }
    for entry in placed.iter().filter(|entry| !entry.tier1) {
        text.push_str(&entry.line);
    }
    let tail = tail_line(omitted);
    if !tail.is_empty() {
        text.push_str(&tail);
    }
    text = text.trim_end().to_string();

    RenderedEvolution {
        text,
        injected: placed
            .iter()
            .filter(|entry| entry.tier1)
            .map(|entry| entry.key.clone())
            .chain(
                placed
                    .iter()
                    .filter(|entry| !entry.tier1)
                    .map(|entry| entry.key.clone()),
            )
            .collect(),
    }
}

/// Render the self-evolution memory area as one text block.
///
/// This is **not** part of any request: preloading every verified fact made the
/// first request's prefill dominate the prompt, so the model now gets a ≤200
/// character hint of the entries matching the current message (see
/// [`build_memory_hint`]) plus a pointer to the `evolution` scope it searches on
/// demand. The renderer is kept as the reference implementation its tests pin
/// down (deterministic tiering and a character budget).
#[cfg(test)]
pub fn render_evolution_context(workspace_dir: &Path, budget_chars: usize) -> String {
    let ranked = ranked_evolution_entries(workspace_dir);
    render_ranked_entries(&ranked, budget_chars).text
}

// ─── Request hint (confidence-ranked, ≤ MEMORY_HINT_BUDGET_CHARS) ────────────
