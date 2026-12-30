use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

use self::paths::build_workspace_scoped_shell_code;
use self::risk::score_to_risk_level;
use self::search::{run_integrated_search, SearchOptions, SEARCH_MAX_MATCHES};

pub(crate) mod agent_admin;
pub(crate) mod batch;
pub(crate) mod calculator;
mod execute;
mod file_actions;
pub(crate) mod file_locks;
pub(crate) mod history_recall;
pub(crate) mod memory;
pub(crate) mod mcp_self;
pub(crate) mod outcome;
pub(crate) mod result;
pub(crate) mod skill_admin;
mod patch;
pub(crate) mod paths;
// Visible to the plugin runtime, which installs a plugin's declared
// dependencies through the same shell + mounts `run_shell` uses.
pub(crate) mod process;
mod risk;
mod schema;
mod search;
pub(crate) mod scripts;
pub(crate) mod session_activity;
pub(crate) mod serve;
pub(crate) mod timer;
pub(crate) mod todos;
pub(crate) mod background;

// The tool layer's surface, listed rather than globbed.
//
// Everything below is something *outside* `tools` actually reaches for, and
// adding a name is a decision somebody has to make. It used to be
// `use self::execute::*` + `use self::schema::*`, which made every new `pub`
// helper in those two modules crate-visible by accident — 26k lines across 27
// files with no boundary at all, so "which file owns this" was answerable only
// from `docs/agents/modules.md`.
//
// Kept for the agent runners (`crate::agents::cli` / `cloud`), the IPC layer
// and the test module.
pub(crate) use self::paths::resolve_safe_path;
pub(crate) use self::file_actions::{
    reset_deliverable_turn, turn_needs_deliverable_reminder, SCRATCH_RULE,
};
pub(crate) use self::process::{decode_process_bytes, OutputDecodeHint};
pub(crate) use self::result::ToolResult;
pub(crate) use self::execute::{
    execute_tool, machine_label, request_tool_confirmation, truncate_tool_output,
    GATE_TIMEOUT_SECS, NO_ANSWER_GUIDANCE,
    RUN_SHELL_LANGUAGE, RUN_SHELL_TYPE,
};
pub(crate) use self::risk::{generate_risk_report, REJECT_THRESHOLD};
pub(crate) use self::schema::{
    get_agent_task_tools, get_all_tools, get_skill_read_tool, get_use_skill_tool,
    prune_unreachable_background_control,
};

// Re-exports for the test module below: `mod tests` still reaches the moved
// items through `super::name`, so those names must exist in this namespace.
#[cfg(all(test, windows))]
use self::process::decode_windows_process_bytes_with_code_pages;
#[cfg(test)]
use self::{
    file_actions::build_file_diff,
    patch::apply_unified_patch,
    paths::ensure_mutation_target_allowed,
    risk::{calculate_risk_score, syntax_gate_check, RiskLevel, RISK_THRESHOLDS},
    search::{contains_ignore_case, SEARCH_MAX_FILE_BYTES},
};

/// Emits one tool-progress line, scoped to the caller.
///
/// The main chat owns the `tool-call` transcript event: its listener applies
/// the line to the row of `call_id` (creating it on the first event) and the
/// call's `done` event settles it. A sub-agent mission must never write there —
/// that would settle the task's *own* row to "done" while it is still working
/// and add a stray main-chat row. Mission progress goes out as
/// `agent-task-tool`, which the UI applies to the task row without touching its
/// status.
///
/// `session_id` routes both payloads: a winding-down turn must not settle rows
/// inside a chat the user already switched to. `impl Into<Option<&str>>` lets
/// every caller pass what it has — `Option<&str>` at the dispatch layer, a bare
/// `&str` inside handlers that already unwrapped it — without per-callsite
/// wrapping. `call_id` is the model's `tool_call.id`; `None` keeps the legacy
/// "append a row and settle the previous one" behaviour for emitters that have
/// no call of their own (background tasks).
pub(crate) fn emit_tool_progress<'a>(
    app: &AppHandle,
    mission_id: Option<&str>,
    session_id: impl Into<Option<&'a str>>,
    call_id: Option<&str>,
    text: impl Into<String>,
) {
    let session_id = session_id.into();
    match mission_id {
        Some(task_id) => {
            crate::events::emit(
                &app,
                crate::events::AGENT_TASK_TOOL,
                crate::events::AgentTaskTool {
                    task_id: task_id.to_string(),
                    session_id: session_id.map(str::to_string),
                    phase: "progress".to_string(),
                    tool: None,
                    detail: None,
                    duration_ms: None,
                    ok: None,
                    text: Some(text.into()),
                },
            );
        }
        None => {
            // Structured so the main-chat listener can drop another
            // conversation's steps (a plain string carries no session) and
            // apply the line to the row of *this* call: with a parallel round
            // several rows are open at once, and "the newest running row" is
            // no longer necessarily the one that emitted this step.
            crate::events::emit(
                &app,
                crate::events::TOOL_CALL,
                json!({
                    "session_id": session_id,
                    "call_id": call_id,
                    "phase": "progress",
                    "text": text.into()
                }),
            );
        }
    }
}

