//! Plan mode — the built-in read-only planning skill.
//!
//! A conversation can be put in *plan mode* (`session_meta.plan_mode`, folded
//! into the turn's frozen `AppConfig::plan_mode` by `chat_completion`). While
//! the mode is on:
//!
//! 1. the tool payload is the fixed read-only set plus the [`PLAN_TOOL_NAME`]
//!    tool ([`plan_mode_tools`]) — not the Tools-panel selection, so the mode
//!    never depends on what the user happened to enable;
//! 2. every dispatched call passes [`refusal`] — a hand-crafted call, a
//!    replayed one, or a sub-agent's call is refused the same way the missing
//!    tool would be. Besides the plan file the mode opens two narrow scratch
//!    paths so a plan can be *measured* rather than guessed: `file_actions
//!    write` inside `<workspace>/.data/tmp/plan/<session_id>/` and one direct
//!    `run_shell` call running a script from that folder ([`plan_shell_error`]);
//! 3. the built-in skill instructions ([`prompt_block`]) are appended to the
//!    system prompt by `build_prompt_bundle`, only while the mode is on;
//! 4. the plan file (`<workspace>/.data/plans/<session_id>.md`) is written
//!    whole by the `plan`
//!    tool and read back / edited by the user in the plan review overlay
//!    (`ipc::plan` + `components/PlanReviewModal`).
//!
//! The feedback loop: the user edits the plan file in the overlay →
//! `ipc::plan::plan_save_edit` diffs old against new ([`edit_feedback`], a
//! unified diff whose hunk headers carry the old/new line numbers) and writes
//! the edited text back → the frontend sends that diff as the next user
//! message → the model calls `plan` again with the revised whole document.
//! "Start implementation" turns plan mode off and lets the model execute.
//!
//! The plan file is session state, not project content: it lives beside the
//! session's todos, is not part of the workspace backup, and keeps its
//! previous version as `<file>.bak.<n>` on every overwrite (the revision
//! number is that backup count + 1).

use serde::Serialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// Name of the one tool that writes the plan file.
pub const PLAN_TOOL_NAME: &str = "plan";

/// Folder name of the built-in skill seeded into `<workspace>/.data/skills`.
pub const PLAN_MODE_SKILL_NAME: &str = "plan-mode";

/// Default character cap on the feedback diff (`plan_feedback_max_chars` unset).
pub const DEFAULT_FEEDBACK_MAX_CHARS: usize = 12_000;
/// Default context lines of the feedback diff (`plan_diff_context_lines` unset).
pub const DEFAULT_DIFF_CONTEXT_LINES: usize = 3;

/// Tool ids the fixed read-only set is built from (`tools::get_all_tools`
/// takes these ids; the action enums are narrowed right after).
const READ_ONLY_TOOL_IDS: &[&str] = &[
    "file_actions",
    "memory",
    "todo_list",
    "history_recall",
    "session_activity",
    "calculator",
];

/// The `file_actions` actions plan mode advertises: the read-only four plus
/// `write`, which [`is_allowed`] confines to the session's script folder.
const PLAN_FILE_ACTIONS: &[&str] = &["read", "list", "search", "diff", "write"];

/// Interpreter → script extensions accepted for plan mode's shell exception
/// (one direct call of a script inside the session's script folder).
const SHELL_INTERPRETERS: &[(&str, &[&str])] = &[
    ("python", &["py"]),
    ("python3", &["py"]),
    ("py", &["py"]),
    ("node", &["js", "mjs", "cjs"]),
    ("pwsh", &["ps1"]),
    ("powershell", &["ps1"]),
    ("bash", &["sh"]),
    ("sh", &["sh"]),
];

/// Characters that make a command more than one plain script invocation.
/// `&` is checked separately: it is allowed only as the leading pwsh call
/// operator (`& ./.data/tmp/plan/<sid>/x.ps1`).
const SHELL_METACHARS: &[char] = &[
    ';', '|', '>', '<', '$', '`', '(', ')', '{', '}', '#', '\n', '\r',
];

/// Script bodies larger than this skip the plan-mode risk scan.
const PLAN_SCRIPT_RISK_SCAN_MAX_BYTES: u64 = 512 * 1024;

/// The token the compiled-in skill body uses for the session id; the seeded
/// copy keeps it, [`prompt_block`] substitutes the real id everywhere.
const SESSION_ID_TOKEN: &str = "<session_id>";

/// The `memory` actions that only read.
const MEMORY_READ_ACTIONS: &[&str] = &["get", "list", "search"];
/// The `todos` actions that are allowed in plan mode: `list` reads and `ask`
/// is the requirement-clarification form (it blocks the turn until the user
/// answers — no state is written).
const TODOS_PLAN_ACTIONS: &[&str] = &["list", "ask"];
/// The `session_activity` actions that only read.
const SESSION_ACTIVITY_READ_ACTIONS: &[&str] = &["list", "check", "recent"];

// ─── Tool ids ────────────────────────────────────────────────────────────────

/// The tool ids `AppConfig::effective_tools()` reports while plan mode is on
/// (and the ids [`plan_mode_tools`] builds the payload from).
pub fn plan_tool_ids() -> Vec<String> {
    READ_ONLY_TOOL_IDS
        .iter()
        .map(|id| id.to_string())
        .collect()
}

// ─── Storage ─────────────────────────────────────────────────────────────────

/// Workspace-relative path of a session's plan file (POSIX separators) — the
/// string the model and the UI both see.
pub fn session_plan_rel_path(session_id: &str) -> Result<String, String> {
    let id = crate::workspace::validate_session_id(session_id)?;
    Ok(format!(".data/plans/{id}.md"))
}

/// Absolute path of a session's plan file. `session_id` becomes a file name,
/// so it goes through [`crate::workspace::validate_session_id`] first.
pub fn session_plan_path(workspace: &Path, session_id: &str) -> Result<PathBuf, String> {
    let id = crate::workspace::validate_session_id(session_id)?;
    Ok(crate::workspace::plans_root(workspace).join(format!("{id}.md")))
}

/// The plan file as the UI (and the `plan` tool result) sees it.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PlanView {
    /// Workspace-relative path (`.data/plans/<session_id>.md`).
    pub path: String,
    pub content: String,
    /// 1 + the number of `.bak.<n>` backups kept beside the file.
    pub revision: u32,
    pub lines: usize,
    /// File mtime in epoch milliseconds.
    pub updated_at_ms: i64,
    /// The plan text before the latest write — the newest `.bak.<n>` beside
    /// the file (`None` on a first revision). The review overlay diffs against
    /// it to highlight what this revision added or removed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous: Option<String>,
}

/// Result of the user's edit submitted from the review overlay.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PlanEditOutcome {
    /// `false` when the submitted text equals what is on disk: nothing was
    /// written and no feedback message should be sent.
    pub changed: bool,
    pub path: String,
    pub revision: u32,
    pub lines: usize,
    /// Unified diff (before → after) to hand back to the model; `None` when
    /// unchanged.
    pub diff: Option<String>,
    /// True when `diff` was cut at the configured cap (the tail says to read
    /// the plan file for the rest).
    pub diff_truncated: bool,
}

/// One plan-edit diff, before it is wrapped into a [`PlanEditOutcome`].
#[derive(Debug, Clone, PartialEq)]
pub struct PlanDiff {
    pub text: String,
    pub truncated: bool,
    pub added: usize,
    pub removed: usize,
    pub hunks: usize,
}

