//! Silent evolution-maintenance turn.
//!
//! Clicking the empty-state smiley starts a maintenance pass: one bounded LLM
//! tool loop that tidies the workspace's long-term knowledge (self-evolution
//! skills, and memory across the `user`, `repo` and `evolution` scopes — noise
//! out, one entry per fact, one skill per subject). It is deliberately **not**
//! a chat turn:
//!
//! * it never writes chat history or a transcript row, so the empty state (and
//!   the napping face) stays visible while it runs;
//! * it emits its own `evolution-maintenance-state` events instead of the
//!   `chat-*` stream, so a maintenance `chat-done` can never close a real chat
//!   reply that happens to run at the same time;
//! * it owns a separate cancel flag (`AppState::evolution_maintenance`), so
//!   double-clicking the face stops only the maintenance. Starting a chat turn
//!   cancels it explicitly — the user's conversation always wins.
//!
//! Tools are hard-restricted to `memory`, `file_actions` and the
//! maintenance-only `skill_merge`. `file_actions` writes are limited to
//! auxiliary files inside the skills root (never `skill.md`, never
//! `.data/memory`, never `skills.status`); deletes and moves are refused, so
//! every skill rewrite goes through `skill_merge` and keeps a `.bak.N` copy.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tauri::{AppHandle, Manager, State};

use crate::llm_client::{
    apply_completion_token_limit, build_stream_client, sanitize_tool_pairs, stream_llm_request,
    upstream_request_headers, StreamOptions,
};
use crate::tools;
use crate::workspace;
use crate::AppConfig;
use crate::AppState;

/// Mission id passed to `execute_tool` while the maintenance loop runs.
///
/// It routes tool progress to `agent-task-tool` (no main-chat transcript row)
/// and is the dispatcher's guard for the maintenance-only `skill_merge` tool.
pub(crate) const MISSION_ID: &str = "evolution-maintenance";

/// Round / tool-call ceiling of one pass. Each round is cheap and silent, so
/// the ceiling is high; the 15-minute wall clock and the wrap-up notice are
/// what actually end a pass, and a pass that runs out of them still reports.
const MAX_ROUNDS: u32 = 100;
const MAX_TOOL_CALLS: u32 = 300;
const MAX_WALL_CLOCK: Duration = Duration::from_secs(15 * 60);
const MAX_COMPLETION_TOKENS: u32 = 8_192;
const MAX_SKILLS_IN_INVENTORY: usize = 40;
const MAX_INVENTORY_DESCRIPTION_CHARS: usize = 140;

/// Injected as a `user` message at the last request when the round / tool-call
/// budget is nearly spent. `tool_choice: "none"` then forces a final report
/// instead of another tool round — the pass ends with whatever is already
/// saved rather than as a failure.
const BUDGET_WRAP_UP_PROMPT: &str = "INTERNAL BUDGET NOTICE — the evolution maintenance pass has reached its round/tool budget. Do not call any more tools. Finish the current work with what is already saved and write the final report now: what was merged, archived or deleted, and what was deferred.";
const BUDGET_FALLBACK: &str = "Evolution maintenance reached its round/tool budget before writing a report. Completed merges are already saved; run it again to continue the rest.";

/// Tools the maintenance loop may actually execute. The model is advertised
/// exactly these; this list is the hard gate if it invents another name.
const ALLOWED_TOOLS: [&str; 3] = ["memory", "file_actions", "skill_merge"];

/// Hard ceiling of one pass, per kind of write.
///
/// The prompt already states these numbers ("handle at most 10 groups per
/// pass", "delete at most 40 entries per pass") and nothing enforced them: a
/// pass that ignored the instruction could merge away a whole skill tree in one
/// run. A ceiling is also what keeps a pass a *candidate* rather than a
/// rewrite — small enough to read in the report, and counted into the pass log
/// so the next pass can see what the previous one committed.
const MAX_MEMORY_ADDS_PER_PASS: u32 = 10;
const MAX_MEMORY_DELETES_PER_PASS: u32 = 40;
const MAX_MEMORY_CONSOLIDATIONS_PER_PASS: u32 = 10;
const MAX_SKILL_MERGES_PER_PASS: u32 = 10;

/// Passes over which the per-pass ceilings anneal from their start to their
/// floor.
const PASS_ANNEAL_PASSES: usize = 20;
/// The settled ceilings: once enough passes have run, a pass changes less.
const MIN_MEMORY_ADDS_PER_PASS: u32 = 4;
const MIN_MEMORY_DELETES_PER_PASS: u32 = 15;
const MIN_MEMORY_CONSOLIDATIONS_PER_PASS: u32 = 4;
const MIN_SKILL_MERGES_PER_PASS: u32 = 4;
/// One add per pass may be an exploration: a new hypothesis no inventory line
/// backs (flagged `exploration: true` on the `memory add` call).
const EXPLORATION_ADDS_PER_PASS: u32 = 1;

/// The per-pass ceilings in force for one pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PassLimits {
    memory_adds: u32,
    memory_deletes: u32,
    memory_consolidations: u32,
    skill_merges: u32,
    exploration_adds: u32,
}

/// Linearly anneal one ceiling from `start` (pass 0) to `floor` (pass
/// [`PASS_ANNEAL_PASSES`] and later).
fn anneal_ceiling(start: u32, floor: u32, completed: usize) -> u32 {
    let progress = (completed.min(PASS_ANNEAL_PASSES) as f64) / (PASS_ANNEAL_PASSES as f64);
    let value = start as f64 - (start.saturating_sub(floor) as f64) * progress;
    value.round() as u32
}

/// The ceilings after `completed` earlier passes: early passes get room to try
/// things, later ones tighten toward the floor — once the store is settled a
/// pass should change less, not more. One exploration slot is kept at every
/// level.
fn annealed_limits(completed: usize) -> PassLimits {
    PassLimits {
        memory_adds: anneal_ceiling(
            MAX_MEMORY_ADDS_PER_PASS,
            MIN_MEMORY_ADDS_PER_PASS,
            completed,
        ),
        memory_deletes: anneal_ceiling(
            MAX_MEMORY_DELETES_PER_PASS,
            MIN_MEMORY_DELETES_PER_PASS,
            completed,
        ),
        memory_consolidations: anneal_ceiling(
            MAX_MEMORY_CONSOLIDATIONS_PER_PASS,
            MIN_MEMORY_CONSOLIDATIONS_PER_PASS,
            completed,
        ),
        skill_merges: anneal_ceiling(
            MAX_SKILL_MERGES_PER_PASS,
            MIN_SKILL_MERGES_PER_PASS,
            completed,
        ),
        exploration_adds: EXPLORATION_ADDS_PER_PASS,
    }
}

/// How many passes have completed in this workspace, from the pass log. A
/// missing or unreadable log counts as zero — the start ceilings apply.
fn completed_passes(workspace_dir: &Path) -> usize {
    let Ok(raw) = fs::read_to_string(pass_log_path(workspace_dir)) else {
        return 0;
    };
    raw.lines()
        .filter(|line| {
            serde_json::from_str::<Value>(line)
                .ok()
                .and_then(|record| record["detail"].as_str().map(str::to_string))
                .map(|detail| detail.contains("outcome=completed"))
                .unwrap_or(false)
        })
        .count()
}

/// What one pass has already committed, by kind of write.
struct PassBudgets {
    limits: PassLimits,
    memory_adds: u32,
    memory_deletes: u32,
    memory_consolidations: u32,
    skill_merges: u32,
    exploration_adds: u32,
}

/// Kind of budgeted mutation committed during a maintenance pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BudgetKind {
    SkillMerge,
    ExplorationAdd,
    MemoryAdd,
    MemoryDelete,
    MemoryConsolidation,
}

impl PassBudgets {
    fn new(limits: PassLimits) -> Self {
        Self {
            limits,
            memory_adds: 0,
            memory_deletes: 0,
            memory_consolidations: 0,
            skill_merges: 0,
            exploration_adds: 0,
        }
    }

