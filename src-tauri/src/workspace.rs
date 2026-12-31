//! Workspace-scoped runtime state: the hidden `.data` directory.
//!
//! Everything that belongs to the *current workspace* lives in one hidden
//! directory inside the workspace root, so switching the workspace switches
//! the whole state (database, memory, todos, skills) in one step:
//!
//! ```text
//! <workspace>/
//!   .data/
//!     chat.db                  SQLite: history / API monitor / missions
//!     memory/{user,repo}/...   memory tool file backend
//!     memory/evolution/...     self-evolution entries (front matter) + archive/
//!     todos/<session>/...      todos tool
//!     skills/<name>/skill.md   workspace skills (the only skills root)
//!     scripts/                 run_shell script library (on the child PATH)
//!     tmp/                     scratch: composer pastes + PDF mention cache
//!     tmp/agents/<session-id>/<batch-id>/...  sub-agent exchange area
//!     mcp/<slug>/server.*      self-built MCP servers (evolution mode)
//!     mcp.conf                 self-built server roster (merged with the
//!                              app-data mcp_servers.json)
//!     skills.status            per-workspace skill enablement + metadata
//!     soul.md                  the user's personality definition
//!                              (Settings → System → 性格定义)
//!     timers.json              pending "continue the task" timers
//! ```
//!
//! `.data` is part of the workspace: `file_actions` lists, searches, reads and
//! writes it like any other folder (the SQLite database excepted — see
//! `tools::paths`). On Windows the directory carries the file-system hidden
//! attribute so it stays out of Explorer. Application-level files
//! (config.json, app-<date>.log, MCP/sub-agent definitions, backups) remain in the OS
//! app data directory; timers live here because a timer resumes a chat session
//! of *this* workspace.

use std::path::{Path, PathBuf};

/// Replace `path` with `bytes` in one step, so a reader never sees a
/// half-written file and an interrupted write (Stop, crash, kill) cannot
/// leave one behind.
///
/// The bytes go to a sibling `<name>.<pid>.tmp`, the file is synced, and a
/// rename replaces the target. Unix renames over an existing file; Windows
/// does so too unless another process holds the target open without
/// `FILE_SHARE_DELETE` (an editor, a viewer, a lingering shell redirect) —
/// in that case the fallback removes the target and retries, and the caller
/// is told through [`WriteOutcome`] that the swap was not atomic. The temp
/// file is removed on every failure path; losing the *new* content would be
/// worse than a brief non-atomic window, so the last resort is a plain
/// `fs::write`, again reported as `Direct`.
///
/// This is the one write primitive for workspace files. Model-driven
/// writers (`file_actions`, the agent definitions) go through it inside the
/// `FileLockRegistry` guard; single-writer stores (memory, todos, timers)
/// call it directly. Nothing else should spell `fs::write` for a workspace
/// path.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<WriteOutcome> {
    let parent = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => return std::fs::write(path, bytes).map(|_| WriteOutcome::Direct),
    };
    std::fs::create_dir_all(parent)?;
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("'{}' has no usable file name", path.display()),
            )
        })?;
    let tmp = parent.join(format!("{file_name}.{pid}.tmp", pid = std::process::id()));
    let write = || -> std::io::Result<()> {
        let mut file = std::fs::File::create(&tmp)?;
        std::io::Write::write_all(&mut file, bytes)?;
        std::io::Write::flush(&mut file)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&tmp, path)
    };
    match write() {
        Ok(()) => Ok(WriteOutcome::Atomic),
        Err(first) => {
            let _ = std::fs::remove_file(&tmp);
            // The target is in the way (held open on Windows) — move it
            // aside and retry once; the old bytes stay reachable until the
            // rename succeeds.
            let aside = parent.join(format!("{file_name}.{pid}.old", pid = std::process::id()));
            match std::fs::rename(path, &aside).and_then(|_| write()) {
                Ok(()) => {
                    let _ = std::fs::remove_file(&aside);
                    Ok(WriteOutcome::Direct)
                }
                Err(_) => {
                    let _ = std::fs::remove_file(&tmp);
                    let _ = std::fs::rename(&aside, path);
                    std::fs::write(path, bytes)
                        .map(|_| WriteOutcome::Direct)
                        .map_err(|_| first)
                }
            }
        }
    }
}

