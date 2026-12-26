//! Git facts about the workspace, for the titlebar's branch mark.
//!
//! `head` reads `<gitdir>/HEAD` directly — no `git` process, no console
//! window — so the mark is right even where Git is not installed, and it is
//! cheap enough to refresh on focus and at every turn boundary. Listing and
//! switching branches do run `git` (only it can read refs and rewrite the
//! working tree), without a console window (`crate::platform::no_window`) and
//! with terminal prompts disabled.
//!
//! The repository is the nearest ancestor of the workspace holding a `.git`
//! entry: a directory is the repository itself, a file is a worktree or
//! submodule pointer (`gitdir: <path>`, relative to the folder holding it).

use crate::platform::no_window;
use serde::Serialize;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// What `HEAD` points at in the workspace's repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct GitHead {
    /// The checked-out branch, or the abbreviated commit hash when `HEAD` is
    /// detached.
    pub(crate) name: String,
    /// `HEAD` names a commit rather than a branch (`git checkout <sha>`).
    pub(crate) detached: bool,
}

/// One local branch the titlebar's branch switcher offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct GitBranch {
    pub(crate) name: String,
    /// `HEAD` points at this branch.
    pub(crate) current: bool,
}

/// The branch (or detached commit) `workspace` has checked out. `None` when
/// the folder is not inside a git repository — the titlebar then draws no
/// branch mark at all.
pub(crate) fn head(workspace: &Path) -> Option<GitHead> {
    let text = std::fs::read_to_string(git_dir_for(workspace)?.join("HEAD")).ok()?;
    parse_head(&text)
}

/// Every local branch of the repository holding `workspace`, as `git` itself
/// orders them (by ref name). `git -C <workspace>` lets git resolve the
/// repository, so a workspace that is a subfolder of a repository works.
pub(crate) fn branches(workspace: &Path) -> Result<Vec<GitBranch>, String> {
    let out = git(
        workspace,
        &[
            "for-each-ref",
            "--format=%(HEAD)%09%(refname:short)",
            "refs/heads",
        ],
    )?;
    Ok(out
        .lines()
        .filter_map(|line| {
            let (marker, name) = line.split_once('\t')?;
            let name = name.trim_end_matches('\r');
            (!name.is_empty()).then(|| GitBranch {
                name: name.to_string(),
                current: marker.starts_with('*'),
            })
        })
        .collect())
}

/// Check out a local branch (`git switch`). A dirty working tree the switch
/// would overwrite is git's own refusal, returned verbatim for the dialog.
pub(crate) fn switch(workspace: &Path, branch: &str) -> Result<(), String> {
    if branch.is_empty() || branch.starts_with('-') {
        return Err(format!("'{}' is not a branch name.", branch));
    }
    git(workspace, &["switch", "--", branch]).map(|_| ())
}

/// The git directory holding `workspace`'s `HEAD`: the nearest ancestor with a
/// `.git` entry. An unreadable or malformed `.git` file ends the search with
/// `None` rather than walking past it into some unrelated outer repository.
fn git_dir_for(workspace: &Path) -> Option<PathBuf> {
    for dir in workspace.ancestors() {
        let dot_git = dir.join(".git");
        if dot_git.is_dir() {
            return Some(dot_git);
        }
        if dot_git.is_file() {
            let text = std::fs::read_to_string(&dot_git).ok()?;
            let pointer = text
                .lines()
                .next()?
                .trim()
                .strip_prefix("gitdir:")?
                .trim();
            if pointer.is_empty() {
                return None;
            }
            let target = PathBuf::from(pointer);
            let target = if target.is_absolute() {
                target
            } else {
                dir.join(target)
            };
            return target.is_dir().then_some(target);
        }
    }
    None
}

/// `HEAD` holds `ref: refs/heads/<branch>` on a branch, or the raw commit hash
/// (40 hex for SHA-1, 64 for SHA-256) when the checkout is detached.
fn parse_head(text: &str) -> Option<GitHead> {
    let line = text.lines().next()?.trim();
    if let Some(reference) = line.strip_prefix("ref:") {
        let reference = reference.trim();
        let name = reference
            .strip_prefix("refs/heads/")
            .or_else(|| reference.rsplit('/').next())?;
        return (!name.is_empty()).then(|| GitHead {
            name: name.to_string(),
            detached: false,
        });
    }
    let is_hash = matches!(line.len(), 40 | 64) && line.bytes().all(|b| b.is_ascii_hexdigit());
    is_hash.then(|| GitHead {
        name: line[..7].to_string(),
        detached: true,
    })
}

