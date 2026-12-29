//! The manuals system: pointer-style prompt injection for heavyweight actions.
//!
//! Design (recorded note `design-subagent-prompt-injection`): the system
//! prompt never carries the full reference for an enhanced action. Instead a
//! tiny MANUALS pointer block announces that the manual exists as a plain file
//! in the workspace (NOT a skill — it never appears in any skill list or the
//! `/` mention popup), and the model reads the file with `file_actions` right
//! before performing the action. Skill-like injection, lazy: the cost is paid
//! only when the action actually happens.
//!
//! Every manual body lives in `prompt.rs`; this module owns the names, the
//! workspace file layout and the seeding.

use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use crate::prompt;

/// One manual the pointer block can announce. `key` is also the file stem.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Manual {
    /// Drawing with the enhanced figure blocks (`mermaid` / `svg` / `carve` / `flow` / `html-fig`).
    EnhancedFigures,
    /// Authoring / editing workspace skills by hand.
    CreateSkill,
    /// Building a self-owned MCP server with `mcp_self`.
    CreateMcpServer,
    /// Explicitly creating a sub-agent (`llm` / `cli` / `cloud`) with `agent_admin`.
    CreateSubagent,
    /// Authoring a workspace plugin (manifest, stdio protocol, service attach).
    CreatePlugin,
    /// Shared language/portability rules the authoring manuals point at.
    ///
    /// Never announced in the pointer block: `create-skill`,
    /// `create-mcp-server` and `create-plugin` name it, and it is seeded
    /// whenever one of those is.
    PythonPortability,
    /// Preparing the per-host Python environment in app data (`env.rs`).
    ///
    /// Unlike the authoring manuals this one is conditional: `env.rs` announces
    /// it only while `<app_data>/env/ready.json` is missing or broken, and drops
    /// it from the pointer block once the flag is valid.
    SetupEnv,
}

impl Manual {
    /// File stem and stable handle (`enhanced-figures`, `create-skill`, …).
    pub fn name(self) -> &'static str {
        match self {
            Manual::EnhancedFigures => "enhanced-figures",
            Manual::CreateSkill => "create-skill",
            Manual::CreateMcpServer => "create-mcp-server",
            Manual::CreateSubagent => "create-subagent",
            Manual::CreatePlugin => "create-plugin",
            Manual::PythonPortability => "python-and-portability",
            Manual::SetupEnv => "setup-env",
        }
    }

    /// The one-line description shown in the pointer block.
    fn title_and_description(self) -> (&'static str, &'static str) {
        match self {
            Manual::EnhancedFigures => (
                "Enhanced figures",
                // The fences and the rules that fail silently are already inline
                // (`prompt::figures_contract_block`), so this manual is only
                // worth a round-trip for the heavy shapes.
                "complete draw syntax for `mermaid` / `flow` / `svg` / `carve` / `html-fig` — \
                 read before any figure that is not `mermaid`",
            ),
            Manual::CreateSkill => (
                "Skill creation",
                "how to author/edit a workspace skill (frontmatter, `.data/skills.status` \
                 registration) — read before creating or editing a skill",
            ),
            Manual::CreateMcpServer => (
                "MCP server creation",
                "the JSON-RPC handshake and the `mcp_self` workflow for a self-built server — \
                 read before writing a server script",
            ),
            Manual::CreateSubagent => (
                "Sub-agent creation",
                "field tables, a copyable example per backend and the failure strings for \
                 creating an `llm` / `cli` / `cloud` agent with `agent_admin` — read before \
                 the first `save` of the session",
            ),
            Manual::CreatePlugin => (
                "Plugin creation",
                "plugin folder + `plugin.json`, the stdio protocol, service attach, toolbar \
                 menus and the settings page (`config_page` first, `config.schema.yaml` for \
                 a few plain fields) — read before writing a plugin",
            ),
            Manual::PythonPortability => (
                "Language and portability",
                "the shared Python/portability rules the authoring manuals point at",
            ),
            Manual::SetupEnv => (
                "Environment bootstrap",
                "build the per-host environment in app data (the 3.13 venv, tools you install, \
                the `ready.json` inventory) and keep it complete — announced only while that \
                environment is pending",
            ),
        }
    }

    /// The full manual body (the words live in `prompt.rs`).
    pub fn body(self) -> String {
        match self {
            Manual::EnhancedFigures => prompt::enhanced_figures_manual(),
            Manual::CreateSkill => prompt::skill_manual(),
            Manual::CreateMcpServer => prompt::mcp_manual(),
            Manual::CreateSubagent => prompt::subagent_manual(),
            Manual::CreatePlugin => prompt::plugin_manual(),
            Manual::PythonPortability => prompt::python_portability_manual(),
            Manual::SetupEnv => prompt::env_manual(),
        }
    }
}