    /// Check whether a call fits within the pass ceiling **without** charging
    /// it yet; call [`Self::commit`] only after the tool succeeds so rejected
    /// or failed calls never burn budget.
    fn check(&self, name: &str, args: &str) -> Result<Option<BudgetKind>, String> {
        let parsed: Value = serde_json::from_str(args).unwrap_or_default();
        match name {
            "skill_merge" => {
                if self.skill_merges >= self.limits.skill_merges {
                    return Err(format!(
                        "Error: this pass has already merged {} skill groups. Report the remaining overlaps as deferred and finish the pass.",
                        self.limits.skill_merges
                    ));
                }
                Ok(Some(BudgetKind::SkillMerge))
            }
            "memory" => match parsed["action"].as_str().unwrap_or("") {
                "add" => {
                    // A conflict with empty content is a pure deletion, not an add.
                    let is_conflict_delete = parsed["conflict"].as_bool().unwrap_or(false)
                        && parsed["content"]
                            .as_str()
                            .map(|s| s.trim().is_empty())
                            .unwrap_or(true);
                    if is_conflict_delete {
                        if self.memory_deletes >= self.limits.memory_deletes {
                            return Err(format!(
                                "Error: this pass has already deleted {} memory entries. Report the rest as deferred and finish the pass.",
                                self.limits.memory_deletes
                            ));
                        }
                        return Ok(Some(BudgetKind::MemoryDelete));
                    }
                    if parsed["exploration"].as_bool().unwrap_or(false) {
                        if self.exploration_adds >= self.limits.exploration_adds {
                            return Err(format!(
                                "Error: this pass has already spent its {} exploration slot. Report the rest as deferred and finish the pass.",
                                self.limits.exploration_adds
                            ));
                        }
                        Ok(Some(BudgetKind::ExplorationAdd))
                    } else {
                        if self.memory_adds >= self.limits.memory_adds {
                            return Err(format!(
                                "Error: this pass has already written {} memory entries. Report the remaining merges as deferred and finish the pass.",
                                self.limits.memory_adds
                            ));
                        }
                        Ok(Some(BudgetKind::MemoryAdd))
                    }
                }
                "delete" => {
                    if self.memory_deletes >= self.limits.memory_deletes {
                        return Err(format!(
                            "Error: this pass has already deleted {} memory entries. Report the rest as deferred and finish the pass.",
                            self.limits.memory_deletes
                        ));
                    }
                    Ok(Some(BudgetKind::MemoryDelete))
                }
                "consolidate" if parsed["phase"].as_str().unwrap_or("") == "apply" => {
                    if self.memory_consolidations >= self.limits.memory_consolidations {
                        return Err(format!(
                            "Error: this pass has already archived {} clusters. Report the rest as deferred and finish the pass.",
                            self.limits.memory_consolidations
                        ));
                    }
                    Ok(Some(BudgetKind::MemoryConsolidation))
                }
                _ => Ok(None),
            },
            _ => Ok(None),
        }
    }

    fn commit(&mut self, kind: BudgetKind) {
        match kind {
            BudgetKind::SkillMerge => self.skill_merges += 1,
            BudgetKind::ExplorationAdd => self.exploration_adds += 1,
            BudgetKind::MemoryAdd => self.memory_adds += 1,
            BudgetKind::MemoryDelete => self.memory_deletes += 1,
            BudgetKind::MemoryConsolidation => self.memory_consolidations += 1,
        }
    }

    /// Check and immediately charge one call (used by tests).
    #[cfg(test)]
    fn admit(&mut self, name: &str, args: &str) -> Result<(), String> {
        if let Some(kind) = self.check(name, args)? {
            self.commit(kind);
        }
        Ok(())
    }

    /// One-line summary of what the pass committed.
    fn summary(&self) -> String {
        let mut summary = format!(
            "memory_adds={} memory_deletes={} consolidations={} skill_merges={}",
            self.memory_adds,
            self.memory_deletes,
            self.memory_consolidations,
            self.skill_merges
        );
        if self.exploration_adds > 0 {
            summary.push_str(&format!(" exploration_adds={}", self.exploration_adds));
        }
        summary
    }
}

/// Where the pass log lives (`<workspace>/.data/evolution/passes.jsonl`).
///
/// One line per pass, appended: what it committed, how long it took and how it
/// ended. It is the audit trail a pass cannot rewrite — the report the model
/// writes is prose, this is the count.
fn pass_log_path(workspace_dir: &Path) -> std::path::PathBuf {
    crate::workspace::evolution_state_root(workspace_dir).join("passes.jsonl")
}

/// Append one pass record. Best-effort like every other trace write.
fn append_pass_record(workspace_dir: &Path, line: &str) {
    use std::io::Write;
    let path = pass_log_path(workspace_dir);
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(&path) else {
        return;
    };
    let record = json!({
        "at": chrono::Utc::now().to_rfc3339(),
        "detail": line,
    });
    let _ = writeln!(file, "{}", record);
}

/// True when the next request must be the wrap-up request: the last round,
/// fewer than two tool calls left in the budget, or the wall clock nearly spent.
/// The time clause matters because a pass has 15 minutes: without it, a long
/// pass would end as a timeout error after saving work it never reported.
fn budget_is_low(round: u32, tool_calls: u32, elapsed: Duration) -> bool {
    round >= MAX_ROUNDS
        || tool_calls.saturating_add(2) >= MAX_TOOL_CALLS
        || elapsed >= MAX_WALL_CLOCK.mul_f32(0.8)
}

/// Status phase announced while a tool is running. `None` for a tool the
/// maintenance turn does not allow, so the previous phase stays on screen.
fn phase_for_tool(name: &str) -> Option<&'static str> {
    match name {
        "skill_merge" => Some("skills"),
        "memory" => Some("memory"),
        "file_actions" => Some("files"),
        _ => None,
    }
}

/// Announce live progress on the same event stream the face listens to.
///
/// `running: true` keeps the face napping; `phase`, `round` and `toolCalls`
/// drive the two-line status block that replaces the empty-state greeting
/// while the pass runs. The terminal event (`running: false`) restores it.
fn emit_progress(app: &AppHandle, phase: &str, round: u32, tool_calls: u32) {
    crate::events::emit(
        &app,
        crate::events::EVOLUTION_MAINTENANCE_STATE,
        crate::events::EvolutionMaintenanceState {
            running: true,
            phase: Some(phase.to_string()),
            round: Some(round),
            tool_calls: Some(tool_calls),
            outcome: None,
            summary: None,
            error: None,
        },
    );
}

/// Save a resume note into the evolution memory before a partial pass ends.
///
/// The note is a normal evolution entry with a stable key, so the next pass
/// reads it from its inventory and continues instead of starting over. It is
/// excluded from consolidation plans and cannot be deleted by the `memory`
/// tool (see `memory::MAINTENANCE_PROGRESS_KEY`).
#[allow(clippy::too_many_arguments)]
fn record_progress(
    state: &AppState,
    workspace_dir: &Path,
    reason: &str,
    round: u32,
    tool_calls_count: u32,
    total_tokens: u32,
    started: Instant,
    working_memory: &[Value],
    budgets: &PassBudgets,
) {
    let activity = summarize_recent_activity(working_memory);
    let content = format!(
        "Evolution maintenance was interrupted before completion.\n\
         Reason: {reason}\n\
         Stopped at round {round}, tool_calls={tool_calls_count}, tokens={total_tokens}, elapsed={}s.\n\n\
         {activity}\n\n\
         Resume instructions: verify the current skills and evolution memory, then continue the \
         deferred skill merges and memory clusters. Do not redo work that is already saved. Do not \
         archive or delete this entry; it is the resume note.",
        started.elapsed().as_secs()
    );
    let tags = vec![
        "evolution-maintenance".to_string(),
        "progress".to_string(),
        "resume".to_string(),
    ];
    match save_progress_entry(workspace_dir, &content, &tags) {
        Ok(()) => log(
            state,
            "INFO",
            format!("evolution maintenance progress saved: {reason}"),
        ),
        Err(error) => log(
            state,
            "WARN",
            format!("failed to save evolution maintenance progress: {error}"),
        ),
    }
    append_pass_record(
        workspace_dir,
        &format!(
            "outcome={reason} round={round} tool_calls={tool_calls_count} tokens={total_tokens} elapsed={}s {}",
            started.elapsed().as_secs(),
            budgets.summary()
        ),
    );
}

/// Write the resume note into the evolution memory. Kept separate from
/// `record_progress` so the persistence path is testable without a Tauri
/// `AppState`.
fn save_progress_entry(workspace_dir: &Path, content: &str, tags: &[String]) -> Result<(), String> {
    crate::tools::memory::upsert_evolution_entry(
        workspace_dir,
        crate::tools::memory::MAINTENANCE_PROGRESS_KEY,
        content,
        "Evolution maintenance progress (resume note)",
        "maintenance",
        Some(5),
        false,
        tags,
        false,
    )
    .map(|_| ())
}

/// Remove the resume note after a completed pass.
fn clear_progress(state: &AppState, workspace_dir: &Path) {
    if crate::tools::memory::clear_evolution_entry(
        workspace_dir,
        crate::tools::memory::MAINTENANCE_PROGRESS_KEY,
    ) {
        log(state, "INFO", "evolution maintenance progress cleared");
    }
}

fn summarize_recent_activity(working_memory: &[Value]) -> String {
    let mut calls: Vec<String> = Vec::new();
    for message in working_memory.iter().rev() {
        if let Some(tool_calls) = message["tool_calls"].as_array() {
            for call in tool_calls.iter().rev() {
                let name = call["function"]["name"].as_str().unwrap_or("?");
                let args = call["function"]["arguments"].as_str().unwrap_or("");
                calls.push(format!("- {name}: {}", clip(args, 180)));
                if calls.len() >= 8 {
                    break;
                }
            }
        }
        if calls.len() >= 8 {
            break;
        }
    }
    if calls.is_empty() {
        return "No tool calls had completed before the stop.".to_string();
    }
    calls.reverse();
    format!("Recent tool activity (oldest first):\n{}", calls.join("\n"))
}

/// Record the resume note and return the `stopped` sentinel used by the task's
/// terminal handler.
#[allow(clippy::too_many_arguments)]
fn stopped_with_progress(
    state: &AppState,
    workspace_dir: &Path,
    round: u32,
    tool_calls_count: u32,
    total_tokens: u32,
    started: Instant,
    working_memory: &[Value],
    budgets: &PassBudgets,
) -> Result<String, String> {
    record_progress(
        state,
        workspace_dir,
        "stopped by user",
        round,
        tool_calls_count,
        total_tokens,
        started,
        working_memory,
        budgets,
    );
    Ok("stopped".to_string())
}

/// RAII slot release: a panic or an early return can never leave the face
/// napping forever with a stale "running" state.
struct SlotGuard<'a>(&'a Mutex<Option<Arc<AtomicBool>>>);

