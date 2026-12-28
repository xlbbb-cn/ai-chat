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
//!    tool would be;
//! 3. the built-in skill instructions ([`prompt_block`]) are appended to the
//!    system prompt by `build_prompt_bundle`, only while the mode is on;
//! 4. the one write allowed is the session's plan file
//!    (`<workspace>/.data/plans/<session_id>.md`), written whole by the `plan`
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

/// The placeholder the compiled-in skill body uses for the session's plan
/// path; [`prompt_block`] substitutes the real `.data/plans/<sid>.md`.
const PLAN_PATH_PLACEHOLDER: &str = ".data/plans/<session_id>.md";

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

fn file_updated_at_ms(path: &Path) -> i64 {
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|dur| dur.as_millis() as i64)
        .unwrap_or(0)
}

/// Count the `<file>.bak.<n>` backups beside `path` — the revision is that
/// count + 1 (every overwrite takes the next free backup slot).
fn backup_count(path: &Path) -> u32 {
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

fn next_backup_path(path: &Path) -> Result<PathBuf, String> {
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

/// Read a session's plan file, or `None` when it has none yet.
pub fn read_plan(workspace: &Path, session_id: &str) -> Option<PlanView> {
    let file = session_plan_path(workspace, session_id).ok()?;
    let content = std::fs::read_to_string(&file).ok()?;
    Some(PlanView {
        path: session_plan_rel_path(session_id).ok()?,
        revision: backup_count(&file) + 1,
        lines: content.lines().count(),
        updated_at_ms: file_updated_at_ms(&file),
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

// ─── Read-only refusal table ─────────────────────────────────────────────────

/// Whether one tool call is allowed while plan mode is on.
///
/// An allowlist by `(name, action)`: everything not listed — `run_shell`,
/// `file_actions` writes, `memory add`, `todos add`, `session_activity send`,
/// timers, sub-agents, MCP, plugins, `agent_admin`, `background_task`, … — is
/// refused. `use_skill` never reaches [`refusal`] (the engine handles it
/// before the dispatcher) and is listed anyway so the table is the whole rule.
pub fn is_allowed(name: &str, args: &Value) -> bool {
    let action = args["action"].as_str().unwrap_or("").trim();
    match name {
        "file_actions" => crate::tools::batch::READ_ONLY_FILE_ACTIONS.contains(&action),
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
pub fn refusal(name: &str, args: &Value) -> Option<String> {
    if is_allowed(name, args) {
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
         `calculator`) and write the plan file with the `plan` tool. Finish the plan and wait for \
         the user to confirm it before implementing."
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

fn narrow_action(tool: &mut Value, allowed: &[&str]) {
    let Some(function) = tool.get_mut("function") else {
        return;
    };
    if let Some(action) = function["parameters"]["properties"].get_mut("action") {
        action["enum"] = json!(allowed);
    }
    if let Some(description) = function["description"].as_str().map(str::to_string) {
        function["description"] = json!(format!(
            "{description}\n\nPlan mode: read-only actions only ({}); write the plan with the `{PLAN_TOOL_NAME}` tool.",
            allowed.join(" / ")
        ));
    }
}

/// The fixed tool payload of plan mode: the read-only set with every write
/// action cut out of its schema, plus the `plan` tool.
///
/// Built from [`READ_ONLY_TOOL_IDS`] regardless of the Tools-panel selection:
/// a conversation whose user never enabled `file_actions` still needs to read
/// files to plan. MCP tools, plugin tools, sub-agents, `agent_admin`,
/// `background_task`, `run_shell` and the timers are never part of it.
pub fn plan_mode_tools(memory_hint: bool) -> Vec<Value> {
    let selected: Vec<String> = plan_tool_ids();
    let mut tools = crate::tools::get_all_tools(&selected, false, false, memory_hint);
    for tool in tools.iter_mut() {
        let name = tool["function"]["name"].as_str().unwrap_or("").to_string();
        match name.as_str() {
            "file_actions" => narrow_action(tool, crate::tools::batch::READ_ONLY_FILE_ACTIONS),
            "memory" => narrow_action(tool, MEMORY_READ_ACTIONS),
            "todos" => narrow_action(tool, TODOS_PLAN_ACTIONS),
            "session_activity" => narrow_action(tool, SESSION_ACTIVITY_READ_ACTIONS),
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

/// The compiled-in skill body (the model-facing instructions). The plan path
/// appears as [`PLAN_PATH_PLACEHOLDER`].
const SKILL_BODY: &str = "\
PLAN MODE (built-in skill `plan-mode`): read-only planning. Every write path is disabled this \
turn — no file writes/patches/deletes, no `run_shell`, no `memory add/delete`, no `todos \
add/update_status/archive`, no timers, no MCP tools, no plugins, no sub-agents, no background \
tasks. Attempts are refused. General guidance above that tells you to persist memory or maintain \
todos does not apply while plan mode is on.

What you CAN call: `file_actions` read/list/search/diff, `memory` get/list/search, `todos` \
list/ask, `history_recall`, `session_activity` list/check/recent, `skill_read`, `use_skill`, \
`calculator` — and the `plan` tool, the only write, which writes only this conversation's plan \
file: `.data/plans/<session_id>.md`.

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

Do not attempt anything outside the read-only set — it is refused and wastes a round. Never \
implement, and never put the plan in the chat instead of the file.";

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
    let rel = session_plan_rel_path(session_id)
        .unwrap_or_else(|_| PLAN_PATH_PLACEHOLDER.to_string());
    SKILL_BODY.replacen(PLAN_PATH_PLACEHOLDER, &rel, 1)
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
        let allow = |name: &str, action: Option<&str>| {
            let args = match action {
                Some(action) => json!({ "action": action }),
                None => json!({}),
            };
            refusal(name, &args).is_none()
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
        let notice = refusal("file_actions", &json!({ "action": "write" })).unwrap();
        assert!(notice.contains("plan mode is read-only"));
        assert!(notice.contains("`file_actions` action `write`"));
        assert!(notice.contains("`plan` tool"));
    }

    #[test]
    fn plan_mode_payload_is_read_only_and_has_the_plan_tool() {
        let tools = plan_mode_tools(false);
        let names: Vec<&str> = tools
            .iter()
            .map(|tool| tool["function"]["name"].as_str().unwrap_or(""))
            .collect();
        assert_eq!(
            names,
            vec![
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

        // Every write action is cut out of the schema the model sees.
        assert_eq!(
            by_name("file_actions")["function"]["parameters"]["properties"]["action"]["enum"],
            json!(["read", "list", "search", "diff"])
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
        // The plan tool takes the whole markdown document.
        assert_eq!(
            by_name("plan")["function"]["parameters"]["required"],
            json!(["content"])
        );

        // Nothing that writes, runs a process or reaches outside the
        // workspace is advertised.
        for forbidden in [
            "run_shell",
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
    fn prompt_block_names_the_session_plan_path() {
        let block = prompt_block("session-c");
        assert!(block.contains(".data/plans/session-c.md"), "{block}");
        assert!(!block.contains(PLAN_PATH_PLACEHOLDER));
        assert!(block.contains("PLAN MODE"));
        assert!(block.contains("todos` tool, action `ask`"));
        // The skill document carries the frontmatter the Skills panel parses.
        let skill = skill_markdown();
        assert!(skill.starts_with("---\nname: plan-mode\n"));
        assert!(skill.contains("description:"));
        assert!(skill.contains(PLAN_PATH_PLACEHOLDER));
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
