use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use tauri::State;

use crate::AppState;

/// Turn a YAML scalar into its text form. Non-scalars (mappings, sequences,
/// null) yield `None`.
fn yaml_scalar_to_string(value: &serde_yaml::Value) -> Option<String> {
    match value {
        serde_yaml::Value::String(text) => Some(text.clone()),
        serde_yaml::Value::Number(number) => Some(number.to_string()),
        serde_yaml::Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

/// Split the scalar shorthand for a list: `Read, Write, Edit` or `a;b`.
///
/// Whitespace is deliberately *not* a separator: an `allowed-commands` entry
/// may be a program with arguments, and splitting it would break the allowlist
/// check in the tool layer.
fn split_list_scalar(raw: &str) -> Vec<String> {
    raw.split(|c| c == ',' || c == ';')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect()
}

/// Accept both list spellings for the list-valued frontmatter fields.
///
/// Skill authors (and imports from other skill ecosystems) write
/// `allowed-tools: Read, Write, Edit`, which is a valid YAML *string*, not a
/// sequence. A strict `Vec<String>` field rejected the whole frontmatter, and
/// because the scan skips unparsable files the skill simply disappeared from
/// the panel and from the model's skill listing — no error shown anywhere.
fn deserialize_string_list<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_yaml::Value::deserialize(deserializer)?;
    Ok(match value {
        serde_yaml::Value::Null => Vec::new(),
        serde_yaml::Value::String(raw) => split_list_scalar(&raw),
        serde_yaml::Value::Sequence(items) => {
            items.iter().filter_map(yaml_scalar_to_string).collect()
        }
        other => yaml_scalar_to_string(&other)
            .map(|raw| split_list_scalar(&raw))
            .unwrap_or_default(),
    })
}

/// Accept any scalar for the optional text fields: `version: 1.0` (a number)
/// or `author: 2024` would otherwise reject the whole frontmatter as well.
fn deserialize_optional_string<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_yaml::Value::deserialize(deserializer)?;
    Ok(yaml_scalar_to_string(&value)
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty()))
}

/// YAML frontmatter parsed from a SKILL.md file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillMeta {
    pub name: String,
    pub description: String,
    #[serde(
        default,
        deserialize_with = "deserialize_optional_string",
        skip_serializing_if = "Option::is_none"
    )]
    pub version: Option<String>,
    #[serde(
        default,
        deserialize_with = "deserialize_optional_string",
        skip_serializing_if = "Option::is_none"
    )]
    pub author: Option<String>,
    /// Allowlist of executable names the skill may run (empty = unrestricted).
    #[serde(
        rename = "allowed-commands",
        default,
        deserialize_with = "deserialize_string_list",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub allowed_commands: Vec<String>,
    #[serde(
        rename = "allowed-tools",
        default,
        deserialize_with = "deserialize_string_list",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub allowed_tools: Vec<String>,
    #[serde(
        default,
        deserialize_with = "deserialize_optional_string",
        skip_serializing_if = "Option::is_none"
    )]
    pub context: Option<String>,
    #[serde(
        default,
        deserialize_with = "deserialize_optional_string",
        skip_serializing_if = "Option::is_none"
    )]
    pub agent: Option<String>,
    #[serde(
        default,
        deserialize_with = "deserialize_optional_string",
        skip_serializing_if = "Option::is_none"
    )]
    pub license: Option<String>,
    /// Memory keys a consolidated skill was built from. Written by
    /// `memory consolidate`, read by a later `restore`; empty for every other
    /// skill.
    #[serde(
        rename = "source-memory",
        default,
        deserialize_with = "deserialize_string_list",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub source_memory: Vec<String>,
}

/// Full skill representation passed to/from the frontend.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Skill {
    pub name: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// Allowlist of executable names the skill may run (empty = unrestricted).
    #[serde(default)]
    pub allowed_commands: Vec<String>,
    #[serde(default)]
    pub allowed_tools: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    /// Memory keys this skill archives (see `memory consolidate`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub source_memory: Vec<String>,
    pub system_prompt: String,
}

#[derive(Debug, Clone)]
pub struct ResolvedSkill {
    pub skill: Skill,
    pub skill_dir: PathBuf,
    pub skill_file: PathBuf,
}

pub fn parse_skill_md(content: &str) -> Result<Skill, String> {
    let content = content.trim_start_matches('\u{feff}');
    let rest = content
        .strip_prefix("---\n")
        .or_else(|| content.strip_prefix("---\r\n"))
        .ok_or("missing YAML frontmatter")?;
    let end = rest.find("\n---").ok_or("unclosed frontmatter")?;
    let frontmatter = &rest[..end];
    let body = rest[end + 4..]
        .trim_start_matches('\n')
        .trim_start_matches('\r')
        .trim();
    let meta: SkillMeta = serde_yaml::from_str(frontmatter).map_err(|e| e.to_string())?;
    Ok(Skill {
        name: meta.name,
        description: meta.description,
        version: meta.version,
        author: meta.author,
        allowed_commands: meta.allowed_commands,
        allowed_tools: meta.allowed_tools,
        context: meta.context,
        agent: meta.agent,
        license: meta.license,
        source_memory: meta.source_memory,
        system_prompt: body.to_string(),
    })
}

pub fn skill_to_md(skill: &Skill) -> Result<String, String> {
    let meta = SkillMeta {
        name: skill.name.clone(),
        description: skill.description.clone(),
        version: skill.version.clone(),
        author: skill.author.clone(),
        allowed_commands: skill.allowed_commands.clone(),
        allowed_tools: skill.allowed_tools.clone(),
        context: skill.context.clone(),
        agent: skill.agent.clone(),
        license: skill.license.clone(),
        source_memory: skill.source_memory.clone(),
    };
    let frontmatter = serde_yaml::to_string(&meta).map_err(|e| e.to_string())?;
    Ok(format!(
        "---\n{}---\n\n{}",
        frontmatter, skill.system_prompt
    ))
}