impl Drop for SlotGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut slot) = self.0.lock() {
            *slot = None;
        }
    }
}

fn log(state: &AppState, level: &str, message: impl Into<String>) {
    if let Ok(logger) = state.logger.lock() {
        logger.log(level, &message.into());
    }
}

/// Cancel a running maintenance pass (used by a chat turn, a workspace switch
/// and turning self-evolution mode off).
pub(crate) fn cancel(state: &AppState) {
    if let Ok(slot) = state.evolution_maintenance.lock() {
        if let Some(flag) = slot.as_ref() {
            flag.store(true, Ordering::SeqCst);
        }
    }
}

/// Start a maintenance pass. Returns immediately; progress and the outcome
/// arrive through `evolution-maintenance-state`.
pub(crate) fn start_evolution_maintenance(
    app: AppHandle,
    state: State<'_, AppState>,
    model_override: Option<String>,
) -> Result<(), String> {
    let config = crate::util::lock_recover(&state.config).clone();
    if !config.self_evolution_mode {
        return Err(
            "Self-evolution mode is off. Enable it in Settings → Workspace first.".to_string(),
        );
    }
    if !config.effective_tools().iter().any(|tool| tool == "memory") {
        return Err(
            "The memory tool is disabled. Enable self-evolution mode (it forces memory on) and try again."
                .to_string(),
        );
    }
    if state.turns.any() {
        return Err(
            "A chat turn is running. Finish or stop it before consolidating memory.".to_string(),
        );
    }

    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut slot = crate::util::lock_recover(&state.evolution_maintenance);
        if slot.is_some() {
            return Err("Evolution maintenance is already running.".to_string());
        }
        *slot = Some(cancel.clone());
    }

    crate::events::emit(
        &app,
        crate::events::EVOLUTION_MAINTENANCE_STATE,
        crate::events::EvolutionMaintenanceState {
            running: true,
            phase: Some("inventory".to_string()),
            round: Some(1),
            tool_calls: Some(0),
            outcome: None,
            summary: None,
            error: None,
        },
    );

    let app_for_task = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = app_for_task.state::<AppState>();
        let slot_guard = SlotGuard(&state.evolution_maintenance);
        let sleep_guard = app_for_task
            .state::<crate::tools::timer::SleepLock>()
            .acquire();

        let result = run_inner(&app_for_task, &state, config, model_override, cancel).await;

        drop(sleep_guard);
        // Release the slot before announcing the outcome: a reloaded webview
        // that asks for the state must not see a finished run as "running".
        drop(slot_guard);

        let payload = match result {
            Ok(summary) if summary == "stopped" => {
                log(&state, "INFO", "evolution maintenance stopped by user");
                crate::events::EvolutionMaintenanceState {
                    running: false,
                    phase: None,
                    round: None,
                    tool_calls: None,
                    outcome: Some("stopped".to_string()),
                    summary: None,
                    error: None,
                }
            }
            Ok(summary) => {
                log(
                    &state,
                    "INFO",
                    format!(
                        "evolution maintenance finished: {}",
                        clip(&summary, 500)
                    ),
                );
                crate::events::EvolutionMaintenanceState {
                    running: false,
                    phase: None,
                    round: None,
                    tool_calls: None,
                    outcome: Some("done".to_string()),
                    summary: Some(summary),
                    error: None,
                }
            }
            Err(error) => {
                log(
                    &state,
                    "WARN",
                    format!("evolution maintenance failed: {error}"),
                );
                crate::events::EvolutionMaintenanceState {
                    running: false,
                    phase: None,
                    round: None,
                    tool_calls: None,
                    outcome: Some("error".to_string()),
                    summary: None,
                    error: Some(error),
                }
            }
        };
        crate::events::emit(&app_for_task, crate::events::EVOLUTION_MAINTENANCE_STATE, payload);
    });

    Ok(())
}

/// Stop the maintenance pass that is currently running (double-click on the
/// napping face).
pub(crate) fn stop_evolution_maintenance(state: State<'_, AppState>) {
    cancel(&state);
}

/// Whether a maintenance pass is currently running. A webview reload loses the
/// in-flight invoke, so the UI asks this on mount and restores the napping
/// state instead of showing an idle face over a running pass.
pub(crate) fn get_evolution_maintenance_state(state: State<'_, AppState>) -> bool {
    state
        .evolution_maintenance
        .lock()
        .map(|slot| slot.is_some())
        .unwrap_or(false)
}

