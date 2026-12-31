//! Executor for the built-in tools: argument parsing, the execution
//! paths and the dispatch table itself.

use super::*;

mod run_shell;
mod skill_read;

/// Everything one tool call needs, so a handler takes one context instead of a
/// dozen positional parameters. Borrowed for the duration of the call.
#[derive(Clone, Copy)]
pub(crate) struct ToolContext<'a> {
    pub app: &'a AppHandle,
    pub workspace_dir: &'a Path,
    pub mission_id: Option<&'a str>,
    pub session_id: Option<&'a str>,
    pub call_id: Option<&'a str>,
    pub active_skill_dirs: &'a [(String, PathBuf)],
    pub cancel: Option<&'a std::sync::Arc<std::sync::atomic::AtomicBool>>,
    pub working_dir: Option<&'a Path>,
}

pub(crate) async fn request_tool_confirmation(
    app: &AppHandle,
    // The chat session whose turn is asking. Emitted on the payload so the
    // frontend can route the dialog to the right conversation.
    session_id: Option<&str>,
    reason: String,
    cmd_type: String,
    code: String,
    confirm_kind: &'static str,
    requires_auth: &'static str,
    // The risk report this asker already emitted as `risk-assessment`, carried
    // inside the request so the dialog shows the score of *its own* command
    // and a reload can restore it.
    risk: Option<serde_json::Value>,
    // Cancel flag of the background task this call belongs to. A cancelled
    // task must not keep holding the (serialized) confirmation slot.
    cancel: Option<&std::sync::Arc<std::sync::atomic::AtomicBool>>,
    // `tool_call.id` of the call that is asking, so the inline allow/deny row
    // is created with the same id its progress events carry — otherwise the
    // parallel-round rework would leave a second, never settled row behind.
    call_id: Option<&str>,
) -> crate::ToolConfirmation {
    use std::sync::atomic::Ordering;

    // `confirm_kind` comes from `RiskLevel::confirm_kind()` and is matched
    // against the kinds the Tools panel persisted in
    // `auto_accept_confirm_kinds` — which may also hold the `"*"` wildcard
    // meaning "every kind". Compare case-insensitively and ignore stray
    // whitespace so hand-edited config.json values still match.
    let auto_accept_enabled = app
        .state::<crate::AppState>()
        .config
        .lock()
        .ok()
        .map(|config| {
            config.auto_accept_confirm_kinds.iter().any(|kind| {
                let kind = kind.trim();
                kind == "*" || kind.eq_ignore_ascii_case(confirm_kind)
            })
        })
        .unwrap_or(false);

    if auto_accept_enabled {
        // Leaves a trace in app.log so "the box is checked but the dialog still
        // pops up" can be diagnosed from the log instead of the source.
        crate::util::lock_recover(&app.state::<crate::AppState>().logger).log(
            "INFO",
            &format!(
                "Auto-accepted confirmation (kind: {}, type: {}) via auto_accept_confirm_kinds",
                confirm_kind, cmd_type
            ),
        );

        return crate::ToolConfirmation {
            confirmed: true,
            ..Default::default()
        };
    }

    // The conversation's one gate, held while the user decides: two asks of the
    // same chat queue instead of overwriting each other's slot (an approval and
    // a `todos ask` form share it, because the transcript shows one gate at a
    // time), and a background conversation never queues behind the dialog the
    // user happens to be looking at (its timeout would read as "the user said
    // no", with nothing on screen to say so). A request without a conversation
    // keeps its own unnamed slot.
    let state = app.state::<crate::AppState>();
    let gate_key = session_id.unwrap_or_default().to_string();
    let _confirm_guard = state.confirm.gate(&gate_key).await.lock_owned().await;

    // Unique id ties the frontend's confirm/deny response back to THIS pending
    // request, so a stale response cannot approve a different command.
    let request_id = format!("confirm-{}", uuid::Uuid::new_v4());

    // Register the reply slot *before* emitting, so an immediate click cannot
    // find an empty slot and be dropped.
    let (tx, rx) = tokio::sync::oneshot::channel::<crate::ToolConfirmation>();
    let payload = crate::events::ConfirmRequired {
        request_id: request_id.clone(),
        call_id: call_id.map(str::to_string),
        session_id: session_id.map(str::to_string),
        reason: reason.clone(),
        cmd_type: cmd_type.clone(),
        code: code.clone(),
        confirm_kind: confirm_kind.to_string(),
        requires_auth: requires_auth.to_string(),
        risk,
    };
    {
        // The payload is kept beside the sender: `get_pending_confirm` hands it
        // back after a webview reload.
        let stored = serde_json::to_value(&payload).unwrap_or(serde_json::Value::Null);
        crate::util::lock_recover(&state.confirm.sender).insert(
            gate_key.clone(),
            crate::ConfirmPending {
                request_id: request_id.clone(),
                session_id: gate_key.clone(),
                payload: stored,
                tx,
            },
        );
    }
    // One more conversation is blocked on the user: the menu bar badge and the
    // tooltip say so without the window being open.
    crate::note_gates(app);

    crate::events::emit(&app, crate::events::CONFIRM_REQUIRED, payload);

    let await_reply = async {
        match cancel {
            Some(flag) => {
                tokio::select! {
                    reply = rx => reply.ok(),
                    _ = async {
                        loop {
                            if flag.load(Ordering::SeqCst) {
                                break;
                            }
                            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                        }
                    } => None,
                }
            }
            None => rx.await.ok(),
        }
    };

    // How long the app waits for a human. Two minutes used to be the whole
    // story, and a card in a conversation the user was not looking at then
    // became a refusal nobody made. The wait now runs until the user answers or
    // the turn is stopped, with this ceiling as the last resort — the same
    // number as the `todos ask` form, so "how long the app waits for a person"
    // has one answer.
    let waited = tokio::time::timeout(
        std::time::Duration::from_secs(GATE_TIMEOUT_SECS),
        await_reply,
    )
    .await;
    let outcome = match waited {
        Ok(reply) => reply,
        Err(_) => {
            crate::util::lock_recover(&state.logger).log(
                "WARN",
                &format!(
                    "approval {} for '{}' reached the {GATE_TIMEOUT_SECS}s ceiling with no answer; the tool does not run",
                    request_id, gate_key
                ),
            );
            None
        }
    };

    // Drop our own slot entry (timeout / cancellation). A late click then hits
    // an unknown request id and is ignored by `confirm_command`.
    {
        let mut slots = crate::util::lock_recover(&state.confirm.sender);
        if matches!(slots.get(&gate_key), Some(pending) if pending.request_id == request_id) {
            slots.remove(&gate_key);
        }
    }
    // The wait is over (answered, timed out or cancelled) — recount. A reply
    // that already consumed the slot leaves the count where it was.
    crate::note_gates(app);

    // Tell the UI the wait is over (answered, timed out, or the turn was
    // cancelled) so a gate that is no longer backed by this slot closes itself.
    crate::events::emit(
        &app,
        crate::events::CONFIRM_CLOSED,
        crate::events::ConfirmClosed {
            request_id: request_id.clone(),
            session_id: session_id.map(str::to_string),
        },
    );

    outcome.unwrap_or(crate::ToolConfirmation {
        confirmed: false,
        // Nobody answered: `unanswered` is what keeps every caller from telling
        // the model "the user rejected it".
        unanswered: true,
        ..Default::default()
    })
}