/// File mtime in epoch milliseconds. Shared with `crate::research`: the report
/// file keeps its revisions the same way the plan file does.
pub(crate) fn file_updated_at_ms(path: &Path) -> i64 {
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|dur| dur.as_millis() as i64)
        .unwrap_or(0)
}

/// Count the `<file>.bak.<n>` backups beside `path` — the revision is that
/// count + 1 (every overwrite takes the next free backup slot).
pub(crate) fn backup_count(path: &Path) -> u32 {
    let Some(parent) = path.parent() else {
        return 0;
    };
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return 0;
    };
    let prefix = format!("{name}.bak.");
    let mut count = 0u32;
    if let Ok(entries) = std::fs::read_dir(parent) {
        for entry in entries.flatten() {
            if let Some(file_name) = entry.file_name().to_str() {
                if let Some(rest) = file_name.strip_prefix(&prefix) {
                    if rest.parse::<u32>().is_ok() {
                        count += 1;
                    }
                }
            }
        }
    }
    count
}

pub(crate) fn next_backup_path(path: &Path) -> Result<PathBuf, String> {
    let Some(parent) = path.parent() else {
        return Err(format!(
            "Cannot create backup for '{}': missing parent directory",
            path.display()
        ));
    };
    let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
        return Err(format!(
            "Cannot create backup for '{}': invalid file name",
            path.display()
        ));
    };
    for index in 1.. {
        let candidate = parent.join(format!("{file_name}.bak.{index}"));
        if !candidate.exists() {
            return Ok(candidate);
        }
    }
    Err(format!("Cannot create backup for '{}'", path.display()))
}

/// The text of the newest `<file>.bak.<n>` (the highest `n`), when there is
/// one — the revision the current plan file replaced.
pub(crate) fn previous_backup_content(path: &Path) -> Option<String> {
    let parent = path.parent()?;
    let name = path.file_name().and_then(|name| name.to_str())?;
    let prefix = format!("{name}.bak.");
    let mut newest: Option<(u32, PathBuf)> = None;
    for entry in std::fs::read_dir(parent).ok()?.flatten() {
        let file_name = entry.file_name();
        let Some(rest) = file_name.to_str().and_then(|name| name.strip_prefix(&prefix)) else {
            continue;
        };
        let Ok(index) = rest.parse::<u32>() else {
            continue;
        };
        if newest.as_ref().map_or(true, |(best, _)| index > *best) {
            newest = Some((index, entry.path()));
        }
    }
    let (_, newest_path) = newest?;
    std::fs::read_to_string(newest_path).ok()
}

/// Read a session's plan file, or `None` when it has none yet.
pub fn read_plan(workspace: &Path, session_id: &str) -> Option<PlanView> {
    let file = session_plan_path(workspace, session_id).ok()?;
    let content = std::fs::read_to_string(&file).ok()?;
    Some(PlanView {
        path: session_plan_rel_path(session_id).ok()?,
        revision: backup_count(&file) + 1,
        lines: content.lines().count(),
        updated_at_ms: file_updated_at_ms(&file),
        previous: previous_backup_content(&file),
        content,
    })
}

/// Write the session's plan file whole. The previous content is kept as the
/// next `<file>.bak.<n>`; an identical rewrite is a no-op (no backup, no
/// revision bump).
pub fn write_plan(workspace: &Path, session_id: &str, content: &str) -> Result<PlanView, String> {
    let file = session_plan_path(workspace, session_id)?;
    if let Ok(existing) = std::fs::read_to_string(&file) {
        if existing == content {
            return read_plan(workspace, session_id)
                .ok_or_else(|| "the plan file vanished after writing".to_string());
        }
    }
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
    }
    if file.exists() {
        let backup = next_backup_path(&file)?;
        std::fs::copy(&file, &backup)
            .map_err(|e| format!("failed to back up '{}': {e}", file.display()))?;
    }
    crate::workspace::write_atomic(&file, content.as_bytes())
        .map_err(|e| format!("failed to write '{}': {e}", file.display()))?;
    read_plan(workspace, session_id)
        .ok_or_else(|| "the plan file vanished after writing".to_string())
}

/// The overlay's save: compare the disk copy with the edited text, diffs it
/// (see [`edit_feedback`]) and writes the edit back.
///
/// A conversation with no plan file yet refuses the edit — a direct IPC call
/// must not conjure a plan the model never wrote.
pub fn save_edit(
    workspace: &Path,
    session_id: &str,
    content: &str,
    context_lines: usize,
    max_chars: usize,
) -> Result<PlanEditOutcome, String> {
    let Some(current) = read_plan(workspace, session_id) else {
        return Err("this conversation has no plan file yet".to_string());
    };
    let Some(diff) = edit_feedback(
        &current.content,
        content,
        &current.path,
        context_lines,
        max_chars,
    ) else {
        return Ok(PlanEditOutcome {
            changed: false,
            path: current.path,
            revision: current.revision,
            lines: current.lines,
            diff: None,
            diff_truncated: false,
        });
    };
    let view = write_plan(workspace, session_id, content)?;
    Ok(PlanEditOutcome {
        changed: true,
        path: view.path,
        revision: view.revision,
        lines: view.lines,
        diff: Some(diff.text),
        diff_truncated: diff.truncated,
    })
}

/// Copy a session's plan file to its fork. A missing source file is normal
/// (the conversation never produced a plan) and leaves the target without one.
pub fn copy_plan(workspace: &Path, from: &str, to: &str) {
    let (Ok(source), Ok(target)) = (
        session_plan_path(workspace, from),
        session_plan_path(workspace, to),
    ) else {
        return;
    };
    if !source.exists() {
        return;
    }
    if let Some(parent) = target.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::copy(&source, &target);
}

// ─── Diff feedback ───────────────────────────────────────────────────────────

/// Build the unified diff that reports the user's edit back to the model: the
/// hunk headers (`@@ -a,b +c,d @@`) are the *position*, the `-`/`+` lines the
/// *content*. `None` when the two texts are identical.
///
/// `max_chars` caps the returned text (`0` = uncapped); when the cap bites, a
/// last line says the diff was cut and the model should read the plan file.
pub fn edit_feedback(
    old: &str,
    new: &str,
    path_label: &str,
    context_lines: usize,
    max_chars: usize,
) -> Option<PlanDiff> {
    let normalize = |text: &str| text.replace("\r\n", "\n");
    let old = normalize(old);
    let new = normalize(new);
    if old == new {
        return None;
    }

    let patch = diffy::DiffOptions::new()
        .set_context_len(context_lines.max(1))
        .set_original_filename(format!("{path_label} (before)"))
        .set_modified_filename(format!("{path_label} (after)"))
        .create_patch(&old, &new);

    let mut added = 0usize;
    let mut removed = 0usize;
    for line in patch.hunks().iter().flat_map(|hunk| hunk.lines()) {
        match line {
            diffy::Line::Insert(_) => added += 1,
            diffy::Line::Delete(_) => removed += 1,
            diffy::Line::Context(_) => {}
        }
    }
    let hunks = patch.hunks().len();
    let full = patch.to_string();
    let (text, truncated) = if max_chars > 0 && full.chars().count() > max_chars {
        let cut: String = full.chars().take(max_chars).collect();
        (
            format!(
                "{cut}\n… (diff truncated at {max_chars} characters — read the plan file for the full text)"
            ),
            true,
        )
    } else {
        (full, false)
    };
    Some(PlanDiff {
        text,
        truncated,
        added,
        removed,
        hunks,
    })
}