async fn run_inner(
    app: &AppHandle,
    state: &AppState,
    config: AppConfig,
    model_override: Option<String>,
    cancel: Arc<AtomicBool>,
) -> Result<String, String> {
    let workspace_dir = crate::util::lock_recover(&state.workspace_dir).clone();
    let skills_root = workspace::skills_root(&workspace_dir);
    let model = model_override
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| config.model.clone());
    // Provider profiles decide the endpoint from the model (Settings → API).
    let endpoint = config.endpoint_for(&model);

    let skill_usage = {
        let db = crate::db::lock_db(state);
        crate::db::skill_usage(&db)
    };
    let (inventory, shown_reviews) = build_inventory_with_reviews(&workspace_dir, &skill_usage);
    let system_prompt = build_system_prompt(&workspace_dir);

    // `session` notes live in `AppState` and this pass runs under its own
    // session id, so the model can never reach them: the nap drops the progress
    // ones here, deterministically, and says so in the opening inventory.
    let pruned_session = crate::tools::memory::prune_session_noise(state);
    if !pruned_session.is_empty() {
        log(
            state,
            "INFO",
            format!(
                "evolution maintenance pruned {} session note(s): {}",
                pruned_session.len(),
                clip(&pruned_session.join(", "), 300)
            ),
        );
    }
    let session_line = if pruned_session.is_empty() {
        String::new()
    } else {
        format!(
            "\n\nSession notes: the app already forgot {} progress note(s) in the session scope.",
            pruned_session.len()
        )
    };
    let initial_user =
        format!("Run the maintenance pass now.\n\nInitial inventory:\n{inventory}{session_line}");

    let mut working_memory: Vec<Value> = vec![json!({
        "role": "user",
        "content": initial_user,
    })];

    let mut tools_list = tools::get_all_tools(
        &["memory".to_string(), "file_actions".to_string()],
        true,
        false,
        false, // the maintenance loop never prepends a memory hint
    );
    tools_list.push(tools::skill_admin::merge_tool_definition());

    let url = crate::providers::resolve(
        &model,
        endpoint.base_url,
        crate::providers::provider_override(&config, &model),
    )
    .chat_completions_url(endpoint.base_url);
    let client = build_stream_client()?;
    let headers = upstream_request_headers(&config, MISSION_ID);
    let started = Instant::now();
    let mut total_tokens: u32 = 0;
    let mut tool_calls_count: u32 = 0;
    let mut budget_wrap_up_sent = false;
    let mut phase = "inventory";
    // What this pass has committed so far, against the per-kind ceilings in
    // `PassBudgets` — stated in the prompt, enforced here.
    // The ceilings anneal with the number of completed passes in this
    // workspace (read from the pass log), so a settled store changes less.
    let limits = annealed_limits(completed_passes(&workspace_dir));
    let mut budgets = PassBudgets::new(limits);

    log(
        state,
        "INFO",
        format!(
            "evolution maintenance started: workspace={}, model={}",
            workspace_dir.display(),
            model
        ),
    );

    for round in 1..=MAX_ROUNDS {
        if cancel.load(Ordering::SeqCst) {
            return stopped_with_progress(
                state,
                &workspace_dir,
                round,
                tool_calls_count,
                total_tokens,
                started,
                &working_memory,
                &budgets,
            );
        }
        if started.elapsed() > MAX_WALL_CLOCK {
            record_progress(
                state,
                &workspace_dir,
                "timed out",
                round,
                tool_calls_count,
                total_tokens,
                started,
                &working_memory,
                &budgets,
            );
            return Err(format!(
                "Evolution maintenance timed out after {} minutes without finishing.",
                MAX_WALL_CLOCK.as_secs() / 60
            ));
        }

        // Reserve the last request for a report: once the round or tool-call
        // budget is nearly spent, append the budget notice and force
        // `tool_choice: "none"`. The pass then ends with a summary (and any
        // work already saved) instead of a "failed after N rounds" error.
        let budget_low = budget_is_low(round, tool_calls_count, started.elapsed());
        if budget_low {
            phase = "wrap_up";
        }
        emit_progress(app, phase, round, tool_calls_count);
        if budget_low && !budget_wrap_up_sent {
            working_memory.push(json!({
                "role": "user",
                "content": BUDGET_WRAP_UP_PROMPT,
            }));
            budget_wrap_up_sent = true;
            log(
                state,
                "INFO",
                format!(
                    "evolution maintenance budget low: wrap-up request at round {round}, tool_calls={tool_calls_count}"
                ),
            );
        }

        let mut messages = vec![json!({
            "role": "system",
            "content": system_prompt,
        })];
        messages.extend(working_memory.iter().cloned());
        sanitize_tool_pairs(&mut messages);

        let mut req_body = json!({
            "model": model,
            "messages": messages,
            "stream": true,
            "stream_options": { "include_usage": true },
        });
        apply_completion_token_limit(
            &mut req_body,
            Some(MAX_COMPLETION_TOKENS),
            Some(MAX_COMPLETION_TOKENS),
        );
        if let Some(temp) = config.model_settings.temperature {
            req_body["temperature"] = json!(temp);
        }
        crate::providers::apply_reasoning_config(&mut req_body, &config, &model, endpoint.base_url);
        req_body["tools"] = json!(tools_list);
        req_body["tool_choice"] = json!(if budget_low { "none" } else { "auto" });

        log(
            state,
            "INFO",
            format!(
                "evolution maintenance round {round}: messages={}, tools={}, tool_calls_so_far={}",
                working_memory.len() + 1,
                tools_list.len(),
                tool_calls_count
            ),
        );

        let stream_result = stream_llm_request(
            app,
            &client,
            &url,
            endpoint.api_key,
            req_body,
            &cancel,
            StreamOptions {
                // Never emitted (`emit_tokens: false`), but the field is
                // mandatory for every request built by this helper.
                token_event: crate::events::EVOLUTION_MAINTENANCE_TOKEN,
                task_id: None,
                // The maintenance pass is silent: it emits its own
                // `evolution-maintenance-*` events, never chat events.
                session_id: None,
                turn_id: None,
                reasoning_event: None,
                route: None,
                emit_usage: false,
                emit_tokens: false,
                emit_errors: false,
                usage_max_tokens: None,
                headers: &headers,
                progress: None,
            },
        )
        .await;

        let result = match stream_result {
            Ok(result) => result,
            Err(error) => {
                if cancel.load(Ordering::SeqCst) {
                    return stopped_with_progress(
                        state,
                        &workspace_dir,
                        round,
                        tool_calls_count,
                        total_tokens,
                        started,
                        &working_memory,
                        &budgets,
                    );
                }
                if budget_low {
                    record_progress(
                        state,
                        &workspace_dir,
                        "budget exhausted",
                        round,
                        tool_calls_count,
                        total_tokens,
                        started,
                        &working_memory,
                        &budgets,
                    );
                    log(
                        state,
                        "WARN",
                        format!("evolution maintenance wrap-up request failed: {error}"),
                    );
                    return Ok(BUDGET_FALLBACK.to_string());
                }
                record_progress(
                    state,
                    &workspace_dir,
                    "upstream error",
                    round,
                    tool_calls_count,
                    total_tokens,
                    started,
                    &working_memory,
                    &budgets,
                );
                return Err(error);
            }
        };
        total_tokens = total_tokens
            .saturating_add(result.prompt_tokens)
            .saturating_add(result.completion_tokens);

        if result.finish_reason == "cancelled" || cancel.load(Ordering::SeqCst) {
            return stopped_with_progress(
                state,
                &workspace_dir,
                round,
                tool_calls_count,
                total_tokens,
                started,
                &working_memory,
                &budgets,
            );
        }

        if result.tool_calls.is_empty() {
            let answer = result.content.trim().to_string();
            if !answer.is_empty() {
                working_memory.push(json!({ "role": "assistant", "content": answer }));
            }
            log(
                state,
                "INFO",
                format!(
                    "evolution maintenance finished: rounds={round}, tool_calls={tool_calls_count}, tokens={total_tokens}"
                ),
            );
            if budget_low {
                record_progress(
                    state,
                    &workspace_dir,
                    "budget exhausted",
                    round,
                    tool_calls_count,
                    total_tokens,
                    started,
                    &working_memory,
                    &budgets,
                );
            } else {
                clear_progress(state, &workspace_dir);
                let remaining_reviews = if shown_reviews.is_empty() {
                    crate::tools::memory::pending_review_count(&workspace_dir)
                } else {
                    crate::tools::memory::remove_reviews(&workspace_dir, &shown_reviews);
                    crate::tools::memory::pending_review_count(&workspace_dir)
                };
                let outcome_label = if remaining_reviews > 0 {
                    "partial"
                } else {
                    "completed"
                };
                append_pass_record(
                    &workspace_dir,
                    &format!(
                        "outcome={outcome_label} round={round} tool_calls={tool_calls_count} tokens={total_tokens} elapsed={}s remaining_reviews={remaining_reviews} {}",
                        started.elapsed().as_secs(),
                        budgets.summary()
                    ),
                );
            }
            return Ok(if answer.is_empty() {
                if budget_low {
                    BUDGET_FALLBACK.to_string()
                } else {
                    "Evolution maintenance finished without a report.".to_string()
                }
            } else {
                answer
            });
        }

        if budget_low {
            // A gateway that ignored `tool_choice: "none"` must not start new
            // work at the very end of the pass.
            log(
                state,
                "WARN",
                format!(
                    "evolution maintenance wrap-up returned {} tool call(s); ignoring them",
                    result.tool_calls.len()
                ),
            );
            record_progress(
                state,
                &workspace_dir,
                "budget exhausted",
                round,
                tool_calls_count,
                total_tokens,
                started,
                &working_memory,
                &budgets,
            );
            return Ok(BUDGET_FALLBACK.to_string());
        }

        let assistant_tool_calls: Vec<Value> = result
            .tool_calls
            .iter()
            .map(|(id, name, args)| {
                json!({
                    "id": id,
                    "type": "function",
                    "function": { "name": name, "arguments": args },
                })
            })
            .collect();
        let assistant_content = if result.content.trim().is_empty() {
            Value::Null
        } else {
            Value::String(result.content.clone())
        };
        let mut assistant_message = json!({
            "role": "assistant",
            "content": assistant_content,
            "tool_calls": assistant_tool_calls,
        });
        if !result.reasoning_content.is_empty() {
            assistant_message["reasoning_content"] = json!(result.reasoning_content.as_str());
        }
        working_memory.push(assistant_message);

        let mut budget_hit = false;
        for (id, name, args) in &result.tool_calls {
            if cancel.load(Ordering::SeqCst) {
                return stopped_with_progress(
                    state,
                    &workspace_dir,
                    round,
                    tool_calls_count,
                    total_tokens,
                    started,
                    &working_memory,
                    &budgets,
                );
            }
            if tool_calls_count >= MAX_TOOL_CALLS {
                budget_hit = true;
                working_memory.push(json!({
                    "role": "tool",
                    "tool_call_id": id,
                    "content": "Error: tool-call budget exhausted; do not call more tools. Write the final report now.",
                }));
                continue;
            }
            tool_calls_count = tool_calls_count.saturating_add(1);
            if let Some(next_phase) = phase_for_tool(name) {
                phase = next_phase;
                emit_progress(app, phase, round, tool_calls_count);
            }

            let budget_kind = if ALLOWED_TOOLS.contains(&name.as_str()) {
                match budgets.check(name, args) {
                    Ok(kind) => Some(kind),
                    Err(notice) => {
                        let tool_result = crate::tools::ToolResult::error(notice);
                        log(
                            state,
                            "INFO",
                            format!(
                                "evolution maintenance tool {tool_calls_count}: {name} → {}",
                                clip(&tool_result.text, 300)
                            ),
                        );
                        working_memory.push(json!({
                            "role": "tool",
                            "tool_call_id": id,
                            "content": tool_result.text,
                        }));
                        continue;
                    }
                }
            } else {
                None
            };

            let tool_result = if !ALLOWED_TOOLS.contains(&name.as_str()) {
                crate::tools::ToolResult::error(format!(
                    "Error: tool '{name}' is not available in the evolution maintenance turn. Use memory, file_actions or skill_merge."
                ))
            } else if name == "file_actions" {
                match file_action_guard(&workspace_dir, &skills_root, args) {
                    Ok(()) => {
                        tools::execute_tool(
                            app,
                            name,
                            args,
                            workspace_dir.clone(),
                            &config,
                            Some(skills_root.as_path()),
                            Some(MISSION_ID),
                            Some(MISSION_ID),
                            None,
                            &[],
                            Some(&cancel),
                            None,
                        )
                        .await
                    }
                    Err(error) => crate::tools::ToolResult::error(error),
                }
            } else {
                tools::execute_tool(
                    app,
                    name,
                    args,
                    workspace_dir.clone(),
                    &config,
                    Some(skills_root.as_path()),
                    Some(MISSION_ID),
                    Some(MISSION_ID),
                    None,
                    &[],
                    Some(&cancel),
                    None,
                )
                .await
            };
            // Charge the budget only when the mutation actually succeeded.
            if let Some(Some(kind)) = budget_kind {
                let failed = tool_result.is_error
                    || tool_result.text.trim_start().starts_with("Error:")
                    || tool_result.text.trim_start().starts_with("No evolution memory")
                    || tool_result.text.trim_start().starts_with("The evolution-maintenance progress entry");
                if !failed {
                    budgets.commit(kind);
                }
            }

            log(
                state,
                "INFO",
                format!(
                    "evolution maintenance tool {tool_calls_count}: {name} → {}",
                    clip(&tool_result.text, 300)
                ),
            );
            working_memory.push(json!({
                "role": "tool",
                "tool_call_id": id,
                "content": tool_result.text,
            }));
        }

        if budget_hit {
            // The next iteration sees `budget_low` and sends the wrap-up
            // request; the tool-call round is already answered, so the message
            // sequence stays valid.
            continue;
        }
    }

    record_progress(
        state,
        &workspace_dir,
        "budget exhausted",
        MAX_ROUNDS,
        tool_calls_count,
        total_tokens,
        started,
        &working_memory,
        &budgets,
    );
    Ok(BUDGET_FALLBACK.to_string())
}

