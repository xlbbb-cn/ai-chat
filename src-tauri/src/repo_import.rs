//! Importing sub-agents and skills from two curated repositories, read from the
//! packaged site resources.
//!
//! The Skills panel and the Sub Agents panel each push a second-level page
//! (`src/components/ImportPage.tsx`) that lists what one source offers and
//! imports the checked entries into this workspace.
//!
//! | Source | Repository | What lands where |
//! |---|---|---|
//! | `agents` | `xlbbb-cn/agency-agents` | `<division>/<slug>.md` → `<app_data>/agents/<division>/<slug>.md` |
//! | `skills` | `xlbbb-cn/skill` | `**/SKILL.md` → `<workspace>/.data/skills/<folder>/skill.md`, plus its `scripts/` `references/` `assets/` |
//!
//! Only those two repositories are reachable: the source is one of two literal
//! strings, never a URL from the frontend, so the panel cannot be turned into a
//! general downloader.
//!
//! ## Where the bytes come from
//!
//! Neither `api.github.com` nor `raw.githubusercontent.com` is called — both
//! are rate limited or unreachable on plenty of networks. The Pages workflow
//! clones both repositories, runs `scripts/gen-import-index.py`, and publishes
//! under `https://xlbbb-cn.github.io/ai-chat/import/`:
//!
//! * `<source>/index.json` — every entry's id, name, description, group, size
//!   and (for skills) the sibling files it travels with;
//! * `<source>/<repository-relative path>` — the files themselves.
//!
//! A listing is therefore one static request, an import downloads only the
//! checked files, and the filtering / naming / size-cap rules live in the
//! packaging script, where the whole repository is visible. The app re-applies
//! the path checks and the size caps as a guard against a bad index.
//!
//! ## The cache
//!
//! The whole index (sibling file lists included) is cached in
//! `<app_data>/import-cache/<source>.json`. When the site cannot be reached the
//! listing answers from that cache with `stale: true`, and an import still
//! works; with no cache at all the error says the site has not published the
//! import resources yet.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::http::{build_http_client, APP_USER_AGENT};
use crate::AppState;

/// The Sub Agents source (`xlbbb-cn/agency-agents`).
pub const SOURCE_AGENTS: &str = "agents";
/// The Skills source (`xlbbb-cn/skill`).
pub const SOURCE_SKILLS: &str = "skills";

const AGENTS_REPO: &str = "xlbbb-cn/agency-agents";
const SKILLS_REPO: &str = "xlbbb-cn/skill";

/// Where the packaged import resources live: the GitHub Pages site built from
/// this repository by `.github/workflows/pages.yml`, whose
/// `scripts/gen-import-index.py` step writes `docs/site/import/`.
const SITE_BASE: &str = "https://xlbbb-cn.github.io/ai-chat";

/// The only sibling folders of a skill that are imported with it.
const SKILL_ASSET_DIRS: [&str; 3] = ["scripts", "references", "assets"];
/// Path segments that are never copied as a skill asset.
const SKILL_SKIPPED_SEGMENTS: [&str; 2] = ["node_modules", "__pycache__"];

/// Import limits for one skill's sibling files — the same numbers the packaging
/// script applies, kept here so a hand-edited index cannot turn one import into
/// a 70 MB download.
const MAX_SKILL_FILE_BYTES: u64 = 10 * 1024 * 1024;
const MAX_SKILL_TOTAL_BYTES: u64 = 32 * 1024 * 1024;
const MAX_SKILL_FILES: usize = 300;

/// Concurrent file requests. The site serves over HTTP/2 through one shared
/// client, so a skill with a few dozen assets stays quick.
const FETCH_CONCURRENCY: usize = 12;
const REQUEST_TIMEOUT_SECS: u64 = 60;

// ─── Wire types ──────────────────────────────────────────────────────────────

/// One row of the import picker.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ImportItem {
    /// Stable id: the repository-relative path of the definition file.
    pub id: String,
    /// The name the entry is installed under (frontmatter name when it has one).
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// Grouping key: the division (agents) or the top-level folder (skills).
    #[serde(default)]
    pub group: String,
    /// Repository-relative path — also the `id`.
    pub path: String,
    #[serde(default)]
    pub size: u64,
    /// Already present in this workspace / app data.
    #[serde(default)]
    pub installed: bool,
}

impl ImportItem {
    fn from_index(item: &IndexItem) -> Self {
        Self {
            id: item.id.clone(),
            name: item.name.clone(),
            description: item.description.clone(),
            group: item.group.clone(),
            path: item.path.clone(),
            size: item.size,
            installed: false,
        }
    }
}