/// Ceiling on an approval prompt nobody answers, in seconds.
///
/// It is not a "deny after N" timer: whatever ends the wait without an answer
/// is reported as `unanswered`, and the turn stops waiting for the user instead
/// of putting a decision in their mouth. Matches `todos::ASK_TIMEOUT_SECS`.
pub(crate) const GATE_TIMEOUT_SECS: u64 = 900;

/// The tail of every "the approval gate closed with nobody answering" result:
/// a gated command (`run_shell.rs`), an external agent (`agents/execution.rs`)
/// and an `mcp_self` server approval (`mcp_self.rs::gate_refusal`) all end with
/// these words, so the three cannot drift apart.
///
/// It replaced "say so, and ask the user before trying it again". That read as
/// an instruction to end the turn with a question, so a turn that was only
/// parked on an approval for its 15-minute ceiling looked finished. The model
/// is told the truth — nobody answered, and that is not a refusal — and what to
/// do next: carry on with the work that does not need the gated step and name
/// it as waiting for the user, so the task resumes when they are back.
pub(crate) const NO_ANSWER_GUIDANCE: &str =
    "the user is probably away; this is not a refusal. Continue with the work that does not need it, \
and say it is waiting for the user's approval so it can be retried when they are back.";

/// Hard cap on tool result text fed back into the LLM context. Huge outputs
/// (build logs, large file reads, broad searches) would otherwise flood the
/// context window, force an early compression pass, and invalidate the whole
/// prompt-cache prefix. Head+tail are kept so errors at the end of a log stay
/// visible; the model can always re-read a smaller range.
const TOOL_OUTPUT_HEAD_CHARS: usize = 6_000;
const TOOL_OUTPUT_TAIL_CHARS: usize = 2_000;