/// Hard restrictions on `file_actions` inside the maintenance turn:
///
/// * read-only actions are free;
/// * `write` / `patch` / `mkdir` may only touch auxiliary files inside the
///   skills root — `skill.md` itself is reserved for `skill_merge`, and the
///   memory store / status file belong to the `memory` tool;
/// * `delete` / `rename` / `move` are refused outright (skill folders are
///   retired by `skill_merge`, which validates the source and keeps a backup).
fn file_action_guard(
    workspace_dir: &Path,
    skills_root: &Path,
    args_str: &str,
) -> Result<(), String> {
    let args: Value = serde_json::from_str(args_str).unwrap_or_default();
    let action = args["action"].as_str().unwrap_or("");
    match action {
        "read" | "list" | "search" | "diff" => Ok(()),
        "write" | "patch" | "mkdir" => {
            let path = args["path"].as_str().unwrap_or("").trim();
            if path.is_empty() {
                return Err("Error: 'path' is required.".to_string());
            }
            let resolved = crate::tools::resolve_safe_path(workspace_dir, path)?;
            let canonical_skills = skills_root
                .canonicalize()
                .unwrap_or_else(|_| skills_root.to_path_buf());
            if !resolved.starts_with(&canonical_skills) && !resolved.starts_with(skills_root) {
                return Err(format!(
                    "Error: evolution maintenance may only write inside the skills root ({}). \
                     Use the memory tool for memory and skill_merge for skills.",
                    skills_root.display()
                ));
            }
            if action != "mkdir"
                && resolved
                    .file_name()
                    .and_then(|name| name.to_str())
                    .map(|name| name.eq_ignore_ascii_case("skill.md"))
                    .unwrap_or(false)
            {
                return Err(
                    "Error: write/patch of a skill.md is reserved for skill_merge, which validates \
                     the source and keeps a backup."
                        .to_string(),
                );
            }
            Ok(())
        }
        "delete" | "rename" | "move" => Err(format!(
            "Error: '{action}' is disabled during evolution maintenance. Retire a skill folder \
             with skill_merge, which validates the source and keeps a .bak.N copy."
        )),
        other => Err(format!(
            "Error: file_actions action '{other}' is not available during evolution maintenance."
        )),
    }
}

fn build_system_prompt(workspace_dir: &Path) -> String {
    let skills_root = workspace::skills_root(workspace_dir);
    let status_path = workspace::skills_status_path(workspace_dir);
    let memory_root = workspace::memory_root(workspace_dir);
    let limits = annealed_limits(completed_passes(workspace_dir));
    let adds = limits.memory_adds;
    let deletes = limits.memory_deletes;
    let consolidations = limits.memory_consolidations;
    let merges = limits.skill_merges;
    format!(
        "You are the workspace evolution maintainer of Rabbit Chat Studio. This is a background maintenance \
         pass, not a conversation: the user is not present, nobody will answer a question, and \
         your work is applied directly to the workspace. Work autonomously and finish with a \
         short report.\n\n\
         Workspace: {workspace}\n\
         Skills root: {skills}\n\
         Skill status: {status}\n\
         Evolution memory: {memory}\n\n\
         You have exactly three tools: `memory`, `file_actions` and `skill_merge` — never run \
         commands, never touch `.data/chat.db`, never edit files outside the workspace.\n\n\
         GOAL: keep the workspace's long-term knowledge compact, non-duplicated and reusable — \
         noise out, one entry per fact, one skill per subject.\n\n\
         PROCEDURE\n\
         1. Inventory. Read the skill status file and list the skills root. For each skill note \
         its folder, frontmatter name, description, enabled state and source (`user` or \
         `self-evolution`). Then read the inventory's \"Memory to forget\" and \"Memory to merge\" \
         sections.\n\
         2. Forget noise memory. \"Memory to forget\" lists entries whose name reports its own \
         activity (\"报告已生成\", \"完成task1\", \"改完了 …\") instead of stating something a \
         later turn can reuse. Judge every candidate yourself:\n\
            - Delete it with `memory` action `delete`, using the scope printed on its line, when \
              it only records what the last turn did, what was already delivered, or a finished \
              step nobody will look up again. A per-task report is not knowledge.\n\
            - Keep it — and say so in the report — when it carries a command, path, flag, \
              version, error message, decision, constraint or measurement a later turn could \
              need, and when it is a `user` / `repo` note that reads like a curated fact.\n\
            - A line flagged \"auto note at importance 2\" is a distilled conclusion the \
              recorder wrote on its own: keep it only when it states a fact a later turn can \
              reuse, otherwise delete it.\n\
            - Never delete `evolution-maintenance-progress` (the resume note, also excluded from \
              consolidation plans), a `pinned` entry, or an entry with `uses` >= 3. Delete at most \
              {deletes} entries per pass.\n\
         3. Merge duplicate memory. \"Memory to merge\" groups entries that state the same thing \
         under different keys — two notes about the same interpreter or the same build command. \
         For each group:\n\
            - Read every member with `memory` action `get`.\n\
            - Write ONE dense entry with `memory` action `add` in the scope that fits best: a \
              fact about this machine or workspace → `repo`, a preference or general insight → \
              `user`, a verified reusable fact → `evolution`. Keep every concrete command, path, \
              flag and gotcha, and pass `importance` / `confidence` no higher than the most \
              trusted source.\n\
            - Delete the redundant keys (`memory action delete`, one call per key) only after \
              the merged entry exists.\n\
            - Handle at most {adds} groups per pass and report the rest as deferred. Do not merge \
              notes that merely share a topic but say different things. Use `memory` action \
              `search` when you suspect a duplicate the inventory did not list.\n\
         4. Merge overlapping self-evolution skills. Two self-evolution skills that cover the \
         same subject (same tool, same workflow, same project area) should become one focused \
         skill. Handle at most {merges} overlapping groups per pass; report any remaining overlaps as \
         deferred instead of starting them:\n\
            - Read the source SKILL.md files.\n\
            - Choose an existing self-evolution folder as the target (prefer the broader or \
              enabled one). Keep that folder as `target` even when its frontmatter name differs.\n\
            - Copy any auxiliary files the merged skill needs into the target folder with \
              `file_actions` (read + write); never write `skill.md` with `file_actions`.\n\
            - Write the complete merged SKILL.md: valid YAML frontmatter (`name`, `description`) \
              plus the full body. Preserve every concrete command, path and gotcha from the \
              sources. Omit `allowed-commands` / `allowed-tools` unless every source agrees. \
              Pass the raw document as `skill_md` — do not wrap it in a Markdown code fence.\n\
            - Call `skill_merge` with `target`, `sources` and `skill_md`. It validates that every \
              skill is self-evolution, writes and enables the target, and archives each source \
              folder as `<folder>.bak.N` before deleting it. Never delete a skill with \
              `file_actions`.\n\
            - Never merge unrelated skills just to reduce the count.\n\
         5. Consolidate evolution memory into skills. Call `memory` with action `consolidate`, \
         scope `evolution`, phase `plan`. Handle at most {consolidations} clusters per pass; if more are \
         eligible, do the {consolidations} largest and report the rest as deferred. For every cluster worth \
         keeping:\n\
            - Write one skill whose frontmatter `source-memory` lists every key in the cluster.\n\
            - Call `memory` action `consolidate`, scope `evolution`, phase `apply` with the same \
              `keys` and the full `skill_md`.\n\
            - One apply per cluster. Do not archive keys that are not in the plan. If the plan \
              says no cluster is large enough, skip this step.\n\
         6. Diagnose failed turns. The inventory lists the traced turns that failed together \
         with the memory keys that were injected into them (the newest five) and how often each \
         key was consulted. The Review queue lists the turns queued since the last completed \
         pass (failed turns and turns that closed with [goal:DONE]) — look at those first. For \
         each listed turn, at most five per pass:\n\
            - Read every injected entry with `memory` action `get` before judging it.\n\
            - Fix what the failure is evidence against: an outdated command, the wrong \
              interpreter, a path that moved, a gotcha missing its flag. Rewrite the entry with \
              `memory` action `add` on the SAME key (the stored body is replaced), stating the \
              correction the failure proves.\n\
            - Change nothing when the injected entries were merely irrelevant to the failure: an \
              entry that happened to be present is not a wrong entry, and most turns fail for \
              reasons no memory can fix.\n\
            - Never record a one-off detail of that single turn — a scratch path, a temporary \
              workaround, a trick that only helped there. A rule learned from one turn and \
              useless to the next is noise.\n\
            - Cite the trace id (`<session>#<turn>`) and the component you changed in the \
              report, one line per diagnosis.\n\
         7. Prune stale evolution entries. An entry recorded at low confidence (trust 2 or \
         below) is a claim you must re-verify: check it against the real environment and, when it \
         is wrong, call `memory` `add` with the same key and `conflict: true` — the record is \
         deleted. Legacy entries an older build demoted (`contradictions` > 0, confidence 1) are \
         stale: delete them with `memory delete` instead of folding them into a trusted entry. Use \
         `memory list` / `search` on the evolution scope for anything the inventory missed. Never \
         invent facts. Never edit memory files with `file_actions`.\n\
         8. Verify and report. List skills and evolution memory again. If you are running low on \
         rounds or tool calls, stop starting new work and report what is already saved. Report:\n\
            - noise entries forgotten (scope/key), or \"none\", plus the candidates you kept and \
              why;\n\
            - duplicate memory merged (group → kept key) or \"none\";\n\
            - stale or conflicting entries deleted or \"none\";\n\
            - traces diagnosed (trace id → entry changed) or \"none\";\n\
            - clusters archived (keys → skill) or \"none\";\n\
            - skills merged (old → new) or \"none\";\n\
            - anything deferred and why.\n\n\
         RULES\n\
         - Every memory edit must answer something the inventory listed — a failed trace, a \
           noise line, a duplicate group, a cluster plan, or the low-confidence list. An edit \
           with none of those behind it is guesswork.\n\
         - Exploration slot: one `memory add` per pass may be an unproven idea the inventory \
           does not list (a hypothesis, an untested command). Pass `exploration: true` on that \
           call; it spends its own slot instead of the add ceiling. Use it at most once per pass.\n\
         - The per-pass ceilings are enforced by the app ({adds} new entries, {deletes} deletes, \
           {consolidations} archives, {merges} skill merges) and anneal toward a floor as \
           completed passes accumulate. A refusal means: stop that kind of work, report the rest \
           as deferred, and finish the pass.\n\
         - If the inventory contains a \"Previous maintenance progress\" note, treat it as \
           authoritative: verify what is already saved, then continue the deferred items instead \
           of starting over.\n\
         - The `session` scope is not yours to tidy: the app already dropped this session's \
           progress notes, and this pass runs under its own session id.\n\
         - Never delete an entry just to reduce the count, and never delete one you did not read.\n\
         - Naming hygiene when adding or merging entries: use short stable kebab-case `key`s \
           (no ellipsis, no progress words), keep `title` <= 48 chars so it fits the hint without \
           truncation, and add Chinese `aliases` for English-keyed entries.\n\
         - Do not modify a skill whose status source is `user` (the Skills panel owns it) or whose \
           source is unknown. Refuse rather than guess.\n\
         - Do not change `skills.status` by hand; `skill_merge` and the memory tool manage it.\n\
         - Do not delete a skill until its replacement is written and the merged content covers \
           the original's important details.\n\
         - Do not ask questions. If there is nothing to do, say \"Nothing to consolidate.\" and stop.\n\
         - Keep the final report under 200 words.",
        workspace = workspace_dir.display(),
        skills = skills_root.display(),
        status = status_path.display(),
        memory = memory_root.display(),
    )
}

