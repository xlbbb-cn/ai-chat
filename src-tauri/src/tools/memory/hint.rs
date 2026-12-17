//! `hint` part of the memory tool (see `mod.rs`).
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use super::*;

/// Character budget of the memory hint prepended to the newest user message.
///
/// The whole rendered block — header and titles — never exceeds it. It is
/// deliberately tiny: the full memory area is searched on demand, and this only
/// points the model at the memories whose *name* matches the message it just
/// received (a title is a pointer, the body is the payload it fetches).
pub const MEMORY_HINT_BUDGET_CHARS: usize = 200;

/// Cap of one rendered title, so a verbose title cannot eat the budget.
///
/// Curated titles run long (the live store averages 57 characters), so at 80 one
/// of them plus the header consumed most of the block. The informative part of a
/// title is its head, so cutting at 48 shows one or two more memories for the
/// same characters.
pub(in crate::tools::memory) const MEMORY_HINT_ITEM_CHARS: usize = 48;

/// Upper bound of query keywords considered. Which ones survive is decided by
/// document frequency once the candidates are known — see `pick_hint_keywords`;
/// length used to decide, which let a pasted identifier or a URL crowd the
/// actual topic out of the slots.
pub(in crate::tools::memory) const MEMORY_HINT_MAX_KEYWORDS: usize = 32;

/// A message with fewer keywords than this carries no topic of its own
/// ("继续", "把它改一下"), so the hint looks at the previous message too.
pub(in crate::tools::memory) const HINT_QUERY_MIN_KEYWORDS: usize = 2;

/// How many earlier user messages a bare follow-up may inherit its topic from.
///
/// One was not enough: a run of short messages ("好" → "继续" → "再改一下")
/// inherits from a predecessor that is itself topic-less, so the hint vanished
/// on the third turn of the same work. Three reaches back past such a run;
/// more would drag an older, finished topic in.
pub const HINT_QUERY_MAX_HISTORY: usize = 3;

/// File-backed `user` / `repo` notes carry no trust metadata of their own; they
/// enter the ranking as a neutral fact, below a confirmed (`c4`/`c5`) entry.
pub(in crate::tools::memory) const FILE_MEMORY_CONFIDENCE: u32 = 3;
pub(in crate::tools::memory) const FILE_MEMORY_IMPORTANCE: u32 = 3;

/// The two file-backed scopes whose `.md` notes are eligible for the hint.
pub(in crate::tools::memory) const MEMORY_HINT_SCOPES: [&str; 2] = ["user", "repo"];

/// Hit priority of the three tiers, highest first: **title** (a curated name —
/// the entry's key ranks here, it is the same words) beats **tag**, which beats
/// a word buried in **body**.
pub(in crate::tools::memory) const HINT_TITLE_WEIGHT: u32 = 3;
pub(in crate::tools::memory) const HINT_TAG_WEIGHT: u32 = 2;
pub(in crate::tools::memory) const HINT_CONTENT_WEIGHT: u32 = 1;

/// Ranking weights of one hint candidate. The matched field dominates — a
/// curated name answers "is this memory about my message", a shared word in the
/// prose only says it appears somewhere — then coverage and an in-order phrase
/// add to it, and trust (`confidence`) is the smallest term.
///
/// Confidence used to be the *first* sort key, which handed the budget to a
/// high-confidence entry that merely shared a word with the prose, ahead of the
/// entry the message was actually about.
pub(in crate::tools::memory) const HINT_TIER_SCORE: u32 = 12;
pub(in crate::tools::memory) const HINT_HIT_SCORE: u32 = 4;
pub(in crate::tools::memory) const HINT_PHRASE_SCORE: u32 = 8;

/// Covering more query words than this gains nothing: past four the extra ones
/// stop being evidence of the topic.
pub(in crate::tools::memory) const HINT_HIT_SCORE_CAP: usize = 4;

/// Opening of the block; `hint_text` closes the parenthesis once it knows how
/// many matching entries were left out.
///
/// "matched" plus the verify caveat in 29 characters instead of 48 — every
/// character here is one the memories do not get.
pub(in crate::tools::memory) const MEMORY_HINT_HEADER: &str =
    "MEMORY (matched, verify before relying";

/// A rendered hint plus the keys it placed (the keys are logged, never the
/// titles — the request log is already noisy enough).
pub struct MemoryHint {
    pub text: String,
    pub keys: Vec<String>,
}

#[derive(Clone)]
pub(in crate::tools::memory) struct HintCandidate {
    pub(in crate::tools::memory) key: String,
    /// The only thing the block renders: the entry's curated, collapsed and
    /// truncated name. The body is matched against, never printed.
    pub(in crate::tools::memory) title: String,
    pub(in crate::tools::memory) confidence: u32,
    pub(in crate::tools::memory) importance: u32,
    /// Evidence score of the best keyword match (`0` = no match, filtered out).
    pub(in crate::tools::memory) score: u32,
    /// Which field matched: 3 = the curated name, 2 = the tags, 1 = the body
    /// only. The per-step note keeps `ROUND_HINT_MIN_TIER` and above — a tool
    /// name or an error line is a handful of words, and one shared word in a
    /// prose body is not evidence that the entry is about this step.
    pub(in crate::tools::memory) tier: u32,
    /// A person (or the model on their behalf) wrote this fact down after
    /// seeing the result; `auto` entries are recorded by the maintenance turn
    /// without that check. It is a tie-breaker behind `confidence` — the
    /// evidence decides first, and an auto entry that is merely *earlier*
    /// must not take the budget from a confirmed one.
    pub(in crate::tools::memory) verified: bool,
    /// Key / title / tags / body views — matching only, never rendered. Shared
    /// with the entry cache, so a warm turn clones nothing.
    pub(in crate::tools::memory) views: Arc<EntryViews>,
}