/// Load one skill from the workspace skills root (`<workspace>/.data/skills`).
///
/// Names are resolved by folder name first, then by the skill's frontmatter
/// `name`. The fallback matters because the frontmatter name is the
/// model-facing identity (it is what the chat listing, the Skills panel and
/// `use_skill` all use), while the folder name can differ — e.g. a skill
/// folder taken verbatim from a zip download (`gracker-writing-main`) whose
/// frontmatter declares `name: gracker-writing`. Without the fallback every
/// chat request and skill-status validation for such a skill silently fails,
/// which made the skills selection drop to empty whenever the panel reloaded.
pub fn resolve_skill_by_name(skills_dir: &Path, name: &str) -> Result<ResolvedSkill, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("empty skill name".to_string());
    }

    let skill_dir = skills_dir.join(name);
    if let Some(skill_file) = find_skill_file(&skill_dir) {
        let content = fs::read_to_string(&skill_file).map_err(|e| e.to_string())?;
        let skill = parse_skill_md(&content)?;
        return Ok(ResolvedSkill {
            skill,
            skill_dir,
            skill_file,
        });
    }

    // No folder matches: scan the skill roots and match the frontmatter name
    // (exact match wins over a case-insensitive one).
    let mut ci_match: Option<ResolvedSkill> = None;
    for (folder, skill_file) in scan_skill_dirs(skills_dir) {
        let Ok(content) = fs::read_to_string(&skill_file) else {
            continue;
        };
        let Ok(skill) = parse_skill_md(&content) else {
            continue;
        };
        let declared = skill.name.trim();
        if declared == name {
            return Ok(ResolvedSkill {
                skill,
                skill_dir: skills_dir.join(&folder),
                skill_file,
            });
        }
        if declared.eq_ignore_ascii_case(name) {
            ci_match.get_or_insert(ResolvedSkill {
                skill,
                skill_dir: skills_dir.join(&folder),
                skill_file,
            });
        }
    }

    ci_match.ok_or_else(|| format!("skill '{}' not found", name))
}

/// The one and only skill root, and the only root self-evolution may write to.
///
/// There is exactly **one** skills directory in the whole app:
/// `<workspace>/.data/skills`. It is computed here and nowhere else, so the
/// assistant can never be pointed at a second location — the app-data folder
/// has no skills directory, and a workspace switch moves the whole thing.
///
/// Returns `None` while self-evolution mode is off (nothing is writable then).
pub fn self_evolution_skill_root(
    workspace_dir: Option<&Path>,
    enabled: bool,
) -> Option<PathBuf> {
    if !enabled {
        return None;
    }

    workspace_dir.map(crate::workspace::skills_root)
}

