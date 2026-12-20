//! Importing sub-agents and skills from two curated GitHub repositories.
//!
//! The Skills panel and the Sub Agents panel each push a second-level page
//! (`src/components/ImportPage.tsx`) that lists what one repository offers and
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
//! ## Cost and the cache
//!
//! `api.github.com` allows 60 unauthenticated requests per hour per IP, so a
//! listing spends exactly **one** API call (the recursive tree) and reads every
//! file body from `raw.githubusercontent.com`, which is outside that quota. The
//! result is cached per tree sha in `<app_data>/import-cache/<source>.json`:
//! an unchanged repository costs one API call and zero body reads, and a
//! rate-limited or offline listing still answers from the cache (`stale: true`)
//! — including the file list the import needs to resolve a skill's sibling
//! files.
//!
//! The Simplified-Chinese interface routes bodies through `gh-proxy.com` first
//! and the direct URL second (same rule as the update download in `update.rs`);
//! the API call itself is never mirrored.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::http::{build_http_client, APP_USER_AGENT};
use crate::update::{api_error_message, is_mirror_locale};
use crate::AppState;

/// The Sub Agents source (`xlbbb-cn/agency-agents`).
pub const SOURCE_AGENTS: &str = "agents";
/// The Skills source (`xlbbb-cn/skill`).
pub const SOURCE_SKILLS: &str = "skills";

const AGENTS_REPO: &str = "xlbbb-cn/agency-agents";
const SKILLS_REPO: &str = "xlbbb-cn/skill";
const BRANCH: &str = "main";

const RAW_PREFIX: &str = "https://raw.githubusercontent.com/";
const GH_PROXY_PREFIX: &str = "https://gh-proxy.com/";

/// Top-level folders of the agents repository that hold no agent definition —
/// the same set `divisions.json` documents as `NON_DIVISION_DIRS`.
const AGENT_NON_DIVISION_DIRS: [&str; 5] = [
    "integrations",
    "strategy",
    "examples",
    "scripts",
    ".github",
];

/// The only sibling folders of a skill that are imported with it.
const SKILL_ASSET_DIRS: [&str; 3] = ["scripts", "references", "assets"];
/// Folders that never hold a skill of their own (the repository's template and
/// its CI configuration).
const SKILL_SKIPPED_DIRS: [&str; 2] = ["_template", ".github"];
/// Path segments that are never copied as a skill asset.
const SKILL_SKIPPED_SEGMENTS: [&str; 2] = ["node_modules", "__pycache__"];

/// Import limits for one skill's sibling files. A handful of skills in the
/// repository carry multi-megabyte fonts or videos; those are counted as
/// skipped instead of turning one import into a 70 MB download.
const MAX_SKILL_FILE_BYTES: u64 = 10 * 1024 * 1024;
const MAX_SKILL_TOTAL_BYTES: u64 = 32 * 1024 * 1024;
const MAX_SKILL_FILES: usize = 300;

/// Concurrent body requests. `raw.githubusercontent.com` is CDN-served and the
/// shared client multiplexes over one HTTP/2 connection, so a listing of the
/// 493 skill documents stays in the low seconds.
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

/// One blob of the repository tree the import may need.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ImportTreeFile {
    pub path: String,
    #[serde(default)]
    pub size: u64,
}

/// What the second-level page lists.
#[derive(Debug, Clone, Serialize)]
pub struct ImportCatalog {
    pub source: String,
    pub repo: String,
    pub branch: String,
    pub tree_sha: String,
    pub fetched_at: String,
    /// Served from the cache because the API could not be reached (rate limit,
    /// offline). The page says so instead of pretending it is fresh.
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

// ─── Cache file ──────────────────────────────────────────────────────────────

/// `<app_data>/import-cache/<source>.json` — the last listing plus the pruned
/// tree it was built from, so an import can resolve a skill's sibling files
/// without another API call.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedCatalog {
    source: String,
    repo: String,
    tree_sha: String,
    fetched_at: String,
    #[serde(default)]
    items: Vec<ImportItem>,
    #[serde(default)]
    files: Vec<ImportTreeFile>,
}

fn cache_path(app_data: &Path, source: &str) -> PathBuf {
    app_data.join("import-cache").join(format!("{source}.json"))
}