/// Lowest match tier a per-step note accepts (see [`build_round_memory_hint`]).
pub(in crate::tools::memory) const ROUND_HINT_MIN_TIER: u32 = HINT_TAG_WEIGHT;

/// Build the confidence-ranked hint for one user message.
///
/// Read-only on purpose: this runs on the request path, so it never migrates an
/// entry, never bumps `uses` and never touches `confidence` (a hint that
/// counted as usage would rank itself up just by being relevant).
///
/// `None` means "inject nothing": no usable keyword, no candidate, no match, or
/// a budget too small for even one line.
pub fn build_memory_hint(
    workspace_dir: &Path,
    query: &str,
    include_evolution: bool,
) -> Option<MemoryHint> {
    // Cheap bail-out first: an empty message must not touch the disk.
    if hint_keywords(query).is_empty() {
        return None;
    }
    let candidates = hint_candidates(workspace_dir, include_evolution);
    let ranked = rank_hint_candidates(candidates, query);
    render_memory_hint(&ranked)
}

/// The per-step note: the same ranking, asked at an *execution event* instead
/// of at the turn's start.
///
/// The turn-start hint is frozen into the newest user message, which sits
/// inside the cached prefix: in a long tool loop that message never changes, so
/// the memories that match what the agent is doing *now* — the tool it just
/// ran, the error it just got, the goal that is still open — were never looked
/// up at all. This runs after every tool round, on a query built from that
/// step's own state, and keeps only name/tag hits.
///
/// `exclude_keys` is what the turn already placed (the turn-start hint and the
/// earlier steps): a key is pointed at once per turn, so the note stays a
/// pointer at something new instead of repeating the same line every round.
pub fn build_round_memory_hint(
    workspace_dir: &Path,
    query: &str,
    exclude_keys: &[String],
    include_evolution: bool,
) -> Option<MemoryHint> {
    if hint_keywords(query).is_empty() {
        return None;
    }
    let candidates: Vec<HintCandidate> = hint_candidates(workspace_dir, include_evolution)
        .into_iter()
        .filter(|candidate| !exclude_keys.iter().any(|key| key == &candidate.key))
        .collect();
    let mut ranked = rank_hint_candidates(candidates, query);
    ranked.retain(|candidate| candidate.tier >= ROUND_HINT_MIN_TIER);
    render_memory_hint(&ranked)
}

/// Score, sort and title-dedupe the candidates for one query.
///
/// The one ranking every caller shares — the turn-start hint, the per-step
/// note and the admission gate (`gate.rs`) — so the gate can never guard a
/// ranking the request path does not use.
pub(in crate::tools::memory) fn rank_hint_candidates(
    candidates: Vec<HintCandidate>,
    query: &str,
) -> Vec<HintCandidate> {
    let query_tokens = hint_keywords(query);
    if query_tokens.is_empty() {
        return Vec::new();
    }
    let query_ordered = tokenize_multi(query);
    let keywords = pick_hint_keywords(query_tokens, &candidates);
    if keywords.is_empty() {
        return Vec::new();
    }
    let mut ranked: Vec<HintCandidate> = candidates
        .into_iter()
        .filter_map(|mut candidate| {
            let (score, tier) = hint_score(
                &candidate.views,
                &keywords,
                &query_ordered,
                candidate.confidence,
            )?;
            candidate.score = score;
            candidate.tier = tier;
            (score > 0).then_some(candidate)
        })
        .collect();
    if ranked.is_empty() {
        return Vec::new();
    }

    // Evidence first: which field matched, how much of the query it covers, and
    // whether the words appear in order. Trust then settles ties between
    // equally evidenced entries — it no longer decides on its own.
    ranked.sort_by(|left, right| {
        right
            .score
            .cmp(&left.score)
            .then_with(|| right.confidence.cmp(&left.confidence))
            .then_with(|| right.verified.cmp(&left.verified))
            .then_with(|| right.importance.cmp(&left.importance))
            .then_with(|| left.title.chars().count().cmp(&right.title.chars().count()))
            .then_with(|| left.key.cmp(&right.key))
    });

    // Two entries may share a name (an evolution entry and a `repo` note about
    // the same topic): the block renders titles, so a repeat would be a wasted
    // line. The sort put the better-evidenced one first, so keep that.
    let mut seen_titles: HashSet<String> = HashSet::new();
    ranked.retain(|candidate| seen_titles.insert(normalize_text(&candidate.title)));
    ranked
}

/// Render one ranked list into the single-line block, reporting the keys it
/// actually placed inside the character budget.
///
/// Shared by both builders: the per-step note spends the very same
/// `MEMORY_HINT_BUDGET_CHARS`, so two pointers can never together outgrow the
/// one the turn start placed.
pub(in crate::tools::memory) fn render_memory_hint(ranked: &[HintCandidate]) -> Option<MemoryHint> {
    if ranked.is_empty() {
        return None;
    }
    let (text, placed) = render_hint(ranked, MEMORY_HINT_BUDGET_CHARS)?;
    Some(MemoryHint {
        text,
        keys: ranked[..placed]
            .iter()
            .map(|candidate| candidate.key.clone())
            .collect(),
    })
}