/// What the second-level page lists.
#[derive(Debug, Clone, Serialize)]
pub struct ImportCatalog {
    pub source: String,
    pub repo: String,
    /// The source repository's head commit the site index was built from.
    pub commit: String,
    /// When the Pages workflow generated the index.
    pub generated_at: String,
    /// When this machine last read the index from the site.
    pub fetched_at: String,
    /// Served from the cache because the site could not be reached. The page
    /// says so instead of pretending it is fresh.
    pub stale: bool,
    pub items: Vec<ImportItem>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImportedItem {
    pub id: String,
    pub name: String,
    /// Where it landed: the agents-relative file, or the skill folder.
    pub path: String,
    /// Files written (the definition plus any sibling assets).
    pub files: usize,
    /// Sibling files left out by the size / count limits.
    pub skipped_files: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct SkippedItem {
    pub id: String,
    pub name: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct FailedItem {
    pub id: String,
    pub error: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ImportReport {
    pub imported: Vec<ImportedItem>,
    pub skipped: Vec<SkippedItem>,
    pub failed: Vec<FailedItem>,
}

// ─── The site index (written by scripts/gen-import-index.py) ────────────────

/// One sibling file of a skill, as the index names it: repository-relative, so
/// the site path is `<SITE_BASE>/import/<source>/<path>` like the definition.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct IndexFile {
    path: String,
    #[serde(default)]
    size: u64,
}

/// One entry of the index — the wire [`ImportItem`] plus the file list an
/// import needs.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct IndexItem {
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    group: String,
    #[serde(default)]
    path: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    files: Vec<IndexFile>,
}

/// `<SITE_BASE>/import/<source>/index.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct SiteIndex {
    #[serde(default)]
    source: String,
    #[serde(default)]
    repo: String,
    #[serde(default)]
    commit: String,
    #[serde(default)]
    generated_at: String,
    #[serde(default)]
    items: Vec<IndexItem>,
}

// ─── Cache file ──────────────────────────────────────────────────────────────

/// `<app_data>/import-cache/<source>.json`: the last index read from the site,
/// so a listing and an import still work when the site cannot be reached.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedIndex {
    index: SiteIndex,
    fetched_at: String,
}

fn cache_path(app_data: &Path, source: &str) -> PathBuf {
    app_data.join("import-cache").join(format!("{source}.json"))
}

fn read_cache(path: &Path) -> Option<CachedIndex> {
    let raw = fs::read_to_string(path).ok()?;
    let cache: CachedIndex = serde_json::from_str(&raw).ok()?;
    Some(CachedIndex {
        index: normalize_index(cache.index),
        fetched_at: cache.fetched_at,
    })
}

fn write_cache(path: &Path, cache: &CachedIndex) {
    let Ok(json) = serde_json::to_string_pretty(cache) else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = crate::workspace::write_atomic(path, json.as_bytes());
}

// ─── Source spec ─────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy)]
struct SourceSpec {
    key: &'static str,
    repo: &'static str,
}

fn spec_for(source: &str) -> Result<SourceSpec, String> {
    match source.trim() {
        SOURCE_AGENTS => Ok(SourceSpec {
            key: SOURCE_AGENTS,
            repo: AGENTS_REPO,
        }),
        SOURCE_SKILLS => Ok(SourceSpec {
            key: SOURCE_SKILLS,
            repo: SKILLS_REPO,
        }),
        other => Err(format!("Unknown import source '{other}'.")),
    }
}

fn app_data_dir(state: &State<'_, AppState>) -> PathBuf {
    state
        .agents_config_path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

// ─── Path helpers ────────────────────────────────────────────────────────────

fn parent_of(path: &str) -> &str {
    match path.rsplit_once('/') {
        Some((dir, _)) => dir,
        None => "",
    }
}

fn file_name_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn first_segment(path: &str) -> &str {
    path.split('/').next().unwrap_or("")
}

fn is_skipped_segment(segment: &str) -> bool {
    segment.starts_with('.')
        || SKILL_SKIPPED_SEGMENTS
            .iter()
            .any(|skip| skip.eq_ignore_ascii_case(segment))
}

fn stem(path: &str) -> String {
    let name = file_name_of(path);
    match name.rsplit_once('.') {
        Some((stem, _)) => stem.to_string(),
        None => name.to_string(),
    }
}

/// The folder name a skill falls back to when neither the index nor its
/// frontmatter names it. Generic containers at the tail (`skills`, `skill`,
/// `agent-harness`) are stepped over so `…/qgis/skills/SKILL.md` is `qgis`.
fn derived_skill_name(path: &str) -> String {
    let mut segments: Vec<&str> = parent_of(path)
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect();
    while let Some(last) = segments.last() {
        let lower = last.to_ascii_lowercase();
        if matches!(lower.as_str(), "skill" | "skills" | "agent-harness") {
            segments.pop();
        } else {
            break;
        }
    }
    segments
        .last()
        .map(|name| name.to_string())
        .unwrap_or_else(|| "skill".to_string())
}

// ─── Frontmatter ─────────────────────────────────────────────────────────────

fn yaml_scalar(value: &serde_yaml::Value) -> Option<String> {
    match value {
        serde_yaml::Value::String(text) => Some(text.clone()),
        serde_yaml::Value::Number(number) => Some(number.to_string()),
        serde_yaml::Value::Bool(flag) => Some(flag.to_string()),
        serde_yaml::Value::Sequence(items) => {
            let parts: Vec<String> = items.iter().filter_map(yaml_scalar).collect();
            if parts.is_empty() {
                None
            } else {
                Some(parts.join(" "))
            }
        }
        _ => None,
    }
}

fn yaml_field(map: &serde_yaml::Mapping, key: &str) -> Option<String> {
    map.get(serde_yaml::Value::String(key.to_string()))
        .and_then(yaml_scalar)
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty())
}