/// How a [`write_atomic`] call landed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteOutcome {
    /// Temp file + rename: no reader could observe a partial file.
    Atomic,
    /// The target could not be swapped (held open), so it was rewritten in
    /// place — correct, but a concurrent reader may have seen a partial file.
    Direct,
}

/// Name of the hidden workspace state directory.
pub const DATA_DIR: &str = ".data";

/// Hidden workspace state root (`<workspace>/.data`).
pub fn data_root(workspace_dir: &Path) -> PathBuf {
    workspace_dir.join(DATA_DIR)
}

/// Workspace SQLite database (`<workspace>/.data/chat.db`).
pub fn db_path(workspace_dir: &Path) -> PathBuf {
    data_root(workspace_dir).join("chat.db")
}

/// Workspace memory store root (`<workspace>/.data/memory`).
pub fn memory_root(workspace_dir: &Path) -> PathBuf {
    data_root(workspace_dir).join("memory")
}

/// Workspace todo list root (`<workspace>/.data/todos`).
pub fn todos_root(workspace_dir: &Path) -> PathBuf {
    data_root(workspace_dir).join("todos")
}

/// Workspace plan files root (`<workspace>/.data/plans`).
///
/// One Markdown file per conversation in plan mode (`<session_id>.md`, see
/// `crate::plan`): session state like the todos, so it is not part of the
/// workspace backup.
pub fn plans_root(workspace_dir: &Path) -> PathBuf {
    data_root(workspace_dir).join("plans")
}

/// Workspace research report files root (`<workspace>/.data/research`).
///
/// One Markdown report per conversation in research mode
/// (`<session_id>.md`, see `crate::research`): session state like the plan,
/// so it is not part of the workspace backup.
pub fn research_root(workspace_dir: &Path) -> PathBuf {
    data_root(workspace_dir).join("research")
}

/// Workspace skills root (`<workspace>/.data/skills`).
pub fn skills_root(workspace_dir: &Path) -> PathBuf {
    data_root(workspace_dir).join("skills")
}

/// Workspace self-evolution pipeline state (`<workspace>/.data/evolution`).
///
/// Not the evolution *memory* (`memory/evolution` — the ranked facts): this is
/// what the pipeline that maintains it leaves behind — one structured turn
/// trace per turn under `trace/`, and the maintenance passes' own log. Kept
/// beside the memory rather than inside it so no scan, consolidation plan or
/// backup of the memory store ever reads a trace as a fact.
pub fn evolution_state_root(workspace_dir: &Path) -> PathBuf {
    data_root(workspace_dir).join("evolution")
}

/// Workspace script library root (`<workspace>/.data/scripts`).
///
/// `run_shell` prepends this directory to every child's `PATH`, so a `.ps1` /
/// `.cmd` script answers to its bare name; anything else is called through its
/// interpreter. Metadata is read from the script header; see `tools::scripts`.
pub fn scripts_root(workspace_dir: &Path) -> PathBuf {
    data_root(workspace_dir).join("scripts")
}

/// The workspace scratch root (`<workspace>/.data/tmp`).
///
/// Three writers share it: a PDF mention caches its Markdown under `pdf/`
/// (`pdf_mentions`), a file pasted or dropped into the composer lands as
/// `<name>` and is addressed as `@@<name>` (`workspace_files`), and the
/// sub-agent exchange batches live under `agents/` ([`exchange_root`]). Each
/// owns its own lifetime: a composer paste is a plain file in this folder and
/// expires after 24 h (swept on the way into the next paste), the PDF cache
/// drops entries older than a week when the next conversion is written, and an
/// exchange batch sits in a sub-directory, so the 24 h file sweep never touches
/// it.
pub fn tmp_root(workspace_dir: &Path) -> PathBuf {
    data_root(workspace_dir).join("tmp")
}