/// Keywords of one user message: dictionary-segmented words plus stemmed
/// English, minus stopwords (a lone CJK character matches everything, so
/// single-character tokens are dropped).
///
/// Nothing is truncated here: which keywords are worth a slot depends on what
/// the memory actually contains, which is not known yet. See
/// `pick_hint_keywords`.
pub(in crate::tools::memory) fn hint_keywords(query: &str) -> HashSet<String> {
    tokenize(query)
        .into_iter()
        .filter(|token| token.chars().count() >= 2)
        .collect()
}

/// The text the hint should match on for one message.
///
/// A follow-up carries no topic of its own: matching "继续" alone returns
/// nothing, so the hint disappeared exactly when the previous turn's memories
/// were still the relevant ones. When the message has fewer than
/// [`HINT_QUERY_MIN_KEYWORDS`] keywords the earlier messages are folded in,
/// newest first and at most [`HINT_QUERY_MAX_HISTORY`] of them; a substantive
/// question keeps its own keywords instead of inheriting the old topic.
///
/// `previous` is oldest-first (message order); only its tail is used.
pub fn hint_query(current: &str, previous: &[String]) -> String {
    if hint_keywords(current).len() >= HINT_QUERY_MIN_KEYWORDS {
        return current.to_string();
    }
    let current = current.trim();
    let mut parts: Vec<&str> = previous
        .iter()
        .rev()
        .filter_map(|text| {
            let trimmed = text.trim();
            (!trimmed.is_empty()).then_some(trimmed)
        })
        .take(HINT_QUERY_MAX_HISTORY)
        .collect();
    if parts.is_empty() {
        return current.to_string();
    }
    parts.reverse();
    parts.push(current);
    parts.join(" ")
}

/// The query keywords worth matching, rarest first, capped.
///
/// Document frequency is the honest measure of "specific": a long word every
/// memory carries is worth less than a short one only some do. A keyword no
/// candidate contains is dropped rather than ranked first — on `idf` alone an
/// absent word looks maximally rare, while it can never match anything.
pub(in crate::tools::memory) fn pick_hint_keywords(
    tokens: HashSet<String>,
    candidates: &[HintCandidate],
) -> HashSet<String> {
    if tokens.len() <= MEMORY_HINT_MAX_KEYWORDS {
        return tokens;
    }
    let mut df: HashMap<&str, u32> = HashMap::new();
    for candidate in candidates {
        let mut present: HashSet<&str> = HashSet::new();
        for token in candidate.views.fields.iter().flatten() {
            if present.insert(token.as_str()) {
                *df.entry(token.as_str()).or_insert(0) += 1;
            }
        }
    }
    let total = candidates.len() as f32;
    let mut ranked: Vec<&String> = tokens
        .iter()
        .filter(|token| df.contains_key(token.as_str()))
        .collect();
    ranked.sort_by(|left, right| {
        let idf = |token: &str| {
            let hits = df.get(token).copied().unwrap_or(0) as f32;
            ((1.0 + total) / (1.0 + hits)).ln()
        };
        idf(right)
            .partial_cmp(&idf(left))
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| right.chars().count().cmp(&left.chars().count()))
            .then_with(|| left.cmp(right))
    });
    ranked.truncate(MEMORY_HINT_MAX_KEYWORDS);
    ranked.into_iter().cloned().collect()
}

/// Every fact the hint may draw from: the hot evolution entries (when the mode
/// is on) plus the file-backed `user` / `repo` notes.
///
/// Low-trust entries (`confidence <= LOW_TRUST_CONFIDENCE`) and the maintenance
/// resume note are skipped: a fact the model must re-verify anyway is not worth
/// a fifth of the budget, and the resume note is an internal bookmark.
pub(in crate::tools::memory) fn hint_candidates(
    workspace_dir: &Path,
    include_evolution: bool,
) -> Vec<HintCandidate> {
    let mut candidates: Vec<HintCandidate> = Vec::new();

    if include_evolution {
        for cached in dedupe_cached(scan_entries(workspace_dir)) {
            let entry = &cached.entry;
            if entry.meta.key == MAINTENANCE_PROGRESS_KEY {
                continue;
            }
            if entry.meta.confidence <= LOW_TRUST_CONFIDENCE {
                continue;
            }
            candidates.push(HintCandidate {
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
                views: Arc::clone(&cached.views),
            });
        }
    }

    // One `read_dir` per scope, then a `metadata` per note: the parse, the
    // tokenizer and the field views only run again for a file whose
    // `(mtime, len)` moved.
    let mut note_paths: Vec<PathBuf> = Vec::new();
    for scope in MEMORY_HINT_SCOPES {
        note_paths.extend(scope_note_paths(workspace_dir, scope));
    }
    prune_note_cache(workspace_dir, &note_paths);
    for path in &note_paths {
        let Some(note) = cached_scope_note(path) else {
            continue;
        };
        candidates.push(HintCandidate {
            // A note's name is its `# key` heading (or the file stem).
            title: one_line(&note.key, MEMORY_HINT_ITEM_CHARS),
            key: note.key.clone(),
            confidence: FILE_MEMORY_CONFIDENCE,
            importance: FILE_MEMORY_IMPORTANCE,
            score: 0,
            tier: 0,
            verified: true,
            views: Arc::clone(&note.views),
        });
    }

    candidates.sort_by(|left, right| left.key.cmp(&right.key));
    candidates
}