fn yaml_list(map: &serde_yaml::Mapping, key: &str) -> Vec<String> {
    match map.get(serde_yaml::Value::String(key.to_string())) {
        Some(serde_yaml::Value::Sequence(items)) => items
            .iter()
            .filter_map(yaml_scalar)
            .map(|text| text.trim().to_string())
            .filter(|text| !text.is_empty())
            .collect(),
        Some(serde_yaml::Value::String(text)) => text
            .split(',')
            .map(|part| part.trim().to_string())
            .filter(|part| !part.is_empty())
            .collect(),
        _ => Vec::new(),
    }
}

/// Split `---` frontmatter off a markdown document, tolerating its absence.
fn split_frontmatter(text: &str) -> (Option<&str>, &str) {
    let content = text.trim_start_matches('\u{feff}');
    let Some(rest) = content
        .strip_prefix("---\n")
        .or_else(|| content.strip_prefix("---\r\n"))
    else {
        return (None, content);
    };
    match rest.find("\n---") {
        Some(end) => (
            Some(&rest[..end]),
            rest[end + 4..]
                .trim_start_matches(|c| c == '\n' || c == '\r')
                .trim(),
        ),
        None => (None, content),
    }
}

fn first_line(body: &str) -> String {
    body.lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#'))
        .unwrap_or("")
        .chars()
        .take(200)
        .collect()
}

/// Read a skill out of its `SKILL.md`, falling back to a lenient read when the
/// strict parser refuses the frontmatter.
///
/// The repository is a community collection: a `description` written as a list,
/// an unquoted colon in a scalar — the strict parser (which the panel's own
/// files always satisfy) rejects those, and refusing the whole skill over a
/// stray colon would leave the import with holes. Only the fields this app
/// models are read; anything else in the frontmatter is dropped, because the
/// file is rewritten through [`crate::skills::skill_to_md`] anyway.
fn skill_from_text(text: &str, fallback_name: &str) -> crate::skills::Skill {
    let fallback = fallback_name.trim();
    if let Ok(mut skill) = crate::skills::parse_skill_md(text) {
        if skill.name.trim().is_empty() {
            skill.name = fallback.to_string();
        }
        return skill;
    }

    let (frontmatter, body) = split_frontmatter(text);
    let map = frontmatter
        .and_then(|raw| serde_yaml::from_str::<serde_yaml::Value>(raw).ok())
        .and_then(|value| match value {
            serde_yaml::Value::Mapping(map) => Some(map),
            _ => None,
        })
        .unwrap_or_default();

    crate::skills::Skill {
        name: yaml_field(&map, "name").unwrap_or_else(|| fallback.to_string()),
        description: yaml_field(&map, "description").unwrap_or_else(|| first_line(body)),
        version: yaml_field(&map, "version"),
        author: yaml_field(&map, "author"),
        allowed_commands: yaml_list(&map, "allowed-commands"),
        allowed_tools: yaml_list(&map, "allowed-tools"),
        context: yaml_field(&map, "context"),
        agent: yaml_field(&map, "agent"),
        license: yaml_field(&map, "license"),
        source_memory: yaml_list(&map, "source-memory"),
        system_prompt: body.trim().to_string(),
    }
}

