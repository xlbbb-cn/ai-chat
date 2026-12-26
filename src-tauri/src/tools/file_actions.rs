// `file_actions` tool: read/write/list/search/mkdir/patch/diff/rename/move/
// delete on workspace files, plus the backup, move and diff helpers only this
// tool needs.

use serde_json::Value;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use tauri::AppHandle;
use tauri::Manager;

use super::emit_tool_progress;
use super::patch::apply_unified_patch;
use super::paths::{
    ensure_mutation_target_allowed, path_is_within_lenient, resolve_input_path,
    same_path_lenient,
};
use super::result::ToolResult;
use super::search::{
    is_probably_binary, run_integrated_search, SearchOptions, SEARCH_MAX_MATCHES,
};
use super::truncate_tool_output;

/// First `max_lines` lines of `path`, each prefixed with its 1-based number, so
/// a refused unread `write` hands back real context instead of just an error.
fn head_preview(path: &Path, max_lines: usize) -> String {
    match fs::File::open(path) {
        Ok(file) => {
            let mut out = String::new();
            for (index, line) in BufReader::new(file).lines().enumerate() {
                if index >= max_lines {
                    break;
                }
                if let Ok(line) = line {
                    out.push_str(&format!("{:>4}  {}\n", index + 1, line));
                }
            }
            if out.is_empty() {
                "(file is empty)".to_string()
            } else {
                out
            }
        }
        Err(err) => format!("(could not read file: {err})"),
    }
}

/// Explain a refused write with the conversation it collided with.
///
/// The stale-write guard knows only "another conversation"; the shared
/// activity feed knows which one wrote the path last. Naming it turns a dead
/// end into something the model can act on (and tell the user about).
fn explain_stale(
    app: &AppHandle,
    session_id: Option<&str>,
    path: &Path,
    reason: String,
) -> String {
    if !reason.contains("STALE WRITE") {
        return reason;
    }
    let state = app.state::<crate::AppState>();
    let Some((writer, at_ms)) = state.session_activity.last_write(path) else {
        return reason;
    };
    if Some(writer.as_str()) == session_id {
        return reason;
    }
    format!(
        "{reason}\nThe other conversation is {} — its last write to this path was {} ago. (If the \
         change did not come from a conversation, it was made outside this tool — a shell command, \
         an editor or a git operation — and the file on disk is the newer one.)",
        super::session_activity::describe_session(app, &writer),
        super::session_activity::human_age(at_ms)
    )
}

/// True when `path` lies inside the workspace scratch root (`.data/tmp`).
fn is_scratch_path(workspace_dir: &Path, path: &Path) -> bool {
    let root = crate::workspace::tmp_root(workspace_dir);
    let root = root.canonicalize().unwrap_or(root);
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    path.starts_with(&root)
}

/// True when `path` lies inside the workspace `.data` state folder.
fn is_under_data(workspace_dir: &Path, path: &Path) -> bool {
    let root = workspace_dir.join(".data");
    let root = root.canonicalize().unwrap_or(root);
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    path.starts_with(&root)
}

/// The one statement of the scratch rule. Three places need it — the
/// `file_actions` description (`tools/schema.rs`), the note appended to the
/// first scratch write of a session, and the end-of-turn nudge
/// (`llm_complete/engine.rs`) — and all three quote this string, so the
/// wording can never drift into three versions again. It is deliberately
/// exact: only files DIRECTLY inside `.data/tmp` are swept, the sweep is
/// lazy (it runs on the way into the next composer paste) and a subdirectory
/// there is never touched, which is why a deliverable must not wait for it.
pub(crate) const SCRATCH_RULE: &str = "Files directly in `.data/tmp` are scratch: the next composer paste sweeps day-old ones, a subdirectory is never swept — copy anything the user keeps to `./<project>/...`.";

/// Per-session flags for the end-of-turn deliverable reminder.
#[derive(Default)]
struct DeliverableTurn {
    scratch: bool,
    deliverable: bool,
}

fn deliverable_turns() -> &'static Mutex<HashMap<String, DeliverableTurn>> {
    static STATES: OnceLock<Mutex<HashMap<String, DeliverableTurn>>> = OnceLock::new();
    STATES.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Begin a new turn for `session_id`: forget the previous turn's scratch /
/// deliverable flags so the reminder reflects this turn only.
pub(crate) fn reset_deliverable_turn(session_id: &str) {
    if let Ok(mut turns) = deliverable_turns().lock() {
        turns.remove(session_id);
    }
}

/// Record where a successful mutation wrote. `scratch` = under `.data/tmp`,
/// `deliverable` = outside `.data` (a file in a project folder the user keeps).
fn note_write_target(session_id: Option<&str>, scratch: bool, deliverable: bool) {
    let Some(session_id) = session_id else {
        return;
    };
    if let Ok(mut turns) = deliverable_turns().lock() {
        let entry = turns.entry(session_id.to_string()).or_default();
        entry.scratch |= scratch;
        entry.deliverable |= deliverable;
    }
}

/// True when this turn wrote to `.data/tmp` but never wrote a project file.
pub(crate) fn turn_needs_deliverable_reminder(session_id: &str) -> bool {
    deliverable_turns()
        .lock()
        .ok()
        .and_then(|turns| turns.get(session_id).map(|t| t.scratch && !t.deliverable))
        .unwrap_or(false)
}

/// Sessions (or missions) that were already shown [`SCRATCH_RULE`] after a
/// write into the scratch area.
fn scratch_noted() -> &'static Mutex<HashSet<String>> {
    static NOTED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    NOTED.get_or_init(|| Mutex::new(HashSet::new()))
}

/// True the first time `key` asks for the scratch note, false afterwards.
///
/// The note is a reminder at the moment the rule first matters, not a caption
/// on every write — a session that writes ten scratch files used to append the
/// same sentence ten times. `None` (a call with neither session nor mission)
/// has no state to dedupe on and keeps the old behaviour. Bounded like
/// `scripts::note_successful_command`: cleared past a few hundred entries.
pub(super) fn first_scratch_note(key: Option<&str>) -> bool {
    let Some(key) = key else {
        return true;
    };
    let mut noted = crate::util::lock_recover(scratch_noted());
    if noted.len() > 512 {
        noted.clear();
    }
    noted.insert(key.to_string())
}