/// Every `user` / `repo` note file of one scope, sorted.
///
/// `read_dir` order is filesystem-dependent; sorting keeps the rendered output
/// byte-identical between two builds of the same memory set.
pub(in crate::tools::memory) fn scope_note_paths(
    workspace_dir: &Path,
    scope: &str,
) -> Vec<PathBuf> {
    let dir = crate::workspace::memory_root(workspace_dir).join(scope);
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .map(|name| name.ends_with(".md") && !name.contains(".bak."))
                    .unwrap_or(false)
        })
        .collect();
    paths.sort();
    paths
}

/// One `user` / `repo` note as the file states it.
pub(in crate::tools::memory) struct ScopeNote {
    /// The `# key` heading, or the file stem when the heading is missing.
    pub(in crate::tools::memory) key: String,
    pub(in crate::tools::memory) body: String,
    pub(in crate::tools::memory) tags: Vec<String>,
    /// The optional `aliases: a, b` line: other names for the same topic.
    ///
    /// The note's headings are English (the model names them), while a
    /// message is often Chinese, and `TERM_GROUPS` only bridges general
    /// vocabulary — a product term like "毛玻璃" met nothing. This line is
    /// where the writer states that bridge for one note.
    pub(in crate::tools::memory) aliases: Vec<String>,
}

impl ScopeNote {
    /// The `[key, title, tags, body]` texts the matchers tokenize.
    ///
    /// The one definition of a note's fields: the hint's cache and the
    /// on-demand `search` both build their views from here, so they cannot
    /// disagree about what counts as the note's name. `aliases` rank with
    /// `tags` — a weaker hit than the heading, the same as an evolution
    /// entry's `meta.aliases`.
    pub(in crate::tools::memory) fn field_texts(&self) -> [String; 4] {
        let names = self
            .tags
            .iter()
            .chain(self.aliases.iter())
            .cloned()
            .collect::<Vec<_>>()
            .join(" ");
        [
            self.key.clone(),
            self.key.clone(),
            names,
            self.body.clone(),
        ]
    }
}

/// Read one `user` / `repo` note: `# key`, free text, optional `tags: a, b`
/// and `aliases: a, b` lines.
pub(in crate::tools::memory) fn read_scope_note(path: &Path) -> Option<ScopeNote> {
    let raw = fs::read_to_string(path).ok()?;
    let (body, tags, aliases) = legacy_body(&raw);
    let body = body.trim().to_string();
    if body.is_empty() {
        return None;
    }
    let heading = raw
        .lines()
        .find_map(|line| line.trim().strip_prefix("# ").map(str::trim))
        .filter(|heading| !heading.is_empty())
        .map(str::to_string);
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default()
        .to_string();
    Some(ScopeNote {
        key: heading.unwrap_or(stem),
        body,
        tags,
        aliases,
    })
}

/// One parsed `user` / `repo` note plus the views its fields tokenize to.
pub(in crate::tools::memory) struct CachedNote {
    /// File identity, validated the same way the entry cache does it: a rewrite
    /// changes the length, an edit changes the mtime, so a note on disk is never
    /// served stale.
    pub(in crate::tools::memory) length: u64,
    pub(in crate::tools::memory) modified: Option<std::time::SystemTime>,
    /// The `# key` heading, or the file stem when the heading is missing.
    pub(in crate::tools::memory) key: String,
    pub(in crate::tools::memory) views: Arc<EntryViews>,
}

pub(in crate::tools::memory) fn note_cache() -> &'static Mutex<HashMap<PathBuf, Arc<CachedNote>>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Arc<CachedNote>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Read one note through the cache, parsing it only when it changed.
///
/// `scan_entries` has always done this for the hot entries; the notes did not,
/// so *every* user message re-read, re-split and re-tokenized every note — the
/// one cost on the request path that grew without a bound, on a set that already
/// outnumbers the entries.
pub(in crate::tools::memory) fn cached_scope_note(path: &Path) -> Option<Arc<CachedNote>> {
    let metadata = fs::metadata(path).ok()?;
    if !metadata.is_file() {
        return None;
    }
    let length = metadata.len();
    let modified = metadata.modified().ok();

    let mut cache = note_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(cached) = cache.get(path) {
        if cached.length == length && cached.modified == modified {
            return Some(Arc::clone(cached));
        }
    }
    // A note that was emptied or broken must stop answering.
    let Some(note) = read_scope_note(path) else {
        cache.remove(path);
        return None;
    };
    let views = Arc::new(EntryViews::from_texts(note.field_texts()));
    let ScopeNote { key, .. } = note;
    let cached = Arc::new(CachedNote {
        length,
        modified,
        key,
        views,
    });
    cache.insert(path.to_path_buf(), Arc::clone(&cached));
    Some(cached)
}

