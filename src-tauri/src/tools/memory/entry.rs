//! `entry` part of the memory tool (see `mod.rs`).
use crate::util::truncate_with_ellipsis;
use jieba_rs::{Jieba, TokenizeMode};
use rust_stemmers::{Algorithm, Stemmer};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::*;

/// Every scope the `memory` tool accepts, in fan-out order.
pub(in crate::tools::memory) fn concrete_scopes(self_evolution: bool) -> Vec<&'static str> {
    if self_evolution {
        vec!["session", "user", "repo", EVOLUTION_SCOPE]
    } else {
        vec!["session", "user", "repo"]
    }
}

/// Sanitize a memory key so it can be used as a file name.
pub(in crate::tools::memory) fn safe_memory_key(key: &str) -> String {
    key.chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

// ─── Paths ───────────────────────────────────────────────────────────────────

/// The hot evolution memory directory (`<workspace>/.data/memory/evolution`).
pub fn evolution_dir(workspace_dir: &Path) -> PathBuf {
    crate::workspace::memory_root(workspace_dir).join(EVOLUTION_SCOPE)
}

/// Where consolidated entries are parked after being folded into a skill.
///
/// Kept inside the evolution tree so a workspace backup still carries it, but
/// never scanned by the injector, `list` or `search` — the skill is the live
/// copy and owns the archive.
pub fn evolution_archive_dir(workspace_dir: &Path) -> PathBuf {
    evolution_dir(workspace_dir).join("archive")
}

// ─── Entry model ─────────────────────────────────────────────────────────────

/// Structured metadata of one evolution entry (the YAML front matter).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct EvolutionMeta {
    pub format_version: u32,
    pub key: String,
    pub title: String,
    /// `fact` | `recipe` | `location` | `pitfall` — used to group a skill body.
    pub kind: String,
    pub tags: Vec<String>,
    /// 1–5, set by the model. 5 (or `pinned`) outranks every other entry and
    /// its line is the last one dropped when the budget fills.
    pub importance: u32,
    /// 1–5, how strong the evidence behind the fact is.
    pub confidence: u32,
    /// Legacy: before a refutation deleted the record, this counted how often a
    /// real result disagreed with it. Still parsed and displayed for the files
    /// that already carry it; never written any more.
    pub contradictions: u32,
    /// Legacy: one-line reason of the most recent conflict, shown for an entry
    /// an older build demoted instead of deleting.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_conflict: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_conflict_at: Option<String>,
    /// Independent confirmations (a repeated `add` bumps this).
    pub evidence: u32,
    /// Times the entry was explicitly retrieved/searched.
    pub uses: u32,
    /// Turns in which this entry was injected (`trace::record_trace_usage`):
    /// cumulative, so the signal outlives the trace window.
    #[serde(skip_serializing_if = "is_zero_u32")]
    pub trace_hits: u32,
    /// Of those, the turns that failed somewhere.
    #[serde(skip_serializing_if = "is_zero_u32")]
    pub trace_failed_hits: u32,
    pub pinned: bool,
    /// `verified` | `auto` | `user`.
    pub source: String,
    pub created_at: String,
    pub updated_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
}

fn is_zero_u32(value: &u32) -> bool {
    *value == 0
}

/// One parsed evolution entry.
#[derive(Debug, Clone)]
pub struct EvolutionEntry {
    pub meta: EvolutionMeta,
    /// Distilled single-line form used for prompt injection.
    pub summary: String,
    /// The full fact (never truncated on disk; `get` returns it verbatim).
    pub body: String,
    /// `None` for an entry synthesized in memory (never written).
    pub path: Option<PathBuf>,
}

impl EvolutionEntry {
    pub(in crate::tools::memory) fn display_title(&self) -> String {
        let title = self.meta.title.trim();
        if !title.is_empty() {
            truncate_with_ellipsis(title, EVOLUTION_TITLE_MAX)
        } else {
            truncate_with_ellipsis(&self.summary, EVOLUTION_TITLE_MAX)
        }
    }