pub(crate) fn truncate_tool_output(output: String) -> String {
    truncate_tool_output_to(output, TOOL_OUTPUT_HEAD_CHARS + TOOL_OUTPUT_TAIL_CHARS)
}

/// The same cut at a caller-chosen budget, keeping 3:1 head over tail.
///
/// One result has a fixed cap; a *round* of parallel calls shares a budget the
/// engine hands down (`llm_complete::engine`), because four results at the
/// per-result cap are four times the context and every one of those characters
/// is appended text the provider has to prefill again.
pub(crate) fn truncate_tool_output_to(output: String, budget: usize) -> String {
    let total = output.chars().count();
    if total <= budget {
        return output;
    }
    let head_chars = budget.saturating_sub(budget / 4);
    let tail_chars = budget - head_chars;
    let head: String = output.chars().take(head_chars).collect();
    let tail: String = output
        .chars()
        .skip(total.saturating_sub(tail_chars))
        .collect();
    format!(
        "{head}\n\n...[truncated {} of {total} chars — output too large; narrow the command or read a smaller range]...\n\n{tail}",
        total - budget,
    )
}

/// Machine label rendered into the `run_shell` schema (`Windows 11
/// Professional 10.0.22631`, `Mac OS 15.3`, `Ubuntu 24.04`, …), so the model
/// knows which shell language to write without an extra prompt line. Cached
/// because `os_info::get()` probes the OS and the tool payload is rebuilt at
/// every request boundary.
pub(crate) fn machine_label() -> &'static str {
    static LABEL: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    LABEL.get_or_init(|| {
        let info = os_info::get();
        // Windows reports `Type::Windows` + a bare kernel version and keeps
        // the marketing name ("Windows 11 Pro") in `edition`; everywhere else
        // the type already is the name.
        let name = info
            .edition()
            .map(str::to_string)
            .filter(|edition| !edition.trim().is_empty())
            .unwrap_or_else(|| info.os_type().to_string());
        format!("{name} {}", info.version())
    })
}

/// Interpreter every `run_shell` call uses in this build, and the script
/// language the prompt tells the model to write. Both are the platform's own
/// choice (`platform::{RUN_SHELL_TYPE, RUN_SHELL_LANGUAGE}`): Windows builds run
/// PowerShell (`pwsh`, falling back to Windows PowerShell), Linux/macOS run bash.
pub(crate) use crate::platform::{RUN_SHELL_LANGUAGE, RUN_SHELL_TYPE};