/// Turn a declared skill name into one [`crate::skills::validate_skill_name`]
/// accepts: whitespace becomes `-`, anything else outside the allowed set is
/// dropped, and a name that still fails falls back to a slug of itself.
///
/// An empty result means there is nothing usable at all — the caller reports
/// the item as failed instead of guessing a folder.
pub(crate) fn sanitize_skill_name(raw: &str) -> String {
    let mut cleaned = String::new();
    for ch in raw.trim().chars() {
        if ch.is_alphanumeric() || matches!(ch, '-' | '_' | '.') {
            if ch == '-' && cleaned.ends_with('-') {
                continue;
            }
            cleaned.push(ch);
        } else if ch.is_whitespace() && !cleaned.is_empty() && !cleaned.ends_with('-') {
            cleaned.push('-');
        }
    }
    let cleaned = cleaned.trim_matches(['-', '.']).to_string();
    if crate::skills::validate_skill_name(&cleaned).is_ok() {
        return cleaned;
    }
    let slug = crate::util::slugify(raw, 60);
    if crate::skills::validate_skill_name(&slug).is_ok() {
        return slug;
    }
    String::new()
}

// ─── The site ────────────────────────────────────────────────────────────────

fn site_index_url(source: &str) -> String {
    format!("{SITE_BASE}/import/{source}/index.json")
}

fn site_file_url(source: &str, path: &str) -> String {
    format!("{SITE_BASE}/import/{source}/{path}")
}

async fn fetch_bytes(client: &reqwest::Client, url: &str) -> Result<Vec<u8>, String> {
    let response = client
        .get(url)
        .header(reqwest::header::USER_AGENT, APP_USER_AGENT)
        .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
        .send()
        .await
        .map_err(|e| format!("Could not reach {url}: {e}"))?;
    let status = response.status();
    if !status.is_success() {
        if status == reqwest::StatusCode::NOT_FOUND {
            return Err(format!(
                "{url} returned 404 — the Pages workflow has not published the import resources yet"
            ));
        }
        return Err(format!("{url} returned HTTP {status}"));
    }
    response
        .bytes()
        .await
        .map(|bytes| bytes.to_vec())
        .map_err(|e| format!("Could not read {url}: {e}"))
}

/// An index written by an older script may miss the derived fields; fill them
/// in instead of showing blank rows.
fn normalize_index(mut index: SiteIndex) -> SiteIndex {
    for item in &mut index.items {
        if item.id.trim().is_empty() {
            item.id = item.path.clone();
        }
        if item.path.trim().is_empty() {
            item.path = item.id.clone();
        }
        if item.group.trim().is_empty() {
            item.group = first_segment(&item.path).to_string();
        }
    }
    index
}

async fn fetch_index(client: &reqwest::Client, source: &str) -> Result<SiteIndex, String> {
    let url = site_index_url(source);
    let bytes = fetch_bytes(client, &url).await?;
    let index: SiteIndex = serde_json::from_slice(&bytes)
        .map_err(|e| format!("Could not parse the import index at {url}: {e}"))?;
    Ok(normalize_index(index))
}

fn installed_skill_names(skills_root: &Path) -> HashSet<String> {
    let mut names = HashSet::new();
    for (folder, skill_file) in crate::skills::scan_skill_dirs(skills_root) {
        names.insert(folder.to_lowercase());
        if let Ok(content) = fs::read_to_string(&skill_file) {
            if let Ok(skill) = crate::skills::parse_skill_md(&content) {
                let declared = skill.name.trim();
                if !declared.is_empty() {
                    names.insert(declared.to_lowercase());
                }
            }
        }
    }
    names
}

fn mark_installed(
    items: &mut [ImportItem],
    source: &str,
    workspace_dir: &Path,
    agents_config_path: &Path,
) {
    if source == SOURCE_AGENTS {
        let root = crate::agents::files::agents_root(agents_config_path);
        for item in items {
            item.installed = root.join(&item.path).is_file();
        }
    } else {
        let installed = installed_skill_names(&crate::workspace::skills_root(workspace_dir));
        for item in items {
            item.installed = installed.contains(&item.name.to_lowercase());
        }
    }
}

// ─── Writing ─────────────────────────────────────────────────────────────────

/// Keep the previous file next to the new one (`<name>.bak.<n>`), the same
/// convention the tool layer and `skills::write_skill_with_backup` use.
fn backup_existing(path: &Path) -> Result<(), String> {
    if !path.is_file() {
        return Ok(());
    }
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return Ok(());
    };
    for counter in 1..=999u32 {
        let candidate = path.with_file_name(format!("{name}.bak.{counter}"));
        if !candidate.exists() {
            return fs::copy(path, candidate)
                .map(|_| ())
                .map_err(|e| e.to_string());
        }
    }
    Ok(())
}

