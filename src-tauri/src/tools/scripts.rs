//! Workspace script library: `<workspace>/.data/scripts`.
//!
//! A script is a plain file (`*.ps1`, `*.sh`, `*.py`, `*.js`, …). The directory
//! is prepended to the `PATH` of every `run_shell` child, so a script the shell
//! can start on its own (`.ps1` / `.cmd` / `.exe`) is callable by bare name;
//! anything else is called through its interpreter
//! (`python ./.data/scripts/x.py`).
//!
//! Human/model-facing metadata lives in the script header as comment lines:
//!
//! ```text
//! # @description: Build the frontend and check the bundle
//! # @usage: build-frontend --release
//! ```
//!
//! `//`, `REM` and `::` are accepted as comment prefixes too, so the same
//! convention works for JavaScript, batch and PowerShell files.
//!
//! The library is a plain directory plus a listing: no index, no use counts,
//! no per-script approval — a script runs under the same risk assessment and
//! confirmation as any other `run_shell` script.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use crate::workspace;

/// Files above this size are not executed (and their header is not parsed).
pub(crate) const SCRIPT_MAX_BYTES: u64 = 512 * 1024;

/// Only the first lines of a script are scanned for `@description` / `@usage`.
const HEADER_LINES: usize = 40;
const HEADER_BYTES: u64 = 64 * 1024;

/// Cap for the compact script block injected into the system prompt.
const PROMPT_MAX_SCRIPTS: usize = 12;
const PROMPT_MAX_CHARS: usize = 1_800;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Interpreter {
    PowerShell,
    Bash,
    Python,
    Node,
    Cmd,
}

/// One script file discovered in the library.
#[derive(Debug, Clone)]
pub(crate) struct ScriptEntry {
    /// File name including the extension (`build-frontend.ps1`).
    pub file_name: String,
    /// Command name (`build-frontend`).
    pub name: String,
    pub description: Option<String>,
}

/// Directory of the active workspace's script library.
pub(crate) fn root(workspace_dir: &Path) -> PathBuf {
    workspace::scripts_root(workspace_dir)
}

/// Create the library directory if needed.
pub(crate) fn ensure_dir(workspace_dir: &Path) -> Result<PathBuf, String> {
    let root = root(workspace_dir);
    fs::create_dir_all(&root)
        .map_err(|e| format!("Failed to create '{}': {e}", root.display()))?;
    Ok(root)
}

fn extension_of(path: &Path) -> Option<String> {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_lowercase())
}

fn interpreter_for_ext(ext: &str) -> Option<Interpreter> {
    match ext {
        "ps1" => Some(Interpreter::PowerShell),
        "sh" | "bash" => Some(Interpreter::Bash),
        "py" => Some(Interpreter::Python),
        "js" | "mjs" | "cjs" => Some(Interpreter::Node),
        "cmd" | "bat" => Some(Interpreter::Cmd),
        _ => None,
    }
}

/// Extensions tried when a script is called without its extension.
///
/// Shell scripts come first on both platforms ("shell preferred"): PowerShell
/// is the Windows shell, `sh`/`bash` are the Unix shells. Python and Node are
/// next; batch files are last because they are the least portable.

/// Strip a comment marker, returning the text after it.
fn strip_comment_prefix(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    if let Some(rest) = trimmed.strip_prefix('#') {
        return Some(rest);
    }
    if let Some(rest) = trimmed.strip_prefix("//") {
        return Some(rest);
    }
    if let Some(rest) = trimmed.strip_prefix("::") {
        return Some(rest);
    }
    // `REM` / `rem` followed by whitespace or end of line.
    if let Some(prefix) = trimmed.get(..3) {
        if prefix.eq_ignore_ascii_case("rem") {
            let rest = &trimmed[3..];
            if rest.is_empty() || rest.starts_with(char::is_whitespace) {
                return Some(rest);
            }
        }
    }
    None
}

fn strip_meta_key<'a>(comment: &'a str, key: &str) -> Option<&'a str> {
    let lower = comment.to_ascii_lowercase();
    if lower.starts_with(key) {
        let value = comment[key.len()..].trim();
        if value.is_empty() {
            None
        } else {
            Some(value)
        }
    } else {
        None
    }
}