/// Root of the sub-agent exchange areas (`<workspace>/.data/tmp/agents`).
///
/// One sub-directory per chat session ([`session_exchange_root`]), and one
/// batch directory per mission / direct `call_subagent` call inside it. The
/// area is a handoff between sub-agents, not user output: it lives in the
/// scratch tree (a backup archive leaves it out), but inside a sub-directory,
/// so the composer paste sweep never prunes it. A session's directory is
/// deleted together with the session; the rest stays until the user removes it.
pub fn exchange_root(workspace_dir: &Path) -> PathBuf {
    tmp_root(workspace_dir).join("agents")
}

/// The user's personality definition (`<workspace>/.data/soul.md`).
///
/// A file, not a config field, for two reasons: it is long-form Markdown the
/// user edits in the prompt editor (two columns, preview), and it belongs to
/// the *workspace* — switching workspaces switches the character together with
/// the memory and the skills. `build_prompt_bundle` reads it on every turn and
/// appends it after the voice block; the bytes are stable until the file is
/// edited, so the provider prefix cache is unaffected.
pub fn soul_path(workspace_dir: &Path) -> PathBuf {
    data_root(workspace_dir).join("soul.md")
}

/// Read the personality file. Missing, unreadable or non-UTF-8 content is the
/// empty string — "no personality set" is a normal state, not an error worth
/// failing a turn over.
pub fn read_soul(workspace_dir: &Path) -> String {
    std::fs::read_to_string(soul_path(workspace_dir)).unwrap_or_default()
}

/// Write the personality file. Blank content deletes it instead of leaving an
/// empty file behind: an empty block and no block must stay the same state.
pub fn write_soul(workspace_dir: &Path, content: &str) -> Result<(), String> {
    let path = soul_path(workspace_dir);
    if content.trim().is_empty() {
        return match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(format!("failed to remove '{}': {err}", path.display())),
        };
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
    }
    write_atomic(&path, content.as_bytes())
        .map(|_| ())
        .map_err(|e| format!("failed to write '{}': {e}", path.display()))
}

/// Validate a session id that is about to become a directory name.
///
/// Both `<workspace>/.data/tmp/agents/<session-id>/` and
/// `<workspace>/.data/todos/<session-id>/` use the id as a path component, so
/// a value that could navigate (separator, `..`, empty) is refused instead of
/// sanitized. Chat sessions use UUIDs, so a valid id always passes.
pub fn validate_session_id(session_id: &str) -> Result<&str, String> {
    let trimmed = session_id.trim();
    let valid = !trimmed.is_empty()
        && trimmed.len() <= 128
        && trimmed != "."
        && trimmed != ".."
        && trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if !valid {
        return Err(format!(
            "invalid session id for a workspace directory: '{session_id}'"
        ));
    }
    Ok(trimmed)
}

/// Exchange area of one chat session
/// (`<workspace>/.data/tmp/agents/<session-id>`).
///
/// The session id becomes a path component, so it is validated instead of
/// sanitized (see [`validate_session_id`]).
pub fn session_exchange_root(workspace_dir: &Path, session_id: &str) -> Result<PathBuf, String> {
    Ok(exchange_root(workspace_dir).join(validate_session_id(session_id)?))
}

/// Root of the plan-mode analysis scripts (`<workspace>/.data/tmp/plan`).
///
/// One sub-directory per chat session ([`session_plan_scripts_root`]) — the
/// one place plan mode lets `file_actions write` and a scratch `run_shell`
/// call touch. Scratch, not user output: it sits inside `.data/tmp` (outside
/// the workspace backup) and goes with the conversation on delete.
pub fn plan_scripts_root(workspace_dir: &Path) -> PathBuf {
    tmp_root(workspace_dir).join("plan")
}