    pub(in crate::tools::memory) fn chars(&self) -> usize {
        self.body.chars().count()
    }

    pub(in crate::tools::memory) fn needs_migration(&self) -> bool {
        self.meta.format_version != EVOLUTION_FORMAT_VERSION
    }
}

/// An entry plus its ranking score and the text/token views derived from it.
///
/// `views` is private on purpose: it is shared with the parse cache, so
/// `search` matches the same tokens the hint saw instead of re-deriving them
/// from the entry (three tokenization passes per entry were the bulk of a
/// search over a few thousand entries).
#[derive(Debug, Clone)]
pub struct ScoredEntry {
    pub entry: EvolutionEntry,
    pub score: f64,
    pub(in crate::tools::memory) views: Arc<EntryViews>,
}

// ─── Small text helpers ──────────────────────────────────────────────────────

/// Collapse markdown lines into one dense line, preserving order and content.
pub(in crate::tools::memory) fn one_line(text: &str, max: usize) -> String {
    let mut out = String::new();
    for line in text.lines() {
        let trimmed = line
            .trim()
            .trim_start_matches(|c: char| matches!(c, '-' | '*' | '#' | '>' | '+' | '·'))
            .trim();
        if trimmed.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push_str("; ");
        }
        out.push_str(trimmed);
        if out.chars().count() >= max {
            break;
        }
    }
    truncate_with_ellipsis(&out, max)
}

/// First sentence (EN or CJK punctuation), used as a fallback title.
///
/// Strips leading Markdown markers (`## `, `- `, `> `, numbered prefixes) and
/// skips dots inside code spans, filenames (`memory.rs`) or version strings
/// (`v3.17.0`), so a heading like ``## 计划：`memory.rs` 的搜索`` never gets
/// truncated into ``## 计划：`memory.``.
pub(in crate::tools::memory) fn first_sentence(text: &str) -> String {
    let first_line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with("```"))
        .unwrap_or("");
    let cleaned = strip_leading_markdown(first_line);
    let flat: String = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.is_empty() {
        return String::new();
    }
    let bytes = flat.as_bytes();
    let mut in_backtick = false;
    for (index, ch) in flat.char_indices() {
        if ch == '`' {
            in_backtick = !in_backtick;
            continue;
        }
        if in_backtick {
            continue;
        }
        let is_cjk_end = matches!(ch, '。' | '！' | '？');
        let is_ascii_end = matches!(ch, '.' | '!' | '?') && {
            let next_idx = index + ch.len_utf8();
            let next = bytes.get(next_idx).copied();
            // Only end a sentence on whitespace or end-of-line: never inside
            // `memory.rs`, `v3.17.0`, `foo.bar` or `https://...`.
            next.is_none() || next.map(|b| b.is_ascii_whitespace()).unwrap_or(false)
        };
        if is_cjk_end || is_ascii_end {
            let candidate = flat[..index + ch.len_utf8()].trim();
            if candidate.chars().count() >= 12 {
                return truncate_with_ellipsis(candidate, EVOLUTION_TITLE_MAX);
            }
        }
    }
    truncate_with_ellipsis(flat.trim(), EVOLUTION_TITLE_MAX)
}

/// Remove leading Markdown heading / blockquote / list prefixes from one line.
pub(in crate::tools::memory) fn strip_leading_markdown(line: &str) -> &str {
    let mut s = line.trim();
    // Headings (`# `, `## `, …)
    let without_hashes = s.trim_start_matches('#');
    if without_hashes.len() < s.len() && without_hashes.starts_with(' ') {
        s = without_hashes.trim_start();
    }
    // Blockquotes / bullets
    loop {
        if let Some(rest) = s
            .strip_prefix("> ")
            .or_else(|| s.strip_prefix("- "))
            .or_else(|| s.strip_prefix("* "))
            .or_else(|| s.strip_prefix("• "))
            .or_else(|| s.strip_prefix("+ "))
        {
            s = rest.trim_start();
            continue;
        }
        break;
    }
    // Numbered list (`1. `, `2) `)
    let digits_len = s.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits_len > 0 {
        let rest = &s[digits_len..];
        if let Some(after) = rest
            .strip_prefix(". ")
            .or_else(|| rest.strip_prefix(") "))
            .or_else(|| rest.strip_prefix("、"))
        {
            s = after.trim_start();
        }
    }
    s.trim()
}

