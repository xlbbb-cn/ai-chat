//! Planning: provider helpers, JSON repair, task plan parsing and the entry
//! points that pick agents and build the plan.

use super::*;
use crate::http::build_agent_client;

/// One wording for the `skills=` clarification shared by the selection prompt
/// and the planning prompt, so the two entry points cannot drift apart.
const SKILLS_CLAUSE: &str = "`skills=` is configuration metadata (the agent's allowed-skill \
list) — no skill content is auto-injected for a sub-agent; it reaches skill files only through \
its `tools=` (e.g. `file_actions`). Match on `tools=` and `mcp=` first.";

// ─── Deterministic delegation gate ────────────────────────────────────────────

/// Chars below which a single-line request is treated as self-contained.
const DELEGATION_HINT_SHORT_CHARS: usize = 160;
/// Phrases that name more than one piece of work in one request.
const MULTI_WORK_MARKERS: [&str; 12] = [
    "分别", "各自", "同时", "并行", "批量", "两个", "多个", "三步", "然后", "in parallel",
    "separately", "both ",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DelegationHint {
    /// One direct answer is enough; no model call is needed to know that.
    No,
    /// More than one workstream; the roster needs no narrowing.
    Yes,
    /// Ask the model.
    Unsure,
}

/// Deterministic pre-gate in front of selection and planning.
///
/// It only settles the clear cases. A wrong `No` costs the parallelism of a
/// sub-agent run, never a tool — the main agent keeps its own — so that branch
/// is deliberately narrow: short, single-line, no link, no path, no code and
/// no "more than one thing" marker.
pub(crate) fn delegation_hint(messages: &[crate::llm_client::ChatMessage]) -> DelegationHint {
    let text = messages
        .last()
        .map(|message| content_to_text(&message.content))
        .unwrap_or_default();
    let text = text.trim();
    if text.is_empty() {
        return DelegationHint::Unsure;
    }
    let lower = text.to_lowercase();
    let links = lower.matches("http://").count() + lower.matches("https://").count();
    let fences = lower.matches("```").count() / 2;
    let multi = MULTI_WORK_MARKERS
        .iter()
        .any(|marker| lower.contains(marker));
    if links >= 2 || fences >= 2 || (multi && text.chars().count() >= 80) {
        return DelegationHint::Yes;
    }
    let self_contained = text.chars().count() < DELEGATION_HINT_SHORT_CHARS
        && links == 0
        && fences == 0
        && !multi
        && !text
            .chars()
            .any(|character| matches!(character, '\n' | '/' | '\\' | '`'));
    if self_contained {
        DelegationHint::No
    } else {
        DelegationHint::Unsure
    }
}

// ─── LLM helpers ──────────────────────────────────────────────────────────────

/// Non-streaming LLM call; returns the raw text content.
pub(crate) async fn call_llm_once(
    client: &Client,
    url: &str,
    api_key: &str,
    headers: &[(String, String)],
    mut messages: Vec<Value>,
    model: &str,
    max_complete_tokens: u32,
    temperature: Option<f32>,
) -> Result<String, String> {
    sanitize_tool_pairs(&mut messages);
    let mut body = json!({
        "model": model,
        "messages": messages,
    });
    if let Some(temperature) = temperature {
        // Planner/selector calls want the same answer every time. Some
        // OpenAI-compatible gateways ignore this field; harmless when they do.
        body["temperature"] = json!(temperature);
    }
    apply_completion_token_limit(
        &mut body,
        Some(max_complete_tokens),
        Some(LLM_DEFAULT_MAX_TOKENS),
    );
    let mut request = client.post(url);
    if !has_authorization_header(headers) {
        request = request.bearer_auth(api_key);
    }
    let res = apply_request_headers(request, headers)
        .json(&body)
        .send()
        .await
        .map_err(|e| e.to_string())?;

    if !res.status().is_success() {
        let body = res.text().await.unwrap_or_default();
        return Err(extract_upstream_error_message(&body));
    }
    let parsed: Value = res.json().await.map_err(|e| e.to_string())?;
    Ok(parsed["choices"][0]["message"]["content"]
        .as_str()
        .unwrap_or("")
        .to_string())
}

// ─── Planning helpers (pure, unit-tested) ─────────────────────────────────────

/// App-log writer for orchestration diagnostics. `plan_tasks` and the selector
/// run outside the chat turn, so they cannot use `llm_complete::log_event`.
pub(crate) fn log_agent_event(app: &AppHandle, level: &str, message: String) {
    let state = app.state::<AppState>();
    let logger = state.logger.lock();
    if let Ok(logger) = logger {
        logger.log(level, &message);
    }
}

/// Announces one tool call on a sub-agent's task row (`agent-task-tool`).
///
/// The row must keep its `running` status while the tool executes: the generic
/// `tool-call` event belongs to the main chat, whose listener settles every
/// running step and appends a row. This event only updates the task's activity
/// line, so the UI shows what the agent is doing during rounds that produce no
/// content at all (`text_chars=0`, tool_calls only).
pub(crate) fn emit_agent_tool_state(
    app: &AppHandle,
    session_id: &str,
    task_id: &str,
    phase: &str,
    tool: &str,
    detail: Option<String>,
    duration_ms: Option<u128>,
    ok: Option<bool>,
) {
    let mut payload = crate::events::AgentTaskTool {
        task_id: task_id.to_string(),
        session_id: Some(session_id.to_string()),
        phase: phase.to_string(),
        tool: Some(tool.to_string()),
        detail: None,
        duration_ms: None,
        ok: None,
        text: None,
    };
    if let Some(detail) = detail {
        payload.detail = Some(detail);
    }
    if let Some(duration_ms) = duration_ms {
        payload.duration_ms = Some(duration_ms.min(u64::MAX as u128) as u64);
    }
    if let Some(ok) = ok {
        payload.ok = Some(ok);
    }
    crate::events::emit(&app, crate::events::AGENT_TASK_TOOL, payload);
}

/// Provider balance/quota failures are terminal for this account: retrying or
/// spending more iterations on the same request only burns the turn. The text
/// is provider-specific, so match the common 402/quota phrasings.
pub(crate) fn is_provider_balance_error(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    lower.contains("insufficient account funds")
        || lower.contains("insufficient_quota")
        || lower.contains("free usage limit")
        || lower.contains("requires more credits")
        || lower.contains("credit balance")
        || lower.contains("billing")
        || lower.contains("http 402")
        || lower.contains(" 402 ")
}

/// UTF-8-safe preview for log lines and prompts (`limit` is bytes).
pub(crate) fn preview_text(text: &str, limit: usize) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if out.len() + c.len_utf8() > limit {
            out.push('…');
            break;
        }
        out.push(c);
    }
    out
}

/// Excerpt of a finished tool's *result* for its task row.
///
/// The activity line is persisted with the transcript entry, so it is result
/// text and follows the interaction-recording switch: with recording off the
/// row keeps the tool name and its duration but no excerpt of what came back.
/// The excerpt of the *arguments* (`start` phase) is the row's label and stays.
pub(crate) fn result_excerpt(text: &str) -> Option<String> {
    if !crate::db::log_interactions() {
        return None;
    }
    Some(preview_text(text, 160))
}

/// Joins a capability list for the selector catalogue. Only the first few
/// entries matter for routing; the rest would be pure prompt weight.
pub(crate) fn compact_list(items: &[String]) -> String {
    if items.is_empty() {
        return "-".to_string();
    }
    let mut text = items
        .iter()
        .take(ROSTER_LIST_MAX_ITEMS)
        .cloned()
        .collect::<Vec<_>>()
        .join(",");
    if items.len() > ROSTER_LIST_MAX_ITEMS {
        text.push_str(",…");
    }
    text
}

