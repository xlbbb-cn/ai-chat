//! Research mode — the built-in research skill and the report file.
//!
//! A conversation can be put in *research mode* (`session_meta.research_mode`,
//! folded into the turn's frozen `AppConfig::research_mode` by
//! `chat_completion`). Unlike plan mode the mode is **not** read-only: the
//! Tools-panel selection (plus MCP / plugin tools, sub-agents, background
//! tasks and timers) stays what it is. While the mode is on:
//!
//! 1. the built-in skill instructions ([`prompt_block`]) are appended to the
//!    system prompt by `build_prompt_bundle`, only while the mode is on (never
//!    recorded in `loaded_skills`, so turning the mode off takes them away
//!    with the next turn);
//! 2. the tool payload carries one more tool, [`RESEARCH_TOOL_NAME`]
//!    ([`research_tool_definition`]) — outside research mode a hand-crafted
//!    call to it is refused by `tools::execute`;
//! 3. the `research` tool writes the conversation's report file
//!    (`<workspace>/.data/research/<session_id>.md`) whole and emits
//!    `research-updated`; the report is read back by the research report
//!    overlay (`ipc::research` + `components/ResearchReportModal`).
//!
//! The report file is session state, not project content: like the plan file
//! it lives under `<workspace>/.data/`, is not part of the workspace backup,
//! and keeps its previous version as `<file>.bak.<n>` on every overwrite (the
//! revision number is that backup count + 1 — the helpers are shared with
//! [`crate::plan`]). A fork copies the report to the new conversation.

use serde::Serialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

use crate::plan::{
    backup_count, file_updated_at_ms, next_backup_path, previous_backup_content,
};

/// Name of the one tool that writes the research report file.
pub const RESEARCH_TOOL_NAME: &str = "research";

/// Folder name of the built-in skill seeded into `<workspace>/.data/skills`.
pub const RESEARCH_MODE_SKILL_NAME: &str = "research-mode";

/// The token the compiled-in skill body uses for the session id —
/// [`prompt_block`] substitutes the real id, [`skill_markdown`] leaves it.
const SESSION_ID_TOKEN: &str = "<session_id>";

// ─── Storage ─────────────────────────────────────────────────────────────────

/// Workspace-relative path of a session's report file (POSIX separators) —
/// the string the model and the UI both see.
pub fn session_research_rel_path(session_id: &str) -> Result<String, String> {
    let id = crate::workspace::validate_session_id(session_id)?;
    Ok(format!(".data/research/{id}.md"))
}

/// Absolute path of a session's report file. `session_id` becomes a file name,
/// so it goes through [`crate::workspace::validate_session_id`] first.
pub fn session_research_path(workspace: &Path, session_id: &str) -> Result<PathBuf, String> {
    let id = crate::workspace::validate_session_id(session_id)?;
    Ok(crate::workspace::research_root(workspace).join(format!("{id}.md")))
}

/// The report file as the UI sees it.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ResearchView {
    /// Workspace-relative path (`.data/research/<session_id>.md`).
    pub path: String,
    pub content: String,
    /// 1 + the number of `.bak.<n>` backups kept beside the file.
    pub revision: u32,
    pub lines: usize,
    /// File mtime in epoch milliseconds.
    pub updated_at_ms: i64,
    /// The report text before the latest write — the newest `.bak.<n>` beside
    /// the file (`None` on a first revision).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous: Option<String>,
}

/// Read a session's report file, or `None` when it has none yet.
pub fn read_research(workspace: &Path, session_id: &str) -> Option<ResearchView> {
    let file = session_research_path(workspace, session_id).ok()?;
    let content = std::fs::read_to_string(&file).ok()?;
    Some(ResearchView {
        path: session_research_rel_path(session_id).ok()?,
        revision: backup_count(&file) + 1,
        lines: content.lines().count(),
        updated_at_ms: file_updated_at_ms(&file),
        previous: previous_backup_content(&file),
        content,
    })
}