#[cfg(test)]
fn build_inventory(workspace_dir: &Path, skill_usage: &[crate::db::SkillUsageRow]) -> String {
    build_inventory_with_reviews(workspace_dir, skill_usage).0
}

fn build_inventory_with_reviews(
    workspace_dir: &Path,
    skill_usage: &[crate::db::SkillUsageRow],
) -> (String, Vec<(String, String)>) {
    let skills_root = workspace::skills_root(workspace_dir);
    let status = fs::read_to_string(workspace::skills_status_path(workspace_dir))
        .ok()
        .and_then(|raw| serde_json::from_str::<crate::skills::SkillsStatus>(&raw).ok());

    let mut skills: Vec<String> = Vec::new();
    let mut long_unused: Vec<String> = Vec::new();
    let mut total_skills = 0usize;
    if let Ok(entries) = fs::read_dir(&skills_root) {
        let mut folders: Vec<PathBuf> = entries
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| path.is_dir())
            .collect();
        folders.sort();
        for folder in folders {
            let Some(skill_file) = find_skill_file(&folder) else {
                continue;
            };
            total_skills += 1;
            if skills.len() >= MAX_SKILLS_IN_INVENTORY {
                continue;
            }
            let folder_name = folder
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("?")
                .to_string();
            let parsed = fs::read_to_string(&skill_file)
                .ok()
                .and_then(|raw| crate::skills::parse_skill_md(&raw).ok());
            let (name, description) = match parsed {
                Some(skill) => (skill.name, skill.description),
                None => (folder_name.clone(), "(invalid or missing frontmatter)".to_string()),
            };
            let entry = status.as_ref().and_then(|status| status.skills.get(&name));
            let source = entry
                .map(|entry| entry.source.trim())
                .filter(|source| !source.is_empty())
                .unwrap_or("unknown");
            let enabled = entry.map(|entry| entry.enabled).unwrap_or(false);
            let usage = skill_usage.iter().find(|row| row.name == name);
            let usage_note = match usage {
                Some(row) => format!(
                    "used in {} turn(s){}",
                    row.turns,
                    row.last_used
                        .as_deref()
                        .map(|stamp| format!(", last {stamp}"))
                        .unwrap_or_default()
                ),
                None => "never loaded".to_string(),
            };
            if skill_is_long_unused(usage) {
                long_unused.push(name.clone());
            }
            skills.push(format!(
                "- folder: {folder_name} | name: {name} | source: {source} | enabled: {enabled} | {usage_note} | description: {}",
                clip(&description, MAX_INVENTORY_DESCRIPTION_CHARS)
            ));
        }
    }

    let mut out = String::from("Skills:\n");
    if skills.is_empty() {
        out.push_str("- (none)\n");
    } else {
        for line in &skills {
            out.push_str(line);
            out.push('\n');
        }
        if total_skills > skills.len() {
            out.push_str(&format!(
                "- (+{} more skill(s) not listed)\n",
                total_skills - skills.len()
            ));
        }
        if !long_unused.is_empty() {
            out.push_str(&format!(
                "- long unused (never loaded, or last loaded more than {} day(s) ago): {}\n",
                SKILL_UNUSED_DAYS,
                long_unused.join(", ")
            ));
        }
    }

    let ranked = crate::tools::memory::ranked_evolution_entries(workspace_dir);
    let clusters = crate::tools::memory::plan_clusters(
        &ranked,
        crate::tools::memory::EVOLUTION_CONTEXT_BUDGET_CHARS,
    );
    out.push_str(&format!(
        "\nEvolution memory: {} entries, {} chars. Eligible clusters: {}.\n",
        ranked.len(),
        ranked.iter().map(|scored| scored.entry.body.chars().count()).sum::<usize>(),
        clusters.len()
    ));
    for cluster in clusters.iter().take(8) {
        out.push_str(&format!(
            "- cluster {}: {} entries, suggested skill `{}`, keys: {}\n",
            cluster.id,
            cluster.keys.len(),
            cluster.suggested_skill,
            cluster.keys.join(", ")
        ));
    }
    if clusters.is_empty() {
        out.push_str(
            "- no cluster meets the consolidation threshold yet (>= 4 entries and >= 20% of the prompt budget)\n",
        );
    }

    // What the pass should forget and merge. Listing the candidates is the
    // point: a model that has to search hundreds of rows spends its budget
    // re-deriving keys it already received here, and the evidence guards in
    // `memory::noise_candidates` are what keep a reusable fact off the list.
    let noise = crate::tools::memory::noise_candidates(workspace_dir);
    out.push_str(&format!(
        "\nMemory to forget: {} candidate(s) — a progress report, not a fact (judge each before deleting).\n",
        noise.len()
    ));
    if noise.is_empty() {
        out.push_str("- (none)\n");
    }
    for candidate in &noise {
        out.push_str(&format!(
            "- scope: {} | key: {} | flagged: {} | title: {} | body: {}\n",
            candidate.scope,
            candidate.key,
            candidate.reason,
            clip(&candidate.title, 90),
            clip(&candidate.body, 120)
        ));
    }

    let groups = crate::tools::memory::duplicate_groups(workspace_dir);
    out.push_str(&format!(
        "\nMemory to merge: {} duplicate group(s) — same thing under different keys.\n",
        groups.len()
    ));
    if groups.is_empty() {
        out.push_str("- (none)\n");
    }
    for group in &groups {
        let members: Vec<String> = group
            .entries
            .iter()
            .map(|(scope, key, title)| format!("{}:{} ({})", scope, key, clip(title, 60)))
            .collect();
        out.push_str(&format!(
            "- group {} [{}]: {}\n",
            group.id,
            clip(&group.subject, 60),
            members.join(" | ")
        ));
    }

    // The previous pass' resume note is the first thing the next pass should
    // read: it names what was already saved and what was deferred.
    let progress = crate::tools::memory::load_evolution_entries(workspace_dir)
        .into_iter()
        .find(|entry| entry.meta.key == crate::tools::memory::MAINTENANCE_PROGRESS_KEY)
        .map(|entry| entry.body)
        .unwrap_or_default();
    if !progress.trim().is_empty() {
        out.push_str("\nPrevious maintenance progress (resume from here):\n");
        out.push_str(&clip(&progress, 3_000));
        out.push('\n');
    }
    let (review_text, shown_reviews) = review_queue_inventory(workspace_dir);
    out.push_str(&review_text);
    out.push_str(&trace_inventory(workspace_dir));
    (out, shown_reviews)
}

/// Days without a load after which a skill counts as long unused in the
/// inventory.
const SKILL_UNUSED_DAYS: i64 = 30;

/// Whether a skill is "long unused": never loaded, or last loaded more than
/// [`SKILL_UNUSED_DAYS`] ago. A timestamp that does not parse counts as stale —
/// the inventory only proposes, it never deletes.
fn skill_is_long_unused(usage: Option<&crate::db::SkillUsageRow>) -> bool {
    let Some(row) = usage else { return true };
    let Some(stamp) = row.last_used.as_deref() else {
        return true;
    };
    let Ok(parsed) = chrono::NaiveDateTime::parse_from_str(stamp.trim(), "%Y-%m-%d %H:%M:%S") else {
        return true;
    };
    (chrono::Utc::now().naive_utc() - parsed).num_days() >= SKILL_UNUSED_DAYS
}