/// Lower-cased alphanumeric + CJK text, used for identity comparisons.
pub(in crate::tools::memory) fn normalize_text(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// Words that do not discriminate. Chinese stopwords used to be dead entries —
/// the old word-cutter only pruned them off English runs; the jieba path below
/// checks every token, so they are honoured now.
pub(in crate::tools::memory) const TOKEN_STOPWORDS: &[&str] = &[
    // English
    "the",
    "and",
    "for",
    "with",
    "that",
    "this",
    "from",
    "into",
    "use",
    "using",
    "used",
    "you",
    "your",
    "have",
    "has",
    "can",
    "will",
    "would",
    "should",
    "what",
    "which",
    "when",
    "where",
    "who",
    "how",
    "not",
    "are",
    "was",
    "were",
    "been",
    "our",
    "they",
    // 中文
    "默认",
    "使用",
    "可以",
    "如果",
    "需要",
    "一个",
    "进行",
    "通过",
    "这个",
    "那个",
    "我们",
    "他们",
    "什么",
    "怎么",
    "为什么",
    "如何",
    "就是",
    "还是",
    "但是",
    "因为",
    "所以",
    "没有",
    "然后",
    "已经",
    "以及",
    "或者",
    "这些",
    "那些",
    "一些",
    "相关",
    "关于",
    "时候",
];

/// Two-letter words that still discriminate in this workspace even though an
/// ASCII run shorter than three characters is otherwise dropped as noise. A
/// query like `chat.db 被锁` loses its most specific word without this list.
/// The tokens are kept verbatim (stemming a two-letter word can only damage
/// it), and indexing and querying both come through here, so they always agree.
pub(in crate::tools::memory) const SHORT_TOKEN_ALLOWLIST: &[&str] = &[
    "ai", "cd", "ci", "db", "fs", "gh", "go", "id", "io", "ip", "js", "kv", "md", "os", "pr",
    "ps", "py", "rg", "sh", "ts", "ui", "ux", "vm", "ws",
];

/// Words that mean the same thing across the two languages this workspace mixes.
///
/// Keys, titles and `repo` note headings are written in English (88% of entry
/// keys, 100% of note headings in the store), while a message is often Chinese.
/// Matching is exact token equality, so `记忆召回` and `memory recall` never met:
/// the same fact was obvious to an English question and invisible to a Chinese
/// one. Every member of a group expands to the others on **both** the indexing
/// and the query side, so the two vocabularies land in one space without
/// translating anything at query time.
///
/// Two rules keep this honest:
/// - English members are written as base forms (`score`, not `scoring`): the
///   aliases are pushed through the normal stemmer, and inflections already
///   meet their base form there.
/// - Only vocabulary that names a topic here. A group of vague words would buy
///   noise, not recall — and since both sides expand, a wrong pair is wrong in
///   both directions.
///
/// `every_term_belongs_to_one_group` keeps a term from silently joining two
/// groups.
pub(in crate::tools::memory) const TERM_GROUPS: &[&[&str]] = &[
    &["memory", "记忆"],
    &["recall", "回忆", "召回"],
    &["search", "搜索"],
    &["match", "匹配"],
    &["hint", "提示"],
    &["prompt", "提示词"],
    &["note", "笔记"],
    &["skill", "技能"],
    &["tool", "工具"],
    &["test", "测试"],
    &["build", "构建"],
    &["release", "发布"],
    &["render", "渲染"],
    &["panel", "面板"],
    &["window", "窗口"],
    &["theme", "主题"],
    &["color", "颜色"],
    &["model", "模型"],
    &["session", "会话"],
    &["turn", "轮次"],
    &["cache", "缓存"],
    &["config", "configuration", "配置"],
    &["error", "错误"],
    &["fix", "修复"],
    &["review", "审查", "评审"],
    &["plan", "计划"],
    &["file", "文件"],
    &["path", "路径"],
    &["script", "脚本"],
    &["server", "服务"],
    &["log", "日志"],
    &["timer", "定时器"],
    &["todo", "待办"],
    &["frontend", "前端"],
    &["backend", "后端"],
    &["db", "database", "数据库"],
    &["api", "接口"],
    &["query", "查询"],
    &["rank", "排序"],
    &["score", "打分"],
    &["confidence", "置信度"],
    &["importance", "重要性"],
    &["archive", "归档"],
    &["delete", "删除"],
    &["backup", "备份"],
    &["version", "版本"],
    &["install", "安装"],
    &["lock", "锁"],
    &["crash", "崩溃"],
    &["performance", "性能"],
    &["latency", "延迟"],
    &["stop", "停止"],
    &["clear", "清空", "清除"],
    &["message", "消息"],
    &["attachment", "附件"],
    &["image", "图片"],
    &["voice", "语音"],
    &["workspace", "工作区"],
    &["ui", "界面"],
    &["toolbar", "工具栏"],
    &["conversation", "对话"],
    &["agent", "代理"],
    &["parse", "解析"],
];

/// Map one lowercased word to its `TERM_GROUPS` index, if any.
pub(in crate::tools::memory) fn term_group_id(lower: &str) -> Option<usize> {
    static INDEX: std::sync::OnceLock<HashMap<&'static str, usize>> = std::sync::OnceLock::new();
    let index = INDEX.get_or_init(|| {
        let mut index: HashMap<&'static str, usize> = HashMap::new();
        for (id, group) in TERM_GROUPS.iter().enumerate() {
            for &term in *group {
                index.insert(term, id);
            }
        }
        index
    });
    index.get(lower).copied()
}

/// Canonical token for a `TERM_GROUPS` group: the group's first ASCII member,
/// normalized through `push_token` (so `memory` and `记忆` both collapse to one
/// token, preventing double-counting and false single-word phrase matches).
pub(in crate::tools::memory) fn term_group_canonical(id: usize) -> String {
    let group = TERM_GROUPS[id];
    let head = group.iter().find(|term| term.is_ascii()).copied().unwrap_or(group[0]);
    let mut out = Vec::with_capacity(1);
    push_token(&mut out, head);
    out.pop().unwrap_or_else(|| head.to_string())
}

/// One tokenizer for every matcher: lowercased, cut at real word boundaries by
/// jieba, English stemmed (Snowball), stopwords dropped, bilingual synonyms
/// mapped to one canonical concept per `TERM_GROUPS` entry, sorted and deduped.
///
/// Using one canonical token per concept ensures `"记忆召回"` produces 2 tokens
/// instead of 5, and a single word `"build"` never expands into a fake 2-token
/// phrase match.
pub(in crate::tools::memory) fn tokenize(text: &str) -> Vec<String> {
    let mut tokens = tokenize_multi(text);
    tokens.sort();
    tokens.dedup();
    tokens
}

/// `tokenize` keeping repeats (one canonical concept token per occurrence),
/// used by the TF-IDF scorer's `tf` and length normalizer.
pub(in crate::tools::memory) fn tokenize_multi(text: &str) -> Vec<String> {
    let mut tokens: Vec<String> = Vec::new();
    for token in jieba().tokenize(text, TokenizeMode::Default, true) {
        let word = token.word.trim();
        if word.is_empty() || !word.chars().any(|ch| ch.is_alphanumeric()) {
            continue;
        }
        let lower = word.to_lowercase();
        if TOKEN_STOPWORDS.contains(&lower.as_str()) {
            continue;
        }
        if let Some(group_id) = term_group_id(&lower) {
            tokens.push(term_group_canonical(group_id));
        } else {
            push_token(&mut tokens, &lower);
        }
    }
    tokens
}

/// Raw ordered tokens **without** `TERM_GROUPS` concept expansion, used by
/// `phrase_match` so a single word can never match a synthetic bigram.
pub(in crate::tools::memory) fn tokenize_raw_multi(text: &str) -> Vec<String> {
    let mut tokens: Vec<String> = Vec::new();
    for token in jieba().tokenize(text, TokenizeMode::Default, true) {
        let word = token.word.trim();
        if word.is_empty() || !word.chars().any(|ch| ch.is_alphanumeric()) {
            continue;
        }
        let lower = word.to_lowercase();
        push_token(&mut tokens, &lower);
    }
    tokens
}

/// One word → the token(s) it contributes.
///
/// Apart from the loop above only so that an alias takes exactly the same
/// stopword / length / stemming path as the word that pulled it in; a second
/// copy of these rules is how the two sides of a match drift apart.
pub(in crate::tools::memory) fn push_token(tokens: &mut Vec<String>, lower: &str) {
    if TOKEN_STOPWORDS.contains(&lower) {
        return;
    }
    if lower.chars().all(|ch| ch.is_ascii()) {
        if lower.chars().count() < 3 {
            if SHORT_TOKEN_ALLOWLIST.contains(&lower) {
                tokens.push(lower.to_string());
            }
            return;
        }
        tokens.push(stemmer().stem(lower).to_string());
    } else {
        tokens.push(lower.to_string());
    }
}

/// The embedded jieba dictionary costs a small cold-start load, so it lives
/// behind a `OnceLock` and is built on first use — not per request.
pub(in crate::tools::memory) fn jieba() -> &'static Jieba {
    static JIEBA: std::sync::OnceLock<Jieba> = std::sync::OnceLock::new();
    JIEBA.get_or_init(Jieba::new)
}