/// Write the session's report file: the previous text is kept as the next
/// `<file>.bak.<n>`; an identical rewrite is a no-op (no backup, no revision
/// bump).
pub fn write_research(
    workspace: &Path,
    session_id: &str,
    content: &str,
) -> Result<ResearchView, String> {
    let file = session_research_path(workspace, session_id)?;
    if let Ok(existing) = std::fs::read_to_string(&file) {
        if existing == content {
            return read_research(workspace, session_id)
                .ok_or_else(|| "the research report file vanished after writing".to_string());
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
    read_research(workspace, session_id)
        .ok_or_else(|| "the research report file vanished after writing".to_string())
}

/// Copy a session's report file to its fork. A missing source file is normal
/// (the conversation never produced a report) and leaves the target without
/// one.
pub fn copy_research(workspace: &Path, from: &str, to: &str) {
    let (Ok(source), Ok(target)) = (
        session_research_path(workspace, from),
        session_research_path(workspace, to),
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

// ─── Tool payload ────────────────────────────────────────────────────────────

/// The `research` tool definition: write the complete report as Markdown.
pub fn research_tool_definition() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": RESEARCH_TOOL_NAME,
            "description": "Research mode only: write the COMPLETE research report as Markdown \
                to this conversation's report file (`.data/research/<session_id>.md`). Always \
                pass the whole document, never a diff: the file is replaced and the previous \
                version is kept as a `.bak.N` copy. The user reads the report in the research \
                report overlay (sticky outline, key findings, KPI cards, bar charts, tables, \
                sources); the expected Markdown dialect is in the RESEARCH MODE block of your \
                instructions. Returns the saved path, revision and line count.",
            "parameters": {
                "type": "object",
                "properties": {
                    "content": {
                        "type": "string",
                        "description": "The complete report in the research-report Markdown \
                            dialect: `# Title`, `> Deck`, `## Key findings` bullets carrying \
                            `[n]` citations, `##` sections (kpi / bars fenced blocks, GFM \
                            tables, blockquote callouts), and `## Sources` numbered entries \
                            `1. [Title](url) — site · date` with an indented annotation."
                    }
                },
                "required": ["content"]
            }
        }
    })
}

// ─── Event + tool handler ────────────────────────────────────────────────────

/// Emit `research-updated` so the window refreshes its report button / view.
pub fn emit_updated(app: &tauri::AppHandle, session_id: &str, view: &ResearchView) {
    crate::events::emit(
        app,
        crate::events::RESEARCH_UPDATED,
        crate::events::ResearchUpdated {
            session_id: session_id.to_string(),
            path: view.path.clone(),
            revision: view.revision,
            lines: view.lines,
            updated_at_ms: view.updated_at_ms,
        },
    );
}

/// Execute one `research` tool call: write the whole report file and tell the
/// model to summarise in the chat and wait for the user.
pub fn handle_research_tool(
    app: &tauri::AppHandle,
    args: &Value,
    workspace: &Path,
    session_id: Option<&str>,
) -> String {
    let Some(session_id) = session_id else {
        return "Error: the `research` tool is only available in an interactive chat session."
            .to_string();
    };
    let content = args["content"].as_str().unwrap_or("").trim();
    if content.is_empty() {
        return "Error: `content` is required — pass the complete report in Markdown (the whole \
                document, not a diff)."
            .to_string();
    }
    match write_research(workspace, session_id, content) {
        Ok(view) => {
            emit_updated(app, session_id, &view);
            format!(
                "Research report saved to {} (revision {}, {} lines).\nThe user reads it in the \
                 research report overlay. Reply in the chat with 3–5 bullets of the answer and \
                 point to the report file — do not paste the report into the chat. Then wait for \
                 the user: to revise, call `research` again with the whole document.",
                view.path, view.revision, view.lines
            )
        }
        Err(err) => format!("Error: {err}"),
    }
}

// ─── Built-in skill: prompt block + seeded copy ──────────────────────────────