/// Run one `git` subcommand against the workspace's repository. Stdout on
/// success; git's own stderr sentence on failure.
fn git(workspace: &Path, args: &[&str]) -> Result<String, String> {
    let mut command = Command::new("git");
    command.arg("-C").arg(workspace).args(args);
    // Nothing here may open a console window or sit waiting for a prompt.
    command.stdin(Stdio::null());
    command.env("GIT_TERMINAL_PROMPT", "0");
    no_window(&mut command);
    let output = command.output().map_err(|err| match err.kind() {
        io::ErrorKind::NotFound => {
            "Git was not found on PATH — install Git to list or switch branches.".to_string()
        }
        _ => format!("Could not run git: {err}"),
    })?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    Err(if stderr.is_empty() {
        format!("git {} failed ({}).", args.join(" "), output.status)
    } else {
        stderr
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("git-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parses_a_branch_head() {
        let head = parse_head("ref: refs/heads/main\n").unwrap();
        assert_eq!(head.name, "main");
        assert!(!head.detached);
        // A branch name may carry slashes — only the `refs/heads/` prefix goes.
        assert_eq!(
            parse_head("ref: refs/heads/feature/thing\r\n").unwrap().name,
            "feature/thing"
        );
        // An unborn branch (fresh `git init`) still names the branch.
        assert_eq!(
            parse_head("ref: refs/heads/master").unwrap().name,
            "master"
        );
    }

    #[test]
    fn parses_a_detached_head() {
        let sha = "36f9a23a6188a83ce61146b99f86d00100cac197";
        let head = parse_head(sha).unwrap();
        assert!(head.detached);
        assert_eq!(head.name, "36f9a23");
        assert!(parse_head("").is_none());
        assert!(parse_head("not a head").is_none());
        // Short strings that only look like a hash are refused.
        assert!(parse_head("deadbee").is_none());
    }

    #[test]
    fn finds_the_repository_above_a_nested_folder() {
        let root = scratch_dir("nested");
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::create_dir_all(root.join("sub/deep")).unwrap();
        std::fs::write(root.join(".git/HEAD"), "ref: refs/heads/nested\n").unwrap();

        let found = head(&root.join("sub/deep")).unwrap();
        assert_eq!(found.name, "nested");
        assert!(!found.detached);

        // A folder with no repository above it has no mark at all.
        let plain = scratch_dir("plain");
        assert!(head(&plain).is_none());
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&plain);
    }

    #[test]
    fn follows_a_gitdir_pointer() {
        let root = scratch_dir("worktree");
        let gitdir = root.join("real-gitdir");
        std::fs::create_dir_all(&gitdir).unwrap();
        std::fs::write(gitdir.join("HEAD"), "ref: refs/heads/feature/x\n").unwrap();
        let work = root.join("work");
        std::fs::create_dir_all(&work).unwrap();
        std::fs::write(work.join(".git"), "gitdir: ../real-gitdir\n").unwrap();

        let found = head(&work).unwrap();
        assert_eq!(found.name, "feature/x");

        // A `.git` file that points nowhere (or says nothing) is not a
        // repository — and must not fall through to an outer one.
        let broken = root.join("broken");
        std::fs::create_dir_all(&broken).unwrap();
        std::fs::write(broken.join(".git"), "gitdir: ../missing\n").unwrap();
        assert!(head(&broken).is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    fn run_git(dir: &Path, args: &[&str]) -> bool {
        let mut command = Command::new("git");
        command.arg("-C").arg(dir).args(args);
        command.stdin(Stdio::null());
        command.stdout(Stdio::null());
        command.stderr(Stdio::null());
        no_window(&mut command);
        command.status().map(|status| status.success()).unwrap_or(false)
    }

    #[test]
    fn lists_and_switches_local_branches() {
        let dir = scratch_dir("live");
        if !run_git(&dir, &["init", "-q"]) {
            // Git is optional on a developer machine: skip, do not fail.
            eprintln!("skipping: git is not available on PATH");
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        assert!(run_git(
            &dir,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "--allow-empty",
                "-q",
                "-m",
                "init",
            ]
        ));
        let start = head(&dir).expect("a fresh repository has a HEAD");
        assert!(!start.detached);
        assert!(run_git(&dir, &["branch", "other"]));

        let listed = branches(&dir).unwrap();
        assert_eq!(listed.len(), 2);
        assert!(listed.iter().any(|b| b.name == start.name && b.current));
        assert!(listed.iter().any(|b| b.name == "other" && !b.current));

        switch(&dir, "other").unwrap();
        assert_eq!(head(&dir).unwrap().name, "other");
        assert!(branches(&dir)
            .unwrap()
            .iter()
            .any(|b| b.name == "other" && b.current));

        // Git's own refusal (a missing branch, an empty name) is an error,
        // not a silent no-op.
        assert!(switch(&dir, "does-not-exist").is_err());
        assert!(switch(&dir, "").is_err());
        assert!(switch(&dir, "--weird").is_err());

        // Detached HEAD: the mark falls back to the short commit hash.
        assert!(run_git(&dir, &["checkout", "-q", "--detach", "HEAD"]));
        let detached = head(&dir).unwrap();
        assert!(detached.detached);
        assert_eq!(detached.name.len(), 7);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