/// Parse the `arguments` blob the model attached to a tool call.
///
/// Every handler indexes it by key (`args["path"]`), and the ones that find
/// nothing answer with their own "… is required". That made a malformed blob
/// indistinguishable from an omitted argument: the model was told a parameter
/// it had already written was missing, so it went looking for the wrong
/// problem and usually guessed wrong again. Naming the real defect is both
/// true and cheaper to recover from.
///
/// An empty blob is not an error: providers send `""` rather than `{}` for a
/// call that takes no arguments.
pub(crate) fn parse_tool_arguments(args_str: &str) -> Result<Value, String> {
    let trimmed = args_str.trim();
    if trimmed.is_empty() {
        return Ok(Value::Object(serde_json::Map::new()));
    }
    let parsed: Value = serde_json::from_str(trimmed).map_err(|err| {
        format!(
            "Error: tool arguments are not valid JSON: {err}. Send them again as one JSON \
             object. Received: {}",
            crate::util::truncate_with_ellipsis(trimmed, 300)
        )
    })?;
    if parsed.is_object() {
        return Ok(parsed);
    }
    // Parses, but not an object, so key lookup is Null whatever the handler
    // asks for — same dead end as broken JSON, different cause.
    let kind = match &parsed {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    };
    Err(format!(
        "Error: tool arguments must be a JSON object, got {kind}. Received: {}",
        crate::util::truncate_with_ellipsis(trimmed, 300)
    ))
}