/// Workspace folder the manuals are seeded into: `<workspace>/.data/manuals`.
pub fn manuals_root(workspace: &Path) -> PathBuf {
    workspace.join(prompt::MANUALS_DIR)
}

fn manual_path(workspace: &Path, manual: Manual) -> PathBuf {
    manuals_root(workspace).join(format!("{}.md", manual.name()))
}

/// Workspace-relative display path used in the pointer block.
fn manual_display_path(manual: Manual) -> String {
    format!("{}/{}.md", prompt::MANUALS_DIR, manual.name())
}

/// Absolute path of the seeded manual file.
pub fn file_path(workspace: &Path, manual: Manual) -> PathBuf {
    manual_path(workspace, manual)
}

/// Gate for an authoring action: the pointer block only *announces* the
/// manual, so the dispatcher refuses to write until this session has read it —
/// a server, plugin or agent written from guesswork fails at the handshake
/// instead. Returns the tool-message text to send instead of running.
pub fn require_read(
    locks: &crate::tools::file_locks::FileLockRegistry,
    session: Option<&str>,
    workspace: &Path,
    manual: Manual,
) -> Option<String> {
    if locks.has_read(session, &file_path(workspace, manual)) {
        return None;
    }
    Some(format!(
        "Error: read `{}` first (this session) — it carries the protocol and the exact field \
         shapes; then repeat this call.",
        manual_display_path(manual)
    ))
}

/// Content fingerprint of a static manual body. An edit in `prompt.rs` changes
/// it, so a seeded file carrying an older value is refreshed instead of
/// silently staying stale.
fn body_fingerprint(body: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    body.hash(&mut hasher);
    hasher.finish()
}

/// First line of a seeded manual: `<!-- manual: <name> fingerprint: <hex> -->`.
fn header_line(manual: Manual, fingerprint: u64) -> String {
    format!(
        "<!-- manual: {} fingerprint: {:016x} -->\n",
        manual.name(),
        fingerprint
    )
}

/// `<file>.bak.N` with the first free `N`, so successive refreshes keep every
/// earlier copy instead of overwriting the same backup.
fn backup_path(path: &Path) -> PathBuf {
    for n in 1..=99 {
        let candidate = PathBuf::from(format!("{}.bak.{n}", path.display()));
        if !candidate.exists() {
            return candidate;
        }
    }
    PathBuf::from(format!("{}.bak.1", path.display()))
}

/// Make sure the given manuals exist as files, and refresh a file whose body
/// went stale in `prompt.rs`.
///
/// Rules, in order: a missing file is seeded; a file whose header carries the
/// current fingerprint is left alone; a file marked `<!-- pinned -->` is never
/// touched (the escape hatch for hand edits); anything else — a pre-header file
/// or an outdated fingerprint — is backed up as `.bak.N` and rewritten.
pub(crate) fn seed_manuals(workspace: &Path, manuals: &[Manual]) {
    let dir = manuals_root(workspace);
    for manual in manuals {
        let path = manual_path(workspace, *manual);
        let body = manual.body();
        let desired = format!("{}{}", header_line(*manual, body_fingerprint(&body)), body);
        if let Ok(existing) = fs::read_to_string(&path) {
            if existing.contains("<!-- pinned -->") || existing == desired {
                continue;
            }
            let _ = fs::rename(&path, backup_path(&path));
        }
        if fs::create_dir_all(&dir).is_err() {
            continue;
        }
        let _ = fs::write(&path, desired);
    }
}