/// The turns queued since the last completed pass — a failed turn, or one that
/// closed by declaring `[goal:DONE]`. Listed ahead of the trace window so the
/// pass looks at the freshest evidence first.
fn review_queue_inventory(workspace_dir: &Path) -> (String, Vec<(String, String)>) {
    let pending = crate::tools::memory::pending_reviews(workspace_dir);
    let mut out = String::new();
    let mut shown: Vec<(String, String)> = Vec::new();
    out.push_str(&format!(
        "\nReview queue: {} turn(s) ended in failure or declared [goal:DONE] since the last completed pass — look at these first.\n",
        pending.len()
    ));
    if pending.is_empty() {
        out.push_str("- (none)\n");
        return (out, shown);
    }
    for item in pending.iter().rev().take(10) {
        shown.push((item.session_id.clone(), item.turn_id.clone()));
        out.push_str(&format!(
            "- turn {}#{} | reason {} | {} failed step(s) | injected: {} | user: {}\n",
            clip(&item.session_id, 24),
            clip(&item.turn_id, 24),
            clip(&item.reason, 16),
            item.failed_steps,
            if item.injected.is_empty() {
                "none".to_string()
            } else {
                item.injected.join(", ")
            },
            clip(&item.user_text, 90),
        ));
    }
    if pending.len() > 10 {
        out.push_str(&format!(
            "- (+{} more queued turn(s) not listed)\n",
            pending.len() - 10
        ));
    }
    (out, shown)
}

/// Days without a rewrite after which an unreferenced `auto` entry counts as
/// stale. Long enough that "nobody asked for it yet" is not the same as "it
/// never helped".
const STALE_AFTER_DAYS: i64 = 14;

/// Fewest retained traces before "never injected" means anything. Below this
/// the window is too small to convict an entry.
const STALE_MIN_TRACES: usize = 10;

/// The diagnostic half of the inventory: which turns failed, which memories
/// were in front of the model when they did, and which automatic entries no
/// turn has ever asked for.
///
/// This is what the pass diagnoses *from* (see `tools::memory::trace`). Before
/// it there was no evidence at all: the pass could see the corpus and nothing
/// about how it had been used, so it could tidy a duplicate but never answer
/// "which memory made this turn worse".
fn trace_inventory(workspace_dir: &Path) -> String {
    let traces = crate::tools::memory::recent_traces(
        workspace_dir,
        crate::tools::memory::TRACE_KEEP_FILES,
    );
    let (usage, read) = crate::tools::memory::key_usage(workspace_dir);
    let mut out = String::new();
    out.push_str(&format!(
        "\nTurn traces: {} kept on disk, {} read (newest first).\n",
        traces.len(),
        read
    ));
    if traces.is_empty() {
        out.push_str(
            "- (none yet — no turn has run with the self-evolution mode and the memory tool on)\n",
        );
    } else {
        let failed: Vec<&crate::tools::memory::TurnTrace> =
            traces.iter().filter(|trace| trace.failed()).collect();
        out.push_str(&format!(
            "Failed turns to diagnose: {} of {}. Read the entry before judging it; a memory that \
             was merely injected into a failed turn is not a wrong memory.\n",
            failed.len(),
            traces.len()
        ));
        if failed.is_empty() {
            out.push_str("- (none: every traced turn finished without a failed step)\n");
        }
        for trace in failed.iter().take(5) {
            let failed_steps: Vec<String> = trace
                .steps
                .iter()
                .filter(|step| !step.ok)
                .map(|step| format!("{} → {}", step.tool, clip(&step.summary, 80)))
                .collect();
            out.push_str(&format!(
                "- trace {}#{} | outcome {} | {} step(s), {} failed | injected: {} | failed step: {}\n",
                clip(&trace.session_id, 24),
                clip(&trace.turn_id, 24),
                clip(&trace.outcome, 20),
                trace.steps.len(),
                failed_steps.len(),
                if trace.injected.is_empty() {
                    "none".to_string()
                } else {
                    trace.injected.join(", ")
                },
                if failed_steps.is_empty() {
                    "none".to_string()
                } else {
                    failed_steps.join(" | ")
                },
            ));
        }

        let mut ranked: Vec<(&String, &crate::tools::memory::KeyUsage)> = usage.iter().collect();
        ranked.sort_by(|left, right| {
            right
                .1
                .hits
                .cmp(&left.1.hits)
                .then_with(|| left.0.cmp(right.0))
        });
        out.push_str(&format!(
            "\nMemory consulted across those {} trace(s) (key: turns injected, of which failed):\n",
            read
        ));
        if ranked.is_empty() {
            out.push_str("- (no memory was injected into any traced turn)\n");
        }
        for (key, usage) in ranked.iter().take(10) {
            out.push_str(&format!(
                "- {key}: {} injected, {} in a failed turn\n",
                usage.hits, usage.failed_hits
            ));
        }
        if ranked.len() > 10 {
            out.push_str(&format!("- (+{} more keys)\n", ranked.len() - 10));
        }
    }

    // Persisted usage counters (front matter): cumulative, so an entry that
    // keeps riding into failed turns stays visible after its trace rotated out.
    let mut persisted: Vec<crate::tools::memory::EvolutionEntry> =
        crate::tools::memory::load_evolution_entries(workspace_dir)
            .into_iter()
            .filter(|entry| entry.meta.trace_hits > 0 || entry.meta.trace_failed_hits > 0)
            .collect();
    persisted.sort_by(|left, right| {
        right
            .meta
            .trace_failed_hits
            .cmp(&left.meta.trace_failed_hits)
            .then_with(|| right.meta.trace_hits.cmp(&left.meta.trace_hits))
            .then_with(|| left.meta.key.cmp(&right.meta.key))
    });
    if !persisted.is_empty() {
        out.push_str(
            "\nPersisted trace usage on entries (cumulative trace_hits / trace_failed_hits):\n",
        );
        for entry in persisted.iter().take(10) {
            out.push_str(&format!(
                "- {}: {} injected, {} in a failed turn\n",
                entry.meta.key, entry.meta.trace_hits, entry.meta.trace_failed_hits
            ));
        }
    }

    // Automatic entries no traced turn ever asked for. A proposal list only:
    // the pass decides, and an entry it keeps is kept.
    let stale: Vec<crate::tools::memory::EvolutionEntry> =
        crate::tools::memory::load_evolution_entries(workspace_dir)
            .into_iter()
            .filter(|entry| entry.meta.source == "auto")
            .filter(|entry| !entry.meta.pinned && entry.meta.confidence < 4)
            .filter(|entry| entry.meta.trace_hits == 0)
            .filter(|entry| usage.get(&entry.meta.key).map(|u| u.hits).unwrap_or(0) == 0)
            .filter(|entry| entry_age_days(entry).map(|days| days >= STALE_AFTER_DAYS).unwrap_or(false))
            .collect();
    out.push_str(&format!(
        "\nStale candidates: {} automatic entry(ies) never injected into the {} traced turn(s) \
         and untouched for {} day(s) — propose, then judge each one.\n",
        stale.len(),
        read,
        STALE_AFTER_DAYS
    ));
    if read < STALE_MIN_TRACES {
        out.push_str(&format!(
            "- (too little evidence: {} traced turn(s), at least {} are needed before \
             \"never injected\" means anything)\n",
            read, STALE_MIN_TRACES
        ));
    } else if stale.is_empty() {
        out.push_str("- (none)\n");
    }
    if read >= STALE_MIN_TRACES {
        for entry in stale.iter().take(10) {
            out.push_str(&format!(
                "- scope: evolution | key: {} | title: {} | body: {}\n",
                entry.meta.key,
                clip(
                    if entry.meta.title.trim().is_empty() {
                        &entry.meta.key
                    } else {
                        entry.meta.title.trim()
                    },
                    80
                ),
                clip(&entry.body, 120),
            ));
        }
    }
    out
}

/// How long since the entry last changed, in days.
fn entry_age_days(entry: &crate::tools::memory::EvolutionEntry) -> Option<i64> {
    let stamp = if entry.meta.updated_at.trim().is_empty() {
        entry.meta.created_at.trim()
    } else {
        entry.meta.updated_at.trim()
    };
    if let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(stamp) {
        return Some((chrono::Utc::now() - parsed.with_timezone(&chrono::Utc)).num_days());
    }
    let modified = entry.path.as_deref().and_then(|path| fs::metadata(path).ok()?.modified().ok())?;
    let elapsed = std::time::SystemTime::now().duration_since(modified).ok()?;
    Some(elapsed.as_secs() as i64 / 86_400)
}

fn find_skill_file(dir: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file()
            && path
                .file_name()
                .and_then(|name| name.to_str())
                .map(|name| name.eq_ignore_ascii_case("skill.md"))
                .unwrap_or(false)
        {
            return Some(path);
        }
    }
    None
}

