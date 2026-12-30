//! `run_shell`: the audited free-form shell tool (direct + serve).

use super::*;

pub(super) async fn handle(ctx: &ToolContext<'_>, args: &Value) -> ToolResult {
    let app = ctx.app;
    let workspace_dir = ctx.workspace_dir.to_path_buf();
    let mission_id = ctx.mission_id;
    let session_id = ctx.session_id;
    let call_id = ctx.call_id;
    let working_dir = ctx.working_dir;
    let cancel = ctx.cancel;
    // The interpreter is a build-time property of this desktop app
    // (Windows → pwsh, Linux/macOS → bash). A `type` supplied by an old
    // prompt or a reused tool call is ignored: the model writes the
    // script, the build decides what runs it.
    let shell_type = RUN_SHELL_TYPE.to_string();
    let run_type = args["run_type"]
        .as_str()
        .unwrap_or("direct")
        .trim()
        .to_ascii_lowercase();
    let action = args["action"]
        .as_str()
        .unwrap_or("start")
        .trim()
        .to_ascii_lowercase();
    let command_cwd = working_dir
        .map(Path::to_path_buf)
        .unwrap_or_else(|| workspace_dir.clone());

    if !matches!(run_type.as_str(), "direct" | "serve") {
        return ToolResult::error(format!(
            "Error: unsupported run_type '{}'. Supported: direct, serve",
            run_type
        ));
    }

    // Serve management is about processes this app started, not about
    // running a script — no shell validation, risk assessment or
    // confirmation is needed to list/stop them.
    if run_type == "serve" {
        match action.as_str() {
            "list" => {
                return ToolResult::report(app.state::<crate::AppState>().serve_processes.list());
            }
            "stop" => {
                let serve_id = args["serve_id"]
                    .as_str()
                    .or_else(|| args["code"].as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if serve_id.is_empty() {
                    return ToolResult::error(
                        "Error: serve 'stop' requires 'serve_id' — the id a previous serve \
                         start returned, or \"all\".",
                    );
                }
                return ToolResult::report(
                    app.state::<crate::AppState>()
                        .serve_processes
                        .stop(&serve_id),
                );
            }
            "start" => {}
            other => {
                return ToolResult::error(format!(
                    "Error: unsupported serve action '{}'. Supported: start, stop, list",
                    other
                ));
            }
        }
    } else if action != "start" {
        return ToolResult::error(format!(
            "Error: action '{}' is only valid with run_type 'serve'. Use run_type 'direct' to run a script.",
            action
        ));
    }

    if let Err(err) = validate_args(&run_type, &action, args) {
        return ToolResult::error(err);
    }

    let code = args["code"].as_str().unwrap_or("").to_string();

    // ── The workspace environment rides along ─────────────────────────
    // Three things are prepended to the child's `PATH`: the workspace script
    // library `./.data/scripts`, `<env root>/bin` (tools the assistant
    // installed in app data) and the 3.13 venv's `bin/` (`Scripts/` on
    // Windows), with `VIRTUAL_ENV` naming the venv. A script can therefore
    // call a library script, `python`, `rg` or `uv` without a full path — the
    // same toolchain the model was told about. `serve` children inherit it.
    let scripts_dir = crate::workspace::scripts_root(&workspace_dir);
    let data_dir = crate::env::data_dir_from_app(app);
    let env_dirs = data_dir
        .as_deref()
        .map(crate::env::tool_path_dirs)
        .unwrap_or_default();
    let mounted_venv = data_dir.as_deref().and_then(crate::env::mounted_venv);
    let mounts = process::Mounts {
        scripts: Some(&scripts_dir),
        env_dirs: &env_dirs,
        venv: mounted_venv.as_deref(),
    };

    // ── Patent-compliant risk assessment ──────────────────────────────
    let request_id = format!(
        "req-{}",
        uuid::Uuid::new_v4()
            .to_string()
            .split('-')
            .next()
            .unwrap_or("unknown")
    );
    let report = generate_risk_report(&shell_type, &code, &request_id);

    // ── Syntax Gate: reject invalid scripts before execution ─────────
    if report.syntax_check.status == "failed" {
        let error_details: Vec<String> = report
            .syntax_check
            .syntax_errors
            .iter()
            .map(|e| {
                format!(
                    "  - Line {}:{}: {} ({})",
                    e.line, e.column, e.message, e.error_type
                )
            })
            .collect();

        // Emit syntax error event for frontend
        crate::events::emit(
            &app,
            crate::events::SYNTAX_ERROR,
            serde_json::json!({
                "request_id": request_id,
                "cmd_type": shell_type,
                "code": code,
                "syntax_errors": report.syntax_check.syntax_errors,
                "report": report,
            }),
        );

        return ToolResult::error(format!(
            "Error: Syntax gate blocked: the script is syntactically invalid and will not run\n\n\
            Error details:\n{}\n\n\
            Fix suggestions:\n{}\n\n\
            Structured report:\n```json\n{}\n```",
            error_details.join("\n"),
            report
                .syntax_check
                .syntax_errors
                .iter()
                .map(|e| format!("  - {}", e.suggestion))
                .collect::<Vec<_>>()
                .join("\n"),
            serde_json::to_string_pretty(&report).unwrap_or_default()
        ));
    }

    // ── Force reject: a score at or past the threshold is not a request ──
    //
    // The patent's disposition for L0 at ≥ 90 is a forced rejection, not a
    // confirmation the user may grant. Nothing below this point runs: no
    // approval prompt, no process, no side effect on any host.
    if report.risk_score >= REJECT_THRESHOLD {
        crate::events::emit(
            &app,
            crate::events::SYNTAX_ERROR,
            serde_json::json!({
                "request_id": request_id,
                "cmd_type": shell_type,
                "code": code,
                "syntax_errors": [],
                "report": report,
            }),
        );
        return ToolResult::error(format!(
            "Error: Rejected by the risk gate (score {} ≥ threshold {})\n\n\
            {}\n\n\
            Matched rules:\n{}\n\n\
            This script is not run and no approval prompt is shown for it. \
            Rewrite the script without the behaviour below and resubmit.\n\n\
            Structured report:\n```json\n{}\n```",
            report.risk_score,
            REJECT_THRESHOLD,
            report.recommendation,
            report
                .blacklist_hits
                .iter()
                .map(|h| format!("  - [{}] {}: {}", h.rule_id, h.severity, h.matched))
                .collect::<Vec<_>>()
                .join("\n"),
            serde_json::to_string_pretty(&report).unwrap_or_default()
        ));
    }

    let risk_level = score_to_risk_level(report.risk_score);
    let scoped_code = build_workspace_scoped_shell_code(&shell_type, &command_cwd, &code);

    // ── Emit risk assessment event for frontend display ───────────────
    //
    // The same value is handed to the confirmation request below, so the
    // approval card shows this command's numbers even when another command
    // reported a risk score a moment earlier.
    let risk_payload = serde_json::json!({
        "request_id": request_id,
        "cmd_type": shell_type,
        "code": code,
        "risk_level": report.risk_level,
        "risk_score": report.risk_score,
        "disposition": report.disposition,
        "recommendation": report.recommendation,
        "blacklist_hits": report.blacklist_hits,
        "penalty_items": report.penalty_items,
        "requires_confirmation": !risk_level.is_auto_approvable(),
        "report": report,
    });
    crate::events::emit(&app, crate::events::RISK_ASSESSMENT, risk_payload.clone());

    // ── L5/L6: run directly (no confirmation) ────────────────────────
    if risk_level.is_auto_approvable() {
        let _ = emit_tool_progress(
            app,
            mission_id,
            session_id,
            call_id,
            format!(
                "*Risk assessment passed: {} (score: {}) - running directly*\n\n```{}\n{}\n```\n\n",
                report.risk_level, report.risk_score, shell_type, code
            ),
        );

        return execute_script(
            app,
            &run_type,
            &shell_type,
            &code,
            &scoped_code,
            command_cwd,
            timeout_arg(args).unwrap_or(30),
            mounts,
            &workspace_dir,
            session_id,
            cancel,
        )
        .await;
    }

    // ── L0-L3: require frontend confirmation (L4-L6 were auto-approved) ──
    let confirm = request_tool_confirmation(
        app,
        // The session asking for confirmation, so the frontend routes the
        // dialog to this conversation instead of whatever chat is visible.
        session_id,
        format!(
            "Risk assessment: {} (score: {})\nDisposition: {}\n\nMatched rules:\n{}\n\nPenalty items:\n{}",
            report.risk_level,
            report.risk_score,
            report.disposition,
            report.blacklist_hits.iter()
                .map(|h| format!("  - [{}] {}: {}", h.rule_id, h.severity, h.matched))
                .collect::<Vec<_>>()
                .join("\n"),
            report.penalty_items.iter()
                .map(|p| format!("  - {}: +{}", p.name, p.points))
                .collect::<Vec<_>>()
                .join("\n")
        ),
        shell_type.clone(),
        code.clone(),
        risk_level.confirm_kind(),
        "none",
        Some(risk_payload),
        cancel,
        call_id,
    )
    .await;

    if !confirm.confirmed {
        // A gate that closed with nobody answering is not a refusal. Saying
        // "rejected by user" here would end the goal on a sentence the user
        // never said, and the transcript would look like a decision they made.
        let verdict = if confirm.unanswered {
            // Wording matters here: the old "say so, and ask the user" ended
            // turns that were only parked on the approval, so the model is
            // told to carry on with what does not need this command instead.
            format!(
                "No answer: the approval prompt waited {} minutes and nobody answered, so the command did not run — {}",
                super::GATE_TIMEOUT_SECS / 60,
                super::NO_ANSWER_GUIDANCE
            )
        } else {
            "Execution rejected by user".to_string()
        };
        return ToolResult::error(format!(
            "Error: {verdict}\n\n\
            Risk level: {}\n\
            Risk score: {}\n\
            Disposition: {}\n\n\
            Structured report:\n```json\n{}\n```",
            report.risk_level,
            report.risk_score,
            report.disposition,
            serde_json::to_string_pretty(&report).unwrap_or_default()
        ));
    }

    // ── Execute after user confirmation ───────────────────────────────
    let _ = emit_tool_progress(
        app,
        mission_id,
        session_id,
        call_id,
        format!(
            "*User confirmed execution: {} (score: {})*\n\n```{}\n{}\n```\n\n",
            report.risk_level, report.risk_score, shell_type, code
        ),
    );

    execute_script(
        app,
        &run_type,
        &shell_type,
        &code,
        &scoped_code,
        command_cwd,
        timeout_arg(args).unwrap_or(30),
        mounts,
        &workspace_dir,
        session_id,
        cancel,
    )
    .await
}

/// The required arguments per mode.
///
/// JSON Schema cannot express "required only in this branch", so the rule
/// lives here and the tool description repeats it: `direct` needs `code` plus
/// `timeout_seconds`; serve `start` needs `code` plus the explicit
/// `run_in_background: true` acknowledgement; serve `stop` needs `serve_id`;
/// serve `list` needs nothing. `timeout_seconds` is deliberately *not*
/// required for serve — a serve process runs until it is stopped, the turn
/// ends or the app exits.
pub(super) fn validate_args(run_type: &str, action: &str, args: &Value) -> Result<(), String> {
    let code = args["code"].as_str().unwrap_or("").trim();
    match (run_type, action) {
        ("serve", "stop") | ("serve", "list") => Ok(()),
        ("serve", _) => {
            // The flag is `run_shell`'s own acknowledgement that a serve start
            // is a detached process: `background_supported` keeps the generic
            // background wrapper away from it (see `llm_complete::background`),
            // so the value reaches this handler.
            if args["run_in_background"].as_bool() != Some(true) {
                return Err(
                    "Error: serve 'start' requires \"run_in_background\": true — a serve process \
                     is detached by definition (it runs until stopped, the turn ends or the app \
                     exits)."
                        .to_string(),
                );
            }
            if code.is_empty() {
                return Err(
                    "Error: serve 'start' requires a non-empty 'code' argument.".to_string()
                );
            }
            Ok(())
        }
        _ => {
            if code.is_empty() {
                return Err("Error: run_shell requires a non-empty 'code' argument.".to_string());
            }
            match timeout_arg(args) {
                Some(_) => Ok(()),
                None => Err(
                    "Error: run_type 'direct' requires 'timeout_seconds' (1-3600): the wall-clock \
                     budget for this run. Use run_type 'serve' for a long-lived process."
                        .to_string(),
                ),
            }
        }
    }
}

/// `timeout_seconds` as a usable budget, clamping out-of-range values.
fn timeout_arg(args: &Value) -> Option<u64> {
    args["timeout_seconds"]
        .as_u64()
        .or_else(|| {
            // Some models send "30" instead of 30.
            args["timeout_seconds"]
                .as_str()
                .and_then(|raw| raw.trim().parse().ok())
        })
        .map(|secs: u64| secs.clamp(1, 3600))
}

/// Appended to a `direct` timeout result. The tree is killed at the deadline,
/// so the model gets the partial output plus what it can do about it instead
/// of a bare failure it has no way forward from.
const DIRECT_TIMEOUT_ADVICE: &str = "It may already have changed files. Re-run with a larger \
timeout_seconds (max 3600), pass \"run_in_background\": true to let it finish as a background \
task, or use run_type \"serve\" for a long-lived process.";

/// Run (or serve) an authorised script. The auto-approved path and the
/// post-confirmation path both call this, so the two cannot drift apart.
#[allow(clippy::too_many_arguments)]
async fn execute_script(
    app: &AppHandle,
    run_type: &str,
    shell_type: &str,
    code: &str,
    scoped_code: &str,
    cwd: PathBuf,
    timeout_secs: u64,
    mounts: process::Mounts<'_>,
    workspace_dir: &Path,
    session_id: Option<&str>,
    cancel: Option<&std::sync::Arc<std::sync::atomic::AtomicBool>>,
) -> ToolResult {
    if run_type == "serve" {
        return ToolResult::report(
            serve::start(
            app,
            shell_type,
            code,
            scoped_code.to_string(),
            cwd,
            mounts,
            session_id.unwrap_or(""),
            )
            .await,
        );
    }

    let output = process::run_command_timed(
        shell_type.to_string(),
        scoped_code.to_string(),
        Some(cwd),
        timeout_secs,
        cancel.cloned(),
        mounts,
        DIRECT_TIMEOUT_ADVICE,
    )
    .await;
    maybe_save_script_hint(workspace_dir, code, output)
}

/// After the same script succeeds twice, suggest saving it to the library.
fn maybe_save_script_hint(workspace_dir: &Path, code: &str, output: ToolResult) -> ToolResult {
    // `failed()` rather than the `Error:` prefix: a command that exits non-zero
    // did not succeed whatever its stdout says, and suggesting "save this
    // script" for one that fails is the opposite of useful.
    if output.failed() {
        return output;
    }
    if scripts::note_successful_command(workspace_dir, code.trim()) == 2 {
        let mut hinted = output;
        hinted.push_str(
            "\n\nHint: this script has now succeeded twice — save it as \
             `./.data/scripts/<name>.ps1` (header `@description:` / `@usage:`) and call \
             `& ./.data/scripts/<name>.ps1` next time instead of rewriting it.",
        );
        return hinted;
    }
    output
}