// ─── Scratch scripts (the plan-mode write / run exception) ───────────────────

/// Workspace-relative spelling of a session's plan-script folder
/// (`.data/tmp/plan/<session_id>`).
pub fn session_scripts_rel_root(session_id: &str) -> Result<String, String> {
    let id = crate::workspace::validate_session_id(session_id)?;
    Ok(format!(".data/tmp/plan/{id}"))
}

/// Absolute script folder of a session (`<workspace>/.data/tmp/plan/<sid>`).
pub fn session_script_root(workspace: &Path, session_id: &str) -> Result<PathBuf, String> {
    crate::workspace::session_plan_scripts_root(workspace, session_id)
}

/// Whether a `file_actions write` target stays inside the session's script
/// folder — the one plain write plan mode opens besides the `plan` tool.
/// `..` escapes, project files and another session's folder all fail the
/// containment check.
fn scratch_write_allowed(workspace: &Path, session_id: Option<&str>, input_path: &str) -> bool {
    let Some(session_id) = session_id else {
        return false;
    };
    let Ok(root) = session_script_root(workspace, session_id) else {
        return false;
    };
    let Ok((absolute, _relative)) = crate::tools::paths::resolve_input_path(workspace, input_path)
    else {
        return false;
    };
    crate::tools::paths::path_is_within_lenient(&absolute, &root)
}

/// Split a single-line command into tokens, honouring single and double
/// quotes. `None` when a quote is left open (the shell would wait for it).
fn shell_tokens(code: &str) -> Option<Vec<String>> {
    let mut tokens: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut has_token = false;
    for ch in code.chars() {
        match quote {
            Some(open) => {
                if ch == open {
                    quote = None;
                } else {
                    current.push(ch);
                }
            }
            None if ch == '\'' || ch == '"' => {
                quote = Some(ch);
                has_token = true;
            }
            None if ch.is_whitespace() => {
                if has_token {
                    tokens.push(std::mem::take(&mut current));
                    has_token = false;
                }
            }
            None => {
                current.push(ch);
                has_token = true;
            }
        }
    }
    if quote.is_some() {
        return None;
    }
    if has_token {
        tokens.push(current);
    }
    Some(tokens)
}

/// Plan mode's one shell exception: a single direct invocation of a script
/// that already sits in the session's script folder —
/// `python ./.data/tmp/plan/<sid>/x.py`, `node …/x.mjs`, `& …/x.ps1` (or
/// `pwsh -File …`). Everything else is refused, and the returned notice is
/// what [`refusal`] hands back so the model learns the allowed shape.
///
/// The script body of the build shell's own language (`.ps1` on the pwsh
/// build, `.sh` on bash) also goes through the shell risk rules: a body at or
/// past [`crate::tools::REJECT_THRESHOLD`] is refused before the invocation
/// reaches the shell. Python / Node bodies are not scored — the rules engine
/// reads PowerShell/bash syntax trees, and a script its parser cannot read
/// scores `u32::MAX` ("refuse", not a number).
pub fn plan_shell_error(args: &Value, workspace: &Path, session_id: Option<&str>) -> Option<String> {
    let spelling = session_id
        .and_then(|id| session_scripts_rel_root(id).ok())
        .unwrap_or_else(|| ".data/tmp/plan/<session_id>".to_string());
    let refuse = |why: &str| {
        Some(format!(
            "Error: plan mode's `run_shell` runs ONE script from `{spelling}/` — {why}. Write the \
             script there first with `file_actions` write, then call `run_shell` with \
             `python ./{spelling}/x.py`, `node ./{spelling}/x.mjs` or `& ./{spelling}/x.ps1` (plus \
             `timeout_seconds`). No pipes, redirection, `;` chaining, inline `-c` code, serve, or \
             background."
        ))
    };

    if args["run_type"].as_str().unwrap_or("direct").trim() != "direct" {
        return refuse("`run_type` must be `direct`");
    }
    let action = args["action"].as_str().unwrap_or("").trim();
    if !action.is_empty() && action != "start" {
        return refuse("`action` is for serve only");
    }
    if args["run_in_background"].as_bool() == Some(true) {
        return refuse("background tasks are not available");
    }
    let Some(session_id) = session_id else {
        return refuse("this call has no chat session");
    };
    let Ok(scratch_root) = session_script_root(workspace, session_id) else {
        return refuse("the session id is not valid");
    };
    let code = args["code"].as_str().unwrap_or("").trim();
    if code.is_empty() {
        return refuse("`code` is empty");
    }
    if code.contains(SHELL_METACHARS) {
        return refuse("shell operators, pipes, redirection and chaining are not allowed");
    }
    let Some(mut tokens) = shell_tokens(code) else {
        return refuse("unbalanced quotes");
    };
    if tokens.is_empty() {
        return refuse("`code` is empty");
    }
    // `&` is the pwsh call operator — and only that: a leading token on the
    // pwsh build. Everywhere else it is a shell operator.
    let direct = tokens[0] == "&";
    if direct {
        tokens.remove(0);
        if tokens.is_empty() {
            return refuse("missing script path after `&`");
        }
        if crate::tools::RUN_SHELL_TYPE != "pwsh" {
            return refuse("`& script` is a pwsh form; start with `bash script.sh` or `python script.py`");
        }
    }
    if tokens.iter().any(|token| token.contains('&')) {
        return refuse("`&` is only the leading pwsh call operator");
    }

    let (script, extensions): (&str, &[&str]) = if direct {
        (tokens[0].as_str(), &["ps1"])
    } else {
        let interpreter = tokens[0].as_str();
        let Some((_, extensions)) = SHELL_INTERPRETERS
            .iter()
            .find(|(name, _)| *name == interpreter)
        else {
            return refuse("start with `python`, `node`, `pwsh -File <script>` (or `& script.ps1`)");
        };
        if interpreter == "pwsh" || interpreter == "powershell" {
            if tokens.get(1).map(String::as_str) != Some("-File") {
                return refuse("`pwsh` must be called as `-File <script>`");
            }
            let Some(script) = tokens.get(2) else {
                return refuse("missing script path after `-File`");
            };
            (script.as_str(), *extensions)
        } else {
            let Some(script) = tokens.get(1) else {
                return refuse("missing script path");
            };
            (script.as_str(), *extensions)
        }
    };
    let extension = Path::new(script)
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if !extensions.contains(&extension.as_str()) {
        return refuse(&format!(
            "`{script}` is not a {} script",
            extensions.join("/")
        ));
    }
    let Ok((absolute, _relative)) = crate::tools::paths::resolve_input_path(workspace, script)
    else {
        return refuse("the script path is not inside the workspace");
    };
    if !crate::tools::paths::path_is_within_lenient(&absolute, &scratch_root) {
        return refuse(&format!("`{script}` is outside `{spelling}/`"));
    }
    if !absolute.is_file() {
        return refuse(&format!(
            "`{script}` does not exist — write it there first with `file_actions` write"
        ));
    }

    let build_extension = if crate::tools::RUN_SHELL_TYPE == "pwsh" {
        "ps1"
    } else {
        "sh"
    };
    if extension == build_extension {
        if let Ok(meta) = std::fs::metadata(&absolute) {
            if meta.len() <= PLAN_SCRIPT_RISK_SCAN_MAX_BYTES {
                if let Ok(body) = std::fs::read_to_string(&absolute) {
                    let report = crate::tools::generate_risk_report(
                        crate::tools::RUN_SHELL_TYPE,
                        &body,
                        "plan-script",
                    );
                    if report.risk_score >= crate::tools::REJECT_THRESHOLD {
                        let hits = report
                            .blacklist_hits
                            .iter()
                            .map(|hit| {
                                format!("[{}] {}: {}", hit.rule_id, hit.severity, hit.matched)
                            })
                            .collect::<Vec<_>>()
                            .join("; ");
                        return Some(format!(
                            "Error: plan mode refused `{script}`: its body scored {} on the risk \
                             scale (reject threshold {}). Rewrite the script without that \
                             behaviour and run it again. Matched rules: {}",
                            report.risk_score,
                            crate::tools::REJECT_THRESHOLD,
                            if hits.is_empty() { "(none listed)".to_string() } else { hits },
                        ));
                    }
                }
            }
        }
    }
    None
}