/// Model-facing description of the self-evolution capability.
///
/// Model-facing description of the self-evolution capability.
///
/// The audience decides which capabilities the text may name: the main chat
/// owns `use_skill` and `mcp_self` (a sub-agent calling either only earns an
/// unknown-tool error), while the `experience` tool is handed to both — so the
/// sub-agent variant routes the installed parts through `file_actions` /
/// `run_shell` instead. `memory_hint` must mirror the request pipeline
/// (`config.memory_hint` for the main chat, always `false` for sub-agents),
/// because the text states that matched titles are prepended to the user
/// message.
pub fn self_evolution_prompt(
    root: Option<&Path>,
    for_sub_agent: bool,
    memory_hint: bool,
    tools: &[String],
) -> String {
    let Some(root) = root else {
        return String::new();
    };

    // Only describe what this audience can actually call: an agent holding a
    // bare `file_actions` + `run_shell` set used to receive the whole
    // experience-package and evolution-memory contract (~2.5k characters) for
    // tools it does not have.
    let has_memory = tools.iter().any(|tool| tool == "memory");
    let has_experience = tools.iter().any(|tool| tool == "experience");
    let store_clause = if has_experience {
        ", apart from the experience store described below"
    } else {
        ""
    };

    let opener = if for_sub_agent {
        "SELF-EVOLUTION: this workspace is self-evolving and you may edit skills yourself — \
         but you have no `use_skill` and no `mcp_self` tool; what those tools do belongs to the \
         main agent (see below). "
    } else {
        "SELF-EVOLUTION: you may install, extend, edit and delete skills yourself. "
    };
    let skill_shape = if for_sub_agent {
        "A skill is a folder containing `skill.md`: YAML frontmatter with `name` and \
         `description`, then the instructions — read the file itself with `file_actions`; \
         nothing loads it for you."
    } else {
        "A skill is a folder containing `skill.md`: YAML frontmatter with `name` and \
         `description`, then the instructions that `use_skill` loads into the conversation."
    };

    // ── EXPERIENCE PACKAGES: the run-them part depends on the audience ──────
    let experience_run = if for_sub_agent {
        "then run what it placed with your ordinary tools: read the skill part with \
         `file_actions` (`./.data/skills/<slug>/skill.md`), run the scripts with `run_shell` \
         (`.data/scripts` is on the child `PATH`); the MCP part needs the main agent's \
         `mcp_self`, so report that starting the server belongs to the main agent."
    } else {
        "then use the ordinary tools on what it placed: `use_skill` for the skill, `run_shell` \
         for the scripts in `.data/scripts` (that directory is on the child `PATH`), `mcp_self` \
         for the server."
    };

    // The plugin part is the one `install` leaves running, so both audiences are
    // told to call its tools instead of starting anything themselves.
    let experience_plugin = "The `plugin/` part is the exception: `install` resolves the \
        interpreter its manifest asks for through the app-data environment, installs what its \
        `requirements.txt` / `package.json` declares and starts the instances, so \
        `plugin_<id>_<tool>` answers in the same turn (`prepare_env: false` only reports those \
        commands, `start: false` leaves them stopped). A report line starting with `Not ready` \
        means the folder is installed but cannot start: fix what it names, then `plugin` action \
        `start`.";

    // The hint claim must agree with the request pipeline: with `memory_hint`
    // off, no titles are prepended and the text must not say they are. What the
    // hint IS and how to read it lives in the `memory` tool description,
    // which is present whenever this block is (`has_memory` below reads the
    // same tool list the schema does), so the prompt only names the claim.
    let hint_clause = if memory_hint {
        " No entry is preloaded as a block — only the titles matching the newest message ride \
         along as a short hint — so search the scope"
    } else {
        " No entry is preloaded as a block: search the scope"
    };

    // ── Skill consolidation belongs to the main agent / its maintenance pass.
    // A sub-agent must not fold memory into skills even though it can edit
    // them.
    let archiving = if for_sub_agent {
        "CONSOLIDATION BELONGS TO THE MAIN AGENT: never run `memory` `consolidate` and never \
         archive memory entries into skills yourself."
    } else {
        "ARCHIVING MEMORY INTO A SKILL: only when the user explicitly asks to tidy / consolidate \
         / archive memory (e.g. 「整理记忆」, 'consolidate memory'). Never delete entries by hand: \
         call `memory` `consolidate` `plan` first, then write one skill covering a cluster — \
         `source-memory` frontmatter lists every archived key and the body keeps the exact \
         commands, hosts, paths and procedures grouped by kind (`环境与入口` / `常用操作` / \
         `处置流程` / `坑与禁忌` / `校验`) — and call `apply` with `keys` and the full `skill_md`. \
         `apply` writes and enables the skill first, then archives the entries. Never call \
         `apply` before `plan`."
    };

    let mut out = format!(
        "{opener}\
         The one skill directory is `{}` (workspace-relative: `./.data/skills`); there is no \
         second one — do not create or look for it, and never reference app-data paths or any \
         path outside the workspace root{store_clause}.\n\
         Edit with `file_actions` and workspace-relative `./.data/skills/...` paths: `mkdir` a \
         skill folder, `write`/`patch` its `skill.md`, `move`/`rename` to reorganise, `delete` to \
         remove. {skill_shape} Every mutation creates a \
         `.bak.<n>` backup. The rest of the workspace — including the `.data` state folder \
         (memory, todos, skills, scripts, mcp.conf, skill status) — is yours to read and write; \
         only `.data/chat.db` is protected by the application. Reuse exact paths returned by tools.\n\n\
         ",
        root.display()
    );

    if !for_sub_agent {
        out.push_str(
            "SELF-BUILT MCP SERVERS: `mcp_self` builds and runs your own stdio MCP servers — script \
             under `./.data/mcp/<slug>/`, roster in `./.data/mcp.conf` (merged with the app-data \
             `mcp_servers.json` that belongs to the user's panel, which you never write). Prefer the \
             tool over hand-editing `mcp.conf`: one audited step picks the interpreter, backs up the \
             script, starts the process and runs `tools/list`. New tools are callable in the SAME turn. \
             Keep servers small and focused, drop the ones you no longer need, and never put \
             credentials in a script; the tool description carries the protocol and the workflow.\n\n\
             ",
        );
    }

    if has_experience {
        out.push_str(&format!(
            "EXPERIENCE PACKAGES (global, app-data top level): `experience` reaches \
         `<app_data>/experiences/<slug>/` — a portable folder with a `guide.md` plus optional \
         `skill/`, `scripts/`, `mcp/` and `plugin/` parts, and it survives every workspace switch. \
         `search` before re-solving a familiar problem from scratch, `load` to read the method, \
         `install` to copy the parts into this workspace — {experience_run} {experience_plugin} \
         `pack` snapshots workspace artifacts into a package (`skill`, `scripts`, `mcp`, \
         `plugin`), `distill` folds several into one, `forget` archives one. Matchers are \
         program-side (`ext:docx`, `magic:504b0304:word/`, `mime:…`, `name:…`, `tag:…`). \
         `requires` lists what the machine needs — for anything but a plugin's own declared \
         dependencies, installing it is your job and nothing runs a probe to find out.\n\n",
        ));
    }

    if has_memory {
        out.push_str(&format!(
            "EVOLUTION MEMORY: the `evolution` scope of the `memory` tool holds verified facts that \
         must survive across sessions — the runtime environment (default interpreter `python` vs \
         `python3`, package manager, shell, a project interpreter path), the correct way to \
         operate a tool (how to drive the browser, how to run the project's tests, the exact \
         command that works) and the locations you use often (important paths, output \
         directories, config files). Density contract: one verified fact per entry, one sentence \
         of body — never a transcript, never a whole answer; a stable descriptive `key` plus a \
         one-line `title` (e.g. `python-default`, `build-tag-first`); `kind` is `fact` / `recipe` \
         / `location` / `pitfall`; `importance` 1-5 (5 = always kept). Re-adding a fact you just \
         verified raises its evidence count — do that instead of writing a second entry.\
         {hint_clause} (`memory list` / `get` / `search`) when you need the \
         full entry or a problem needs earlier experience instead of guessing or rediscovering it, \
         and `memory add` as soon as you confirm a fact; never store guesses.\n\n\
         TRUST CALIBRATION: a retrieved fact is a claim, not the truth — the `memory` tool \
         description carries the contract (re-add the same `key` with `conflict: true` plus the \
         corrected `content`; a plain re-add is a confirmation), so apply it before relying on a \
         stored fact.\n\n\
         {archiving}",
        ));
    }

    out.trim_end().to_string()
}

// ─── Skill status (`<workspace>/.data/skills.status`) ────────────────────────
//
// The skill *selection* used to live in the app-data `config.json`, which made
// it global: switching to a workspace where those skills do not resolve pruned
// the list for good. It is now per-workspace state, next to the skills it
// describes. The file is the single source of truth for which skills are
// enabled, and it never drops an entry on its own — a skill whose folder is
// gone stays recorded (disabled from the model's point of view) and simply
// comes back when the folder does.

/// Status-file schema version.
const SKILL_STATUS_VERSION: u32 = 1;
/// The skill was created or last edited through the Skills panel.
pub const SKILL_SOURCE_USER: &str = "user";
/// The skill directory was found without a matching panel record (typically
/// written by the assistant in self-evolution mode, or copied in by hand).
const SKILL_SOURCE_SELF_EVOLUTION: &str = "self-evolution";

/// Per-skill status metadata.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SkillStatusEntry {
    /// Whether the skill is sent to the model on the next request.
    #[serde(default)]
    pub enabled: bool,
    /// Where the skill came from (`user` | `self-evolution`). Owned by the
    /// backend: a stale UI snapshot never overwrites it.
    #[serde(default)]
    pub source: String,
    /// Last time the skill was enabled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled_at: Option<String>,
    /// Last time this entry was written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    /// Last time the skill was observed on disk (discovery or change).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen_at: Option<String>,
    /// `skill.md` modification time at the last observation, used to detect
    /// skills edited outside the app.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_mtime: Option<String>,
}

/// The workspace skill status file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillsStatus {
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    /// Keyed by skill name so the UI can toggle one entry without touching the
    /// rest of the file.
    pub skills: BTreeMap<String, SkillStatusEntry>,
}