pub async fn execute_tool(
    app: &AppHandle,
    name: &str,
    args_str: &str,
    workspace_dir: PathBuf,
    config: &crate::AppConfig,
    // The one skill root that self-evolution mode makes writable. It requires
    // automatic `.bak.N` backups before mutation. `None` = nothing outside the
    // workspace is writable.
    protected_skill_root: Option<&Path>,
    // Current autonomous mission identifier when executing inside a sub-agent.
    mission_id: Option<&str>,
    // Current chat session id (used by session-scoped helpers like the `todos` tool).
    session_id: Option<&str>,
    // `tool_call.id` of the call being executed. Progress events carry it so
    // the UI can apply them to that call's row when several run in parallel;
    // `None` keeps the legacy "newest running row" behaviour.
    call_id: Option<&str>,
    // Active skill directories accessible via skill_read tool (empty = tool not available).
    active_skill_dirs: &[(String, PathBuf)],
    // Cancel flag of the background task this call belongs to (`None` for a
    // normal foreground call). Only the long-running tools observe it.
    cancel: Option<&std::sync::Arc<std::sync::atomic::AtomicBool>>,
    // Working directory of the caller when it differs from the workspace root
    // (a sub-agent mission's task directory). Only process launches use it —
    // `file_actions` / memory / todos stay rooted at `workspace_dir`.
    working_dir: Option<&Path>,
) -> ToolResult {
    let args: Value = match parse_tool_arguments(args_str) {
        Ok(args) => args,
        Err(message) => return ToolResult::error(message),
    };
    // Plan mode's second gate (the first is `run_tool_call`): a sub-agent,
    // background task or plugin-bridge caller reaching the dispatcher directly
    // is refused the same way. The one write plan mode allows — the session's
    // plan file — is the `plan` arm below; its scratch-script exception
    // (`file_actions` write + a single `run_shell` script call inside
    // `.data/tmp/plan/<session_id>/`) needs the workspace and the session id.
    if config.plan_mode {
        if let Some(notice) = crate::plan::refusal(name, &args, &workspace_dir, session_id) {
            return ToolResult::error(notice);
        }
    }
    // The session's `#` sub-workspace, read once per `file_actions` call from
    // the session pin (`session_meta.sub_workspace`). Only the file tool is
    // confined: `run_shell`, memory, todos, skills and MCP keep working against
    // the workspace itself.
    let sandbox_root: Option<PathBuf> = if name == "file_actions" {
        session_id.and_then(|sid| {
            app.state::<crate::AppState>()
                .db
                .lock()
                .ok()
                .and_then(|db| crate::workspace::session_sandbox(&workspace_dir, &db, sid))
        })
    } else {
        None
    };
    let ctx = ToolContext {
        app,
        workspace_dir: &workspace_dir,
        mission_id,
        session_id,
        call_id,
        active_skill_dirs,
        cancel,
        working_dir,
    };

    // The two tools whose result *is* the payload — file text and process
    // output — decide their own verdict, so nothing downstream has to read the
    // first word of the output to guess. Every other tool answers with a
    // one-line report ("Wrote 12 lines to …", a JSON payload, "Timer set"),
    // where the `Error:` prefix is an accurate failure channel, and stays on the
    // text return below (`ToolResult::report`). Do not add a content tool to
    // that list.
    match name {
        "file_actions" => {
            return file_actions::handle_file_actions(
                app,
                &args,
                &workspace_dir,
                sandbox_root.as_deref(),
                protected_skill_root,
                mission_id,
                session_id,
                call_id,
                cancel,
            )
            .await
            .clipped_to_budget();
        }
        "run_shell" => {
            return run_shell::handle(&ctx, &args)
                .await
                .clipped_to_budget();
        }
        _ => {}
    }

    let tool_output = match name {
        "timer_set" => {
            let Some(session_id) = session_id else {
                return ToolResult::error(
                    "Error: timer_set is only available in an interactive chat session.",
                );
            };
            // Accept both a JSON number and a numeric string — some models send
            // "1800" instead of 1800.
            let delay_seconds = args["delay_seconds"]
                .as_u64()
                .or_else(|| {
                    args["delay_seconds"]
                        .as_str()
                        .and_then(|raw| raw.trim().parse().ok())
                });
            // `at` is a local wall-clock reading ('08:00', '2026-01-02 08:00');
            // an empty string is an absent `at`, not an error of its own —
            // `resolve_fire_at` then reports which form is missing.
            let at = args["at"]
                .as_str()
                .map(str::trim)
                .filter(|raw| !raw.is_empty());
            let message = args["message"].as_str().unwrap_or("");
            let label = args["label"].as_str().unwrap_or("");

            // Exactly one of the two scheduling forms; the error names the
            // accepted spellings so the model can correct itself.
            let fire_at =
                match crate::timer::resolve_fire_at(delay_seconds, at, chrono::Local::now()) {
                    Ok(fire_at) => fire_at,
                    Err(err) => return ToolResult::error(format!("Error: {err}")),
                };

            match crate::timer::schedule_at(app, session_id, fire_at, label, message) {
                Ok(entry) => {
                    // The progress line names the wait the way it was asked for:
                    // a duration for `delay_seconds`, a clock time for `at`.
                    let when = match delay_seconds {
                        Some(seconds) => crate::timer::format_delay(seconds),
                        None => format!(
                            "at {}{}",
                            crate::timer::format_fire_at(entry.fire_at),
                            at.map(|spec| format!(" ({spec})")).unwrap_or_default()
                        ),
                    };
                    let _ = emit_tool_progress(
                        app,
                        mission_id,
                        session_id,
                        call_id,
                        format!("*Timer set: {when}*\n\n```\n{}\n```\n", entry.message),
                    );
                    let payload = json!({
                        "timer_id": entry.id,
                        "delay_seconds": delay_seconds,
                        "at": at,
                        "fires_at": crate::timer::format_fire_at(entry.fire_at),
                        "remaining_seconds": entry.remaining_ms() / 1000,
                        "label": entry.label,
                        "message": entry.message,
                        "instructions": "The timer is armed — `fires_at` is the local time it fires at and `remaining_seconds` how long that is from now. If `fires_at` is not the time the user meant, cancel it with timer_cancel and arm it again (re-arming the same message returns the pending timer). Tell the user when it will fire, then END YOUR TURN. Do not wait, poll, or sleep. When the timer fires the app injects `message` into this session as a new user turn, so you resume with the full conversation history.",
                    });
                    serde_json::to_string_pretty(&payload).unwrap_or_else(|_| payload.to_string())
                }
                Err(err) => format!("Error: {err}"),
            }
        }
        "timer_list" => {
            let timers = app.state::<crate::timer::TimerRegistry>().list();
            let pending: Vec<Value> = timers
                .iter()
                .map(|entry| {
                    json!({
                        "timer_id": entry.id,
                        "label": entry.label,
                        "session_id": entry.session_id,
                        "fires_at": crate::timer::format_fire_at(entry.fire_at),
                        "remaining_seconds": entry.remaining_ms() / 1000,
                        "message": entry.message,
                        "is_current_session": Some(entry.session_id.as_str()) == session_id,
                    })
                })
                .collect();
            if pending.is_empty() {
                "No pending timers.".to_string()
            } else {
                serde_json::to_string_pretty(&json!({
                    "pending_timers": pending,
                    "count": pending.len(),
                }))
                .unwrap_or_else(|_| "[]".to_string())
            }
        }
        "timer_cancel" => {
            let timer_id = args["timer_id"].as_str().unwrap_or("").trim();
            if timer_id.is_empty() {
                return ToolResult::error("Error: 'timer_id' is required for timer_cancel.");
            }
            match crate::timer::cancel(app, timer_id) {
                Ok(entry) => {
                    let _ = emit_tool_progress(
                        app,
                        mission_id,
                        session_id,
                        call_id,
                        format!("*Timer cancelled: {}*\n", entry.label),
                    );
                    format!(
                        "Timer '{}' ({}) cancelled — it will no longer resume the conversation.",
                        entry.label, entry.id
                    )
                }
                Err(err) => format!("Error: {err}"),
            }
        }
        // Self-built MCP servers (self-evolution mode only). The tool writes the
        // script under `<workspace>/.data/mcp/`, registers it in the app-data
        // registry (which `file_actions` cannot reach) and starts the stdio
        // process. Re-checked here as well as in the schema, so a hand-crafted
        // call without the advertised capability is refused.
        "mcp_self" => {
            if !config.self_evolution_mode {
                return ToolResult::error(
                    "Error: mcp_self is only available in self-evolution mode.",
                );
            }
            // Authoring gate: the pointer block announces the manual, this makes
            // "announced" mean "read" for the one action that writes a server.
            if args["action"].as_str().unwrap_or("list") == "write" {
                // `FileLockRegistry` is a field of `AppState`, not a managed
                // state of its own: `app.state::<FileLockRegistry>()` panics
                // ("state() called before manage()") and takes the whole turn
                // down with it.
                let state = app.state::<crate::AppState>();
                let locks = &state.file_locks;
                if let Some(err) = crate::manuals::require_read(
                    locks,
                    session_id,
                    &workspace_dir,
                    crate::manuals::Manual::CreateMcpServer,
                ) {
                    return ToolResult::error(err);
                }
            }
            return ToolResult::report(
                self::mcp_self::handle(app, &args, &workspace_dir, session_id, cancel).await,
            );
        }
        "memory" => {
            memory::handle_memory_tool(
                app,
                &args,
                session_id,
                &workspace_dir,
                config,
                protected_skill_root,
                mission_id,
                active_skill_dirs,
                call_id,
            )
            .await
        }
        // The `todos` tool is a single action-based entry point (like
        // `file_actions`). Legacy per-action names are routed to the same
        // handler so chats continued from older sessions keep working. The
        // `ask` action blocks on the user's answers, so the turn's cancel
        // flag is threaded through (Stop must end the wait).
        "todos"
        | "todo_add"
        | "todo_update_status"
        | "todo_list"
        | "todo_clear_completed"
        | "todo_archive" => {
            todos::handle_todos_tool(app, name, &args, session_id, mission_id, call_id, cancel)
                .await
        }
        "calculator" => calculator::handle(&args),
        // Plan mode's one write: the conversation's plan file, written whole.
        // Outside plan mode a replayed or hand-made call is refused instead of
        // writing a stray file.
        "plan" => {
            if !config.plan_mode {
                "Error: the `plan` tool is only available in plan mode — turn the plan mode \
                 switch on for this conversation first."
                    .to_string()
            } else {
                crate::plan::handle_plan_tool(app, &args, &workspace_dir, session_id)
            }
        }
        // Research mode's report writer: the conversation's research report
        // file, written whole. Outside research mode a replayed or hand-made
        // call is refused instead of writing a stray file.
        "research" => {
            if !config.research_mode || config.plan_mode {
                "Error: the `research` tool is only available in research mode — turn the \
                 research mode switch on for this conversation first."
                    .to_string()
            } else {
                crate::research::handle_research_tool(app, &args, &workspace_dir, session_id)
            }
        }
        // The way back to this session's own compressed messages: the rows
        // stay in `history`, only the prompt replaced them with a summary.
        "history_recall" => history_recall::handle(app, &args, session_id),
        // Cross-session observation: the file guard publishes into the shared
        // activity feed, this reads it back.
        "session_activity" => session_activity::handle(app, &args, session_id),
        "skill_read" => skill_read::handle(&ctx, &args).await,
        // `run_cmd` was merged into `run_shell`. A call replayed from an older
        // transcript (or hallucinated from an old prompt) gets a pointer
        // instead of a bare "unknown tool".
        "run_cmd" => {
            return ToolResult::error(
                "Error: `run_cmd` has been merged into `run_shell` — pass the whole script as \
                 `\"code\"` (every run now goes through the fixed shell of this build).",
            )
        }
        "skill_merge" => {
            // Maintenance-only: the tool is advertised solely by the evolution
            // maintenance loop, and the mission id makes a hand-crafted call
            // from the main agent or a sub-agent fail instead of merging
            // skills behind the user's back.
            if mission_id != Some(crate::evolution_maintenance::MISSION_ID) {
                "Error: skill_merge is only available to the evolution maintenance turn."
                    .to_string()
            } else {
                skill_admin::handle_skill_merge(
                    app,
                    &args,
                    &workspace_dir,
                    config,
                    mission_id,
                    session_id,
                    call_id,
                )
            }
        }
        // Plugin system: the control tool and every manifest-declared
        // `plugin_<id>_<tool>` function. Marketing a plugin's own tools needs no
        // second dispatcher — `plugins::tool::handle` resolves the function name
        // against the workspace manifests and sends the request over the plugin
        // message bus.
        "plugin" => {
            crate::plugins::tool::handle(app, name, &args, mission_id, session_id, call_id).await
        }
        other if other.starts_with("plugin_") => {
            crate::plugins::tool::handle(app, other, &args, mission_id, session_id, call_id).await
        }
        _ => format!("Unknown tool: {}", name),
    };

    ToolResult::report(tool_output).clipped_to_budget()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A gate that closed with nobody answering must not read like an
    /// instruction to stop and ask the user: that wording ended turns that were
    /// only parked on an approval for the 15-minute ceiling.
    #[test]
    fn the_no_answer_guidance_keeps_the_turn_going() {
        assert_eq!(GATE_TIMEOUT_SECS, 900, "matches todos::ASK_TIMEOUT_SECS");
        assert!(NO_ANSWER_GUIDANCE.contains("not a refusal"));
        assert!(NO_ANSWER_GUIDANCE.contains("Continue with the work"));
        assert!(NO_ANSWER_GUIDANCE.contains("waiting for the user's approval"));
        assert!(!NO_ANSWER_GUIDANCE.contains("ask the user before"));
    }
}