/// Write a file, overwriting whatever is there. An unchanged file is left
/// untouched (no `.bak.N` clutter on a re-import of the same revision).
fn write_replacing(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Ok(existing) = fs::read(path) {
        if existing == bytes {
            return Ok(());
        }
        backup_existing(path)?;
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    crate::workspace::write_atomic(path, bytes)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Reject a sibling path that could escape the skill folder, or that is not one
/// of `scripts/…`, `references/…`, `assets/…`.
fn safe_relative(relative: &str) -> Option<String> {
    let normalized = relative.replace('\\', "/");
    let mut parts = Vec::new();
    for segment in normalized.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." || segment.contains(':') {
            return None;
        }
        if is_skipped_segment(segment) {
            return None;
        }
        parts.push(segment);
    }
    if parts.len() < 2 {
        return None;
    }
    if !SKILL_ASSET_DIRS
        .iter()
        .any(|dir| dir.eq_ignore_ascii_case(parts[0]))
    {
        return None;
    }
    Some(parts.join("/"))
}

/// The folder that already holds this skill identity: the same-name folder when
/// there is one, otherwise the folder whose frontmatter declares the name (a
/// zip-style folder such as `gracker-writing-main`). Writing into it keeps one
/// folder per identity instead of leaving a ghost entry behind.
fn existing_skill_folder(root: &Path, name: &str) -> Option<String> {
    if crate::skills::find_skill_file(&root.join(name)).is_some() {
        return Some(name.to_string());
    }
    for (folder, skill_file) in crate::skills::scan_skill_dirs(root) {
        let Ok(content) = fs::read_to_string(&skill_file) else {
            continue;
        };
        let Ok(skill) = crate::skills::parse_skill_md(&content) else {
            continue;
        };
        if skill.name.trim() == name {
            return Some(folder);
        }
    }
    None
}

// ─── Import: agents ──────────────────────────────────────────────────────────

async fn import_agent(
    client: &reqwest::Client,
    source: &str,
    item: &IndexItem,
    root: &Path,
) -> Result<ImportedItem, String> {
    let relative = crate::agents::files::normalize_relative(&item.path)?;
    let bytes = fetch_bytes(client, &site_file_url(source, &item.path)).await?;
    let text = String::from_utf8(bytes.clone())
        .map_err(|_| format!("{} is not UTF-8 text", item.path))?;
    let definition = crate::agents::files::parse_agent_md(&text)
        .map_err(|err| format!("{}: {err}", item.path))?;
    let name = if definition.name.trim().is_empty() {
        if item.name.trim().is_empty() {
            stem(&item.path)
        } else {
            item.name.trim().to_string()
        }
    } else {
        definition.name.trim().to_string()
    };

    let target = root.join(&relative);
    crate::agents::files::ensure_inside(root, &target)?;
    write_replacing(&target, &bytes)?;

    Ok(ImportedItem {
        id: item.path.clone(),
        name,
        path: relative,
        files: 1,
        skipped_files: 0,
    })
}

// ─── Import: skills ──────────────────────────────────────────────────────────

/// Download the sibling files of one skill and write them under `target`.
/// Returns `(written, skipped)`; skipped counts the size/count-limit rejects
/// and the files that could not be downloaded.
async fn fetch_siblings(
    client: &reqwest::Client,
    source: &str,
    siblings: &[IndexFile],
    skill_dir: &str,
    target: &Path,
) -> (usize, usize) {
    // The repository root is never treated as a skill folder: the packaging
    // script gives a top-level SKILL.md no siblings for the same reason.
    if skill_dir.is_empty() {
        return (0, siblings.len());
    }

    let mut selected: Vec<(String, String)> = Vec::new();
    let mut skipped = 0usize;
    let mut budget = MAX_SKILL_TOTAL_BYTES;
    for file in siblings {
        let relative = match file
            .path
            .strip_prefix(skill_dir)
            .and_then(|rest| rest.strip_prefix('/'))
        {
            Some(rest) => rest.to_string(),
            None => {
                skipped += 1;
                continue;
            }
        };
        let Some(safe) = safe_relative(&relative) else {
            skipped += 1;
            continue;
        };
        if selected.len() >= MAX_SKILL_FILES
            || file.size > MAX_SKILL_FILE_BYTES
            || file.size > budget
        {
            skipped += 1;
            continue;
        }
        budget = budget.saturating_sub(file.size);
        selected.push((file.path.clone(), safe));
    }

    let downloads = selected.into_iter().map(|(path, relative)| {
        let client = client.clone();
        let url = site_file_url(source, &path);
        async move {
            let result = fetch_bytes(&client, &url).await;
            (relative, result)
        }
    });
    let mut stream = futures_util::stream::iter(downloads).buffer_unordered(FETCH_CONCURRENCY);
    let mut written = 0usize;
    while let Some((relative, result)) = stream.next().await {
        match result {
            Ok(bytes) => match write_replacing(&target.join(&relative), &bytes) {
                Ok(()) => written += 1,
                Err(_) => skipped += 1,
            },
            Err(_) => skipped += 1,
        }
    }
    (written, skipped)
}