/// Entry point for the `file_actions` tool.
///
/// Split in two because the actions do not answer with the same kind of text.
/// `read` returns the file itself, so its result can begin with anything —
/// including the word "Error" — and only the read path can say whether the call
/// failed. Every other action answers with a report *about* the call ("Wrote 12
/// lines to …", "Found 3 matches", a root-header-wrapped listing), where the
/// `Error:` prefix is an accurate failure channel, so those stay on the plain
/// text return and the report bridge converts them.
///
/// Before the split, reading a log whose first line was `Error: connection
/// refused` came back as a *failed* call: a red row in the transcript, and for
/// a sub-agent one count against its failure budget.
pub(super) async fn handle_file_actions(
    app: &AppHandle,
    args: &Value,
    workspace_dir: &Path,
    // The composer `#` sub-workspace this conversation is pinned to, when it has
    // one: every path the model names resolves inside that folder instead of
    // the whole workspace (the workspace's shared `.data` stays reachable).
    // `None` = the whole workspace, which is what every other caller — an agent
    // mission, a background task, a maintenance pass — still gets.
    sandbox_root: Option<&Path>,
    protected_skill_root: Option<&Path>,
    mission_id: Option<&str>,
    session_id: Option<&str>,
    call_id: Option<&str>,
    cancel: Option<&std::sync::Arc<std::sync::atomic::AtomicBool>>,
) -> ToolResult {
    if args["action"].as_str().unwrap_or("") == "read" {
        return read_action(
            app,
            args,
            workspace_dir,
            sandbox_root,
            mission_id,
            session_id,
            call_id,
        )
        .await;
    }
    ToolResult::report(
        handle_other_actions(
            app,
            args,
            workspace_dir,
            sandbox_root,
            protected_skill_root,
            mission_id,
            session_id,
            call_id,
            cancel,
        )
        .await,
    )
}

/// `file_actions read`: the result is the file, so the verdict is decided here.
async fn read_action(
    app: &AppHandle,
    args: &Value,
    workspace_dir: &Path,
    sandbox_root: Option<&Path>,
    mission_id: Option<&str>,
    session_id: Option<&str>,
    call_id: Option<&str>,
) -> ToolResult {
    let path_str = args["path"].as_str().unwrap_or("");
    let root_dir = workspace_dir.to_path_buf();
    let locks = &app.state::<crate::AppState>().file_locks;
    let start_line = args["start_line"].as_i64();
    let end_line = args["end_line"].as_i64();
    // The range belongs in the label: "Reading a file" says nothing about
    // *which* part of it this call was asked for.
    let _ = emit_tool_progress(
        app,
        mission_id,
        session_id,
        call_id,
        format!(
            "*Reading {}{}*\n\n",
            path_str,
            super::outcome::line_range_suffix(start_line, end_line)
        ),
    );
    match resolve_file_action_path(path_str, &root_dir, sandbox_root, true) {
        Ok(p) => {
            match fs::metadata(&p) {
                Ok(metadata) if metadata.is_dir() => {
                    return ToolResult::error(format!("Error: {} is a directory", path_str));
                }
                Err(e) => {
                    return ToolResult::error(format!("Error reading file metadata: {}", e));
                }
                _ => {}
            }
            // The read stamp is taken after a *successful whole-file* read,
            // so it carries exactly the content the model is about to see. A
            // ranged read (lines 40–80) does not authorise a whole-file
            // overwrite and is therefore not stamped.
            let writer = super::file_locks::WriterId::new(session_id, mission_id);

            if start_line.is_none() && end_line.is_none() {
                return match fs::read_to_string(&p) {
                    // The content is the answer, whatever it starts with.
                    Ok(text) => {
                        locks.record_read_by(&writer, &p);
                        ToolResult::output(truncate_tool_output(text))
                    }
                    Err(err) => ToolResult::error(format!("Error reading file: {}", err)),
                };
            }

            let start = start_line.unwrap_or(1);
            let end = end_line.unwrap_or(i64::MAX);
            if start <= 0 || end < start {
                return ToolResult::error(
                    "Error: invalid line range. start_line must be >= 1 and end_line must be >= start_line.",
                );
            }

            match fs::File::open(&p) {
                Ok(file) => {
                    let reader = BufReader::new(file);
                    let mut result = String::new();
                    for (index, line) in reader.lines().enumerate() {
                        let line_num = (index + 1) as i64;
                        if line_num < start {
                            continue;
                        }
                        if line_num > end {
                            break;
                        }
                        match line {
                            Ok(text) => {
                                if !result.is_empty() {
                                    result.push('\n');
                                }
                                result.push_str(&text);
                            }
                            Err(e) => {
                                return ToolResult::error(format!("Error reading file: {}", e));
                            }
                        }
                    }
                    if result.is_empty() {
                        ToolResult::output("(no matching lines)")
                    } else {
                        ToolResult::output(result)
                    }
                }
                Err(e) => ToolResult::error(format!("Error opening file: {}", e)),
            }
        }
        Err(e) => ToolResult::error(format_file_action_error(e)),
    }
}