fn read_cache(path: &Path) -> Option<CachedCatalog> {
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

fn write_cache(path: &Path, cache: &CachedCatalog) {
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

fn depth(path: &str) -> usize {
    path.matches('/').count()
}

fn is_skipped_segment(segment: &str) -> bool {
    segment.starts_with('.')
        || SKILL_SKIPPED_SEGMENTS
            .iter()
            .any(|skip| skip.eq_ignore_ascii_case(segment))
}

// ─── Tree → candidates ───────────────────────────────────────────────────────

/// `engineering/code-reviewer.md` is an agent; `README.md` and everything under
/// the repository's tooling folders is not.
fn is_agent_file(path: &str) -> bool {
    if !path.to_ascii_lowercase().ends_with(".md") {
        return false;
    }
    let mut segments = path.split('/');
    let Some(division) = segments.next() else {
        return false;
    };
    // A root-level file is a document (README, CONTRIBUTING, …), never an agent.
    if segments.next().is_none() {
        return false;
    }
    if division.starts_with('.') {
        return false;
    }
    !AGENT_NON_DIVISION_DIRS
        .iter()
        .any(|skip| skip.eq_ignore_ascii_case(division))
}

/// `…/SKILL.md` (either case) outside the repository's template and CI folders.
fn is_skill_file(path: &str) -> bool {
    if !file_name_of(path).eq_ignore_ascii_case("SKILL.md") {
        return false;
    }
    !path
        .split('/')
        .any(|segment| SKILL_SKIPPED_DIRS.iter().any(|skip| skip.eq_ignore_ascii_case(segment)))
}

/// The skill directory a sibling file belongs to: the nearest ancestor folder
/// that holds a `SKILL.md`, and only inside one of [`SKILL_ASSET_DIRS`].
///
/// Walking to the nearest owner is what keeps a nested skill's files with the
/// nested skill, and requiring `scripts/` `references/` `assets/` is what keeps
/// a gallery folder or a sibling document out of the import.
fn skill_asset_owner<'a>(path: &'a str, skill_dirs: &HashSet<String>) -> Option<&'a str> {
    let mut current = parent_of(path);
    loop {
        if skill_dirs.contains(current) {
            let relative = if current.is_empty() {
                path
            } else {
                &path[current.len() + 1..]
            };
            let mut segments = relative.split('/');
            let first = segments.next().unwrap_or("");
            // A file sitting directly in the skill folder is not an asset.
            if segments.next().is_none() {
                return None;
            }
            if !SKILL_ASSET_DIRS
                .iter()
                .any(|dir| dir.eq_ignore_ascii_case(first))
            {
                return None;
            }
            if relative.split('/').any(is_skipped_segment) {
                return None;
            }
            return Some(current);
        }
        if current.is_empty() {
            return None;
        }
        current = parent_of(current);
    }
}

/// The subset of the tree the import ever reads: the definition files, and for
/// skills the sibling files those definitions refer to.
fn prune_files(source: &str, files: &[ImportTreeFile]) -> Vec<ImportTreeFile> {
    if source == SOURCE_AGENTS {
        return files
            .iter()
            .filter(|file| is_agent_file(&file.path))
            .cloned()
            .collect();
    }
    let skill_dirs: HashSet<String> = files
        .iter()
        .filter(|file| is_skill_file(&file.path))
        .map(|file| parent_of(&file.path).to_string())
        .collect();
    files
        .iter()
        .filter(|file| {
            is_skill_file(&file.path) || skill_asset_owner(&file.path, &skill_dirs).is_some()
        })
        .cloned()
        .collect()
}

/// A candidate before its frontmatter is read: only what the path tells us.
#[derive(Debug, Clone)]
struct Candidate {
    path: String,
    dir: String,
    name: String,
    group: String,
    size: u64,
}

impl Candidate {
    fn into_item(self) -> ImportItem {
        ImportItem {
            id: self.path.clone(),
            name: self.name,
            description: String::new(),
            group: self.group,
            path: self.path,
            size: self.size,
            installed: false,
        }
    }
}

fn stem(path: &str) -> String {
    let name = file_name_of(path);
    match name.rsplit_once('.') {
        Some((stem, _)) => stem.to_string(),
        None => name.to_string(),
    }
}