fn clip(text: &str, max: usize) -> String {
    let total = text.chars().count();
    if total <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_workspace(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "rabbit-chat-studio-evo-{tag}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_skill(workspace: &Path, folder: &str, name: &str, description: &str) {
        let dir = workspace::skills_root(workspace).join(folder);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("skill.md"),
            format!("---\nname: {name}\ndescription: {description}\n---\n\nbody\n"),
        )
        .unwrap();
    }

    #[test]
    fn budget_reserves_the_last_request_for_the_wrap_up() {
        assert!(!budget_is_low(1, 0, Duration::ZERO));
        assert!(!budget_is_low(1, MAX_TOOL_CALLS - 3, Duration::ZERO));
        assert!(budget_is_low(1, MAX_TOOL_CALLS - 2, Duration::ZERO));
        assert!(budget_is_low(MAX_ROUNDS, 0, Duration::ZERO));
        // The wall clock alone can force the report: a pass that spends its
        // 15 minutes must still end with a summary, not a timeout error.
        assert!(budget_is_low(1, 0, MAX_WALL_CLOCK.mul_f32(0.81)));
        assert!(!budget_is_low(1, 0, MAX_WALL_CLOCK.mul_f32(0.5)));
    }

    #[test]
    fn the_inventory_offers_noise_and_duplicates() {
        let workspace = temp_workspace("sweep-inventory");
        let evolution = crate::tools::memory::evolution_dir(&workspace);
        fs::create_dir_all(&evolution).unwrap();

        let entry = |key: &str, title: &str, body: &str| {
            format!(
                "---\nformat_version: 2\nkey: {key}\ntitle: {title}\nkind: fact\ntags: []\n---\n\n{body}\n"
            )
        };
        // A per-task status line: noise.
        fs::write(
            evolution.join("report-generated.md"),
            entry("报告已生成", "报告已生成", "报告已生成，放在临时目录。"),
        )
        .unwrap();
        // Two notes about the same interpreter: a merge target.
        fs::write(
            evolution.join("python-default.md"),
            entry(
                "python-default",
                "python 默认解释器",
                "默认解释器是 python，python3 是 Store 桩，store 里没有可执行文件。",
            ),
        )
        .unwrap();
        fs::write(
            evolution.join("python3-stub.md"),
            entry(
                "python3-stub",
                "python3 不可用",
                "python3 是 Store 桩，store 里没有可执行文件，改用 node。",
            ),
        )
        .unwrap();

        let inventory = build_inventory(&workspace, &[]);
        assert!(inventory.contains("Memory to forget"));
        assert!(inventory.contains("key: 报告已生成"), "{inventory}");
        assert!(inventory.contains("Memory to merge"));
        assert!(
            inventory.contains("evolution:python-default") && inventory.contains("evolution:python3-stub"),
            "{inventory}"
        );

        fs::remove_dir_all(&workspace).ok();
    }

    #[test]
    fn tool_names_map_to_progress_phases() {
        assert_eq!(phase_for_tool("skill_merge"), Some("skills"));
        assert_eq!(phase_for_tool("memory"), Some("memory"));
        assert_eq!(phase_for_tool("file_actions"), Some("files"));
        assert_eq!(phase_for_tool("run_cmd"), None);
    }

    #[test]
    fn inventory_lists_skills_and_their_status_source() {
        let workspace = temp_workspace("inventory");
        write_skill(&workspace, "demo", "demo-skill", "does demo things");
        fs::write(
            workspace::skills_status_path(&workspace),
            r#"{"version":1,"skills":{"demo-skill":{"enabled":true,"source":"self-evolution"}}}"#,
        )
        .unwrap();

        let inventory = build_inventory(&workspace, &[]);
        assert!(inventory.contains("folder: demo"));
        assert!(inventory.contains("name: demo-skill"));
        assert!(inventory.contains("source: self-evolution"));
        assert!(inventory.contains("enabled: true"));
        assert!(inventory.contains("does demo things"));

        fs::remove_dir_all(&workspace).ok();
    }

    #[test]
    fn progress_note_round_trips_through_the_inventory() {
        let workspace = temp_workspace("progress");
        let tags = vec!["evolution-maintenance".to_string(), "progress".to_string()];
        save_progress_entry(
            &workspace,
            "Reason: stopped by user\nLast action: skill_merge target=alpha",
            &tags,
        )
        .unwrap();

        let entries = crate::tools::memory::load_evolution_entries(&workspace);
        assert!(entries
            .iter()
            .any(|entry| entry.meta.key == crate::tools::memory::MAINTENANCE_PROGRESS_KEY));

        let inventory = build_inventory(&workspace, &[]);
        assert!(inventory.contains("Previous maintenance progress"));
        assert!(inventory.contains("Last action: skill_merge target=alpha"));

        assert!(crate::tools::memory::clear_evolution_entry(
            &workspace,
            crate::tools::memory::MAINTENANCE_PROGRESS_KEY
        ));
        let entries = crate::tools::memory::load_evolution_entries(&workspace);
        assert!(!entries
            .iter()
            .any(|entry| entry.meta.key == crate::tools::memory::MAINTENANCE_PROGRESS_KEY));

        fs::remove_dir_all(&workspace).ok();
    }

    #[test]
    fn file_actions_guard_blocks_skill_md_and_destructive_actions() {
        let workspace = temp_workspace("guard");
        fs::create_dir_all(workspace::skills_root(&workspace)).unwrap();

        let blocked = |action: &str, path: &str| {
            file_action_guard(
                &workspace,
                &workspace::skills_root(&workspace),
                &json!({ "action": action, "path": path }).to_string(),
            )
        };

        assert!(blocked("write", ".data/skills/demo/skill.md").is_err());
        assert!(blocked("patch", ".data/skills/demo/skill.md").is_err());
        assert!(blocked("write", "notes.txt").is_err());
        assert!(blocked("delete", ".data/skills/demo").is_err());
        assert!(blocked("rename", ".data/skills/demo").is_err());
        assert!(blocked("write", ".data/skills/demo/scripts/run.ps1").is_ok());
        assert!(blocked("read", ".data/skills/demo/skill.md").is_ok());
        assert!(blocked("search", ".").is_ok());

        fs::remove_dir_all(&workspace).ok();
    }

    /// The per-pass ceilings anneal with the number of completed passes: the
    /// first pass gets the full constants, later ones tighten to the floor,
    /// and the exploration slot stays at one at every level.
    #[test]
    fn pass_limits_anneal_with_completed_passes() {
        let first = annealed_limits(0);
        assert_eq!(first.memory_adds, MAX_MEMORY_ADDS_PER_PASS);
        assert_eq!(first.memory_deletes, MAX_MEMORY_DELETES_PER_PASS);
        assert_eq!(
            first.memory_consolidations,
            MAX_MEMORY_CONSOLIDATIONS_PER_PASS
        );
        assert_eq!(first.skill_merges, MAX_SKILL_MERGES_PER_PASS);
        assert_eq!(first.exploration_adds, 1);

        let mid = annealed_limits(10);
        assert!(mid.memory_adds < first.memory_adds);
        assert!(mid.memory_adds > MIN_MEMORY_ADDS_PER_PASS);

        let settled = annealed_limits(100);
        assert_eq!(settled.memory_adds, MIN_MEMORY_ADDS_PER_PASS);
        assert_eq!(settled.memory_deletes, MIN_MEMORY_DELETES_PER_PASS);
        assert_eq!(
            settled.memory_consolidations,
            MIN_MEMORY_CONSOLIDATIONS_PER_PASS
        );
        assert_eq!(settled.skill_merges, MIN_SKILL_MERGES_PER_PASS);
        assert_eq!(settled.exploration_adds, 1);
    }

    #[test]
    fn completed_passes_counts_only_completed_log_lines() {
        let workspace = temp_workspace("anneal-log");
        assert_eq!(completed_passes(&workspace), 0);
        let path = pass_log_path(&workspace);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            concat!(
                "{\"at\":\"t1\",\"detail\":\"outcome=completed round=3 memory_adds=1\"}\n",
                "{\"at\":\"t2\",\"detail\":\"outcome=budget exhausted round=10\"}\n",
                "{\"at\":\"t3\",\"detail\":\"outcome=completed round=4\"}\n",
                "not json\n"
            ),
        )
        .unwrap();
        assert_eq!(completed_passes(&workspace), 2);
        fs::remove_dir_all(&workspace).ok();
    }

    #[test]
    fn the_exploration_slot_is_spent_once_beyond_the_add_ceiling() {
        let mut budgets = PassBudgets::new(annealed_limits(0));
        for _ in 0..MAX_MEMORY_ADDS_PER_PASS {
            budgets.admit("memory", r#"{"action":"add"}"#).unwrap();
        }
        assert!(budgets.admit("memory", r#"{"action":"add"}"#).is_err());
        // The exploration flag has its own slot and still admits one add.
        budgets
            .admit("memory", r#"{"action":"add","exploration":true}"#)
            .unwrap();
        assert!(budgets
            .admit("memory", r#"{"action":"add","exploration":true}"#)
            .is_err());
        assert!(budgets.summary().contains("exploration_adds=1"));
    }

    #[test]
    fn pass_budgets_charge_conflict_delete_as_delete_and_defer_commit() {
        let mut budgets = PassBudgets::new(annealed_limits(0));
        // A pure conflict delete spends the delete bucket, not the add bucket.
        let kind = budgets
            .check("memory", r#"{"action":"add","conflict":true,"content":""}"#)
            .unwrap()
            .expect("budget kind");
        assert_eq!(kind, BudgetKind::MemoryDelete);
        // Without commit(), nothing is charged (failed calls burn zero budget).
        assert_eq!(budgets.memory_deletes, 0);
        assert_eq!(budgets.memory_adds, 0);
        budgets.commit(kind);
        assert_eq!(budgets.memory_deletes, 1);
        assert_eq!(budgets.memory_adds, 0);
    }
}