/// Settles the main-chat row of one tool call.
///
/// `call_id` is the model's `tool_call.id` — the same value the call's progress
/// events carried — so the frontend closes exactly that row. A tool that emits
/// no progress at all (a plain `memory` lookup, `timer_list`, …) still gets a
/// visible row: the frontend creates it from this event when it does not exist
/// yet. A sub-agent mission never reaches here (its row is settled by
/// `agent-task-done`), and neither does a blocked call: those emit their own
/// "not executed" line.
///
/// `outcome` is what the call produced (see [`outcome::measure`]). It travels
/// with the settlement because the result string itself never leaves the turn:
/// the row's line count, exit code, error line and output preview all come from
/// here, and nothing else in the UI can compute them. The preview is result
/// text, so `outcome::for_transcript` drops it while interaction recording is
/// off — the row then keeps everything except what the tool returned.
pub(crate) fn emit_tool_call_done(
    app: &AppHandle,
    session_id: Option<&str>,
    call_id: &str,
    name: &str,
    action: Option<&str>,
    ok: bool,
    outcome: &outcome::ToolOutcome,
) {
    let outcome = outcome::for_transcript(outcome.clone());
    crate::events::emit(
        &app,
        crate::events::TOOL_CALL,
        json!({
            "session_id": session_id,
            "call_id": call_id,
            "phase": "done",
            "ok": ok,
            "tool": name,
            "action": action,
            "text": format!("*{name}*"),
            "outcome": &outcome,
        }),
    );
}

/// Emits one lifecycle line for a call's own row (`queued`, `start`).
///
/// Every line carries the tool name and its action (and, for opening lines, the
/// same `tool · arguments` label the row was created with) so the frontend can
/// paint the kind glyph and keep the description stable across phases.
fn emit_tool_call_row(
    app: &AppHandle,
    session_id: &str,
    call_id: &str,
    name: &str,
    action: Option<&str>,
    label: &str,
    phase: &str,
) {
    crate::events::emit(
        &app,
        crate::events::TOOL_CALL,
        crate::events::ToolCall {
            session_id: session_id.to_string(),
            call_id: Some(call_id.to_string()),
            phase: Some(phase.to_string()),
            ok: None,
            outcome: None,
            tool: Some(name.to_string()),
            action: action.map(str::to_string),
            blocked: None,
            blocked_reason: None,
            text: format!("*{label}*"),
        },
    );
}

/// Opens the row of a call that is about to run — as `queued`, not `running`.
///
/// A round's calls are all known before the first one starts, and a barrier
/// call (`use_skill`, a mutating `file_actions`, `memory`, `todos`, a timer)
/// can wait behind its concurrent siblings for seconds. Opening the row as
/// `running` claimed work that had not begun; [`emit_tool_call_start`] is what
/// turns it green when its segment actually runs.
///
/// The caller must skip a background-routed call and `call_subagent`: both own
/// a different row, and neither is ever settled through `tool-call`, so a row
/// opened here would sit "queued" for the rest of the turn.
pub(crate) fn emit_tool_call_open(
    app: &AppHandle,
    session_id: &str,
    call_id: &str,
    name: &str,
    action: Option<&str>,
    label: &str,
) {
    emit_tool_call_row(app, session_id, call_id, name, action, label, "queued");
}

/// The call's segment is starting: `queued` (or a confirmation's `waiting`)
/// becomes `running`, and the row's clock starts from here.
///
/// Carries the label again so a row that never saw its opener — a webview that
/// reloaded mid-round and rebuilt the group from the turn snapshot — gets its
/// description from this line instead of appearing as a bare tool name.
pub(crate) fn emit_tool_call_start(
    app: &AppHandle,
    session_id: &str,
    call_id: &str,
    name: &str,
    action: Option<&str>,
    label: &str,
) {
    emit_tool_call_row(app, session_id, call_id, name, action, label, "start");
}

/// A call the guard or the turn's tool budget refused.
///
/// It creates *and* settles the row in one event (it never reports progress),
/// and it is not a failure: `ok: false` keeps a reader that does not know
/// `blocked` on the "not done" side, while `blocked` + `blocked_reason` are
/// what let the UI say "not executed" in the warning hue instead of red.
pub(crate) fn emit_tool_call_blocked(
    app: &AppHandle,
    session_id: &str,
    call_id: &str,
    name: &str,
    action: Option<&str>,
    label: &str,
    reason: &str,
) {
    crate::events::emit(
        &app,
        crate::events::TOOL_CALL,
        crate::events::ToolCall {
            session_id: session_id.to_string(),
            call_id: Some(call_id.to_string()),
            phase: Some("done".to_string()),
            ok: Some(false),
            outcome: None,
            tool: Some(name.to_string()),
            action: action.map(str::to_string),
            blocked: Some(true),
            blocked_reason: Some(reason.to_string()),
            text: format!("*{label}*"),
        },
    );
}

#[cfg(test)]
mod tests;