/// Drop cached notes this workspace no longer lists, keeping other workspaces'
/// warm entries — the rule `scan_entries` applies to the hot entries.
pub(in crate::tools::memory) fn prune_note_cache(workspace_dir: &Path, live: &[PathBuf]) {
    let roots: Vec<PathBuf> = MEMORY_HINT_SCOPES
        .iter()
        .map(|scope| crate::workspace::memory_root(workspace_dir).join(scope))
        .collect();
    let live: HashSet<PathBuf> = live.iter().cloned().collect();
    let mut cache = note_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    cache.retain(|path, _| !roots.iter().any(|root| path.starts_with(root)) || live.contains(path));
}
/// Result of matching one memory's fields against a query's keywords.
pub(in crate::tools::memory) struct KeywordMatch {
    /// 3 = the curated name (key or title), 2 = tags, 1 = body only.
    pub(in crate::tools::memory) tier: u32,
    /// Distinct query keywords found anywhere in the entry (the coverage).
    pub(in crate::tools::memory) hits: usize,
    /// TF-IDF relevance, only filled by `search`; the hint build ignores it.
    pub(in crate::tools::memory) score: f32,
    /// True when two or more consecutive query words appear, in order, in the
    /// entry's name — a strong "this memory is about the question" signal.
    pub(in crate::tools::memory) phrase: bool,
}

impl KeywordMatch {
    /// Tier name printed by the `search` output.
    pub(in crate::tools::memory) fn tier_label(&self) -> &'static str {
        match self.tier {
            HINT_TITLE_WEIGHT => "title",
            HINT_TAG_WEIGHT => "tags",
            _ => "body",
        }
    }

    /// A hit strong enough to prove the entry is *about* the query: a name or
    /// tag hit, or a body hit on two different keywords.
    pub(in crate::tools::memory) fn is_credible(&self) -> bool {
        self.tier > HINT_CONTENT_WEIGHT || self.hits >= 2
    }
}

/// Match `keywords` against `[key, title, tags, body]` and report the best tier
/// plus how many distinct keywords matched.
pub(in crate::tools::memory) fn keyword_match(
    fields: &[Vec<String>; 4],
    keywords: &HashSet<String>,
) -> Option<KeywordMatch> {
    let mut tiers = [false; 4];
    let mut matched: HashSet<&String> = HashSet::new();
    for (index, field) in fields.iter().enumerate() {
        for token in field {
            if keywords.contains(token.as_str()) {
                tiers[index] = true;
                matched.insert(token);
            }
        }
    }
    if matched.is_empty() {
        return None;
    }
    let tier = if tiers[0] || tiers[1] {
        HINT_TITLE_WEIGHT
    } else if tiers[2] {
        HINT_TAG_WEIGHT
    } else {
        HINT_CONTENT_WEIGHT
    };
    Some(KeywordMatch {
        tier,
        hits: matched.len(),
        score: 0.0,
        phrase: false,
    })
}

/// The raw `[key, title, tags, body]` texts of one entry.
pub(in crate::tools::memory) fn entry_field_texts(entry: &EvolutionEntry) -> [String; 4] {
    [
        entry.meta.key.clone(),
        entry.meta.title.clone(),
        // `aliases` join the tag tier: they name the same topic in other
        // words (a merge kept them so the old key still resolves), so a
        // message using one of them should find the entry — but as a weaker
        // hit than the curated key/title, the same as a tag.
        entry
            .meta
            .tags
            .iter()
            .chain(entry.meta.aliases.iter())
            .cloned()
            .collect::<Vec<_>>()
            .join(" "),
        format!("{} {}", entry.summary, entry.body),
    ]
}

/// Score one candidate, or `None` when it is not a usable match.
///
/// `is_credible` still gates it: a **body-only** match needs two distinct
/// keywords, because one common word is not evidence that the entry is *about*
/// the question. The second value is the tier of the best match (3 = name,
/// 2 = tags, 1 = body), which the per-step note filters on.
pub(in crate::tools::memory) fn hint_score(
    views: &EntryViews,
    keywords: &HashSet<String>,
    query_ordered: &[String],
    confidence: u32,
) -> Option<(u32, u32)> {
    let Some(hit) = keyword_match(&views.fields, keywords) else {
        return None;
    };
    if !hit.is_credible() {
        return None;
    }
    let mut name_tokens: Vec<String> =
        Vec::with_capacity(views.multi[0].len() + views.multi[1].len());
    name_tokens.extend(views.multi[0].iter().cloned());
    name_tokens.extend(views.multi[1].iter().cloned());
    let phrase = phrase_match(&name_tokens, query_ordered);
    let score = hit.tier * HINT_TIER_SCORE
        + hit.hits.min(HINT_HIT_SCORE_CAP) as u32 * HINT_HIT_SCORE
        + if phrase { HINT_PHRASE_SCORE } else { 0 }
        + confidence;
    Some((score, hit.tier))
}

/// Upper bound of one `search` result list; the rest is a pointer line.
///
/// A line carries a full distilled summary (`EVOLUTION_SUMMARY_MAX`), so a
/// dozen keeps the whole result under the tool-output head budget instead of
/// being cut in the middle by `truncate_tool_output`.
pub(in crate::tools::memory) const EVOLUTION_SEARCH_MAX_MATCHES: usize = 12;

/// Added to the score when two consecutive query words appear, in order, in the
/// entry's name (`key`/`title`) — the phrasing matches, not just the words.
pub(in crate::tools::memory) const PHRASE_BONUS: f32 = 1.5;