/// Returns the first balanced `{…}` object in `raw`, ignoring braces inside
/// JSON strings. Models routinely wrap the payload in a markdown fence, a
/// preamble or a trailing sentence; a strict `from_str` would throw all of that
/// away and waste the whole mission.
pub(crate) fn extract_json_object(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    let body = trimmed
        .strip_prefix("```json")
        .or_else(|| trimmed.strip_prefix("```JSON"))
        .or_else(|| trimmed.strip_prefix("```"))
        .unwrap_or(trimmed);

    let start = body.find('{')?;
    let bytes = body.as_bytes();
    let mut depth: usize = 0;
    let mut in_string = false;
    let mut escaped = false;

    for (offset, &byte) in bytes.iter().enumerate().skip(start) {
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'{' => depth += 1,
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return body.get(start..offset + 1);
                }
            }
            _ => {}
        }
    }
    None
}

/// Conservative repair of the near-JSON models actually emit: trailing commas,
/// typographic quotes and `//` line comments. Characters inside string literals
/// are preserved (except a typographic closing quote, which is normalized).
pub(crate) fn repair_json(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    let mut in_string = false;
    let mut escaped = false;

    while let Some(c) = chars.next() {
        if in_string {
            match c {
                '\\' if !escaped => {
                    escaped = true;
                    out.push(c);
                }
                '"' if !escaped => {
                    in_string = false;
                    out.push(c);
                }
                '”' if !escaped => {
                    in_string = false;
                    out.push('"');
                }
                _ => {
                    escaped = false;
                    out.push(c);
                }
            }
            continue;
        }

        match c {
            '"' | '“' => {
                in_string = true;
                out.push('"');
            }
            '”' => out.push('"'),
            '/' if chars.peek() == Some(&'/') => {
                // Drop the comment but keep its newline so tokens stay apart.
                for next in chars.by_ref() {
                    if next == '\n' {
                        out.push('\n');
                        break;
                    }
                }
            }
            ',' => {
                // A trailing comma: only whitespace may follow before a closer.
                let mut look = chars.clone();
                while matches!(look.peek(), Some(next) if next.is_whitespace()) {
                    look.next();
                }
                if matches!(look.peek(), Some('}') | Some(']')) {
                    continue;
                }
                out.push(',');
            }
            _ => out.push(c),
        }
    }
    out
}

/// Finds one dependency edge that closes a cycle, if any: `(task, dependency)`.
/// Removing that edge (repeatedly) guarantees the executor can make progress.
pub(crate) fn find_cycle_edge(tasks: &[Task]) -> Option<(String, String)> {
    use std::collections::HashMap;

    let index: HashMap<&str, usize> = tasks
        .iter()
        .enumerate()
        .map(|(i, task)| (task.id.as_str(), i))
        .collect();
    // 0 = unvisited, 1 = on the current DFS stack, 2 = finished.
    let mut state = vec![0u8; tasks.len()];

    fn dfs(
        i: usize,
        tasks: &[Task],
        index: &std::collections::HashMap<&str, usize>,
        state: &mut [u8],
    ) -> Option<(String, String)> {
        state[i] = 1;
        for dep in &tasks[i].dependencies {
            let Some(&j) = index.get(dep.as_str()) else {
                continue;
            };
            if state[j] == 1 {
                return Some((tasks[i].id.clone(), dep.clone()));
            }
            if state[j] == 0 {
                if let Some(edge) = dfs(j, tasks, index, state) {
                    return Some(edge);
                }
            }
        }
        state[i] = 2;
        None
    }

    for i in 0..tasks.len() {
        if state[i] == 0 {
            if let Some(edge) = dfs(i, tasks, &index, &mut state) {
                return Some(edge);
            }
        }
    }
    None
}

/// Turns raw planner output into an executable plan.
///
/// Models return fences, preambles, trailing commas, hallucinated agent ids,
/// duplicate task ids and cyclic dependencies. None of those should waste the
/// turn: the plan is extracted, repaired and sanitized here, and every fix is
/// reported back as an issue for the log. Only an unusable answer fails.
pub(crate) fn parse_task_plan(raw: &str, roster: &[String]) -> Result<(PlanDecision, Vec<String>), String> {
    use std::collections::HashSet;

    let json = extract_json_object(raw)
        .ok_or_else(|| "no JSON object in the planner output".to_string())?;
    let plan: TaskPlan = serde_json::from_str(&repair_json(json)).map_err(|e| e.to_string())?;

    // The planner is allowed to look at the request and decline delegation
    // before planning anything. A missing `delegate` keeps the old contract:
    // tasks mean delegation.
    let delegate = plan.delegate.unwrap_or(!plan.tasks.is_empty());
    if !delegate {
        let mut issues: Vec<String> = Vec::new();
        if !plan.tasks.is_empty() {
            issues.push(format!(
                "planner returned delegate=false with {} task(s); ignored them",
                plan.tasks.len()
            ));
        }
        return Ok((
            PlanDecision::Direct {
                why: plan.why.trim().to_string(),
            },
            issues,
        ));
    }

    let mut issues: Vec<String> = Vec::new();
    let mut tasks: Vec<Task> = Vec::new();
    let mut used_ids: HashSet<String> = HashSet::new();

    for mut task in plan.tasks {
        if task.description.trim().is_empty() {
            issues.push(format!("dropped task '{}': empty description", task.id));
            continue;
        }
        if !roster.iter().any(|id| id == &task.agent_id) {
            issues.push(format!(
                "dropped task '{}': unknown agent '{}'",
                task.id, task.agent_id
            ));
            continue;
        }

        // `mission_id == task.id`, so duplicates would corrupt mission rows and
        // dependency bookkeeping. Rename instead of dropping the work. `planner`
        // is reserved for the UI/supervisor row.
        let original = task.id.trim().to_string();
        if original == mbus::PLANNER_ID {
            issues.push("renamed reserved task id 'planner' to 'task'".to_string());
        }
        let base = if original.is_empty() || original == mbus::PLANNER_ID {
            "task"
        } else {
            original.as_str()
        }
        .to_string();
        let mut unique = base.clone();
        let mut suffix = 1usize;
        while used_ids.contains(&unique) {
            suffix += 1;
            unique = format!("{base}-{suffix}");
        }
        if unique != base {
            issues.push(format!("renamed duplicate task id '{base}' to '{unique}'"));
        }
        used_ids.insert(unique.clone());
        task.id = unique;
        task.description = task.description.trim().to_string();
        task.objective = task.objective.trim().to_string();
        task.preconditions = task.preconditions.trim().to_string();
        task.context = task.context.trim().to_string();
        // A task's target and its starting facts are what the sub-agent reads
        // first (PATCH v2.22). An old plan (or a model that skipped them) still
        // runs: the objective falls back to the description and the empty
        // preconditions are reported in the plan's issues, never dropped.
        if task.objective.is_empty() {
            issues.push(format!(
                "task '{}': empty objective, fell back to description",
                task.id
            ));
            task.objective = task.description.clone();
        }
        if task.preconditions.is_empty() {
            issues.push(format!("task '{}': empty preconditions", task.id));
        }
        // The planner may write "", "." or "./" for "the workspace root".
        // A path that leaves the workspace is not sandboxable, so it is cleared
        // here instead of failing the task once the mission already runs.
        task.cwd = match normalize_task_cwd(task.cwd.as_deref()) {
            Some(dir) if !is_safe_relative_dir(&dir) => {
                issues.push(format!(
                    "cleared cwd '{dir}' on task '{}': not a workspace-relative path",
                    task.id
                ));
                None
            }
            cwd => cwd,
        };
        task.images = sanitize_task_images(&task.images);
        task.params = sanitize_task_params(&task.params)
            .into_iter()
            .map(|(key, value)| (key, serde_json::Value::String(value)))
            .collect();
        tasks.push(task);
    }

    if tasks.len() > MAX_PLAN_TASKS {
        issues.push(format!(
            "truncated plan from {} to {} tasks",
            tasks.len(),
            MAX_PLAN_TASKS
        ));
        tasks.truncate(MAX_PLAN_TASKS);
    }

    let known: HashSet<String> = tasks.iter().map(|t| t.id.clone()).collect();

    // Dependencies: only ids that actually exist, never self-references.
    for task in &mut tasks {
        let before = task.dependencies.len();
        let mut seen = HashSet::new();
        task.dependencies
            .retain(|dep| dep != &task.id && known.contains(dep) && seen.insert(dep.clone()));
        if task.dependencies.len() != before {
            issues.push(format!(
                "dropped {} invalid dependency(ies) from task '{}'",
                before - task.dependencies.len(),
                task.id
            ));
        }
    }

    // Cycles: break one edge at a time so every remaining task stays reachable
    // by the scheduler instead of hanging it on an empty ready set.
    for _ in 0..=known.len() {
        let Some((task_id, dep_id)) = find_cycle_edge(&tasks) else {
            break;
        };
        if let Some(task) = tasks.iter_mut().find(|t| t.id == task_id) {
            task.dependencies.retain(|dep| dep != &dep_id);
        }
        issues.push(format!(
            "dropped dependency '{task_id}' -> '{dep_id}' to break a cycle"
        ));
    }

    if tasks.is_empty() {
        return Err(if issues.is_empty() {
            "the planner produced no tasks".to_string()
        } else {
            format!(
                "the planner produced no usable tasks: {}",
                issues.join("; ")
            )
        });
    }

    // Concurrency follows from the graph the executor already schedules: a
    // chain runs one task at a time, independent branches may run together.
    // The planner's own answer is reported when it disagrees, never obeyed.
    let derived_mode = derive_execution_mode(&tasks);
    if !plan.execution_mode.trim().is_empty() && plan.execution_mode.trim() != derived_mode {
        issues.push(format!(
            "planner said execution_mode='{}', derived '{derived_mode}' from the dependency graph",
            plan.execution_mode.trim()
        ));
    }

    Ok((
        PlanDecision::Mission(TaskPlan {
            tasks,
            execution_mode: derived_mode.to_string(),
            delegate: Some(true),
            why: plan.why,
        }),
        issues,
    ))
}