/// Read `@description` / `@usage` from the first comment lines of a script.
///
/// When no `@description` is present, the first ordinary comment line is used
/// as the description. This keeps hand-written scripts useful without forcing
/// the metadata header on every file.
pub(crate) fn parse_metadata(content: &str) -> (Option<String>, Option<String>) {
    let mut description: Option<String> = None;
    let mut usage: Option<String> = None;
    let mut first_comment: Option<String> = None;

    for line in content.lines().take(HEADER_LINES) {
        let Some(comment) = strip_comment_prefix(line) else {
            continue;
        };
        let comment = comment.trim();
        if comment.is_empty() {
            continue;
        }
        // A shebang is a comment after the `#` is stripped, but it is not a
        // description.
        if comment.starts_with('!') {
            continue;
        }
        if description.is_none() {
            if let Some(value) = strip_meta_key(comment, "@description:") {
                description = Some(value.to_string());
                continue;
            }
        }
        if usage.is_none() {
            if let Some(value) = strip_meta_key(comment, "@usage:") {
                usage = Some(value.to_string());
                continue;
            }
        }
        if first_comment.is_none() && !comment.starts_with('@') {
            first_comment = Some(comment.to_string());
        }
    }

    if description.is_none() {
        description = first_comment;
    }
    (description, usage)
}

fn read_header(path: &Path) -> Result<String, String> {
    let file = File::open(path).map_err(|e| format!("cannot read '{}': {e}", path.display()))?;
    let mut reader = BufReader::new(file.take(HEADER_BYTES));
    let mut out = String::new();
    let mut line = String::new();
    for _ in 0..HEADER_LINES {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => out.push_str(&line),
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(out)
}

/// List every runnable script, sorted by command name.
pub(crate) fn list(workspace_dir: &Path) -> Vec<ScriptEntry> {
    let Ok(root) = ensure_dir(workspace_dir) else {
        return Vec::new();
    };
    let Ok(read_dir) = fs::read_dir(&root) else {
        return Vec::new();
    };

    let mut entries = Vec::new();
    for item in read_dir.flatten() {
        let path = item.path();
        let file_name = item.file_name().to_string_lossy().into_owned();
        // Hidden/app-managed entries (`.index.json`, temp files, backups).
        if file_name.starts_with('.') || file_name.contains(".bak.") {
            continue;
        }
        let Some(ext) = extension_of(&path) else {
            continue;
        };
        if interpreter_for_ext(&ext).is_none() {
            continue;
        }
        let Ok(metadata) = item.metadata() else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }

        // The header only describes the script. A file above the inspection
        // limit (or with an unreadable header) still runs — it just lists
        // without a description.
        let description = if metadata.len() > SCRIPT_MAX_BYTES {
            None
        } else {
            read_header(&path)
                .ok()
                .and_then(|header| parse_metadata(&header).0)
        };

        entries.push(ScriptEntry {
            name: path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or(&file_name)
                .to_string(),
            file_name,
            description,
        });
    }

    entries.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
            .then_with(|| a.file_name.cmp(&b.file_name))
    });
    entries
}

/// Process-global count of successful `run_shell` script bodies per workspace.
///
/// A command that succeeds twice is worth turning into a library script; the
/// hint is appended at that moment instead of living in the prompt.
fn command_hits() -> &'static Mutex<HashMap<(String, String), u32>> {
    static HITS: OnceLock<Mutex<HashMap<(String, String), u32>>> = OnceLock::new();
    HITS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Record one successful run of `command` in `workspace_dir`, returning the new
/// count. Bounded: the map is cleared past a few hundred distinct commands.
pub(crate) fn note_successful_command(workspace_dir: &Path, command: &str) -> u32 {
    let key = (
        workspace_dir.to_string_lossy().to_string(),
        command.trim().to_string(),
    );
    let mut hits = crate::util::lock_recover(&command_hits());
    if hits.len() > 512 {
        hits.clear();
    }
    let count = hits.entry(key).or_insert(0);
    *count = count.saturating_add(1);
    *count
}