// ─── Read-only refusal table ─────────────────────────────────────────────────

/// Whether one tool call is allowed while plan mode is on.
///
/// An allowlist by `(name, action)`: everything not listed — `file_actions`
/// writes outside the session's script folder, `run_shell` beyond one scratch
/// script call, `memory add`, `todos add`, `session_activity send`, timers,
/// sub-agents, MCP, plugins, `agent_admin`, `background_task`, … — is refused.
/// `use_skill` never reaches [`refusal`] (the engine handles it before the
/// dispatcher) and is listed anyway so the table is the whole rule.
pub fn is_allowed(name: &str, args: &Value, workspace: &Path, session_id: Option<&str>) -> bool {
    let action = args["action"].as_str().unwrap_or("").trim();
    match name {
        "file_actions" => match action {
            "write" => scratch_write_allowed(
                workspace,
                session_id,
                args["path"].as_str().unwrap_or(""),
            ),
            other => crate::tools::batch::READ_ONLY_FILE_ACTIONS.contains(&other),
        },
        "run_shell" => plan_shell_error(args, workspace, session_id).is_none(),
        "memory" => MEMORY_READ_ACTIONS.contains(&action),
        "todos" => TODOS_PLAN_ACTIONS.contains(&action),
        // A legacy per-action name replayed from an older transcript: the one
        // read-only alias keeps working.
        "todo_list" => true,
        "session_activity" => SESSION_ACTIVITY_READ_ACTIONS.contains(&action),
        "history_recall" | "calculator" | "skill_read" | "use_skill" => true,
        PLAN_TOOL_NAME => true,
        _ => false,
    }
}

/// The refusal notice for a call plan mode does not allow, or `None` when the
/// call is permitted (or the mode is off — callers check `config.plan_mode`).
pub fn refusal(
    name: &str,
    args: &Value,
    workspace: &Path,
    session_id: Option<&str>,
) -> Option<String> {
    // `run_shell` carries its own, more specific notice (which shape is
    // allowed, a missing script, a body over the risk threshold, …).
    if name == "run_shell" {
        return plan_shell_error(args, workspace, session_id);
    }
    if is_allowed(name, args, workspace, session_id) {
        return None;
    }
    let action = args["action"].as_str().unwrap_or("").trim();
    let called = if action.is_empty() {
        format!("`{name}`")
    } else {
        format!("`{name}` action `{action}`")
    };
    Some(format!(
        "Error: plan mode is read-only — {called} is not available. In plan mode you may only \
         read (`file_actions` read/list/search/diff, `memory` get/list/search, `todos` list/ask, \
         `history_recall`, `session_activity` list/check/recent, `skill_read`, `use_skill`, \
         `calculator`), write the plan file with the `plan` tool, write scratch scripts under \
         `.data/tmp/plan/<session_id>/` with `file_actions` write, and run one of those scripts \
         with `run_shell` (a single direct call — `python` / `node` / `& script.ps1`). Finish the \
         plan and wait for the user to confirm it before implementing."
    ))
}

// ─── Tool payload ────────────────────────────────────────────────────────────

/// The `plan` tool definition: write the complete plan as Markdown.
pub fn plan_tool_definition() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": PLAN_TOOL_NAME,
            "description": "Plan mode only: write the COMPLETE plan as Markdown to this \
                conversation's plan file (`.data/plans/<session_id>.md`) — the one file you may \
                write in plan mode. Always pass the whole document, never a diff: the file is \
                replaced and the previous version is kept as a `.bak.N` copy. The user reviews and \
                edits the file in a review overlay; their edits come back as a user message with a \
                unified diff (`@@` hunk headers carry the old/new line numbers, `-`/`+` lines the \
                old/new content). Returns the saved path, revision and line count.",
            "parameters": {
                "type": "object",
                "properties": {
                    "content": {
                        "type": "string",
                        "description": "The complete plan in Markdown — the whole document, not a \
                            diff or a patch. State the goal, the facts you verified (file paths, \
                            line numbers), numbered steps (what to change, where, how to verify \
                            it), risks and open decisions, and an acceptance checklist."
                    }
                },
                "required": ["content"]
            }
        }
    })
}

fn narrow_action(tool: &mut Value, allowed: &[&str], note: &str) {
    let Some(function) = tool.get_mut("function") else {
        return;
    };
    if let Some(action) = function["parameters"]["properties"].get_mut("action") {
        action["enum"] = json!(allowed);
    }
    if let Some(description) = function["description"].as_str().map(str::to_string) {
        function["description"] = json!(format!("{description}\n\nPlan mode: {note}"));
    }
}

/// Rewrite the `run_shell` schema for plan mode: the description becomes the
/// scratch-script contract and the serve / background properties disappear, so
/// the model is never offered a mode the guard would refuse.
fn narrow_plan_run_shell(tool: &mut Value) {
    let Some(function) = tool.get_mut("function") else {
        return;
    };
    function["description"] = json!(
        "Plan mode: run ONE script you already wrote into this conversation's plan folder \
         (`.data/tmp/plan/<session_id>/` — the `PLAN MODE` block in your instructions gives the \
         exact path). Write the script there first with `file_actions` `write`, then call \
         `run_shell` with one direct invocation and `timeout_seconds`:\n\
         - `python ./.data/tmp/plan/<session_id>/stats.py [args]`\n\
         - `node ./.data/tmp/plan/<session_id>/stats.mjs [args]`\n\
         - `& ./.data/tmp/plan/<session_id>/stats.ps1 [args]` (or `pwsh -File ...`)\n\
         Single line; no pipes, redirection, `;` chaining, inline `-c` code, serve or background. \
         The printed output comes back as the tool result; the folder is scratch, not project \
         content. Anything else is refused in plan mode."
    );
    if let Some(properties) = function
        .get_mut("parameters")
        .and_then(|parameters| parameters.get_mut("properties"))
        .and_then(|properties| properties.as_object_mut())
    {
        properties.remove("action");
        properties.remove("serve_id");
        properties.remove("run_in_background");
        if let Some(run_type) = properties.get_mut("run_type") {
            run_type["enum"] = json!(["direct"]);
            run_type["description"] = json!("Always `direct` in plan mode.");
        }
    }
}