/// Every action except `read`: these answer with a report about the call.
async fn handle_other_actions(
    app: &AppHandle,
    args: &Value,
    workspace_dir: &Path,
    sandbox_root: Option<&Path>,
    protected_skill_root: Option<&Path>,
    // Current autonomous mission id, so progress lines reach the task row
    // instead of the main chat's `tool-call` transcript.
    mission_id: Option<&str>,
    // Chat session of the caller, routed onto the progress payloads so a
    // winding-down turn cannot paint rows into another conversation.
    session_id: Option<&str>,
    // `tool_call.id` of the call being executed, so a progress line lands on
    // that call's row when several run in parallel.
    call_id: Option<&str>,
    // Background-task cancel flag. Only `search` observes it; every other
    // action is short enough to run to completion.
    cancel: Option<&std::sync::Arc<std::sync::atomic::AtomicBool>>,
) -> String {
    let action = args["action"].as_str().unwrap_or("");
    let path_str = args["path"].as_str().unwrap_or("");
    let root_dir = workspace_dir.to_path_buf();
    // The one skills root is always backup-protected: whatever the mode, a
    // skill file or folder that is overwritten or deleted is copied aside
    // first (`skill.md.bak.1`, `demo.bak.1`). The backup is a safety net, not
    // a permission — the writable root stays mode-dependent.
    let skills_root = crate::workspace::skills_root(workspace_dir);
    let backup_root = Some(skills_root.as_path());
    // Cross-conversation race protection: per-path write locks plus
    // stale-write detection. `session_id` scopes the staleness verdict, so
    // two sessions editing the same file are serialised and the second one
    // is told to re-read instead of silently overwriting.
    let locks = &app.state::<crate::AppState>().file_locks;
    match action {
        "write" => {
            let content_str = args["content"].as_str().unwrap_or("");
            let _ = emit_tool_progress(app, mission_id, session_id, call_id, format!("*Writing {}*\n\n", path_str));
            match resolve_file_action_path(path_str, &root_dir, sandbox_root, false) {
                Ok(p) => {
                    if let Err(e) = ensure_mutation_allowed(&p, &root_dir, sandbox_root, protected_skill_root, action) {
                        return format_file_action_error(e);
                    }
                    // A whole-file overwrite of an existing file is the one
                    // blind mutation with no context to match against, so it
                    // is refused until this session has read the file — the
                    // same rule `patch` has always had. The head is shown so
                    // the retry is a read, not a guess, and the read is
                    // stamped so that retry can pass.
                    let writer = super::file_locks::WriterId::new(session_id, mission_id);
                    if p.is_file() && !locks.has_read_as(&writer, &p) {
                        return format!(
                            "Error: read {} before overwriting it — a blind write cannot know what it \
                             replaces.\n\nFirst 40 lines:\n{}",
                            path_str,
                            head_preview(&p, 40)
                        );
                    }
                    // Backup + write run inside the path lock: two
                    // conversations writing the same file are serialised, and
                    // the second one is refused unless it re-read the file
                    // after the first one's change.
                    super::session_activity::announce_peer_edit(
                        app,
                        session_id,
                        "write",
                        std::slice::from_ref(&p),
                    );
                    match locks
                        .with_write_guard_as(&writer, "write", std::slice::from_ref(&p), || {
                            // The skill gate: a write that would leave `skill.md`
                            // unparsable is refused before anything is touched —
                            // the previous content stays, so there is nothing to
                            // restore from a backup.
                            if let Some(error) = skill_write_violation(&p, content_str, &skills_root) {
                                return format!(
                                    "Error: refusing to write {} — a skill file must parse as a skill (frontmatter name + description): {}. The file is unchanged.",
                                    path_str, error
                                );
                            }
                            let backup = match backup_protected_path(&p, backup_root) {
                                Ok(backup) => backup,
                                Err(e) => return format!("Error: {}", e),
                            };
                            match crate::workspace::write_atomic(&p, content_str.as_bytes()) {
                                Ok(_) => {
                                    if let Some(backup) = backup {
                                        format!(
                                            "Successfully backed up to {} and wrote to {}",
                                            backup.display(),
                                            path_str
                                        )
                                    } else {
                                        format!("Successfully wrote to {}", path_str)
                                    }
                                }
                                Err(e) => format!("Error writing file: {}", e),
                            }
                        })
                        .await
                    {
                        Ok(result) => {
                            let scratch = is_scratch_path(&root_dir, &p);
                            note_write_target(session_id, scratch, !is_under_data(&root_dir, &p));
                            if scratch && first_scratch_note(session_id.or(mission_id)) {
                                format!("{result}\n\n{SCRATCH_RULE}")
                            } else {
                                result
                            }
                        }
                        Err(reason) => explain_stale(app, session_id, &p, reason),
                    }
                }
                Err(e) => format_file_action_error(e),
            }
        }
        "list" => {
            let _ = emit_tool_progress(app, mission_id, session_id, call_id, format!("*Listing {}*\n\n", path_str));
            match resolve_file_action_path(path_str, &root_dir, sandbox_root, true) {
                Ok(p) => {
                    match fs::metadata(&p) {
                        Ok(metadata) => {
                            if metadata.is_file() {
                                let name = p
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .unwrap_or(path_str)
                                    .to_string();
                                return format!("{} ({} bytes)", name, metadata.len());
                            }
                        }
                        Err(_) => {}
                    }

                    match fs::read_dir(&p) {
                        Ok(entries) => {
                            let mut res = Vec::new();
                            for entry in entries.flatten() {
                                // `.data` (database, memory, todos, skills) lives
                                // inside the workspace, so it is listed like any
                                // other folder — the assistant may read and
                                // manage its own state there.
                                if let Ok(name) = entry.file_name().into_string() {
                                    let is_dir = entry
                                        .file_type()
                                        .map(|t| t.is_dir())
                                        .unwrap_or(false);
                                    if is_dir {
                                        res.push(format!("{}/", name));
                                    } else {
                                        let size =
                                            entry.metadata().map(|m| m.len()).unwrap_or(0);
                                        res.push(format!("{} ({} bytes)", name, size));
                                    }
                                }
                            }
                            if res.is_empty() {
                                "(empty directory)".to_string()
                            } else {
                                res.join("\n")
                            }
                        }
                        Err(e) => format!("Error listing directory: {}", e),
                    }
                }
                Err(e) => format_file_action_error(e),
            }
        }
        "search" => {
            let query = args["query"].as_str().unwrap_or("").to_string();
            let options = SearchOptions {
                recursive: args["recursive"].as_bool().unwrap_or(true),
                case_sensitive: args["case_sensitive"].as_bool().unwrap_or(false),
                smart_case: args["smart_case"].as_bool().unwrap_or(false),
                use_regex: args["use_regex"].as_bool().unwrap_or(false),
                include_hidden: args["include_hidden"].as_bool().unwrap_or(true),
                respect_gitignore: args["respect_gitignore"].as_bool().unwrap_or(true),
                glob: args["glob"].as_str().map(str::to_string),
                max_matches: args["max_results"]
                    .as_u64()
                    .map(|value| value.clamp(1, 20_000) as usize)
                    .unwrap_or(SEARCH_MAX_MATCHES),
                abort: cancel.cloned(),
            };

            if query.is_empty() {
                return "Error: query is required for search.".to_string();
            }

            let _ = emit_tool_progress(
                app,
                mission_id,
                session_id,
                call_id,
                format!(
                    "*Searching {} for {}{}*\n\n",
                    path_str,
                    serde_json::to_string(&query).unwrap_or_else(|_| query.to_string()),
                    // A capped search explains a short list; say so up front
                    // instead of leaving the row looking complete.
                    args["max_results"]
                        .as_u64()
                        .map(|value| format!(" (max {value})"))
                        .unwrap_or_default()
                ),
            );

            match resolve_file_action_path(path_str, &root_dir, sandbox_root, true) {
                Ok(p) => {
                    // Fan-out over a large tree plus per-file IO is
                    // long-running blocking work — keep it off the
                    // async runtime so streaming keeps flowing.
                    let search_root = root_dir.clone();
                    let outcome = tauri::async_runtime::spawn_blocking(move || {
                        run_integrated_search(&query, &p, &search_root, &options)
                    })
                    .await
                    .unwrap_or_else(|e| Err(format!("Search task failed: {}", e)));

                    match outcome {
                        Ok(output) => output,
                        Err(e) => format!("Error: {}", e),
                    }
                }
                Err(e) => format_file_action_error(e),
            }
        }
        "rename" | "move" => {
            let new_path = args["new_path"].as_str().unwrap_or("");
            let _ = emit_tool_progress(
                app,
                mission_id,
                session_id,
                call_id,
                format!("*Moving {} -> {}*\n\n", path_str, new_path),
            );
            if new_path.is_empty() {
                return "Error: new_path is required for move/rename.".to_string();
            }
            match resolve_file_action_path(path_str, &root_dir, sandbox_root, true) {
                Ok(src) => {
                    if let Err(e) = ensure_mutation_allowed(&src, &root_dir, sandbox_root, protected_skill_root, action) {
                        return format_file_action_error(e);
                    }
                    match resolve_file_action_path(new_path, &root_dir, sandbox_root, false) {
                        Ok(dst) => {
                            if let Err(e) = ensure_mutation_allowed(&dst, &root_dir, sandbox_root, protected_skill_root, action) {
                                return format_file_action_error(e);
                            }
                            // Both paths are locked together (sorted order in
                            // the guard, so opposite-direction moves cannot
                            // deadlock). The source is relocated, not
                            // overwritten, so it only refuses a change after
                            // this session last read it — an unseen source
                            // moves (a binary file can never be read at all).
                            // A destination that already exists would be
                            // overwritten blind, so it keeps the full gate.
                            let guard_paths = [src.clone(), dst.clone()];
                            let gates = [
                                (
                                    src.clone(),
                                    super::file_locks::StaleGate::ChangedSinceRead,
                                ),
                                (dst.clone(), super::file_locks::StaleGate::Full),
                            ];
                            let writer = super::file_locks::WriterId::new(session_id, mission_id);
                            super::session_activity::announce_peer_edit(
                                app,
                                session_id,
                                "move",
                                &guard_paths,
                            );
                            match locks.with_guard_as(&writer, "move", &gates, || {
                                    let backup = match backup_protected_path(&src, backup_root) {
                                        Ok(backup) => backup,
                                        Err(e) => return format!("Error: {}", e),
                                    };
                                    // If the destination already exists and is a
                                    // protected file, back it up before overwriting.
                                    let dst_backup =
                                        match backup_protected_path(&dst, backup_root) {
                                            Ok(backup) => backup,
                                            Err(e) => return format!("Error: {}", e),
                                        };
                                    if let Some(parent) = dst.parent() {
                                        if let Err(e) = fs::create_dir_all(parent) {
                                            return format!("Error creating destination directory: {}", e);
                                        }
                                    }
                                    match move_path(&src, &dst) {
                                        Ok(_) => {
                                            let backup_note = match (backup, dst_backup) {
                                                (Some(b), _) => {
                                                    format!(" (source backed up to {})", b.display())
                                                }
                                                (None, Some(b)) => format!(
                                                    " (destination backed up to {})",
                                                    b.display()
                                                ),
                                                (None, None) => String::new(),
                                            };
                                            format!(
                                                "Successfully moved {} to {}{}",
                                                path_str, new_path, backup_note
                                            )
                                        }
                                        Err(e) => format!(
                                            "Error moving {} to {}: {}",
                                            path_str, new_path, e
                                        ),
                                    }
                                })
                                .await
                            {
                                Ok(result) => {
                                    // The source no longer exists: its history
                                    // is gone, so a recreated file starts clean
                                    // (the destination's record is the fresh one).
                                    locks.forget(&src);
                                    result
                                }
                                Err(reason) => explain_stale(app, session_id, &src, reason),
                            }
                        }
                        Err(e) => format_file_action_error(e),
                    }
                }
                Err(e) => format_file_action_error(e),
            }
        }
        "patch" => {
            // The model may send the diff as one string or as an array
            // of chunks; join chunks so both shapes work.
            let patch_str = match args["patch"].as_str() {
                Some(value) => value.to_string(),
                None => args["patch"]
                    .as_array()
                    .map(|chunks| {
                        chunks
                            .iter()
                            .filter_map(|chunk| chunk.as_str())
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default(),
            };
            let _ = emit_tool_progress(app, mission_id, session_id, call_id, format!("*Patching {}*\n\n", path_str));
            match resolve_file_action_path(path_str, &root_dir, sandbox_root, true) {
                Ok(p) => {
                    if let Err(e) = ensure_mutation_allowed(&p, &root_dir, sandbox_root, protected_skill_root, action) {
                        return format_file_action_error(e);
                    }
                    // A patch carries its own proof of a read: every hunk's
                    // old lines must match the file byte-for-byte, so a
                    // context the model never saw simply fails to match and
                    // the patch engine reports the nearest real lines. That
                    // makes both the "has read" gate and the STALE WRITE
                    // check redundant here — a change elsewhere in the file
                    // leaves the hunks matching (safe to apply), and a
                    // change inside them is the mismatch the engine already
                    // reports. Only the path lock (no two writers at once)
                    // and the peer-edit announcement are kept.
                    let writer = super::file_locks::WriterId::new(session_id, mission_id);
                    super::session_activity::announce_peer_edit(
                        app,
                        session_id,
                        "patch",
                        std::slice::from_ref(&p),
                    );
                    match locks
                        .with_path_lock_as(&writer, "patch", std::slice::from_ref(&p), || {
                            let backup = match backup_protected_path(&p, backup_root) {
                                Ok(backup) => backup,
                                Err(e) => return format!("Error: {}", e),
                            };
                            match fs::read_to_string(&p) {
                                Ok(original) => match apply_unified_patch(&original, &patch_str) {
                                    Ok((patched, notes)) => {
                                        // The skill gate: refuse a patch that would
                                        // break the skill's frontmatter before it is
                                        // written — the file stays as it was.
                                        if let Some(error) = skill_write_violation(&p, &patched, &skills_root) {
                                            return format!(
                                                "Error: refusing to patch {} — the patched skill file would not parse: {}. The file is unchanged.",
                                                path_str, error
                                            );
                                        }
                                        match crate::workspace::write_atomic(&p, patched.as_bytes()) {
                                        Ok(_) => {
                                            let notes = if notes.is_empty() {
                                                String::new()
                                            } else {
                                                format!(
                                                    "\n\nPatch notes:\n{}",
                                                    notes
                                                        .iter()
                                                        .map(|note| format!("- {note}"))
                                                        .collect::<Vec<_>>()
                                                        .join("\n")
                                                )
                                            };
                                            if let Some(backup) = backup {
                                                format!(
                                                    "Successfully backed up to {} and patched {}{}",
                                                    backup.display(),
                                                    path_str,
                                                    notes
                                                )
                                            } else {
                                                format!("Successfully patched {}{}", path_str, notes)
                                            }
                                        }
                                        Err(e) => {
                                            format!("Error writing patched file: {}", e)
                                        }
                                    }
                                    }
                                    Err(report) => format!(
                                        "Error: applying patch to {}:\n{}",
                                        path_str, report
                                    ),
                                },
                                Err(e) => format!("Error reading file: {}", e),
                            }
                        })
                        .await
                    {
                        Ok(result) => {
                            note_write_target(
                                session_id,
                                is_scratch_path(&root_dir, &p),
                                !is_under_data(&root_dir, &p),
                            );
                            result
                        }
                        Err(reason) => explain_stale(app, session_id, &p, reason),
                    }
                }
                Err(e) => format_file_action_error(e),
            }
        }
        "diff" => {
            let new_path = args["new_path"].as_str().unwrap_or("");
            if new_path.is_empty() {
                return "Error: new_path is required for diff (the file to compare against)."
                    .to_string();
            }
            let context_lines = args["context_lines"]
                .as_u64()
                .map(|value| value.clamp(0, 20) as usize)
                .unwrap_or(3);
            let ignore_whitespace = args["ignore_whitespace"].as_bool().unwrap_or(false);
            let _ = emit_tool_progress(
                app,
                mission_id,
                session_id,
                call_id,
                format!("*Comparing {} → {}*\n\n", path_str, new_path),
            );

            let original_path =
                match resolve_file_action_path(path_str, &root_dir, sandbox_root, true) {
                    Ok(p) => p,
                    Err(e) => return format_file_action_error(e),
                };
            let modified_path =
                match resolve_file_action_path(new_path, &root_dir, sandbox_root, true) {
                    Ok(p) => p,
                    Err(e) => return format_file_action_error(e),
                };

            let original = match read_diff_input(&original_path) {
                Ok(text) => text,
                Err(e) => return e,
            };
            let modified = match read_diff_input(&modified_path) {
                Ok(text) => text,
                Err(e) => return e,
            };

            match build_file_diff(
                path_str,
                new_path,
                &original,
                &modified,
                context_lines,
                ignore_whitespace,
            ) {
                None => format!("No differences between {} and {}.", path_str, new_path),
                // The summary goes first: tool output keeps a head+tail
                // slice, so a truncation marker mid-diff never hides it.
                Some(diff) => format!(
                    "{} vs {}: +{} / -{} lines across {} hunk(s)\n\n{}",
                    path_str, new_path, diff.added, diff.removed, diff.hunks, diff.text
                ),
            }
        }
        "mkdir" => {
            let _ = emit_tool_progress(
                app,
                mission_id,
                session_id,
                call_id,
                format!("*Creating directory {}*\n\n", path_str),
            );
            match resolve_file_action_path(path_str, &root_dir, sandbox_root, false) {
                Ok(p) => {
                    if let Err(e) = ensure_mutation_allowed(&p, &root_dir, sandbox_root, protected_skill_root, action) {
                        return format_file_action_error(e);
                    }
                    if p.exists() && p.is_file() {
                        return format!("Error: {} is an existing file", path_str);
                    }
                    match fs::create_dir_all(&p) {
                        Ok(_) => format!("Successfully created directory {}", path_str),
                        Err(e) => format!("Error creating directory: {}", e),
                    }
                }
                Err(e) => format_file_action_error(e),
            }
        }
        "delete" => {
        let _ = emit_tool_progress(app, mission_id, session_id, call_id, format!("*Deleting {}*\n\n", path_str));
            match resolve_file_action_path(path_str, &root_dir, sandbox_root, true) {
                Ok(p) => {
                    if let Err(e) = ensure_mutation_allowed(&p, &root_dir, sandbox_root, protected_skill_root, action) {
                        return format_file_action_error(e);
                    }
                    // Deleting destroys content without depending on it, so
                    // the delete takes only the "changed since your last
                    // read" half of the gate: an unseen file is deletable (a
                    // binary one can never be read at all), while a file this
                    // session read and that changed since is still refused.
                    let writer = super::file_locks::WriterId::new(session_id, mission_id);
                    super::session_activity::announce_peer_edit(
                        app,
                        session_id,
                        "delete",
                        std::slice::from_ref(&p),
                    );
                    match locks.with_guard_as(
                        &writer,
                        "delete",
                        &[(p.clone(), super::file_locks::StaleGate::ChangedSinceRead)],
                        || {
                            let backup = match backup_protected_path(&p, backup_root) {
                                Ok(backup) => backup,
                                Err(e) => return format!("Error: {}", e),
                            };
                            if p.is_dir() {
                                match fs::remove_dir_all(&p) {
                                    Ok(_) => format!("Successfully deleted directory {}", path_str),
                                    Err(e) => format!("Error deleting directory: {}", e),
                                }
                            } else {
                                match fs::remove_file(&p) {
                                    Ok(_) => {
                                        if let Some(backup) = backup {
                                            format!(
                                                "Successfully backed up to {} and deleted file {}",
                                                backup.display(),
                                                path_str
                                            )
                                        } else {
                                            format!("Successfully deleted file {}", path_str)
                                        }
                                    }
                                    Err(e) => format!("Error deleting file: {}", e),
                                }
                            }
                        })
                        .await
                    {
                        Ok(result) => {
                            // The path no longer exists: its write history is
                            // gone, so a recreated file starts clean.
                            locks.forget(&p);
                            result
                        }
                        Err(reason) => explain_stale(app, session_id, &p, reason),
                    }
                }
                Err(e) => format_file_action_error(e),
            }
        }
        _ => format!("Unknown action '{}' for file_actions tool.", action),
    }
}

/// Resolve a `file_actions` path strictly inside the workspace — or, for a
/// conversation pinned to a `#` sub-workspace, strictly inside that folder.
///
/// There is deliberately no "external path" escape hatch: `file_actions` is
/// the structured, model-facing file API and must never reach outside the
/// root. Anything that resolves outside it is rejected outright, before any
/// filesystem access happens. Shell tools (`run_shell`) are the place where
/// the user stays in control of arbitrary paths, and they are not confined by
/// a sub-workspace.
///
/// The workspace's shared `.data` stays reachable from a sub-workspace: the
/// conversation reads the very same skills, memory and temp folder as any
/// other, and it is the only `.data` that exists.
fn resolve_file_action_path(
    input: &str,
    workspace_dir: &Path,
    sandbox_root: Option<&Path>,
    require_exists: bool,
) -> Result<PathBuf, String> {
    // The cause is kept: "outside the workspace" and "this path cannot be
    // resolved" are different problems, and reporting both as an escape sent
    // the model rewriting a path that was already correct (an absolute path to
    // a file that does not exist yet used to land here).
    let (path, _relative) = resolve_input_path(workspace_dir, input).map_err(|e| {
        format!(
            "Path '{}' cannot be used under the workspace root '{}': {}",
            input,
            workspace_dir.display(),
            e
        )
    })?;
    // Paths stay workspace-relative for a pinned conversation too — that is the
    // spelling an `@` mention, a `run_shell` listing and every other tool use —
    // so a name that resolves to the workspace root itself (`.`, `./`, the
    // absolute root) means the conversation's own folder instead: `list .`
    // lists the folder the session works in, not the whole workspace.
    let path = match sandbox_root {
        Some(sandbox) if same_path_lenient(&path, workspace_dir) => sandbox.to_path_buf(),
        _ => path,
    };
    if let Some(sandbox) = sandbox_root {
        // `..`, an absolute spelling or a symlink can still name a place
        // outside the folder: what was resolved must be inside it, or inside
        // the workspace's shared `.data`.
        if !path_is_within_lenient(&path, sandbox)
            && !path_is_within_lenient(&path, &workspace_dir.join(".data"))
        {
            return Err(format!(
                "Path '{}' is outside this conversation's folder '{}'. This session's file tools work inside '{}' and the workspace's .data, and the folder is fixed for the whole conversation.",
                input,
                super::paths::workspace_relative_display(workspace_dir, sandbox),
                super::paths::workspace_relative_display(workspace_dir, sandbox),
            ));
        }
    }
    if require_exists && !path.exists() {
        return Err(match sandbox_root {
            Some(sandbox) => format!(
                "Path '{}' was not found under workspace root '{}'. This conversation's folder is '{}', and paths stay workspace-relative: name a file inside it as '{}/...'.",
                input,
                workspace_dir.display(),
                super::paths::workspace_relative_display(workspace_dir, sandbox),
                super::paths::workspace_relative_display(workspace_dir, sandbox),
            ),
            None => format!(
                "Path '{}' was not found under workspace root '{}'",
                input,
                workspace_dir.display()
            ),
        });
    }
    Ok(path)
}

/// Both mutation gates at once: the workspace's own rules
/// ([`ensure_mutation_target_allowed`]) plus the conversation's sub-workspace
/// folder, which is the session's root and must not be wiped by a `delete .`.
fn ensure_mutation_allowed(
    path: &Path,
    workspace_dir: &Path,
    sandbox_root: Option<&Path>,
    writable_skill_root: Option<&Path>,
    action: &str,
) -> Result<(), String> {
    ensure_mutation_target_allowed(path, workspace_dir, writable_skill_root, action)?;
    if let Some(sandbox) = sandbox_root {
        if same_path_lenient(path, sandbox) {
            return Err(
                "This conversation's folder itself cannot be modified or deleted; target a file or a folder inside it."
                    .to_string(),
            );
        }
    }
    Ok(())
}

fn format_file_action_error(err: String) -> String {
    if err.starts_with("Error") {
        err
    } else {
        format!("Error: {}", err)
    }
}

fn is_path_protected(path: &Path, protected_root: Option<&Path>) -> bool {
    let Some(protected_root) = protected_root else {
        return false;
    };
    let normalized = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());

    let normalized_root = protected_root
        .canonicalize()
        .unwrap_or_else(|_| protected_root.to_path_buf());
    normalized.starts_with(&normalized_root)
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

pub(super) fn backup_protected_path(
    path: &Path,
    protected_root: Option<&Path>,
) -> Result<Option<PathBuf>, String> {
    if !path.exists() || !is_path_protected(path, protected_root) {
        return Ok(None);
    }

    let backup_path = next_backup_path(path)?;
    if path.is_dir() {
        // A deleted skill folder is copied wholesale — the backup keeps the
        // whole skill (not just `skill.md`) so it can be restored.
        copy_dir_recursive(path, &backup_path).map_err(|e| {
            format!(
                "Failed to back up '{}' to '{}': {}",
                path.display(),
                backup_path.display(),
                e
            )
        })?;
    } else if path.is_file() {
        fs::copy(path, &backup_path).map_err(|e| {
            format!(
                "Failed to back up '{}' to '{}': {}",
                path.display(),
                backup_path.display(),
                e
            )
        })?;
    } else {
        return Ok(None);
    }
    Ok(Some(backup_path))
}

/// The gate a skill write has to pass: a `skill.md` / `SKILL.md` directly
/// inside a skill folder (one level under the skills root) must still parse as
/// a skill after the write. `Some(error)` is the reason the write is refused —
/// the file is left untouched, so there is nothing to restore.
///
/// A file that merely happens to be called `skill.md` (a template, a note in a
/// sub-folder) is not a skill definition and is not checked.
fn skill_write_violation(path: &Path, content: &str, skills_root: &Path) -> Option<String> {
    let is_skill_doc = path
        .file_name()
        .and_then(|name| name.to_str())
        .map(|name| name.eq_ignore_ascii_case("skill.md"))
        .unwrap_or(false);
    if !is_skill_doc {
        return None;
    }
    let Some(folder) = path.parent() else {
        return None;
    };
    if folder.parent() != Some(skills_root) {
        return None;
    }
    match crate::skills::parse_skill_md(content) {
        Ok(_) => None,
        Err(error) => Some(error),
    }
}

/// Maximum size of a single file accepted by the `diff` action. The Myers diff
/// costs roughly O(N·D) in the number of changed lines, so a pair of
/// multi-megabyte files (minified bundles, huge logs) would block the async
/// runtime for minutes while producing a diff nobody can read.
const DIFF_MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;

/// A unified diff between two files plus the counts shown in the summary line.
pub(super) struct FileDiff {
    /// Rendered `---` / `+++` / `@@` text, ready to hand back to the model.
    pub(super) text: String,
    pub(super) added: usize,
    pub(super) removed: usize,
    pub(super) hunks: usize,
}

/// Read one side of a `diff` comparison. Directories, binary and oversized
/// files are rejected with an actionable message instead of producing a
/// mojibake diff the model then has to interpret.
fn read_diff_input(path: &Path) -> Result<String, String> {
    let metadata =
        fs::metadata(path).map_err(|e| format!("Error reading '{}': {}", path.display(), e))?;
    if metadata.is_dir() {
        return Err(format!(
            "Error: '{}' is a directory; the diff action compares two files.",
            path.display()
        ));
    }
    if metadata.len() > DIFF_MAX_FILE_BYTES {
        return Err(format!(
            "Error: '{}' is {} bytes, above the {} byte diff limit. Compare a smaller file, or read a line range with the 'read' action and diff the excerpts.",
            path.display(),
            metadata.len(),
            DIFF_MAX_FILE_BYTES
        ));
    }

    let bytes = fs::read(path).map_err(|e| format!("Error reading '{}': {}", path.display(), e))?;
    if is_probably_binary(&bytes) {
        return Err(format!(
            "Error: '{}' looks like a binary file; the diff action only supports text files.",
            path.display()
        ));
    }

    String::from_utf8(bytes).map_err(|_| {
        format!(
            "Error: '{}' is not valid UTF-8 text; the diff action only supports text files.",
            path.display()
        )
    })
}

/// Drop a UTF-8 BOM and normalize CRLF to LF, so a pair that only differs in
/// line endings (or was saved by an editor that injects a BOM) does not show up
/// as a whole-file rewrite — the same tolerance `apply_unified_patch` applies.
fn normalize_diff_input(text: &str) -> String {
    let without_bom = text.strip_prefix('\u{feff}').unwrap_or(text);
    without_bom.replace("\r\n", "\n")
}

/// `git diff -w` style normalization: trim each line and collapse internal
/// whitespace runs down to a single space.
fn collapse_whitespace(text: &str) -> String {
    text.lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Build a git-style unified diff between two file contents. Returns `None`
/// when the normalized contents are identical so callers can report "no
/// differences" without materializing a patch.
pub(super) fn build_file_diff(
    original_label: &str,
    modified_label: &str,
    original: &str,
    modified: &str,
    context_lines: usize,
    ignore_whitespace: bool,
) -> Option<FileDiff> {
    let normalize = |text: &str| {
        let normalized = normalize_diff_input(text);
        if ignore_whitespace {
            collapse_whitespace(&normalized)
        } else {
            normalized
        }
    };

    let original = normalize(original);
    let modified = normalize(modified);
    if original == modified {
        return None;
    }

    let patch = diffy::DiffOptions::new()
        .set_context_len(context_lines)
        .set_original_filename(original_label.to_string())
        .set_modified_filename(modified_label.to_string())
        .create_patch(&original, &modified);

    let mut added = 0usize;
    let mut removed = 0usize;
    for line in patch.hunks().iter().flat_map(|hunk| hunk.lines()) {
        match line {
            diffy::Line::Insert(_) => added += 1,
            diffy::Line::Delete(_) => removed += 1,
            diffy::Line::Context(_) => {}
        }
    }

    Some(FileDiff {
        text: patch.to_string(),
        added,
        removed,
        hunks: patch.hunks().len(),
    })
}

/// Recursively copy a directory tree from `src` to `dst`.
fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("Failed to create '{}': {}", dst.display(), e))?;
    for entry in
        fs::read_dir(src).map_err(|e| format!("Failed to read '{}': {}", src.display(), e))?
    {
        let entry = entry.map_err(|e| format!("Failed to read directory entry: {}", e))?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if entry
            .file_type()
            .map_err(|e| format!("Failed to get file type for '{}': {}", from.display(), e))?
            .is_dir()
        {
            copy_dir_recursive(&from, &to)?;
        } else {
            fs::copy(&from, &to)
                .map_err(|e| format!("Failed to copy '{}': {}", from.display(), e))?;
        }
    }
    Ok(())
}

/// Move `src` to `dst`, falling back to copy + delete when `fs::rename` fails
/// (e.g. cross-device `EXDEV` when src and dst are on different filesystems).
fn move_path(src: &Path, dst: &Path) -> Result<(), String> {
    match fs::rename(src, dst) {
        Ok(_) => Ok(()),
        Err(_) => {
            if src.is_dir() {
                copy_dir_recursive(src, dst)?;
                fs::remove_dir_all(src).map_err(|e| e.to_string())
            } else {
                fs::copy(src, dst).map_err(|e| e.to_string())?;
                fs::remove_file(src).map_err(|e| e.to_string())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn make_temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rabbit-chat-studio-file-actions-{label}-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A skill folder deleted in self-evolution mode is copied to
    /// `<name>.bak.<n>` before removal — the whole folder, not just the
    /// `skill.md` inside it.
    #[test]
    fn deleting_a_skill_backs_up_the_whole_folder() {
        let skills_root = make_temp_dir("skill-backup").join("skills");
        let skill_dir = skills_root.join("demo");
        fs::create_dir_all(skill_dir.join("assets")).unwrap();
        fs::write(
            skill_dir.join("skill.md"),
            "---\nname: demo\ndescription: d\n---\n",
        )
        .unwrap();
        fs::write(skill_dir.join("assets").join("note.txt"), "hello").unwrap();

        let backup = backup_protected_path(&skill_dir, Some(&skills_root))
            .unwrap()
            .expect("a protected folder must be backed up");

        assert_eq!(backup, skills_root.join("demo.bak.1"));
        assert!(backup.join("skill.md").is_file());
        assert_eq!(
            fs::read_to_string(backup.join("assets").join("note.txt")).unwrap(),
            "hello"
        );

        // A second backup never overwrites the first one.
        let second = backup_protected_path(&skill_dir, Some(&skills_root))
            .unwrap()
            .expect("a protected folder must be backed up");
        assert_eq!(second, skills_root.join("demo.bak.2"));

        let _ = fs::remove_dir_all(skills_root.parent().unwrap());
    }

    /// A plain file inside the skills root is backed up next to itself.
    #[test]
    fn editing_a_skill_file_creates_a_sibling_backup() {
        let skills_root = make_temp_dir("skill-file-backup").join("skills");
        let skill_dir = skills_root.join("demo");
        fs::create_dir_all(&skill_dir).unwrap();
        let skill_file = skill_dir.join("skill.md");
        fs::write(&skill_file, "original").unwrap();

        let backup = backup_protected_path(&skill_file, Some(&skills_root))
            .unwrap()
            .expect("a protected file must be backed up");

        assert_eq!(backup, skill_dir.join("skill.md.bak.1"));
        assert_eq!(fs::read_to_string(&backup).unwrap(), "original");

        let _ = fs::remove_dir_all(skills_root.parent().unwrap());
    }

    /// Paths outside the protected roots are never backed up.
    #[test]
    fn unprotected_paths_are_not_backed_up() {
        let root = make_temp_dir("unprotected");
        let file = root.join("notes.md");
        fs::write(&file, "x").unwrap();

        assert!(backup_protected_path(&file, None).unwrap().is_none());

        let _ = fs::remove_dir_all(&root);
    }

    /// The skill gate: a `skill.md` directly under the skills root must parse;
    /// a broken write is refused (the file is left untouched), and a file that
    /// merely happens to be named skill.md elsewhere is not checked.
    #[test]
    fn skill_writes_must_keep_the_frontmatter_parsable() {
        let root = make_temp_dir("skill-gate");
        let skills_root = root.join("skills");
        let valid = "---\nname: demo\ndescription: d\n---\n\nbody\n";
        let broken = "---\nname: [oops\n---\n";
        let skill_doc = skills_root.join("demo").join("skill.md");
        assert!(skill_write_violation(&skill_doc, valid, &skills_root).is_none());
        assert!(skill_write_violation(&skill_doc, broken, &skills_root).is_some());
        // The upper-case spelling is the same document.
        let upper = skills_root.join("demo").join("SKILL.md");
        assert!(skill_write_violation(&upper, broken, &skills_root).is_some());
        // A file that is not a skill definition is not checked.
        assert!(skill_write_violation(&root.join("notes.md"), broken, &skills_root).is_none());
        assert!(skill_write_violation(
            &skills_root.join("demo").join("notes.md"),
            broken,
            &skills_root
        )
        .is_none());
        // Only one level under the skills root is a skill folder.
        assert!(skill_write_violation(
            &skills_root.join("a").join("b").join("skill.md"),
            broken,
            &skills_root
        )
        .is_none());
        let _ = fs::remove_dir_all(&root);
    }

    /// A conversation pinned to a `#` sub-workspace resolves paths inside that
    /// folder, the workspace's one `.data` stays reachable, and nothing outside
    /// the folder can be named.
    #[test]
    fn a_sub_workspace_confines_paths_but_keeps_the_workspace_data_shared() {
        let root = make_temp_dir("sandbox");
        let workspace = root.join("ws");
        let sandbox = workspace.join("project");
        fs::create_dir_all(sandbox.join("src")).unwrap();
        fs::create_dir_all(workspace.join("other")).unwrap();
        fs::create_dir_all(workspace.join(".data").join("skills").join("demo")).unwrap();
        fs::write(sandbox.join("src").join("main.rs"), "fn main() {}").unwrap();
        fs::write(workspace.join("other").join("notes.txt"), "elsewhere").unwrap();
        fs::write(
            workspace.join(".data").join("skills").join("demo").join("skill.md"),
            "---\nname: demo\ndescription: d\n---\n",
        )
        .unwrap();

        // The session pin resolves to a canonical path (`session_sandbox`).
        let sandbox = fs::canonicalize(&sandbox).unwrap();
        let canonical_sandbox = sandbox.clone();
        let canonical_data = fs::canonicalize(workspace.join(".data")).unwrap();

        // Inside the folder — relative and absolute alike.
        let inside =
            resolve_file_action_path("project/src/main.rs", &workspace, Some(&sandbox), true)
                .unwrap();
        assert!(inside.starts_with(&canonical_sandbox));
        let absolute = sandbox.join("src").join("main.rs").display().to_string();
        assert!(
            resolve_file_action_path(&absolute, &workspace, Some(&sandbox), true)
                .unwrap()
                .starts_with(&canonical_sandbox)
        );

        // `.` means the conversation's own folder, not the workspace root.
        let dot = resolve_file_action_path(".", &workspace, Some(&sandbox), true).unwrap();
        assert!(dot.starts_with(&canonical_sandbox));

        // Outside the folder: refused, however it is spelled.
        let elsewhere = workspace.join("other").join("notes.txt").display().to_string();
        for bad in [
            "other/notes.txt".to_string(),
            "../other/notes.txt".to_string(),
            ".data/../other/notes.txt".to_string(),
            elsewhere,
        ] {
            let err = resolve_file_action_path(&bad, &workspace, Some(&sandbox), true)
                .unwrap_err();
            assert!(
                err.contains("outside this conversation's folder")
                    || err.contains("escapes workspace directory"),
                "'{bad}' must be refused, got: {err}"
            );
        }

        // The workspace's own `.data` is still the one shared state directory.
        let skill = resolve_file_action_path(
            ".data/skills/demo/skill.md",
            &workspace,
            Some(&sandbox),
            true,
        )
        .unwrap();
        assert!(skill.starts_with(&canonical_data));

        // A path that is merely missing names the folder it should be inside.
        let missing = resolve_file_action_path(
            "project/only-in-the-folder.txt",
            &workspace,
            Some(&sandbox),
            true,
        )
        .unwrap_err();
        assert!(missing.contains("conversation's folder is 'project'"), "{missing}");

        // The folder itself is never a mutation target …
        let err = ensure_mutation_allowed(&sandbox, &workspace, Some(&sandbox), None, "delete")
            .unwrap_err();
        assert!(err.contains("folder itself"), "{err}");
        // … while a file inside it is.
        assert!(ensure_mutation_allowed(&inside, &workspace, Some(&sandbox), None, "write").is_ok());

        // Without a sandbox nothing changes: the whole workspace is the root.
        assert!(resolve_file_action_path("other/notes.txt", &workspace, None, true).is_ok());

        let _ = fs::remove_dir_all(&root);
    }
}