/// The compiled-in skill body (the model-facing instructions). Every place the
/// session id belongs is written as [`SESSION_ID_TOKEN`]; [`prompt_block`]
/// substitutes the real id, [`skill_markdown`] leaves the token in place.
const SKILL_BODY: &str = "\
RESEARCH MODE (built-in skill `research-mode`): deep research that ends in a structured report. \
The normal tools (the Tools-panel selection plus MCP / plugin tools, sub-agents, background \
tasks and timers) stay available this turn, and one more tool is added: `research`, which \
writes this conversation's report file `.data/research/<session_id>.md`. The user reads the \
report in a research-report overlay (sticky outline with scrollspy, key findings, KPI cards, \
bar charts, tables, callouts, numbered sources with inline citation previews) and can copy it \
as Markdown or print it as PDF. The file is written whole on every call — never a diff — and \
earlier versions stay beside it as `.bak.<n>`.

Workflow:
1. Scope first. Restate the question in one line. If a material point is ambiguous — the goal, \
the scope, the timeframe, the comparison set, the acceptance criteria — clarify it with the \
`todos` tool, action `ask`; do not ask what you can look up yourself.
2. Plan the sub-questions. Put them on the todo list and work through them one by one.
3. Gather evidence. Prefer primary sources and the tools you actually have: MCP search / \
scrape tools when present, `file_actions` / `run_shell` for local data, sub-agents to \
parallelise strands. For every fact you will report, remember its origin: title, URL, site, \
date. Never invent a source, a number or a quote — a claim you could not verify is dropped or \
labelled as an estimate, and the text says which.
4. Write the report with `research` — the COMPLETE document in the Markdown dialect below, \
replacing any earlier version. Write it so a reader can skim it: title and deck, key findings, \
then evidence section by section, then sources.
5. Close the loop. After the call, answer in the chat with 3–5 bullets of the answer and point \
to the report file — do not paste the report into the chat. Then wait for the user; a revision \
request comes as a normal message: update the evidence, call `research` again with the whole \
document, and answer briefly again.

Report dialect (Markdown; only the title is required — anything the overlay cannot parse still \
renders as plain Markdown, so keep it valid):
- `# Title` — first line.
- `> Deck` — one sentence under the title: the question and the short answer.
- `## Key findings` — 3–5 bullets, each a claim ending with its citations, e.g. `... [1][2]`.
- `## Section` / `### Sub-section` — the body: paragraphs, lists, tables; cite at the end of \
the sentence with `[n]` or `[n, m]`.
- A fenced block with info string `kpi`: one metric per line, `value | label | change`, e.g. \
`310 ms | Median TTFT | -38% YoY` — `change` is optional.
- A fenced block with info string `bars <chart title>`: one bar per line, `label | value`, \
e.g. `Harborline Fast (FP8) | 215 tok/s`.
- A GFM table for comparisons (`| a | b |` with the `| --- | --- |` separator row).
- A callout is a blockquote whose first line is the title in bold: `> **Callout title**` then \
`> body` lines.
- `## Sources` — the numbered bibliography matching the `[n]` citations: \
`1. [Title](https://url) — site · date` and the annotation on the next line, indented two spaces.

Citation rules: number sources in order of first use; every `[n]` must match an entry in \
`## Sources`; each source is a page you actually opened, with its real http(s) URL. A section \
with no evidence says so instead of guessing.

The report file is session state — never write it with `file_actions`; `research` is its only \
writer. Keep chat prose short: progress notes are one line each.";

/// The compiled-in skill document (YAML frontmatter + [`SKILL_BODY`]) — the copy
/// seeded into `<workspace>/.data/skills/research-mode/skill.md`.
pub fn skill_markdown() -> String {
    format!(
        "---\n\
         name: {RESEARCH_MODE_SKILL_NAME}\n\
         description: 调研模式（内置）：用可用工具（MCP 检索、读文件、子代理）收集证据 → 用 research 工具写出整篇 Markdown 调研报告（.data/research/<session_id>.md），用户在调研报告弹窗里阅读（目录 scrollspy、核心发现、KPI、条形图、表格、来源引用）；要修改时在对话里说，助手用 research 重写整份报告。\n\
         ---\n\n\
         {SKILL_BODY}\n"
    )
}

/// The system-prompt block appended while research mode is on (never recorded
/// in `loaded_skills`, so turning the mode off takes it away with the turn).
pub fn prompt_block(session_id: &str) -> String {
    let id = crate::workspace::validate_session_id(session_id).unwrap_or(SESSION_ID_TOKEN);
    SKILL_BODY.replace(SESSION_ID_TOKEN, id)
}