/// In-memory statistics of the searched corpus: how many entries, in how many
/// of them each word occurs, and the mean entry length. Rebuilt per `search`:
/// the entry *parses* are cached (`scan_entries`), but this table has to
/// reflect the entries a given search was handed (the hint's dedupe may fold
/// some away), so it is derived from them rather than kept beside the cache.
pub(in crate::tools::memory) struct CorpusStats {
    pub(in crate::tools::memory) n: usize,
    pub(in crate::tools::memory) df: HashMap<String, u32>,
    pub(in crate::tools::memory) avg_len: f32,
}

pub(in crate::tools::memory) fn corpus_stats(entries: &[ScoredEntry]) -> CorpusStats {
    let mut df: HashMap<String, u32> = HashMap::new();
    let mut total_len = 0usize;
    for scored in entries {
        // A *document* frequency: one entry counts once per word however many
        // of its four fields carry it. Counting field hits let a single entry
        // contribute up to four, so `df` could exceed `n` and the idf computed
        // from it went negative — an entry that mentions the query word in
        // every field was then scored *down* for it.
        let mut present: HashSet<&str> = HashSet::new();
        for token in scored.views.fields.iter().flatten() {
            if present.insert(token.as_str()) {
                *df.entry(token.clone()).or_insert(0) += 1;
            }
        }
        // Length in the same unit `relevance` measures `doc_len` in.
        total_len += scored.views.multi.iter().map(Vec::len).sum::<usize>();
    }
    CorpusStats {
        n: entries.len(),
        df,
        avg_len: if entries.is_empty() {
            1.0
        } else {
            total_len as f32 / entries.len() as f32
        },
    }
}

/// Field weights of `relevance`, mirroring the hit tiers: the curated name
/// carries most, tags next, the prose least.
pub(in crate::tools::memory) fn field_weights() -> [f32; 4] {
    [
        HINT_TITLE_WEIGHT as f32,
        HINT_TITLE_WEIGHT as f32,
        HINT_TAG_WEIGHT as f32,
        HINT_CONTENT_WEIGHT as f32,
    ]
}

/// TF-IDF relevance of one entry to the query: smoothed idf, field-weighted
/// tf, lightly length-normalised, plus a phrase bonus. Comparable only within
/// one `search` — the corpus stats are per-query.
pub(in crate::tools::memory) fn relevance(
    scored: &ScoredEntry,
    keywords: &HashSet<String>,
    query_ordered: &[String],
    corpus: &CorpusStats,
) -> (f32, bool) {
    let fields = &scored.views.multi;
    let weights = field_weights();
    let mut name_tokens: Vec<String> = Vec::with_capacity(fields[0].len() + fields[1].len());
    name_tokens.extend(fields[0].iter().cloned());
    name_tokens.extend(fields[1].iter().cloned());
    let doc_len: usize = fields.iter().map(Vec::len).sum();

    let mut score = 0.0f32;
    for keyword in keywords {
        let df = corpus.df.get(keyword).copied().unwrap_or(0) as f32;
        // A word carried by every entry discriminates nothing; clamping at zero
        // keeps it neutral instead of turning it into a penalty (see
        // `corpus_stats` for how `df` is counted).
        let idf = (((1.0 + corpus.n as f32) / (1.0 + df)).ln()).max(0.0);
        let mut tfw = 0.0f32;
        for (index, tokens) in fields.iter().enumerate() {
            let count = tokens
                .iter()
                .filter(|token| token.as_str() == keyword)
                .count() as f32;
            tfw += weights[index] * count;
        }
        score += idf * tfw;
    }
    score /= 1.0 + (doc_len as f32 / corpus.avg_len);

    let phrase = phrase_match(&name_tokens, query_ordered);
    if phrase {
        score += PHRASE_BONUS;
    }
    (score, phrase)
}

/// Two or more consecutive query words in order inside the entry's name.
pub(in crate::tools::memory) fn phrase_match(
    name_tokens: &[String],
    query_ordered: &[String],
) -> bool {
    query_ordered.len() >= 2
        && name_tokens.len() >= 2
        && query_ordered
            .windows(2)
            .any(|pair| name_tokens.windows(2).any(|window| window == pair))
}