/// The folder name a skill would be installed under, when its frontmatter has
/// no `name`. Generic containers at the tail (`skills`, `skill`,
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

fn candidates_for(source: &str, files: &[ImportTreeFile]) -> Vec<Candidate> {
    if source == SOURCE_AGENTS {
        files
            .iter()
            .filter(|file| is_agent_file(&file.path))
            .map(|file| Candidate {
                path: file.path.clone(),
                dir: parent_of(&file.path).to_string(),
                name: stem(&file.path),
                group: first_segment(&file.path).to_string(),
                size: file.size,
            })
            .collect()
    } else {
        files
            .iter()
            .filter(|file| is_skill_file(&file.path))
            .map(|file| Candidate {
                path: file.path.clone(),
                dir: parent_of(&file.path).to_string(),
                name: derived_skill_name(&file.path),
                group: first_segment(&file.path).to_string(),
                size: file.size,
            })
            .collect()
    }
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

// ─── GitHub access ───────────────────────────────────────────────────────────

/// One recursive tree listing: the commit sha it belongs to plus every blob.
async fn fetch_tree(repo: &str) -> Result<(String, Vec<ImportTreeFile>), String> {
    let url = format!("https://api.github.com/repos/{repo}/git/trees/{BRANCH}?recursive=1");
    let response = build_http_client()?
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        // GitHub rejects a request with no User-Agent, and the shared one names
        // the release that asked (same as `update.rs`).
        .header(reqwest::header::USER_AGENT, APP_USER_AGENT)
        .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
        .send()
        .await
        .map_err(|e| format!("Could not reach the GitHub API: {e}"))?;

    if !response.status().is_success() {
        return Err(api_error_message(response.status(), response.headers()));
    }

    let value: serde_json::Value = response
        .json()
        .await
        .map_err(|e| format!("Could not parse the repository tree: {e}"))?;
    let sha = value["sha"].as_str().unwrap_or_default().to_string();
    let files = value["tree"]
        .as_array()
        .map(|entries| {
            entries
                .iter()
                .filter(|entry| entry["type"] == "blob")
                .filter_map(|entry| {
                    let path = entry["path"].as_str()?.replace('\\', "/");
                    if path.is_empty() {
                        return None;
                    }
                    Some(ImportTreeFile {
                        path,
                        size: entry["size"].as_u64().unwrap_or(0),
                    })
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    Ok((sha, files))
}

/// Download one repository file body. The direct raw URL first, then the
/// `gh-proxy.com` mirror (or the other way round for a Chinese interface) —
/// whichever answers first wins, and a failure of one is not a failure of both.
async fn fetch_raw(
    client: &reqwest::Client,
    repo: &str,
    path: &str,
    prefer_mirror: bool,
) -> Result<Vec<u8>, String> {
    let direct = format!("{RAW_PREFIX}{repo}/{BRANCH}/{path}");
    let mirror = format!("{GH_PROXY_PREFIX}{direct}");
    let attempts: Vec<String> = if prefer_mirror {
        vec![mirror, direct]
    } else {
        vec![direct, mirror]
    };
    let mut last = String::new();
    for url in attempts {
        match client
            .get(&url)
            .header(reqwest::header::USER_AGENT, APP_USER_AGENT)
            .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
            .send()
            .await
        {
            Ok(response) if response.status().is_success() => {
                return response
                    .bytes()
                    .await
                    .map(|bytes| bytes.to_vec())
                    .map_err(|e| format!("Could not read {path}: {e}"));
            }
            Ok(response) => last = format!("HTTP {}", response.status()),
            Err(err) => last = err.to_string(),
        }
    }
    Err(format!("Could not download {path} from GitHub ({last})"))
}

fn describe(spec: SourceSpec, candidate: Candidate, text: &str) -> Option<ImportItem> {
    if spec.key == SOURCE_AGENTS {
        match crate::agents::files::parse_agent_md(text) {
            Ok(definition) => {
                let name = definition.name.trim();
                // A markdown file inside a division that declares no `name` is a
                // document (a division README), not an agent.
                if name.is_empty() {
                    return None;
                }
                let mut item = candidate.into_item();
                item.name = name.to_string();
                item.description = definition.description.trim().to_string();
                Some(item)
            }
            // A file this app cannot parse is still listed (under its file
            // name) so the import can report the real reason.
            Err(_) => Some(candidate.into_item()),
        }
    } else {
        let skill = skill_from_text(text, &candidate.name);
        let name = sanitize_skill_name(&skill.name);
        if name.is_empty() {
            return None;
        }
        let mut item = candidate.into_item();
        item.name = name;
        item.description = skill.description.trim().to_string();
        Some(item)
    }
}

/// Read the frontmatter of every candidate, a bounded number at a time.
async fn enrich_candidates(
    spec: SourceSpec,
    candidates: Vec<Candidate>,
    prefer_mirror: bool,
) -> Vec<ImportItem> {
    let Ok(client) = build_http_client() else {
        return candidates
            .into_iter()
            .filter_map(|candidate| describe(spec, candidate, ""))
            .collect();
    };
    let futures = candidates.into_iter().map(|candidate| {
        let client = client.clone();
        async move {
            let text = fetch_raw(&client, spec.repo, &candidate.path, prefer_mirror)
                .await
                .ok()
                .and_then(|bytes| String::from_utf8(bytes).ok());
            match text {
                Some(text) => describe(spec, candidate, &text),
                None => Some(candidate.into_item()),
            }
        }
    });
    let mut stream = futures_util::stream::iter(futures).buffer_unordered(FETCH_CONCURRENCY);
    let mut items = Vec::new();
    while let Some(item) = stream.next().await {
        if let Some(item) = item {
            items.push(item);
        }
    }
    items
}

// ─── Catalogue ordering ──────────────────────────────────────────────────────

/// One identity per skill (the repository ships a few duplicates — a plugin
/// copy next to the original), the shallowest path winning; then grouped by
/// division/folder and sorted by name for the picker.
fn finalize_items(source: &str, mut items: Vec<ImportItem>) -> Vec<ImportItem> {
    if source == SOURCE_SKILLS {
        items.sort_by(|left, right| {
            depth(&left.path)
                .cmp(&depth(&right.path))
                .then_with(|| left.path.cmp(&right.path))
        });
        let mut seen = HashSet::new();
        items.retain(|item| seen.insert(item.name.to_lowercase()));
    }
    items.sort_by(|left, right| {
        left.group
            .to_lowercase()
            .cmp(&right.group.to_lowercase())
            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
            .then_with(|| left.path.cmp(&right.path))
    });
    items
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
    repo: &str,
    candidate: &Candidate,
    root: &Path,
    prefer_mirror: bool,
) -> Result<ImportedItem, String> {
    let relative = crate::agents::files::normalize_relative(&candidate.path)?;
    let bytes = fetch_raw(client, repo, &candidate.path, prefer_mirror).await?;
    let text = String::from_utf8(bytes.clone())
        .map_err(|_| format!("{} is not UTF-8 text", candidate.path))?;
    let definition = crate::agents::files::parse_agent_md(&text)
        .map_err(|err| format!("{}: {err}", candidate.path))?;
    let name = if definition.name.trim().is_empty() {
        candidate.name.clone()
    } else {
        definition.name.trim().to_string()
    };

    let target = root.join(&relative);
    crate::agents::files::ensure_inside(root, &target)?;
    write_replacing(&target, &bytes)?;

    Ok(ImportedItem {
        id: candidate.path.clone(),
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
    repo: &str,
    siblings: &[&ImportTreeFile],
    skill_dir: &str,
    target: &Path,
    prefer_mirror: bool,
) -> (usize, usize) {
    let mut selected: Vec<(String, String)> = Vec::new();
    let mut skipped = 0usize;
    let mut budget = MAX_SKILL_TOTAL_BYTES;
    for file in siblings {
        let relative = if skill_dir.is_empty() {
            file.path.clone()
        } else {
            file.path[skill_dir.len() + 1..].to_string()
        };
        if selected.len() >= MAX_SKILL_FILES
            || file.size > MAX_SKILL_FILE_BYTES
            || file.size > budget
        {
            skipped += 1;
            continue;
        }
        budget = budget.saturating_sub(file.size);
        selected.push((file.path.clone(), relative));
    }

    let downloads = selected.into_iter().map(|(path, relative)| {
        let client = client.clone();
        async move {
            let result = fetch_raw(&client, repo, &path, prefer_mirror).await;
            (relative, result)
        }
    });
    let mut stream = futures_util::stream::iter(downloads).buffer_unordered(FETCH_CONCURRENCY);
    let mut written = 0usize;
    while let Some((relative, result)) = stream.next().await {
        match result {
            Ok(bytes) => match safe_relative(&relative) {
                Some(safe) => {
                    if write_replacing(&target.join(&safe), &bytes).is_ok() {
                        written += 1;
                    } else {
                        skipped += 1;
                    }
                }
                None => skipped += 1,
            },
            Err(_) => skipped += 1,
        }
    }
    (written, skipped)
}

#[allow(clippy::too_many_arguments)]
async fn import_skill(
    client: &reqwest::Client,
    repo: &str,
    candidate: &Candidate,
    files: &[ImportTreeFile],
    skill_dirs: &HashSet<String>,
    skills_root: &Path,
    workspace_dir: &Path,
    prefer_mirror: bool,
) -> Result<ImportedItem, String> {
    let bytes = fetch_raw(client, repo, &candidate.path, prefer_mirror).await?;
    let text = String::from_utf8(bytes).map_err(|_| format!("{} is not UTF-8 text", candidate.path))?;
    let mut skill = skill_from_text(&text, &candidate.name);
    let name = sanitize_skill_name(&skill.name);
    if name.is_empty() {
        return Err(format!("{}: no usable skill name", candidate.path));
    }
    crate::skills::validate_skill_name(&name)?;
    skill.name = name.clone();

    let folder = existing_skill_folder(skills_root, &name).unwrap_or_else(|| name.clone());
    let dir = skills_root.join(&folder);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    let markdown = crate::skills::skill_to_md(&skill)?;
    write_replacing(&dir.join("skill.md"), markdown.as_bytes())?;

    // The repository root is never treated as a skill folder: a `SKILL.md` at
    // the top level would otherwise pull the repository's own `scripts/` in.
    let siblings: Vec<&ImportTreeFile> = if candidate.dir.is_empty() {
        Vec::new()
    } else {
        files
            .iter()
            .filter(|file| {
                file.path != candidate.path
                    && skill_asset_owner(&file.path, skill_dirs) == Some(candidate.dir.as_str())
            })
            .collect()
    };
    let (written, skipped_files) = fetch_siblings(
        client,
        repo,
        &siblings,
        &candidate.dir,
        &dir,
        prefer_mirror,
    )
    .await;

    crate::skills::mark_skill_source(workspace_dir, &name, crate::skills::SKILL_SOURCE_USER);
    Ok(ImportedItem {
        id: candidate.path.clone(),
        name,
        path: folder,
        files: 1 + written,
        skipped_files,
    })
}

// ─── Commands ────────────────────────────────────────────────────────────────

fn prefers_mirror(state: &State<'_, AppState>, override_value: Option<bool>) -> bool {
    override_value.unwrap_or_else(|| {
        crate::util::lock_recover(&state.config)
            .language
            .as_deref()
            .is_some_and(is_mirror_locale)
    })
}

/// List what one repository offers, with the `installed` flag of this machine.
pub(crate) async fn list_import_catalog(
    state: State<'_, AppState>,
    source: String,
    prefer_mirror: Option<bool>,
) -> Result<ImportCatalog, String> {
    let spec = spec_for(&source)?;
    let app_data = app_data_dir(&state);
    let agents_config_path = state.agents_config_path.clone();
    let workspace_dir = crate::util::lock_recover(&state.workspace_dir).clone();
    let prefer_mirror = prefers_mirror(&state, prefer_mirror);
    let path = cache_path(&app_data, spec.key);
    let cached = read_cache(&path);

    match fetch_tree(spec.repo).await {
        Ok((sha, files)) => {
            let pruned = prune_files(spec.key, &files);
            let fresh = cached
                .as_ref()
                .filter(|cache| cache.tree_sha == sha && !cache.items.is_empty())
                .cloned();
            let (mut items, fetched_at) = match fresh {
                // Same revision: the cached rows already carry the frontmatter
                // names and descriptions, so nothing is downloaded again.
                Some(cache) => (cache.items, cache.fetched_at),
                None => {
                    let candidates = candidates_for(spec.key, &pruned);
                    let items = enrich_candidates(spec, candidates, prefer_mirror).await;
                    (
                        finalize_items(spec.key, items),
                        chrono::Utc::now().to_rfc3339(),
                    )
                }
            };
            mark_installed(&mut items, spec.key, &workspace_dir, &agents_config_path);
            write_cache(
                &path,
                &CachedCatalog {
                    source: spec.key.to_string(),
                    repo: spec.repo.to_string(),
                    tree_sha: sha.clone(),
                    fetched_at: fetched_at.clone(),
                    items: items.clone(),
                    files: pruned,
                },
            );
            Ok(ImportCatalog {
                source: spec.key.to_string(),
                repo: spec.repo.to_string(),
                branch: BRANCH.to_string(),
                tree_sha: sha,
                fetched_at,
                stale: false,
                items,
            })
        }
        Err(err) => match cached.filter(|cache| !cache.items.is_empty()) {
            Some(cache) => {
                let mut items = cache.items;
                mark_installed(&mut items, spec.key, &workspace_dir, &agents_config_path);
                Ok(ImportCatalog {
                    source: spec.key.to_string(),
                    repo: spec.repo.to_string(),
                    branch: BRANCH.to_string(),
                    tree_sha: cache.tree_sha,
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
    prefer_mirror: Option<bool>,
) -> Result<ImportReport, String> {
    let spec = spec_for(&source)?;
    let mut report = ImportReport::default();
    if items.is_empty() {
        return Ok(report);
    }

    let app_data = app_data_dir(&state);
    let agents_config_path = state.agents_config_path.clone();
    let workspace_dir = crate::util::lock_recover(&state.workspace_dir).clone();
    let prefer_mirror = prefers_mirror(&state, prefer_mirror);
    let client = build_http_client()?;

    // The import needs the tree to resolve a skill's sibling files; when the
    // API refuses, the listing that produced the page already cached it.
    let files = match fetch_tree(spec.repo).await {
        Ok((_sha, files)) => prune_files(spec.key, &files),
        Err(err) => match read_cache(&cache_path(&app_data, spec.key)) {
            Some(cache) if !cache.files.is_empty() => cache.files,
            _ => return Err(err),
        },
    };
    let candidates = candidates_for(spec.key, &files);
    let by_path: HashMap<&str, &Candidate> = candidates
        .iter()
        .map(|candidate| (candidate.path.as_str(), candidate))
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
            let Some(candidate) = by_path.get(id.as_str()) else {
                report.skipped.push(SkippedItem {
                    id: id.clone(),
                    name: String::new(),
                    reason: "not in the repository".to_string(),
                });
                continue;
            };
            match import_agent(&client, spec.repo, candidate, &root, prefer_mirror).await {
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
        let skill_dirs: HashSet<String> = files
            .iter()
            .filter(|file| is_skill_file(&file.path))
            .map(|file| parent_of(&file.path).to_string())
            .collect();
        let mut written_names: HashSet<String> = HashSet::new();
        for id in &requested {
            let Some(candidate) = by_path.get(id.as_str()) else {
                report.skipped.push(SkippedItem {
                    id: id.clone(),
                    name: String::new(),
                    reason: "not in the repository".to_string(),
                });
                continue;
            };
            match import_skill(
                &client,
                spec.repo,
                candidate,
                &files,
                &skill_dirs,
                &skills_root,
                &workspace_dir,
                prefer_mirror,
            )
            .await
            {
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

    fn file(path: &str, size: u64) -> ImportTreeFile {
        ImportTreeFile {
            path: path.to_string(),
            size,
        }
    }

    fn skill_dirs_of(files: &[ImportTreeFile]) -> HashSet<String> {
        files
            .iter()
            .filter(|file| is_skill_file(&file.path))
            .map(|file| parent_of(&file.path).to_string())
            .collect()
    }

    #[test]
    fn agent_filter_keeps_divisions_and_drops_documents_and_tooling() {
        assert!(is_agent_file("engineering/code-reviewer.md"));
        assert!(is_agent_file("game-development/unity/unity-editor.md"));
        assert!(!is_agent_file("README.md"));
        assert!(!is_agent_file("CONTRIBUTING.md"));
        assert!(!is_agent_file("integrations/claude-code/engineering/code-reviewer.md"));
        assert!(!is_agent_file("strategy/playbook.md"));
        assert!(!is_agent_file("examples/demo.md"));
        assert!(!is_agent_file("scripts/convert.md"));
        assert!(!is_agent_file(".github/ISSUE_TEMPLATE.md"));
        assert!(!is_agent_file("engineering/code-reviewer.json"));
    }

    #[test]
    fn skill_filter_takes_every_skill_md_but_the_template_and_ci() {
        assert!(is_skill_file("SKILL.md"));
        assert!(is_skill_file("skills/caveman/SKILL.md"));
        assert!(is_skill_file("skills/caveman/skills/caveman/SKILL.md"));
        assert!(is_skill_file("my-skills/07-微信自动化/wechat-auto-sender/SKILL.md"));
        assert!(is_skill_file("skills/cli-anything/QGIS/agent-harness/cli_anything/qgis/skills/SKILL.md"));
        assert!(is_skill_file("skills/foo/skill.md"));
        assert!(!is_skill_file("skills/_template/SKILL.md"));
        assert!(!is_skill_file(".github/skills/SKILL.md"));
        assert!(!is_skill_file("skills/foo/README.md"));
    }

    #[test]
    fn skill_assets_belong_to_the_nearest_skill_and_only_the_three_folders() {
        let files = vec![
            file("skills/outer/SKILL.md", 100),
            file("skills/outer/scripts/run.py", 10),
            file("skills/outer/assets/cover.png", 10),
            file("skills/outer/README.md", 10),
            file("skills/outer/gallery/a.png", 10),
            file("skills/outer/skills/inner/SKILL.md", 100),
            file("skills/outer/skills/inner/references/notes.md", 10),
        ];
        let dirs = skill_dirs_of(&files);
        assert_eq!(
            skill_asset_owner("skills/outer/scripts/run.py", &dirs),
            Some("skills/outer")
        );
        assert_eq!(
            skill_asset_owner("skills/outer/assets/cover.png", &dirs),
            Some("skills/outer")
        );
        // Only scripts/ references/ assets/ travel with a skill.
        assert_eq!(skill_asset_owner("skills/outer/README.md", &dirs), None);
        assert_eq!(skill_asset_owner("skills/outer/gallery/a.png", &dirs), None);
        // A nested skill owns its own files.
        assert_eq!(
            skill_asset_owner("skills/outer/skills/inner/references/notes.md", &dirs),
            Some("skills/outer/skills/inner")
        );
        // The skill document itself is not one of its own assets.
        assert_eq!(skill_asset_owner("skills/outer/SKILL.md", &dirs), None);
    }

    #[test]
    fn prune_keeps_definition_files_and_their_assets_only() {
        let files = vec![
            file("skills/foo/SKILL.md", 100),
            file("skills/foo/scripts/run.py", 10),
            file("skills/foo/images/a.png", 10),
            file("README.md", 10),
            file("data/skills.json", 10),
        ];
        let pruned: Vec<String> = prune_files(SOURCE_SKILLS, &files)
            .into_iter()
            .map(|file| file.path)
            .collect();
        assert_eq!(pruned, vec!["skills/foo/SKILL.md", "skills/foo/scripts/run.py"]);
    }

    #[test]
    fn derived_skill_names_step_over_generic_containers() {
        assert_eq!(derived_skill_name("skills/caveman/SKILL.md"), "caveman");
        assert_eq!(derived_skill_name("skills/foo/foo/SKILL.md"), "foo");
        assert_eq!(
            derived_skill_name("skills/cli-anything/QGIS/agent-harness/cli_anything/qgis/skills/SKILL.md"),
            "qgis"
        );
        assert_eq!(
            derived_skill_name("skills/outer/skills/handdraw-style-prompter/SKILL.md"),
            "handdraw-style-prompter"
        );
        assert_eq!(derived_skill_name("SKILL.md"), "skill");
    }

    #[test]
    fn duplicate_skill_names_keep_the_shallowest_path() {
        let items = vec![
            ImportItem {
                id: "skills/caveman/skills/caveman/SKILL.md".to_string(),
                name: "caveman".to_string(),
                description: String::new(),
                group: "skills".to_string(),
                path: "skills/caveman/skills/caveman/SKILL.md".to_string(),
                size: 0,
                installed: false,
            },
            ImportItem {
                id: "skills/caveman/SKILL.md".to_string(),
                name: "caveman".to_string(),
                description: String::new(),
                group: "skills".to_string(),
                path: "skills/caveman/SKILL.md".to_string(),
                size: 0,
                installed: false,
            },
        ];
        let finalised = finalize_items(SOURCE_SKILLS, items);
        assert_eq!(finalised.len(), 1);
        assert_eq!(finalised[0].path, "skills/caveman/SKILL.md");
    }

    #[test]
    fn catalogues_are_grouped_and_sorted_for_the_picker() {
        let items = vec![
            ImportItem {
                id: "testing/a.md".to_string(),
                name: "zeta".to_string(),
                description: String::new(),
                group: "testing".to_string(),
                path: "testing/a.md".to_string(),
                size: 0,
                installed: false,
            },
            ImportItem {
                id: "engineering/b.md".to_string(),
                name: "beta".to_string(),
                description: String::new(),
                group: "engineering".to_string(),
                path: "engineering/b.md".to_string(),
                size: 0,
                installed: false,
            },
            ImportItem {
                id: "engineering/a.md".to_string(),
                name: "alpha".to_string(),
                description: String::new(),
                group: "engineering".to_string(),
                path: "engineering/a.md".to_string(),
                size: 0,
                installed: false,
            },
        ];
        let finalised = finalize_items(SOURCE_AGENTS, items);
        let order: Vec<(&str, &str)> = finalised
            .iter()
            .map(|item| (item.group.as_str(), item.name.as_str()))
            .collect();
        assert_eq!(
            order,
            vec![
                ("engineering", "alpha"),
                ("engineering", "beta"),
                ("testing", "zeta")
            ]
        );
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
        assert_eq!(safe_relative("references/a/b.md"), Some("references/a/b.md".to_string()));
        assert_eq!(safe_relative("README.md"), None);
        assert_eq!(safe_relative("scripts/../../evil.py"), None);
        assert_eq!(safe_relative("scripts/.hidden"), None);
        assert_eq!(safe_relative("scripts/node_modules/a.js"), None);
        assert_eq!(safe_relative("gallery/a.png"), None);
    }

    #[test]
    fn describe_drops_division_documents_and_keeps_unparseable_agents() {
        let candidate = Candidate {
            path: "engineering/README.md".to_string(),
            dir: "engineering".to_string(),
            name: "README".to_string(),
            group: "engineering".to_string(),
            size: 10,
        };
        // No `name` in the frontmatter → a document, not an agent.
        assert!(describe(
            spec_for(SOURCE_AGENTS).unwrap(),
            candidate,
            "---\ndescription: docs\n---\n\n# Engineering\n"
        )
        .is_none());

        let broken = Candidate {
            path: "engineering/code-reviewer.md".to_string(),
            dir: "engineering".to_string(),
            name: "code-reviewer".to_string(),
            group: "engineering".to_string(),
            size: 10,
        };
        let item = describe(spec_for(SOURCE_AGENTS).unwrap(), broken, "no frontmatter here")
            .expect("listed under its file name");
        assert_eq!(item.name, "code-reviewer");
    }

    #[test]
    fn cache_round_trips_through_the_app_data_folder() {
        let root = std::env::temp_dir().join(format!(
            "rabbit-chat-studio-import-{}",
            uuid::Uuid::new_v4()
        ));
        let path = cache_path(&root, SOURCE_SKILLS);
        let cache = CachedCatalog {
            source: SOURCE_SKILLS.to_string(),
            repo: SKILLS_REPO.to_string(),
            tree_sha: "abc123".to_string(),
            fetched_at: "2026-01-01T00:00:00Z".to_string(),
            items: vec![ImportItem {
                id: "skills/caveman/SKILL.md".to_string(),
                name: "caveman".to_string(),
                description: "speak plainly".to_string(),
                group: "skills".to_string(),
                path: "skills/caveman/SKILL.md".to_string(),
                size: 12,
                installed: false,
            }],
            files: vec![file("skills/caveman/SKILL.md", 12)],
        };
        write_cache(&path, &cache);
        let loaded = read_cache(&path).expect("cache file");
        assert_eq!(loaded.tree_sha, "abc123");
        assert_eq!(loaded.items, cache.items);
        assert_eq!(loaded.files, cache.files);
        let _ = fs::remove_dir_all(&root);
    }
}