/// Compact block for the system prompt. Includes the self-evolution save
/// policy when the mode is on, plus the current library listing when non-empty.
pub(crate) fn prompt_block(workspace_dir: &Path, self_evolution: bool) -> String {
    let entries = list(workspace_dir);
    let mut out = String::new();

    if self_evolution {
        out.push_str(
            "SCRIPT LIBRARY: `./.data/scripts` is on the `PATH` of every `run_shell` child (the \
             tool description lists the rest of that environment). Save a procedure you had to write \
             twice as a library script with an `@description:` / `@usage:` header instead of \
             rewriting it.",
        );
    }

    if !entries.is_empty() {
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(
            "AVAILABLE SCRIPTS (`./.data/scripts`, callable as `& ./.data/scripts/<file>`):\n",
        );
        let mut shown = 0;
        for entry in &entries {
            let description = entry
                .description
                .as_deref()
                .unwrap_or("(no description)");
            let line = format!("- {} — {}\n", entry.name, description);
            if shown >= PROMPT_MAX_SCRIPTS
                || out.chars().count() + line.chars().count() > PROMPT_MAX_CHARS
            {
                break;
            }
            out.push_str(&line);
            shown += 1;
        }
        if shown < entries.len() {
            out.push_str(&format!(
                "- … and {} more\n",
                entries.len() - shown
            ));
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn temp_workspace(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "rabbit-chat-studio-scripts-{label}-{}",
            Uuid::new_v4()
        ));
        fs::create_dir_all(workspace::scripts_root(&dir)).unwrap();
        dir
    }

    #[test]
    fn metadata_uses_hash_comments_and_falls_back_to_the_first_comment() {
        let (description, usage) = parse_metadata(
            "#!/usr/bin/env bash\n\
             # Build the frontend and verify the bundle\n\
             # @description: Build the frontend\n\
             # @usage: build-frontend --release\n",
        );
        assert_eq!(description.as_deref(), Some("Build the frontend"));
        assert_eq!(usage.as_deref(), Some("build-frontend --release"));

        let (description, usage) = parse_metadata("// do the thing\n// @usage: thing\n");
        assert_eq!(description.as_deref(), Some("do the thing"));
        assert_eq!(usage.as_deref(), Some("thing"));
    }

    #[test]
    fn metadata_accepts_rem_and_double_colon_comments() {
        let (description, usage) =
            parse_metadata("REM @description: Batch job\r\n:: @usage: job.cmd all\r\n");
        assert_eq!(description.as_deref(), Some("Batch job"));
        assert_eq!(usage.as_deref(), Some("job.cmd all"));
    }

    #[test]
    fn metadata_is_case_insensitive_for_keys() {
        let (description, usage) = parse_metadata(
            "# @DESCRIPTION: Upper case key\n# @Usage: upper --x\n",
        );
        assert_eq!(description.as_deref(), Some("Upper case key"));
        assert_eq!(usage.as_deref(), Some("upper --x"));
    }

    #[test]
    fn missing_metadata_yields_no_description_or_usage() {
        let (description, usage) = parse_metadata("print('hello')\n");
        assert!(description.is_none());
        assert!(usage.is_none());
    }

    #[test]
    fn list_skips_hidden_unsupported_and_backup_files() {
        let workspace = temp_workspace("list");
        let root = workspace::scripts_root(&workspace);
        fs::write(root.join("build.ps1"), "# @description: Build\n").unwrap();
        fs::write(root.join("deploy.sh"), "#!/bin/sh\necho hi\n").unwrap();
        fs::write(root.join("run.txt"), "not a script\n").unwrap();
        fs::write(root.join(".index.json"), "{}").unwrap();
        fs::write(root.join("old.sh.bak.1"), "backup\n").unwrap();

        let names: Vec<String> = list(&workspace)
            .into_iter()
            .map(|entry| entry.file_name)
            .collect();
        assert_eq!(names, vec!["build.ps1".to_string(), "deploy.sh".to_string()]);
    }

    #[test]
    fn prompt_block_includes_policy_and_available_scripts() {
        let workspace = temp_workspace("prompt");
        let root = workspace::scripts_root(&workspace);
        fs::write(
            root.join("build.ps1"),
            "# @description: Build the app\n# @usage: build --release\n",
        )
        .unwrap();

        let block = prompt_block(&workspace, true);
        assert!(block.contains("SCRIPT LIBRARY"));
        // The "a command that succeeds twice is worth saving as a script" policy
        // is appended as a hint after the second success, not spelled out here.
        assert!(!block.contains("at least twice"));
        assert!(block.contains("AVAILABLE SCRIPTS"));
        assert!(block.contains("build — Build the app"));

        let empty = prompt_block(&temp_workspace("prompt-empty"), true);
        assert!(empty.contains("SCRIPT LIBRARY"));
        assert!(!empty.contains("AVAILABLE SCRIPTS"));
    }

    /// The environment fact has one owner: the `run_shell` description, which is
    /// built from the same `config.effective_tools()` list that gates this block, so
    /// it is always in the request when the block is. `self_evolution` gates the
    /// policy sentence here but NOT the description — a copy of the PATH claim would
    /// therefore be missing exactly when the mode is off.
    #[test]
    fn prompt_block_leaves_the_environment_fact_to_the_tool_description() {
        let block = prompt_block(&temp_workspace("prompt-env"), true);
        assert!(block.contains("tool description"), "{block}");
        assert!(block.contains("@usage:"), "{block}");
        for detail in ["VIRTUAL_ENV", "Python 3.13", "prepended to the PATH"] {
            assert!(
                !block.contains(detail),
                "{detail} belongs to the run_shell description: {block}"
            );
        }
        assert!(block.chars().count() < 400, "{block}");
    }
}