/// The fixed tool payload of plan mode: the read-only set with every write
/// action cut out of its schema (plus the two scratch-script entries:
/// `file_actions` `write` confined to the script folder and a narrowed
/// `run_shell`), and the `plan` tool.
///
/// Built from [`READ_ONLY_TOOL_IDS`] regardless of the Tools-panel selection:
/// a conversation whose user never enabled `file_actions` still needs to read
/// files to plan. MCP tools, plugin tools, sub-agents, `agent_admin`,
/// `background_task` and the timers are never part of it — and the plain
/// `plan_tool_ids()` (`AppConfig::effective_tools`) stays without `run_shell`,
/// so the workspace script library prompt block does not appear either.
pub fn plan_mode_tools(memory_hint: bool) -> Vec<Value> {
    let mut selected: Vec<String> = plan_tool_ids();
    selected.push("run_shell".to_string());
    let mut tools = crate::tools::get_all_tools(&selected, false, false, memory_hint);
    for tool in tools.iter_mut() {
        let name = tool["function"]["name"].as_str().unwrap_or("").to_string();
        match name.as_str() {
            "file_actions" => narrow_action(
                tool,
                PLAN_FILE_ACTIONS,
                "read/list/search/diff, plus `write` confined to `.data/tmp/plan/<session_id>/` \
                 (the scratch script folder) — a write anywhere else is refused; the plan file \
                 is written with the `plan` tool.",
            ),
            "memory" => narrow_action(
                tool,
                MEMORY_READ_ACTIONS,
                "read-only actions only (get / list / search); write the plan with the `plan` tool.",
            ),
            "todos" => narrow_action(
                tool,
                TODOS_PLAN_ACTIONS,
                "list / ask only (`ask` is the requirement-clarification form).",
            ),
            "session_activity" => {
                narrow_action(tool, SESSION_ACTIVITY_READ_ACTIONS, "read-only actions only.")
            }
            "run_shell" => narrow_plan_run_shell(tool),
            _ => {}
        }
    }
    tools.push(plan_tool_definition());
    tools
}

// ─── The `plan` tool ─────────────────────────────────────────────────────────

/// Emit `plan-updated` so the window refreshes its plan strip / view.
pub fn emit_updated(app: &tauri::AppHandle, session_id: &str, view: &PlanView) {
    crate::events::emit(
        app,
        crate::events::PLAN_UPDATED,
        crate::events::PlanUpdated {
            session_id: session_id.to_string(),
            path: view.path.clone(),
            revision: view.revision,
            lines: view.lines,
            updated_at_ms: view.updated_at_ms,
        },
    );
}

/// Execute one `plan` tool call: write the whole plan file and tell the model
/// to stop and wait for the user's review.
pub fn handle_plan_tool(
    app: &tauri::AppHandle,
    args: &Value,
    workspace: &Path,
    session_id: Option<&str>,
) -> String {
    let Some(session_id) = session_id else {
        return "Error: the `plan` tool is only available in an interactive chat session."
            .to_string();
    };
    let content = args["content"].as_str().unwrap_or("").trim();
    if content.is_empty() {
        return "Error: `content` is required — pass the complete plan in Markdown (the whole \
                document, not a diff)."
            .to_string();
    }
    match write_plan(workspace, session_id, content) {
        Ok(view) => {
            emit_updated(app, session_id, &view);
            format!(
                "Plan saved to {} (revision {}, {} lines).\nThe user reviews and edits this file \
                 in the plan overlay; an edit comes back to you as a plan-edit feedback message \
                 carrying a unified diff. Tell the user in a sentence or two that the plan is \
                 ready, then WAIT for that feedback — do not implement anything in plan mode.",
                view.path, view.revision, view.lines
            )
        }
        Err(err) => format!("Error: {err}"),
    }
}

// ─── Built-in skill: prompt block + seeded copy ──────────────────────────────

/// The compiled-in skill body (the model-facing instructions). Every place
/// the session id belongs is written as [`SESSION_ID_TOKEN`]; [`prompt_block`]
/// substitutes the real id, [`skill_markdown`] leaves the token in place.
const SKILL_BODY: &str = "\
PLAN MODE (built-in skill `plan-mode`): read-only planning. Every write path is disabled this \
turn — no project file writes/patches/deletes, no `memory add/delete`, no `todos \
add/update_status/archive`, no timers, no MCP tools, no plugins, no sub-agents, no background \
tasks. Two scratch-script paths are the only exceptions: `file_actions` `write` inside this \
conversation's script folder `.data/tmp/plan/<session_id>/`, and `run_shell` running ONE script \
from that folder. Attempts anywhere else are refused. General guidance above that tells you to \
persist memory or maintain todos does not apply while plan mode is on.

What you CAN call: `file_actions` read/list/search/diff (plus `write`, only under \
`.data/tmp/plan/<session_id>/`), `memory` get/list/search, `todos` list/ask, `history_recall`, \
`session_activity` list/check/recent, `skill_read`, `use_skill`, `calculator`, `run_shell` (ONE \
direct call of a script in that folder — see Analysis scripts) — and the `plan` tool, which \
writes only this conversation's plan file: `.data/plans/<session_id>.md`.