/// Seed the built-in skill into a workspace's skill folder the first time the
/// workspace is opened: creates `.data/skills/research-mode/skill.md` when it
/// is absent and never overwrites an existing file. The mode itself reads the
/// compiled-in copy, so editing or deleting this file does not change it.
pub fn ensure_builtin_skill(workspace: &Path) -> std::io::Result<()> {
    let dir = crate::workspace::skills_root(workspace).join(RESEARCH_MODE_SKILL_NAME);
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
            "research-mode-{tag}-{}-{}",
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
    fn research_path_rejects_traversal_and_bad_ids() {
        let ws = temp_workspace("path");
        for bad in ["", "..", "../x", "a/b", "a\\b", "."] {
            assert!(
                session_research_path(&ws, bad).is_err(),
                "{bad:?} must not become a report file name"
            );
            assert!(session_research_rel_path(bad).is_err());
        }
        let id = "0b0c7a1e-1111-4222-8333-944455556666";
        let path = session_research_path(&ws, id).unwrap();
        assert_eq!(
            path,
            ws.join(".data").join("research").join(format!("{id}.md"))
        );
        assert_eq!(
            session_research_rel_path(id).unwrap(),
            format!(".data/research/{id}.md")
        );
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn write_research_backs_up_and_bumps_revision() {
        let ws = temp_workspace("write");
        let sid = "session-a";

        assert!(read_research(&ws, sid).is_none());

        let report = "# Report\n\n- finding [1]\n";
        let first = write_research(&ws, sid, report).unwrap();
        assert_eq!(first.revision, 1);
        assert_eq!(first.lines, 3);
        assert_eq!(first.path, ".data/research/session-a.md");
        assert_eq!(first.content, report);

        // An identical rewrite changes nothing: same revision, no backup.
        let same = write_research(&ws, sid, report).unwrap();
        assert_eq!(same.revision, 1);
        assert_eq!(backup_count(&ws.join(".data/research/session-a.md")), 0);

        // A new version keeps the old text as .bak.1 and reads back as revision 2.
        let second = write_research(&ws, sid, "# Report v2\n\n- finding [1]\n- again [2]\n").unwrap();
        assert_eq!(second.revision, 2);
        assert_eq!(second.lines, 4);
        assert_eq!(second.previous.as_deref(), Some(report));
        let backup = ws.join(".data/research/session-a.md.bak.1");
        assert_eq!(std::fs::read_to_string(&backup).unwrap(), report);

        let third = write_research(&ws, sid, "v3").unwrap();
        assert_eq!(third.revision, 3);
        assert!(ws.join(".data/research/session-a.md.bak.2").is_file());
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn copy_research_carries_the_report_to_a_fork() {
        let ws = temp_workspace("copy");
        write_research(&ws, "from", "# Report\n").unwrap();
        copy_research(&ws, "from", "to");
        assert_eq!(
            std::fs::read_to_string(ws.join(".data/research/to.md")).unwrap(),
            "# Report\n"
        );

        // A missing source leaves the fork without a report (no error).
        copy_research(&ws, "nobody", "empty");
        assert!(!ws.join(".data/research/empty.md").exists());
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn prompt_block_substitutes_the_session_id() {
        let sid = "session-p";
        let block = prompt_block(sid);
        assert!(block.contains(".data/research/session-p.md"), "{block}");
        assert!(!block.contains(SESSION_ID_TOKEN));

        // The seeded copy keeps the token (it is per-skill, not per-session).
        let skill = skill_markdown();
        assert!(skill.starts_with("---\nname: research-mode\n"));
        assert!(skill.contains(SESSION_ID_TOKEN));
    }

    #[test]
    fn tool_definition_requires_the_whole_document() {
        let def = research_tool_definition();
        assert_eq!(def["function"]["name"], RESEARCH_TOOL_NAME);
        assert_eq!(def["function"]["parameters"]["required"], json!(["content"]));
        let description = def["function"]["description"].as_str().unwrap();
        assert!(description.contains("COMPLETE"), "{description}");
    }
}