/// Plan-mode analysis scripts of one chat session
/// (`<workspace>/.data/tmp/plan/<session-id>`).
///
/// The session id becomes a path component, so it is validated instead of
/// sanitized (see [`validate_session_id`]).
pub fn session_plan_scripts_root(
    workspace_dir: &Path,
    session_id: &str,
) -> Result<PathBuf, String> {
    Ok(plan_scripts_root(workspace_dir).join(validate_session_id(session_id)?))
}

/// Todo list directory of one chat session
/// (`<workspace>/.data/todos/<session-id>`).
///
/// The lists are workspace state owned by the conversation that wrote them, so
/// deleting the conversation removes this directory too.
pub fn session_todos_root(workspace_dir: &Path, session_id: &str) -> Result<PathBuf, String> {
    Ok(todos_root(workspace_dir).join(validate_session_id(session_id)?))
}

/// Root of the self-built MCP servers (`<workspace>/.data/mcp`).
///
/// One directory per server (`<slug>/server.py`), written by the `mcp_self`
/// tool in self-evolution mode. The registry entry in the app-data
/// `mcp_servers.json` points at the script with a workspace-relative path, so
/// the assets travel with the workspace (and with a backup archive) while the
/// stdio child keeps starting in the workspace root.
pub fn mcp_root(workspace_dir: &Path) -> PathBuf {
    data_root(workspace_dir).join("mcp")
}

/// Workspace side of the MCP roster (`<workspace>/.data/mcp.conf`, YAML).
///
/// The assistant's self-evolution mode keeps the servers it built here, next
/// to their scripts, and never writes the app-data `mcp_servers.json`. The two
/// files are merged into the effective roster (`mcp::load_effective_servers`),
/// so a self-built server still moves with the workspace (and with a backup
/// archive) while the panel-owned entries stay application-wide.
pub fn mcp_conf_path(workspace_dir: &Path) -> PathBuf {
    data_root(workspace_dir).join("mcp.conf")
}

/// Workspace skill status file (`<workspace>/.data/skills.status`).
pub fn skills_status_path(workspace_dir: &Path) -> PathBuf {
    data_root(workspace_dir).join("skills.status")
}

/// Pending `timer_set` entries (`<workspace>/.data/timers.json`).
///
/// A timer re-injects a message into a chat session, and sessions live in this
/// workspace's database — so the mirror belongs here, not in the app data
/// directory (where every workspace shared one file and a timer could resume a
/// session id that does not exist in the workspace that happened to be open).
pub fn timers_path(workspace_dir: &Path) -> PathBuf {
    data_root(workspace_dir).join("timers.json")
}

/// Create the workspace state directory and mark it hidden.
///
/// Called at startup and whenever the active workspace changes. Individual
/// sub-directories (`memory`, `todos`, `skills`) are still created on demand
/// by the feature that owns them, except `memory`, which the memory tool and
/// the automatic conclusion recorder create before writing, and `scripts` /
/// `tmp`, which are created here so the script library and the composer scratch
/// area exist from the first launch.
pub fn ensure_data_layout(workspace_dir: &Path) -> std::io::Result<()> {
    let root = data_root(workspace_dir);
    std::fs::create_dir_all(&root)?;
    std::fs::create_dir_all(scripts_root(workspace_dir))?;
    std::fs::create_dir_all(tmp_root(workspace_dir))?;
    std::fs::create_dir_all(plans_root(workspace_dir))?;
    std::fs::create_dir_all(research_root(workspace_dir))?;
    mark_hidden(&root);
    Ok(())
}

/// Whether `dir` can be opened as the workspace right now.
///
/// Deliberately stricter than [`prepare_workspace`]: nothing is created, so a
/// workspace whose drive was unplugged or whose folder was moved is reported
/// instead of being rebuilt as an empty workspace in its place. The `.data`
/// layout is probed too, because on a read-only volume that is the first thing
/// to fail and the failure would otherwise abort the startup.
pub fn check_startup_workspace(dir: &Path) -> Result<(), String> {
    if dir.as_os_str().is_empty() {
        return Err("the path is empty".to_string());
    }
    match std::fs::metadata(dir) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => return Err(format!("'{}' is not a directory", dir.display())),
        Err(err) => return Err(describe_missing(dir, &err)),
    }
    ensure_data_layout(dir).map_err(|err| {
        format!(
            "the data directory '{}' cannot be written: {err}",
            data_root(dir).display()
        )
    })
}