async fn import_skill(
    client: &reqwest::Client,
    source: &str,
    item: &IndexItem,
    skills_root: &Path,
    workspace_dir: &Path,
) -> Result<ImportedItem, String> {
    let bytes = fetch_bytes(client, &site_file_url(source, &item.path)).await?;
    let text = String::from_utf8(bytes)
        .map_err(|_| format!("{} is not UTF-8 text", item.path))?;
    let fallback = if item.name.trim().is_empty() {
        derived_skill_name(&item.path)
    } else {
        item.name.trim().to_string()
    };
    let mut skill = skill_from_text(&text, &fallback);
    let name = sanitize_skill_name(&skill.name);
    if name.is_empty() {
        return Err(format!("{}: no usable skill name", item.path));
    }
    crate::skills::validate_skill_name(&name)?;
    skill.name = name.clone();

    let folder = existing_skill_folder(skills_root, &name).unwrap_or_else(|| name.clone());
    let dir = skills_root.join(&folder);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    let markdown = crate::skills::skill_to_md(&skill)?;
    write_replacing(&dir.join("skill.md"), markdown.as_bytes())?;

    let skill_dir = parent_of(&item.path);
    let (written, skipped_files) =
        fetch_siblings(client, source, &item.files, skill_dir, &dir).await;

    crate::skills::mark_skill_source(workspace_dir, &name, crate::skills::SKILL_SOURCE_USER);
    Ok(ImportedItem {
        id: item.path.clone(),
        name,
        path: folder,
        files: 1 + written,
        skipped_files,
    })
}

// ─── Commands ────────────────────────────────────────────────────────────────

fn repo_label(from_index: &str, fallback: &str) -> String {
    let trimmed = from_index.trim();
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.to_string()
    }
}

/// List what one source offers, with the `installed` flag of this machine.
pub(crate) async fn list_import_catalog(
    state: State<'_, AppState>,
    source: String,
) -> Result<ImportCatalog, String> {
    let spec = spec_for(&source)?;
    let app_data = app_data_dir(&state);
    let agents_config_path = state.agents_config_path.clone();
    let workspace_dir = crate::util::lock_recover(&state.workspace_dir).clone();
    let path = cache_path(&app_data, spec.key);
    let cached = read_cache(&path);
    let client = build_http_client()?;

    match fetch_index(&client, spec.key).await {
        Ok(index) => {
            let fetched_at = chrono::Utc::now().to_rfc3339();
            write_cache(
                &path,
                &CachedIndex {
                    index: index.clone(),
                    fetched_at: fetched_at.clone(),
                },
            );
            let mut items: Vec<ImportItem> =
                index.items.iter().map(ImportItem::from_index).collect();
            mark_installed(&mut items, spec.key, &workspace_dir, &agents_config_path);
            Ok(ImportCatalog {
                source: spec.key.to_string(),
                repo: repo_label(&index.repo, spec.repo),
                commit: index.commit,
                generated_at: index.generated_at,
                fetched_at,
                stale: false,
                items,
            })
        }
        Err(err) => match cached.filter(|cache| !cache.index.items.is_empty()) {
            Some(cache) => {
                let mut items: Vec<ImportItem> = cache
                    .index
                    .items
                    .iter()
                    .map(ImportItem::from_index)
                    .collect();
                mark_installed(&mut items, spec.key, &workspace_dir, &agents_config_path);
                Ok(ImportCatalog {
                    source: spec.key.to_string(),
                    repo: repo_label(&cache.index.repo, spec.repo),
                    commit: cache.index.commit,
                    generated_at: cache.index.generated_at,
                    fetched_at: cache.fetched_at,
                    stale: true,
                    items,
                })
            }
            None => Err(err),
        },
    }
}