Analysis scripts: when a question needs counting, scanning or statistics over more files than \
you can read one by one (or a file too large to read directly), write a small script into \
`.data/tmp/plan/<session_id>/` with `file_actions` `write` — `.py`, `.js`/`.mjs`, or `.ps1` — \
then run it with ONE `run_shell` call and `timeout_seconds`: \
`python ./.data/tmp/plan/<session_id>/stats.py` (or \
`node ./.data/tmp/plan/<session_id>/stats.mjs`, `& ./.data/tmp/plan/<session_id>/stats.ps1`, \
`pwsh -File ...`). Single line, no pipes / `;` / `>` / `<` / `$(...)` / inline `-c`, no serve, no \
background: put the logic in the script, print the numbers you need, read the tool output, and \
iterate if the numbers look wrong. Quote the facts you got — with the script path, so \
implementation can re-run it — in the plan. The folder is scratch, not project content: leave \
everything else untouched, and `read` a script before overwriting it (file_actions' own rule).

Workflow:
1. Clarify before planning. Read what the workspace already answers (files, memory, todos, \
history). If something material is still ambiguous — goal, scope, constraints, priority, \
acceptance criteria — ask with the `todos` tool, action `ask` (1–8 questions, concrete options, \
each answerable in a click) BEFORE writing the plan. Do not ask what you can look up; do not ask \
trivia. If nothing is ambiguous, go straight to step 2.
2. Write the plan file. Call `plan` with the complete plan in Markdown. A plan is complete only \
when every step is concrete enough to execute without deciding anything: exact file paths and \
line numbers (or named functions), what to change and where, how to verify it (the exact \
command), risks and open decisions, and an acceptance checklist. Keep the chat reply to a \
sentence or two — the plan lives in the file, not in the bubble.
3. Revise from the user's edits. The user edits the plan file directly in the review overlay; \
the edit arrives as a user message with a unified diff (hunk headers carry the old/new line \
numbers, `-`/`+` lines the old/new content). Treat every edit as a requirement change: integrate \
it into the whole plan, keep everything the user did not touch, and call `plan` again with the \
complete revised document (never a diff). Say briefly what changed.
4. Implement only after the user confirms. The user's confirm action (the implement button, or \
telling you to go ahead) turns plan mode off and sends the next message; the write tools are \
back then — read the plan file as it stands and execute it step by step.

Do not attempt anything outside the read-only set and the two scratch-script paths — it is \
refused and wastes a round. Never implement, and never put the plan in the chat instead of the \
file.";

/// The compiled-in skill document (YAML frontmatter + [`SKILL_BODY`]) — the
/// copy seeded into `<workspace>/.data/skills/plan-mode/skill.md`.
pub fn skill_markdown() -> String {
    format!(
        "---\n\
         name: {PLAN_MODE_SKILL_NAME}\n\
         description: 计划模式（内置）：只读调研 → 用 todos ask 理清需求 → 用 plan 工具写出计划文件（.data/plans/<session_id>.md），用户在审阅弹窗里修改并以 unified diff 反馈 → 修订整份计划，直到用户确认后才实施。\n\
         ---\n\n\
         {SKILL_BODY}\n"
    )
}

/// The system-prompt block appended while plan mode is on (never recorded in
/// `loaded_skills`, so turning the mode off takes it away with the turn).
pub fn prompt_block(session_id: &str) -> String {
    let id = crate::workspace::validate_session_id(session_id).unwrap_or(SESSION_ID_TOKEN);
    SKILL_BODY.replace(SESSION_ID_TOKEN, id)
}

/// Seed the built-in skill into a workspace's skill folder the first time the
/// workspace is opened: creates `.data/skills/plan-mode/skill.md` when it is
/// absent and never overwrites an existing file. The mode itself reads the
/// compiled-in copy, so editing or deleting this file does not change it.
pub fn ensure_builtin_skill(workspace: &Path) -> std::io::Result<()> {
    let dir = crate::workspace::skills_root(workspace).join(PLAN_MODE_SKILL_NAME);
    let file = dir.join("skill.md");
    if file.exists() {
        return Ok(());
    }
    std::fs::create_dir_all(&dir)?;
    crate::workspace::write_atomic(&file, skill_markdown().as_bytes())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_workspace(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "plan-mode-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn plan_path_rejects_traversal_and_bad_ids() {
        let ws = temp_workspace("path");
        for bad in ["", "..", "../x", "a/b", "a\\b", "."] {
            assert!(
                session_plan_path(&ws, bad).is_err(),
                "{bad:?} must not become a plan file name"
            );
            assert!(session_plan_rel_path(bad).is_err());
        }
        let id = "0b0c7a1e-1111-4222-8333-944455556666";
        let path = session_plan_path(&ws, id).unwrap();
        assert_eq!(
            path,
            ws.join(".data").join("plans").join(format!("{id}.md"))
        );
        assert_eq!(
            session_plan_rel_path(id).unwrap(),
            format!(".data/plans/{id}.md")
        );
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn write_plan_backs_up_and_bumps_revision() {
        let ws = temp_workspace("write");
        let sid = "session-a";

        // Nothing yet.
        assert!(read_plan(&ws, sid).is_none());

        let first = write_plan(&ws, sid, "# Plan\n\n- step 1\n").unwrap();
        assert_eq!(first.revision, 1);
        assert_eq!(first.lines, 3);
        assert_eq!(first.path, ".data/plans/session-a.md");
        assert_eq!(first.content, "# Plan\n\n- step 1\n");

        // An identical rewrite changes nothing: same revision, no backup.
        let same = write_plan(&ws, sid, "# Plan\n\n- step 1\n").unwrap();
        assert_eq!(same.revision, 1);
        assert_eq!(backup_count(&ws.join(".data/plans/session-a.md")), 0);

        // A new version keeps the old text as .bak.1 and reads back as revision 2.
        let second = write_plan(&ws, sid, "# Plan v2\n\n- step 1\n- step 2\n").unwrap();
        assert_eq!(second.revision, 2);
        assert_eq!(second.lines, 4);
        let backup = ws.join(".data/plans/session-a.md.bak.1");
        assert_eq!(std::fs::read_to_string(&backup).unwrap(), "# Plan\n\n- step 1\n");

        let third = write_plan(&ws, sid, "v3").unwrap();
        assert_eq!(third.revision, 3);
        assert!(ws.join(".data/plans/session-a.md.bak.2").is_file());
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn read_plan_previous_is_the_last_written_bytes() {
        let ws = temp_workspace("previous");
        let sid = "session-p";

        let first = write_plan(&ws, sid, "# Plan v1\n").unwrap();
        assert_eq!(first.previous, None, "a first revision has nothing before it");

        let second = write_plan(&ws, sid, "# Plan v2\n").unwrap();
        assert_eq!(second.previous.as_deref(), Some("# Plan v1\n"));

        // The user's own edit goes through the same backup path…
        save_edit(&ws, sid, "# Plan v2 (edited)\n", 3, 0).unwrap();
        let read = read_plan(&ws, sid).unwrap();
        assert_eq!(read.previous.as_deref(), Some("# Plan v2\n"));

        // … and a revision the model writes after it sees the user's text.
        let upgraded = write_plan(&ws, sid, "# Plan v3\n").unwrap();
        assert_eq!(upgraded.previous.as_deref(), Some("# Plan v2 (edited)\n"));
        assert_eq!(backup_count(&ws.join(".data/plans/session-p.md")), 3);

        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn edit_feedback_marks_positions_and_content() {
        let old = "line 1\nline 2\nline 3\nline 4\nline 5\nline 6\nline 7\nline 8\n";
        let new = "line 1\nline 2 changed\nline 2.5 added\nline 3\nline 4\nline 5\nline 6\nline 7\nline 8\n";

        let diff = edit_feedback(old, new, ".data/plans/s.md", 3, 0).expect("text changed");
        assert!(!diff.truncated);
        assert_eq!(diff.added, 2);
        assert_eq!(diff.removed, 1);
        assert_eq!(diff.hunks, 1);
        // The hunk header carries the old/new line ranges — the "position".
        assert!(diff.text.contains("@@ -1,"), "{}", diff.text);
        assert!(diff.text.contains("+1,"), "{}", diff.text);
        // … and the removed / added lines are the "content".
        assert!(diff.text.contains("-line 2\n"), "{}", diff.text);
        assert!(diff.text.contains("+line 2 changed\n"), "{}", diff.text);
        assert!(diff.text.contains("+line 2.5 added\n"), "{}", diff.text);
        assert!(diff.text.contains("(before)"), "{}", diff.text);
        assert!(diff.text.contains("(after)"), "{}", diff.text);

        // Identical text (even with the other line ending) → no diff at all.
        assert!(edit_feedback("a\r\nb\r\n", "a\nb\n", ".data/plans/s.md", 3, 0).is_none());

        // A pure deletion is reported too.
        let deleted = edit_feedback("a\nb\nc", "a\nc", ".data/plans/s.md", 3, 0).unwrap();
        assert_eq!(deleted.removed, 1);
        assert!(deleted.text.contains("-b\n"), "{}", deleted.text);

        // The cap cuts the text, marks the cut and says where the full text is.
        let long_old = (0..200).map(|i| format!("old {i}")).collect::<Vec<_>>().join("\n");
        let long_new = (0..200).map(|i| format!("new {i}")).collect::<Vec<_>>().join("\n");
        let capped = edit_feedback(&long_old, &long_new, ".data/plans/s.md", 3, 200).unwrap();
        assert!(capped.truncated);
        assert!(capped.text.chars().count() > 200, "the notice is appended after the cut");
        assert!(capped.text.contains("diff truncated at 200 characters"));
        assert!(capped.text.contains("read the plan file"));
    }

    #[test]
    fn save_edit_reports_changes_and_writes_the_edit_back() {
        let ws = temp_workspace("edit");
        let sid = "session-b";

        // No plan yet → a direct call cannot create one from nothing.
        assert!(save_edit(&ws, sid, "hello", 3, 0).is_err());

        write_plan(&ws, sid, "# Plan\n\nstep one\n").unwrap();

        // Unchanged submission: nothing written, no diff, revision stays 1.
        let same = save_edit(&ws, sid, "# Plan\n\nstep one\n", 3, 0).unwrap();
        assert!(!same.changed);
        assert!(same.diff.is_none());
        assert_eq!(same.revision, 1);

        // Edited submission: diff returned, file overwritten, old kept as .bak.1.
        let edited = save_edit(&ws, sid, "# Plan\n\nstep one\nstep two\n", 3, 0).unwrap();
        assert!(edited.changed);
        assert_eq!(edited.revision, 2);
        let diff = edited.diff.unwrap();
        assert!(diff.contains("+step two"), "{diff}");
        assert_eq!(
            read_plan(&ws, sid).unwrap().content,
            "# Plan\n\nstep one\nstep two\n"
        );
        assert_eq!(
            std::fs::read_to_string(ws.join(".data/plans/session-b.md.bak.1")).unwrap(),
            "# Plan\n\nstep one\n"
        );
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn copy_plan_carries_the_file_to_a_fork() {
        let ws = temp_workspace("copy");
        write_plan(&ws, "source", "the plan").unwrap();
        copy_plan(&ws, "source", "fork");
        assert_eq!(read_plan(&ws, "fork").unwrap().content, "the plan");
        // A source without a plan leaves the fork without one (no error).
        copy_plan(&ws, "missing", "other");
        assert!(read_plan(&ws, "other").is_none());
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn plan_mode_refusal_table() {
        let ws = temp_workspace("refusal");
        let sid = "session-r";
        let allow = |name: &str, action: Option<&str>| {
            let args = match action {
                Some(action) => json!({ "action": action }),
                None => json!({}),
            };
            refusal(name, &args, &ws, Some(sid)).is_none()
        };

        // The read-only set (and the plan tool) passes.
        for action in ["read", "list", "search", "diff"] {
            assert!(allow("file_actions", Some(action)), "file_actions {action}");
        }
        for action in ["get", "list", "search"] {
            assert!(allow("memory", Some(action)), "memory {action}");
        }
        for action in ["list", "ask"] {
            assert!(allow("todos", Some(action)), "todos {action}");
        }
        assert!(allow("todo_list", None));
        for action in ["list", "check", "recent"] {
            assert!(allow("session_activity", Some(action)), "session_activity {action}");
        }
        for name in ["history_recall", "calculator", "skill_read", "use_skill", "plan"] {
            assert!(allow(name, None), "{name}");
        }

        // Every write path, the shell, the delegation and the outside world
        // are refused.
        for action in ["write", "patch", "mkdir", "rename", "move", "delete"] {
            assert!(!allow("file_actions", Some(action)), "file_actions {action}");
        }
        for action in ["add", "delete", "consolidate"] {
            assert!(!allow("memory", Some(action)), "memory {action}");
        }
        for action in ["add", "update_status", "clear_completed", "archive"] {
            assert!(!allow("todos", Some(action)), "todos {action}");
        }
        assert!(!allow("todo_add", None));
        assert!(!allow("todo_update_status", None));
        assert!(!allow("session_activity", Some("send")));
        for name in [
            "run_shell",
            "run_cmd",
            "timer_set",
            "timer_cancel",
            "background_task",
            "call_subagent",
            "agent_admin",
            "mcp_self",
            "skill_merge",
            "plugin",
            "plugin_demo_tool",
            "add_task",
            "f_0123abcd_search",
        ] {
            assert!(!allow(name, None), "{name}");
        }

        // The notice names the call and points at the plan tool.
        let notice = refusal(
            "file_actions",
            &json!({ "action": "write", "path": "src/main.ts" }),
            &ws,
            Some(sid),
        )
        .unwrap();
        assert!(notice.contains("plan mode is read-only"));
        assert!(notice.contains("`file_actions` action `write`"));
        assert!(notice.contains("`plan` tool"));
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn plan_mode_payload_opens_only_scratch_scripting() {
        let tools = plan_mode_tools(false);
        let names: Vec<&str> = tools
            .iter()
            .map(|tool| tool["function"]["name"].as_str().unwrap_or(""))
            .collect();
        assert_eq!(
            names,
            vec![
                "run_shell",
                "file_actions",
                "memory",
                "todos",
                "history_recall",
                "session_activity",
                "calculator",
                "plan",
            ]
        );

        let by_name = |name: &str| {
            tools
                .iter()
                .find(|tool| tool["function"]["name"] == name)
                .unwrap_or_else(|| panic!("{name} missing"))
        };

        // `write` is back in the enum, but only the scratch folder is allowed
        // and the description says so; every other write action is gone.
        assert_eq!(
            by_name("file_actions")["function"]["parameters"]["properties"]["action"]["enum"],
            json!(["read", "list", "search", "diff", "write"])
        );
        assert!(
            by_name("file_actions")["function"]["description"]
                .as_str()
                .unwrap()
                .contains(".data/tmp/plan/<session_id>/"),
            "the plan-mode file_actions description must name the scratch folder"
        );
        assert_eq!(
            by_name("memory")["function"]["parameters"]["properties"]["action"]["enum"],
            json!(["get", "list", "search"])
        );
        assert_eq!(
            by_name("todos")["function"]["parameters"]["properties"]["action"]["enum"],
            json!(["list", "ask"])
        );
        assert_eq!(
            by_name("session_activity")["function"]["parameters"]["properties"]["action"]["enum"],
            json!(["list", "check", "recent"])
        );
        // `run_shell` is the plan-mode shape: direct only, no serve fields, and
        // a description that spells the one allowed invocation form.
        let run_shell = &by_name("run_shell")["function"];
        assert_eq!(
            run_shell["parameters"]["properties"]["run_type"]["enum"],
            json!(["direct"])
        );
        assert!(run_shell["parameters"]["properties"].get("action").is_none());
        assert!(run_shell["parameters"]["properties"].get("serve_id").is_none());
        assert!(
            run_shell["parameters"]["properties"]
                .get("run_in_background")
                .is_none()
        );
        let run_shell_description = run_shell["description"].as_str().unwrap();
        assert!(run_shell_description.contains("Plan mode"), "{run_shell_description}");
        assert!(run_shell_description.contains("python"), "{run_shell_description}");
        // The plan tool takes the whole markdown document.
        assert_eq!(
            by_name("plan")["function"]["parameters"]["required"],
            json!(["content"])
        );

        // The tool ids that gate the prompt blocks (`AppConfig::effective_tools`)
        // stay without `run_shell`: the workspace script library is not part of
        // plan mode (its scripts live outside the scratch folder).
        assert!(!plan_tool_ids().iter().any(|id| id == "run_shell"));

        // Nothing that reaches outside the workspace or runs unattended is
        // advertised.
        for forbidden in [
            "background_task",
            "call_subagent",
            "agent_admin",
            "mcp_self",
            "plugin",
            "timer_set",
            "timer_list",
            "timer_cancel",
            "use_skill",
            "skill_read",
        ] {
            assert!(
                !names.contains(&forbidden),
                "{forbidden} must not be advertised in plan mode"
            );
            let _ = by_name;
        }
    }

    #[test]
    fn plan_scratch_write_is_confined() {
        let ws = temp_workspace("scratch-write");
        let sid = "session-w";
        let write = |workspace: &Path, session: Option<&str>, path: &str| {
            let args = json!({ "action": "write", "path": path });
            refusal("file_actions", &args, workspace, session).is_none()
        };

        // Inside this session's script folder: allowed.
        assert!(write(&ws, Some(sid), ".data/tmp/plan/session-w/stats.py"));
        assert!(write(&ws, Some(sid), ".data/tmp/plan/session-w/sub/out.csv"));
        // Anywhere else: refused.
        assert!(!write(&ws, Some(sid), "src/main.ts"));
        assert!(!write(&ws, Some(sid), ".data/plans/session-w.md"));
        assert!(!write(&ws, Some(sid), ".data/tmp/plan/other-session/stats.py"));
        assert!(!write(&ws, Some(sid), ".data/tmp/plan/session-w/../session-x/stats.py"));
        assert!(!write(&ws, Some(sid), ".data/tmp/plan/session-w/../../escape.py"));
        // No session → no scratch folder to allow.
        assert!(!write(&ws, None, ".data/tmp/plan/session-w/stats.py"));
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn plan_shell_allows_only_scratch_script_invocations() {
        let ws = temp_workspace("script-run");
        let sid = "session-s";
        let scratch = session_script_root(&ws, sid).unwrap();
        std::fs::create_dir_all(&scratch).unwrap();
        for (name, body) in [
            ("stats.py", "print(1)\n"),
            ("stats.mjs", "console.log(1)\n"),
            ("stats.ps1", "Get-Date\n"),
            ("stats.sh", "echo hi\n"),
        ] {
            std::fs::write(scratch.join(name), body).unwrap();
        }
        // A script outside the scratch folder, for the refusal cases.
        std::fs::write(ws.join("outside.py"), "print(1)\n").unwrap();
        let check = |code: &str| {
            plan_shell_error(
                &json!({ "code": code, "timeout_seconds": 60 }),
                &ws,
                Some(sid),
            )
        };

        // Allowed shapes: one direct call of a script inside the folder.
        assert!(check("python ./.data/tmp/plan/session-s/stats.py").is_none());
        assert!(check("python3 .data/tmp/plan/session-s/stats.py --limit 10").is_none());
        assert!(check("node ./.data/tmp/plan/session-s/stats.mjs").is_none());
        assert!(check("python \"./.data/tmp/plan/session-s/stats.py\"").is_none());
        assert!(check("pwsh -File ./.data/tmp/plan/session-s/stats.ps1").is_none());
        assert!(check("bash ./.data/tmp/plan/session-s/stats.sh").is_none());
        if crate::tools::RUN_SHELL_TYPE == "pwsh" {
            assert!(check("& ./.data/tmp/plan/session-s/stats.ps1").is_none());
        }

        // Anything that is not one plain invocation is refused.
        for code in [
            "python -c \"print(1)\"",
            "python ./.data/tmp/plan/session-s/stats.py; Remove-Item x",
            "python ./.data/tmp/plan/session-s/stats.py | Out-File out.txt",
            "python ./.data/tmp/plan/session-s/stats.py > out.txt",
            "python ./outside.py",
            "python ./.data/tmp/plan/session-s/stats.py\nGet-ChildItem",
            "python ./.data/tmp/plan/session-s/missing.py",
            "& ./.data/tmp/plan/session-s/stats.py",
            "Get-ChildItem -Recurse",
            "python ./.data/tmp/plan/session-s/./../session-s/stats.py && whoami",
            "python",
        ] {
            assert!(check(code).is_some(), "{code:?} must be refused");
        }
        // Serve and background are refused even with a valid script.
        let serve = json!({
            "code": "python ./.data/tmp/plan/session-s/stats.py",
            "run_type": "serve"
        });
        assert!(plan_shell_error(&serve, &ws, Some(sid)).is_some());
        let background = json!({
            "code": "python ./.data/tmp/plan/session-s/stats.py",
            "run_in_background": true
        });
        assert!(plan_shell_error(&background, &ws, Some(sid)).is_some());
        // Without a session there is no folder to allow.
        assert!(plan_shell_error(
            &json!({ "code": "python ./.data/tmp/plan/session-s/stats.py" }),
            &ws,
            None
        )
        .is_some());
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn plan_script_body_over_the_reject_threshold_is_refused() {
        let ws = temp_workspace("script-risk");
        let sid = "session-k";
        let scratch = session_script_root(&ws, sid).unwrap();
        std::fs::create_dir_all(&scratch).unwrap();
        let (name, body, code) = if crate::tools::RUN_SHELL_TYPE == "pwsh" {
            (
                "danger.ps1",
                "Remove-Item -Recurse -Force C:\\Windows\\System32",
                format!("& ./.data/tmp/plan/{sid}/danger.ps1"),
            )
        } else {
            (
                "danger.sh",
                "rm -rf /etc/nginx",
                format!("bash ./.data/tmp/plan/{sid}/danger.sh"),
            )
        };
        std::fs::write(scratch.join(name), body).unwrap();
        // Guard precondition: the sample body really is over the threshold, so
        // a pass below can only mean the guard missed it.
        let report =
            crate::tools::generate_risk_report(crate::tools::RUN_SHELL_TYPE, body, "plan-test");
        assert!(
            report.risk_score >= crate::tools::REJECT_THRESHOLD,
            "sample body scores {} (< {})",
            report.risk_score,
            crate::tools::REJECT_THRESHOLD
        );
        let args = json!({ "code": code, "timeout_seconds": 60 });
        let err = plan_shell_error(&args, &ws, Some(sid)).expect("over-threshold body refused");
        assert!(err.contains("refused"), "{err}");
        assert!(err.contains("risk"), "{err}");
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn prompt_block_names_the_session_plan_path() {
        let block = prompt_block("session-c");
        assert!(block.contains(".data/plans/session-c.md"), "{block}");
        assert!(block.contains(".data/tmp/plan/session-c/stats.py"), "{block}");
        assert!(!block.contains(".data/plans/<session_id>.md"));
        assert!(!block.contains(SESSION_ID_TOKEN));
        assert!(block.contains("PLAN MODE"));
        assert!(block.contains("todos` tool, action `ask`"));
        // The skill document carries the frontmatter the Skills panel parses.
        let skill = skill_markdown();
        assert!(skill.starts_with("---\nname: plan-mode\n"));
        assert!(skill.contains("description:"));
        assert!(skill.contains(".data/plans/<session_id>.md"));
        assert!(skill.contains(".data/tmp/plan/<session_id>/"));
    }

    #[test]
    fn ensure_builtin_skill_seeds_once_and_never_overwrites() {
        let ws = temp_workspace("skill");
        ensure_builtin_skill(&ws).unwrap();
        let file = ws.join(".data/skills/plan-mode/skill.md");
        assert!(file.is_file());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), skill_markdown());

        // A user-edited copy is left alone on the next call.
        std::fs::write(&file, "---\nname: plan-mode\ndescription: mine\n---\n\nedited\n").unwrap();
        ensure_builtin_skill(&ws).unwrap();
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "---\nname: plan-mode\ndescription: mine\n---\n\nedited\n"
        );
        let _ = std::fs::remove_dir_all(&ws);
    }
}