pub(in crate::tools::memory) fn stemmer() -> &'static Stemmer {
    static STEMMER: std::sync::OnceLock<Stemmer> = std::sync::OnceLock::new();
    STEMMER.get_or_init(|| Stemmer::create(Algorithm::English))
}

/// Jaccard similarity of two sets; both empty means "not similar" (0.0).
pub(in crate::tools::memory) fn jaccard(left: &HashSet<String>, right: &HashSet<String>) -> f64 {
    if left.is_empty() || right.is_empty() {
        return 0.0;
    }
    let intersection = left.intersection(right).count() as f64;
    let union = left.union(right).count() as f64;
    if union == 0.0 {
        0.0
    } else {
        intersection / union
    }
}

// ─── Parsing / serialization ─────────────────────────────────────────────────

pub(in crate::tools::memory) fn split_front_matter(content: &str) -> Option<(&str, &str)> {
    let content = content.trim_start_matches('\u{feff}');
    let rest = content
        .strip_prefix("---\n")
        .or_else(|| content.strip_prefix("---\r\n"))?;
    let end = rest.find("\n---")?;
    let frontmatter = &rest[..end];
    let body = rest[end + 4..]
        .trim_start_matches('\n')
        .trim_start_matches('\r')
        .trim();
    Some((frontmatter, body))
}