/// Import the checked entries. One entry failing never stops the others: every
/// outcome lands in the report the page shows.
pub(crate) async fn import_catalog_items(
    state: State<'_, AppState>,
    source: String,
    items: Vec<String>,
) -> Result<ImportReport, String> {
    let spec = spec_for(&source)?;
    let mut report = ImportReport::default();
    if items.is_empty() {
        return Ok(report);
    }

    let app_data = app_data_dir(&state);
    let agents_config_path = state.agents_config_path.clone();
    let workspace_dir = crate::util::lock_recover(&state.workspace_dir).clone();
    let client = build_http_client()?;

    // The index lists each skill's sibling files; when the site refuses, the
    // listing that produced the page already cached it.
    let index = match fetch_index(&client, spec.key).await {
        Ok(index) => index,
        Err(err) => match read_cache(&cache_path(&app_data, spec.key)) {
            Some(cache) if !cache.index.items.is_empty() => cache.index,
            _ => return Err(err),
        },
    };
    let by_id: HashMap<&str, &IndexItem> = index
        .items
        .iter()
        .map(|item| (item.id.as_str(), item))
        .collect();

    let mut requested: Vec<String> = Vec::new();
    let mut seen_ids: HashSet<String> = HashSet::new();
    for id in items {
        if seen_ids.insert(id.clone()) {
            requested.push(id);
        }
    }

    if spec.key == SOURCE_AGENTS {
        let root = crate::agents::files::agents_root(&agents_config_path);
        for id in &requested {
            let Some(item) = by_id.get(id.as_str()) else {
                report.skipped.push(SkippedItem {
                    id: id.clone(),
                    name: String::new(),
                    reason: "not in the index".to_string(),
                });
                continue;
            };
            match import_agent(&client, spec.key, item, &root).await {
                Ok(entry) => report.imported.push(entry),
                Err(error) => report.failed.push(FailedItem {
                    id: id.clone(),
                    error,
                }),
            }
        }
        if !report.imported.is_empty() {
            // Rebuild `agents/index.yaml` so the new files show up in the
            // roster (discovered agents start disabled, like any other).
            if let Err(error) = crate::agents::refresh_agent_index_core(&agents_config_path) {
                report.failed.push(FailedItem {
                    id: String::new(),
                    error,
                });
            }
        }
    } else {
        let skills_root = crate::workspace::skills_root(&workspace_dir);
        let mut written_names: HashSet<String> = HashSet::new();
        for id in &requested {
            let Some(item) = by_id.get(id.as_str()) else {
                report.skipped.push(SkippedItem {
                    id: id.clone(),
                    name: String::new(),
                    reason: "not in the index".to_string(),
                });
                continue;
            };
            match import_skill(&client, spec.key, item, &skills_root, &workspace_dir).await {
                Ok(entry) => {
                    if written_names.insert(entry.name.to_lowercase()) {
                        report.imported.push(entry);
                    } else {
                        report.skipped.push(SkippedItem {
                            id: id.clone(),
                            name: entry.name,
                            reason: "duplicate name".to_string(),
                        });
                    }
                }
                Err(error) => report.failed.push(FailedItem {
                    id: id.clone(),
                    error,
                }),
            }
        }
    }

    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index_item(path: &str, name: &str) -> IndexItem {
        IndexItem {
            id: path.to_string(),
            name: name.to_string(),
            description: String::new(),
            group: String::new(),
            path: path.to_string(),
            size: 0,
            files: Vec::new(),
        }
    }

    #[test]
    fn index_parsing_reads_the_json_the_script_writes() {
        let json = r#"{
          "source": "skills",
          "repo": "xlbbb-cn/skill",
          "commit": "abc123",
          "generated_at": "2026-12-20T00:00:00Z",
          "items": [
            {
              "id": "skills/caveman/SKILL.md",
              "name": "caveman",
              "description": "Speak plainly.",
              "group": "skills",
              "path": "skills/caveman/SKILL.md",
              "size": 120,
              "files": [
                { "path": "skills/caveman/scripts/run.py", "size": 10 }
              ]
            }
          ]
        }"#;
        let index = normalize_index(serde_json::from_str::<SiteIndex>(json).expect("index"));
        assert_eq!(index.commit, "abc123");
        assert_eq!(index.items.len(), 1);
        assert_eq!(
            index.items[0].files[0].path,
            "skills/caveman/scripts/run.py"
        );

        let wire = ImportItem::from_index(&index.items[0]);
        assert_eq!(wire.id, "skills/caveman/SKILL.md");
        assert_eq!(wire.name, "caveman");
        assert_eq!(wire.description, "Speak plainly.");
        assert_eq!(wire.group, "skills");
        assert_eq!(wire.size, 120);
        assert!(!wire.installed);
    }

    #[test]
    fn normalize_index_fills_in_what_an_older_index_may_lack() {
        let index = normalize_index(SiteIndex {
            source: "agents".to_string(),
            repo: String::new(),
            commit: String::new(),
            generated_at: String::new(),
            items: vec![index_item("engineering/code-reviewer.md", "Reviewer")],
        });
        assert_eq!(index.items[0].id, "engineering/code-reviewer.md");
        assert_eq!(index.items[0].group, "engineering");
    }

    #[test]
    fn derived_skill_names_step_over_generic_containers() {
        assert_eq!(derived_skill_name("skills/caveman/SKILL.md"), "caveman");
        assert_eq!(derived_skill_name("skills/foo/foo/SKILL.md"), "foo");
        assert_eq!(
            derived_skill_name(
                "skills/cli-anything/QGIS/agent-harness/cli_anything/qgis/skills/SKILL.md"
            ),
            "qgis"
        );
        assert_eq!(
            derived_skill_name("skills/outer/skills/handdraw-style-prompter/SKILL.md"),
            "handdraw-style-prompter"
        );
        assert_eq!(derived_skill_name("SKILL.md"), "skill");
    }

    #[test]
    fn sanitize_skill_name_repairs_what_the_validator_rejects() {
        assert_eq!(sanitize_skill_name("cy-carousel"), "cy-carousel");
        assert_eq!(sanitize_skill_name("  PPT Generator  "), "PPT-Generator");
        assert_eq!(sanitize_skill_name("天气 工具"), "天气-工具");
        assert_eq!(sanitize_skill_name("a/b:c"), "abc");
        assert_eq!(sanitize_skill_name("..."), "");
        assert_eq!(sanitize_skill_name("   "), "");
        assert_eq!(sanitize_skill_name("x..y"), "x-y");
    }

    #[test]
    fn skill_from_text_reads_a_strict_document() {
        let text = "---\nname: cy-carousel\ndescription: 图文轮播\nauthor: me\n---\n\n# Body\n\nText.\n";
        let skill = skill_from_text(text, "fallback");
        assert_eq!(skill.name, "cy-carousel");
        assert_eq!(skill.description, "图文轮播");
        assert_eq!(skill.author.as_deref(), Some("me"));
        assert_eq!(skill.system_prompt, "# Body\n\nText.");
    }

    #[test]
    fn skill_from_text_falls_back_when_the_frontmatter_is_not_strict() {
        // A description written as a list is refused by the strict parser.
        let text = "---\nname: manimgl\ndescription:\n  - first\n  - second\n---\n\nBody text.\n";
        let skill = skill_from_text(text, "fallback");
        assert_eq!(skill.name, "manimgl");
        assert_eq!(skill.description, "first second");
        assert_eq!(skill.system_prompt, "Body text.");

        // No frontmatter at all: the body is the prompt, the folder names it.
        let plain = "# 一个没有 frontmatter 的技能\n\n做点什么。\n";
        let skill = skill_from_text(plain, "folder-name");
        assert_eq!(skill.name, "folder-name");
        assert_eq!(skill.system_prompt, plain.trim());
        assert_eq!(skill.description, "做点什么。");
    }

    #[test]
    fn safe_relative_only_allows_the_three_asset_folders() {
        assert_eq!(
            safe_relative("scripts/run.py"),
            Some("scripts/run.py".to_string())
        );
        assert_eq!(
            safe_relative("assets/fonts/a.ttf"),
            Some("assets/fonts/a.ttf".to_string())
        );
        assert_eq!(
            safe_relative("references/a/b.md"),
            Some("references/a/b.md".to_string())
        );
        assert_eq!(safe_relative("README.md"), None);
        assert_eq!(safe_relative("scripts/../../evil.py"), None);
        assert_eq!(safe_relative("scripts/.hidden"), None);
        assert_eq!(safe_relative("scripts/node_modules/a.js"), None);
        assert_eq!(safe_relative("gallery/a.png"), None);
    }

    #[test]
    fn cache_round_trips_through_the_app_data_folder() {
        let root = std::env::temp_dir().join(format!(
            "rabbit-chat-studio-import-{}",
            uuid::Uuid::new_v4()
        ));
        let path = cache_path(&root, SOURCE_SKILLS);
        let mut item = index_item("skills/caveman/SKILL.md", "caveman");
        item.description = "speak plainly".to_string();
        item.group = "skills".to_string();
        item.size = 12;
        item.files.push(IndexFile {
            path: "skills/caveman/scripts/run.py".to_string(),
            size: 10,
        });
        let cache = CachedIndex {
            index: SiteIndex {
                source: SOURCE_SKILLS.to_string(),
                repo: SKILLS_REPO.to_string(),
                commit: "abc123".to_string(),
                generated_at: "2026-01-01T00:00:00Z".to_string(),
                items: vec![item],
            },
            fetched_at: "2026-01-02T00:00:00Z".to_string(),
        };
        write_cache(&path, &cache);
        let loaded = read_cache(&path).expect("cache file");
        assert_eq!(loaded.index.commit, "abc123");
        assert_eq!(loaded.fetched_at, "2026-01-02T00:00:00Z");
        assert_eq!(loaded.index.items.len(), 1);
        assert_eq!(loaded.index.items[0].name, "caveman");
        assert_eq!(
            loaded.index.items[0].files[0].path,
            "skills/caveman/scripts/run.py"
        );
        let _ = fs::remove_dir_all(&root);
    }
}