/// Build the MANUALS pointer block and seed the announced manuals.
///
/// `manuals` is the relevance-filtered set (the caller decides which features
/// are on). Empty input returns an empty string so the prompt stays
/// byte-identical to a session without manuals.
pub(crate) fn pointer_for(workspace: &Path, manuals: &[Manual]) -> String {
    if manuals.is_empty() {
        return String::new();
    }
    seed_manuals(workspace, manuals);
    // The shared section is not announced (the authoring manuals point at it),
    // but its file must exist whenever one of those is announced.
    if manuals.iter().any(|manual| {
        matches!(
            manual,
            Manual::CreateSkill | Manual::CreateMcpServer | Manual::CreatePlugin
        )
    }) {
        seed_manuals(workspace, &[Manual::PythonPortability]);
    }
    let lines: Vec<String> = manuals
        .iter()
        .map(|manual| {
            let (title, description) = manual.title_and_description();
            prompt::pointer_line(title, description, &manual_display_path(*manual))
        })
        .collect();
    let mut block = prompt::pointer_block(&lines);
    block.push('\n');
    block
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointer_names_match_file_paths() {
        for manual in [
            Manual::EnhancedFigures,
            Manual::CreateSkill,
            Manual::CreateMcpServer,
            Manual::CreateSubagent,
            Manual::CreatePlugin,
            Manual::SetupEnv,
        ] {
            let line = {
                let (title, description) = manual.title_and_description();
                prompt::pointer_line(title, description, &manual_display_path(manual))
            };
            assert!(
                line.contains(&format!("`{}/{}.md`", prompt::MANUALS_DIR, manual.name())),
                "pointer line must name the seeded file: {line}"
            );
        }
    }

    /// The drawing guidance is split by cost: a short contract inline in every
    /// system prompt (which fence is the default, and that the others have to be
    /// read before use), the exhaustive reference lazy behind the pointer. The
    /// inline half must stay short enough to be free and still send the model to
    /// the manual; a session that never draws must not pay for the syntax.
    #[test]
    fn figures_guidance_is_split_between_inline_contract_and_manual() {
        let contract = prompt::figures_contract_block();
        // Byte-stable text, or the provider prefix cache is lost every turn.
        assert_eq!(contract, prompt::figures_contract_block());
        for fence in ["`mermaid`", "`svg`", "`flow`", "`carve`", "`html-fig`"] {
            assert!(contract.contains(fence), "contract must name {fence}");
        }
        // The link cards are gone from every prompt surface: a URL is pasted as
        // plain code, so nothing may teach the card fences.
        assert!(!contract.contains("webbrowse") && !contract.contains("webfile"));
        // The rules that fail silently live in the manual now, so the one thing
        // the inline block must still do is send the model there.
        assert!(contract.contains("read the drawing manual"));
        // And it names the other thing a reply can do with a picture: show it
        // inline through markdown image syntax (`messageMarkdown.ts` hydrates a
        // workspace path or an http(s) URL).
        assert!(
            contract.contains("markdown image syntax")
                && contract.contains("![caption](figures/chart.png)"),
            "contract must say images render through markdown image syntax"
        );
        // A deliberate budget: the old inline block was ~3,700 characters, and
        // that volume is what the manual exists to avoid paying per request.
        // Measured 286 characters / ~72 tokens after the default-and-pointer
        // pass (it was 1,248, then 1,094 while it still carried the rules); the
        // markdown-image line (asked for on purpose) brings it to 412. The
        // ceiling leaves ~10% of room, so a reworded line fits and a rule list
        // creeping back is a build failure — that is the point.
        assert!(
            contract.chars().count() < 450,
            "the inline contract grew past its budget: {} chars",
            contract.chars().count()
        );
        let (title, description) = Manual::EnhancedFigures.title_and_description();
        assert!(title == "Enhanced figures");
        // The trigger is every fence except the default one now — a model that
        // reads this only before "a 3D figure" would write raw `svg` blind.
        assert!(
            description.contains("not `mermaid`"),
            "the manual must say when it is required: {description}"
        );
        assert!(
            Manual::EnhancedFigures.body().contains(&crate::figures::prompt_block()),
            "the manual still carries the complete syntax"
        );
    }

    #[test]
    fn empty_pointer_is_empty() {
        let tmp = std::env::temp_dir().join(format!(
            "ai-chat-manuals-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp);
        assert_eq!(pointer_for(&tmp, &[]), "");
        assert!(!tmp.join(prompt::MANUALS_DIR).exists());
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn authoring_gate_needs_a_read_in_this_session() {
        let locks = crate::tools::file_locks::FileLockRegistry::default();
        let workspace = std::env::temp_dir();
        let manual = Manual::CreateMcpServer;
        assert!(
            require_read(&locks, Some("s1"), &workspace, manual).is_some(),
            "an unread manual must block the authoring action"
        );
        locks.record_read(Some("s1"), &file_path(&workspace, manual));
        assert!(require_read(&locks, Some("s1"), &workspace, manual).is_none());
        assert!(
            require_read(&locks, Some("s2"), &workspace, manual).is_some(),
            "another session has to read it itself"
        );
        // Panel-driven / background callers are never gated.
        assert!(require_read(&locks, None, &workspace, manual).is_none());
    }

    /// `FileLockRegistry` is a field of `AppState`, not a managed Tauri state
    /// of its own. Asking the app for it (`app.state::<FileLockRegistry>()`)
    /// panics with "state() called before manage()", which used to end the
    /// turn with a chat error on every `agent_admin save` and `mcp_self write`
    /// (seven panics in one evening, each one killing a turn). The gate must
    /// go through `AppState.file_locks`.
    #[test]
    fn file_lock_registry_is_never_requested_from_the_app() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut checked = 0usize;
        let mut offenders: Vec<String> = Vec::new();

        fn walk(
            dir: &std::path::Path,
            checked: &mut usize,
            offenders: &mut Vec<String>,
        ) {
            let Ok(entries) = std::fs::read_dir(dir) else {
                return;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, checked, offenders);
                } else if path.extension().is_some_and(|ext| ext == "rs") {
                    let Ok(text) = std::fs::read_to_string(&path) else {
                        continue;
                    };
                    *checked += 1;
                    for (index, line) in text.lines().enumerate() {
                        // Code only: a line that documents the forbidden call
                        // in a comment is fine.
                        let trimmed = line.trim_start();
                        if trimmed.starts_with("//") {
                            continue;
                        }
                        if line.contains("state::<")
                            && line.contains("FileLockRegistry")
                        {
                            offenders.push(format!("{}:{}", path.display(), index + 1));
                        }
                    }
                }
            }
        }

        walk(&src, &mut checked, &mut offenders);

        // The walk must really have seen the sources, otherwise an empty
        // result would pass vacuously.
        assert!(checked > 50, "only {checked} source files were scanned");
        assert!(
            offenders.is_empty(),
            "`FileLockRegistry` is a field of `AppState`: take it from \
             `state.file_locks`, never from `app.state::<…>()` (which panics). \
             Offenders: {offenders:?}"
        );
    }

    #[test]
    fn the_shared_language_manual_is_seeded_beside_the_authoring_ones() {
        let tmp = std::env::temp_dir().join(format!(
            "ai-chat-manuals-shared-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp);
        pointer_for(&tmp, &[Manual::CreatePlugin]);
        assert!(
            manual_path(&tmp, Manual::PythonPortability).exists(),
            "the shared manual is referenced by create-plugin, so it has to exist"
        );
        let plugin = prompt::plugin_manual();
        assert!(plugin.contains("python-and-portability.md"));
        assert!(
            !plugin.contains("## Language: Python first"),
            "the shared section must not be inlined into the plugin manual any more"
        );
        assert!(prompt::python_portability_manual().contains("## Language: Python first"));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn seeding_writes_missing_files_with_header() {
        let tmp = std::env::temp_dir().join(format!(
            "ai-chat-manuals-seed-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp);
        pointer_for(&tmp, &[Manual::CreateSkill]);
        let path = manual_path(&tmp, Manual::CreateSkill);
        assert!(path.exists());
        let body = fs::read_to_string(&path).unwrap();
        assert!(body.starts_with("<!-- manual: create-skill fingerprint: "));
        assert!(body.contains(".data/skills.status"));
        assert!(!manual_path(&tmp, Manual::CreateSubagent).exists());
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn seeding_is_idempotent() {
        let tmp = std::env::temp_dir().join(format!(
            "ai-chat-manuals-idem-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp);
        pointer_for(&tmp, &[Manual::CreateSkill]);
        let path = manual_path(&tmp, Manual::CreateSkill);
        let first = fs::read_to_string(&path).unwrap();
        pointer_for(&tmp, &[Manual::CreateSkill]);
        assert_eq!(fs::read_to_string(&path).unwrap(), first);
        assert!(!PathBuf::from(format!("{}.bak.1", path.display())).exists());
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn seeding_refreshes_drifted_body_and_keeps_backup() {
        let tmp = std::env::temp_dir().join(format!(
            "ai-chat-manuals-drift-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp);
        pointer_for(&tmp, &[Manual::CreateSkill]);
        let path = manual_path(&tmp, Manual::CreateSkill);

        // A hand edit without the pin marker is treated as a stale body.
        fs::write(&path, "user edit").unwrap();
        pointer_for(&tmp, &[Manual::CreateSkill]);
        let refreshed = fs::read_to_string(&path).unwrap();
        assert!(refreshed.contains("<!-- manual: create-skill fingerprint: "));
        let backup = PathBuf::from(format!("{}.bak.1", path.display()));
        assert_eq!(fs::read_to_string(&backup).unwrap(), "user edit");
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn seeding_respects_pinned_manual() {
        let tmp = std::env::temp_dir().join(format!(
            "ai-chat-manuals-pin-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp);
        pointer_for(&tmp, &[Manual::CreateSkill]);
        let path = manual_path(&tmp, Manual::CreateSkill);
        fs::write(&path, "<!-- pinned -->\nmy edit").unwrap();
        pointer_for(&tmp, &[Manual::CreateSkill]);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "<!-- pinned -->\nmy edit"
        );
        let _ = fs::remove_dir_all(&tmp);
    }

    /// The sub-agent manual is the only place the per-backend field shapes are
    /// documented (`agent_admin`'s schema is free-form on purpose), so a
    /// rewrite that drops a backend or a required field is a build failure.
    #[test]
    fn the_subagent_manual_covers_every_backend() {
        let body = prompt::subagent_manual();
        for backend in ["\"llm\"", "\"cli\"", "\"cloud\""] {
            assert!(body.contains(backend), "the manual must name {backend}");
        }
        for field in [
            "system_prompt",
            "cli.command",
            "cli.default_timeout_seconds",
            "cloud.endpoint",
            "cloud.body_template",
            "cloud.poll_url",
            "require_approval",
        ] {
            assert!(body.contains(field), "the manual must document {field}");
        }
        // The creation recipe is "omit `id` to create" — `SubAgent::id` carries
        // `#[serde(default)]` so that shape reaches the roster cores.
        assert!(body.contains("omit"));
        // Byte-stable: the seeded file is fingerprinted, and text that changes
        // between calls would rewrite the workspace file on every turn.
        assert_eq!(body, prompt::subagent_manual());
    }
}