/// Parsed metadata and body of a legacy (`# key` + free text) memory note.
#[derive(Debug, Default)]
pub(in crate::tools::memory) struct LegacyNote {
    pub(in crate::tools::memory) title: Option<String>,
    pub(in crate::tools::memory) body: String,
    pub(in crate::tools::memory) tags: Vec<String>,
    pub(in crate::tools::memory) aliases: Vec<String>,
}

/// Strip a metadata line prefix case-insensitively, accepting ASCII `:` or full-width `：`.
fn strip_meta_prefix<'a>(line: &'a str, label: &str) -> Option<&'a str> {
    let (prefix, rest) = line
        .split_once(':')
        .or_else(|| line.split_once('：'))?;
    if prefix.trim().eq_ignore_ascii_case(label) {
        Some(rest.trim())
    } else {
        None
    }
}

/// Parse a legacy note: leading `# key`, optional `title:` line, body text, and
/// trailing `tags: a, b` / `aliases: a, b` lines (case-insensitive, ASCII or
/// full-width colon).
pub(in crate::tools::memory) fn parse_legacy_note(raw: &str) -> LegacyNote {
    let mut lines: Vec<&str> = raw.lines().collect();
    let mut title: Option<String> = None;
    let mut tags: Vec<String> = Vec::new();
    let mut aliases: Vec<String> = Vec::new();

    while let Some(first) = lines.first() {
        let trimmed = first.trim();
        if trimmed.is_empty() || trimmed.starts_with("# ") {
            lines.remove(0);
            continue;
        }
        if let Some(rest) = strip_meta_prefix(trimmed, "title") {
            if !rest.is_empty() {
                title = Some(rest.to_string());
            }
            lines.remove(0);
            continue;
        }
        break;
    }
    while let Some(last) = lines.last() {
        let trimmed = last.trim();
        if trimmed.is_empty() {
            lines.pop();
            continue;
        }
        if let Some(rest) = strip_meta_prefix(trimmed, "tags") {
            tags = split_tag_list(rest);
            lines.pop();
            continue;
        }
        if let Some(rest) = strip_meta_prefix(trimmed, "aliases") {
            aliases = split_tag_list(rest);
            lines.pop();
            continue;
        }
        if let Some(rest) = strip_meta_prefix(trimmed, "title") {
            if title.is_none() && !rest.is_empty() {
                title = Some(rest.to_string());
            }
            lines.pop();
            continue;
        }
        break;
    }

    LegacyNote {
        title,
        body: lines.join("\n").trim().to_string(),
        tags,
        aliases,
    }
}