/// Make `dir` usable as a workspace, creating it when it is not there.
///
/// This is the explicit choice path (`set_workspace_dir`): the user picked that
/// folder, so an absent directory is created instead of rejected. Startup never
/// uses it; it goes through [`check_startup_workspace`] so a vanished workspace
/// falls back to the default one.
pub fn prepare_workspace(dir: &Path) -> Result<(), String> {
    if dir.as_os_str().is_empty() {
        return Err("the path is empty".to_string());
    }
    match std::fs::metadata(dir) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => return Err(format!("'{}' is not a directory", dir.display())),
        Err(_) => std::fs::create_dir_all(dir)
            .map_err(|err| format!("'{}' cannot be created ({err})", dir.display()))?,
    }
    ensure_data_layout(dir).map_err(|err| {
        format!(
            "the data directory '{}' cannot be written: {err}",
            data_root(dir).display()
        )
    })
}

/// Why a workspace path is not there, in terms of what the user has to fix.
///
/// A gap in the middle of the path means the volume is gone (`E:\gone\ws` with
/// `E:` unplugged), a gap at the end means only the folder is missing.
fn describe_missing(dir: &Path, err: &std::io::Error) -> String {
    let nearest = dir
        .ancestors()
        .skip(1)
        .find(|ancestor| !ancestor.as_os_str().is_empty() && ancestor.exists());
    // A relative path is never a volume problem.
    if nearest.is_none() && !dir.is_relative() {
        return format!(
            "the volume holding '{}' is not available ({err})",
            dir.display()
        );
    }
    format!("'{}' does not exist ({err})", dir.display())
}

/// Platform path comparison (`platform::same_path`).
fn same_path(a: &Path, b: &Path) -> bool {
    crate::platform::same_path(a, b)
}

/// The workspace a window opens at startup.
pub struct StartupWorkspace {
    /// The directory to open: the configured one, or the default one.
    pub path: PathBuf,
    /// `Some(reason)` when the configured workspace was unusable and `path` is
    /// the default workspace, for `app.log`.
    pub fallback: Option<String>,
}

/// Pick the workspace a window opens: the configured one when it is still
/// there, the default one otherwise.
///
/// The configuration keeps the configured path either way — a drive that is
/// only temporarily gone comes back, and the next start returns to it — so this
/// decides what this start opens and never rewrites the choice.
pub fn resolve_startup_workspace(configured: Option<&Path>, default: PathBuf) -> StartupWorkspace {
    let mut fallback: Option<String> = None;
    // Configuring the default workspace explicitly is not a fallback: the same
    // directory opens either way, and it may legitimately not exist yet.
    let candidate = configured
        .filter(|dir| !dir.as_os_str().is_empty())
        .filter(|dir| !same_path(dir, &default));
    if let Some(dir) = candidate {
        match check_startup_workspace(dir) {
            Ok(()) => {
                return StartupWorkspace {
                    path: dir.to_path_buf(),
                    fallback: None,
                }
            }
            Err(reason) => {
                fallback = Some(format!(
                    "workspace '{}' is unavailable: {reason}",
                    dir.display()
                ));
            }
        }
    }
    // The default workspace is ours to create (first launch, or the fallback
    // above). A failure is only reported: opening the database then fails the
    // same way it did before this fallback existed.
    if let Err(err) = prepare_workspace(&default) {
        let note = format!(
            "the default workspace '{}' could not be prepared: {err}",
            default.display()
        );
        fallback = Some(match fallback {
            Some(reason) => format!("{reason}; {note}"),
            None => note,
        });
    }
    StartupWorkspace {
        path: default,
        fallback,
    }
}