impl Default for SkillsStatus {
    fn default() -> Self {
        Self {
            version: SKILL_STATUS_VERSION,
            updated_at: None,
            skills: BTreeMap::new(),
        }
    }
}

fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339()
}

/// Load the status file; a missing or unreadable file is an empty status.
fn load_status_file(path: &Path) -> SkillsStatus {
    fs::read_to_string(path)
        .ok()
        .and_then(|content| serde_json::from_str::<SkillsStatus>(&content).ok())
        .unwrap_or_default()
}

fn write_status_file(path: &Path, status: &SkillsStatus) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_string_pretty(status).map_err(|e| e.to_string())?;
    fs::write(path, json).map_err(|e| e.to_string())
}

/// Locate the skill document inside a skill directory.
///
/// This app's own skills use a lower-case `skill.md`, while imported skill
/// packages commonly use the upper-case `SKILL.md` convention. Both are
/// accepted (the lower-case name first, so platform instances where the
/// filesystem is case-sensitive resolve app-authored files deterministically).
pub(crate) fn find_skill_file(skill_dir: &Path) -> Option<PathBuf> {
    for file_name in ["skill.md", "SKILL.md"] {
        let candidate = skill_dir.join(file_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Every skill directory on disk as `(folder name, skill file path)`.
pub(crate) fn scan_skill_dirs(skills_root: &Path) -> Vec<(String, PathBuf)> {
    if !skills_root.is_dir() {
        return Vec::new();
    }

    fs::read_dir(skills_root)
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok())
                .filter(|entry| entry.path().is_dir())
                .filter_map(|entry| {
                    let name = entry.file_name().into_string().ok()?;
                    if is_backup_artifact(&name) {
                        return None;
                    }
                    let skill_file = find_skill_file(&entry.path())?;
                    Some((name, skill_file))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Backup artifacts created by the tool layer (`<name>.bak.<n>`) sit next to
/// the original — a deleted skill folder is copied there before removal.
///
/// They are not skills: a backup folder still contains the original
/// `skill.md`, so scanning it would advertise the same skill twice.
fn is_backup_artifact(folder: &str) -> bool {
    let Some((_, suffix)) = folder.rsplit_once(".bak.") else {
        return false;
    };
    !suffix.is_empty() && suffix.chars().all(|c| c.is_ascii_digit())
}

fn skill_md_mtime(skill_file: &Path) -> Option<String> {
    let modified = fs::metadata(skill_file).ok()?.modified().ok()?;
    let stamp: chrono::DateTime<chrono::Utc> = modified.into();
    Some(stamp.to_rfc3339())
}

/// Fold the skills currently on disk into `status`. Returns `true` when a new
/// entry was discovered or an existing one observed a changed file.
///
/// Entries are keyed by the skill's frontmatter `name` — the same identity the
/// Skills panel toggles and the chat deliverable (`use_skill`,
/// `filter_existing_skills`) resolves — not by the folder name, which may
/// differ (zip downloads, renamed folders). A skill file that fails to parse
/// falls back to the folder name so its metadata is still tracked; once it
/// parses, that fallback entry is folded into the declared name (enablement is
/// carried over, nothing is dropped) instead of lingering as a second identity.
fn refresh_skill_status(status: &mut SkillsStatus, skills_root: &Path) -> bool {
    let mut changed = false;
    let observed_at = now_rfc3339();

    for (folder, skill_file) in scan_skill_dirs(skills_root) {
        let mtime = skill_md_mtime(&skill_file);
        let name = fs::read_to_string(&skill_file)
            .ok()
            .and_then(|content| parse_skill_md(&content).ok())
            .map(|skill| skill.name)
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| folder.clone());
        let name = name.trim().to_string();

        // A folder first scanned while its skill file did not parse left an
        // entry under the folder name. Once the file parses that entry is a
        // second identity for the same skill: the panel only lists frontmatter
        // names, so it is invisible there while `filter_existing_skills` still
        // counts it — a badge no switch in the panel can clear. Fold it into
        // the declared name (keeping the selection) and drop the stale key.
        if name != folder {
            if let Some(legacy) = status.skills.remove(&folder) {
                let entry = status
                    .skills
                    .entry(name.clone())
                    .or_insert_with(|| SkillStatusEntry {
                        enabled: false,
                        source: SKILL_SOURCE_SELF_EVOLUTION.to_string(),
                        enabled_at: None,
                        updated_at: Some(observed_at.clone()),
                        last_seen_at: Some(observed_at.clone()),
                        file_mtime: mtime.clone(),
                    });
                if legacy.enabled && !entry.enabled {
                    entry.enabled = true;
                    entry.enabled_at = legacy
                        .enabled_at
                        .clone()
                        .or_else(|| Some(observed_at.clone()));
                    entry.updated_at = Some(observed_at.clone());
                }
                if entry.enabled_at.is_none() {
                    entry.enabled_at = legacy.enabled_at;
                }
                changed = true;
            }
        }

        match status.skills.get_mut(&name) {
            Some(entry) => {
                if entry.file_mtime != mtime {
                    entry.file_mtime = mtime;
                    entry.last_seen_at = Some(observed_at.clone());
                    changed = true;
                }
            }
            None => {
                status.skills.insert(
                    name,
                    SkillStatusEntry {
                        enabled: false,
                        source: SKILL_SOURCE_SELF_EVOLUTION.to_string(),
                        enabled_at: None,
                        updated_at: Some(observed_at.clone()),
                        last_seen_at: Some(observed_at.clone()),
                        file_mtime: mtime,
                    },
                );
                changed = true;
            }
        }
    }

    changed
}

/// Read the workspace skill status, folding in any skill that appeared on disk.
///
/// Called on startup, after a workspace switch and whenever the Skills panel
/// opens. The merged view is persisted (best effort) so newly discovered
/// skills keep their metadata; entries are never removed here.
pub(crate) fn get_skills_status(state: State<'_, AppState>) -> SkillsStatus {
    let workspace_dir = crate::util::lock_recover(&state.workspace_dir).clone();
    let status_path = crate::workspace::skills_status_path(&workspace_dir);
    let mut status = load_status_file(&status_path);

    if refresh_skill_status(&mut status, &crate::workspace::skills_root(&workspace_dir)) {
        status.version = SKILL_STATUS_VERSION;
        status.updated_at = Some(now_rfc3339());
        let _ = write_status_file(&status_path, &status);
    }

    status
}

/// Persist the workspace skill status (enablement + metadata).
///
/// The stored file is the merge *base*: incoming entries are added/updated,
/// everything else is kept, so a stale UI snapshot can never drop another
/// entry or a selection.
///
/// Merge rules:
/// - `source` is backend-owned: it comes from the stored entry, and a skill
///   that appears without one is recorded as created outside the panel.
/// - `enabled_at` is stamped when an entry is switched on (or first enabled).
/// - Entries are only ever added or updated, never dropped — a deleted skill
///   folder must not erase the user's selection for when it returns.
pub(crate) fn save_skills_status(
    state: State<'_, AppState>,
    status: SkillsStatus,
) -> Result<(), String> {
    let workspace_dir = crate::util::lock_recover(&state.workspace_dir).clone();
    let status_path = crate::workspace::skills_status_path(&workspace_dir);
    let stored = load_status_file(&status_path);
    let now = now_rfc3339();

    let mut merged = stored;
    merged.version = SKILL_STATUS_VERSION;
    merged.updated_at = Some(now.clone());

    for (name, incoming) in status.skills {
        let name = name.trim().to_string();
        if name.is_empty() {
            continue;
        }

        let previous = merged.skills.get(&name).cloned();
        let was_enabled = previous.as_ref().map(|entry| entry.enabled).unwrap_or(false);
        let source = previous
            .as_ref()
            .map(|entry| entry.source.clone())
            .filter(|source| !source.trim().is_empty())
            .unwrap_or_else(|| SKILL_SOURCE_SELF_EVOLUTION.to_string());

        let enabled_at = if incoming.enabled {
            match previous.as_ref().and_then(|entry| entry.enabled_at.clone()) {
                Some(existing) if was_enabled => Some(existing),
                _ => Some(now.clone()),
            }
        } else {
            previous.as_ref().and_then(|entry| entry.enabled_at.clone())
        };

        merged.skills.insert(
            name,
            SkillStatusEntry {
                enabled: incoming.enabled,
                source,
                enabled_at,
                updated_at: Some(now.clone()),
                last_seen_at: previous
                    .as_ref()
                    .and_then(|entry| entry.last_seen_at.clone())
                    .or(incoming.last_seen_at),
                file_mtime: previous
                    .as_ref()
                    .and_then(|entry| entry.file_mtime.clone())
                    .or(incoming.file_mtime),
            },
        );
    }

    write_status_file(&status_path, &merged)
}

/// Record that the Skills panel wrote this skill (`save_skill`).
pub(crate) fn mark_skill_source(workspace_dir: &Path, name: &str, source: &str) {
    let status_path = crate::workspace::skills_status_path(workspace_dir);
    let mut status = load_status_file(&status_path);
    let now = now_rfc3339();

    let entry = status.skills.entry(name.to_string()).or_default();
    entry.source = source.to_string();
    entry.updated_at = Some(now.clone());

    status.version = SKILL_STATUS_VERSION;
    status.updated_at = Some(now);
    let _ = write_status_file(&status_path, &status);
}

pub(crate) fn list_skills(state: State<'_, AppState>) -> Vec<Skill> {
    let workspace_dir = crate::util::lock_recover(&state.workspace_dir).clone();
    let skills_root = crate::workspace::skills_root(&workspace_dir);

    // `.data/skills` is created on demand (Skills panel, self-evolution), so a
    // missing directory simply means there are no workspace skills yet.
    let mut skills = Vec::new();
    for (folder, skill_file) in scan_skill_dirs(&skills_root) {
        match fs::read_to_string(&skill_file)
            .map_err(|err| format!("cannot read {}: {err}", skill_file.display()))
            .and_then(|content| parse_skill_md(&content))
        {
            Ok(skill) => skills.push(skill),
            // A broken frontmatter must not vanish without a trace — that is
            // undiagnosable from the UI (the skill just does not exist).
            Err(err) => crate::util::lock_recover(&state.logger)
                .log("WARN", &format!("Skill '{folder}' skipped: {err}")),
        }
    }
    skills
}

pub(crate) fn save_skill(state: State<'_, AppState>, skill: Skill) -> Result<(), String> {
    let md = skill_to_md(&skill)?;
    let workspace_dir = crate::util::lock_recover(&state.workspace_dir).clone();
    let skill_dir = crate::workspace::skills_root(&workspace_dir).join(&skill.name);
    fs::create_dir_all(&skill_dir).map_err(|e| e.to_string())?;
    fs::write(skill_dir.join("skill.md"), md).map_err(|e| e.to_string())?;

    // The status entry survives the write: editing a skill keeps its
    // enablement, only the origin is stamped as panel-authored.
    mark_skill_source(&workspace_dir, &skill.name, SKILL_SOURCE_USER);
    Ok(())
}

/// Reject a skill name that would escape the skills root or collide with a
/// backup artifact. The name doubles as the folder name, so this is the only
/// path-safety gate for programmatic skill writes (the panel validates too).
pub fn validate_skill_name(name: &str) -> Result<(), String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("skill name cannot be empty".to_string());
    }
    if trimmed != name {
        return Err("skill name cannot have leading or trailing whitespace".to_string());
    }
    if trimmed.starts_with('.') {
        return Err("skill name cannot start with a dot".to_string());
    }
    if trimmed.contains("..")
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains(':')
    {
        return Err(format!("invalid skill name '{name}': path separators are not allowed"));
    }
    if is_backup_artifact(trimmed) {
        return Err(format!("invalid skill name '{name}': backup artifact"));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Err(format!(
            "invalid skill name '{name}': use letters, digits, '-', '_' or '.'"
        ));
    }
    Ok(())
}

/// Write a skill document on behalf of `memory consolidate`, keeping a
/// `.bak.<n>` copy of the previous version and stamping its origin.
pub fn write_skill_with_backup(
    workspace_dir: &Path,
    skill: &Skill,
) -> Result<PathBuf, String> {
    validate_skill_name(&skill.name)?;
    let md = skill_to_md(skill)?;
    let skill_dir = crate::workspace::skills_root(workspace_dir).join(&skill.name);
    fs::create_dir_all(&skill_dir).map_err(|error| error.to_string())?;
    let skill_file = skill_dir.join("skill.md");

    if skill_file.is_file() {
        let mut index = 1;
        loop {
            let candidate = skill_dir.join(format!("skill.md.bak.{index}"));
            if !candidate.exists() {
                fs::copy(&skill_file, &candidate).map_err(|error| error.to_string())?;
                break;
            }
            index += 1;
        }
    }

    fs::write(&skill_file, md).map_err(|error| error.to_string())?;
    mark_skill_source(workspace_dir, &skill.name, SKILL_SOURCE_SELF_EVOLUTION);
    Ok(skill_file)
}

/// Where a skill came from (`user` | `self-evolution`), when the status file
/// records it. `None` means the skill was never observed by the panel.
pub fn skill_source(workspace_dir: &Path, name: &str) -> Option<String> {
    let status = load_status_file(&crate::workspace::skills_status_path(workspace_dir));
    status
        .skills
        .get(name)
        .map(|entry| entry.source.clone())
        .filter(|source| !source.is_empty())
}

/// Turn a skill on in the workspace status file.
///
/// A consolidated archive must be enabled, otherwise it is not part of
/// `skill_ids` and its description never reaches the prompt — the entries
/// would silently vanish from the model's world.
pub fn enable_skill_for_workspace(workspace_dir: &Path, name: &str) -> Result<(), String> {
    validate_skill_name(name)?;
    let status_path = crate::workspace::skills_status_path(workspace_dir);
    let mut status = load_status_file(&status_path);
    let skills_root = crate::workspace::skills_root(workspace_dir);

    // Fold in the skill that was just written so it has a status entry.
    let _ = refresh_skill_status(&mut status, &skills_root);

    let now = now_rfc3339();
    let entry = status.skills.entry(name.to_string()).or_default();
    if !entry.enabled {
        entry.enabled = true;
        entry.enabled_at = Some(now.clone());
    }
    entry.updated_at = Some(now.clone());
    if entry.source.is_empty() {
        entry.source = SKILL_SOURCE_SELF_EVOLUTION.to_string();
    }
    entry.last_seen_at = Some(now);

    status.version = SKILL_STATUS_VERSION;
    status.updated_at = Some(now_rfc3339());
    write_status_file(&status_path, &status)
}

pub(crate) fn delete_skill(state: State<'_, AppState>, name: String) -> Result<(), String> {
    let workspace_dir = crate::util::lock_recover(&state.workspace_dir).clone();
    let skill_dir = crate::workspace::skills_root(&workspace_dir).join(&name);
    fs::remove_dir_all(skill_dir).map_err(|e| e.to_string())
}

/// Return the subset of `names` that currently resolve to a loadable skill.
///
/// Read-only helper for the UI: the persisted selection keeps names whose
/// folder has gone missing, and this decides which of them can actually be
/// sent to the model right now. Resolution mirrors the chat runtime
/// (`resolve_skill_by_name`), so the returned names always load. A name must
/// also *be* the skill it resolves to: `resolve_skill_by_name` accepts a folder
/// name as an alias (zip imports), but an alias is not an identity the panel
/// can toggle, so counting one leaves a badge the user cannot clear. It never
/// writes, so a temporarily absent skill is never dropped from the status
/// file.
fn resolves_to_name(skills_dir: &Path, name: &str) -> bool {
    let Ok(resolved) = resolve_skill_by_name(skills_dir, name) else {
        return false;
    };
    let declared = resolved.skill.name.trim();
    // A skill without a frontmatter name is identified by its folder.
    declared.is_empty() || declared.eq_ignore_ascii_case(name.trim())
}

pub(crate) fn filter_existing_skills(state: State<'_, AppState>, names: Vec<String>) -> Vec<String> {
    if names.is_empty() {
        return names;
    }

    let workspace_dir = crate::util::lock_recover(&state.workspace_dir).clone();
    let skills_root = crate::workspace::skills_root(&workspace_dir);

    names
        .into_iter()
        .filter(|name| resolves_to_name(&skills_root, name))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The self-evolution block must only describe tools its audience actually
    /// holds: a sub-agent with a bare file/shell set used to be handed the
    /// whole experience + evolution-memory contract (~2.5k characters) for
    /// tools it cannot call, on every task's first request.
    #[test]
    fn self_evolution_prompt_describes_only_the_tools_the_audience_holds() {
        let root = Path::new("E:/ws");
        let bare = ["file_actions".to_string(), "run_shell".to_string()];

        let text = self_evolution_prompt(Some(root), true, false, &bare);
        assert!(text.starts_with("SELF-EVOLUTION"));
        assert!(text.contains("`./.data/skills`"));
        assert!(!text.contains("EXPERIENCE PACKAGES"));
        assert!(!text.contains("EVOLUTION MEMORY"));
        assert!(!text.contains("TRUST CALIBRATION"));
        // The dangling pointer to a section that is not there must be gone too.
        assert!(!text.contains("experience store described below"));

        let full = [
            "memory".to_string(),
            "experience".to_string(),
            "file_actions".to_string(),
        ];
        let text = self_evolution_prompt(Some(root), false, true, &full);
        assert!(text.contains("EXPERIENCE PACKAGES"));
        assert!(text.contains("experience store described below"));
        assert!(text.contains("EVOLUTION MEMORY"));
        assert!(text.contains("TRUST CALIBRATION"));
        assert!(text.contains("ARCHIVING MEMORY INTO A SKILL"));
        // No trailing separator when the block ends here.
        assert!(!text.ends_with('\n'));
    }

    /// The conflict contract is stated ONCE, in the `memory` tool
    /// description: the prompt block is a pointer, so the two cannot drift into
    /// two versions of the same semantics (they already had: the prompt copy
    /// dropped the `+1` on a plain re-add and the whole `never kept at low trust` clause).
    #[test]
    fn trust_calibration_stays_a_pointer_in_the_prompt() {
        let text = self_evolution_prompt(
            Some(Path::new("E:/ws")),
            false,
            true,
            &["memory".to_string()],
        );
        let start = text.find("TRUST CALIBRATION").expect("block present");
        let rest = &text[start..];
        let block = &rest[..rest.find("\n\n").unwrap_or(rest.len())];
        assert!(block.contains("tool description"), "{block}");
        assert!(
            block.chars().count() < 400,
            "grew into a second contract: {block}"
        );
        // Details that must live in exactly one place.
        for detail in ["confidence 2", "never kept at low trust", "every copy"] {
            assert!(
                !block.contains(detail),
                "{detail} duplicated in the prompt: {block}"
            );
        }
    }

    fn write_skill(root: &Path, folder: &str, declared_name: &str, file_name: &str) {
        let dir = root.join(folder);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join(file_name),
            format!(
                "---\nname: {declared_name}\ndescription: test skill\n---\n\nBody of {declared_name}.\n"
            ),
        )
        .unwrap();
    }

    struct TempSkillsRoot(PathBuf);

    impl TempSkillsRoot {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "rabbit-chat-studio-skills-test-{}-{}",
                tag,
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            TempSkillsRoot(dir)
        }
    }

    impl Drop for TempSkillsRoot {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// A skill imported from a zip archive: folder `x-main` with an upper-case
    /// `SKILL.md` declaring `name: x`. It must be discoverable, listed, and
    /// resolvable both ways.
    #[test]
    fn resolves_zip_imported_skill_by_frontmatter_and_folder_name() {
        let root = TempSkillsRoot::new("zip-import");
        write_skill(&root.0, "gracker-writing-main", "gracker-writing", "SKILL.md");

        // Discoverable despite the upper-case file name.
        let scanned = scan_skill_dirs(&root.0);
        assert_eq!(scanned.len(), 1);
        assert_eq!(scanned[0].0, "gracker-writing-main");

        // Resolve by the frontmatter name (model-facing identity).
        let by_declared = resolve_skill_by_name(&root.0, "gracker-writing").unwrap();
        assert_eq!(by_declared.skill.name, "gracker-writing");

        // Resolve by the folder name too.
        let by_folder = resolve_skill_by_name(&root.0, "gracker-writing-main").unwrap();
        assert_eq!(by_folder.skill.name, "gracker-writing");

        // Unknown names still fail.
        assert!(resolve_skill_by_name(&root.0, "nope").is_err());
        assert!(resolve_skill_by_name(&root.0, "").is_err());
    }

    /// The reported bug: the panel toggles/status use the frontmatter `name`
    /// (`x`), so a pre-existing enabled entry under that name must keep its
    /// `enabled` flag when the on-disk folder is keyed differently
    /// (`x-main`). It must NOT be re-keyed to the folder name and reset to
    /// disabled, which is what emptied the selection on every panel open.
    #[test]
    fn refresh_keys_status_by_frontmatter_name_and_preserves_enablement() {
        let root = TempSkillsRoot::new("refresh-keys");
        write_skill(&root.0, "gracker-writing-main", "gracker-writing", "SKILL.md");

        // Status as left behind by an earlier session: the skill was enabled
        // through the panel under its frontmatter name; the folder entry
        // (non-parse state aside) may also exist from an older refresh.
        let mut status = SkillsStatus::default();
        status.skills.insert(
            "gracker-writing".to_string(),
            SkillStatusEntry {
                enabled: true,
                source: SKILL_SOURCE_SELF_EVOLUTION.to_string(),
                ..SkillStatusEntry::default()
            },
        );

        refresh_skill_status(&mut status, &root.0);

        let entry = status.skills.get("gracker-writing").expect("frontmatter entry");
        assert!(entry.enabled, "enablement must survive the refresh");
        assert!(entry.file_mtime.is_some(), "mtime must be refreshed");

        // No second entry under the folder name is created for the same skill.
        assert!(!status.skills.contains_key("gracker-writing-main"));
    }

    /// A folder first scanned while its skill file did not parse left a status
    /// entry under the folder name. Once the file parses, that entry must be
    /// folded into the frontmatter name: the panel only lists frontmatter
    /// names, so the leftover made the skills badge show a count that no
    /// switch in the panel could clear.
    #[test]
    fn refresh_folds_legacy_folder_entry_into_declared_name() {
        let root = TempSkillsRoot::new("legacy-folder-key");
        write_skill(
            &root.0,
            "windows-shell-gotchas",
            "windows-environment",
            "skill.md",
        );

        let mut status = SkillsStatus::default();
        status.skills.insert(
            "windows-shell-gotchas".to_string(),
            SkillStatusEntry {
                enabled: true,
                source: SKILL_SOURCE_SELF_EVOLUTION.to_string(),
                enabled_at: Some("2026-11-22T12:01:02Z".to_string()),
                ..SkillStatusEntry::default()
            },
        );

        refresh_skill_status(&mut status, &root.0);

        assert!(
            !status.skills.contains_key("windows-shell-gotchas"),
            "the folder-keyed legacy entry must be gone"
        );
        let entry = status
            .skills
            .get("windows-environment")
            .expect("declared entry");
        assert!(entry.enabled, "enablement must survive the migration");
        assert!(entry.enabled_at.is_some());
        assert!(entry.file_mtime.is_some(), "mtime must be refreshed");
    }

    /// The folder alias still resolves for an explicit `use_skill` call, but it
    /// is not a status identity: only names the panel can show are counted.
    #[test]
    fn filter_identity_rejects_folder_alias_of_another_name() {
        let root = TempSkillsRoot::new("identity");
        write_skill(&root.0, "gracker-writing-main", "gracker-writing", "SKILL.md");
        write_skill(&root.0, "code-reviewer", "code-reviewer", "skill.md");

        assert!(resolves_to_name(&root.0, "gracker-writing"));
        assert!(!resolves_to_name(&root.0, "gracker-writing-main"));
        assert!(resolves_to_name(&root.0, "code-reviewer"));
        assert!(!resolves_to_name(&root.0, "missing"));
    }

    /// Workspace skills written by the app itself keep resolving exactly as
    /// before (folder name == frontmatter name, lower-case file).
    #[test]
    fn resolves_own_panel_skills_unchanged() {
        let root = TempSkillsRoot::new("panel-skill");
        write_skill(&root.0, "code-reviewer", "code-reviewer", "skill.md");

        let resolved = resolve_skill_by_name(&root.0, "code-reviewer").unwrap();
        assert_eq!(resolved.skill.name, "code-reviewer");
        assert_eq!(resolved.skill_dir, root.0.join("code-reviewer"));

        let mut status = SkillsStatus::default();
        assert!(refresh_skill_status(&mut status, &root.0), "new skill discovered");
        assert!(status.skills.contains_key("code-reviewer"));
        assert!(!status
            .skills
            .get("code-reviewer")
            .unwrap()
            .enabled, "newly discovered skills start disabled");
    }

    /// Frontmatter as written by hand / copied from an imported skill: the
    /// tool list is a comma-separated scalar (valid YAML, but not a sequence)
    /// and the Claude-skill keys `user-invocable` / `argument-hint` are present.
    /// It must parse, otherwise the skill is silently invisible everywhere.
    #[test]
    fn parses_frontmatter_with_comma_separated_allowed_tools() {
        let content = r#"---
name: patent-disclosure-skill
description: "中国专利技能：挖掘专利点 | China patents: mine patent points"
version: "5.1.0"
user-invocable: true
argument-hint: "[可选：项目路径 / 交底书]"
allowed-tools: Read, Write, Edit, Grep, Glob, WebSearch, Bash
---

# 正文
"#;
        let skill = parse_skill_md(content).expect("frontmatter must parse");
        assert_eq!(skill.name, "patent-disclosure-skill");
        assert_eq!(
            skill.allowed_tools,
            vec!["Read", "Write", "Edit", "Grep", "Glob", "WebSearch", "Bash"]
        );
        assert_eq!(skill.version.as_deref(), Some("5.1.0"));

        // The panel rewrites the frontmatter on save; the list must survive the
        // round-trip in the canonical (sequence) form.
        let rewritten = skill_to_md(&skill).unwrap();
        let reparsed = parse_skill_md(&rewritten).unwrap();
        assert_eq!(reparsed.allowed_tools, skill.allowed_tools);

        // And a real scan of the folder must advertise it.
        let root = TempSkillsRoot::new("patent-skill");
        let dir = root.0.join("patent-disclosure-skill");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("SKILL.md"), content).unwrap();
        assert!(resolve_skill_by_name(&root.0, "patent-disclosure-skill").is_ok());
        let mut status = SkillsStatus::default();
        refresh_skill_status(&mut status, &root.0);
        assert!(status.skills.contains_key("patent-disclosure-skill"));
    }

    /// The sequence form, unquoted numeric `version` and single-entry
    /// `allowed-commands` (a program with arguments) are all accepted.
    #[test]
    fn parses_sequence_lists_and_scalar_versions() {
        let content = r#"---
name: mixed-forms
description: seq form
version: 1.0
allowed-tools: ["Read", "Write"]
allowed-commands: python3 -m pytest
---

body
"#;
        let skill = parse_skill_md(content).expect("frontmatter must parse");
        assert_eq!(skill.allowed_tools, vec!["Read", "Write"]);
        assert_eq!(skill.version.as_deref(), Some("1.0"));
        assert_eq!(skill.allowed_commands, vec!["python3 -m pytest"]);
    }

    /// Deleting a skill in self-evolution mode leaves a `demo.bak.1` folder
    /// next to it. It still contains the original `skill.md`, so it must not be
    /// advertised as a second skill with the same name.
    #[test]
    fn backup_folders_are_not_scanned_as_skills() {
        let root = TempSkillsRoot::new("backup-artifact");
        write_skill(&root.0, "demo", "demo", "skill.md");
        write_skill(&root.0, "demo.bak.1", "demo", "skill.md");

        let scanned = scan_skill_dirs(&root.0);
        assert_eq!(scanned.len(), 1);
        assert_eq!(scanned[0].0, "demo");

        let mut status = SkillsStatus::default();
        refresh_skill_status(&mut status, &root.0);
        assert_eq!(status.skills.len(), 1);
        assert!(status.skills.contains_key("demo"));
    }

    /// `source-memory` is what makes a consolidated skill reversible: it must
    /// survive the frontmatter round-trip performed by the Skills panel.
    #[test]
    fn source_memory_round_trips_through_frontmatter() {
        let content = r#"---
name: idc-archive
description: 上海机房运维归档
source-memory: [idc-shanghai-ssh, idc-shanghai-deploy]
---

# 上海机房
"#;
        let skill = parse_skill_md(content).expect("frontmatter must parse");
        assert_eq!(
            skill.source_memory,
            vec!["idc-shanghai-ssh", "idc-shanghai-deploy"]
        );

        let rewritten = skill_to_md(&skill).unwrap();
        assert!(rewritten.contains("source-memory"));
        let reparsed = parse_skill_md(&rewritten).unwrap();
        assert_eq!(reparsed.source_memory, skill.source_memory);
    }

    /// A skill name doubles as a folder name, so traversal must be refused
    /// before anything is written.
    #[test]
    fn skill_names_reject_traversal_and_backup_artifacts() {
        assert!(validate_skill_name("idc-archive").is_ok());
        assert!(validate_skill_name("demo.bak.2").is_err());
        assert!(validate_skill_name("../escape").is_err());
        assert!(validate_skill_name("a/b").is_err());
        assert!(validate_skill_name("a\\b").is_err());
        assert!(validate_skill_name(".hidden").is_err());
        assert!(validate_skill_name("").is_err());
    }

    /// A consolidated skill is written *and* enabled: an enabled skill is the
    /// only way its description reaches the prompt.
    #[test]
    fn write_and_enable_a_consolidated_skill() {
        let root = TempSkillsRoot::new("consolidate-write");
        // `write_skill_with_backup` needs a workspace layout, so build one.
        let workspace = root.0.clone();
        let skill = Skill {
            name: "idc-archive".to_string(),
            description: "上海机房运维归档".to_string(),
            version: None,
            author: None,
            allowed_commands: Vec::new(),
            allowed_tools: Vec::new(),
            context: None,
            agent: None,
            license: None,
            source_memory: vec!["idc-ssh".to_string()],
            system_prompt: "# 上海机房\n\n10.0.0.1\n".to_string(),
        };

        let file = write_skill_with_backup(&workspace, &skill).unwrap();
        assert!(file.is_file());
        assert!(file.ends_with("idc-archive/skill.md"));

        enable_skill_for_workspace(&workspace, "idc-archive").unwrap();
        let status: SkillsStatus = serde_json::from_str(
            &fs::read_to_string(crate::workspace::skills_status_path(&workspace)).unwrap(),
        )
        .unwrap();
        assert!(status.skills.get("idc-archive").unwrap().enabled);
    }
}