/// Strip the legacy `# key` heading and the trailing `tags: a, b` /
/// `aliases: a, b` lines.
#[allow(dead_code)]
pub(in crate::tools::memory) fn legacy_body(raw: &str) -> (String, Vec<String>, Vec<String>) {
    let parsed = parse_legacy_note(raw);
    (parsed.body, parsed.tags, parsed.aliases)
}

/// `a, b, c` → `["a", "b", "c"]`: the one reader of a `tags:` / `aliases:`
/// list, so the two lines cannot learn different syntaxes.
pub(in crate::tools::memory) fn split_tag_list(rest: &str) -> Vec<String> {
    rest.split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect()
}

pub(in crate::tools::memory) fn system_time_to_rfc3339(time: std::time::SystemTime) -> String {
    let stamp: chrono::DateTime<chrono::Utc> = time.into();
    stamp.to_rfc3339()
}

/// Parse one evolution file, tolerating both the structured and the legacy
/// (`# key` + free text) format.
pub fn parse_evolution_entry(path: &Path) -> Option<EvolutionEntry> {
    let raw = fs::read_to_string(path).ok()?;
    let mtime = fs::metadata(path)
        .ok()
        .and_then(|meta| meta.modified().ok())
        .map(system_time_to_rfc3339)
        .unwrap_or_default();
    let file_key = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("fact")
        .to_string();

    let fallback_raw = if let Some((frontmatter, body)) = split_front_matter(&raw) {
        match serde_yaml::from_str::<EvolutionMeta>(frontmatter) {
            Ok(meta) if !meta.key.trim().is_empty() => {
                let body = body.trim().to_string();
                let summary = one_line(&body, EVOLUTION_SUMMARY_MAX);
                let title = if meta.title.trim().is_empty() {
                    first_sentence(&body)
                } else {
                    meta.title.clone()
                };
                let mut meta = meta;
                if meta.title.trim().is_empty() {
                    meta.title = title;
                }
                if meta.created_at.is_empty() {
                    meta.created_at = mtime.clone();
                }
                if meta.updated_at.is_empty() {
                    meta.updated_at = mtime;
                }
                if meta.evidence == 0 {
                    meta.evidence = 1;
                }
                if meta.importance == 0 {
                    meta.importance = 3;
                }
                if meta.confidence == 0 {
                    meta.confidence = 3;
                }
                if meta.source.is_empty() {
                    meta.source = "verified".to_string();
                }
                return Some(EvolutionEntry {
                    meta,
                    summary,
                    body,
                    path: Some(path.to_path_buf()),
                });
            }
            Ok(_) => {
                eprintln!(
                    "warning: evolution memory '{}' has empty key in front matter; falling back to body only",
                    path.display()
                );
                body
            }
            Err(err) => {
                eprintln!(
                    "warning: failed to parse YAML front matter of '{}': {err}; falling back to body only",
                    path.display()
                );
                body
            }
        }
    } else {
        raw.as_str()
    };

    // Legacy format: `# <key>\n\n<content>\ntags: a, b`.
    // When front matter was present but invalid, only its body is parsed so
    // raw YAML lines never leak into `entry.body`.
    let parsed = parse_legacy_note(fallback_raw);
    let body = parsed.body;
    let tags = parsed.tags;
    let aliases = parsed.aliases;
    if body.is_empty() {
        return None;
    }
    let is_auto = file_key.starts_with("conclusion-") || file_key.starts_with("auto-");
    let title = parsed.title.unwrap_or_else(|| first_sentence(&body));
    let summary = one_line(&body, EVOLUTION_SUMMARY_MAX);
    Some(EvolutionEntry {
        meta: EvolutionMeta {
            format_version: 0,
            key: file_key,
            title,
            kind: "fact".to_string(),
            tags,
            importance: if is_auto { 1 } else { 3 },
            confidence: if is_auto { 2 } else { 3 },
            contradictions: 0,
            last_conflict: None,
            last_conflict_at: None,
            evidence: 1,
            uses: 0,
            trace_hits: 0,
            trace_failed_hits: 0,
            pinned: false,
            source: if is_auto { "auto" } else { "verified" }.to_string(),
            created_at: mtime.clone(),
            updated_at: mtime,
            last_used_at: None,
            aliases,
        },
        summary,
        body,
        path: Some(path.to_path_buf()),
    })
}