/// Whether a workspace-relative directory string stays inside the workspace.
/// Purely lexical — the sandbox check runs again when the path is resolved —
/// but it catches an escaping `cwd` while the plan can still be repaired.
pub(crate) fn is_safe_relative_dir(value: &str) -> bool {
    let path = Path::new(value);
    !value.starts_with(['/', '\\'])
        && !path.components().any(|component| {
            matches!(
                component,
                std::path::Component::ParentDir
                    | std::path::Component::RootDir
                    | std::path::Component::Prefix(_)
            )
        })
}

/// Concurrency is a property of the dependency graph, not a judgement. The
/// executor starts every ready task as soon as its dependencies settle (up to
/// `max_concurrent`), so the plan is `sequential` only when no two tasks can
/// ever be ready at the same time.
pub(crate) fn derive_execution_mode(tasks: &[Task]) -> &'static str {
    use std::collections::HashMap;

    if tasks.iter().all(|task| task.dependencies.is_empty()) {
        return "parallel";
    }
    let index: HashMap<&str, usize> = tasks
        .iter()
        .enumerate()
        .map(|(position, task)| (task.id.as_str(), position))
        .collect();
    // Longest-path levels; cycles were broken above, so this converges.
    let mut level = vec![0usize; tasks.len()];
    for _ in 0..tasks.len() {
        let mut changed = false;
        for (position, task) in tasks.iter().enumerate() {
            let mut want = 0;
            for dependency in &task.dependencies {
                if let Some(&dep) = index.get(dependency.as_str()) {
                    want = want.max(level[dep] + 1);
                }
            }
            if want > level[position] {
                level[position] = want;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let widest = (0..=level.iter().copied().max().unwrap_or(0))
        .map(|wave| level.iter().filter(|&&value| value == wave).count())
        .max()
        .unwrap_or(1);
    if widest <= 1 {
        "sequential"
    } else {
        "parallel"
    }
}
/// Announces the selector's decision to the UI (chip above the answer).
pub(crate) fn emit_agent_selection(app: &AppHandle, session_id: &str, selection: &AgentSelection) {
    crate::events::emit(
        &app,
        crate::events::AGENT_SELECTION,
        json!({
            "session_id": session_id,
            "delegate": selection.delegate,
            "confidence": selection.confidence,
            "agents": &selection.choices,
        }),
    );
}

// ─── Orchestration entry point ────────────────────────────────────────────────

/// Main orchestration entry point called from llm_complete.rs.
///
/// `cancelled` is THIS turn's cancel flag (the per-turn flag swapped in by
/// `chat_completion`), so the mission observes the Stop of its own turn only.
pub async fn orchestrate(
    app: &AppHandle,
    state: &AppState,
    config: &AppConfig,
    messages: &[crate::llm_client::ChatMessage],
    session_id: &str,
    cancelled: Arc<AtomicBool>,
) -> Result<OrchestrationOutcome, String> {
    let agents_config = load_configured_agents(&state.agents_config_path);
    let enabled: Vec<SubAgent> = agents_config
        .agents
        .iter()
        .filter(|a| a.enabled)
        .cloned()
        .collect();

    if enabled.is_empty() {
        return Err("No enabled sub-agents configured".to_string());
    }

    // Streaming client (planning calls are streamed too): adds the connect +
    // read timeouts `Client::new()` has none of, so a stalled gateway fails
    // and retries instead of hanging the whole turn. The agent UA rides on it:
    // every sub-agent request (selection, plan, tasks, supervisor) clones this
    // one client.
    let client = build_agent_client()?;
    let orchestration = agents_config.orchestration.clone();
    // The planner may run on its own model (usually a smaller, cheaper one). An
    // explicit pick in the Agents panel wins; an empty field inherits the main
    // chat model, which is what every mission used before the field existed.
    // Selection, the task plan and the mbus supervisor all use this value.
    let model = orchestration.planner_model_or(&config.model).to_string();
    // The planner model decides the endpoint (provider profiles), and with it
    // the URL and the API key every planning call below uses.
    let endpoint = config.endpoint_for(&model);
    let url = crate::providers::resolve(
        &model,
        endpoint.base_url,
        crate::providers::provider_override(config, &model),
    )
    .chat_completions_url(endpoint.base_url);
    // Same headers as the main chat: configured conversation-id header plus
    // the user's custom headers, so planning calls reach the same gateway.
    let headers = upstream_request_headers(config, session_id);

    // The clear cases are settled without a model: a short, self-contained
    // request never becomes a mission, and an obviously multi-part one needs no
    // roster narrowing. Only the ambiguous middle asks both questions.
    let hint = delegation_hint(messages);
    if hint == DelegationHint::No {
        log_agent_event(
            app,
            "INFO",
            "delegation hint: no — selector and planner skipped for a short, self-contained request"
                .to_string(),
        );
        let declined = AgentSelection {
            delegate: false,
            confidence: 1.0,
            choices: Vec::new(),
        };
        if enabled.len() > 1 {
            emit_agent_selection(app, session_id, &declined);
        }
        return Ok(OrchestrationOutcome {
            report: None,
            selection: Some(declined),
        });
    }

    // Step 1: plan — and, on the ambiguous path, pick the participants in the
    // same model call. Stop pressed here aborts the mission before any
    // sub-agent is launched.
    crate::events::emit(
        &app,
        crate::events::AGENT_PLAN_START,
        json!({ "task_count": 0, "session_id": session_id }),
    );
    if cancelled.load(Ordering::SeqCst) {
        return Err("stopped by the user".to_string());
    }
    // The planner needs the workspace root to name task directories: the main
    // agent decides *where* each delegated task runs, not the agent definition.
    let workspace_dir = crate::util::lock_recover(&state.workspace_dir).clone();
    // The batch root is reserved before planning so the planner can reference
    // the deliverable exchange area in task context. The directory itself is
    // created only when the planner actually delegates.
    let exchange_root = exchange::ExchangeArea::new_batch_root(&workspace_dir, session_id)?;
    // Three routes to the same decision, differing only in who narrows the
    // roster:
    //   * the hint already proved the request is multi-part → no narrowing, the
    //     planner sees every enabled agent;
    //   * `auto_configure` (default) → one call answers both questions
    //     (`plan_and_select`), saving the selector round trip;
    //   * `auto_configure` off → every enabled agent, no participant chip.
    let (working_agents, selection, decision) = if hint == DelegationHint::Yes {
        let roster = full_roster_selection(&enabled, 1.0, "delegation hint: multi-part request");
        let decision = plan_tasks(
            app,
            &client,
            &url,
            endpoint.api_key,
            &headers,
            &model,
            messages,
            &roster.agents,
            &workspace_dir,
            &exchange_root,
        )
        .await?;
        (roster.agents, Some(roster.selection), decision)
    } else if orchestration.auto_configure {
        plan_and_select(
            app,
            &client,
            &url,
            endpoint.api_key,
            &headers,
            &model,
            messages,
            &enabled,
            &workspace_dir,
            &exchange_root,
        )
        .await?
    } else {
        let decision = plan_tasks(
            app,
            &client,
            &url,
            endpoint.api_key,
            &headers,
            &model,
            messages,
            &enabled,
            &workspace_dir,
            &exchange_root,
        )
        .await?;
        (enabled.clone(), None, decision)
    };

    if cancelled.load(Ordering::SeqCst) {
        return Err("stopped by the user".to_string());
    }

    // The planner has the final say: a request that one direct answer can
    // handle exits here, before a mission, bus or supervisor is created.
    let plan = match decision {
        PlanDecision::Direct { why } => {
            let why = if why.trim().is_empty() {
                "the planner decided this request needs no sub-agents".to_string()
            } else {
                why
            };
            log_agent_event(app, "INFO", format!("planner declined delegation: {why}"));
            let declined = AgentSelection {
                delegate: false,
                confidence: selection
                    .as_ref()
                    .map(|selection| selection.confidence)
                    .unwrap_or(1.0),
                choices: Vec::new(),
            };
            if enabled.len() > 1 {
                emit_agent_selection(app, session_id, &declined);
            }
            return Ok(OrchestrationOutcome {
                report: None,
                selection: Some(declined),
            });
        }
        PlanDecision::Mission(plan) => plan,
    };

    // Emit the selector chip only after the planner confirmed the mission, so a
    // declined plan never leaves a stale "agents selected" row in the UI.
    if let Some(selection) = &selection {
        if enabled.len() > 1 {
            emit_agent_selection(app, session_id, selection);
        }
    }

    let exchange_area = match exchange::ExchangeArea::create_at(
        exchange_root,
        &workspace_dir,
        &plan
            .tasks
            .iter()
            .map(|task| task.id.clone())
            .collect::<Vec<_>>(),
    ) {
        Ok(area) => Some(area),
        Err(err) => {
            log_agent_event(
                app,
                "WARN",
                format!("deliverable exchange area unavailable: {err}"),
            );
            None
        }
    };

    // Step 3: Create the mission bus for this batch. A batch with no in-app LLM
    // agent has no peer that can call mbus tools, so it keeps the old behaviour.
    let use_parallel = orchestration.mode != "sequential" && plan.execution_mode != "sequential";
    // Planner commands (`mbus` add_task / cancel_task) travel on this channel
    // into the running executor. Only the parallel executor reads it: a
    // sequential mission keeps the bus without a scheduler, so those actions
    // answer with an error instead of accepting work that would never run.
    let (schedule_tx, schedule_rx) = tokio::sync::mpsc::unbounded_channel::<ScheduleCommand>();
    let mission_bus: Option<Arc<mbus::MissionBus>> = if orchestration.mbus_enabled {
        let bus = mbus::MissionBus::new(session_id, &plan.tasks, &working_agents)
            .with_pair_limit(orchestration.mbus_pair_limit);
        if bus.has_llm_peer() {
            let bus = if use_parallel {
                bus.with_scheduler(schedule_tx)
            } else {
                bus
            };
            let bus = Arc::new(bus);
            // The meeting room's composer (PATCH v2.24) finds a live bus by id
            // through the weak registry; `close` / drop make it unreachable.
            mbus::register_live_bus(&bus);
            Some(bus)
        } else {
            None
        }
    } else {
        None
    };
    crate::events::emit(
        &app,
        crate::events::AGENT_PLAN_START,
        json!({
            "task_count": plan.tasks.len(),
            "session_id": session_id,
            "mbus": mission_bus.is_some(),
            "bus_id": mission_bus.as_ref().map(|bus| bus.bus_id()),
        }),
    );

    // Step 4: Execute. The planner supervisor runs concurrently with the tasks;
    // a oneshot from the executor cancels a slow supervisor call the moment the
    // last task settles, so supervision never delays the final answer.
    if let Some(bus) = &mission_bus {
        crate::events::emit(
            &app,
            crate::events::AGENT_PLANNER_ACTION,
            json!({
                "session_id": session_id,
                "bus_id": bus.bus_id(),
                "task_id": "planner",
                "action_id": "planner-schedule",
                "activation": 0,
                "round": 0,
                "action": "schedule",
                "status": "done",
                "target": "plan",
                "detail": format!(
                    "{} task(s) · {} · max concurrent {}{}",
                    plan.tasks.len(),
                    if use_parallel { "parallel" } else { "sequential" },
                    orchestration.max_concurrent,
                    if orchestration.max_per_agent > 0 {
                        format!(" · per agent {}", orchestration.max_per_agent)
                    } else {
                        String::new()
                    }
                ),
                "created_at_ms": chrono::Local::now().timestamp_millis(),
            }),
        );
    }
    let skill_access_root =
        crate::skills::self_evolution_skill_root(Some(&workspace_dir), config.self_evolution_mode);
    let supervisor_tasks = plan.tasks.clone();
    let bus_for_executor = mission_bus.clone();
    let (done_tx, done_rx) = tokio::sync::oneshot::channel::<()>();
    let executor_client = client.clone();
    let executor_cancelled = cancelled.clone();
    let executor_workspace = workspace_dir.clone();
    let executor_exchange = exchange_area.clone();
    let executor = async move {
        let results = execute_tasks(
            app,
            &executor_client,
            config,
            session_id,
            &working_agents,
            plan.tasks,
            executor_workspace,
            executor_exchange,
            skill_access_root,
            use_parallel,
            orchestration.max_concurrent,
            orchestration.max_per_agent,
            &executor_cancelled,
            bus_for_executor,
            schedule_rx,
        )
        .await;
        let _ = done_tx.send(());
        results
    };
    let supervisor_bus = mission_bus.clone();
    let supervisor_client = client.clone();
    let supervisor_url = url.clone();
    let supervisor_model = model.clone();
    let supervisor_cancelled = cancelled.clone();
    let supervisor = async move {
        if let Some(bus) = supervisor_bus {
            supervisor::run_planner_supervisor(
                app,
                &supervisor_client,
                &supervisor_url,
                config,
                session_id,
                &supervisor_model,
                messages,
                &supervisor_tasks,
                bus,
                supervisor_cancelled,
                done_rx,
            )
            .await;
        }
    };
    let (results, _) = tokio::join!(executor, supervisor);
    if let Some(bus) = &mission_bus {
        bus.close();
    }

    // Step 5: Hand the mission record to the caller. Sub-agents are execution
    // workers — they never write the user-facing answer: the main agent (full
    // chat context, skills and tools) defines the final result, so
    // llm_complete injects this report and runs its normal completion flow.
    //
    // The aggregation itself is instantaneous (it only renders the report
    // below), so the event reports a *completed* step: a "start" event here
    // would leave the UI spinning until the whole final answer is streamed.
    crate::events::emit(
        &app,
        crate::events::AGENT_AGGREGATE_DONE,
        crate::events::AgentAggregateDone {
            task_count: results.len(),
            session_id: session_id.to_string(),
        },
    );
    Ok(OrchestrationOutcome {
        report: Some(build_mission_results_block(
            &results,
            exchange_area.as_ref(),
        )),
        selection,
    })
}

// ─── Selection ────────────────────────────────────────────────────────────────

/// The agent half of a plan answer: the participants plus the model's confidence.
///
/// Every field is optional and unknown ones are ignored, because this is read
/// out of the merged planning answer (`plan_and_select`) *after* the plan half
/// already passed `parse_task_plan`: a partial or over-eager agent list must
/// widen the participant set, never cost the plan. `delegate`/`why` arrive in
/// the same object and are read by the plan half — not duplicated here.
#[derive(Debug, Deserialize)]
pub(crate) struct PlanParticipants {
    #[serde(default)]
    confidence: Option<f32>,
    #[serde(default)]
    agents: Vec<PlanParticipant>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct PlanParticipant {
    #[serde(default)]
    id: String,
    #[serde(default)]
    role: String,
    #[serde(default)]
    why: String,
}

impl PlanParticipant {
    fn role_or(&self, fallback: &str) -> String {
        let role = self.role.trim();
        if role.is_empty() {
            fallback.chars().take(60).collect()
        } else {
            role.to_string()
        }
    }
}

/// Every enabled agent takes part. Used both by the deterministic single-agent
/// path and by every "the model answer cannot be trusted" fallback.
pub(crate) fn full_roster_selection(existing: &[SubAgent], confidence: f32, why: &str) -> SelectionResult {
    SelectionResult {
        agents: existing.to_vec(),
        selection: AgentSelection {
            delegate: !existing.is_empty(),
            confidence,
            choices: existing
                .iter()
                .map(|agent| AgentChoice {
                    id: agent.id.clone(),
                    name: agent.name.clone(),
                    role: agent.description.chars().take(60).collect(),
                    why: why.to_string(),
                })
                .collect(),
        },
    }
}

// ─── Planning ─────────────────────────────────────────────────────────────────

/// One-line capability summary per agent, for every plan prompt.
fn roster_catalogue(agents: &[SubAgent]) -> String {
    agents
        .iter()
        .map(|agent| {
            format!(
                "  - id={} name={} type={} tools={} skills={} mcp={} desc={}",
                agent.id,
                agent.name,
                normalize_agent_type(&agent.agent_type),
                compact_list(&agent.allowed_tools),
                compact_list(&agent.allowed_skills),
                if agent.enable_mcp { "enabled" } else { "none" },
                preview_text(&agent.description, ROSTER_DESC_MAX_BYTES)
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The compact recent conversation every plan prompt shows (last three
/// messages, budgeted each): a short follow-up ("继续", "then do the rest") is
/// only understandable with the turn before it.
fn planner_conversation(messages: &[crate::llm_client::ChatMessage]) -> String {
    messages
        .iter()
        .rev()
        .take(3)
        .rev()
        .map(|message| {
            let text = content_to_text(&message.content);
            format!(
                "[{}]: {}",
                message.role,
                preview_text(&text, PLANNER_CONVERSATION_MAX_BYTES)
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The paragraphs both plan prompts share: where the work happens, what the
/// exchange area is for, and which task fields the model may set. The JSON shape
/// above it differs per entry point — the merged call (`plan_and_select`) also
/// asks for the agent list — but the part that names paths and placeholders has
/// to read the same in both, or one of them starts inventing directories.
fn plan_subject_block(workspace_dir: &Path, exchange_root: &Path) -> String {
    format!(
        "Workspace root: {workspace_root}\n\
        Deliverable exchange area: {exchange_root} — every task gets a directory named after its id, \
        shared files go to {exchange_root}/shared. In `context`, name a dependency artifact as \
        `<task-id>/<filename>` relative to the exchange root; never paste large artifacts into a \
        description. It is scratch: whatever the user keeps belongs in the workspace's project \
        folder.\n\n\
        Task fields, set only what the request itself implies:\n\
        - `cwd` — the one workspace-relative directory the work happens in (e.g. \"./apps/web\"); omit \
        it for the workspace root, and never invent a directory the conversation does not mention.\n\
        - `images` — workspace-relative input files the conversation names, for an image/video agent \
        (e.g. [\"figures/src.png\"]).\n\
        - `params` — request-template variables a cloud agent accepts (e.g. {{\"size\":\"2048x1152\",\
        \"quality\":\"high\"}}).\n\
        - `objective` — the target state of this task and what must be true when it is done \
        (acceptance). One or two sentences; never a restatement of `description`.\n\
        - `preconditions` — what is already true and already available when this task starts: \
        artifacts produced by dependency tasks (name them `<task-id>/<filename>` relative to the \
        exchange root), decisions and constraints already settled, facts verified in the \
        conversation. Mark anything assumed as an assumption; never invent. With no prior work \
        write \"none — starting from <what the conversation gives>\".\n\n",
        workspace_root = workspace_dir.display(),
        exchange_root = exchange_root.display(),
    )
}

/// The task rules both plan prompts share. `require_listed` adds the merged
/// call's extra constraint: a task may only run on an agent that the same answer
/// also lists as a participant.
fn plan_rules(roster: &[String], require_listed: bool) -> String {
    let listed = if require_listed {
        " — and the same id must appear in `agents`"
    } else {
        ""
    };
    format!(
        "- Every task states both `objective` and `preconditions`, accurate and grounded: reuse \
        only facts the conversation or the dependency results actually established, and for every \
        dependency name the artifact the task consumes and where. `objective` says what is true \
        when the task is done (not a restatement of `description`); `preconditions` says what is \
        true when it starts. If the goal cannot be pinned down, the plan is wrong — fix the plan, \
        do not leave the field vague.\n\
        - At most {MAX_PLAN_TASKS} tasks — merge anything beyond that into an existing task.\n\
        - Order is expressed by `dependencies` alone (the ids that must finish first); concurrency \
        is derived from that graph, so do not state it.\n\
        - Every agent_id must be exactly one of: {roster}{listed}\n\
        - Match capabilities to the task: live web/browser/API collection needs `mcp=enabled` or \
        browser/network tools — never assign it to a file-only agent (mcp=none), which would burn \
        iterations scanning local snapshots. If no listed agent can fetch the data, leave the fetch to \
        the main agent and plan only analysis.\n\
        - Keep descriptions brief but self-contained: a sub-agent sees this task, the `context` you \
        pass and a lossy conversation summary — name the exact paths, files and what done means",
        roster = roster.join(", "),
    )
}

/// Last resort for an unusable plan: run the request as one task on the most
/// capable agent. Losing the mission over a parse error would cost the whole
/// capability, so every planner fallback widens instead of failing.
fn single_task_fallback(
    agent: &SubAgent,
    messages: &[crate::llm_client::ChatMessage],
) -> TaskPlan {
    let request = messages
        .last()
        .map(|message| content_to_text(&message.content))
        .unwrap_or_default();
    TaskPlan {
        tasks: vec![Task {
            id: "t1".to_string(),
            agent_id: agent.id.clone(),
            description: preview_text(request.trim(), 200),
            objective: "Answer the user's request directly and completely.".to_string(),
            preconditions: "No prior work — the conversation is the only input.".to_string(),
            context: "The planner produced no usable plan; execute the request directly.".to_string(),
            cwd: None,
            images: Vec::new(),
            params: serde_json::Map::new(),
            dependencies: Vec::new(),
        }],
        execution_mode: "parallel".to_string(),
        delegate: Some(true),
        why: "fallback plan".to_string(),
    }
}

pub(crate) async fn plan_tasks(
    app: &AppHandle,
    client: &Client,
    url: &str,
    api_key: &str,
    headers: &[(String, String)],
    model: &str,
    messages: &[crate::llm_client::ChatMessage],
    agents: &[SubAgent],
    workspace_dir: &Path,
    exchange_root: &Path,
) -> Result<PlanDecision, String> {
    let roster_ids: Vec<String> = agents.iter().map(|agent| agent.id.clone()).collect();

    let system = format!(
        "You are a task planning expert. FIRST decide whether the request needs sub-agents at all.\n\n\
        Step 1 — delegation decision:\n\
        - {{\"delegate\":false,\"why\":\"<one short sentence>\"}} when one direct answer is enough: a \
        simple question, a single lookup, a small edit, a writing task.\n\
        - {{\"delegate\":true,...}} only when the work clearly benefits: parallel research, large code \
        changes, long remote jobs, independent workstreams.\n\
        - When unsure, delegate — a wrong decline loses capability, a needless mission only costs one \
        task. A single task is a valid plan.\n\n\
        Step 2 — only for delegate:true, plan the tasks.\n\
        Available agents:\n{agents_desc}\n\
        ({SKILLS_CLAUSE})\n\n\
        {subject}\
        Return ONLY valid JSON — no markdown, no extra text:\n\
        {{\"delegate\":false,\"why\":\"...\"}}\n\
        or\n\
        {{\"delegate\":true,\"tasks\":[{{\"id\":\"t1\",\"agent_id\":\"<id>\",\"description\":\"...\",\
          \"objective\":\"...\",\"preconditions\":\"...\",\"context\":\"...\",\
          \"cwd\":\"<workspace-relative dir, omit for root>\",\
          \"images\":[],\"params\":{{}},\"dependencies\":[]}}]}}\n\
        Rules:\n{rules}",
        agents_desc = roster_catalogue(agents),
        subject = plan_subject_block(workspace_dir, exchange_root),
        rules = plan_rules(&roster_ids, false),
    );
    let user_prompt = format!(
        "Conversation:\n{}\n\nCreate a task plan.",
        planner_conversation(messages)
    );

    let mut last_error = String::new();
    let mut last_raw = String::new();

    // Two attempts: the second one hands the model its own broken answer plus
    // the parse error. A malformed plan must not waste the whole mission, and
    // one repair round is enough — anything beyond that is a model problem.
    for attempt in 0..2 {
        let mut request = vec![
            json!({"role":"system","content": system}),
            json!({"role":"user","content": user_prompt}),
        ];
        if attempt > 0 {
            request.push(json!({"role":"assistant","content": last_raw}));
            request.push(json!({"role":"user","content": format!(
                "Your previous answer could not be used: {last_error}\nReturn ONLY the JSON object described above — no markdown fence, no commentary."
            )}));
        }

        let raw = call_llm_once(
            client,
            url,
            api_key,
            headers,
            request,
            model,
            2048,
            Some(0.0),
        )
        .await?;

        match parse_task_plan(&raw, &roster_ids) {
            Ok((plan, issues)) => {
                for issue in issues {
                    log_agent_event(app, "WARN", format!("planner: {issue}"));
                }
                return Ok(plan);
            }
            Err(err) => {
                log_agent_event(
                    app,
                    "WARN",
                    format!(
                        "planner attempt {} failed: {err}; output={}",
                        attempt + 1,
                        preview_text(&raw, 500)
                    ),
                );
                last_error = err;
                last_raw = raw;
            }
        }
    }

    // Two unusable answers must not lose the mission: run the request as one
    // task on the most capable agent, the same "widen instead of fail" rule
    // every other planner fallback already follows.
    let Some(agent) = most_capable_agent(agents) else {
        return Err(format!("Plan parse error after 2 attempts: {last_error}"));
    };
    log_agent_event(
        app,
        "WARN",
        format!(
            "planner produced no usable plan after 2 attempts ({last_error}); \
             running the request as one task on agent '{}'",
            agent.id
        ),
    );
    Ok(PlanDecision::Mission(single_task_fallback(agent, messages)))
}

// ─── Selection + planning in one call ─────────────────────────────────────────

/// One model call that answers both planning questions: which agents take part
/// and what their tasks are.
///
/// These used to be two calls — the selector narrowed the roster, then the
/// planner planned inside it — which cost a full round trip (one to five seconds
/// on a thinking planner model) before the main agent could start. Both answers
/// come from one prompt now: the planner already picks an agent per task, so
/// asking it to name the participants first costs a few tokens, not a request.
///
/// Fallbacks stay "widen instead of fail": an unusable answer after two attempts
/// still runs the request as one task on the most capable agent, and an
/// unreadable `agents` list widens the participant set instead of dropping the
/// plan (see [`selection_from_merged_plan`]).
///
/// The prompt is [`merged_plan_prompt`]; this function only drives the request,
/// the repair retry and the fallbacks.
pub(crate) async fn plan_and_select(
    app: &AppHandle,
    client: &Client,
    url: &str,
    api_key: &str,
    headers: &[(String, String)],
    model: &str,
    messages: &[crate::llm_client::ChatMessage],
    roster: &[SubAgent],
    workspace_dir: &Path,
    exchange_root: &Path,
) -> Result<(Vec<SubAgent>, Option<AgentSelection>, PlanDecision), String> {
    let roster_ids: Vec<String> = roster.iter().map(|agent| agent.id.clone()).collect();
    let system = merged_plan_prompt(roster, workspace_dir, exchange_root);
    let user_prompt = format!(
        "Conversation:\n{}\n\nPlan the work.",
        planner_conversation(messages)
    );

    let mut last_error = String::new();
    let mut last_raw = String::new();

    // Same two attempts as `plan_tasks`: the second hands the model its own
    // broken answer plus the parse error.
    for attempt in 0..2 {
        let mut request = vec![
            json!({"role":"system","content": system}),
            json!({"role":"user","content": user_prompt}),
        ];
        if attempt > 0 {
            request.push(json!({"role":"assistant","content": last_raw}));
            request.push(json!({"role":"user","content": format!(
                "Your previous answer could not be used: {last_error}\nReturn ONLY the JSON object described above — no markdown fence, no commentary."
            )}));
        }

        // A slightly larger budget than `plan_tasks`: the same answer now also
        // carries the agent list, and a truncated JSON would cost the mission.
        let raw = call_llm_once(
            client,
            url,
            api_key,
            headers,
            request,
            model,
            MERGED_PLAN_MAX_TOKENS,
            Some(0.0),
        )
        .await?;

        match parse_task_plan(&raw, &roster_ids) {
            Ok((decision, issues)) => {
                for issue in issues {
                    log_agent_event(app, "WARN", format!("planner: {issue}"));
                }
                return Ok(match decision {
                    // Declining needs no participant set: the main agent answers
                    // alone, and the caller reports the decline itself.
                    PlanDecision::Direct { why } => {
                        (roster.to_vec(), None, PlanDecision::Direct { why })
                    }
                    PlanDecision::Mission(plan) => {
                        let (agents, selection, notes) =
                            selection_from_merged_plan(&raw, &plan, roster);
                        for note in notes {
                            log_agent_event(app, "INFO", format!("selection: {note}"));
                        }
                        (agents, Some(selection), PlanDecision::Mission(plan))
                    }
                });
            }
            Err(err) => {
                log_agent_event(
                    app,
                    "WARN",
                    format!(
                        "planner attempt {} failed: {err}; output={}",
                        attempt + 1,
                        preview_text(&raw, 500)
                    ),
                );
                last_error = err;
                last_raw = raw;
            }
        }
    }

    let Some(agent) = most_capable_agent(roster) else {
        return Err(format!("Plan parse error after 2 attempts: {last_error}"));
    };
    log_agent_event(
        app,
        "WARN",
        format!(
            "planner produced no usable plan after 2 attempts ({last_error}); \
             running the request as one task on agent '{}'",
            agent.id
        ),
    );
    let roster_selection = full_roster_selection(roster, 1.0, "fallback: no usable plan");
    Ok((
        roster_selection.agents,
        Some(roster_selection.selection),
        PlanDecision::Mission(single_task_fallback(agent, messages)),
    ))
}

/// The merged selection+plan prompt: three ordered steps, one JSON object.
///
/// Step 2 exists only because it used to be its own request; keeping it in the
/// same answer is what saves the round trip. The example JSON is the contract —
/// [`plan_and_select`] parses it with `parse_task_plan` (plan half) and
/// [`PlanParticipants`] (agent half), so a change here has to keep both
/// readable.
fn merged_plan_prompt(roster: &[SubAgent], workspace_dir: &Path, exchange_root: &Path) -> String {
    let roster_ids: Vec<String> = roster.iter().map(|agent| agent.id.clone()).collect();
    format!(
        "You are a task planning expert with an agent roster. Answer the three questions this turn \
        needs, in order: does it need sub-agents at all, which agents take part, and what are their \
        tasks. Nothing below Step 1 applies when you decline.\n\n\
        Step 1 — delegation decision:\n\
        - {{\"delegate\":false,\"why\":\"<one short sentence>\"}} when one direct answer is enough: a \
        simple question, a single lookup, a small edit, a writing task.\n\
        - {{\"delegate\":true,...}} only when the work clearly benefits: parallel research, large code \
        changes, long remote jobs, independent workstreams.\n\
        - When unsure, delegate — a wrong decline loses capability, a needless mission only costs one \
        task. A single task is a valid plan.\n\n\
        Step 2 — only for delegate:true, choose the agents that take part (1 to {MAX_SELECTED_AGENTS}):\n\
        - Smallest set that can do the job; one agent is a fine answer.\n\
        - `llm` for reasoning, analysis and writing; `cli` for large code changes in the workspace; \
        `cloud` for long remote jobs.\n\
        - Match capabilities, not domains: live web/browser/API data needs `mcp=enabled` or \
        browser/network tools. A fetch no listed agent can make is left to the main agent (which has \
        MCP/browser tools).\n\
        - Copy ids exactly from the roster below; never invent one, and give every agent you list at \
        least one task in Step 3.\n\n\
        Step 3 — only for delegate:true, plan their tasks.\n\
        Available agents:\n{agents_desc}\n\
        ({SKILLS_CLAUSE})\n\n\
        {subject}\
        Return ONLY valid JSON — no markdown, no extra text:\n\
        {{\"delegate\":false,\"why\":\"...\"}}\n\
        or\n\
        {{\"delegate\":true,\"why\":\"<one short sentence>\",\"agents\":[{{\"id\":\"<id>\",\
        \"role\":\"<short role>\",\"why\":\"<one short sentence>\"}}],\
        \"tasks\":[{{\"id\":\"t1\",\"agent_id\":\"<id>\",\"description\":\"...\",\
        \"objective\":\"...\",\"preconditions\":\"...\",\"context\":\"...\",\
        \"cwd\":\"<workspace-relative dir, omit for root>\",\"images\":[],\"params\":{{}},\
        \"dependencies\":[]}}]}}\n\
        Rules:\n{rules}",
        agents_desc = roster_catalogue(roster),
        subject = plan_subject_block(workspace_dir, exchange_root),
        rules = plan_rules(&roster_ids, true),
    )
}

/// Turn the merged answer into the participants the executor sees plus the UI
/// chip, without ever contradicting the plan that was just accepted.
///
/// The tasks are authoritative for *who works*: a task must run on an agent the
/// executor holds, so a participant the answer forgot is added (with a note)
/// instead of losing the task. A listed agent that got no task stays listed —
/// the model named it as part of the turn. An unreadable or unsure list widens
/// to the whole roster, the same rule the standalone selector used: narrowing
/// the roster wrongly is worse than not narrowing it.
pub(crate) fn selection_from_merged_plan(
    raw: &str,
    plan: &TaskPlan,
    roster: &[SubAgent],
) -> (Vec<SubAgent>, AgentSelection, Vec<String>) {
    let mut notes: Vec<String> = Vec::new();

    // The `agents` half is parsed on its own: the plan half already passed
    // `parse_task_plan`, and a malformed list must not cost the plan.
    let parsed = extract_json_object(raw)
        .and_then(|json| serde_json::from_str::<PlanParticipants>(&repair_json(json)).ok());
    let confidence = parsed
        .as_ref()
        .and_then(|parsed| parsed.confidence)
        .unwrap_or(1.0)
        .clamp(0.0, 1.0);

    // (id, resolved role, why) in the order the answer listed them.
    let mut picked: Vec<(String, String, String)> = Vec::new();
    for choice in parsed.iter().flat_map(|parsed| parsed.agents.iter()) {
        let id = choice.id.trim();
        if id.is_empty() || picked.iter().any(|(known, _, _)| known == id) {
            continue;
        }
        let Some(agent) = roster.iter().find(|agent| agent.id == id) else {
            notes.push(format!("the answer named unknown agent id '{id}'; ignored"));
            continue;
        };
        if picked.len() == MAX_SELECTED_AGENTS {
            notes.push(format!(
                "the answer named more than {MAX_SELECTED_AGENTS} agents; the rest are ignored"
            ));
            break;
        }
        picked.push((
            id.to_string(),
            choice.role_or(&agent.description),
            choice.why.trim().to_string(),
        ));
    }

    // Every task needs its agent in the participant set, whatever the answer
    // listed — `parse_task_plan` already guaranteed the id exists in `roster`.
    let mut ids: Vec<String> = picked.iter().map(|(id, _, _)| id.clone()).collect();
    for task in &plan.tasks {
        if !ids.iter().any(|id| id == &task.agent_id) {
            notes.push(format!(
                "task '{}' runs on '{}', which the answer did not list as a participant",
                task.id, task.agent_id
            ));
            ids.push(task.agent_id.clone());
        }
    }

    if picked.is_empty() || confidence < 0.5 {
        let reason = if picked.is_empty() {
            "the answer named no usable agent"
        } else {
            "confidence below 0.5"
        };
        notes.push(format!("{reason}; participants widened to the whole roster"));
        let full = full_roster_selection(roster, confidence, "fallback: full roster");
        return (full.agents, full.selection, notes);
    }

    // Roster order, so the participant list the bus and the executor see does
    // not depend on how the model happened to order its answer.
    let agents: Vec<SubAgent> = roster
        .iter()
        .filter(|agent| ids.iter().any(|id| id == &agent.id))
        .cloned()
        .collect();
    let choices = agents
        .iter()
        .map(|agent| {
            let picked = picked.iter().find(|(id, _, _)| id == &agent.id);
            let why = picked
                .map(|(_, _, why)| why.clone())
                .filter(|why| !why.is_empty())
                .or_else(|| {
                    plan.tasks
                        .iter()
                        .find(|task| task.agent_id == agent.id)
                        .map(|task| preview_text(&task.description, 80))
                })
                .unwrap_or_default();
            AgentChoice {
                id: agent.id.clone(),
                name: agent.name.clone(),
                role: picked
                    .map(|(_, role, _)| role.clone())
                    .unwrap_or_else(|| agent.description.chars().take(60).collect()),
                why,
            }
        })
        .collect();

    (
        agents,
        AgentSelection {
            delegate: true,
            confidence,
            choices,
        },
        notes,
    )
}

/// The agent with the widest capability surface, for deterministic fallbacks.
fn most_capable_agent(agents: &[SubAgent]) -> Option<&SubAgent> {
    agents.iter().max_by_key(|agent| {
        (
            agent.enable_mcp,
            agent.allowed_tools.len() + agent.allowed_skills.len(),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A task row is stored with the transcript, so the result excerpt follows
    /// the interaction-recording switch while the arguments label does not.
    #[test]
    fn result_excerpt_follows_the_recording_switch() {
        let _guard = crate::db::budget_guard();
        crate::db::set_log_interactions(true);
        assert_eq!(result_excerpt("line one\nline two").as_deref(), Some("line one\nline two"));

        crate::db::set_log_interactions(false);
        assert_eq!(result_excerpt("line one\nline two"), None);
    }

    // ── Merged selection + plan ──────────────────────────────────────────────

    fn test_agent(id: &str, description: &str) -> SubAgent {
        serde_json::from_value(json!({
            "id": id,
            "name": id.to_uppercase(),
            "description": description,
            "agent_type": "llm",
        }))
        .expect("sub-agent fixture")
    }

    /// Build the plan the parser would have produced for `(task, agent)` pairs.
    fn test_plan(pairs: &[(&str, &str)]) -> TaskPlan {
        TaskPlan {
            tasks: pairs
                .iter()
                .map(|(id, agent_id)| Task {
                    id: (*id).to_string(),
                    agent_id: (*agent_id).to_string(),
                    description: format!("{id} does its part"),
                    objective: format!("{id} is done and its part exists"),
                    preconditions: "No prior work — starting from the conversation.".to_string(),
                    context: String::new(),
                    cwd: None,
                    images: Vec::new(),
                    params: serde_json::Map::new(),
                    dependencies: Vec::new(),
                })
                .collect(),
            execution_mode: "parallel".to_string(),
            delegate: Some(true),
            why: "two workstreams".to_string(),
        }
    }

    fn ids(agents: &[SubAgent]) -> Vec<&str> {
        agents.iter().map(|agent| agent.id.as_str()).collect()
    }

    fn roster() -> Vec<SubAgent> {
        vec![
            test_agent("a1", "researcher with browser tools"),
            test_agent("a2", "writer"),
            test_agent("a3", "reviewer"),
        ]
    }

    /// The listed agents take part, and a task on an unlisted agent is added
    /// instead of lost: the executor only holds what it was handed, so a
    /// missing participant would silently drop planned work.
    #[test]
    fn merged_plan_widens_for_a_task_on_an_unlisted_agent() {
        let raw = r#"{"delegate":true,"why":"two streams","agents":[
            {"id":"a1","role":"research","why":"needs live web data"},
            {"id":"a2","why":"writes the report"}],
            "tasks":[{"id":"t1","agent_id":"a1","description":"collect"},
                     {"id":"t2","agent_id":"a2","description":"write"},
                     {"id":"t3","agent_id":"a3","description":"review"}]}"#;
        let plan = test_plan(&[("t1", "a1"), ("t2", "a2"), ("t3", "a3")]);
        let (agents, selection, notes) = selection_from_merged_plan(raw, &plan, &roster());

        assert_eq!(ids(&agents), vec!["a1", "a2", "a3"]);
        assert_eq!(selection.choices.len(), 3);
        assert!(selection.delegate);
        assert_eq!(selection.confidence, 1.0);
        // A listed agent keeps the answer's own wording, a task-derived one
        // falls back to what that task says it does.
        assert_eq!(selection.choices[0].role, "research");
        assert_eq!(selection.choices[0].why, "needs live web data");
        assert_eq!(selection.choices[2].why, "t3 does its part");
        assert!(
            notes.iter().any(|note| note.contains("'t3'") && note.contains("'a3'")),
            "the widened task must be reported: {notes:?}"
        );
    }

    /// No usable list means no narrowing at all — the same widen rule the
    /// standalone selector used, so planning can never be lost to a bad list.
    #[test]
    fn merged_plan_widens_to_the_whole_roster_when_no_agent_is_listed() {
        let raw = r#"{"delegate":true,"agents":[],
            "tasks":[{"id":"t1","agent_id":"a2","description":"write"}]}"#;
        let plan = test_plan(&[("t1", "a2")]);
        let (agents, selection, notes) = selection_from_merged_plan(raw, &plan, &roster());

        assert_eq!(ids(&agents), vec!["a1", "a2", "a3"]);
        assert_eq!(selection.choices.len(), 3);
        assert!(notes.iter().any(|note| note.contains("widened")));
    }

    /// A hallucinated id is dropped, not resolved to whatever is closest.
    #[test]
    fn merged_plan_ignores_an_invented_agent_id() {
        let raw = r#"{"delegate":true,"agents":[{"id":"ghost","why":"invented"},
            {"id":"a1","why":"real"}],
            "tasks":[{"id":"t1","agent_id":"a1","description":"collect"}]}"#;
        let plan = test_plan(&[("t1", "a1")]);
        let (agents, selection, notes) = selection_from_merged_plan(raw, &plan, &roster());

        assert_eq!(ids(&agents), vec!["a1"]);
        assert_eq!(selection.choices.len(), 1);
        assert!(
            notes.iter().any(|note| note.contains("'ghost'")),
            "the unknown id must be reported: {notes:?}"
        );
    }

    /// An unsure answer is not a decision: narrow only when the model is sure.
    #[test]
    fn merged_plan_widens_below_half_confidence() {
        let raw = r#"{"delegate":true,"confidence":0.2,"agents":[{"id":"a1","why":"maybe"}],
            "tasks":[{"id":"t1","agent_id":"a1","description":"collect"}]}"#;
        let plan = test_plan(&[("t1", "a1")]);
        let (agents, selection, notes) = selection_from_merged_plan(raw, &plan, &roster());

        assert_eq!(ids(&agents), vec!["a1", "a2", "a3"]);
        assert_eq!(selection.confidence, 0.2);
        assert!(notes.iter().any(|note| note.contains("confidence below 0.5")));
    }

    /// The participant list follows the roster, so the bus and the executor see
    /// the same order whatever order the model wrote.
    #[test]
    fn merged_plan_orders_participants_by_roster() {
        let raw = r#"{"delegate":true,"agents":[{"id":"a3"},{"id":"a1"}],
            "tasks":[{"id":"t1","agent_id":"a1","description":"collect"},
                     {"id":"t2","agent_id":"a3","description":"review"}]}"#;
        let plan = test_plan(&[("t1", "a1"), ("t2", "a3")]);
        let (agents, selection, _) = selection_from_merged_plan(raw, &plan, &roster());

        assert_eq!(ids(&agents), vec!["a1", "a3"]);
        assert_eq!(
            selection
                .choices
                .iter()
                .map(|choice| choice.id.as_str())
                .collect::<Vec<_>>(),
            vec!["a1", "a3"]
        );
    }

    /// The merged prompt keeps the plan rules the standalone planner had, plus
    /// the one constraint that ties a task to a listed agent.
    #[test]
    fn merged_plan_rules_name_the_roster_and_the_agent_list() {
        let roster_ids = vec!["a1".to_string(), "a2".to_string()];
        let merged = plan_rules(&roster_ids, true);
        let plan_only = plan_rules(&roster_ids, false);

        assert!(merged.contains("must be exactly one of: a1, a2"));
        assert!(merged.contains("must appear in `agents`"));
        assert!(plan_only.contains("must be exactly one of: a1, a2"));
        assert!(!plan_only.contains("must appear in `agents`"));
        assert!(merged.contains(&format!("At most {MAX_PLAN_TASKS} tasks")));
    }

    /// The prompt's JSON example is the parse contract: `format!` escaping must
    /// leave real braces on the wire, and the roster and exchange area must be
    /// named, or the model plans into paths and ids that do not exist.
    #[test]
    fn merged_plan_prompt_keeps_the_json_contract() {
        let prompt = merged_plan_prompt(
            &roster(),
            Path::new("/ws/project"),
            Path::new("/ws/project/.data/tmp/agents/s1/b1"),
        );

        assert!(prompt.contains(r#"{"delegate":false,"why":"..."}"#));
        assert!(prompt.contains(r#""agents":[{"id":"<id>","role":"<short role>""#));
        assert!(prompt.contains(r#""tasks":[{"id":"t1""#));
        assert!(prompt.contains("Step 1 — delegation decision"));
        assert!(prompt.contains("Step 3 — only for delegate:true"));
        assert!(prompt.contains("id=a3 name=A3"));
        assert!(prompt.contains("must be exactly one of: a1, a2, a3"));
        assert!(prompt.contains("/ws/project/.data/tmp/agents/s1/b1/shared"));
        // A surviving doubled brace would make the example unparseable.
        assert!(!prompt.contains("{{"), "escaped braces leaked into the prompt");
    }
}