/// Match every entry against `query`, most relevant first.
///
/// Evidence leads: a credible hit (a name or tag match, or two or more
/// keywords) outranks a single stray body word however recent that entry is,
/// and among credible hits the TF-IDF score, the phrase flag, the tier and the
/// coverage decide. What is left is settled by *experience* —
/// [`score_evolution_entry`]: importance, confidence, how often the entry was
/// confirmed and used, and how recently it proved useful — and only then by
/// `updated_at`, so a fact verified many times keeps its place against a note
/// written a minute ago that matches equally well. `key` keeps two entries
/// written within the same second deterministic. (The hint is a different
/// block and orders by hit tier, not by this chain.)
pub(in crate::tools::memory) fn rank_keyword_matches(
    ranked: Vec<ScoredEntry>,
    query: &str,
) -> Vec<(KeywordMatch, ScoredEntry)> {
    let keywords = hint_keywords(query);
    let query_ordered = tokenize_multi(query);
    if keywords.is_empty() {
        return Vec::new();
    }
    let corpus = corpus_stats(&ranked);
    let mut matches: Vec<(KeywordMatch, ScoredEntry)> = ranked
        .into_iter()
        .filter_map(|scored| {
            let mut hit = keyword_match(&scored.views.fields, &keywords)?;
            let (score, phrase) = relevance(&scored, &keywords, &query_ordered, &corpus);
            hit.score = score;
            hit.phrase = phrase;
            Some((hit, scored))
        })
        .collect();
    matches.sort_by(|(left_hit, left), (right_hit, right)| {
        right_hit
            .is_credible()
            .cmp(&left_hit.is_credible())
            .then_with(|| {
                right_hit
                    .score
                    .partial_cmp(&left_hit.score)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| right_hit.phrase.cmp(&left_hit.phrase))
            .then_with(|| right_hit.tier.cmp(&left_hit.tier))
            .then_with(|| right_hit.hits.cmp(&left_hit.hits))
            .then_with(|| {
                right
                    .score
                    .partial_cmp(&left.score)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| entry_time(&right.entry).cmp(&entry_time(&left.entry)))
            .then_with(|| left.entry.meta.key.cmp(&right.entry.meta.key))
    });
    matches
}

/// One line per match, most relevant first.
///
/// The stamp leads the parenthesis as the age of the fact; the tier and the
/// coverage follow as evidence: a name hit means the memory is about the
/// question, a body hit only that the words appear somewhere in it.
pub(in crate::tools::memory) fn render_search_matches(
    matches: &[(KeywordMatch, ScoredEntry)],
) -> String {
    let mut text = String::new();
    let mut shown = 0usize;
    let mut credible = 0usize;
    let mut weak: Vec<&str> = Vec::new();
    for (hit, scored) in matches {
        if !hit.is_credible() {
            weak.push(scored.entry.meta.key.as_str());
            continue;
        }
        credible += 1;
        if shown >= EVOLUTION_SEARCH_MAX_MATCHES {
            continue;
        }
        shown += 1;
        let summary = one_line(&scored.entry.summary, EVOLUTION_SUMMARY_MAX);
        let mut label = hit.tier_label().to_string();
        if hit.phrase {
            label.push_str(", phrase");
        }
        text.push_str(&format!(
            "- {} ({}, {}, c{}, {}, {}{}): {}\n",
            scored.entry.meta.key,
            search_stamp(&scored.entry),
            scored.entry.meta.kind,
            scored.entry.meta.confidence,
            label,
            hit.hits,
            if hit.hits == 1 { " hit" } else { " hits" },
            summary,
        ));
    }
    if credible > EVOLUTION_SEARCH_MAX_MATCHES {
        text.push_str(&format!(
            "+ {} more credible matches — narrow the query\n",
            credible - EVOLUTION_SEARCH_MAX_MATCHES
        ));
    }
    if !weak.is_empty() {
        text.push_str(&weak_matches_line(&weak));
    }
    text.trim_end().to_string()
}

/// The one line that keeps single-word body matches discoverable without letting
/// them pose as results.
///
/// A body-only match on one keyword means that word appears somewhere in the
/// prose — true of every common word in the language — so it is listed as a
/// pointer to verify, not as a hit.
pub(in crate::tools::memory) fn weak_matches_line(keys: &[&str]) -> String {
    const SHOWN: usize = 6;
    let shown = keys
        .iter()
        .take(SHOWN)
        .copied()
        .collect::<Vec<&str>>()
        .join(", ");
    let mut line = format!("- weak (body word only — verify before use): {shown}");
    if keys.len() > SHOWN {
        line.push_str(&format!(" (+{} more)", keys.len() - SHOWN));
    }
    line.push('\n');
    line
}

/// One matched `user` / `repo` note.
pub(in crate::tools::memory) struct NoteHit {
    pub(in crate::tools::memory) key: String,
    pub(in crate::tools::memory) summary: String,
    /// The note file's mtime — a free-text note carries no clock of its own.
    pub(in crate::tools::memory) time: Option<chrono::DateTime<chrono::Utc>>,
    pub(in crate::tools::memory) label: &'static str,
    /// The tier behind `label`, for ordering.
    pub(in crate::tools::memory) tier: u32,
    pub(in crate::tools::memory) hits: usize,
    /// Same rule as an entry: a body word on its own is not evidence.
    pub(in crate::tools::memory) credible: bool,
}

/// Matched `user` / `repo` notes, most relevant first.
///
/// The integrated search renders filesystem order, which answers "which file
/// contains this word" but not "which note is about this" — and that is the
/// question a memory search is asked. Evidence decides first; a note has no
/// front matter to date it, so its mtime is the only clock available to break
/// a tie.
///
/// `None` when the query has no usable keyword or nothing matches, so the
/// caller keeps its literal sweep as the fallback rather than losing hits the
/// tokenizer cannot see.
pub(in crate::tools::memory) fn render_note_matches(
    workspace_dir: &Path,
    scope: &str,
    query: &str,
) -> Option<String> {
    let keywords = hint_keywords(query);
    if keywords.is_empty() {
        return None;
    }

    let mut hits: Vec<NoteHit> = Vec::new();
    for path in scope_note_paths(workspace_dir, scope) {
        let Some(note) = read_scope_note(&path) else {
            continue;
        };
        // A note's name is its `# key` heading, so it ranks as a title hit.
        // The fields come from `ScopeNote::field_texts`, the same definition
        // the hint's cache uses, so a note the hint matched is one `search`
        // finds too.
        let texts = note.field_texts();
        let fields: [Vec<String>; 4] = std::array::from_fn(|index| tokenize(&texts[index]));
        let Some(hit) = keyword_match(&fields, &keywords) else {
            continue;
        };
        let ScopeNote { key, body, .. } = note;
        hits.push(NoteHit {
            key,
            summary: one_line(&body, EVOLUTION_SUMMARY_MAX),
            time: fs::metadata(&path)
                .and_then(|meta| meta.modified())
                .ok()
                .map(chrono::DateTime::<chrono::Utc>::from),
            label: hit.tier_label(),
            tier: hit.tier,
            hits: hit.hits,
            credible: hit.is_credible(),
        });
    }
    if hits.is_empty() {
        return None;
    }

    // Same chain as the evolution search minus the experience score, which a
    // free-text note has no `uses`/`evidence` to compute from: evidence
    // first (credible, then tier, then coverage), and the file clock only
    // breaks a tie between equally strong matches. `Option<DateTime>` orders
    // `None` below every stamp, so an unreadable mtime lands at the end
    // instead of impersonating "just now".
    hits.sort_by(|left, right| {
        right
            .credible
            .cmp(&left.credible)
            .then_with(|| right.tier.cmp(&left.tier))
            .then_with(|| right.hits.cmp(&left.hits))
            .then_with(|| right.time.cmp(&left.time))
            .then_with(|| left.key.cmp(&right.key))
    });

    let total = hits.len();
    let mut text = format!(
        "{total} {scope} {} for '{query}', most relevant first:\n",
        if total == 1 { "match" } else { "matches" }
    );
    let credible = hits.iter().filter(|hit| hit.credible).count();
    for hit in hits
        .iter()
        .filter(|hit| hit.credible)
        .take(EVOLUTION_SEARCH_MAX_MATCHES)
    {
        let stamp = hit
            .time
            .map(stamp_of)
            .unwrap_or_else(|| "time unknown".to_string());
        text.push_str(&format!(
            "- {} ({stamp}, {scope} note, {}, {} {}): {}\n",
            hit.key,
            hit.label,
            hit.hits,
            if hit.hits == 1 { "hit" } else { "hits" },
            hit.summary,
        ));
    }
    if credible > EVOLUTION_SEARCH_MAX_MATCHES {
        text.push_str(&format!(
            "+ {} more credible matches — narrow the query\n",
            credible - EVOLUTION_SEARCH_MAX_MATCHES
        ));
    }
    let weak: Vec<&str> = hits
        .iter()
        .filter(|hit| !hit.credible)
        .map(|hit| hit.key.as_str())
        .collect();
    if !weak.is_empty() {
        text.push_str(&weak_matches_line(&weak));
    }
    Some(text.trim_end().to_string())
}

/// Render the largest prefix of `ranked` that fits `budget_chars`; `None` when
/// not even one line fits (a header-only block is never injected).
///
/// Counted incrementally — one more title and separator per step, against the
/// header that prefix would carry. Rebuilding the whole block per prefix was
/// quadratic in the number of candidates, on the request path. The header
/// text comes from `hint_header`, the same function `hint_text` renders with,
/// so the count and the output cannot drift apart.
pub(in crate::tools::memory) fn render_hint(
    ranked: &[HintCandidate],
    budget_chars: usize,
) -> Option<(String, usize)> {
    let mut placed = 0usize;
    // Characters of the titles placed so far, without the header.
    let mut titles_chars = 0usize;
    for index in 1..=ranked.len() {
        let omitted = ranked.len() - index;
        // ` · ` between neighbours; the first title has none.
        titles_chars += ranked[index - 1].title.chars().count();
        if index > 1 {
            titles_chars += TITLE_SEPARATOR.chars().count();
        }
        if titles_chars + hint_header(omitted).chars().count() > budget_chars {
            break;
        }
        placed = index;
    }
    if placed == 0 {
        return None;
    }
    let text = hint_text(&ranked[..placed], ranked.len() - placed);
    Some((text, placed))
}

/// Between two rendered titles.
pub(in crate::tools::memory) const TITLE_SEPARATOR: &str = " · ";

/// The opening of the block, closed once the number of omitted entries is
/// known. The one writer of the header, so `render_hint` counts the very
/// text it will emit.
pub(in crate::tools::memory) fn hint_header(omitted: usize) -> String {
    let mut header = String::from(MEMORY_HINT_HEADER);
    if omitted > 0 {
        // Tells the model the hint is a sample, not the whole memory.
        header.push_str(&format!(", +{omitted} more"));
    }
    header.push_str("): ");
    header
}

/// One single-line block: header, then the matched titles joined by ` · `.
///
/// Single line on purpose — it is prefixed to the user's own message, so a
/// multi-line block would read like something the user typed.
pub(in crate::tools::memory) fn hint_text(placed: &[HintCandidate], omitted: usize) -> String {
    if placed.is_empty() {
        return String::new();
    }
    let titles: Vec<&str> = placed
        .iter()
        .map(|candidate| candidate.title.as_str())
        .collect();
    format!("{}{}", hint_header(omitted), titles.join(TITLE_SEPARATOR))
}

// ─── Writes: upsert / merge ──────────────────────────────────────────────────