/// Serialize one entry to the structured format.
pub fn evolution_entry_to_md(entry: &EvolutionEntry) -> String {
    let mut meta = entry.meta.clone();
    meta.format_version = EVOLUTION_FORMAT_VERSION;
    if meta.title.trim().is_empty() {
        meta.title = first_sentence(&entry.body);
    }
    let yaml = serde_yaml::to_string(&meta).unwrap_or_default();
    format!("---\n{}---\n\n{}\n", yaml, entry.body)
}

/// Write a memory file through the shared atomic primitive
/// (`workspace::write_atomic`): a crash never leaves half a document.
pub(in crate::tools::memory) fn write_atomic(path: &Path, content: &str) -> std::io::Result<()> {
    crate::workspace::write_atomic(path, content.as_bytes()).map(|_| ())
}

/// Rewrite every legacy file in the evolution directory once.
///
/// Called from the `memory` tool and from the panel command — never from the
/// prompt builder, which must stay free of filesystem writes so the cached
/// prompt prefix is byte-stable.
pub fn persist_evolution_migration(workspace_dir: &Path) -> usize {
    let dir = evolution_dir(workspace_dir);
    let Ok(entries) = fs::read_dir(&dir) else {
        return 0;
    };
    let mut migrated = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.ends_with(".md") || name.contains(".bak.") {
            continue;
        }
        let Some(parsed) = parse_evolution_entry(&path) else {
            continue;
        };
        if !parsed.needs_migration() {
            continue;
        }
        if write_atomic(&path, &evolution_entry_to_md(&parsed)).is_ok() {
            migrated += 1;
        }
    }
    migrated
}

// ─── Loading / ranking ───────────────────────────────────────────────────────