/// Resolve one session's `#` sub-workspace — the folder inside the workspace
/// that confines that conversation's file tools.
///
/// `relative` is the token the composer inserted (`#project`, `#workspace/app`):
/// `/`- or `\`-separated and workspace-relative. Only plain components are
/// accepted, so an absolute path, a `..` climb, a `.` segment and the
/// application's own `.data` state are refused outright — a sub-workspace is a
/// place inside the workspace, never a way out of it (nor a way into the
/// state directory that belongs to the workspace as a whole).
///
/// The folder need not exist yet: `create` decides whether it is made (the
/// composer's "new folder" row creates it, a restored session just resolves
/// it). `.data` is deliberately never part of a sub-workspace: the workspace
/// keeps one shared `.data` (skills, memory, todos, the database), and a
/// conversation pinned to a sub-workspace reads the very same one.
pub fn normalize_sub_workspace(relative: &str) -> Result<String, String> {
    // A trailing separator is harmless (`#project/`); a leading one is not — it
    // would turn an absolute path into a relative one.
    let trimmed = relative.trim().replace('\\', "/");
    let trimmed = trimmed.trim_end_matches('/');
    if trimmed.is_empty() {
        return Err("a sub-workspace needs a folder name".to_string());
    }
    let rel = Path::new(trimmed);
    if !rel
        .components()
        .all(|component| matches!(component, std::path::Component::Normal(_)))
    {
        return Err(format!(
            "sub-workspace '{relative}' must be a plain relative folder inside the workspace"
        ));
    }
    if rel
        .components()
        .next()
        .map(|component| component.as_os_str() == DATA_DIR)
        .unwrap_or(false)
    {
        return Err(format!(
            "sub-workspace '{relative}' cannot be the application's {DATA_DIR} directory"
        ));
    }
    // The `/`-joined spelling is the one stored in `session_meta.sub_workspace`
    // and the one a `@` mention carries.
    Ok(rel
        .components()
        .map(|component| component.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/"))
}

pub fn resolve_sub_workspace(
    workspace_dir: &Path,
    relative: &str,
    create: bool,
) -> Result<PathBuf, String> {
    let normalized = normalize_sub_workspace(relative)?;
    if create {
        std::fs::create_dir_all(workspace_dir.join(&normalized))
            .map_err(|e| format!("could not create the folder '{relative}': {e}"))?;
    }
    crate::tools::resolve_safe_path(workspace_dir, &normalized)
        .map_err(|e| format!("sub-workspace '{relative}': {e}"))
}

/// The sandbox root of one conversation's file tools.
///
/// `None` when the session is not pinned to a sub-workspace (the column is
/// empty, or the stored folder no longer resolves) — the whole workspace is
/// then the root, which is the behaviour every conversation had before `#`
/// existed.
pub fn session_sandbox(
    workspace_dir: &Path,
    db: &rusqlite::Connection,
    session_id: &str,
) -> Option<PathBuf> {
    let relative = crate::db::get_sub_workspace(db, session_id)?;
    resolve_sub_workspace(workspace_dir, &relative, false).ok()
}

/// Hide the workspace state directory (`platform::mark_hidden`).
fn mark_hidden(path: &Path) {
    crate::platform::mark_hidden(path);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_paths_live_under_the_hidden_data_dir() {
        let workspace = Path::new("/workspace");
        let data = workspace.join(".data");
        assert_eq!(data_root(workspace), data);
        assert_eq!(db_path(workspace), data.join("chat.db"));
        assert_eq!(memory_root(workspace), data.join("memory"));
        assert_eq!(todos_root(workspace), data.join("todos"));
        assert_eq!(skills_root(workspace), data.join("skills"));
        assert_eq!(scripts_root(workspace), data.join("scripts"));
        assert_eq!(tmp_root(workspace), data.join("tmp"));
        assert_eq!(exchange_root(workspace), data.join("tmp").join("agents"));
        assert_eq!(mcp_root(workspace), data.join("mcp"));
        assert_eq!(skills_status_path(workspace), data.join("skills.status"));
        assert_eq!(timers_path(workspace), data.join("timers.json"));
        assert_eq!(soul_path(workspace), data.join("soul.md"));
    }

    /// The personality file has three states and they must stay distinct:
    /// never written, written, and cleared again (cleared = deleted, so a
    /// later turn cannot find an empty file and render an empty block).
    #[test]
    fn the_soul_file_round_trips_and_blanking_deletes_it() {
        let root = std::env::temp_dir().join(format!(
            "ai-chat-soul-{}",
            std::process::id() as u64 * 31 + 7
        ));
        let _ = std::fs::remove_dir_all(&root);
        let workspace = root.join("ws");

        // Nothing written yet.
        assert_eq!(read_soul(&workspace), "");
        assert!(!soul_path(&workspace).is_file());

        write_soul(&workspace, "你是林小满。").unwrap();
        assert!(soul_path(&workspace).is_file());
        assert_eq!(read_soul(&workspace), "你是林小满。");

        // Blank content removes the file instead of leaving it empty.
        write_soul(&workspace, "   \n ").unwrap();
        assert!(!soul_path(&workspace).is_file());
        // and removing an absent file is not an error
        write_soul(&workspace, "").unwrap();

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn there_is_exactly_one_skills_root_per_workspace() {
        let workspace = Path::new("/workspace");
        // The one and only skills directory: `<workspace>/.data/skills`.
        assert_eq!(
            skills_root(workspace),
            workspace.join(".data").join("skills")
        );
        // It is not mirrored anywhere else in the workspace layout.
        assert_ne!(skills_root(workspace), memory_root(workspace));
        assert_ne!(skills_root(workspace), todos_root(workspace));
        // The skill status file lives next to it, not inside it.
        assert_eq!(
            skills_status_path(workspace),
            workspace.join(".data").join("skills.status")
        );
    }

    /// A private scratch root per test; removed again by the test itself.
    fn scratch(tag: &str) -> PathBuf {
        let base = std::env::temp_dir().join(format!(
            "rabbit-workspace-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        base
    }

    #[test]
    fn an_existing_configured_workspace_is_opened_as_is() {
        let root = scratch("existing");
        let configured = root.join("mine");
        std::fs::create_dir_all(&configured).unwrap();
        let resolved = resolve_startup_workspace(Some(&configured), root.join("default"));
        assert_eq!(resolved.path, configured);
        assert!(resolved.fallback.is_none());
        // The database can be opened right after: the layout is there.
        assert!(data_root(&configured).is_dir());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_vanished_configured_workspace_falls_back_without_recreating_it() {
        let root = scratch("vanished");
        std::fs::create_dir_all(&root).unwrap();
        let gone = root.join("gone");
        let default = root.join("default");
        let resolved = resolve_startup_workspace(Some(&gone), default.clone());
        assert_eq!(resolved.path, default);
        assert!(resolved.fallback.unwrap().contains("does not exist"));
        // The rule: a workspace that is not there is not rebuilt in its place.
        assert!(!gone.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_file_at_the_configured_path_falls_back() {
        let root = scratch("file");
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("notes.txt");
        std::fs::write(&file, "x").unwrap();
        let default = root.join("default");
        let resolved = resolve_startup_workspace(Some(&file), default.clone());
        assert_eq!(resolved.path, default);
        assert!(resolved.fallback.unwrap().contains("not a directory"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn session_exchange_root_validates_the_path_component() {
        let workspace = Path::new("/workspace");
        let session = "6f1c2a9e-0b7d-4c4e-8f1a-3d2b1c0d9e8f";
        assert_eq!(
            session_exchange_root(workspace, session).unwrap(),
            workspace
                .join(".data")
                .join("tmp")
                .join("agents")
                .join(session)
        );
        assert_eq!(
            session_todos_root(workspace, session).unwrap(),
            workspace.join(".data").join("todos").join(session)
        );
        for bad in ["", "  ", ".", "..", "../escape", "a/b", "a\\b"] {
            assert!(
                session_exchange_root(workspace, bad).is_err(),
                "'{bad}' must be refused"
            );
        }
    }

    #[test]
    fn no_configured_workspace_prepares_the_default_one_without_a_fallback() {
        let root = scratch("default");
        let default = root.join("workspace");
        let resolved = resolve_startup_workspace(None, default.clone());
        assert_eq!(resolved.path, default);
        assert!(resolved.fallback.is_none());
        assert!(data_root(&default).is_dir());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_default_workspace_is_not_a_fallback_even_when_missing() {
        let root = scratch("same");
        let default = root.join("workspace");
        let resolved = resolve_startup_workspace(Some(&default), default.clone());
        assert_eq!(resolved.path, default);
        assert!(resolved.fallback.is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_explicit_choice_is_created_but_a_blocked_one_is_an_error() {
        let root = scratch("prepare");
        let picked = root.join("picked");
        prepare_workspace(&picked).unwrap();
        assert!(data_root(&picked).is_dir());
        let blocked = root.join("notes.txt");
        std::fs::write(&blocked, "x").unwrap();
        assert!(prepare_workspace(&blocked).is_err());
        assert!(prepare_workspace(&blocked.join("child")).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The atomic write replaces an existing file, creates the parent when
    /// missing, leaves no temp file behind, and the old bytes are gone only
    /// after the new ones are complete.
    #[test]
    fn write_atomic_replaces_creates_and_leaves_no_temp_file() {
        let root = scratch("atomic");
        let file = root.join("nested").join("file.txt");
        assert_eq!(write_atomic(&file, b"first").unwrap(), WriteOutcome::Atomic);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "first");
        assert_eq!(write_atomic(&file, b"second").unwrap(), WriteOutcome::Atomic);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "second");
        let leftovers: Vec<_> = std::fs::read_dir(file.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name != "file.txt")
            .collect();
        assert!(leftovers.is_empty(), "temp files left behind: {leftovers:?}");
        // Empty content is a legitimate write, not a delete.
        assert_eq!(write_atomic(&file, b"").unwrap(), WriteOutcome::Atomic);
        assert_eq!(std::fs::metadata(&file).unwrap().len(), 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A `#` sub-workspace is a plain folder inside the workspace: nested names
    /// resolve, the folder is created on demand, and anything that could step
    /// outside (or into the app's shared `.data`) is refused.
    #[test]
    fn resolve_sub_workspace_stays_inside_the_workspace() {
        let root = scratch("sub-workspace");
        let workspace = root.join("ws");
        std::fs::create_dir_all(&workspace).unwrap();

        // A nested name resolves and is created when asked for.
        let nested = resolve_sub_workspace(&workspace, "workspace/project", true).unwrap();
        assert!(nested.is_dir(), "create=true must make the folder");
        assert!(nested.starts_with(std::fs::canonicalize(&workspace).unwrap()));

        // Without `create` the folder is only resolved.
        let resolved = resolve_sub_workspace(&workspace, "later/on", false).unwrap();
        assert!(!resolved.exists());

        // A backslash spelling and surrounding slashes are the same folder.
        let spelled = resolve_sub_workspace(&workspace, "workspace\\project/", false).unwrap();
        assert_eq!(spelled, nested);

        // Absolute paths, `..` and `.` segments are not sub-workspaces.
        for bad in [
            "",
            "   ",
            ".",
            "..",
            "../elsewhere",
            "workspace/../..",
            "/abs/path",
            "//server/share",
            ".data",
            ".data/skills",
        ] {
            assert!(
                resolve_sub_workspace(&workspace, bad, false).is_err(),
                "'{bad}' must not resolve as a sub-workspace"
            );
        }

        let _ = std::fs::remove_dir_all(&root);
    }
}
